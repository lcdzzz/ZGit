use crate::{
    diff::{Patch, load, regular, text},
    git::{Repo, State, display},
    merge::Resolution,
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, path::Path};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Position {
    pub branch: String,
    pub head: String,
}
impl From<&State> for Position {
    fn from(s: &State) -> Self {
        Self {
            branch: s.branch.clone(),
            head: s.head.clone(),
        }
    }
}
impl Position {
    pub(crate) fn protected(&self) -> bool {
        matches!(self.branch.as_str(), "master" | "main" | "stable")
    }
}

pub(crate) struct Replacement {
    pub original: Resolution,
    pub next: String,
    pub position: Position,
}
impl Replacement {
    pub(crate) fn preview(&self) -> Result<String> {
        use std::fmt::Write;
        let patch = crate::diff::compare(Path::new("preview"), text(&self.original.current)?, &self.next)?;
        let mut out = String::new();
        for row in patch.rows.iter().filter(|r| r.hunk != 0) {
            writeln!(&mut out, "{} {:>5}  {}", row.sign, row.number, row.content.trim_end_matches('\n'))?;
            if out.len() > 64 * 1024 {
                out.push_str(msg!(preview_short));
                break;
            }
        }
        Ok(out)
    }
}

pub(crate) struct Entry {
    pub id: String,
    pub title: String,
    pub key: String,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum StashAction {
    Apply,
    Pop,
    Drop,
    Branch,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum BranchAction {
    New,
    Rename,
    Delete,
    Track,
    Merge,
    Rebase,
}

impl Repo {
    pub(crate) fn guard(&self, pos: &Position) -> Result<State> {
        let now = self.status()?;
        ensure!(
            Position::from(&now) == *pos && now.operation.is_empty() && now.conflicts.is_empty(),
            msg!(repository_state_changed_refresh_first)
        );
        Ok(now)
    }
    fn checked_tip(&self, reference: &str, tip: &str) -> Result<()> {
        ensure!(
            tip.len() == 40
                && tip.bytes().all(|c| c.is_ascii_hexdigit())
                && self.value(&["rev-parse", "--verify", "--end-of-options", reference])? == tip,
            msg!(repository_state_changed_refresh_first)
        );
        Ok(())
    }
    fn current_file(&self, path: &Path) -> Result<Resolution> {
        let full = regular(&self.root, path)?;
        let entry = self.entry(path)?;
        ensure!(
            entry.starts_with(b"100644 ") || entry.starts_with(b"100755 "),
            msg!(select_a_regular_file)
        );
        let current = load(&full)?;
        let policy = self.policy(path)?.context(msg!(unsafe_text))?;
        ensure!(policy.accepts(&current), msg!(unsafe_text));
        text(&current)?;
        Ok(Resolution {
            path: path.into(),
            entries: entry,
            policy,
            current,
            identity: crate::platform::filesystem::identity(&full)?,
        })
    }
    pub(crate) fn rollback(&self, pos: Position, patch: &Patch, selected: &BTreeSet<usize>) -> Result<Replacement> {
        self.guard(&pos)?;
        let snap = patch.snap.as_ref().context(msg!(whole_file))?;
        let crate::diff::Source::Work { hash, identity } = snap.source else {
            anyhow::bail!(msg!(whole_file))
        };
        let original = self.current_file(&patch.path)?;
        ensure!(
            original.policy == snap.policy
                && original.entries == snap.entry
                && original.identity.mode == identity.mode
                && Sha256::digest(&original.current)[..] == hash,
            msg!(stale_selection)
        );
        let next = String::from_utf8(if selected.is_empty() {
            patch.render(selected)
        } else {
            patch.without(selected)
        })?;
        patch.check_bom(next.as_bytes())?;
        let next = original.policy.work_text(&original.current, next)?;
        ensure!(next.as_bytes() != original.current, msg!(select_a_change));
        Ok(Replacement {
            original,
            next,
            position: pos,
        })
    }
    pub(crate) fn historical_file(&self, pos: Position, path: &Path, blob: &str) -> Result<Replacement> {
        self.guard(&pos)?;
        let original = self.current_file(path)?;
        ensure!(blob.len() == 40 && blob.bytes().any(|b| b != b'0'), msg!(log_missing_file));
        let next = original.policy.work_text(&original.current, String::from_utf8(self.blob(blob)?)?)?;
        text(next.as_bytes())?;
        ensure!(next.as_bytes() != original.current, msg!(no_text_changes_to_show));
        Ok(Replacement {
            original,
            next,
            position: pos,
        })
    }
    pub(crate) fn replace_reviewed(&self, plan: &Replacement) -> Result<Replacement> {
        self.guard(&plan.position)?;
        let restored = self.replace_text(&plan.original, &plan.next)?;
        Ok(Replacement {
            original: restored,
            next: text(&plan.original.current)?.into(),
            position: plan.position.clone(),
        })
    }
    pub(crate) fn undo_commit(&self, pos: &Position) -> Result<()> {
        self.guard(pos)?;
        let parents = self.value(&["log", "-1", "--format=%P", "--no-show-signature", &pos.head, "--"])?;
        ensure!(
            parents.len() == 40 && parents.bytes().all(|b| b.is_ascii_hexdigit()),
            msg!(undo_blocked)
        );
        self.reset_staged(pos, &parents)
    }
    pub(crate) fn reset_staged(&self, pos: &Position, target: &str) -> Result<()> {
        let now = self.guard(pos)?;
        ensure!(now.staged.is_empty() && !pos.protected(), msg!(undo_blocked));
        let reference = self.value(&["symbolic-ref", "--quiet", "HEAD"])?;
        ensure!(reference == format!("refs/heads/{}", pos.branch), msg!(undo_blocked));
        ensure!(
            target.len() == 40 && target.bytes().all(|b| b.is_ascii_hexdigit()) && target != pos.head,
            msg!(invalid_history)
        );
        self.read(&["merge-base", "--is-ancestor", target, &pos.head], &[])
            .context(msg!(reset_ancestor))?;
        let range = format!("{target}..{}", pos.head);
        let count = self.value(&["rev-list", "--count", &range, "--"])?;
        ensure!(
            count == self.value(&["rev-list", "--count", &range, "--not", "--remotes", "--"])?,
            msg!(undo_published)
        );
        ensure!(self.guard(pos)?.staged.is_empty(), msg!(undo_blocked));
        self.write(
            self.cmd(&["update-ref", "--create-reflog", "-m", msg!(undo_log), &reference, target, &pos.head])?,
            &[],
        )?;
        Ok(())
    }
    pub(crate) fn records(&self, stash: bool) -> Result<Vec<Entry>> {
        let cmd = if stash { ["stash", "list"] } else { ["reflog", "show"] };
        let rows = self.read(&[cmd[0], cmd[1], "--no-show-signature", "-128", "--format=%H%x00%gd%x00%gs"], &[])?;
        let mut records = vec![];
        for row in rows.split(|b| *b == 10).filter(|r| !r.is_empty()) {
            let mut parts = row.splitn(3, |b| *b == 0);
            let id = display(parts.next().context(msg!(invalid_history))?);
            ensure!(id.len() == 40 && id.bytes().all(|c| c.is_ascii_hexdigit()), msg!(invalid_history));
            let key = display(parts.next().context(msg!(invalid_history))?);
            let subject = display(parts.next().context(msg!(invalid_history))?)
                .chars()
                .take(120)
                .collect::<String>();
            let title = format!("{}  ·  {}  {}", key, &id[..8], subject);
            records.push(Entry { id, key, title });
        }
        Ok(records)
    }
    pub(crate) fn stash_save(&self, pos: &Position, name: &str, untracked: bool, path: Option<&Path>) -> Result<()> {
        let state = self.guard(pos)?;
        let applies = |p: &Path| path.is_none_or(|f| f == p);
        ensure!(state.staged.iter().all(|f| applies(&f.path)), msg!(stash_other_staged));
        ensure!(
            state.staged.iter().any(|f| applies(&f.path)) || state.work.iter().any(|f| applies(&f.path) && (untracked || f.kind != "?")),
            msg!(select_a_change)
        );
        let mut cmd = self.cmd(&["--no-literal-pathspecs", "stash", "push"])?;
        if untracked {
            cmd.arg("--include-untracked");
        }
        if !name.is_empty() {
            cmd.args(["-m", name]);
        }
        if let Some(file) = path {
            let mut literal = std::ffi::OsString::from(":(literal)");
            literal.push(file);
            cmd.arg("--").arg(literal);
        }
        self.write(cmd, &[])?;
        Ok(())
    }
    pub(crate) fn stash_preview(&self, e: &Entry) -> Result<String> {
        self.checked_tip(&e.key, &e.id)?;
        let mut out = display(&self.read(
            &[
                "stash",
                "show",
                "--include-untracked",
                "--no-ext-diff",
                "--no-textconv",
                "--stat",
                "-p",
                &e.id,
            ],
            &[],
        )?);
        if out.len() > 65536 {
            out.truncate(out.floor_char_boundary(65536));
            out.push_str(msg!(preview_short));
        }
        Ok(out)
    }
    pub(crate) fn stash_change(&self, pos: &Position, e: &Entry, action: StashAction, name: &str) -> Result<()> {
        let now = self.guard(pos)?;
        ensure!(e.key.starts_with("stash@{"), msg!(invalid_history));
        self.checked_tip(&e.key, &e.id)?;
        if action == StashAction::Branch {
            ensure!(now.work.is_empty() && now.staged.is_empty(), msg!(log_clean));
            self.valid_branch(name)?;
            self.write(self.cmd(&["stash", "branch", name, &e.id])?, &[])?;
            return Ok(());
        }
        if action != StashAction::Drop {
            self.write(self.cmd(&["stash", "apply", &e.id])?, &[])?;
        }
        if action != StashAction::Apply {
            self.checked_tip(&e.key, &e.id)?;
            self.write(self.cmd(&["stash", "drop", &e.key])?, &[])?;
        }
        Ok(())
    }
    fn valid_branch(&self, name: &str) -> Result<()> {
        ensure!(
            !name.is_empty() && !name.starts_with('-') && self.value(&["check-ref-format", "--branch", name])? == name,
            msg!(enter_a_valid_name)
        );
        Ok(())
    }
    pub(crate) fn change_branch(&self, pos: &Position, reference: &str, tip: &str, action: BranchAction, name: &str) -> Result<()> {
        let now = self.guard(pos)?;
        let local = reference.strip_prefix("refs/heads/");
        ensure!(local.is_some() || reference.starts_with("refs/remotes/"), msg!(invalid_history));
        self.checked_tip(reference, tip)?;
        let cmd = match action {
            BranchAction::New => {
                self.valid_branch(name)?;
                self.cmd(&["branch", "--", name, tip])?
            }
            BranchAction::Rename | BranchAction::Delete => {
                let old = local.context(msg!(enter_a_local_branch_name))?;
                ensure!(!matches!(old, "main" | "master" | "stable"), msg!(branch_protected));
                if action == BranchAction::Rename {
                    self.valid_branch(name)?;
                    self.cmd(&["branch", "-m", "--", old, name])?
                } else {
                    ensure!(old != now.branch, msg!(branch_protected));
                    self.read(&["merge-base", "--is-ancestor", tip, &pos.head], &[])
                        .context(msg!(branch_not_merged))?;
                    self.cmd(&["branch", "-d", "--", old])?
                }
            }
            BranchAction::Track => {
                ensure!(reference.starts_with("refs/remotes/"), msg!(invalid_upstream));
                self.cmd(&["branch", &format!("--set-upstream-to={reference}"), "--", &pos.branch])?
            }
            BranchAction::Merge | BranchAction::Rebase => {
                ensure!(now.work.is_empty() && now.staged.is_empty(), msg!(log_clean));
                if action == BranchAction::Merge {
                    self.cmd(&["merge", "--no-edit", tip])?
                } else {
                    ensure!(!pos.protected(), msg!(branch_protected));
                    self.cmd(&["rebase", tip])?
                }
            }
        };
        self.write(cmd, &[])?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum UpdateMethod {
    FastForward,
    Merge,
    Rebase,
}

pub(crate) struct Update {
    pub position: Position,
    pub upstream: String,
    pub tip: String,
    pub incoming: usize,
    pub outgoing: usize,
    pub preview: String,
    pub dirty: bool,
}
impl Repo {
    pub(crate) fn fetch_update(
        &self,
        pos: &Position,
        upstream: &str,
        prompts: async_channel::Sender<crate::ipc::Prompt>,
    ) -> Result<Update> {
        let now = self.guard(pos)?;
        ensure!(!upstream.is_empty() && now.upstream == upstream, msg!(invalid_upstream));
        let remote = self.value(&["config", "--get", &format!("branch.{}.remote", pos.branch)])?;
        let merge = self.value(&["config", "--get", &format!("branch.{}.merge", pos.branch)])?;
        ensure!(
            !remote.starts_with('-')
                && !remote.is_empty()
                && merge.starts_with("refs/heads/")
                && format!("{remote}/{}", &merge[11..]) == upstream
                && self.value(&["remote", "get-url", "--", &remote]).is_ok(),
            msg!(invalid_upstream)
        );
        let cmd = self.cmd(&["fetch", "--no-tags", "--no-recurse-submodules", "--", &remote, &merge])?;
        self.interactive(cmd, true, prompts, &std::env::current_exe()?)?;
        let plan = self.update_plan(pos, upstream)?;
        self.checked_tip("FETCH_HEAD", &plan.tip)?;
        Ok(plan)
    }
    pub(crate) fn update_plan(&self, pos: &Position, upstream: &str) -> Result<Update> {
        let now = self.guard(pos)?;
        ensure!(!upstream.is_empty() && now.upstream == upstream, msg!(invalid_upstream));
        let tip = self.value(&["rev-parse", "--verify", "@{upstream}^{commit}"])?;
        let range = format!("{}..{tip}", pos.head);
        let incoming = self.value(&["rev-list", "--count", &range, "--"])?.parse()?;
        let outgoing = self
            .value(&["rev-list", "--count", &format!("{tip}..{}", pos.head), "--"])?
            .parse()?;
        let mut preview = String::new();
        if incoming > 0 {
            let log = self.read(&["log", "--no-show-signature", "-50", "--format=%h  %an  %s", &range, "--"], &[])?;
            let stat = self.read(
                &[
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--stat=96,66,100",
                    &format!("{}...{tip}", pos.head),
                    "--",
                ],
                &[],
            )?;
            preview = format!(
                "{}\n{}",
                display(&log[..log.len().min(32768)]),
                display(&stat[..stat.len().min(32768)])
            );
            if incoming > 50 || log.len() > 32768 || stat.len() > 32768 {
                preview.push_str(msg!(preview_short));
            }
        }
        Ok(Update {
            position: pos.clone(),
            upstream: upstream.into(),
            tip,
            incoming,
            outgoing,
            preview,
            dirty: !now.staged.is_empty() || now.work.iter().any(|f| f.kind != "?"),
        })
    }
    pub(crate) fn integrate(&self, plan: &Update, method: UpdateMethod) -> Result<()> {
        let now = self.guard(&plan.position)?;
        ensure!(
            plan.incoming > 0 && now.upstream == plan.upstream,
            msg!(repository_state_changed_refresh_first)
        );
        self.checked_tip("@{upstream}", &plan.tip)?;
        let dirty = !now.staged.is_empty() || now.work.iter().any(|f| f.kind != "?");
        ensure!(dirty == plan.dirty && now.staged.is_empty(), msg!(update_staged));
        let stash = if dirty { "--autostash" } else { "--no-autostash" };
        let cmd = match method {
            UpdateMethod::FastForward => self.cmd(&["merge", "--ff-only", stash, &plan.tip])?,
            UpdateMethod::Merge => self.cmd(&["merge", "--ff", "--no-edit", stash, &plan.tip])?,
            UpdateMethod::Rebase => {
                ensure!(!plan.position.protected(), msg!(branch_protected));
                self.cmd(&["rebase", stash, &plan.tip])?
            }
        };
        self.write(cmd, &[])?;
        ensure!(self.status()?.conflicts.is_empty(), msg!(review_conflicts));
        Ok(())
    }
}
