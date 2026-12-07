//! OPEN-IN-APP: an Office file in the drawer is stored as a binary file (the App shows it as unsupported with save); without an original, "open in app" opens a marked copy only for verified content and reveals nothing otherwise; the copies go when the Agent stops.
use super::*;
use crate::attachment_types::{PDF, upload};
use butler_platform::secure_fs::{OWNER_ONLY, is_owner_only};
use butler_platform::{data_paths::TEMPORARY, download_mark};
use std::io::{Cursor, Write as _};

const DOCX_MAIN: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";
const XLSX_MAIN: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml";
const PPTX_MAIN: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml";
const DOCM_MAIN: &str = "application/vnd.ms-word.document.macroEnabled.main+xml";

/// A compound file whose second sector starts with `stream` (an HWP 5 `FileHeader`).
fn compound(stream: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];
    bytes.resize(512, 0);
    bytes.extend_from_slice(stream);
    bytes.resize(1024, 0);
    bytes
}

fn hwpx() -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("mimetype", stored).unwrap();
    zip.write_all(b"application/hwp+zip").unwrap();
    zip.start_file("Contents/section0.xml", stored).unwrap();
    zip.write_all(b"<hs:sec/>").unwrap();
    zip.finish().unwrap().into_inner()
}

/// An Office Open XML package whose main part has `main_type`.
fn package(main_type: &str, part: &str, extra: &[&str]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("[Content_Types].xml", options).unwrap();
    write!(zip, "<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Override PartName=\"/{part}\" ContentType=\"{main_type}\"/></Types>").unwrap();
    for name in std::iter::once(part).chain(extra.iter().copied()) {
        zip.start_file(name, options).unwrap();
        zip.write_all(b"<w:document/>").unwrap();
    }
    zip.finish().unwrap().into_inner()
}

async fn open(s: &Scenario, file_id: &str) -> Result<(u16, Value), HarnessError> {
    let reply =
        s.gw.post("/internal/opened-files", json!({"file_id": file_id}))
            .await?;
    let body = serde_json::from_str(&reply.text).unwrap_or(Value::Null);
    Ok((reply.status, body))
}

fn opened_dir(s: &Scenario) -> std::path::PathBuf {
    s.sandbox.data.join(TEMPORARY).join("opened-files")
}

#[tokio::test]
async fn office_file_opens_only_as_marked_allowlisted_copy() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("OPEN-IN-APP")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let docx = package(DOCX_MAIN, "word/document.xml", &[]);
    std::fs::write(
        setup.sandbox.chat_folder("general")?.join("plan.docx"),
        &docx,
    )?;
    let mut s = setup.start().await?;
    *script.steps.lock().unwrap() = [deliver("plan.docx", "Plan"), done()].into();
    let (_, turn) = run_turn(&s, &script, "Deliver the plan.").await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    // The drawer item is a binary file by its content: the App previews no text for it.
    let docs = documents(&s).await?;
    assert_eq!(docs.len(), 1, "{docs:?}");
    let file = &docs[0]["file"];
    assert_eq!(file["safe_name"], "plan.docx");
    assert_eq!(file["kind"], "generic", "{file}");
    let saved = s.gw.get(file["url"].as_str().unwrap()).await?;
    assert_eq!(saved.status, 200);
    // Without its original, the delivered file opens as its stored copy.
    std::fs::remove_file(s.sandbox.chat_folder("general")?.join("plan.docx"))?;

    assert_copy(
        &s,
        file["file_id"].as_str().unwrap(),
        "plan.docx",
        &docx,
        download_mark::supported(),
    )
    .await?;

    let allowed = [
        ("REPORT.DOCX", docx, "REPORT.docx"),
        (
            "deck.pptx",
            package(PPTX_MAIN, "ppt/presentation.xml", &[]),
            "deck.pptx",
        ),
        (
            "budget.xlsx",
            package(XLSX_MAIN, "xl/workbook.xml", &[]),
            "budget.xlsx",
        ),
        ("scan.pdf", PDF.to_vec(), "scan.pdf"),
        ("form.hwp", compound(b"HWP Document File"), "form.hwp"),
        ("form.hwpx", hwpx(), "form.hwpx"),
    ];
    for (name, bytes, copy) in &allowed {
        let copy = if download_mark::supported() {
            copy
        } else {
            name
        };
        check_upload(&s, name, bytes, copy, download_mark::supported()).await?;
    }
    let (status, _) = open(&s, "file-00000000-0000-0000-0000-000000000000").await?;
    assert_eq!(status, 404, "an unknown id opens nothing");
    let copies = std::fs::read_dir(opened_dir(&s)).map_or(0, Iterator::count);
    let expected = if download_mark::supported() {
        1 + allowed.len()
    } else {
        0
    };
    assert_eq!(copies, expected);
    s.restart().await?;
    assert!(!opened_dir(&s).exists(), "copies are removed on restart");
    server.abort();
    s.finish().await
}

async fn check_upload(
    s: &Scenario,
    name: &str,
    bytes: &[u8],
    copy: &str,
    may_open: bool,
) -> Result<(), HarnessError> {
    let attached = upload(s, name, "application/octet-stream", bytes).await?;
    assert_copy(
        s,
        attached["file_id"].as_str().unwrap(),
        copy,
        bytes,
        may_open,
    )
    .await
}

async fn assert_copy(
    s: &Scenario,
    file_id: &str,
    copy: &str,
    bytes: &[u8],
    may_open: bool,
) -> Result<(), HarnessError> {
    let (status, body) = open(s, file_id).await?;
    if !may_open {
        // With no original to show, content that may not open is never revealed.
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (404, Some("original_not_found")),
            "{copy}: {body}"
        );
        return Ok(());
    }
    assert_eq!(status, 201, "{copy}: {body}");
    assert_eq!(body["data"]["open"], may_open, "{copy}: {body}");
    let path = std::path::PathBuf::from(body["data"]["path"].as_str().unwrap());
    assert!(path.starts_with(opened_dir(s)), "{}", path.display());
    assert_eq!(path.file_name().unwrap(), copy);
    assert_eq!(
        std::fs::read(&path)?,
        bytes,
        "the copy holds all stored bytes"
    );
    if download_mark::supported() {
        assert!(
            download_mark::is_marked(&path)?,
            "{copy}: marked downloaded"
        );
    }
    assert_eq!(
        is_owner_only(&std::fs::metadata(&path)?),
        OWNER_ONLY.then_some(true),
        "{copy}: owner-only, never executable"
    );
    Ok(())
}

#[tokio::test]
async fn images_and_text_open_but_active_or_mismatched_files_never_do() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let s = Setup::new("OPEN-OR-REVEAL")?.start().await?;
    let allowed: &[(&str, &[u8])] = &[
        ("image.png", b"\x89PNG\r\n\x1a\nimage"),
        ("image.jpg", b"\xff\xd8\xffimage"),
        ("image.gif", b"GIF89aimage"),
        ("image.webp", b"RIFF\x04\x00\x00\x00WEBPimage"),
        ("notes.md", b"# Notes"),
    ];
    for (name, bytes) in allowed {
        check_upload(&s, name, bytes, name, true).await?;
    }
    let revealed = [
        ("renamed.docx", package(DOCM_MAIN, "word/document.xml", &[])),
        (
            "vba.docx",
            package(DOCX_MAIN, "word/document.xml", &["word/vbaProject.bin"]),
        ),
        ("sheet.docx", package(XLSX_MAIN, "xl/workbook.xml", &[])),
        ("legacy.hwp", compound(b"Microsoft Word document")),
        ("x.docx.exe", package(DOCX_MAIN, "word/document.xml", &[])),
        ("image.png", b"plain text".to_vec()),
        ("notes.txt", b"text\x00hidden".to_vec()),
        ("invalid.txt", vec![0xff, 0xfe]),
    ];
    for (name, bytes) in &revealed {
        check_upload(&s, name, bytes, name, false).await?;
    }
    s.finish().await
}
