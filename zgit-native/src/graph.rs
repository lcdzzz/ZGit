mod details;
use crate::git::{File, Repo, display, path};
use anyhow::{Context, Result, ensure};
pub(crate) use details::Details;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Debug, Clone, Default)]
pub(crate) struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub title: String,
    pub author: String,
    pub date: String,
    pub refs: String,
    pub graph: GraphRow,
    pub followed: Option<File>,
}
impl Commit {
    pub(crate) fn matches(&self, q: &str) -> bool {
        [&self.title, &self.author, &self.refs, &self.id]
            .iter()
            .any(|s| s.to_lowercase().contains(&q.to_lowercase()))
    }
}
#[derive(Default, Clone, PartialEq, Eq)]
pub(crate) struct Query {
    pub offset: usize,
    pub path: String,
    pub grep: String,
    pub head_only: bool,
    pub branch: String,
    pub author: String,
    pub since: String,
    pub follow: bool,
    pub regex: bool,
    pub match_case: bool,
    pub extra_branches: Vec<String>,
}
impl Query {
    pub(crate) fn all_refs(&self) -> bool {
        !self.head_only && self.branch.is_empty() && !self.follow
    }
    pub(crate) fn exact_commit(&self) -> bool {
        !self.regex && self.grep.len() == 40 && self.grep.bytes().all(|b| b.is_ascii_hexdigit())
    }
    pub(crate) fn unfiltered(&self) -> bool {
        self.path.is_empty() && self.grep.is_empty() && self.author.is_empty() && self.since.is_empty()
    }
}
pub(crate) const PAGE: usize = 256;
pub(crate) enum LogOperation<'a> {
    Branch(&'a str),
    Pick,
    Revert,
}

impl Repo {
    pub(crate) fn apply_commit(&self, operation: LogOperation<'_>, id: &str, branch: &str, head: &str) -> Result<()> {
        ensure!(id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit()), msg!(invalid_history));
        let now = self.status()?;
        ensure!(
            now.branch == branch && now.head == head,
            msg!(repository_state_changed_refresh_first)
        );
        let cmd = match operation {
            LogOperation::Branch(name) => {
                let name = name.trim();
                ensure!(!name.is_empty() && !name.starts_with('-'), msg!(enter_a_valid_name));
                self.cmd(&["branch", "--", name, id])?
            }
            LogOperation::Pick | LogOperation::Revert => {
                ensure!(
                    now.operation.is_empty() && now.conflicts.is_empty() && now.staged.is_empty() && now.work.is_empty(),
                    msg!(log_clean)
                );
                let op = if matches!(operation, LogOperation::Pick) {
                    "cherry-pick"
                } else {
                    "revert"
                };
                self.cmd(&[op, "--no-edit", id])?
            }
        };
        self.write(cmd, &[])?;
        Ok(())
    }

    fn history_page<'a>(
        &'a self,
        repo: &'a gix::Repository,
        tips: &[gix::ObjectId],
        offset: usize,
        memory: crate::memory::WalkMemory,
    ) -> Result<Vec<gix::revision::walk::Info<'a>>> {
        let mut bounds = Vec::with_capacity(tips.len());
        if tips.len() > 1
            && let Ok(Some(graph)) = repo.commit_graph_if_enabled()
            && graph.corrected_commit_dates_available()
        {
            for id in tips {
                let date = graph.commit_by_id(id).and_then(|c| c.corrected_commit_date().ok().flatten());
                bounds.push(date.unwrap_or(u64::MAX));
            }
        }
        // A corrected date bounds the timestamp of every ancestor, even with clock skew.
        let mut cutoff = bounds.iter().copied().filter(|&t| t != u64::MAX).max().unwrap_or(0);
        loop {
            let mut skipped = 0;
            let roots = tips.iter().enumerate().filter_map(|(i, id)| {
                let bound = bounds.get(i).copied().unwrap_or(u64::MAX);
                if bound < cutoff {
                    skipped = skipped.max(bound);
                    None
                } else {
                    Some(*id)
                }
            });
            let stopped = std::rc::Rc::new(std::cell::Cell::new(false));
            let stop = stopped.clone();
            let mut visited = 0usize;
            let walk = repo
                .rev_walk(roots)
                .sorting(gix::revision::walk::Sorting::DateOrder)
                .selected(move |_| {
                    visited += 1;
                    if visited.is_multiple_of(2048) && (self.check().is_err() || memory.exceeded()) {
                        stop.set(true);
                    }
                    !stop.get()
                })?;
            let mut min_time = u64::MAX;
            let mut page = Vec::with_capacity(PAGE);
            for (i, item) in walk.take(offset.saturating_add(PAGE)).enumerate() {
                let info = item?;
                min_time = min_time.min(info.commit_time().max(0) as u64);
                if i >= offset {
                    page.push(info);
                }
            }
            self.check()?;
            ensure!(!stopped.get(), msg!(log_limit));
            if skipped == 0 || page.len() == PAGE && min_time > skipped {
                return Ok(page);
            }
            // Widen the walk if an older tip can still affect any row in the requested prefix.
            cutoff = if page.len() == PAGE { min_time } else { 0 };
        }
    }

    pub(crate) fn history(&self, q: &Query) -> Result<Vec<Commit>> {
        self.check()?;
        let native = match &self.layout {
            None => Some(gix::open(&self.root)?),
            Some(_) if q.all_refs() && q.unfiltered() => self.objects().map(|store| store.to_thread_local()).filter(|repo| {
                repo.commit_graph_if_enabled()
                    .ok()
                    .flatten()
                    .is_some_and(|g| g.corrected_commit_dates_available())
            }),
            _ => None,
        };
        if let Some(repo) = native {
            let memory = crate::memory::WalkMemory::default();
            let head = repo.head()?;
            let current = head.referent_name().map(|name| name.as_bstr().to_string());
            let mut tips = Vec::new();
            let mut labels = HashMap::new();
            if !head.is_unborn() {
                let id = head.into_peeled_id()?.detach();
                tips.push(id);
                labels.insert(
                    id,
                    current.as_ref().map_or_else(|| "HEAD".to_owned(), |name| format!("HEAD -> {name}")),
                );
            }
            for (i, reference) in repo.references()?.all()?.enumerate() {
                if i % 256 == 0 {
                    self.check()?;
                    ensure!(i < 32768, msg!(log_ref_limit));
                    ensure!(!memory.exceeded(), msg!(log_limit));
                }
                let mut reference = reference?;
                let name = reference.name().as_bstr().to_string();
                if current.as_ref() == Some(&name) || reference.try_id().is_none() {
                    continue;
                }
                let (id, label) = if name.starts_with("refs/tags/") {
                    let id = reference.peel_to_id()?.detach();
                    if repo.find_header(id)?.kind() != gix::objs::Kind::Commit {
                        continue;
                    }
                    (id, format!("tag: {name}"))
                } else if name.starts_with("refs/heads/") || name.starts_with("refs/remotes/") {
                    (reference.id().detach(), name)
                } else {
                    continue;
                };
                let entry = labels.entry(id).or_insert_with(|| {
                    if q.all_refs() {
                        tips.push(id);
                    }
                    String::new()
                });
                if entry.len() < 512 {
                    if !entry.is_empty() {
                        entry.push_str(", ");
                    }
                    entry.extend(label.chars().take(256));
                }
            }
            if tips.is_empty() {
                return Ok(vec![]);
            }
            let mut rows = Vec::new();
            for info in self.history_page(&repo, &tips, q.offset, memory)? {
                self.check()?;
                let obj = info.object()?;
                let author = obj.author()?;
                let msg = obj.message_raw()?;
                rows.push(Commit {
                    id: info.id.to_string(),
                    title: String::from_utf8_lossy(msg.split(|b| *b == 10).next().unwrap_or_default())
                        .chars()
                        .take(512)
                        .collect(),
                    author: String::from_utf8_lossy(author.name).chars().take(120).collect(),
                    refs: labels.remove(&info.id).unwrap_or_default(),
                    parents: info.parent_ids().take(200).map(|id| id.to_string()).collect(),
                    graph: GraphRow::default(),
                    followed: None,
                    date: author
                        .time()?
                        .format(gix::date::time::format::ISO8601)
                        .unwrap_or_default()
                        .chars()
                        .take(16)
                        .collect(),
                });
            }
            self.check()?;
            layout(&mut rows, true);
            return Ok(rows);
        }
        let has_head = !q.branch.is_empty() || self.read(&["rev-parse", "--verify", "HEAD"], &[]).is_ok();
        if !has_head && !q.all_refs() && q.grep.is_empty() {
            return Ok(vec![]);
        }
        let mut args = vec![
            "log",
            "--no-show-signature",
            "--date-order",
            "--decorate=full",
            "-z",
            if q.follow {
                "--format=%x00%H%x00%P%x00%s%x00%an%x00%ai%x00%D"
            } else {
                "--format=%H%x00%P%x00%s%x00%an%x00%ai%x00%D"
            },
        ];
        let (count, skip, grep) = (format!("-{PAGE}"), format!("--skip={}", q.offset), format!("--grep={}", q.grep));
        args.extend([&count[..], &skip[..]]);
        let author = format!("--author={}", q.author);
        let since = format!("--since={}", q.since);
        if !q.match_case {
            args.push("-i");
        }
        args.push(if q.regex { "--extended-regexp" } else { "--fixed-strings" });
        if q.follow {
            ensure!(!q.path.is_empty(), msg!(invalid_path));
            args.extend(["--follow", "--raw", "--no-abbrev", "-M", "--no-ext-diff", "--no-textconv"]);
        }
        if !q.author.is_empty() {
            args.push(&author);
        }
        if !q.since.is_empty() {
            args.push(&since);
        }
        let hash = if q.exact_commit() {
            Some(q.grep.clone())
        } else if !q.regex && (7..40).contains(&q.grep.len()) && q.grep.bytes().all(|b| b.is_ascii_hexdigit()) {
            self.read(
                &["rev-parse", "--verify", "--end-of-options", &format!("{}^{{commit}}", q.grep)],
                &[],
            )
            .ok()
            .map(|v| display(&v).trim().to_owned())
        } else {
            None
        };
        if !q.grep.is_empty() && hash.is_none() {
            args.push(&grep);
        }
        if let Some(id) = &hash {
            args.push("--no-walk");
            args.push(id);
        } else if !q.branch.is_empty() {
            ensure!(
                !q.branch.starts_with('-') && !q.branch.contains("..") && !q.branch.contains(['^', '~', ':', ' ']),
                msg!(enter_a_valid_name)
            );
            args.extend(["--end-of-options", &q.branch]);
            for reference in &q.extra_branches {
                ensure!(
                    reference.starts_with("refs/") && !reference.contains(".."),
                    msg!(enter_a_valid_name)
                );
                args.push(reference);
            }
        } else if q.all_refs() {
            args.extend(["--branches", "--remotes", "--tags"]);
            if has_head {
                args.push("HEAD");
            }
        }
        let paths = [Path::new(&q.path)];
        if q.path.is_empty() {
            args.push("--");
        }
        let data = self.read(&args, if q.path.is_empty() { &[] } else { &paths })?;
        let mut rows = if q.follow { parse_rows(&data, true)? } else { parse_log(&data)? };
        layout(&mut rows, q.unfiltered());
        Ok(rows)
    }
    pub(crate) fn files(&self, commit: &Commit) -> Result<Vec<File>> {
        let mut args = vec![
            "diff-tree",
            "-r",
            "--no-commit-id",
            "--no-renames",
            "-z",
            "--raw",
            "--no-abbrev",
            "--root",
        ];
        if let Some(p) = commit.parents.first() {
            args.push(p)
        }
        args.push(&commit.id);
        let data = self.read(&args, &[])?;
        let mut parts = data.split(|b| *b == 0);
        let mut files = vec![];
        while let Some(row) = parts.next().filter(|r| !r.is_empty()) {
            let raw = row.strip_prefix(b":").context(msg!(invalid_tree_record))?;
            let fields: Vec<_> = raw.split(|b| *b == 32).collect();
            ensure!(fields.len() == 5, msg!(invalid_tree_record));
            files.push(File {
                path: path(parts.next().unwrap_or_default())?,
                kind: display(fields[4]),
                old: display(fields[2]),
                new: display(fields[3]),
                partial: false,
                modes: format!("{} {}", display(fields[0]), display(fields[1])),
            })
        }
        Ok(files)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Edge {
    pub from: u16,
    pub to: u16,
    pub color: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GraphRow {
    pub lane: usize,
    pub color: u16,
    pub below: Vec<Edge>,
}

impl GraphRow {
    pub(crate) fn last_lane(&self) -> usize {
        self.below
            .iter()
            .fold(self.lane, |max, edge| max.max(edge.from as usize).max(edge.to as usize))
    }
}

fn layout(rows: &mut [Commit], unfiltered: bool) {
    layout_window(rows, &[], unfiltered && rows.len() == PAGE);
}

pub(crate) type Lanes = Vec<(String, u16)>;

fn free_color(active: &[(&str, u16)]) -> u16 {
    let mut used = vec![false; active.len() + 1];
    for &(_, color) in active {
        if let Some(slot) = used.get_mut(color as usize) {
            *slot = true;
        }
    }
    used.iter().position(|&v| !v).unwrap() as u16
}

pub(crate) fn layout_window(rows: &mut [Commit], start: &[(String, u16)], continues: bool) -> Lanes {
    let mut checkpoint = Vec::new();
    let visible: HashSet<_> = rows.iter().map(|row| row.id.as_str()).collect();
    let mut active: Vec<_> = start.iter().map(|(id, c)| (id.as_str(), *c)).collect();
    let mut graph = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        let incoming = active.iter().position(|&(id, _)| id == row.id);
        let lane = incoming.unwrap_or(active.len());
        let color = incoming.map_or_else(|| free_color(&active), |n| active[n].1);
        let mut below = Vec::with_capacity(active.len() + row.parents.len());
        for (slot, &(_, tint)) in active.iter().enumerate() {
            if slot != lane {
                below.push(Edge {
                    from: slot as u16,
                    to: slot as u16,
                    color: tint,
                });
            }
        }
        let next = rows.get(i + 1).map(|r| r.id.as_str());
        let mut keep_lane = false;
        for (n, parent) in row.parents.iter().enumerate() {
            if !visible.contains(parent.as_str()) && (!continues || below.len() >= PAGE) {
                continue;
            }
            let target = parent.as_str();
            let to = if n == 0 {
                keep_lane = true;
                if incoming.is_some() {
                    active[lane].0 = target;
                } else {
                    active.push((target, color));
                }
                lane
            } else if let Some(slot) = active.iter().position(|&(id, _)| id == target) {
                slot
            } else {
                let tint = free_color(&active);
                // Put the incoming branch on the left when a separate merge starts beside an open line.
                if incoming.is_none() && lane > 0 && n == 1 && next == Some(target) {
                    active.insert(0, (target, tint));
                    for edge in &mut below {
                        edge.to += 1;
                    }
                    0
                } else {
                    active.push((target, tint));
                    active.len() - 1
                }
            };
            below.push(Edge {
                from: lane as u16,
                to: to as u16,
                color: active[to].1,
            });
        }
        if !keep_lane && let Some(slot) = incoming {
            active.remove(slot);
            for edge in &mut below {
                if edge.to as usize > slot {
                    edge.to -= 1;
                }
            }
        }
        // Join at the shared parent. Move the remaining lanes without changing their colors.
        if let Some(next) = next
            && let Some(dest) = active.iter().position(|&(id, _)| id == next)
        {
            for slot in (dest + 1..active.len()).rev() {
                if active[slot].0 == next {
                    active.remove(slot);
                    for edge in &mut below {
                        if edge.to as usize == slot {
                            edge.to = dest as u16;
                        } else if edge.to as usize > slot {
                            edge.to -= 1;
                        }
                    }
                }
            }
        }
        if i + 1 == PAGE {
            checkpoint = active.iter().map(|&(id, c)| (id.to_owned(), c)).collect();
        }
        graph.push(GraphRow { lane, color, below });
    }
    for (row, graph) in rows.iter_mut().zip(graph) {
        row.graph = graph;
    }
    checkpoint
}

pub(crate) fn parse_log(data: &[u8]) -> Result<Vec<Commit>> {
    parse_rows(data, false)
}
fn parse_rows(data: &[u8], follow: bool) -> Result<Vec<Commit>> {
    let mut fields = data.split(|c| *c == 0).peekable();
    if follow {
        fields.next();
    }
    let mut rows = Vec::new();
    while let Some(id) = fields.next().filter(|s| !s.is_empty()) {
        ensure!(id.len() == 40 && id.iter().all(u8::is_ascii_hexdigit), msg!(invalid_history));
        let mut next = |max| {
            String::from_utf8_lossy(fields.next().unwrap_or_default())
                .chars()
                .take(max)
                .collect::<String>()
        };
        rows.push(Commit {
            id: display(id),
            parents: next(8200).split_whitespace().take(200).map(String::from).collect(),
            title: next(512),
            author: next(120),
            date: next(16),
            refs: next(512),
            followed: if follow {
                let raw = fields.next().context(msg!(invalid_history))?;
                let mut parts = raw.strip_prefix(b"\n:").context(msg!(invalid_tree_record))?.split(|&b| b == b' ');
                let [old_mode, new_mode, old, new, kind] = std::array::from_fn(|_| parts.next().unwrap_or_default());
                ensure!(old.len() == 40 && new.len() == 40 && !kind.is_empty(), msg!(invalid_tree_record));
                let mut file = fields.next().context(msg!(invalid_path))?;
                if matches!(kind[0], b'R' | b'C') {
                    file = fields.next().context(msg!(invalid_path))?;
                }
                ensure!(!file.is_empty(), msg!(invalid_path));
                while fields.peek().is_some_and(|v| !v.is_empty()) {
                    fields.next();
                }
                fields.next();
                Some(File {
                    path: path(file)?,
                    kind: display(&kind[..1]),
                    old: display(old),
                    new: display(new),
                    modes: format!("{} {}", display(old_mode), display(new_mode)),
                    partial: false,
                })
            } else {
                None
            },
            ..Default::default()
        })
    }
    Ok(rows)
}

#[cfg(test)]
mod tests;
