use super::*;
use crate::workflow::{PushPlan, PushResult, PushTargets, Target};

pub(super) struct Review {
    pub editor: panel::MessageEditor,
    pub drafts: HashMap<(PathBuf, Option<String>), String>,
    pub amend: Option<(String, String)>,
    pub show_after: Option<(Mode, PathBuf)>,
    pub plan: Option<PushPlan>,
    pub targets: Option<PushTargets>,
    pub outgoing: usize,
    pub return_mode: Mode,
    pub split: bool,
    pub fold: bool,
    pub ignore: bool,
    pub projection: crate::alignment::Projection,
    pub change: usize,
    pub horizontal: Pixels,
    pub file_scroll: UniformListScrollHandle,
    pub last_commit: Option<String>,
}
impl Review {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        let editor = panel::MessageEditor::new(window, cx);
        Self {
            editor,
            drafts: HashMap::new(),
            amend: None,
            show_after: None,
            plan: None,
            targets: None,
            outgoing: 0,
            return_mode: Mode::History,
            split: true,
            fold: true,
            ignore: false,
            projection: Default::default(),
            change: 0,
            horizontal: px(0.),
            file_scroll: UniformListScrollHandle::new(),
            last_commit: None,
        }
    }
    pub(super) fn reset(&mut self, root: Option<&PathBuf>, active: Option<String>) {
        self.plan = None;
        self.targets = None;
        self.last_commit = None;
        self.show_after = None;
        self.amend = None;
        let value = root.and_then(|p| self.drafts.get(&(p.clone(), active))).map_or("", String::as_str);
        self.editor.set(value);
    }
}
impl View {
    pub(super) fn in_commit(&self) -> bool {
        matches!(self.mode, Mode::Work | Mode::Index)
    }
    pub(super) fn remember_draft(&mut self) {
        if self.trusted() {
            let text = self
                .review
                .amend
                .as_ref()
                .map_or_else(|| self.review.editor.value(), |(_, text)| text.clone());
            self.review
                .drafts
                .insert((self.repo().root, self.workspace.lists.active.clone()), text);
        }
    }
    pub(super) fn review(&mut self, cx: &mut Context<Self>) {
        if !self.trusted() {
            self.status(msg!(trust_this_repository_first), true, cx);
            return;
        }
        self.review.plan = None;
        self.review.targets = None;
        self.review.last_commit = None;
        self.mode = if self.list(Mode::Index).is_empty() {
            Mode::Work
        } else {
            Mode::Index
        };
        self.clear();
        self.select(0, cx);
        self.review.file_scroll.scroll_to_item(0, ScrollStrategy::Top);
    }
    pub(super) fn review_after_scan(&mut self, changed: bool, cx: &mut Context<Self>) {
        let wanted = self
            .review
            .show_after
            .take()
            .or_else(|| self.file.as_ref().map(|f| (self.mode, f.path.clone())));
        if let Some((mode, path)) = wanted {
            for m in [mode, if mode == Mode::Work { Mode::Index } else { Mode::Work }] {
                if let Some(i) = self.list(m).iter().position(|f| f.path == path) {
                    if changed || self.selected.is_empty() {
                        self.mode = m;
                        self.select(i, cx);
                    }
                    return;
                }
            }
        }
        if changed || self.file.is_none() {
            self.mode = if self.list(Mode::Index).is_empty() {
                Mode::Work
            } else {
                Mode::Index
            };
            self.clear();
            self.select(0, cx)
        }
    }
    pub(super) fn toggle_file(&mut self, mode: Mode, i: usize, cx: &mut Context<Self>) {
        if !self.in_commit() || !matches!(mode, Mode::Work | Mode::Index) {
            return;
        }
        let Some(f) = self.list(mode).get(i).cloned() else { return };
        let unstage = mode == Mode::Index;
        if !unstage && self.state.staged.iter().any(|w| w.path == f.path) {
            self.dialog(
                cx,
                || panel::confirm(msg!(include_file), msg!(overwrite_staged), msg!(include_file)).then_some(()),
                move |s, _, cx| s.include(f, false, cx),
            );
        } else if unstage && self.state.work.iter().any(|w| w.path == f.path) {
            self.dialog(
                cx,
                || panel::confirm(msg!(unstage), msg!(part_warning), msg!(unstage)).then_some(()),
                move |s, _, cx| s.include(f, unstage, cx),
            );
        } else {
            self.include(f, unstage, cx)
        }
    }
    pub(super) fn include_tracked(&mut self, cx: &mut Context<Self>) {
        if !self.in_commit() {
            return;
        }
        let review = self.state.clone();
        let paths = review.staged.iter().map(|f| &f.path).collect::<BTreeSet<_>>();
        let selection = self.scope(Mode::Work);
        let work = self.list(Mode::Work);
        let mixed = work.iter().any(|f| f.kind != "?" && paths.contains(&f.path));
        let Some(first) = work.iter().find(|f| f.kind != "?") else {
            return;
        };
        let first = first.path.clone();
        let apply = move |s: &mut Self, _, cx: &mut Context<Self>| {
            s.review.show_after = Some((Mode::Index, first));
            s.write(cx, false, move |r| r.stage_tracked(&review, selection.as_ref()));
        };
        if mixed {
            self.dialog(
                cx,
                || panel::confirm(msg!(include_tracked), msg!(overwrite_staged), msg!(include_tracked)).then_some(()),
                apply,
            )
        } else {
            apply(self, (), cx)
        }
    }
    fn include(&mut self, f: File, unstage: bool, cx: &mut Context<Self>) {
        self.review.show_after = Some((if unstage { Mode::Work } else { Mode::Index }, f.path.clone()));
        let head = self.state.head.clone();
        self.write(cx, false, move |r| {
            let current = r.status()?;
            let files = if unstage { &current.staged } else { &current.work };
            ensure!(current.head == head && files.contains(&f), msg!(file_status_changed_refresh_first));
            r.stage(&f.path, unstage)
        })
    }
    pub(super) fn toggle_amend(&mut self, cx: &mut Context<Self>) {
        if !self.in_commit() {
            return;
        }
        if let Some((_, text)) = self.review.amend.take() {
            self.review.editor.set(&text);
            return;
        }
        let head = self.state.head.clone();
        if head.len() != 40 {
            return;
        }
        self.busy = true;
        self.status(msg!(amend_loading), false, cx);
        self.job(
            cx,
            move |r| {
                let text = display(&r.read(&["log", "-1", "--no-show-signature", "--format=%B", &head], &[])?);
                Ok((head, text))
            },
            |s, res, cx| {
                s.busy = false;
                match res {
                    Ok((head, message)) => {
                        s.review.amend = Some((head, s.review.editor.value()));
                        s.review.editor.set(message.trim_end());
                        s.status("", false, cx)
                    }
                    Err(e) => s.status(format!("{e:#}"), true, cx),
                }
                if s.dirty {
                    s.refresh(cx)
                }
            },
        );
    }
    fn reject_commit(&mut self, reason: &'static str, cx: &mut Context<Self>) {
        self.notify_git(Kind::Failure, msg!(commit_blocked), reason, cx);
        self.status(reason, true, cx)
    }
    pub(super) fn submit(&mut self, push: bool, cx: &mut Context<Self>) {
        if !self.in_commit() || !self.trusted() {
            return;
        }
        let review = self.state.clone();
        let text = self.review.editor.value();
        if self.review.amend.as_ref().is_some_and(|(head, _)| head != &review.head) {
            self.reject_commit(msg!(amend_changed), cx);
            return;
        }
        if !review.conflicts.is_empty() {
            self.reject_commit(msg!(review_conflicts), cx);
            return;
        }
        if text.trim().is_empty() {
            self.reject_commit(msg!(commit_empty), cx);
            return;
        }
        let amend = self.review.amend.is_some();
        let selection = self.scope(Mode::Index);
        if selection.is_some() && !review.operation.is_empty() {
            self.reject_commit(msg!(list_operation), cx);
            return;
        }
        if !amend && self.list(Mode::Index).is_empty() && review.operation != msg!(merge) {
            self.reject_commit(msg!(commit_pending), cx);
            return;
        }
        let branch = review.branch.clone();
        let sent = text.clone();
        let subject = text.trim().lines().next().unwrap_or_default().chars().take(160).collect::<String>();
        self.busy = true;
        self.notify_git(Kind::Working, format!(msg!(commit_progress), branch), subject.clone(), cx);
        self.status(msg!(running_git), false, cx);
        self.job(
            cx,
            move |r| r.serial(true, || r.commit_review(&review, &text, amend, selection.as_ref())),
            move |s, v, cx| {
                s.busy = false;
                match v {
                    Err(e) => {
                        s.notify_git(Kind::Failure, msg!(commit_failed), format!("{e:#}"), cx);
                        s.status(format!("{e:#}"), true, cx);
                        s.refresh(cx)
                    }
                    Ok(oid) => {
                        let short = oid.chars().take(8).collect::<String>();
                        if s.review.editor.value() == sent {
                            s.review.editor.set("")
                        }
                        s.review.amend = None;
                        s.review.drafts.remove(&(s.repo().root, s.workspace.lists.active.clone()));
                        s.clear();
                        s.status(format!(msg!(commit_done), short, branch), false, cx);
                        if push {
                            s.review.last_commit = Some(short);
                            s.preview(None, cx)
                        } else {
                            s.notify_git(Kind::Local, msg!(commit_success), format!("{branch}  ·  {short}\n{subject}"), cx);
                            s.refresh(cx)
                        }
                    }
                }
            },
        );
    }
    pub(super) fn preview(&mut self, target: Option<Target>, cx: &mut Context<Self>) {
        if !self.trusted() {
            self.status(msg!(trust_this_repository_first), true, cx);
            return;
        }
        if self.mode != Mode::Push {
            self.review.return_mode = if self.in_commit() { Mode::Index } else { Mode::History };
        }
        self.busy = true;
        let detail = self.review.last_commit.as_ref().map_or_else(
            || target.as_ref().map_or_else(|| self.state.branch.clone(), Target::name),
            |id| format!(msg!(commit_done), id, self.state.branch),
        );
        self.notify_git(Kind::Working, msg!(push_loading), detail, cx);
        self.status(msg!(push_loading), false, cx);
        self.job(
            cx,
            move |r| {
                let targets = r.push_targets()?;
                let plan = r.plan_for(&targets, target);
                Ok((targets, plan))
            },
            |s, res, cx| {
                s.busy = false;
                match res {
                    Ok((targets, plan)) => {
                        s.mode = Mode::Push;
                        s.review.targets = Some(targets);
                        match plan {
                            Ok(plan) => {
                                s.notice = None;
                                s.review.plan = Some(plan);
                                s.outgoing(0, cx);
                                s.status("", false, cx)
                            }
                            Err(e) => s.target_error(e, cx),
                        }
                    }
                    Err(e) => {
                        let message = s.review.last_commit.take().map_or_else(
                            || format!("{e:#}"),
                            |id| format!(msg!(commit_failed_push), id, format_args!("{e:#}")),
                        );
                        s.back(cx);
                        s.notify_git(Kind::Failure, msg!(push_preview_failed), &message, cx);
                        s.status(message, true, cx)
                    }
                }
                s.refresh(cx)
            },
        );
    }
    pub(super) fn outgoing(&mut self, index: usize, cx: &mut Context<Self>) {
        self.review.outgoing = index;
        self.files.clear();
        self.clear();
        let Some(c) = self.review.plan.as_ref().and_then(|p| p.commits.get(index)).cloned() else {
            return;
        };
        self.load_revision(c, cx)
    }
    pub(super) fn load_revision(&mut self, c: Commit, cx: &mut Context<Self>) {
        let id = self.detail_gen;
        self.reading = true;
        self.job(
            cx,
            move |r| r.files(&c),
            move |s, v, cx| {
                if id != s.detail_gen {
                    return;
                }
                s.reading = false;
                match v {
                    Ok(files) => {
                        s.files = files;
                        s.select(0, cx)
                    }
                    Err(e) => s.status(format!("{e:#}"), true, cx),
                }
            },
        );
    }
    fn target_error(&mut self, error: anyhow::Error, cx: &mut Context<Self>) {
        self.review.plan = None;
        self.outgoing(0, cx);
        let message = self.review.last_commit.as_ref().map_or_else(
            || format!("{error:#}"),
            |id| format!(msg!(commit_failed_push), id, format_args!("{error:#}")),
        );
        self.notify_git(Kind::Failure, msg!(push_preview_failed), &message, cx);
        self.status(message, true, cx)
    }
    pub(super) fn destination(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(targets) = &self.review.targets else { return };
        let options = targets.options();
        if let Some(index) = index {
            if let Some(target) = options.get(index) {
                self.preview(Some(target.clone()), cx)
            }
            return;
        }
        let initial = self.review.plan.as_ref().map_or_else(|| options[0].name(), |p| p.target.name());
        let hint = format!(msg!(target_format), targets.remotes.join(", "));
        let mut labels = options.iter().map(Target::name).collect::<Vec<_>>();
        labels.push(String::new());
        labels.push(msg!(push_custom).into());
        self.dialog(
            cx,
            move || panel::choices(&labels),
            move |s, i, cx| {
                if let Some(target) = options.get(i) {
                    s.preview(Some(target.clone()), cx);
                    return;
                }
                s.dialog(
                    cx,
                    move || panel::input(msg!(choose_target), &hint, &initial, true, msg!(apply)),
                    |s, v, cx| {
                        let Some(targets) = &s.review.targets else { return };
                        match targets.parse(v.trim()) {
                            Ok(t) => s.preview(Some(t), cx),
                            Err(e) => s.target_error(e, cx),
                        }
                    },
                )
            },
        )
    }
    pub(super) fn back(&mut self, cx: &mut Context<Self>) {
        if self.mode != Mode::Push {
            return;
        }
        self.review.plan = None;
        self.review.targets = None;
        let committed = self.review.last_commit.take();
        if self.review.return_mode == Mode::Index {
            self.review(cx)
        } else {
            self.mode = Mode::History;
            self.clear()
        }
        if let Some(id) = committed {
            let message = format!(msg!(commit_done), id, self.state.branch);
            self.notify_git(Kind::Local, msg!(commit_success), &message, cx);
            self.status(message, false, cx)
        }
    }
    pub(super) fn push(&mut self, cx: &mut Context<Self>) {
        if self.mode != Mode::Push {
            return;
        }
        let Some(plan) = self.review.plan.clone().filter(|p| p.can_push()) else {
            return;
        };
        let title = format!(msg!(push_confirm), plan.target.name());
        let detail = format!(
            "{}\n{}\n\n{}",
            label(&self.repo().root),
            plan.confirmation(),
            msg!(push_confirm_hint)
        );
        self.dialog(
            cx,
            move || Some(panel::confirm(&title, &detail, msg!(push_ready))),
            move |s, confirmed, cx| {
                if confirmed {
                    s.send_push(plan, cx)
                } else {
                    s.notify_git(
                        Kind::Cancelled,
                        msg!(push_cancelled),
                        format!("{}\n{}", plan.route(), msg!(push_kept)),
                        cx,
                    );
                }
            },
        );
    }
    fn send_push(&mut self, plan: PushPlan, cx: &mut Context<Self>) {
        let (tx, rx) = async_channel::bounded::<crate::ipc::Prompt>(1);
        cx.spawn(async move |_, _| {
            while let Ok(p) = rx.recv().await {
                p.present()
            }
        })
        .detach();
        self.busy = true;
        let progress = format!(msg!(push_progress), plan.target.name());
        self.notify_git(Kind::Working, &progress, plan.confirmation(), cx);
        self.status(progress, false, cx);
        self.job(
            cx,
            move |r| {
                let result = r
                    .serial(true, || r.push_review(&plan, tx))
                    .map_err(|e| anyhow::anyhow!("{}  ·  {}\n{e:#}", plan.route(), &plan.head[..8]))?;
                Ok((
                    result.title(),
                    result.detail(&plan),
                    matches!(result, PushResult::TrackingWarning(_)),
                ))
            },
            move |s, res, cx| {
                s.busy = false;
                match res {
                    Ok((title, detail, warning)) => {
                        s.review.last_commit = None;
                        s.back(cx);
                        s.notify_git(if warning { Kind::Warning } else { Kind::Success }, title, &detail, cx);
                        s.status(detail, warning, cx)
                    }
                    Err(e) => {
                        s.notify_git(Kind::Failure, msg!(push_failed), format!("{e:#}"), cx);
                        s.status(format!("{e:#}"), true, cx)
                    }
                }
                s.refresh(cx)
            },
        )
    }
    pub(super) fn seek(&mut self, delta: isize) {
        let hunks = &self.patch.layout.hunks;
        if hunks.is_empty() {
            return;
        }
        self.review.change = (self.review.change as isize + delta).rem_euclid(hunks.len() as isize) as usize;
        let (single, pair) = hunks[self.review.change];
        self.scroll.scroll_to_item(
            self.review.projection.position(if self.review.split { pair } else { single }),
            ScrollStrategy::Center,
        )
    }
}
