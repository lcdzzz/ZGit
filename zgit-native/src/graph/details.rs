use super::*;
use gix::{
    bstr::BStr,
    diff::tree::{self, Visit, visit::Change},
    objs::TreeRefIter,
};
use std::ops::ControlFlow;

pub(crate) const FILE_LIMIT: usize = 2000;

#[derive(Default)]
pub(crate) struct Details {
    pub files: Vec<File>,
    pub message: String,
    pub truncated: bool,
    pub more: bool,
}

#[derive(Default)]
struct Changes {
    memory: crate::memory::WalkMemory,
    paths: tree::Recorder,
    details: Details,
    visited: usize,
    skip: usize,
}

impl Visit for Changes {
    fn pop_front_tracked_path_and_set_current(&mut self) {
        self.paths.pop_front_tracked_path_and_set_current()
    }
    fn push_back_tracked_path_component(&mut self, component: &BStr) {
        self.paths.push_back_tracked_path_component(component)
    }
    fn push_path_component(&mut self, component: &BStr) {
        self.paths.push_path_component(component)
    }
    fn pop_path_component(&mut self) {
        self.paths.pop_path_component()
    }
    fn visit(&mut self, change: Change) -> ControlFlow<()> {
        self.visited += 1;
        if self.visited > 100_000 || self.paths.path().len() > 4096 || self.visited.is_multiple_of(512) && self.memory.exceeded() {
            self.details.truncated = true;
            return ControlFlow::Break(());
        }
        if change.entry_mode().is_tree() {
            return ControlFlow::Continue(());
        }
        if self.skip > 0 {
            self.skip -= 1;
            return ControlFlow::Continue(());
        }
        if self.details.files.len() == FILE_LIMIT {
            self.details.more = true;
            self.details.truncated = true;
            return ControlFlow::Break(());
        }
        let zero = gix::ObjectId::null(gix::hash::Kind::Sha1);
        let (kind, before, after, old, new) = match change {
            Change::Addition { entry_mode, oid, .. } => ("A", 0, entry_mode.value(), zero, oid),
            Change::Deletion { entry_mode, oid, .. } => ("D", entry_mode.value(), 0, oid, zero),
            Change::Modification {
                previous_entry_mode,
                entry_mode,
                previous_oid,
                oid,
            } => ("M", previous_entry_mode.value(), entry_mode.value(), previous_oid, oid),
        };
        let Ok(path) = path(self.paths.path()) else {
            self.details.truncated = true;
            return ControlFlow::Continue(());
        };
        self.details.files.push(File {
            path,
            kind: kind.into(),
            old: old.to_string(),
            new: new.to_string(),
            modes: format!("{before:06o} {after:06o}"),
            partial: false,
        });
        ControlFlow::Continue(())
    }
}

impl Repo {
    pub(crate) fn details(&self, commit: &Commit, base: Option<&str>) -> Result<Details> {
        self.detail_page(commit, base, None, 0)
    }
    pub(crate) fn detail_page(&self, commit: &Commit, base: Option<&str>, base_file: Option<&File>, page: usize) -> Result<Details> {
        self.check()?;
        let repo = gix::open(&self.root)?;
        let get_commit = |id: &str| -> Result<_> {
            let oid = gix::ObjectId::from_hex(id.as_bytes())?;
            ensure!(repo.find_header(oid)?.size() <= 1 << 20, msg!(log_large_object));
            Ok(repo.find_commit(oid)?)
        };
        let get_tree = |commit: &gix::Commit<'_>| -> Result<_> {
            let oid = commit.tree_id()?.detach();
            ensure!(repo.find_header(oid)?.size() <= 4 << 20, msg!(log_large_object));
            Ok(repo.find_tree(oid)?)
        };
        let target = get_commit(&commit.id)?;
        if let Some(file) = &commit.followed
            && (base.is_none() || base_file.is_some())
        {
            let msg = target.message_raw()?;
            let mut change = file.clone();
            if let Some(left) = base_file {
                change.old = left.new.clone();
                let old_mode = left.modes.split_whitespace().next_back().context(msg!(invalid_history))?;
                let new_mode = file.modes.split_whitespace().next_back().context(msg!(invalid_history))?;
                change.modes = format!("{old_mode} {new_mode}");
                change.kind = if old_mode == "000000" {
                    "A"
                } else if new_mode == "000000" {
                    "D"
                } else if left.path != file.path {
                    "R"
                } else {
                    "M"
                }
                .into();
            }
            let unchanged = base_file.is_some_and(|f| {
                f.path == file.path
                    && f.new == file.new
                    && f.modes.split_whitespace().next_back() == file.modes.split_whitespace().next_back()
            });
            return Ok(Details {
                files: if unchanged { vec![] } else { vec![change] },
                message: display(&msg[..msg.len().min(8192)]).trim_end().to_owned(),
                ..Default::default()
            });
        }
        let right = get_tree(&target)?;
        let left = match base.or_else(|| commit.parents.first().map(String::as_str)) {
            Some(id) => get_tree(&get_commit(id)?)?,
            None => repo.empty_tree(),
        };
        let mut changes = Changes {
            skip: page.saturating_mul(FILE_LIMIT),
            ..Default::default()
        };
        let msg = target.message_raw()?;
        changes.details.message = display(&msg[..msg.len().min(8192)]).trim_end().to_owned();
        let result = gix::diff::tree(
            TreeRefIter::from_bytes(&left.data, left.id.kind()),
            TreeRefIter::from_bytes(&right.data, right.id.kind()),
            tree::State::default(),
            &repo.objects,
            &mut changes,
        );
        if !changes.details.truncated {
            result?;
        }
        changes.details.files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        Ok(changes.details)
    }
}
