use parking_lot::{RwLock, RwLockReadGuard, RwLockWriteGuard};

static REPLACING: RwLock<()> = RwLock::new(());

/// A read sees the files before or after a replacement, never during one.
/// Recursive so a save waiting for one screen does not hold up the next.
pub(super) fn whole() -> RwLockReadGuard<'static, ()> {
    REPLACING.read_recursive()
}

/// Hold only while canonical files are replaced, never across a scan, a render
/// or an await. This lock is not reentrant.
pub(super) fn replace() -> RwLockWriteGuard<'static, ()> {
    REPLACING.write()
}
