use crate::{
    actions::Position,
    git::{Repo, State, label},
    ipc::Prompt,
    workflow::PushPlan,
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub(crate) const MAX_ROOTS: usize = 64;
pub(crate) const PREVIEW_LIMIT: usize = 128 * 1024;

#[derive(Debug, PartialEq)]
pub(crate) struct Summary {
    pub position: Position,
    pub upstream: String,
    pub tracking: Option<(usize, usize)>,
    pub counts: [usize; 3],
    pub operation: String,
}

impl From<&State> for Summary {
    fn from(s: &State) -> Self {
        Self {
            position: s.into(),
            upstream: s.upstream.clone(),
            tracking: s.tracking,
            counts: [s.staged.len(), s.work.len(), s.conflicts.len()],
            operation: s.operation.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Operation {
    Fetch,
    Create,
    Switch,
    Commit(bool),
    Push,
}

impl Operation {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Fetch => msg!(fetch),
            Self::Create => msg!(new_branch),
            Self::Switch => msg!(switch),
            Self::Commit(false) => msg!(commit),
            Self::Commit(true) => msg!(commit_push),
            Self::Push => msg!(ws_push),
        }
    }
}

#[derive(PartialEq)]
pub(crate) struct Plan {
    pub text: String,
    key: [u8; 32],
    remote: Option<String>,
}

pub(crate) struct Request {
    pub op: Operation,
    pub value: String,
}

pub(crate) struct Outcome {
    pub commit: Option<String>,
    pub message: String,
}

impl Request {
    fn inspect(&self, repo: &Repo, state: &State) -> Result<(Plan, Option<PushPlan>)> {
        use std::fmt::Write;
        let mut text = format!("{}\n  {}  {}\n", label(&repo.root), state.branch, state.head);
        let mut digest = Sha256::new();
        let mut push = None;
        let mut fetch_remote = None;
        if self.op != Operation::Fetch {
            ensure!(state.operation.is_empty() && state.conflicts.is_empty(), msg!(ws_blocked));
        }
        match self.op {
            Operation::Fetch => {
                let remote = repo.value(&["config", "--default=origin", "--get", &format!("branch.{}.remote", state.branch)])?;
                ensure!(
                    !remote.starts_with('-') && !remote.is_empty() && remote != ".",
                    msg!(invalid_upstream)
                );
                digest.update(repo.read(&["remote", "get-url", &remote], &[])?);
                writeln!(text, "  {} → {}", msg!(fetch), remote)?;
                fetch_remote = Some(remote);
            }
            Operation::Create | Operation::Switch => {
                ensure!(state.staged.is_empty() && state.work.is_empty(), msg!(ws_clean));
                ensure!(state.head.len() == 40, msg!(cannot_verify_head));
                let name = self.value.as_str();
                ensure!(
                    !name.starts_with('-') && !name.is_empty() && name != "HEAD",
                    msg!(enter_a_valid_name)
                );
                let reference = format!("refs/heads/{name}");
                repo.read(&["check-ref-format", &reference], &[])?;
                let tip = if self.op == Operation::Switch {
                    repo.value(&["rev-parse", "--verify", "--end-of-options", &reference])?
                } else {
                    ensure!(
                        repo.read(&["for-each-ref", "--count=1", &reference], &[])?.is_empty(),
                        msg!(ws_exists)
                    );
                    state.head.clone()
                };
                writeln!(text, "  {} → {name}  {tip}", self.op.title())?;
            }
            Operation::Commit(_) => {
                ensure!(self.value.len() <= PREVIEW_LIMIT, msg!(ws_limit));
                ensure!(!self.value.trim().is_empty(), msg!(commit_empty));
                ensure!(!state.staged.is_empty(), msg!(commit_pending));
                for file in &state.staged {
                    for bytes in [
                        crate::platform::filesystem::git_bytes(&file.path)?.as_ref(),
                        file.new.as_bytes(),
                        file.old.as_bytes(),
                        file.modes.as_bytes(),
                    ] {
                        digest.update(bytes);
                        digest.update([0]);
                    }
                    writeln!(text, "  {}  {}", file.kind, label(&file.path))?;
                    ensure!(text.len() <= PREVIEW_LIMIT, msg!(ws_limit));
                }
                digest.update(self.value.as_bytes());
            }
            Operation::Push => {
                let p = repo.plan(None)?;
                ensure!(!p.behind, msg!(push_diverged));
                ensure!(
                    p.base.is_some() && !p.set_upstream && p.count == p.commits.len(),
                    msg!(ws_push_ready)
                );
                ensure!(p.can_push(), msg!(push_empty));
                ensure!(p.source == state.branch && p.head == state.head, msg!(target_changed));
                digest.update(p.fingerprint);
                digest.update(p.base.as_deref().unwrap_or_default());
                writeln!(text, "  {}", format_args!(msg!(ws_target), p.source, p.target.name(), p.count))?;
                if let Some(notice) = p.url_notice() {
                    writeln!(text, "  {notice}")?;
                    ensure!(text.len() <= PREVIEW_LIMIT, msg!(ws_limit));
                }
                for commit in &p.commits {
                    writeln!(text, "  {}  {}", commit.id, label(Path::new(&commit.title)))?;
                    ensure!(text.len() <= PREVIEW_LIMIT, msg!(ws_limit));
                }
                push = Some(p);
            }
        }
        Ok((
            Plan {
                text,
                key: digest.finalize().into(),
                remote: fetch_remote,
            },
            push,
        ))
    }

    pub(crate) fn prepare(&self, repo: &Repo, expected: Option<&str>) -> Result<Plan> {
        let state = repo.status()?;
        ensure!(expected.is_none_or(|id| id == state.head), msg!(target_changed));
        Ok(self.inspect(repo, &state)?.0)
    }

    pub(crate) fn apply(&self, repo: &Repo, plan: &Plan, prompts: async_channel::Sender<Prompt>) -> Result<Outcome> {
        repo.serial(true, || {
            let now = repo.status()?;
            let (verified, push) = self.inspect(repo, &now)?;
            ensure!(&verified == plan, msg!(repository_state_changed_refresh_first));
            match self.op {
                Operation::Fetch => {
                    let remote = verified.remote.context(msg!(invalid_upstream))?;
                    repo.interactive(
                        repo.cmd(&["fetch", "--no-recurse-submodules", "--jobs=1", "--", &remote])?,
                        true,
                        prompts,
                        &std::env::current_exe()?,
                    )?;
                }
                Operation::Create => {
                    repo.write(
                        repo.cmd(&[
                            "switch",
                            "--no-overwrite-ignore",
                            "--no-recurse-submodules",
                            "-c",
                            &self.value,
                            &now.head,
                        ])?,
                        &[],
                    )?;
                }
                Operation::Switch => {
                    repo.write(
                        repo.cmd(&[
                            "switch",
                            "--no-overwrite-ignore",
                            "--no-recurse-submodules",
                            "--no-guess",
                            "--",
                            &self.value,
                        ])?,
                        &[],
                    )?;
                }
                Operation::Commit(_) => {
                    let paths = now.staged.iter().map(|file| file.path.clone()).collect();
                    let id = repo.commit_review(&now, &self.value, false, Some(&paths))?;
                    return Ok(Outcome {
                        message: format!(msg!(ws_committed), id),
                        commit: Some(id),
                    });
                }
                Operation::Push => {
                    let plan = push.context(msg!(target_changed))?;
                    let result = repo.push_review(&plan, prompts)?;
                    return Ok(Outcome {
                        commit: None,
                        message: format!("{}  ·  {}", result.title(), result.detail(&plan)),
                    });
                }
            }
            Ok(Outcome {
                commit: None,
                message: format!(msg!(ws_done_action), self.op.title()),
            })
        })
    }
}

fn validate(roots: &[PathBuf]) -> Result<()> {
    ensure!((1..=MAX_ROOTS).contains(&roots.len()), msg!(ws_invalid));
    let mut unique = BTreeSet::new();
    for root in roots {
        ensure!(
            root.is_absolute()
                && root.as_os_str().len() <= 131068
                && root.to_str().is_some_and(|s| !s.contains('\0'))
                && unique.insert(root),
            msg!(ws_invalid)
        );
    }
    Ok(())
}

const CONFIG_LIMIT: usize = 512 * 1024;

pub(crate) fn save(file: &Path, roots: &[PathBuf]) -> Result<()> {
    validate(roots)?;
    let bytes = serde_json::to_vec_pretty(&serde_json::json!({"version":1,"roots":roots}))?;
    ensure!(bytes.len() <= CONFIG_LIMIT, msg!(ws_invalid));
    let mut tmp = tempfile::NamedTempFile::new_in(file.parent().context(msg!(invalid_path))?)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(file)?;
    Ok(())
}

pub(crate) fn load(file: &Path) -> Result<Vec<PathBuf>> {
    let handle = crate::platform::filesystem::open(file)?;
    ensure!(handle.metadata()?.is_file(), msg!(ws_invalid));
    let mut data = Vec::new();
    handle.take(CONFIG_LIMIT as u64 + 1).read_to_end(&mut data)?;
    ensure!(data.len() <= CONFIG_LIMIT, msg!(ws_invalid));
    let mut v: serde_json::Value = serde_json::from_slice(&data)?;
    ensure!(v["version"] == 1 && v["roots"].is_array(), msg!(ws_invalid));
    let roots: Vec<PathBuf> = serde_json::from_value(v["roots"].take())?;
    validate(&roots)?;
    Ok(roots)
}
