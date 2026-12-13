use std::path::Path;
use std::sync::Arc;

use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    CommitObserver, WorkspaceMutations,
    contracts::{EditMutation, ExactEdit, MutationCommand, MutationContext, MutationOutcome},
};
use super::{contracts::GuardedPath, io};

/// Runs `action` at one commit point of the lane.
struct At<F>(F);

struct BeforeTarget<F: Fn(usize, &Path) + Send + Sync>(F);
impl<F: Fn(usize, &Path) + Send + Sync> CommitObserver for BeforeTarget<F> {
    fn before_target(&self, index: usize, target: &Path) {
        (self.0)(index, target);
    }
}

impl<F: Fn(&Path) + Send + Sync> CommitObserver for At<(Point, F)> {
    fn before_replace(&self, target: &Path) {
        if matches!(self.0.0, Point::BeforeReplace) {
            (self.0.1)(target);
        }
    }
}

enum Point {
    BeforeReplace,
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[tokio::test]
async fn batch_retains_first_commit_and_reports_second_external_change() {
    let root = std::env::temp_dir().join(format!("butler-k1b-partial-{}", Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("first.txt"), b"before-one").unwrap();
    std::fs::write(root.join("second.txt"), b"before-two").unwrap();
    let owner = WorkspaceMutations::observed(Arc::new(BeforeTarget(|index, path: &Path| {
        if index == 1 {
            std::fs::write(path, b"outside-change").unwrap();
        }
    })));
    let commands = [
        ("first.txt", "before-one", "after-one"),
        ("second.txt", "before-two", "after-two"),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (path, before, after))| ExactEdit {
        index,
        path: path.into(),
        old_text: before.into(),
        new_text: after.into(),
        start_line: None,
        expected_sha256: Some(sha(before.as_bytes())),
    })
    .collect();
    let command = MutationCommand::Edit(EditMutation {
        context: MutationContext {
            allowed_folders: Vec::new(),
            butler_data: root.clone(),
            root: root.clone(),
            path_form: crate::workspace::PathForm::RelativeOrAbsolute,
            installation_root: None,
            protected_roots: Vec::new(),
        },
        edits: commands,
        batch: true,
    });
    let (outcome, _) = owner.submit(command).unwrap().await.unwrap().unwrap();
    let MutationOutcome::Batch(result) = outcome else {
        panic!("batch outcome")
    };
    assert_eq!(result.error, Some("partial_apply"));
    assert_eq!(result.applied.len(), 1);
    assert_eq!(result.applied[0].committed.path, "first.txt");
    assert_eq!(result.conflicting.len(), 1);
    assert_eq!(result.conflicting[0].error, "external_change_conflict");
    assert_eq!(std::fs::read(root.join("first.txt")).unwrap(), b"after-one");
    assert_eq!(
        std::fs::read(root.join("second.txt")).unwrap(),
        b"outside-change"
    );
    owner.close().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Race: an external writer between the check and the exclusive create keeps
/// its bytes, and the temporary file is cleaned up. A parent swapped once, or
/// toggled around the last check, never carries the write out of its folder,
/// and a link swapped in after admission never carries it into another
/// consented folder.
// test-category: race
#[test]
fn exclusive_create_race_keeps_external_bytes_and_cleans_temp() {
    sync_failure_and_link_fallback();
    let root = std::env::temp_dir().join(format!("butler-k1b-create-race-{}", Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let root = butler_platform::secure_fs::canonicalize(&root).unwrap();
    let absolute = root.join("target.txt");
    let snapshot = io::observe(
        GuardedPath {
            read_scope: None,
            public: "target.txt".into(),
            absolute: absolute.clone(),
            real: absolute.clone(),
        },
        io::Parent::MustExist,
    )
    .unwrap();
    let prepared = io::prepare(
        snapshot,
        b"ours".to_vec(),
        None,
        io::Replacement::RequiresExpectedDigest,
    )
    .unwrap();
    let external = At((Point::BeforeReplace, |path: &Path| {
        std::fs::write(path, b"external").unwrap();
    }));
    let failure = io::commit(prepared, &external).unwrap_err();
    assert_eq!(failure.error, "external_change_conflict");
    assert_eq!(std::fs::read(&absolute).unwrap(), b"external");
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    let snapshot = io::observe(
        GuardedPath {
            read_scope: None,
            public: "target.txt".into(),
            absolute: absolute.clone(),
            real: absolute.clone(),
        },
        io::Parent::MustExist,
    )
    .unwrap();
    let prepared =
        io::prepare(snapshot, b"ours".to_vec(), None, io::Replacement::Unguarded).unwrap();
    let external = At((Point::BeforeReplace, |path: &Path| {
        std::fs::write(path, b"new-editor-save").unwrap();
    }));
    let failure = io::commit(prepared, &external).expect_err("late editor save must win");
    assert_eq!(failure.error, "external_change_conflict");
    assert_eq!(std::fs::read(&absolute).unwrap(), b"new-editor-save");
    assert_parent_swap_is_contained(&root);
    std::fs::remove_dir_all(root).unwrap();
    assert_toggled_parent_is_contained();
    assert_swap_into_other_folder_is_refused();
}

// A parent swapped after the guard admitted the path never carries the write away.
fn assert_parent_swap_is_contained(root: &Path) {
    let parent = root.join("parent");
    let elsewhere = root.join("elsewhere");
    std::fs::create_dir(&parent).unwrap();
    std::fs::create_dir(&elsewhere).unwrap();
    let snapshot = io::observe(
        GuardedPath {
            read_scope: None,
            public: "parent/target.txt".into(),
            absolute: parent.join("target.txt"),
            real: parent.join("target.txt"),
        },
        io::Parent::MustExist,
    )
    .unwrap();
    let prepared =
        io::prepare(snapshot, b"ours".to_vec(), None, io::Replacement::Unguarded).unwrap();
    let swapped = std::sync::atomic::AtomicBool::new(false);
    let swap = At((Point::BeforeReplace, |_: &Path| {
        if std::fs::rename(&parent, root.join("moved")).is_ok() {
            swapped.store(true, std::sync::atomic::Ordering::SeqCst);
            butler_platform::secure_fs::symlink(&elsewhere, &parent).unwrap();
        }
    }));
    let result = io::commit(prepared, &swap);
    if swapped.load(std::sync::atomic::Ordering::SeqCst) {
        let failure = result.expect_err("a swapped parent refuses the write");
        assert_eq!(failure.error, "external_change_conflict");
        assert_eq!(std::fs::read_dir(root.join("moved")).unwrap().count(), 0);
    } else {
        // The commit holds the parent: it cannot be swapped, so the write stays in it.
        assert!(result.expect("a held parent keeps the write").created);
        assert_eq!(std::fs::read(parent.join("target.txt")).unwrap(), b"ours");
        assert_eq!(std::fs::read_dir(&parent).unwrap().count(), 1);
    }
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[tokio::test]
async fn close_drains_running_and_queued_mutations_after_callers_drop() {
    let root = std::env::temp_dir().join(format!("butler-k1b-drain-{}", Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("first.txt"), b"one").unwrap();
    std::fs::write(root.join("second.txt"), b"two").unwrap();
    let context = || MutationContext {
        allowed_folders: Vec::new(),
        butler_data: root.clone(),
        root: root.clone(),
        path_form: crate::workspace::PathForm::RelativeOrAbsolute,
        installation_root: None,
        protected_roots: Vec::new(),
    };
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let release_rx = std::sync::Mutex::new(release_rx);
    let first = MutationCommand::Edit(EditMutation {
        context: context(),
        batch: true,
        edits: [("first.txt", "one", "three"), ("second.txt", "two", "four")]
            .into_iter()
            .enumerate()
            .map(|(index, (path, old, new))| ExactEdit {
                index,
                path: path.into(),
                old_text: old.into(),
                new_text: new.into(),
                start_line: None,
                expected_sha256: Some(sha(old.as_bytes())),
            })
            .collect(),
    });
    let started_tx = std::sync::Mutex::new(started_tx);
    let owner = WorkspaceMutations::observed(Arc::new(BeforeTarget(move |index, _: &Path| {
        if index == 0 {
            started_tx.lock().unwrap().send(()).unwrap();
            release_rx.lock().unwrap().recv().unwrap();
        }
    })));
    drop(owner.submit(first).unwrap());
    tokio::task::spawn_blocking(move || started_rx.recv().unwrap())
        .await
        .unwrap();
    let queued = MutationCommand::Write(super::contracts::WriteMutation {
        context: context(),
        path: "queued.txt".into(),
        content: "queued".into(),
        overwrite: false,
        create_parents: false,
        expected_sha256: None,
    });
    drop(owner.submit(queued).unwrap());
    assert_eq!(owner.active_count(), 2);
    let closing = owner.clone();
    let join = tokio::spawn(async move { closing.close().await });
    let close_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
    loop {
        if owner.inner.state.lock().closing {
            break;
        }
        assert!(
            tokio::time::Instant::now() < close_deadline,
            "close did not stop admission"
        );
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    let rejected = MutationCommand::Write(super::contracts::WriteMutation {
        context: context(),
        path: "rejected.txt".into(),
        content: "no".into(),
        overwrite: false,
        create_parents: false,
        expected_sha256: None,
    });
    assert!(
        matches!(owner.submit(rejected), Err(error) if error.code() == "workspace_mutations_closed")
    );
    release_tx.send(()).unwrap();
    join.await.unwrap();
    assert_eq!(owner.active_count(), 0);
    assert_eq!(std::fs::read(root.join("first.txt")).unwrap(), b"three");
    assert_eq!(std::fs::read(root.join("second.txt")).unwrap(), b"four");
    assert_eq!(std::fs::read(root.join("queued.txt")).unwrap(), b"queued");
    assert!(!root.join("rejected.txt").exists());
    std::fs::remove_dir_all(root).unwrap();
}

fn sync_failure_and_link_fallback() {
    struct SyncFailure;
    impl CommitObserver for SyncFailure {
        fn sync_temporary(&self, _: &std::fs::File) -> std::io::Result<()> {
            Err(std::io::ErrorKind::Other.into())
        }
    }
    struct NoLinks(bool);
    impl CommitObserver for NoLinks {
        fn link(
            &self,
            dir: &butler_platform::secure_fs::AnchoredDir,
            _: &std::ffi::OsStr,
            name: &std::ffi::OsStr,
        ) -> std::io::Result<()> {
            if self.0 {
                std::fs::write(dir.path().join(name), b"peer").unwrap();
            }
            Err(std::io::ErrorKind::Unsupported.into())
        }
    }
    let root = std::env::temp_dir().join(format!("workspace-sync-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let root = butler_platform::secure_fs::canonicalize(&root).unwrap();
    let target = root.join("new.txt");
    let prepare = || {
        let before = io::observe(
            GuardedPath {
                read_scope: None,
                public: "new.txt".into(),
                absolute: target.clone(),
                real: target.clone(),
            },
            io::Parent::MustExist,
        )
        .unwrap();
        io::prepare(
            before,
            b"complete bytes".to_vec(),
            None,
            io::Replacement::Unguarded,
        )
        .unwrap()
    };
    assert!(
        io::commit(prepare(), &SyncFailure).is_err(),
        "sync failure must abort publication"
    );
    assert!(!target.exists());
    let committed =
        io::commit(prepare(), &NoLinks(false)).expect("unsupported links need create_new fallback");
    assert!(committed.created);
    assert_eq!(std::fs::read(&target).unwrap(), b"complete bytes");
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    std::fs::remove_file(&target).unwrap();
    let failure = io::commit(prepare(), &NoLinks(true)).unwrap_err();
    assert_eq!(failure.error, "external_change_conflict");
    assert_eq!(std::fs::read(&target).unwrap(), b"peer");
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    std::fs::remove_dir_all(root).unwrap();
}

/// Moves the parent aside and links `elsewhere` in its place before the
/// temporary exists, restores it before the last check and swaps it again at
/// publish, recording whether the filesystem allowed each swap.
struct Toggle {
    parent: std::path::PathBuf,
    moved: std::path::PathBuf,
    elsewhere: std::path::PathBuf,
    swaps: std::sync::Mutex<Vec<bool>>,
}

impl Toggle {
    fn swap(&self) {
        let renamed = std::fs::rename(&self.parent, &self.moved).is_ok();
        self.swaps.lock().unwrap().push(renamed);
        if renamed {
            butler_platform::secure_fs::symlink(&self.elsewhere, &self.parent).unwrap();
        }
    }

    fn restore(&self) {
        if self.swaps.lock().unwrap().last() != Some(&true) {
            return;
        }
        std::fs::remove_file(&self.parent).unwrap();
        std::fs::rename(&self.moved, &self.parent).unwrap();
    }
}

impl CommitObserver for Toggle {
    fn before_replace(&self, _: &Path) {
        self.swap();
    }
    fn sync_temporary(&self, file: &std::fs::File) -> std::io::Result<()> {
        file.sync_all()?;
        self.restore();
        Ok(())
    }
    fn link(
        &self,
        dir: &butler_platform::secure_fs::AnchoredDir,
        temporary: &std::ffi::OsStr,
        name: &std::ffi::OsStr,
    ) -> std::io::Result<()> {
        self.swap();
        dir.hard_link(temporary, name)
    }
}

// A parent toggled between a link and the real folder around the last check
// never carries a contained write out of the admitted folder.
fn assert_toggled_parent_is_contained() {
    let base = std::env::temp_dir().join(format!("butler-anchored-{}", Uuid::new_v4()));
    let (root, data) = (base.join("root"), base.join("data"));
    std::fs::create_dir_all(root.join("parent")).unwrap();
    std::fs::create_dir_all(root.join("elsewhere")).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let root = butler_platform::secure_fs::canonicalize(&root).unwrap();
    let toggle = Toggle {
        parent: root.join("parent"),
        moved: root.join("moved"),
        elsewhere: root.join("elsewhere"),
        swaps: std::sync::Mutex::default(),
    };
    let target = toggle.parent.join("target.txt");
    let snapshot = io::observe(
        GuardedPath {
            read_scope: Some(Arc::new((root.clone(), data))),
            public: "parent/target.txt".into(),
            absolute: target.clone(),
            real: target.clone(),
        },
        io::Parent::MustExist,
    )
    .unwrap();
    let prepared =
        io::prepare(snapshot, b"ours".to_vec(), None, io::Replacement::Unguarded).unwrap();
    let committed = io::commit(prepared, &toggle).expect("the anchored folder receives the write");
    assert!(committed.created);
    let swaps = toggle.swaps.lock().unwrap().clone();
    assert!(
        matches!(swaps.as_slice(), [true, true] | [false, false]),
        "both swaps behave alike: {swaps:?}"
    );
    // A swapped parent was moved aside with the write; a refused one kept it in place.
    let landed = if swaps[0] {
        &toggle.moved
    } else {
        &toggle.parent
    };
    assert_eq!(std::fs::read(landed.join("target.txt")).unwrap(), b"ours");
    assert_eq!(
        std::fs::read_dir(landed).unwrap().count(),
        1,
        "temporary removed"
    );
    assert_eq!(std::fs::read_dir(&toggle.elsewhere).unwrap().count(), 0);
    std::fs::remove_dir_all(base).unwrap();
}

// A directory in the admitted folder swapped for a link into another consented
// folder (or out of a grant into the folder around it) after admission: the
// write is rooted at the narrowest folder holding the admitted path and refused.
fn assert_swap_into_other_folder_is_refused() {
    let base = std::env::temp_dir().join(format!("butler-swap-{}", Uuid::new_v4()));
    for dir in ["workspace", "data", "a/inner", "a/other", "b/sub"] {
        std::fs::create_dir_all(base.join(dir)).unwrap();
    }
    let base = butler_platform::secure_fs::canonicalize(&base).unwrap();
    let (a, b) = (base.join("a"), base.join("b"));
    let alias = butler_platform::secure_fs::fixture_links::directory_alias;
    alias(&b.join("sub"), &a.join("sub")).unwrap();
    alias(&a.join("other"), &a.join("inner").join("sub")).unwrap();
    for (folders, path) in [
        (vec![a.clone(), b.clone()], a.join("sub/new.txt")),
        (
            vec![a.clone(), a.join("inner")],
            a.join("inner/sub/new.txt"),
        ),
    ] {
        let command = MutationCommand::Write(super::contracts::WriteMutation {
            context: MutationContext {
                allowed_folders: folders,
                butler_data: base.join("data"),
                root: base.join("workspace"),
                path_form: crate::workspace::PathForm::Contained,
                installation_root: None,
                protected_roots: Vec::new(),
            },
            path: path.to_string_lossy().into_owned(),
            content: "swapped".into(),
            overwrite: false,
            create_parents: false,
            expected_sha256: None,
        });
        let Ok(Err(MutationOutcome::Write(Err(failure)))) = super::guard::prepare(command) else {
            panic!(
                "a write through a swapped link is refused: {}",
                path.display()
            );
        };
        assert_eq!(failure.error, "parent_escape", "{}", path.display());
    }
    std::fs::remove_dir_all(base).unwrap();
}
