use crate::platform::{Identity, filesystem};
use crate::{
    diff::{load, regular, text},
    git::{Repo, display},
    panel,
};
use anyhow::{Result, ensure};
use serde_json::json;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub(crate) struct Resolution {
    pub path: PathBuf,
    pub entries: Vec<u8>,
    pub current: Vec<u8>,
    pub identity: Identity,
    pub policy: crate::diff::TextPolicy,
}
pub(crate) struct Conflict {
    pub original: Resolution,
    pub sides: [Option<String>; 3],
    pub operation: String,
    pub magic: Option<String>,
    width: usize,
}
impl Conflict {
    pub(crate) fn edit(&self) -> Option<String> {
        let (a, b) = if self.operation == msg!(rebase) {
            (msg!(upstream_target), msg!(replaying_commit))
        } else {
            (msg!(current_version), msg!(incoming_version))
        };
        panel::show(
            json!({"kind":"merge","title":self.original.path.to_string_lossy(),"left":a,"right":b,"label":msg!(result),
        "detail":msg!(merge_instructions),"a":self.sides[1],"b":self.sides[2],
        "value":display(&self.original.current),"width":self.width,"magic":self.magic,"ok":msg!(save_and_stage)}),
        )
    }
}
impl Repo {
    fn marker_width(&self, path: &Path) -> Result<usize> {
        let attrs = self.read(&["check-attr", "-z", "conflict-marker-size"], &[path])?;
        let width = attrs
            .split(|c| *c == 0)
            .nth(2)
            .and_then(|v| std::str::from_utf8(v).ok())
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(7);
        Ok(width)
    }
    pub(crate) fn stage_resolution(&self, path: &Path) -> Result<()> {
        let c = self.conflict(path, String::new())?;
        self.resolve(&c.original)
    }
    pub(crate) fn conflict(&self, path: &Path, operation: String) -> Result<Conflict> {
        let entries = self.entry(path)?;
        let full = regular(&self.root, path)?;
        let mut sides = [None, None, None];
        for rec in entries.split(|c| *c == 0).filter(|s| !s.is_empty()) {
            let header = std::str::from_utf8(rec.split(|c| *c == 9).next().unwrap())?;
            let f: Vec<_> = header.split(' ').collect();
            ensure!(
                f.len() == 3 && matches!(f[0], "100644" | "100755"),
                msg!(special_file_resolve_it_in_git)
            );
            let stage = f[2].parse::<usize>()?;
            ensure!((1..=3).contains(&stage), msg!(the_conflict_changed_refresh));
            sides[stage - 1] = Some(text(&self.blob(f[1])?)?.to_owned());
        }
        ensure!(sides[1].is_some() && sides[2].is_some(), msg!(conflict_missing_side));
        let current = load(&full)?;
        text(&current)?;
        let policy = self.policy(path)?.ok_or_else(|| anyhow::anyhow!(msg!(unsafe_text)))?;
        ensure!(policy.accepts(&current), msg!(unsafe_text));
        for side in sides.iter_mut().flatten() {
            *side = policy.work_text(&current, std::mem::take(side))?;
        }
        let original = Resolution {
            policy,
            path: path.into(),
            entries,
            current,
            identity: filesystem::identity(&full)?,
        };
        let magic = if let [Some(base), Some(a), Some(b)] = &sides {
            self.auto_merge(base, a, b).ok()
        } else {
            None
        };
        Ok(Conflict {
            original,
            sides,
            operation,
            magic,
            width: self.marker_width(path)?,
        })
    }
    pub(crate) fn auto_merge(&self, base: &str, a: &str, b: &str) -> Result<String> {
        let dir = tempfile::tempdir()?;
        let mut cmd = self.cmd(&["merge-file", "--stdout", "--diff3", "--"])?;
        for (name, content) in [("current", a), ("base", base), ("incoming", b)] {
            let p = dir.path().join(name);
            fs::write(&p, content)?;
            cmd.arg(p);
        }
        Ok(text(&self.write(cmd, &[])?)?.into())
    }
    fn verify(&self, r: &Resolution) -> Result<PathBuf> {
        let full = regular(&self.root, &r.path)?;
        ensure!(
            self.policy(&r.path)? == Some(r.policy)
                && self.entry(&r.path)? == r.entries
                && filesystem::identity(&full)? == r.identity
                && load(&full)? == r.current,
            msg!(the_conflict_or_file_changed_review)
        );
        Ok(full)
    }
    pub(crate) fn save(&self, r: &Resolution, result: &str) -> Result<Resolution> {
        text(result.as_bytes())?;
        ensure!(
            crate::blocks::resolved(result, self.marker_width(&r.path)?),
            msg!(resolve_all_conflict_markers)
        );
        self.replace_text(r, result)
    }
    pub(crate) fn replace_text(&self, r: &Resolution, result: &str) -> Result<Resolution> {
        text(result.as_bytes())?;
        ensure!(r.policy.accepts(result.as_bytes()), msg!(unsafe_text));
        let full = regular(&self.root, &r.path)?;
        let mut tmp = tempfile::Builder::new()
            .prefix(".zgit-result-")
            .tempfile_in(full.parent().unwrap())?;
        let rope = ropey::Rope::from_str(result);
        rope.write_to(&mut tmp)?;
        tmp.flush()?;
        tmp.as_file().sync_all()?;
        if let Err(e) = self.verify(r) {
            let (_, copy) = tmp.keep()?;
            return Err(e.context(format!(msg!(review_the_proposed_result_at), copy.display())));
        }
        filesystem::replace(tmp, &full, &r.current)?;
        let identity = filesystem::identity(&full)?;
        ensure!(load(&full)? == result.as_bytes(), msg!(the_conflict_or_file_changed_review));
        Ok(Resolution {
            current: result.as_bytes().to_vec(),
            identity,
            ..r.clone()
        })
    }
    pub(crate) fn resolve(&self, r: &Resolution) -> Result<()> {
        ensure!(
            crate::blocks::resolved(text(&r.current)?, self.marker_width(&r.path)?),
            msg!(resolve_all_conflict_markers)
        );
        let mut cmd = self.cmd(&["add", "--"])?;
        cmd.arg(&r.path);
        self.update_locked(|| self.verify(r).map(|_| ()), cmd, &[])
    }
}
