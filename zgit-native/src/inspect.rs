use crate::git::{Repo, display, line};
use anyhow::{Context, Result, ensure};
use std::{collections::HashMap, path::Path};

#[derive(Debug)]
pub(crate) struct Branch {
    pub reference: String,
    pub name: String,
    pub remote: bool,
    pub current: bool,
    pub upstream: String,
    pub tracking: String,
    pub tip: String,
}

#[derive(Default)]
pub(crate) struct Attribution {
    pub id: String,
    pub author: String,
    pub date: String,
    pub summary: String,
}
pub(crate) struct Blame {
    pub lines: Vec<(usize, String)>,
    pub commits: Vec<Attribution>,
}

impl Repo {
    pub(crate) fn branches(&self) -> Result<Vec<Branch>> {
        self.branches_containing(None)
    }
    pub(crate) fn branches_containing(&self, commit: Option<&str>) -> Result<Vec<Branch>> {
        let mut args = vec![
            "for-each-ref",
            "--sort=refname",
            "--count=4097",
            "--format=%(refname)%00%(HEAD)%00%(upstream:short)%00%(upstream:track,nobracket)%00%(objectname)%00%(symref)",
        ];
        if let Some(id) = commit {
            ensure!(id.len() == 40 && id.bytes().all(|c| c.is_ascii_hexdigit()), msg!(invalid_history));
            args.extend(["--contains", id]);
        }
        args.extend(["refs/heads", "refs/remotes"]);
        let data = self.read(&args, &[])?;
        let mut items = Vec::new();
        for row in line(&data).split(|&b| b == 10).filter(|r| !r.is_empty()) {
            let fields: Vec<_> = row.split(|&b| b == 0).collect();
            ensure!(fields.len() == 6, msg!(invalid_history));
            if !fields[5].is_empty() {
                continue;
            }
            let reference = std::str::from_utf8(fields[0])?;
            let remote = reference.starts_with("refs/remotes/");
            let name = reference
                .strip_prefix(if remote { "refs/remotes/" } else { "refs/heads/" })
                .context(msg!(invalid_history))?;
            items.push(Branch {
                reference: reference.into(),
                name: name.into(),
                remote,
                current: fields[1] == b"*",
                upstream: display(fields[2]),
                tracking: display(fields[3]),
                tip: display(fields[4]),
            });
        }
        Ok(items)
    }

    pub(crate) fn switch_branch(&self, reference: &str, tip: &str, head: &str, branch: &str) -> Result<()> {
        let now = self.status()?;
        ensure!(
            now.branch == branch && now.head == head && now.operation.is_empty(),
            msg!(repository_state_changed_refresh_first)
        );
        let check = self.read(&["rev-parse", "--verify", "--end-of-options", reference], &[])?;
        ensure!(line(&check) == tip.as_bytes(), msg!(repository_state_changed_refresh_first));
        let cmd = if let Some(name) = reference.strip_prefix("refs/heads/") {
            self.cmd(&["switch", "--no-guess", "--", name])?
        } else {
            ensure!(reference.starts_with("refs/remotes/"), msg!(enter_a_valid_name));
            self.cmd(&["switch", "--track", "--", reference])?
        };
        self.write(cmd, &[])?;
        Ok(())
    }

    pub(crate) fn blame(&self, revision: &str, file: &Path) -> Result<Blame> {
        ensure!(
            revision == "HEAD" || (revision.len() == 40 && revision.bytes().all(|b| b.is_ascii_hexdigit())),
            msg!(invalid_history)
        );
        let record = self.read(&["ls-tree", "-z", revision], &[file])?;
        let entry = record
            .split(|&b| b == 9)
            .next()
            .filter(|v| !v.is_empty())
            .context(msg!(log_missing_file))?;
        let id = entry.split(|&b| b == 32).nth(2).context(msg!(invalid_history))?;
        crate::diff::text(&self.blob(std::str::from_utf8(id)?)?)?;
        let data = self.read(&["blame", "--porcelain", "--no-textconv", revision], &[file])?;
        let mut commits: Vec<Attribution> = Vec::new();
        let mut keys = HashMap::new();
        let mut lines = Vec::new();
        let mut timestamp = 0;
        let mut rows = data.split(|&b| b == 10);
        while let Some(header) = rows.next().filter(|h| !h.is_empty()) {
            let id = header.split(|&b| b == 32).next().context(msg!(invalid_history))?;
            ensure!(id.len() == 40 && id.iter().all(u8::is_ascii_hexdigit), msg!(invalid_history));
            let index = *keys.entry(id).or_insert_with(|| {
                commits.push(Attribution {
                    id: display(id),
                    ..Default::default()
                });
                commits.len() - 1
            });
            let item = &mut commits[index];
            loop {
                let row = rows.next().context(msg!(invalid_history))?;
                if let Some(text) = row.strip_prefix(b"\t") {
                    ensure!(lines.len() < 25000, msg!(text_exceeds_the_line_budget));
                    lines.push((index, display(text)));
                    break;
                } else if let Some(author) = row.strip_prefix(b"author ") {
                    item.author = display(author)
                } else if let Some(time) = row.strip_prefix(b"author-time ") {
                    timestamp = std::str::from_utf8(time)?.parse()?;
                } else if let Some(tz) = row.strip_prefix(b"author-tz ") {
                    let zone = std::str::from_utf8(tz)?.parse::<i32>()?;
                    let offset = (zone / 100 * 60 + zone % 100) * 60;
                    item.date = gix::date::Time::new(timestamp, offset)
                        .format(gix::date::time::format::ISO8601)?
                        .chars()
                        .take(10)
                        .collect()
                } else if let Some(summary) = row.strip_prefix(b"summary ") {
                    item.summary = display(summary).chars().take(256).collect()
                }
            }
        }
        Ok(Blame { lines, commits })
    }
}
