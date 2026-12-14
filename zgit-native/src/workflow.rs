use crate::{
    git::{Repo, State, line},
    graph::Commit,
    ipc::Prompt,
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Target {
    pub remote: String,
    pub branch: String,
}
impl Target {
    pub(crate) fn name(&self) -> String {
        format!("{}/{}", self.remote, self.branch)
    }
}
#[derive(Clone)]
pub(crate) struct PushPlan {
    pub source: String,
    pub head: String,
    pub target: Target,
    pub commits: Vec<Commit>,
    pub count: usize,
    url_ids: Vec<[u8; 32]>,
    pub behind: bool,
    pub base: Option<String>,
    pub set_upstream: bool,
    pub(crate) fingerprint: [u8; 32],
}
impl PushPlan {
    pub(crate) fn can_push(&self) -> bool {
        (self.count > 0 || self.base.is_none() || self.multiple_urls()) && !self.behind
    }
    pub(crate) fn multiple_urls(&self) -> bool {
        self.url_ids.len() > 1
    }
    pub(crate) fn url_notice(&self) -> Option<String> {
        self.multiple_urls().then(|| format!(msg!(push_multiple_urls), self.url_ids.len()))
    }
    pub(crate) fn count_label(&self) -> String {
        if self.count == 1 {
            msg!(push_one).into()
        } else {
            format!(msg!(push_count), self.count)
        }
    }
    pub(crate) fn route(&self) -> String {
        format!("{} → {}", self.source, self.target.name())
    }
    pub(crate) fn confirmation(&self) -> String {
        let mut text = format!("{}\n{}  ·  {}", self.route(), self.count_label(), &self.head[..8]);
        if let Some(notice) = self.url_notice() {
            text.push_str(&format!("\n{notice}"));
        }
        if self.base.is_none() {
            text.push_str(&format!("\n{}", msg!(new_target)));
        }
        if self.set_upstream {
            text.push_str(&format!("\n{}", msg!(push_sets_upstream)));
        }
        text
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum PushResult {
    Created,
    Updated,
    Current,
    Synced,
    Multiple(String),
    TrackingWarning(String),
}

impl PushResult {
    fn from_output(plan: &PushPlan, output: crate::git::GitOutput) -> Result<Self> {
        let destination = format!("refs/heads/{}", plan.target.branch);
        let text = String::from_utf8_lossy(&output.stdout);
        let mut address = None;
        let mut results = text.lines().filter_map(|line| {
            if let Some(url) = line.strip_prefix("To ") {
                address = Some(<[u8; 32]>::from(Sha256::digest(url.as_bytes())));
                return None;
            }
            let mut fields = line.splitn(3, '\t');
            let (flag, pair, summary) = (fields.next()?, fields.next()?, fields.next()?);
            if pair.split_once(':').is_none_or(|(_, name)| name != destination) {
                return None;
            }
            let status = match flag {
                "!" => Err(msg!(push_failed)),
                "*" => Ok(Self::Created),
                "=" => Ok(Self::Current),
                " " if summary
                    .split_once("..")
                    .is_some_and(|(old, _)| !old.is_empty() && plan.base.as_ref().is_some_and(|base| base.starts_with(old))) =>
                {
                    Ok(Self::Updated)
                }
                " " | "+" => Ok(Self::Synced),
                _ => Err(msg!(push_unconfirmed)),
            };
            Some((address.take(), status))
        });
        if !plan.multiple_urls() {
            output.status?;
            return results
                .next()
                .map_or(Ok(Self::Synced), |(_, status)| status.map_err(|message| anyhow::anyhow!(message)));
        }
        let reports = results.collect::<Vec<_>>();
        let all_reported = reports.len() == plan.url_ids.len();
        let mut reports = reports.into_iter().peekable();
        let mut details = String::new();
        let mut complete = output.status.is_ok() && all_reported;
        for (index, id) in plan.url_ids.iter().enumerate() {
            let result = reports
                .next_if(|(address, _)| all_reported || address.as_ref() == Some(id))
                .map_or(Err(msg!(push_unconfirmed)), |(_, status)| status);
            complete &= result.is_ok();
            let title = result.map(|status| status.title()).unwrap_or_else(|message| message);
            details.push_str(&format!(msg!(push_url_result), index + 1, title));
        }
        ensure!(complete, "{}{}", msg!(push_incomplete), details);
        Ok(Self::Multiple(details))
    }
    pub(crate) fn title(&self) -> &'static str {
        match self {
            Self::Created => msg!(push_created),
            Self::Current => msg!(push_current),
            Self::TrackingWarning(_) => msg!(push_tracking_warning),
            Self::Updated | Self::Synced | Self::Multiple(_) => msg!(push_success),
        }
    }
    pub(crate) fn detail(&self, plan: &PushPlan) -> String {
        let tip = format!("{}  ·  {}", plan.route(), &plan.head[..8]);
        match self {
            Self::Updated if plan.count == 1 => format!(msg!(pushed_one), tip),
            Self::Updated => format!(msg!(pushed_count), tip, plan.count),
            Self::Multiple(details) => format!("{tip}{details}"),
            Self::TrackingWarning(details) => format!("{tip}{details}\n{}", msg!(push_result_tracking)),
            _ => tip,
        }
    }
}

pub(crate) struct PushTargets {
    pub source: String,
    pub remotes: Vec<String>,
    main: String,
    upstream: String,
}
impl PushTargets {
    fn tracking_target(&self) -> Option<Target> {
        let branch = self.upstream.strip_prefix("refs/heads/")?;
        self.remotes.contains(&self.main).then(|| Target {
            remote: self.main.clone(),
            branch: branch.into(),
        })
    }
    pub(crate) fn options(&self) -> Vec<Target> {
        let mut options: Vec<_> = self
            .remotes
            .iter()
            .map(|remote| Target {
                remote: remote.clone(),
                branch: self.source.clone(),
            })
            .collect();
        if let Some(t) = self.tracking_target().filter(|t| t.branch != self.source) {
            options.push(t);
        }
        options
    }
    pub(crate) fn parse(&self, name: &str) -> Result<Target> {
        let remote = self
            .remotes
            .iter()
            .filter(|s| name.starts_with(&format!("{s}/")))
            .max_by_key(|s| s.len())
            .context(msg!(invalid_upstream))?;
        Ok(Target {
            remote: remote.clone(),
            branch: name[remote.len() + 1..].to_owned(),
        })
    }
}

fn review_matches(review: &State, now: &State) -> bool {
    if review.head != now.head
        || review.branch != now.branch
        || review.operation != now.operation
        || review.staged.len() != now.staged.len()
    {
        return false;
    }
    let mut files = review.staged.iter().collect::<Vec<_>>();
    files.sort_by_key(|f| &f.path);
    let mut staged = now.staged.iter().collect::<Vec<_>>();
    staged.sort_by_key(|f| &f.path);
    files == staged
}
impl Repo {
    pub(crate) fn stage_tracked(&self, review: &State, selection: Option<&BTreeSet<PathBuf>>) -> Result<()> {
        let now = self.status()?;
        let tracked = |s: &State| {
            let mut files = s.work.iter().filter(|f| f.kind != "?").cloned().collect::<Vec<_>>();
            files.sort_by(|a, b| a.path.cmp(&b.path));
            files
        };
        let files = tracked(review);
        ensure!(
            !files.is_empty() && review_matches(review, &now) && files == tracked(&now),
            msg!(file_status_changed_refresh_first)
        );
        let mut paths = Vec::new();
        for f in files.iter().filter(|f| selection.is_none_or(|paths| paths.contains(&f.path))) {
            paths.extend_from_slice(&crate::platform::filesystem::git_bytes(&f.path)?);
            paths.push(0);
        }
        ensure!(!paths.is_empty(), msg!(commit_pending));
        let cmd = self.cmd(&["add", "-u", "--pathspec-from-file=-", "--pathspec-file-nul"])?;
        self.write(cmd, &paths)?;
        Ok(())
    }
    fn prepare_changelist(&self, review: &State, selected: &BTreeSet<PathBuf>, index: &Path) -> Result<()> {
        let run = |args: &[&str], input: &[u8]| {
            let mut cmd = self.cmd(args)?;
            cmd.env("GIT_INDEX_FILE", index);
            self.write(cmd, input)
        };
        let base = if review.head == "(initial)" { "--empty" } else { &review.head };
        run(&["read-tree", base], &[])?;
        let mut entries = Vec::new();
        for f in review.staged.iter().filter(|f| selected.contains(&f.path)) {
            let (_, mode) = f.modes.split_once(' ').context(msg!(commit_stale))?;
            let mode = if f.kind == "D" { "0" } else { mode };
            entries.extend_from_slice(format!("{mode} {}\t", f.new).as_bytes());
            entries.extend_from_slice(&crate::platform::filesystem::git_bytes(&f.path)?);
            entries.push(0);
        }
        run(&["update-index", "-z", "--index-info"], &entries)?;
        let names = run(&["diff", "--cached", "--no-renames", "--name-only", "-z", "--"], &[])?;
        let changed = names.split(|b| *b == 0).filter(|p| !p.is_empty()).collect::<BTreeSet<_>>();
        ensure!(
            changed.len() == selected.len()
                && selected
                    .iter()
                    .all(|p| crate::platform::filesystem::git_bytes(p).is_ok_and(|bytes| changed.contains(bytes.as_ref()))),
            msg!(commit_stale)
        );
        Ok(())
    }

    pub(crate) fn commit_review(
        &self,
        review: &State,
        message: &str,
        amend: bool,
        selection: Option<&BTreeSet<PathBuf>>,
    ) -> Result<String> {
        ensure!(!message.trim().is_empty(), msg!(commit_empty));
        ensure!(
            amend || !review.staged.is_empty() || review.operation == msg!(merge),
            msg!(commit_pending)
        );
        ensure!(review.conflicts.is_empty(), msg!(review_conflicts));
        let now = self.status()?;
        ensure!(now.conflicts.is_empty() && review_matches(review, &now), msg!(commit_stale));
        ensure!(selection.is_none() || review.operation.is_empty(), msg!(list_operation));
        ensure!(selection.is_none_or(|paths| amend || !paths.is_empty()), msg!(commit_pending));
        let mut cmd = self.cmd(&["commit", "-F", "-"])?;
        let isolated;
        let _lock;
        let tree = if let Some(paths) = selection {
            _lock = self.lock_index()?;
            isolated = tempfile::tempdir_in(&self.trusted()?.dir)?;
            let index = isolated.path().join("index");
            self.prepare_changelist(review, paths, &index)?;
            cmd.env("GIT_INDEX_FILE", index);
            None
        } else {
            Some(self.index_tree()?)
        };
        if amend {
            cmd.arg("--amend");
        }
        let latest = self.status()?;
        ensure!(
            latest.conflicts.is_empty()
                && review_matches(review, &latest)
                && match tree {
                    Some(tree) => tree == self.index_tree()?,
                    None => true,
                },
            msg!(commit_stale)
        );
        self.write(cmd, message.as_bytes())?;
        Ok(self
            .value(&["rev-parse", "--verify", "HEAD"])
            .unwrap_or_else(|_| msg!(commit).into()))
    }

    pub(crate) fn value(&self, args: &[&str]) -> Result<String> {
        let output = self.read(args, &[])?;
        let v = std::str::from_utf8(line(&output))?;
        ensure!(!v.chars().any(char::is_control), msg!(commit_limit));
        Ok(v.to_owned())
    }
    pub(crate) fn push_targets(&self) -> Result<PushTargets> {
        let source = self
            .value(&["symbolic-ref", "--quiet", "HEAD"])
            .context(msg!(push_detached))?
            .strip_prefix("refs/heads/")
            .context(msg!(push_detached))?
            .to_owned();
        let names = self.read(&["remote"], &[])?;
        let remotes = std::str::from_utf8(&names)?.lines().map(String::from).collect::<Vec<_>>();
        ensure!(!remotes.is_empty(), msg!(no_target));
        let main = self.value(&["config", "--default=", "--get", &format!("branch.{source}.remote")])?;
        let upstream = self.value(&["config", "--default=", "--get", &format!("branch.{source}.merge")])?;
        Ok(PushTargets {
            source,
            remotes,
            main,
            upstream,
        })
    }
    pub(crate) fn plan(&self, chosen: Option<Target>) -> Result<PushPlan> {
        self.plan_for(&self.push_targets()?, chosen)
    }
    pub(crate) fn plan_for(&self, targets: &PushTargets, chosen: Option<Target>) -> Result<PushPlan> {
        let PushTargets {
            source,
            remotes,
            main,
            upstream,
        } = targets;
        let head = self
            .value(&["rev-parse", "--verify", &format!("refs/heads/{source}")])
            .context(msg!(push_detached))?;
        ensure!(head.len() == 40 && head.bytes().all(|c| c.is_ascii_hexdigit()), msg!(push_detached));
        let set_upstream = upstream.is_empty() && main.is_empty();
        let target = if let Some(t) = chosen {
            t
        } else if set_upstream {
            Target {
                remote: remotes.iter().find(|n| n.as_str() == "origin").unwrap_or(&remotes[0]).clone(),
                branch: source.clone(),
            }
        } else {
            targets.tracking_target().context(msg!(invalid_upstream))?
        };
        ensure!(
            remotes.contains(&target.remote)
                && !target.remote.starts_with('-')
                && !target.branch.starts_with('-')
                && !target.branch.is_empty(),
            msg!(invalid_upstream)
        );
        let dest = format!("refs/heads/{}", target.branch);
        self.read(&["check-ref-format", &dest], &[]).context(msg!(invalid_upstream))?;
        let urls = self.read(&["remote", "get-url", "--push", "--all", &target.remote], &[])?;
        let mirror = self.value(&[
            "config",
            "--bool",
            "--default=false",
            "--get",
            &format!("remote.{}.mirror", target.remote),
        ])?;
        ensure!(mirror == "false", msg!(push_mirror));
        let mut url_ids = Vec::new();
        for url in line(&urls).split(|&b| b == b'\n') {
            ensure!(!url.is_empty(), msg!(push_url_missing));
            url_ids.push(Sha256::digest(url).into());
        }
        let fingerprint = Sha256::digest([urls.as_slice(), b"\0", main.as_bytes(), b"\0", upstream.as_bytes()].concat()).into();
        let tracking = format!("refs/remotes/{}", target.name());
        let refs = self.read(&["for-each-ref", "--format=%(refname)%00%(objectname)", &tracking], &[])?;
        let base = std::str::from_utf8(&refs)?
            .lines()
            .filter_map(|l| l.split_once('\0'))
            .find(|(name, _)| *name == tracking)
            .map(|(_, id)| id.to_string());
        let (args, behind) = if let Some(oid) = &base {
            let behind = self.value(&["rev-list", "--count", &format!("{head}..{oid}")])? != "0";
            (vec![format!("{oid}..{head}")], behind)
        } else {
            (vec![head.clone(), "--not".into(), format!("--remotes={}", target.remote)], false)
        };
        let range = args.iter().map(String::as_str).collect::<Vec<_>>();
        let count = self.value(&[&["rev-list", "--count"][..], range.as_slice()].concat())?.parse()?;
        let mut log = vec![
            "log",
            "--no-show-signature",
            "--topo-order",
            "-256",
            "-z",
            "--format=%H%x00%P%x00%s%x00%an%x00%as%x00%D",
        ];
        log.extend(args.iter().map(String::as_str));
        let commits = crate::graph::parse_log(&self.read(&log, &[])?)?;

        Ok(PushPlan {
            source: source.clone(),
            head,
            target,
            commits,
            count,
            url_ids,
            behind,
            base,
            set_upstream,
            fingerprint,
        })
    }
    pub(crate) fn push_review(&self, plan: &PushPlan, prompts: async_channel::Sender<Prompt>) -> Result<PushResult> {
        let latest = self.plan(Some(plan.target.clone()))?;
        ensure!(
            latest.source == plan.source
                && latest.head == plan.head
                && latest.base == plan.base
                && latest.fingerprint == plan.fingerprint
                && latest.count == plan.count
                && latest.commits.iter().map(|c| &c.id).eq(plan.commits.iter().map(|c| &c.id)),
            msg!(target_changed)
        );
        ensure!(!latest.behind, msg!(push_diverged));
        ensure!(latest.can_push(), msg!(push_empty));
        let spec = format!("{}:refs/heads/{}", plan.head, plan.target.branch);
        let cmd = self.cmd(&[
            "push",
            "--porcelain",
            "--no-follow-tags",
            "--recurse-submodules=no",
            "--",
            &plan.target.remote,
            &spec,
        ])?;
        let output = self.interactive_output(cmd, true, prompts, &std::env::current_exe()?)?;
        let result = PushResult::from_output(plan, output)?;
        if plan.set_upstream {
            let set = self.cmd(&[
                "branch",
                "--set-upstream-to",
                &format!("refs/remotes/{}", plan.target.name()),
                "--",
                &plan.source,
            ]);
            if set.and_then(|cmd| self.write(cmd, &[])).is_err() {
                return Ok(PushResult::TrackingWarning(match result {
                    PushResult::Multiple(details) => details,
                    _ => String::new(),
                }));
            }
        }
        Ok(result)
    }
}
