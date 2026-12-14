use crate::platform::{ProcessTree, filesystem, process};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, LazyLock, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
    runtime::Runtime,
};

pub(crate) static IO: LazyLock<Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
});
pub(crate) static CPU: LazyLock<rayon::ThreadPool> = LazyLock::new(|| {
    rayon::ThreadPoolBuilder::new()
        .num_threads((std::thread::available_parallelism().map_or(4, usize::from) / 2).clamp(1, 4))
        .build()
        .unwrap()
});

pub(crate) fn display(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
pub(crate) fn path(bytes: &[u8]) -> Result<PathBuf> {
    let path = filesystem::decode(bytes)?;
    ensure!(
        !bytes.is_empty() && path.components().all(|c| matches!(c, std::path::Component::Normal(_))),
        msg!(invalid_path)
    );
    filesystem::validate(&path)?;
    Ok(path)
}
pub(crate) fn line(data: &[u8]) -> &[u8] {
    data.strip_suffix(b"\n").unwrap_or(data)
}
pub(crate) fn label(p: &Path) -> String {
    match p.to_str() {
        Some(s) => s
            .chars()
            .flat_map(|c| {
                if c.is_control() {
                    c.escape_default().to_string()
                } else {
                    c.to_string()
                }
                .chars()
                .collect::<Vec<_>>()
            })
            .collect(),
        None => format!("{:?}", p),
    }
}
#[derive(Clone, Debug)]
pub(crate) struct Repo {
    pub root: PathBuf,
    pub git: PathBuf,
    pub layout: Option<Layout>,
    pub cancel: Arc<AtomicBool>,
}
#[derive(Clone, Debug)]
pub(crate) struct Layout {
    pub dir: PathBuf,
    pub common: PathBuf,
    pub index: PathBuf,
    pub version: String,
    pub objects: Arc<std::sync::OnceLock<Option<gix::ThreadSafeRepository>>>,
    pub queue: Arc<Mutex<()>>,
    pub refs: Arc<Mutex<()>>,
}
fn queue(p: &Path) -> Arc<Mutex<()>> {
    static LOCKS: LazyLock<Mutex<HashMap<PathBuf, Weak<Mutex<()>>>>> = LazyLock::new(Default::default);
    let mut locks = LOCKS.lock().unwrap();
    locks.retain(|_, w| w.strong_count() > 0);
    if let Some(m) = locks.get(p).and_then(Weak::upgrade) {
        return m;
    }
    let m = Arc::new(Mutex::new(()));
    locks.insert(p.into(), Arc::downgrade(&m));
    m
}
async fn drain(mut stream: impl AsyncRead + Unpin, limit: usize) -> std::io::Result<(Vec<u8>, bool)> {
    let mut out = Vec::new();
    let mut buf = [0; 8192];
    let mut over = false;
    loop {
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        let keep = n.min(limit - out.len());
        out.extend_from_slice(&buf[..keep]);
        over |= keep < n;
    }
    Ok((out, over))
}
pub(crate) fn supported_git(version: &str) -> bool {
    let Some(number) = version.strip_prefix("git version ").and_then(|v| v.split_whitespace().next()) else {
        return false;
    };
    let mut fields = number.split('.');
    let mut next = || fields.next().and_then(|n| n.parse::<u32>().ok());
    matches!((next(), next()), (Some(major), Some(minor)) if (major, minor) >= (2, 38))
}

pub(crate) fn diagnostic(stderr: &[u8]) -> String {
    let message = display(stderr);
    let lower = message.to_ascii_lowercase();
    if [
        "://",
        "authorization",
        "password",
        "token",
        "secret",
        "bearer ",
        "zgit_session",
        "credential",
    ]
    .iter()
    .any(|s| lower.contains(s))
    {
        msg!(operation_failed).into()
    } else {
        message.trim().to_owned()
    }
}

pub(crate) struct GitOutput {
    pub stdout: Vec<u8>,
    pub status: Result<()>,
}

pub(crate) fn execute(cmd: Command, input: &[u8], cancel: &AtomicBool, write: bool) -> Result<Vec<u8>> {
    let output = execute_capture(cmd, input, cancel, write)?;
    output.status?;
    Ok(output.stdout)
}

pub(crate) fn execute_capture(mut cmd: Command, input: &[u8], cancel: &AtomicBool, write: bool) -> Result<GitOutput> {
    cmd.kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    IO.block_on(async {
        static READS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        let _permit = if write { None } else { Some(READS.acquire().await?) };
        ensure!(!cancel.load(Ordering::Acquire), msg!(cancelled));
        let (mut child, tree) = process::Tree::spawn(&mut cmd).context(msg!(cannot_start_git))?;
        let pid = child.id().context(msg!(missing_git_process))?;
        let mut stdin = child.stdin.take().unwrap();
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();

        let run = async {
            let (status, stdout, stderr, sent) = tokio::join!(child.wait(), drain(out, 8 << 20), drain(err, 32 << 10), async move {
                stdin.write_all(input).await?;
                stdin.shutdown().await
            });
            let (data, over) = stdout?;
            let msg = stderr?.0;
            let status = if status?.success() {
                sent?;
                Ok(())
            } else if write && msg.is_empty() {
                Err(anyhow::anyhow!(msg!(operation_failed)))
            } else {
                Err(anyhow::anyhow!("{}", diagnostic(&msg)))
            };
            ensure!(!over, msg!(output_too_large));
            Ok(GitOutput { stdout: data, status })
        };
        tokio::select! {
            result=run=>result,
            over_budget=async{
                let end=tokio::time::Instant::now()+Duration::from_secs(if write{3600}else{90});
                while !cancel.load(Ordering::Acquire)&&tokio::time::Instant::now()<end {
                    tokio::time::sleep(Duration::from_millis(if write{100}else{20})).await;
                    if !write && crate::memory::stop_read(pid){return true}
                }
                false
            }=>{
                tree.terminate().await;
                let _=child.start_kill();
                let _=child.wait().await;
                ensure!(!over_budget,msg!(git_read_limit));bail!(msg!(git_stopped_refresh_to_check_the))
            }
        }
    })
}
impl Repo {
    pub(crate) fn restricted(root: PathBuf, git: PathBuf) -> Self {
        Self {
            root,
            git,
            layout: None,
            cancel: Default::default(),
        }
    }
    pub(crate) fn check(&self) -> Result<()> {
        ensure!(!self.cancel.load(Ordering::Acquire), msg!(cancelled));
        Ok(())
    }
    pub(crate) fn trusted(&self) -> Result<&Layout> {
        self.layout.as_ref().context(msg!(trust_this_repository_first))
    }
    fn command(&self) -> Command {
        let mut c = Command::new(&self.git);
        for (k, _) in std::env::vars_os() {
            if ["GIT_", "ZGIT_"].iter().any(|prefix| {
                k.as_encoded_bytes()
                    .get(..prefix.len())
                    .is_some_and(|v| v.eq_ignore_ascii_case(prefix.as_bytes()))
            }) {
                c.env_remove(k);
            }
        }
        process::configure(&mut c);
        c.current_dir(&self.root)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "en_US.UTF-8")
            .args(["--no-pager", "--literal-pathspecs", "-c", "color.ui=false"]);
        c
    }
    pub(crate) fn trust(mut self) -> Result<Self> {
        ensure!(process::valid_git(&self.git), msg!(git_not_found));
        self.root = filesystem::canonical(&self.root)?;
        let probe = |args: &[&str]| {
            let mut c = self.command();
            c.args(args);
            execute(c, &[], &self.cancel, false)
        };
        let ver = display(line(&probe(&["--version"])?));
        ensure!(supported_git(&ver), msg!(git_version_required));
        let resolve = |arg: &str| -> Result<PathBuf> { filesystem::decode(line(&probe(&["rev-parse", "--path-format=absolute", arg])?)) };
        ensure!(
            filesystem::canonical(&resolve("--show-toplevel")?)? == self.root,
            msg!(open_the_root_of_the_worktree)
        );
        ensure!(
            line(&probe(&["rev-parse", "--show-object-format"])?) == b"sha1",
            msg!(this_build_supports_sha_1_repositories)
        );
        let dir = filesystem::canonical(&resolve("--git-dir")?)?;
        let common = filesystem::canonical(&resolve("--git-common-dir")?)?;
        let index = filesystem::decode(line(&probe(&["rev-parse", "--path-format=absolute", "--git-path", "index"])?))?;
        let index = filesystem::canonical(index.parent().context(msg!(invalid_path))?)?.join("index");
        self.layout = Some(Layout {
            objects: Default::default(),
            queue: queue(&index),
            refs: queue(&common),
            dir,
            common,
            index,
            version: ver,
        });
        Ok(self)
    }
    pub(crate) fn objects(&self) -> Option<&gix::ThreadSafeRepository> {
        let layout = self.layout.as_ref()?;
        layout
            .objects
            .get_or_init(|| {
                gix::open(&self.root)
                    .ok()
                    .filter(|repo| repo.git_dir() == layout.dir && repo.common_dir() == layout.common)
                    .map(|repo| repo.into_sync())
            })
            .as_ref()
    }
    pub(crate) fn cmd(&self, args: &[&str]) -> Result<Command> {
        let layout = self.trusted()?;
        self.check()?;
        let mut c = self.command();
        c.env("GIT_DIR", &layout.dir)
            .env("GIT_WORK_TREE", &self.root)
            .env("GIT_INDEX_FILE", &layout.index)
            .args(args);
        Ok(c)
    }
    pub(crate) fn read(&self, args: &[&str], paths: &[&Path]) -> Result<Vec<u8>> {
        let mut c = self.cmd(&["--no-optional-locks"])?;
        c.env("GIT_NO_LAZY_FETCH", "1").args(args);
        if !paths.is_empty() {
            c.arg("--").args(paths);
        }
        execute(c, &[], &self.cancel, false)
    }
    pub(crate) fn write(&self, mut c: Command, input: &[u8]) -> Result<Vec<u8>> {
        self.trusted()?;
        self.check()?;
        c.env("GIT_EDITOR", "true");
        execute(c, input, &self.cancel, true)
    }
    pub(crate) fn serial<T>(&self, refs: bool, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let l = self.trusted()?;
        let _refs = refs.then(|| l.refs.lock().unwrap());
        let _index = l.queue.lock().unwrap();
        self.check()?;
        f()
    }
    pub(crate) fn stage(&self, p: &Path, unstage: bool) -> Result<()> {
        let mut cmd = self.cmd(if unstage { &["reset", "-q", "HEAD"] } else { &["add", "-A"] })?;
        if unstage && self.read(&["rev-parse", "--verify", "HEAD"], &[]).is_err() {
            ensure!(self.read(&["symbolic-ref", "HEAD"], &[]).is_ok(), msg!(cannot_verify_head));
            cmd = self.cmd(&["rm", "--cached"])?;
        }
        cmd.arg("--").arg(p);
        self.write(cmd, &[])?;
        Ok(())
    }
    pub(crate) fn status(&self) -> Result<State> {
        self.status_paths(&[])
    }
    pub(crate) fn status_paths(&self, paths: &[&Path]) -> Result<State> {
        let data = self.read(&["status", "--porcelain=v2", "-z", "--branch", "--no-renames", "-uall"], paths)?;
        let mut state = parse(&data)?;
        let dir = &self.trusted()?.dir;
        for (p, op) in [
            ("rebase-merge", msg!(rebase)),
            ("rebase-apply", msg!(rebase)),
            ("MERGE_HEAD", msg!(merge)),
            ("CHERRY_PICK_HEAD", msg!(cherry_pick)),
            ("REVERT_HEAD", msg!(revert)),
        ] {
            if dir.join(p).exists() {
                state.operation = op.into();
                if op == msg!(rebase) {
                    let folder = dir.join(p);
                    state.can_edit_plan = folder.join("interactive").is_file() && folder.join("git-rebase-todo").is_file();
                    let n = |a: &str, b: &str| {
                        crate::diff::load(&folder.join(a))
                            .or_else(|_| crate::diff::load(&folder.join(b)))
                            .ok()
                            .and_then(|v| std::str::from_utf8(&v).ok()?.trim().parse::<u32>().ok())
                            .map_or_else(|| "?".to_owned(), |n| n.to_string())
                    };
                    state.progress = format!("{} / {}", n("msgnum", "next"), n("end", "last"));
                    if state.conflicts.is_empty()
                        && crate::diff::load(&folder.join("done")).ok().is_some_and(|bytes| {
                            display(&bytes)
                                .lines()
                                .next_back()
                                .is_some_and(|s| s.starts_with("edit ") || s.starts_with("e "))
                        })
                    {
                        state.progress.push_str(" · edit");
                    }
                }
                break;
            }
        }
        Ok(state)
    }
    pub(crate) fn blob(&self, id: &str) -> Result<Vec<u8>> {
        if id.bytes().all(|b| b == b'0') {
            return Ok(vec![]);
        }
        ensure!(id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit()), msg!(invalid_blob_id));
        self.check()?;
        if self.layout.is_none() {
            let local = gix::open(&self.root)?;
            let oid = gix::ObjectId::from_hex(id.as_bytes())?;
            let header = local.find_header(oid)?;
            ensure!(header.size() <= 1 << 20, msg!(blob_exceeds_1_mib));
            ensure!(header.kind() == gix::object::Kind::Blob, msg!(select_a_regular_file));
            return Ok(std::mem::take(&mut local.find_object(oid)?.data));
        }
        if let Some(store) = self.objects() {
            let local = store.to_thread_local();
            let oid = gix::ObjectId::from_hex(id.as_bytes())?;
            if let Ok(header) = local.find_header(oid) {
                ensure!(header.size() <= 1 << 20, msg!(blob_exceeds_1_mib));
                ensure!(header.kind() == gix::object::Kind::Blob, msg!(select_a_regular_file));
                if let Ok(mut obj) = local.find_object(oid) {
                    return Ok(std::mem::take(&mut obj.data));
                }
            }
        }
        ensure!(
            display(line(&self.read(&["cat-file", "-s", id], &[])?)).parse::<usize>()? <= 1 << 20,
            msg!(blob_exceeds_1_mib)
        );
        self.read(&["cat-file", "blob", id], &[])
    }
    pub(crate) fn entry(&self, p: &Path) -> Result<Vec<u8>> {
        self.read(&["ls-files", "--stage", "-z"], &[p])
    }
    pub(crate) fn index_tree(&self) -> Result<Vec<u8>> {
        self.write(self.cmd(&["write-tree"])?, &[])
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct File {
    pub path: PathBuf,
    pub kind: String,
    pub old: String,
    pub new: String,
    pub partial: bool,
    pub modes: String,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub(crate) struct State {
    pub head: String,
    pub branch: String,
    pub upstream: String,
    pub tracking: Option<(usize, usize)>,
    pub staged: Vec<File>,
    pub work: Vec<File>,
    pub conflicts: Vec<File>,
    pub operation: String,
    pub progress: String,
    pub can_edit_plan: bool,
}
const STATUS_LIMIT: usize = 32768;

pub(crate) fn parse(data: &[u8]) -> Result<State> {
    ensure!(
        data.iter().filter(|&&v| v == 0).take(STATUS_LIMIT + 1).count() <= STATUS_LIMIT,
        msg!(status_limit)
    );
    let mut state = State::default();
    for rec in data.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        if let Some(s) = rec.strip_prefix(b"# branch.head ") {
            state.branch = std::str::from_utf8(s)?.to_owned()
        } else if let Some(s) = rec.strip_prefix(b"# branch.oid ") {
            state.head = display(s)
        } else if let Some(s) = rec.strip_prefix(b"# branch.upstream ") {
            state.upstream = std::str::from_utf8(s)?.to_owned()
        } else if let Some(counts) = rec.strip_prefix(b"# branch.ab +") {
            if let Some((ahead, behind)) = std::str::from_utf8(counts)?.split_once(" -") {
                state.tracking = ahead.parse().ok().zip(behind.parse().ok());
            }
        } else if let Some(p) = rec.strip_prefix(b"? ") {
            state.work.push(File {
                path: path(p)?,
                kind: "?".into(),
                ..Default::default()
            });
        } else if rec.starts_with(b"u ") {
            let f: Vec<_> = rec.splitn(11, |b| *b == b' ').collect();
            ensure!(f.len() == 11, msg!(invalid_conflict));
            state.conflicts.push(File {
                path: path(f[10])?,
                kind: display(f[1]),
                ..Default::default()
            });
        } else if rec.starts_with(b"1 ") {
            let f: Vec<_> = rec.splitn(9, |b| *b == b' ').collect();
            ensure!(f.len() == 9 && f[1].len() == 2, msg!(invalid_status));
            if f[1][0] != b'.' {
                state.staged.push(File {
                    path: path(f[8])?,
                    kind: display(&f[1][..1]),
                    old: display(f[6]),
                    new: display(f[7]),
                    partial: f[1][0] == b'M' && f[3] == f[4] && matches!(f[4], b"100644" | b"100755"),
                    modes: format!("{} {}", display(f[3]), display(f[4])),
                })
            }
            if f[1][1] != b'.' {
                state.work.push(File {
                    path: path(f[8])?,
                    kind: display(&f[1][1..]),
                    old: display(f[7]),
                    modes: format!("{} {}", display(f[4]), display(f[5])),
                    partial: f[1] == b".M" || f[1] == b"MM",
                    ..Default::default()
                });
            }
        } else {
            ensure!(rec.starts_with(b"# "), msg!(unsupported_status_record))
        }
    }
    Ok(state)
}

impl State {
    pub(crate) fn merge_paths(&mut self, mut next: Self, paths: &std::collections::BTreeSet<PathBuf>) -> bool {
        if self.head != next.head
            || self.branch != next.branch
            || self.upstream != next.upstream
            || self.tracking != next.tracking
            || self.operation != next.operation
            || self.progress != next.progress
            || self.can_edit_plan != next.can_edit_plan
        {
            return false;
        }
        let count = |s: &State| s.staged.len() + s.work.len() + s.conflicts.len();
        if count(self) + count(&next) > STATUS_LIMIT {
            return false;
        }
        let matches = |file: &File| file.path.ancestors().any(|p| paths.contains(p));
        if next.staged.iter().chain(&next.work).chain(&next.conflicts).any(|f| !matches(f)) {
            return false;
        }
        for (old, new) in [
            (&mut self.staged, &mut next.staged),
            (&mut self.work, &mut next.work),
            (&mut self.conflicts, &mut next.conflicts),
        ] {
            old.retain(|f| !matches(f));
            old.append(new);
            old.sort_unstable_by(|a, b| {
                (a.kind == "?")
                    .cmp(&(b.kind == "?"))
                    .then_with(|| a.path.as_os_str().cmp(b.path.as_os_str()))
            });
        }
        true
    }
}
