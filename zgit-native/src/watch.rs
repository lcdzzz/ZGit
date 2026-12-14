use crate::git::Repo;
use anyhow::Result;
use notify::{RecommendedWatcher, RecursiveMode::Recursive, Watcher};
use std::path::Path;

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Default)]
pub(crate) struct Batch {
    pub full: bool,
    pub paths: BTreeSet<PathBuf>,
}
impl Batch {
    fn add(&mut self, path: &Path, root: &Path, dirs: &[PathBuf]) {
        if self.full {
            return;
        }
        for dir in dirs {
            if let Ok(rel) = path.strip_prefix(dir) {
                self.full = rel.as_os_str().is_empty()
                    || [
                        "index",
                        "HEAD",
                        "refs",
                        "packed-refs",
                        "reftable",
                        "config.worktree",
                        "MERGE_HEAD",
                        "CHERRY_PICK_HEAD",
                        "REVERT_HEAD",
                        "rebase-merge",
                        "rebase-apply",
                        "config",
                        "info/exclude",
                        "info/attributes",
                    ]
                    .iter()
                    .any(|s| rel.starts_with(s));
                return;
            }
        }
        let Ok(rel) = path.strip_prefix(root) else {
            self.full = true;
            return;
        };
        if rel.as_os_str().is_empty()
            || rel.starts_with(".git")
            || matches!(
                rel.file_name().and_then(|s| s.to_str()),
                Some(".gitignore" | ".gitattributes" | ".gitmodules")
            )
            || self.paths.len() >= 64
        {
            self.full = true;
        } else {
            self.paths.insert(rel.to_owned());
        }
    }
}
pub(crate) struct Subscription {
    _watcher: RecommendedWatcher,
    reconciliation: Option<tokio::task::JoinHandle<()>>,
}
impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(task) = self.reconciliation.take() {
            task.abort();
        }
    }
}

pub(crate) fn subscribe(repo: &Repo, tx: async_channel::Sender<()>, pending: Arc<Mutex<Batch>>) -> Result<Subscription> {
    let layout = repo.trusted()?;
    let dirs = [layout.dir.clone(), layout.common.clone()];
    let watch_paths = dirs.clone();
    let root = repo.root.clone();
    let recovery = (tx.clone(), pending.clone());
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let mut batch = pending.lock().unwrap_or_else(|e| e.into_inner());
        match event {
            Ok(e) if !e.need_rescan() && !e.paths.is_empty() => {
                if matches!(e.kind, notify::EventKind::Modify(notify::event::ModifyKind::Name(_)))
                    && e.paths.iter().any(|p| !dirs.iter().any(|d| p.starts_with(d)))
                {
                    batch.full = true;
                }
                for path in &e.paths {
                    batch.add(path, &root, &dirs)
                }
            }
            _ => batch.full = true,
        }
        if batch.full || !batch.paths.is_empty() {
            let _ = tx.try_send(());
        }
    })?;
    watcher.watch(&repo.root, Recursive)?;
    for dir in &watch_paths {
        if !dir.starts_with(&repo.root) && !dir.starts_with(layout.common.join("worktrees")) {
            watcher.watch(dir, Recursive)?;
        }
    }
    let reconciliation = crate::platform::RECONCILE.map(|delay| {
        crate::git::IO.spawn(async move {
            let (tx, pending) = recovery;
            loop {
                tokio::time::sleep(delay).await;
                pending.lock().unwrap_or_else(|e| e.into_inner()).full = true;
                if tx.is_closed() {
                    break;
                }
                let _ = tx.try_send(());
            }
        })
    });
    Ok(Subscription {
        _watcher: watcher,
        reconciliation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn large_batches_request_a_full_scan() {
        let root = Path::new("root");
        let mut batch = Batch::default();
        for i in 0..100 {
            batch.add(&root.join(format!("file{i}")), root, &[]);
        }
        assert!(batch.full);
        assert_eq!(batch.paths.len(), 64);
    }
    #[test]
    fn batch_ignores_objects_and_scans_again_on_metadata_changes() {
        let root = Path::new("fixture");
        let dirs = [root.join(".git")];
        let mut batch = Batch::default();
        for name in [".git/objects/ab/12", "src/main.rs", "src/main.rs"] {
            batch.add(&root.join(name), root, &dirs);
        }
        assert!(!batch.full);
        assert_eq!(batch.paths, BTreeSet::from([PathBuf::from("src/main.rs")]));
        batch.add(&root.join(".git/refs/heads/main"), root, &dirs);
        assert!(batch.full);
        for name in [
            "sub/.gitignore",
            ".git/index",
            ".git/HEAD",
            "sub/.gitattributes",
            ".git/reftable/tables.list",
            ".git/config.worktree",
        ] {
            let mut test = Batch::default();
            test.add(&root.join(name), root, &dirs);
            assert!(test.full);
        }
    }
}
