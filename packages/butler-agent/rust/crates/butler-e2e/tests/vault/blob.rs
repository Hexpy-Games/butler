use super::{Fixture, Folder, Outcome, contains, password};
use butler_vault::vault::{ProductVault, VaultError, shared};

// test-category: security
#[test]
fn blob_round_trips() -> Outcome {
    butler_e2e::gate!();
    let folder = Folder::new()?;
    let vault = shared(folder.path());
    vault.switch_with_password(&password(), None, || Ok(Vec::new()))?;
    let large = vec![0xa5; 64 * 1024];
    for plain in [b"".as_slice(), b"small blob".as_slice(), large.as_slice()] {
        assert_eq!(vault.open_blob(&vault.seal_blob(plain)?)?, plain);
    }
    Ok(())
}

// test-category: security
#[test]
fn sealed_blob_has_an_age_header_and_hides_plaintext() -> Outcome {
    butler_e2e::gate!();
    let folder = Folder::new()?;
    let vault = shared(folder.path());
    vault.switch_with_password(&password(), None, || Ok(Vec::new()))?;
    let marker = b"0123456789abcdefghijklmnopqrstuv";
    let sealed = vault.seal_blob(marker)?;
    assert!(ProductVault::is_sealed_blob(&sealed));
    assert!(!contains(&sealed, marker));
    Ok(())
}

// test-category: security
#[test]
fn another_device_key_cannot_open_the_blob() -> Outcome {
    butler_e2e::gate!();
    let first = Folder::new()?;
    let second = Folder::new()?;
    let vault = shared(first.path());
    let other = shared(second.path());
    vault.switch_with_password(&password(), None, || Ok(Vec::new()))?;
    other.switch_with_password(&password(), None, || Ok(Vec::new()))?;
    let sealed = vault.seal_blob(b"device blob")?;
    assert!(matches!(other.open_blob(&sealed), Err(VaultError::Refused)));
    Ok(())
}

// test-category: security
#[test]
fn blob_operations_distinguish_absent_and_locked_vaults() -> Outcome {
    butler_e2e::gate!();
    let empty = Folder::new()?;
    let absent = shared(empty.path());
    assert!(matches!(absent.seal_blob(b""), Err(VaultError::Absent)));
    assert!(matches!(absent.open_blob(b""), Err(VaultError::Absent)));

    let fixture = Fixture::new()?;
    let locked = shared(fixture.folder.path());
    assert!(matches!(locked.seal_blob(b""), Err(VaultError::Locked)));
    assert!(matches!(locked.open_blob(b""), Err(VaultError::Locked)));
    Ok(())
}
