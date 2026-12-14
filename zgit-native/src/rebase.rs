use crate::{actions::Position, git::Repo, panel};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use tokio::process::Command;

const OPS: [&str; 6] = ["pick", "reword", "edit", "squash", "fixup", "drop"];

struct Step<'a> {
    command: usize,
    hash: &'a str,
    body: &'a str,
    title: &'a str,
}

pub(crate) struct Plan<'a> {
    source: &'a str,
    steps: Vec<Step<'a>>,
}

fn directive(line: &str) -> bool {
    let line = line.trim_start_matches([' ', '\t']);
    !line.trim_end_matches(['\r', '\n']).is_empty() && !line.starts_with('#')
}

impl<'a> Plan<'a> {
    pub(crate) fn parse(source: &'a str) -> Option<Self> {
        let mut steps = Vec::new();
        for raw in source.lines().filter(|l| directive(l)) {
            let line = raw.trim_start_matches([' ', '\t']);
            let split = line.find([' ', '\t'])?;
            let op = &line[..split];
            let command = OPS.iter().position(|s| *s == op || &s[..1] == op)?;
            let body = &line[split..];
            let tail = body.trim_start_matches([' ', '\t']);
            let hash = tail.split_ascii_whitespace().next()?;
            if !(4..=40).contains(&hash.len()) || !hash.bytes().all(|b| b.is_ascii_hexdigit()) || steps.len() >= 512 {
                return None;
            }
            let title = tail[hash.len()..].trim_start();
            steps.push(Step {
                command,
                hash,
                body,
                title: title.strip_prefix("# ").unwrap_or(title),
            });
        }
        (!steps.is_empty()).then_some(Self { source, steps })
    }

    pub(crate) fn render(&self, changes: &[(usize, usize)]) -> Result<String> {
        ensure!(changes.len() == self.steps.len(), msg!(plan_mismatch));
        let mut seen = vec![false; changes.len()];
        let mut kept = false;
        let mut out = String::with_capacity(self.source.len());
        let mut iter = changes.iter().enumerate();
        for line in self.source.split_inclusive('\n') {
            if !directive(line) {
                out.push_str(line);
                continue;
            }
            let (slot, &(idx, op)) = iter.next().context(msg!(plan_mismatch))?;
            ensure!(idx < seen.len() && !seen[idx] && op < OPS.len(), msg!(plan_mismatch));
            seen[idx] = true;
            ensure!(kept || !matches!(op, 3 | 4), msg!(plan_invalid));
            kept |= op != 5;
            let step = &self.steps[idx];
            if op == step.command && idx == slot {
                out.push_str(line);
            } else {
                out.push_str(OPS[op]);
                out.push_str(step.body);
                out.push_str(&line[line.trim_end_matches(['\r', '\n']).len()..]);
            }
        }
        ensure!(kept, msg!(plan_invalid));
        Ok(out)
    }
}

pub(crate) enum Editor {
    Start,
    History { first: String, reword: bool },
    Resume,
}

impl Editor {
    pub(crate) fn edit(&self, source: &str) -> Option<String> {
        let plan = Plan::parse(source);
        if let Self::History { first, .. } = self
            && plan.as_ref().is_none_or(|p| !first.starts_with(p.steps[0].hash))
        {
            panel::show(json!({"kind":"notice","title":msg!(interactive_rebase),"detail":msg!(plan_mismatch)}));
            return None;
        }
        let Some(plan) = plan.filter(|p| !matches!(self, Self::Resume) || !matches!(p.steps[0].command, 3 | 4)) else {
            return panel::input(msg!(interactive_rebase), msg!(todo_instructions), source, false, msg!(continue));
        };
        let reword = matches!(self, Self::History { reword: true, .. });
        let rows = plan
            .steps
            .iter()
            .enumerate()
            .map(|(i, step)| {
                json!({
                    "id": i,
                    "op": if reword && i == 0 { 1 } else { step.command },
                    "hash": step.hash,
                    "subject": step.title
                })
            })
            .collect::<Vec<_>>();
        let apply = if matches!(self, Self::Resume) {
            msg!(plan_save)
        } else {
            msg!(plan_replay)
        };
        let answer = panel::show(json!({"kind":"plan","title":msg!(interactive_rebase),"rows":rows,"ok":apply}))?;
        let changes: Vec<(usize, usize)> = serde_json::from_str(&answer).ok()?;
        let result = plan.render(&changes).ok()?;
        let dropped = changes
            .iter()
            .filter(|(_, op)| *op == 5)
            .map(|(idx, _)| {
                let row = &plan.steps[*idx];
                format!("{}  {}", row.hash, row.title)
            })
            .collect::<Vec<_>>();
        if !dropped.is_empty() {
            panel::show(json!({"kind":"preview","title":msg!(plan_drop),"detail":msg!(plan_drop_hint),
                "value":dropped.join("\n"),"label":msg!(plan_remove),"ok":msg!(continue)}))?;
        }
        Some(result)
    }
}

impl Repo {
    pub(crate) fn rebase_command(&self, pos: &Position, base: &str, from_history: bool) -> Result<Command> {
        ensure!(
            !pos.protected() && self.value(&["symbolic-ref", "--quiet", "HEAD"])? == format!("refs/heads/{}", pos.branch),
            msg!(branch_protected)
        );
        let state = self.guard(pos)?;
        ensure!(state.staged.is_empty() && state.work.iter().all(|f| f.kind == "?"), msg!(log_clean));
        ensure!(!base.is_empty() && !base.starts_with('-'), msg!(enter_a_valid_name));
        let target = self.value(&["rev-parse", "--verify", "--end-of-options", &format!("{base}^{{commit}}")])?;
        let onto = if from_history {
            self.read(&["merge-base", "--is-ancestor", &target, &pos.head], &[])
                .context(msg!(plan_range))?;
            let parent = self.value(&["log", "-1", "--format=%P", "--no-show-signature", &target, "--"])?;
            ensure!(parent.len() == 40, msg!(plan_range));
            parent
        } else {
            target
        };
        let range = format!("{onto}..{}", pos.head);
        let count = self.value(&["rev-list", "--count", &range, "--"])?;
        ensure!(
            count == self.value(&["rev-list", "--count", &range, "--not", "--remotes", "--"])?,
            msg!(undo_published)
        );
        let merges = !self.value(&["rev-list", "-1", "--merges", &range, "--"])?.is_empty();
        if from_history {
            ensure!(!merges, msg!(plan_range));
            ensure!(count.parse::<usize>()? <= 512, msg!(plan_limit));
        }
        let mut cmd = self.cmd(&[
            "-c",
            "core.commentChar=#",
            "rebase",
            "-i",
            "--no-fork-point",
            "--no-update-refs",
            "--no-autostash",
        ])?;
        if merges {
            cmd.arg("--rebase-merges");
        }
        if from_history {
            cmd.args(["--no-autosquash", "--no-rebase-merges"]);
        }
        self.guard(pos)?;
        cmd.arg(onto);
        Ok(cmd)
    }
}

#[cfg(test)]
mod tests;
