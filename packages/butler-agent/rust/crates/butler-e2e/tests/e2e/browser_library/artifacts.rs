//! Artifact kinds share a listing, with server-side type and session filters across pages.
use super::{page, pages::all};
use butler_e2e::e2e::{HarnessError, scenario::Setup};
use serde_json::json;
use std::path::Path;

#[tokio::test]
async fn artifacts_filter_by_type_and_session_on_the_server() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("BROWSER-LIBRARY-ARTIFACTS")?.start().await?;
    s.agent.terminate().await?;
    let data = s.sandbox.data.clone();
    tokio::task::spawn_blocking(move || seed(&data))
        .await
        .unwrap();
    s.gw = s.agent.start_again().await?;

    let listing = "/library?kinds=doc,document,output";
    let facets = "/library/facets?kinds=doc,document,output";
    let (items, pages) = all(&s, listing).await?;
    let shots: Vec<_> = (1..=65).rev().map(|n| format!("shot-{n}.png")).collect();
    let others = [
        ("orphan.png", "document", "image"),
        ("plan.pdf", "document", "document"),
        ("published-page", "output", "page"),
        ("bundle.zip", "document", "other"),
        ("demo.mp4", "document", "video"),
        ("editable-doc", "doc", "document"),
        ("notes.md", "document", "document"),
        ("brief.html", "document", "page"),
    ];
    let expected: Vec<_> = others
        .into_iter()
        .chain(shots.iter().map(|id| (id.as_str(), "document", "image")))
        .collect();
    assert_eq!((items.len(), pages), (73, 2));
    for (item, (id, kind, artifact_type)) in items.iter().zip(&expected) {
        assert_eq!(item["id"], *id);
        assert_eq!(item["kind"], *kind);
        assert_eq!(item["type"], *artifact_type);
    }

    let (images, pages) = all(&s, &format!("{listing}&type=image&session=chat-a")).await?;
    assert_eq!((images.len(), pages), (65, 2));
    for (image, id) in images.iter().zip(&shots) {
        assert_eq!(image["id"], id.as_str());
    }

    let by_session = page(&s, &format!("{facets}&session=chat-a")).await?;
    assert_eq!(by_session["total"], 70);
    assert_eq!(
        by_session["types"],
        json!([
            {"type":"document","count":2}, {"type":"image","count":65}, {"type":"video","count":1},
            {"type":"page","count":1}, {"type":"other","count":1}
        ])
    );
    assert_eq!(
        by_session["sessions"],
        json!([
            {"id":"chat-a","title":"주간 보고","count":70}, {"id":"chat-b","title":"여행 계획","count":2}
        ])
    );
    let by_image = page(&s, &format!("{facets}&type=image")).await?;
    assert_eq!(
        by_image["sessions"],
        json!([{"id":"chat-a","title":"주간 보고","count":65}])
    );
    assert_eq!(by_image["types"], page(&s, facets).await?["types"]);

    for (query, kinds) in [
        ("kinds=doc,document", &["doc", "document"][..]),
        ("kind=output", &["output"][..]),
    ] {
        let (legacy, _) = all(&s, &format!("/library?{query}")).await?;
        let ids = legacy.iter().map(|item| item["id"].as_str().unwrap());
        let expected_ids = expected
            .iter()
            .filter(|(_, kind, _)| kinds.contains(kind))
            .map(|(id, _, _)| *id);
        assert!(ids.eq(expected_ids), "{query}");
    }
    assert!(
        page(&s, "/library/facets?kind=scrap")
            .await?
            .get("types")
            .is_none()
    );
    for path in [
        format!("{listing}&type=pdf"),
        format!("{facets}&type=image&session={}", "a".repeat(129)),
    ] {
        assert_eq!(s.gw.get(&path).await?.status, 400, "{path}");
    }
    s.finish().await
}

fn seed(data: &Path) {
    let db = butler_platform::sqlite::open(data.join("app-server/butler-client.sqlite")).unwrap();
    db.execute_batch("BEGIN;
        INSERT INTO chats(id,title,kind,created_at,updated_at) VALUES
          ('chat-a','주간 보고','chat','2026-10-01T00:00:00.000Z','2026-10-01T00:00:00.000Z'),
          ('chat-b','여행 계획','chat','2026-10-01T00:00:00.000Z','2026-10-01T00:00:00.000Z');
        WITH RECURSIVE shots(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM shots WHERE n<65),
        files(n,id,kind,mime,session) AS (
          SELECT n,'shot-'||n||'.png','document','image/png','chat-a' FROM shots
          UNION ALL VALUES
            (66,'brief.html','document','application/octet-stream','chat-a'),
            (67,'notes.md','document','text/plain','chat-a'),
            (68,'editable-doc','doc',NULL,'chat-a'),
            (69,'demo.mp4','document','video/mp4','chat-a'),
            (70,'bundle.zip','document','application/zip','chat-a'),
            (71,'published-page','output',NULL,'chat-b'),
            (72,'plan.pdf','document','application/pdf','chat-b'),
            (73,'orphan.png','document','image/png','sub-1')
        ), captured AS (
          SELECT *,strftime('%Y-%m-%dT%H:%M:%fZ','2026-10-01',printf('+%d seconds',n)) AS time FROM files
        )
        INSERT INTO browser_library(id,kind,title,url,payload,created_at)
        SELECT id,kind,id,'',
          json_patch(json_object('id',id,'kind',kind,'title',id,'url','','session',session,'capturedAt',time),
            CASE kind
              WHEN 'document' THEN json_object('file',json_object('mime_type',mime,'safe_name',id))
              WHEN 'output' THEN json_object('output',id)
              ELSE '{}' END),
          time FROM captured;
        COMMIT;").unwrap();
}
