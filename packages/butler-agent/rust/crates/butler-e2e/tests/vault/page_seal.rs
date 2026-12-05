use std::fs;

use super::{Fixture, Folder, Outcome, contains, password};
use butler_memory::cognition::{SealedText, read_sealed_text, write_sealed_text};
use butler_vault::vault::{ProductVault, shared};

// test-category: security
#[test]
fn page_is_sealed_on_disk_and_reads_back_when_the_vault_is_active() -> Outcome {
    butler_e2e::gate!();
    let folder = Folder::new()?;
    let root = folder.path();
    let path = root.join("page.md");
    let text = "Standing page with private facts.\n";
    shared(root).switch_with_password(&password(), None, || Ok(Vec::new()))?;

    assert!(write_sealed_text(root, &path, text)?);
    let bytes = fs::read(&path)?;
    assert!(ProductVault::is_sealed_blob(&bytes));
    assert!(!contains(&bytes, text.as_bytes()));
    assert!(matches!(read_sealed_text(root, &path)?, SealedText::Text(read) if read == text));
    Ok(())
}

// test-category: security
#[test]
fn locked_vault_reads_nothing_and_writes_nothing() -> Outcome {
    butler_e2e::gate!();
    let fixture = Fixture::new()?;
    let root = fixture.folder.path();
    let path = root.join("page.md");
    let sealed = fixture
        .vault
        .seal_blob(b"Standing page with private facts.\n")?;
    fs::write(&path, &sealed)?;
    shared(root).write_marker("password", 0)?;

    assert!(matches!(read_sealed_text(root, &path)?, SealedText::Locked));
    assert!(!write_sealed_text(root, &path, "Replacement page")?);
    assert_eq!(fs::read(&path)?, sealed);
    Ok(())
}

// test-category: security
#[test]
fn no_vault_keeps_plain_text_and_plain_pages_stay_readable_after_a_vault_appears() -> Outcome {
    butler_e2e::gate!();
    let folder = Folder::new()?;
    let root = folder.path();
    let path = root.join("page.md");
    let text = "Standing page with private facts.\n";

    assert!(write_sealed_text(root, &path, text)?);
    assert_eq!(fs::read(&path)?, text.as_bytes());
    shared(root).switch_with_password(&password(), None, || Ok(Vec::new()))?;
    assert!(matches!(read_sealed_text(root, &path)?, SealedText::Text(read) if read == text));
    Ok(())
}
