use super::*;
use reqwest::Method;

#[tokio::test]
async fn message_files_serve_byte_ranges() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("DELIVERABLE-RANGES")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let mut clip = b"\0\0\0\x10ftypisom\0\0\0\x01".to_vec();
    clip.extend((0..200_000_u32).map(|i| (i % 251) as u8));
    std::fs::write(
        setup.sandbox.chat_folder("general")?.join("clip.mp4"),
        &clip,
    )?;
    *script.steps.lock().unwrap() = [deliver("clip.mp4", "Clip"), done()].into();
    let s = setup.start().await?;
    run_turn(&s, &script, "Deliver the clip.").await?;

    let message = last(&s).await?;
    let files = message["attachments"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    let file = &files[0];
    assert_eq!(file["mime_type"], "application/octet-stream");
    assert_eq!(file["kind"], "generic");
    let url = file["url"].as_str().unwrap();
    let signed_url = file["signed_url"].as_str().unwrap();
    let size = clip.len();

    let full = s.gw.raw(Method::GET, url, &[]).await?;
    assert_eq!(full.status(), 200);
    assert_eq!(full.headers()["accept-ranges"], "bytes");
    assert_eq!(full.bytes().await?.as_ref(), clip.as_slice());

    let assert_part = async |response: reqwest::Response,
                             bytes: &[u8],
                             start: usize,
                             size: usize|
           -> Result<(), HarnessError> {
        assert_eq!(response.status(), 206);
        let end = start + bytes.len() - 1;
        assert_eq!(
            response.headers()["content-range"],
            format!("bytes {start}-{end}/{size}").as_str()
        );
        assert_eq!(
            response.headers()["content-length"],
            bytes.len().to_string().as_str()
        );
        assert_eq!(response.bytes().await?.as_ref(), bytes);
        Ok(())
    };
    let first =
        s.gw.raw(Method::GET, url, &[("range", "bytes=0-99")])
            .await?;
    assert_eq!(first.headers()["content-type"], "video/mp4");
    assert_eq!(first.headers()["x-content-type-options"], "nosniff");
    assert_eq!(
        first.headers()["content-security-policy"],
        "sandbox; default-src 'none'"
    );
    assert_part(first, &clip[..100], 0, size).await?;
    for (range, start) in [("bytes=100000-", 100_000), ("bytes=-50", size - 50)] {
        let response = s.gw.raw(Method::GET, url, &[("range", range)]).await?;
        assert_part(response, &clip[start..], start, size).await?;
    }
    for headers in [
        &[("range", "bytes=0-0,5-9")][..],
        &[("range", "bytes=0-9"), ("if-range", "\"x\"")][..],
    ] {
        let response = s.gw.raw(Method::GET, url, headers).await?;
        assert_eq!(response.status(), 200);
        assert_eq!(response.bytes().await?.as_ref(), clip.as_slice());
    }
    let unavailable =
        s.gw.raw(Method::GET, url, &[("range", &format!("bytes={size}-"))])
            .await?;
    assert_eq!(unavailable.status(), 416);
    assert_eq!(
        unavailable.headers()["content-range"],
        format!("bytes */{size}").as_str()
    );
    assert_eq!(
        unavailable.json::<Value>().await?["error"]["code"],
        "range_not_satisfiable"
    );

    let signed =
        s.gw.http()
            .get(format!("{}{signed_url}", s.gw.base))
            .header("range", "bytes=0-99")
            .send()
            .await?;
    assert_part(signed, &clip[..100], 0, size).await?;
    let unsigned =
        s.gw.http()
            .get(format!("{}{url}", s.gw.base))
            .header("range", "bytes=0-99")
            .send()
            .await?;
    assert_eq!(unsigned.status(), 401);

    let mut wav = b"RIFF\x24\x01\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\0\x01\0\0".to_vec();
    wav.extend(0..=255_u8);
    let upload =
        s.gw.upload("old.wav", "application/octet-stream", &wav, None)
            .await?;
    assert_eq!(
        upload.data()["file"]["mime_type"],
        "application/octet-stream"
    );
    let wav_url = upload.data()["file"]["url"].as_str().unwrap();
    let response =
        s.gw.raw(Method::GET, wav_url, &[("range", "bytes=0-99")])
            .await?;
    assert_eq!(response.headers()["content-type"], "audio/wav");
    assert_part(response, &wav[..100], 0, wav.len()).await?;

    let report = format!(r#"{{"url":"{url}"}}"#);
    let upload =
        s.gw.upload("report.json", "application/json", report.as_bytes(), None)
            .await?;
    let report_url = upload.data()["file"]["url"].as_str().unwrap();
    let response = s.gw.raw(Method::GET, report_url, &[]).await?;
    assert_eq!(response.bytes().await?.as_ref(), report.as_bytes());
    let response =
        s.gw.raw(Method::GET, report_url, &[("range", "bytes=0-4")])
            .await?;
    assert_part(response, &report.as_bytes()[..5], 0, report.len()).await?;

    s.finish().await?;
    server.abort();
    Ok(())
}
