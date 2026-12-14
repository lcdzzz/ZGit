use crate::git::{File, Repo, display, line};
use crate::platform::{Identity, filesystem};
use anyhow::{Context, Result, ensure};
use imara_diff::{Algorithm, Diff, InternedInput};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
    time::Instant,
};

pub(crate) fn regular(root: &Path, p: &Path) -> Result<PathBuf> {
    ensure!(
        p.components().all(|c| matches!(c, std::path::Component::Normal(_))),
        msg!(invalid_path)
    );
    filesystem::validate(p)?;
    filesystem::check_parent(root, p)?;
    let full = root.join(p);
    Ok(full)
}
pub(crate) fn load(full: &Path) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let file = crate::platform::filesystem::open(full)?;
    ensure!(file.metadata()?.is_file(), msg!(select_a_regular_file));
    file.take((1 << 20) + 1).read_to_end(&mut data)?;
    ensure!(data.len() <= 1 << 20, msg!(file_exceeds_1_mib_use_the));
    Ok(data)
}
pub(crate) fn text(bytes: &[u8]) -> Result<&str> {
    ensure!(
        !bytes.starts_with(&[255, 254]) && !bytes.starts_with(&[254, 255]),
        msg!(utf_16_whole_file)
    );
    ensure!(bytes.len() <= 1 << 20 && !bytes.contains(&0), msg!(large_or_binary_file_use_the));
    let s = std::str::from_utf8(bytes).context(msg!(encoding_error))?;
    ensure!(
        s.lines().take(25001).count() <= 25000 && s.lines().all(|l| l.len() <= 4096),
        msg!(text_exceeds_the_line_budget)
    );
    Ok(s)
}
#[derive(Clone, Debug)]
pub(crate) struct Snap {
    pub policy: TextPolicy,
    pub entry: Vec<u8>,
    pub source: Source,
}
#[derive(Clone, Debug)]
pub(crate) enum Source {
    Work { hash: [u8; 32], identity: Identity },
    Index(File),
}
#[derive(Debug)]
pub(crate) struct Row {
    pub sign: char,
    pub number: usize,
    pub hunk: usize,
    pub content: String,
    pub syntax: Vec<(usize, usize, u32)>,
}
#[derive(Default, Debug)]
pub(crate) struct Patch {
    pub rows: Vec<Row>,
    pub original: std::collections::BTreeMap<usize, Row>,
    pub layout: crate::alignment::Alignment,
    pub snap: Option<Snap>,
    pub path: PathBuf,
}
impl Patch {
    pub(crate) fn check_bom(&self, result: &[u8]) -> Result<()> {
        const BOM: &[u8] = b"\xef\xbb\xbf";
        let bom = |skip| {
            self.rows
                .iter()
                .find(|r| r.sign != skip)
                .is_some_and(|r| r.content.as_bytes().starts_with(BOM))
        };
        ensure!(
            !(bom('+') && bom('-')) || (result.starts_with(BOM) && !result[BOM.len()..].windows(3).any(|w| w == BOM)),
            msg!(unsafe_text)
        );
        Ok(())
    }
    pub(crate) fn without(&self, selected: &BTreeSet<usize>) -> Vec<u8> {
        let keep = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| (r.hunk != 0 && !selected.contains(&i)).then_some(i))
            .collect();
        self.render(&keep)
    }
    pub(crate) fn render(&self, selected: &BTreeSet<usize>) -> Vec<u8> {
        self.rows
            .iter()
            .enumerate()
            .filter(|(i, r)| match r.sign {
                '+' => selected.contains(i),
                '-' => !selected.contains(i),
                _ => true,
            })
            .flat_map(|(_, r)| r.content.as_bytes().iter().copied())
            .collect()
    }
}
fn highlight(p: &Path, source: &str) -> Vec<Vec<(usize, usize, u32)>> {
    let mut styles = vec![vec![]; source.lines().count() + 1];
    if source.len() > 192 * 1024 {
        return styles;
    }
    let language = match p.extension().and_then(|e| e.to_str()) {
        Some("rs") => tree_sitter_rust::LANGUAGE,
        Some("java") => tree_sitter_java::LANGUAGE,
        Some("js" | "jsx" | "mjs") => tree_sitter_javascript::LANGUAGE,
        _ => return styles,
    };
    let mut parser = tree_sitter::Parser::new();
    if parser.set_language(&language.into()).is_err() {
        return styles;
    }
    let Some(tree) = parser.parse(source, None) else { return styles };
    let mut c = tree.walk();
    loop {
        let n = c.node();
        let color = match n.kind() {
            "line_comment" | "block_comment" | "comment" => 0x798ca0,
            "string" | "string_literal" | "char_literal" => 0x8dd8af,
            "type_identifier" | "primitive_type" | "class" | "struct" | "impl" | "enum" => 0xf2bd7b,
            "fn" | "function" | "let" | "var" | "const" | "if" | "else" | "return" | "pub" | "use" | "import" | "public" | "static"
            | "private" | "new" | "match" | "for" | "in" | "while" => 0xc3a4ff,
            _ => 0,
        };
        let (a, b) = (n.start_position(), n.end_position());
        if color != 0 && a.row == b.row {
            styles[a.row].push((a.column, b.column, color));
        } else if c.goto_first_child() {
            continue;
        }
        while !c.goto_next_sibling() {
            if !c.goto_parent() {
                return styles;
            }
        }
    }
}
pub(crate) fn compare(path: &Path, a: &str, b: &str) -> Result<Patch> {
    compare_options(path, a, b, false)
}
fn compare_options(path: &Path, a: &str, b: &str, ignore: bool) -> Result<Patch> {
    let now = Instant::now();
    let normalize = |s: &str| {
        let mut result = String::with_capacity(s.len());
        for line in s.split_inclusive('\n') {
            result.push('|');
            result.extend(line.chars().filter(|c| !matches!(c, ' ' | '\t')));
        }
        result
    };
    let normalized = ignore.then(|| (normalize(a), normalize(b)));
    let input = match &normalized {
        Some((a, b)) => InternedInput::new(a.as_str(), b.as_str()),
        None => InternedInput::new(a, b),
    };
    let diff = Diff::compute(Algorithm::Histogram, &input);
    drop(input);
    drop(normalized);
    let mut before = highlight(path, a);
    let mut after = highlight(path, b);
    let left: Vec<_> = a.split_inclusive('\n').collect();
    let right: Vec<_> = b.split_inclusive('\n').collect();
    let removed: usize = diff.hunks().map(|h| h.before.len()).sum();
    let mut rows = Vec::with_capacity(right.len() + removed);
    let mut i = 0;
    let mut j = 0;
    let mut push = |sign, number: usize, hunk, content: &str, styles: &mut Vec<Vec<_>>| {
        rows.push(Row {
            sign,
            number: number + 1,
            hunk,
            content: content.into(),
            syntax: std::mem::take(&mut styles[number]),
        })
    };
    for (h, r) in diff.hunks().enumerate() {
        while i < r.before.start as usize {
            push(' ', j, 0, right[j], &mut after);
            i += 1;
            j += 1;
        }
        while i < r.before.end as usize {
            push('-', i, h + 1, left[i], &mut before);
            i += 1;
        }
        while j < r.after.end as usize {
            push('+', j, h + 1, right[j], &mut after);
            j += 1;
        }
    }
    while j < right.len() {
        push(' ', j, 0, right[j], &mut after);
        j += 1;
    }
    drop(diff);
    drop(after);
    drop(right);
    ensure!(now.elapsed().as_millis() < 500, msg!(diff_exceeded_500_ms));
    let mut layout = crate::alignment::Alignment::new(&rows);
    let mut original = std::collections::BTreeMap::new();
    if ignore {
        for pair in &layout.pairs {
            if pair.left != pair.right {
                continue;
            }
            if let Some(index) = pair.left {
                let source = left[pair.old_line - 1];
                if source != rows[index].content {
                    layout.columns = layout
                        .columns
                        .max(unicode_width::UnicodeWidthStr::width(source) + source.matches('\t').count() * 8);
                    original.insert(
                        index,
                        Row {
                            sign: ' ',
                            number: pair.old_line,
                            hunk: 0,
                            content: source.into(),
                            syntax: std::mem::take(&mut before[pair.old_line - 1]),
                        },
                    );
                }
            }
        }
    }
    Ok(Patch {
        original,
        layout,
        path: path.into(),
        rows,
        snap: None,
    })
}
pub(crate) struct IndexLock(PathBuf, bool);
impl Drop for IndexLock {
    fn drop(&mut self) {
        if self.1 {
            let _ = fs::remove_file(&self.0);
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextPolicy {
    Raw,
    Input,
    Normalize { crlf: bool },
}

fn uniform(bytes: &[u8]) -> bool {
    let mut crlf = None;
    for (i, &byte) in bytes.iter().enumerate() {
        if byte == b'\r' && bytes.get(i + 1) != Some(&b'\n') {
            return false;
        }
        if byte == b'\n' {
            let cr = i > 0 && bytes[i - 1] == b'\r';
            if crlf.replace(cr).is_some_and(|prev| prev != cr) {
                return false;
            }
        }
    }
    true
}
impl TextPolicy {
    pub(crate) fn accepts(self, bytes: &[u8]) -> bool {
        match self {
            Self::Raw => true,
            Self::Input => !bytes.contains(&b'\r'),
            Self::Normalize { .. } => uniform(bytes),
        }
    }
    pub(crate) fn work_text(self, current: &[u8], git: String) -> Result<String> {
        ensure!(self.accepts(current) && self.accepts(git.as_bytes()), msg!(unsafe_text));
        if let Self::Normalize { crlf } = self {
            ensure!(!git.contains('\r'), msg!(unsafe_text));
            if current.contains(&b'\r') || (!current.contains(&b'\n') && crlf) {
                return Ok(git.replace('\n', "\r\n"));
            }
        }
        Ok(git)
    }
}
impl Repo {
    pub(crate) fn policy(&self, p: &Path) -> Result<Option<TextPolicy>> {
        let attrs = self.read(
            &[
                "check-attr",
                "-z",
                "filter",
                "working-tree-encoding",
                "text",
                "eol",
                "ident",
                "diff",
                "crlf",
            ],
            &[p],
        )?;
        let fields: Vec<_> = attrs.split(|b| *b == 0).collect();
        if fields.len() != 22 || [2, 5, 14, 17, 20].iter().any(|&i| fields[i] != b"unspecified") {
            return Ok(None);
        }
        for key in ["core.sparseCheckout", "core.splitIndex", "index.sparse"] {
            if self.value(&["config", "--default=false", "--get", key])? != "false" {
                return Ok(None);
            }
        }
        if !line(&self.read(&["rev-parse", "--shared-index-path"], &[])?).is_empty() {
            return Ok(None);
        }
        let auto = self
            .value(&["config", "--default=false", "--get", "core.autocrlf"])?
            .to_ascii_lowercase();
        let eol = fields[11];
        if !matches!(fields[8], b"unspecified" | b"set" | b"auto" | b"unset") || !matches!(eol, b"unspecified" | b"crlf" | b"lf") {
            return Ok(None);
        }
        if fields[8] == b"unset" {
            return Ok(Some(TextPolicy::Raw));
        }
        if fields[8] == b"unspecified" && eol == b"unspecified" {
            match auto.as_str() {
                "input" => return Ok(Some(TextPolicy::Input)),
                "false" => return Ok(Some(TextPolicy::Raw)),
                "true" => {}
                _ => return Ok(None),
            }
        }
        let default = self.value(&["config", "--default=native", "--get", "core.eol"])?;
        let crlf = match eol {
            b"lf" => false,
            b"crlf" => true,
            _ if auto == "true" => true,
            _ if auto == "input" => false,
            _ => default == "crlf" || (default == "native" && crate::platform::NATIVE_CRLF),
        };
        Ok(Some(TextPolicy::Normalize { crlf }))
    }

    fn clean_matches(&self, p: &Path, work: &[u8], normalized: &[u8]) -> Result<bool> {
        let mut arg = std::ffi::OsString::from("--path=");
        arg.push(p);
        let mut clean = self.cmd(&["hash-object", "--stdin"])?;
        clean.arg(arg);
        let raw = self.cmd(&["hash-object", "--stdin", "--no-filters"])?;
        Ok(crate::git::execute(clean, work, &self.cancel, false)? == crate::git::execute(raw, normalized, &self.cancel, false)?)
    }
    pub(crate) fn diff(&self, f: &File, work: bool) -> Result<Patch> {
        self.diff_options(f, work, false)
    }
    pub(crate) fn diff_options(&self, f: &File, work: bool, ignore: bool) -> Result<Patch> {
        let p = &f.path;
        let old = self.blob(&f.old)?;
        let entry = if work { self.entry(p)? } else { vec![] };
        let mut snap = None;
        let policy = if f.partial { self.policy(p)? } else { None };
        let new = if work && f.kind != "D" {
            let target = regular(&self.root, p)?;
            let data = load(&target)?;
            let identity = filesystem::identity(&target)?;
            let expected = format!("{} {} 0\t", filesystem::git_mode(identity, &entry), f.old);
            let normalized = matches!(policy, Some(TextPolicy::Normalize { .. })) && !old.contains(&b'\r') && uniform(&data);
            let clean = if normalized {
                text(&data)?.replace("\r\n", "\n").into_bytes()
            } else {
                data.clone()
            };
            if !ignore
                && entry.starts_with(expected.as_bytes())
                && let Some(policy) = policy
                && policy.accepts(&old)
                && policy.accepts(&data)
                && (!matches!(policy, TextPolicy::Normalize { .. }) || (normalized && self.clean_matches(p, &data, &clean)?))
            {
                snap = Some(Snap {
                    policy,
                    entry,
                    source: Source::Work {
                        hash: Sha256::digest(&data).into(),
                        identity,
                    },
                });
            }
            clean
        } else {
            self.blob(&f.new)?
        };
        self.check()?;
        let mut patch = if ignore {
            compare_options(p, text(&old)?, text(&new)?, true)?
        } else {
            compare(p, text(&old)?, text(&new)?)?
        };
        if !work
            && !ignore
            && let Some(policy) = policy
            && policy.accepts(&old)
            && policy.accepts(&new)
            && (policy == TextPolicy::Raw || (!old.contains(&b'\r') && !new.contains(&b'\r')))
        {
            let entry = self.entry(p)?;
            if let Some((_, mode)) = f.modes.split_once(' ')
                && entry.starts_with(format!("{mode} {} 0\t", f.new).as_bytes())
            {
                snap = Some(Snap {
                    policy,
                    entry,
                    source: Source::Index(f.clone()),
                });
            }
        }
        patch.snap = snap;
        Ok(patch)
    }
    pub(crate) fn lock_index(&self) -> Result<(IndexLock, fs::File)> {
        let index = &self.trusted()?.index;
        let mut name = index.as_os_str().to_owned();
        name.push(".lock");
        let lock_path = PathBuf::from(name);
        let file = filesystem::create_lock(&lock_path).context(msg!(index_locked))?;
        Ok((IndexLock(lock_path, true), file))
    }
    pub(crate) fn update_locked(&self, check: impl Fn() -> Result<()>, mut cmd: tokio::process::Command, input: &[u8]) -> Result<()> {
        let index = &self.trusted()?.index;
        let (mut lock, mut file) = self.lock_index()?;
        check()?;
        let original = filesystem::identity(index)?;
        let mut src = filesystem::open(index)?;
        let stamp = src.metadata()?.modified()?;
        ensure!(!src.metadata()?.permissions().readonly(), msg!(index_locked));
        std::io::copy(&mut src, &mut file)?;
        file.set_permissions(src.metadata()?.permissions())?;
        drop(src);
        file.sync_all()?;
        drop(file);
        cmd.env("GIT_INDEX_FILE", &lock.0);
        self.write(cmd, input)?;
        check()?;
        ensure!(
            filesystem::identity(index)? == original && filesystem::open(index)?.metadata()?.modified()? == stamp,
            msg!(stale_selection)
        );
        let locked = filesystem::identity(&lock.0)?;
        let updated = OpenOptions::new().write(true).open(&lock.0)?;
        updated.sync_all()?;
        drop(updated);
        ensure!(filesystem::identity(&lock.0)? == locked, msg!(stale_selection));
        fs::rename(&lock.0, index)?;
        lock.1 = false;
        Ok(())
    }
    pub(crate) fn partial(&self, patch: &Patch, selected: &BTreeSet<usize>) -> Result<()> {
        ensure!(
            selected.iter().any(|i| patch.rows.get(*i).is_some_and(|r| r.hunk != 0)),
            msg!(select_a_change)
        );
        let snap = patch.snap.as_ref().context(msg!(whole_file))?;
        let p = &patch.path;
        let check = || {
            let current = match &snap.source {
                Source::Work { hash, identity } => {
                    let full = regular(&self.root, p)?;
                    filesystem::identity(&full)? == *identity && Sha256::digest(load(&full)?)[..] == *hash
                }
                Source::Index(file) => self.status_paths(&[p])?.staged.as_slice() == std::slice::from_ref(file),
            };
            ensure!(
                current && self.entry(p)? == snap.entry && self.policy(p)? == Some(snap.policy),
                msg!(stale_selection)
            );
            Ok(())
        };
        check()?;
        let data = match snap.source {
            Source::Index(_) => patch.without(selected),
            Source::Work { .. } => patch.render(selected),
        };
        patch.check_bom(&data)?;
        let oid = self.write(self.cmd(&["hash-object", "-w", "--stdin"])?, &data)?;
        let mut cmd = self.cmd(&["update-index", "--cacheinfo"])?;
        cmd.arg(display(&snap.entry[..6])).arg(display(line(&oid))).arg(p);
        self.update_locked(check, cmd, &[])
    }
}
