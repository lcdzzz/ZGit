use super::*;
use crate::actions::{BranchAction, Entry, Position, Replacement, StashAction, Update, UpdateMethod};
use crate::inspect::Branch;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Action {
    Menu,
    Rollback,
    RestoreFile,
    UndoFile,
    UndoCommit,
    Reflog,
    SaveStash,
    StashFile,
    Stashes,
    Update,
}

fn review(title: &str, detail: &str, label: &str, value: &str, options: &[&str], ok: &str) -> Option<usize> {
    let i = panel::show(json!({"kind":"review","title":title,"detail":detail,"label":label,"value":value,"choices":options,"ok":ok}))?
        .parse()
        .ok()?;
    (i < options.len()).then_some(i)
}

impl View {
    pub(super) fn prepare<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        job: impl FnOnce(Repo) -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        self.busy = true;
        self.status(msg!(running_git), false, cx);
        self.job(cx, job, move |s, result, cx| {
            s.busy = false;
            match result {
                Ok(value) => {
                    s.status("", false, cx);
                    done(s, value, cx)
                }
                Err(e) => s.status(format!("{e:#}"), true, cx),
            }
            if s.dirty && !s.busy {
                s.refresh(cx)
            }
        })
    }

    pub(super) fn command(&mut self, action: Action, cx: &mut Context<Self>) {
        if !self.trusted() || self.busy {
            return;
        }
        let pos = Position::from(&self.state);
        match action {
            Action::Menu => {
                let mut entries = vec![
                    (msg!(fetch), Act::Run(msg!(fetch))),
                    (msg!(push_action), Act::Preview),
                    (msg!(update_project), Act::Action(Action::Update)),
                    (msg!(new_branch), Act::Run(msg!(new_branch))),
                    (msg!(merge), Act::Run(msg!(merge))),
                    (msg!(interactive_rebase), Act::Run(msg!(rebase))),
                    ("", Act::Back),
                    (msg!(stash), Act::Action(Action::SaveStash)),
                    (msg!(stash_browse), Act::Action(Action::Stashes)),
                    ("", Act::Back),
                    (msg!(undo_commit), Act::Action(Action::UndoCommit)),
                    (msg!(recovery_log), Act::Action(Action::Reflog)),
                ];
                if self.workspace.undo.is_some() {
                    entries.push((msg!(undo_file), Act::Action(Action::UndoFile)))
                }
                let labels = entries.iter().map(|(l, _)| l.to_string()).collect::<Vec<_>>();
                self.dialog(cx, move || panel::choices(&labels), move |s, i, cx| s.act(entries[i].1, cx))
            }
            Action::UndoCommit => {
                if pos.protected() || !self.state.staged.is_empty() {
                    self.status(msg!(undo_blocked), true, cx);
                    return;
                }
                let info = format!(msg!(undo_confirm), pos.branch, pos.head);
                self.dialog(
                    cx,
                    move || panel::confirm(msg!(undo_commit), &info, msg!(continue)).then_some(()),
                    move |s, _, cx| s.write(cx, true, move |r| r.undo_commit(&pos)),
                );
            }
            Action::RestoreFile | Action::Rollback | Action::UndoFile => {
                let Some((plan, title)) = (match action {
                    Action::UndoFile => self.workspace.undo.clone().map(|v| (FilePlan::Undo(v), msg!(undo_file))),
                    Action::Rollback if self.mode == Mode::Work && self.patch.snap.is_some() => Some((
                        FilePlan::Rollback(self.patch.clone(), self.selected.clone()),
                        if self.selected.is_empty() {
                            msg!(rollback_file)
                        } else {
                            msg!(rollback_lines)
                        },
                    )),
                    Action::RestoreFile => self
                        .selected_source()
                        .map(|(f, _)| (FilePlan::Restore(f.clone()), msg!(restore_version))),
                    _ => None,
                }) else {
                    return;
                };
                self.prepare(
                    cx,
                    move |r| {
                        memory::read(|| {
                            let p = match plan {
                                FilePlan::Undo(p) => p,
                                FilePlan::Rollback(p, selected) => Arc::new(r.rollback(pos, &p, &selected)?),
                                FilePlan::Restore(f) => Arc::new(r.historical_file(pos, &f.path, &f.new)?),
                            };
                            let diff = p.preview()?;
                            Ok((p, diff))
                        })
                    },
                    move |s, (p, diff), cx| {
                        let info = format!(msg!(restore_confirm), label(&p.original.path));
                        s.dialog(
                            cx,
                            move || {
                                panel::show(json!({
                                    "kind":"preview", "title":title, "detail":info,
                                    "value":diff, "label":msg!(preview_changes), "ok":msg!(replace_file)
                                }))
                            },
                            move |s, _, cx| {
                                s.prepare(
                                    cx,
                                    move |r| r.serial(false, || r.replace_reviewed(&p)),
                                    |s, reverse, cx| {
                                        s.workspace.undo = Some(Arc::new(reverse));
                                        if s.mode == Mode::Revision {
                                            s.mode = Mode::History
                                        }
                                        s.clear();
                                        s.status(msg!(restore_done), false, cx);
                                        s.refresh(cx)
                                    },
                                )
                            },
                        );
                    },
                )
            }
            Action::Reflog | Action::Stashes => {
                let stash = action == Action::Stashes;
                self.prepare(
                    cx,
                    move |r| memory::read(|| r.records(stash)),
                    move |s, entries, cx| {
                        if entries.is_empty() {
                            s.status(msg!(record_empty), false, cx);
                            return;
                        }
                        let labels = entries.iter().map(|e| e.title.clone()).collect::<Vec<_>>();
                        s.dialog(
                            cx,
                            move || panel::choices(&labels),
                            move |s, i, cx| {
                                let e = entries.into_iter().nth(i).unwrap();
                                if stash {
                                    s.inspect_stash(e, pos, cx)
                                } else {
                                    s.go_to(
                                        Query {
                                            grep: e.id,
                                            ..Default::default()
                                        },
                                        cx,
                                    );
                                    s.status(msg!(record_action), false, cx)
                                }
                            },
                        )
                    },
                )
            }
            Action::SaveStash | Action::StashFile => {
                let file = if action == Action::StashFile {
                    let Some(f) = self.file.clone() else { return };
                    Some(f)
                } else {
                    None
                };
                self.dialog(
                    cx,
                    move || {
                        let new = if let Some(f) = &file {
                            f.kind == "?"
                        } else {
                            panel::choices(&[msg!(stash_all).into(), msg!(stash_new).into()])? == 1
                        };
                        let scope = file
                            .as_ref()
                            .map(|f| label(&f.path))
                            .unwrap_or_else(|| if new { msg!(stash_new) } else { msg!(stash_all) }.into());
                        let detail = format!("{}\n{}\n{}", pos.branch, scope, msg!(stash_name));
                        let name = panel::input(msg!(stash), &detail, "", true, msg!(stash))?;
                        Some((pos, name, new, file))
                    },
                    |s, (pos, name, new, file), cx| {
                        s.write(cx, true, move |r| {
                            r.stash_save(&pos, name.trim(), new, file.as_ref().map(|f| f.path.as_path()))
                        })
                    },
                );
            }
            Action::Update => {
                if self.state.upstream.is_empty() {
                    self.status(msg!(check_the_upstream_first), true, cx);
                    return;
                }
                if !self.state.staged.is_empty() {
                    self.status(msg!(update_staged), true, cx);
                    return;
                }
                let upstream = self.state.upstream.clone();
                let info = format!(msg!(update_request), upstream, pos.branch);
                self.dialog(
                    cx,
                    move || panel::confirm(msg!(update_project), &info, msg!(fetch_review)).then_some(()),
                    move |s, _, cx| {
                        let (tx, rx) = async_channel::bounded::<crate::ipc::Prompt>(1);
                        cx.spawn(async move |_, _| {
                            while let Ok(p) = rx.recv().await {
                                p.present()
                            }
                        })
                        .detach();
                        s.prepare(
                            cx,
                            move |r| r.serial(true, || r.fetch_update(&pos, &upstream, tx)),
                            |s, plan, cx| {
                                if s.mode == Mode::Push {
                                    s.back(cx)
                                }
                                s.refresh(cx);
                                s.update_dialog(plan, cx);
                            },
                        )
                    },
                )
            }
        }
    }
    fn update_dialog(&mut self, plan: Update, cx: &mut Context<Self>) {
        if plan.incoming == 0 {
            self.status(msg!(update_ready), false, cx);
            return;
        }
        let mut options = vec![];
        if plan.outgoing == 0 {
            options.push((msg!(update_ff), UpdateMethod::FastForward))
        }
        options.push((msg!(update_merge), UpdateMethod::Merge));
        if !plan.position.protected() {
            options.push((msg!(update_rebase), UpdateMethod::Rebase))
        }
        let summary = format!(
            msg!(update_summary),
            plan.position.branch, plan.upstream, plan.incoming, plan.outgoing
        );
        let info = if plan.dirty { msg!(update_autostash) } else { msg!(update_hint) };
        self.dialog(
            cx,
            move || {
                let labels = options.iter().map(|o| o.0).collect::<Vec<_>>();
                let i = review(&summary, info, msg!(update_changes), &plan.preview, &labels, msg!(update_apply))?;
                Some((plan, options[i].1))
            },
            |s, (plan, method), cx| s.write(cx, true, move |r| r.integrate(&plan, method)),
        )
    }
    fn inspect_stash(&mut self, e: Entry, pos: Position, cx: &mut Context<Self>) {
        let branch = pos.branch.clone();
        self.prepare(
            cx,
            move |r| memory::read(|| Ok((r.stash_preview(&e)?, e))),
            move |s, (preview, e), cx| {
                s.dialog(
                    cx,
                    move || {
                        let i = review(
                            &e.title,
                            msg!(record_hint),
                            msg!(stash_diff),
                            &preview,
                            &[msg!(stash_apply), msg!(stash_pop), msg!(stash_branch), msg!(stash_drop)],
                            msg!(continue),
                        )?;
                        let action = [StashAction::Apply, StashAction::Pop, StashAction::Branch, StashAction::Drop][i];
                        let name = if action == StashAction::Branch {
                            panel::input(msg!(stash_branch), msg!(branch_name), "", true, msg!(new_branch))?
                        } else {
                            let title = [msg!(stash_apply), msg!(stash_pop), msg!(stash_branch), msg!(stash_drop)][i];
                            panel::confirm(title, &format!("{}\n{}\n{}", branch, e.title, msg!(stash_notice)), title).then(String::new)?
                        };
                        Some((action, name, e))
                    },
                    move |s, (action, name, e), cx| s.write(cx, true, move |r| r.stash_change(&pos, &e, action, name.trim())),
                )
            },
        )
    }
    pub(super) fn branch_actions(&self, b: &Branch) -> Vec<(BranchAction, &'static str)> {
        use BranchAction::*;
        let mut items = vec![(New, msg!(branch_new))];
        if b.remote {
            items.push((Track, msg!(branch_upstream)))
        }
        if !b.current {
            items.push((Merge, msg!(branch_merge)));
            if !Position::from(&self.state).protected() {
                items.push((Rebase, msg!(branch_rebase)))
            }
        }
        if !b.remote && !matches!(b.name.as_str(), "main" | "stable" | "master") {
            items.push((Rename, msg!(branch_rename)));
            if !b.current {
                items.push((Delete, msg!(branch_delete)))
            }
        }
        items
    }
    pub(super) fn branch_action(&mut self, i: usize, action: BranchAction, title: &'static str, cx: &mut Context<Self>) {
        let b = &self.workspace.branches[i];
        let pos = Position::from(&self.state);
        let info = format!(msg!(branch_target), b.name, b.tip.chars().take(8).collect::<String>(), pos.branch);
        let reference = b.reference.clone();
        let tip = b.tip.clone();
        self.dialog(
            cx,
            move || {
                if matches!(action, BranchAction::New | BranchAction::Rename) {
                    panel::input(title, &format!("{}\n{}", info, msg!(branch_name)), "", true, msg!(continue))
                } else {
                    panel::confirm(title, &info, msg!(continue)).then(String::new)
                }
            },
            move |s, name, cx| s.write(cx, true, move |r| r.change_branch(&pos, &reference, &tip, action, name.trim())),
        )
    }
}

enum FilePlan {
    Undo(Arc<Replacement>),
    Rollback(Arc<Patch>, BTreeSet<usize>),
    Restore(File),
}
