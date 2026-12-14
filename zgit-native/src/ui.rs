mod changelists;
mod commands;
mod dashboard;
mod feedback;
use commands::Action;
use dashboard::{Board, Dashboard};
use feedback::{Kind, Notice};
mod history;
mod tree;
mod workspace;
use history::{Filter, History, Load, ROW_HEIGHT};
use workspace::{Tool, Workspace};
mod render;
mod review;
use crate::{
    diff::Patch,
    git::{CPU, File, Repo, State, display, label},
    graph::{Commit, PAGE, Query},
    memory,
    merge::Resolution,
    panel, watch,
};
use anyhow::{Result, ensure};
use gpui::{prelude::*, *};
use serde_json::json;
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

actions!(
    zgit,
    [
        Quit,
        NewWindow,
        ShowBoard,
        Close,
        Open,
        Refresh,
        Search,
        CommitIndex,
        ShowHistory,
        Submit,
        SubmitPush,
        ShowPush,
        PrevChange,
        NextChange,
        Back,
        ShowDiff,
        HistoryEnter,
        HistoryUp,
        HistoryDown,
        HistoryCopy
    ]
);
#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    History,
    Work,
    Index,
    Conflict,
    Revision,
    Push,
}
#[derive(Clone, Copy, Debug)]
enum Act {
    Board(Board),
    Action(Action),
    Tool(Tool),
    Open,
    Trust,
    Git,
    Refresh,
    Tab(usize),
    Close,
    Mode(Mode),
    File(usize),
    Revision(usize),
    FilePage(usize),
    Stage,
    Partial,
    Line(usize, bool),
    Review,
    Amend,
    Submit(bool),
    Pick(Mode, usize),
    Toggle(Mode, usize),
    IncludeTracked,
    Preview,
    Push,
    Outgoing(usize),
    Destination(Option<usize>),
    Back,
    Split,
    Seek(isize),
    Resolve,
    Retry,
    Find,
    ResetLog,
    CopyHash,
    Base,
    ToggleDetails,
    ToggleTools,
    Filter(Filter),
    All,
    Group,
    Lists,
    Run(&'static str),
    Cancel,
    Detail,
    ToggleNotice,
    NoticeDetails,
    Jump,
    Full,
}
struct View {
    board: Dashboard,
    workspace: Workspace,
    review: review::Review,
    focus: FocusHandle,
    tabs: Vec<Repo>,
    active: usize,
    git: PathBuf,
    mode: Mode,
    state: State,
    query: Query,
    log: Vec<Commit>,
    history: History,
    revision: Option<Commit>,
    files: Vec<File>,
    file: Option<File>,
    patch: Arc<Patch>,
    selected: BTreeSet<usize>,
    highlight: String,
    retry: Option<Resolution>,
    watcher: Option<watch::Subscription>,
    generation: u64,
    detail_gen: u64,
    busy: bool,
    dirty: bool,
    loading: bool,
    reading: bool,
    message: String,
    notice: Option<Notice>,
    error: bool,
    scroll: UniformListScrollHandle,
    log_scroll: UniformListScrollHandle,
}
impl View {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            focus,
            board: Default::default(),
            workspace: Default::default(),
            review: review::Review::new(window, cx),
            tabs: vec![],
            active: 0,
            git: crate::platform::process::default_git(),
            mode: Mode::History,
            state: Default::default(),
            query: Default::default(),
            log: vec![],
            history: History::new(window, cx),
            revision: None,
            files: vec![],
            file: None,
            patch: Default::default(),
            selected: Default::default(),
            highlight: String::new(),
            retry: None,
            watcher: None,
            generation: 0,
            detail_gen: 0,
            busy: false,
            dirty: false,
            loading: false,
            reading: false,
            message: String::new(),
            notice: None,
            error: false,
            scroll: UniformListScrollHandle::new(),
            log_scroll: UniformListScrollHandle::new(),
        }
    }
    fn repo(&self) -> Repo {
        self.tabs[self.active].clone()
    }
    fn trusted(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|r| r.layout.is_some())
    }
    fn status(&mut self, msg: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.message = msg.into();
        self.error = error;
        cx.notify()
    }
    fn clear(&mut self) {
        self.workspace.blame = None;
        self.review.projection = Default::default();
        self.detail_gen += 1;
        self.file = None;
        self.patch = Default::default();
        self.selected.clear();
        self.reading = false;
    }
    fn activate(&mut self, i: usize, cx: &mut Context<Self>) {
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            if index != i
                && let Some(layout) = &mut tab.layout
                && layout.objects.get().is_some()
            {
                layout.objects = Default::default();
            }
        }
        self.active = i;
        self.notice = None;
        self.workspace = Workspace {
            generation: self.workspace.generation + 1,
            ..Default::default()
        };
        self.message.clear();
        self.error = false;
        if self.trusted()
            && let Err(e) = self.load_settings()
        {
            self.workspace.settings_blocked = true;
            self.status(format!("{e:#}"), true, cx)
        }
        self.watcher = None;
        self.state = Default::default();
        self.query = Default::default();
        self.log = vec![];
        self.history.reset();
        self.history.base = None;
        self.history.base_file = None;
        self.history.search.clear();
        self.log_scroll = UniformListScrollHandle::new();
        self.revision = None;
        self.files = vec![];
        self.highlight.clear();
        self.retry = None;
        self.mode = if self.trusted() { Mode::Index } else { Mode::History };
        self.review
            .reset(self.tabs.get(i).map(|r| &r.root), self.workspace.lists.active.clone());
        self.clear();
        self.generation += 1;
        self.loading = false;
        self.dirty = false;
        if !self.tabs.is_empty() {
            self.refresh(cx)
        }
        cx.notify();
    }
    fn open(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        if self.tabs.len() >= crate::batch::MAX_ROOTS && !self.tabs.iter().any(|r| r.root == p) {
            self.status(msg!(ws_invalid), true, cx);
            return;
        }
        self.remember_draft();
        let i = self.tabs.iter().position(|r| r.root == p).unwrap_or_else(|| {
            self.tabs.push(Repo::restricted(p, self.git.clone()));
            self.tabs.len() - 1
        });
        self.activate(i, cx);
    }
    fn job<T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        work: impl FnOnce(Repo) -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, Result<T>, &mut Context<Self>) + 'static,
    ) {
        let repo = self.repo();
        let (tx, rx) = async_channel::bounded(1);
        CPU.spawn(move || {
            let _ = tx.send_blocking(work(repo));
        });
        cx.spawn(async move |this, cx| {
            if let Ok(v) = rx.recv().await {
                let _ = this.update(cx, |s, cx| {
                    done(s, v, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }
    fn pick_path(
        &self,
        cx: &mut Context<Self>,
        kind: crate::platform::Picker,
        done: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
    ) {
        let picker = crate::platform::pick(cx, kind);
        let root = self.tabs.get(self.active).map(|r| r.root.clone());
        cx.spawn(async move |this, cx| {
            let path = picker.await;
            let _ = this.update(cx, |s, cx| {
                if !s.busy && root == s.tabs.get(s.active).map(|r| r.root.clone()) {
                    match path {
                        Ok(Some(p)) => done(s, p, cx),
                        Ok(None) => return,
                        Err(e) => s.status(format!("{e:#}"), true, cx),
                    }
                    cx.notify();
                }
            });
        })
        .detach()
    }
    fn dialog<T: 'static>(
        &self,
        cx: &mut Context<Self>,
        ask: impl FnOnce() -> Option<T> + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let root = self.tabs.get(self.active).map(|r| r.root.clone());
        cx.spawn(async move |this, cx| {
            if let Some(value) = ask() {
                let _ = this.update(cx, |s, cx| {
                    if !s.busy && root == s.tabs.get(s.active).map(|r| r.root.clone()) {
                        done(s, value, cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach()
    }
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.scan(Default::default(), cx)
    }
    fn scan(&mut self, paths: BTreeSet<PathBuf>, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            return;
        }
        if self.busy || self.loading {
            self.dirty = true;
            return;
        }
        self.generation += 1;
        let g = self.generation;
        self.loading = true;
        self.dirty = false;
        if paths.is_empty() && self.workspace.open {
            self.load_branches(cx)
        }
        if paths.is_empty() && self.mode == Mode::History && self.workspace.blame.is_none() {
            self.fetch_log(Load::Refresh, cx);
        }
        if !self.trusted() {
            self.loaded(cx);
        }
        if self.trusted() {
            let partial = !paths.is_empty();
            self.job(
                cx,
                move |r| {
                    let filter = paths.iter().map(|p| p.as_path()).collect::<Vec<_>>();
                    let status = r.status_paths(&filter)?;
                    Ok((status, paths))
                },
                move |s, v, cx| {
                    if g != s.generation {
                        return;
                    }
                    match v {
                        Ok((state, paths)) => {
                            if !paths.is_empty() {
                                if !s.state.merge_paths(state, &paths) {
                                    s.dirty = true;
                                } else {
                                    s.sort_groups();
                                    if s.in_commit() && s.file.as_ref().is_none_or(|f| paths.iter().any(|p| f.path.starts_with(p))) {
                                        s.review_after_scan(true, cx);
                                    }
                                    if s.mode == Mode::Conflict {
                                        s.clear();
                                        s.select(0, cx);
                                    }
                                }
                                s.loaded(cx);
                                return;
                            }
                            let old = std::mem::replace(&mut s.state, state);
                            s.sort_groups();
                            let changed = old != s.state;
                            if s.in_commit() {
                                s.review_after_scan(changed, cx)
                            } else if s.mode == Mode::Conflict && changed {
                                s.clear();
                                s.select(0, cx)
                            }
                        }
                        Err(_) if partial => s.dirty = true,
                        Err(e) => {
                            s.state = Default::default();
                            s.sort_groups();
                            s.clear();
                            s.status(format!("{e:#}"), true, cx)
                        }
                    }
                    s.loaded(cx);
                },
            );
            if self.watcher.is_none() {
                let (tx, rx) = async_channel::bounded(1);
                let root = self.repo().root;
                let watched = root.clone();
                let pending = Arc::new(std::sync::Mutex::new(watch::Batch::default()));
                let collector = pending.clone();
                self.job(
                    cx,
                    move |r| watch::subscribe(&r, tx, collector),
                    move |s, v, cx| {
                        if s.tabs.is_empty() || s.repo().root != root {
                            return;
                        }
                        match v {
                            Ok(w) => s.watcher = Some(w),
                            Err(e) => s.status(format!(msg!(use_manual_refresh), e), true, cx),
                        }
                    },
                );
                cx.spawn(async move |this, cx| {
                    while rx.recv().await.is_ok() {
                        cx.background_executor().timer(Duration::from_millis(95)).await;
                        while rx.try_recv().is_ok() {}
                        let batch = std::mem::take(&mut *pending.lock().unwrap_or_else(|e| e.into_inner()));
                        if this
                            .update(cx, |s, cx| {
                                if s.trusted() && s.repo().root == watched {
                                    if batch.full {
                                        s.refresh(cx)
                                    } else if !batch.paths.is_empty() {
                                        s.scan(batch.paths, cx)
                                    }
                                }
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach();
            }
        }
        cx.notify();
    }
    fn loaded(&mut self, cx: &mut Context<Self>) {
        self.loading = false;
        if self.dirty {
            self.refresh(cx)
        }
    }
    fn write(&mut self, cx: &mut Context<Self>, refs: bool, work: impl FnOnce(&Repo) -> Result<()> + Send + 'static) {
        if !self.trusted() || self.busy {
            return;
        }
        self.busy = true;
        self.status(msg!(running_git), false, cx);
        self.job(
            cx,
            move |r| r.serial(refs, || work(&r)),
            |s, res, cx| {
                s.busy = false;
                match res {
                    Ok(_) => {
                        s.clear();
                        s.status(msg!(git_finished), false, cx)
                    }
                    Err(e) => {
                        s.review.show_after = None;
                        s.status(format!("{e:#}"), true, cx)
                    }
                }
                s.refresh(cx)
            },
        )
    }
    fn sort_groups(&mut self) {
        self.workspace.lists.sort(&mut self.state, self.workspace.tree);
        self.rebuild_tree();
    }
    fn list(&self, mode: Mode) -> &[File] {
        match mode {
            Mode::Work => &self.state.work[..self.workspace.lists.work],
            Mode::Index => &self.state.staged[..self.workspace.lists.staged],
            Mode::Conflict => &self.state.conflicts,
            Mode::Revision => &self.history.details.files,
            Mode::Push => &self.files,
            _ => &[],
        }
    }
    fn select(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(f) = self.list(self.mode).get(i).cloned() else { return };
        self.clear();
        self.message.clear();
        self.error = false;
        self.file = Some(f.clone());
        if self.mode == Mode::Conflict {
            return;
        }
        let work = self.mode == Mode::Work;
        let ignore = self.review.ignore;
        let id = self.detail_gen;
        self.reading = true;
        self.job(
            cx,
            move |r| memory::read(|| if ignore { r.diff_options(&f, work, true) } else { r.diff(&f, work) }),
            move |s, v, cx| {
                if id != s.detail_gen {
                    return;
                }
                s.reading = false;
                match v {
                    Ok(p) => {
                        s.review.change = 0;
                        s.review.horizontal = px(0.);
                        let first = p
                            .layout
                            .hunks
                            .first()
                            .map_or(0, |(single, pair)| if s.review.split { *pair } else { *single });
                        s.patch = Arc::new(p);
                        s.project();
                        s.scroll
                            .scroll_to_item(s.review.projection.position(first).saturating_sub(4), ScrollStrategy::Top)
                    }
                    Err(e) => s.status(format!("{e:#}"), true, cx),
                }
            },
        );
    }
    fn act(&mut self, a: Act, cx: &mut Context<Self>) {
        cx.notify();
        if let Some(stop) = &self.board.stop {
            if matches!(a, Act::Cancel) {
                stop.store(true, Ordering::Release);
                if !self.busy {
                    self.board.stop = None;
                    self.board.progress.clear();
                }
                return;
            }
            if !self.busy && matches!(a, Act::Back | Act::Close | Act::Board(Board::Toggle) | Act::Tab(_) | Act::Open) {
                stop.store(true, Ordering::Release);
                self.board.stop = None;
                self.board.progress.clear();
            } else {
                return;
            }
        }
        if self.busy {
            if matches!(a, Act::Cancel) && !self.tabs.is_empty() {
                self.repo().cancel.store(true, Ordering::Release);
                self.tabs[self.active].cancel = Default::default();
            }
            return;
        }
        if self.tabs.is_empty() && !matches!(a, Act::Open | Act::Git | Act::Board(Board::Load)) {
            return;
        }
        if self.board.open {
            match a {
                Act::Back | Act::Close => {
                    self.board.open = false;
                    return;
                }
                Act::Refresh => {
                    self.scan_board(cx);
                    return;
                }
                Act::Tab(_) | Act::Open => self.board.open = false,
                Act::Board(_) => {}
                _ => return,
            }
        }
        if self.workspace.blame.is_some() && !matches!(a, Act::Board(_)) {
            if matches!(a, Act::Back | Act::Tool(Tool::CloseBlame)) {
                self.workspace.blame = None;
                return;
            }
            if !matches!(a, Act::Tool(Tool::Origin(_))) {
                self.workspace.blame = None;
            }
        }
        match a {
            Act::Board(action) => self.board(action, cx),
            Act::Action(op) => self.command(op, cx),
            Act::Tool(op) => self.tool(op, cx),
            Act::Open => self.pick_path(cx, crate::platform::Picker::Folder, Self::open),
            Act::Trust => {
                let r = self.repo();
                self.dialog(
                    cx,
                    move || {
                        panel::confirm(
                            msg!(trust_this_repository),
                            &format!(msg!(trust_warning), r.root.display(), r.git.display()),
                            msg!(trust_and_open),
                        )
                        .then_some(())
                    },
                    |s, _, cx| {
                        s.busy = true;
                        s.job(cx, Repo::trust, |s, v, cx| {
                            s.busy = false;
                            match v {
                                Ok(r) => {
                                    if s.tabs.iter().enumerate().any(|(i, t)| i != s.active && t.root == r.root) {
                                        s.status(msg!(ws_duplicate), true, cx);
                                        return;
                                    }
                                    s.tabs[s.active] = r;
                                    s.activate(s.active, cx)
                                }
                                Err(e) => s.status(format!("{e:#}"), true, cx),
                            }
                        })
                    },
                )
            }
            Act::Git => {
                let git = self.git.to_str().unwrap_or_default().to_owned();
                self.dialog(
                    cx,
                    move || panel::input(msg!(git_executable), msg!(git_path_hint), &git, true, msg!(use_git)),
                    |s, p, _| {
                        s.git = p.trim().trim_matches('"').into();
                        for r in &mut s.tabs {
                            if r.layout.is_none() {
                                r.git = s.git.clone()
                            }
                        }
                    },
                )
            }
            Act::Tab(i) => {
                if i != self.active {
                    self.remember_draft();
                    self.activate(i, cx)
                }
            }
            Act::Close => {
                let r = self.tabs.remove(self.active);
                self.board.checked.remove(&r.root);
                self.board.results.remove(&r.root);
                self.board.summaries.remove(&r.root);
                self.review.drafts.retain(|(root, _), _| root != &r.root);
                r.cancel.store(true, Ordering::Release);
                self.activate(self.active.min(self.tabs.len().saturating_sub(1)), cx);
                drop(r);
            }
            Act::Refresh => {
                if self.mode == Mode::Push {
                    self.act(Act::Preview, cx);
                    return;
                }
                if self.mode == Mode::Revision {
                    self.select(self.history.selected_file, cx);
                    return;
                }
                if !self.in_commit() {
                    self.clear();
                }
                self.message.clear();
                self.refresh(cx)
            }
            Act::Full => {
                let bytes = self.patch.rows.iter().map(|r| r.content.len() + 3).sum::<usize>();
                if bytes > 512 * 1024 {
                    self.review.fold = false;
                    self.project();
                    if self.review.split {
                        self.act(Act::Split, cx);
                    }
                    self.status(msg!(log_inline_diff), false, cx);
                    return;
                }
                let patch = self.patch.clone();
                self.dialog(
                    cx,
                    move || {
                        let mut value = String::new();
                        for r in &patch.rows {
                            value.push(r.sign);
                            value.push(' ');
                            value.push_str(&r.content);
                            if !r.content.ends_with('\n') {
                                value.push('\n')
                            }
                        }
                        panel::show(json!({"kind":"notice","title":msg!(full_diff),"label":label(&patch.path),"value":value}))
                    },
                    |_, _, _| {},
                )
            }
            Act::ToggleNotice => self.toggle_notice(),
            Act::NoticeDetails => self.notice_details(cx),
            Act::Detail => {
                let msg = self.message.clone();
                self.dialog(
                    cx,
                    move || panel::show(json!({"kind":"notice","title":"ZGit","detail":msg})),
                    |_, _, _| {},
                )
            }
            Act::Mode(mode) => {
                if mode == Mode::History
                    && let Some(notice) = &mut self.notice
                {
                    notice.open = false;
                }
                self.review.plan = None;
                self.review.targets = None;
                self.review.last_commit = None;
                let previous = self.mode;
                self.mode = mode;
                self.clear();
                if mode != Mode::History {
                    self.select(0, cx)
                } else if previous != Mode::Revision {
                    self.fetch_log(Load::Refresh, cx);
                    if self.revision.is_none() {
                        self.inspect(0, cx)
                    }
                }
            }
            Act::Find => self.submit_search(cx),
            Act::ResetLog => {
                self.remember_query();
                self.history.search.clear();
                self.highlight.clear();
                self.query = Default::default();
                self.history.base = None;
                self.reset_log(0, cx)
            }
            Act::CopyHash => {
                if let Some(c) = &self.revision {
                    cx.write_to_clipboard(ClipboardItem::new_string(c.id.clone()));
                    self.status(msg!(log_copied), false, cx)
                }
            }
            Act::FilePage(page) => {
                if let Some(c) = self.revision.clone() {
                    self.inspect_page(c, page, cx)
                }
            }
            Act::Base => {
                self.history.base_file = if self.history.base.is_none() {
                    self.revision.as_ref().and_then(|c| c.followed.clone())
                } else {
                    None
                };
                self.history.base = if self.history.base.is_some() {
                    None
                } else {
                    self.revision.as_ref().map(|c| c.id.clone())
                };
                if let Some(c) = self.revision.clone() {
                    self.inspect_commit(c, cx)
                }
            }
            Act::ToggleTools => {
                self.workspace.open = false;
                self.history.tools = !self.history.tools
            }
            Act::ToggleDetails => {
                self.history.show = !self.history.show;
                if self.history.show {
                    self.history.tools = false;
                }
            }
            Act::Jump => self.dialog(
                cx,
                || panel::input(msg!(go_to_commit_number), msg!(history_position), "1", true, msg!(go)),
                |s, v, cx| {
                    if let Ok(n) = v.trim().parse::<usize>() {
                        s.reset_log(n.saturating_sub(1), cx)
                    }
                },
            ),
            Act::All => {
                self.remember_query();
                self.query.extra_branches.clear();
                self.query.follow = false;
                self.query.head_only = self.query.all_refs();
                self.query.branch.clear();
                self.reset_log(0, cx)
            }
            Act::Filter(filter) => self.log_filter(filter, cx),
            Act::Revision(i) => self.inspect(i, cx),
            Act::File(i) => {
                if self.mode == Mode::Revision {
                    self.history.selected_file = i;
                }
                self.select(i, cx)
            }
            Act::Group => self.choose_list(true, cx),
            Act::Lists => self.choose_list(false, cx),
            Act::Line(i, hunk) => {
                if self.patch.snap.is_none() {
                    return;
                }
                let Some(target) = self.patch.rows.get(i) else { return };
                if target.hunk == 0 {
                    return;
                }
                let remove = self.selected.contains(&i);
                for (n, r) in self.patch.rows.iter().enumerate() {
                    if i == n || hunk && r.hunk == target.hunk {
                        if remove {
                            self.selected.remove(&n);
                        } else {
                            self.selected.insert(n);
                        }
                    }
                }
            }
            Act::Partial => {
                let patch = self.patch.clone();
                let target = if self.mode == Mode::Index { Mode::Work } else { Mode::Index };
                let mixed = self.mode == Mode::Index && self.state.work.iter().any(|f| f.path == patch.path);
                let sel = self.selected.clone();
                let apply = move |s: &mut Self, _, cx: &mut Context<Self>| {
                    s.review.show_after = Some((target, patch.path.clone()));
                    s.write(cx, false, move |r| r.partial(&patch, &sel));
                };
                if mixed {
                    self.dialog(
                        cx,
                        || panel::confirm(msg!(unstage), msg!(unstage_warning), msg!(unstage)).then_some(()),
                        apply,
                    )
                } else {
                    apply(self, (), cx)
                }
            }
            Act::Stage => {
                if self.mode == Mode::Conflict
                    && let Some(f) = self.file.clone()
                {
                    let name = label(&f.path);
                    self.dialog(
                        cx,
                        move || panel::confirm(msg!(mark_as_resolved), &format!(msg!(confirm_resolution), name), msg!(stage)).then_some(()),
                        move |s, _, cx| s.write(cx, false, move |r| r.stage_resolution(&f.path)),
                    );
                }
            }
            Act::Review => self.review(cx),
            Act::Amend => self.toggle_amend(cx),
            Act::Submit(push) => self.submit(push, cx),
            Act::Pick(mode, i) => {
                self.mode = mode;
                self.select(i, cx)
            }
            Act::IncludeTracked => self.include_tracked(cx),
            Act::Toggle(mode, i) => self.toggle_file(mode, i, cx),
            Act::Preview => self.preview(
                self.review
                    .plan
                    .as_ref()
                    .filter(|_| self.mode == Mode::Push)
                    .map(|p| p.target.clone()),
                cx,
            ),
            Act::Push => self.push(cx),
            Act::Outgoing(i) => self.outgoing(i, cx),
            Act::Destination(index) => self.destination(index, cx),
            Act::Back if self.workspace.open => self.workspace.open = false,
            Act::Back if self.mode == Mode::Revision => self.act(Act::Mode(Mode::History), cx),
            Act::Back if self.mode == Mode::History && self.history.base.is_some() => self.act(Act::Base, cx),
            Act::Back => self.back(cx),
            Act::Split => {
                self.review.split = !self.review.split;
                self.review.projection.expanded.clear();
                self.project();
                self.review.horizontal = px(0.);
                self.seek(0)
            }
            Act::Seek(n) => self.seek(n),
            Act::Resolve => self.resolve(cx),
            Act::Retry => {
                if let Some(saved) = self.retry.clone() {
                    self.save(saved, None, cx)
                }
            }
            Act::Run(op) => self.operation(op, cx),
            Act::Cancel => {}
        }
    }
    fn resolve(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.file.clone() else { return };
        let op = self.state.operation.clone();
        self.busy = true;
        self.job(
            cx,
            move |r| memory::read(|| r.conflict(&f.path, op)),
            |s, res, cx| {
                s.busy = false;
                match res {
                    Err(e) => s.status(format!("{e:#}"), true, cx),
                    Ok(conflict) => {
                        let original = conflict.original.clone();
                        s.dialog(cx, move || conflict.edit(), move |s, value, cx| s.save(original, Some(value), cx))
                    }
                }
            },
        )
    }
    fn save(&mut self, original: Resolution, value: Option<String>, cx: &mut Context<Self>) {
        self.busy = true;
        self.job(
            cx,
            move |r| {
                r.serial(false, || {
                    let saved = if let Some(text) = value {
                        r.save(&original, &text)?
                    } else {
                        original
                    };
                    let result = r.resolve(&saved);
                    Ok((saved, result))
                })
            },
            |s, res, cx| {
                s.busy = false;
                match res {
                    Ok((_, Ok(_))) => {
                        s.retry = None;
                        s.clear();
                        s.status(msg!(conflict_staged), false, cx)
                    }
                    Ok((saved, Err(e))) => {
                        s.retry = Some(saved);
                        s.status(format!(msg!(saved_but_unstaged), e), true, cx)
                    }
                    Err(e) => s.status(format!(msg!(review_external_changes), e), true, cx),
                }
                s.refresh(cx)
            },
        )
    }
    fn prompts(editor: crate::rebase::Editor, cx: &mut Context<Self>) -> async_channel::Sender<crate::ipc::Prompt> {
        let (tx, rx) = async_channel::bounded::<crate::ipc::Prompt>(1);
        cx.spawn(async move |_, _| {
            while let Ok(request) = rx.recv().await {
                request.present_with(&editor)
            }
        })
        .detach();
        tx
    }
    fn operation(&mut self, op: &'static str, cx: &mut Context<Self>) {
        if op == msg!(rebase) && crate::actions::Position::from(&self.state).protected() {
            self.status(msg!(branch_protected), true, cx);
            return;
        }
        if op == msg!(pull) || op == msg!(stash) || op == msg!(stash_list) {
            let action = if op == msg!(pull) {
                Action::Update
            } else if op == msg!(stash) {
                Action::SaveStash
            } else {
                Action::Stashes
            };
            self.command(action, cx);
            return;
        }
        if op == msg!(push) {
            self.preview(None, cx);
            return;
        }
        let upstream = self.state.upstream.clone();
        let head = self.state.head.clone();
        let branch = self.state.branch.clone();
        let operation = self.state.operation.clone();
        let progress = self.state.progress.clone();
        let desc = format!(
            "{} · {}  {}\n{}",
            label(&self.repo().root),
            branch,
            upstream,
            match op {
                msg!(rebase) => msg!(rebase_base),
                msg!(switch) => msg!(enter_a_local_branch_name),
                msg!(new_branch) => msg!(new_branch_name),
                msg!(merge) => msg!(merge_source),
                msg!(push) => msg!(push_hint),
                msg!(fetch) => msg!(fetch_from_the_default_remote),
                msg!(skip) => msg!(discard_the_current_patch_and_continue),
                msg!(abort) => msg!(abort_warning),
                msg!(quit) => msg!(rebase_quit),
                _ => msg!(continue_the_current_operation),
            }
        );
        self.dialog(
            cx,
            move || {
                if matches!(op, msg!(rebase) | msg!(switch) | msg!(new_branch) | msg!(merge)) {
                    panel::input(op, &desc, "", true, op)
                } else if op == msg!(plan_edit) {
                    Some(String::new())
                } else {
                    panel::confirm(op, &desc, op).then(String::new)
                }
            },
            move |s, value, cx| {
                let tx = Self::prompts(
                    if op == msg!(plan_edit) {
                        crate::rebase::Editor::Resume
                    } else {
                        crate::rebase::Editor::Start
                    },
                    cx,
                );
                s.write(cx, true, move |r| {
                    let now = r.status()?;
                    ensure!(
                        head == now.head && branch == now.branch && operation == now.operation && progress == now.progress,
                        msg!(repository_state_changed_refresh_first)
                    );
                    let val = value.trim();
                    if matches!(op, msg!(rebase) | msg!(switch) | msg!(new_branch) | msg!(merge)) {
                        ensure!(!val.is_empty() && !val.starts_with('-'), msg!(enter_a_valid_name))
                    }
                    let cmd = match op {
                        msg!(rebase) => r.rebase_command(&crate::actions::Position::from(&now), val, false)?,
                        msg!(plan_edit) => {
                            ensure!(operation == msg!(rebase) && now.can_edit_plan, msg!(no_operation_in_progress));
                            r.cmd(&["rebase", "--edit-todo"])?
                        }
                        msg!(merge) => {
                            let base = display(&r.read(&["rev-parse", "--verify", "--end-of-options", &format!("{val}^{{commit}}")], &[])?);
                            r.cmd(&["merge", "--no-edit", base.trim()])?
                        }
                        msg!(switch) => r.cmd(&["switch", "--no-guess", "--", val])?,
                        msg!(new_branch) => r.cmd(&["switch", "-c", val])?,
                        msg!(fetch) => r.cmd(&["fetch"])?,
                        _ => {
                            let sub = match operation.as_str() {
                                msg!(rebase) => "rebase",
                                msg!(merge) => "merge",
                                msg!(cherry_pick) => "cherry-pick",
                                msg!(revert) => "revert",
                                _ => "",
                            };
                            ensure!(
                                matches!(sub, "rebase" | "merge" | "cherry-pick" | "revert"),
                                msg!(no_operation_in_progress)
                            );
                            r.cmd(&[
                                sub,
                                match op {
                                    msg!(abort) => "--abort",
                                    msg!(skip) => "--skip",
                                    msg!(quit) => "--quit",
                                    _ => "--continue",
                                },
                            ])?
                        }
                    };
                    r.interactive(cmd, op == msg!(fetch), tx, &std::env::current_exe()?)
                })
            },
        )
    }
}
impl Drop for View {
    fn drop(&mut self) {
        if let Some(stop) = &self.board.stop {
            stop.store(true, Ordering::Release);
        }
        for repo in &self.tabs {
            repo.cancel.store(true, Ordering::Release);
        }
    }
}
fn window(cx: &mut App, folders: Vec<PathBuf>) {
    let bounds = Bounds::centered(None, size(px(1150.), px(706.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(920.), px(580.))),
            ..Default::default()
        },
        move |window, cx| {
            crate::platform::setup_window(window);
            cx.new(|cx| {
                let mut view = View::new(window, cx);
                for root in folders {
                    if !view.tabs.iter().any(|r| r.root == root) {
                        view.tabs.push(Repo::restricted(root, view.git.clone()));
                    }
                }
                if !view.tabs.is_empty() {
                    view.activate(0, cx)
                }
                if view.tabs.len() > 1 {
                    view.board.open = true;
                }
                view
            })
        },
    )
    .detach_and_log_err(cx);
}
pub(crate) fn run() {
    crate::platform::application().run(|cx| {
        cx.bind_keys([
            KeyBinding::new(crate::platform::shortcut!("q"), Quit, None),
            KeyBinding::new(crate::platform::shortcut!("0"), ShowBoard, None),
            KeyBinding::new(crate::platform::shortcut!("n"), NewWindow, None),
            KeyBinding::new(crate::platform::shortcut!("w"), Close, None),
            KeyBinding::new(crate::platform::shortcut!("o"), Open, None),
            KeyBinding::new(crate::platform::shortcut!("r"), Refresh, None),
            KeyBinding::new(crate::platform::shortcut!("f"), Search, None),
            KeyBinding::new(crate::platform::shortcut!("k"), CommitIndex, None),
            KeyBinding::new(crate::platform::shortcut!("9"), ShowHistory, None),
            KeyBinding::new("enter", HistoryEnter, Some("History")),
            KeyBinding::new("up", HistoryUp, Some("History")),
            KeyBinding::new("down", HistoryDown, Some("History")),
            KeyBinding::new(crate::platform::shortcut!("c"), HistoryCopy, Some("History")),
            KeyBinding::new(crate::platform::shortcut!("enter"), Submit, None),
            KeyBinding::new(crate::platform::shortcut!("shift-enter"), SubmitPush, None),
            KeyBinding::new(crate::platform::shortcut!("shift-k"), ShowPush, None),
            KeyBinding::new(crate::platform::shortcut!("d"), ShowDiff, None),
            KeyBinding::new("f7", NextChange, None),
            KeyBinding::new("shift-f7", PrevChange, None),
            KeyBinding::new("escape", Back, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_action(|_: &NewWindow, cx| window(cx, Vec::new()));
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        cx.set_menus([
            Menu::new("ZGit").items([MenuItem::action(msg!(quit_zgit), Quit)]),
            Menu::new(msg!(file)).items([
                MenuItem::action(msg!(new_window), NewWindow),
                MenuItem::action(msg!(open_repository), Open),
                MenuItem::action(msg!(close), Close),
            ]),
            Menu::new(msg!(git)).items([
                MenuItem::action(msg!(ws_title), ShowBoard),
                MenuItem::action(msg!(refresh), Refresh),
                MenuItem::action(msg!(commit), CommitIndex),
                MenuItem::action(msg!(commit_push), SubmitPush),
                MenuItem::action(msg!(push_action), ShowPush),
                MenuItem::action(msg!(full_diff), ShowDiff),
                MenuItem::action(msg!(prev_change), PrevChange),
                MenuItem::action(msg!(next_change), NextChange),
                MenuItem::action(msg!(history), ShowHistory),
                MenuItem::action(msg!(log_find), Search),
            ]),
        ]);
        window(
            cx,
            std::env::args_os()
                .skip(1)
                .filter(|v| !v.to_string_lossy().starts_with('-'))
                .take(crate::batch::MAX_ROOTS)
                .map(PathBuf::from)
                .collect(),
        );
        cx.activate(true);
    });
}
