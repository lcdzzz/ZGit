use super::*;
use crate::graph::{Details, Lanes, LogOperation, layout_window};

pub(super) const ROW_HEIGHT: f32 = 26.;
const CACHE: usize = 3 * PAGE;

#[derive(Clone, Copy, Debug)]
pub(super) enum Filter {
    Branch,
    Author,
    Since,
    Path,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Load {
    Refresh,
    Older,
    Newer,
}

pub(super) struct History {
    pub search: panel::SearchField,
    pub details: Details,
    pub base: Option<String>,
    pub base_file: Option<File>,
    pub file_page: usize,
    pub error: String,
    pub pending: bool,
    pub loading: bool,
    pub paused: bool,
    pub open_pending: bool,
    pub more: bool,
    pub show: bool,
    pub tools: bool,
    pub selected_file: usize,
    pub scroll: UniformListScrollHandle,
    request: u64,
    selection: u64,
    cache: LogCache,
}

#[derive(Default)]
struct LogCache {
    seed: Lanes,
    next_seed: Lanes,
    earlier: std::collections::VecDeque<Lanes>,
}

impl History {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        let search = panel::SearchField::new(window, cx);
        Self {
            search,
            details: Default::default(),
            base: None,
            base_file: None,
            file_page: 0,
            error: String::new(),
            pending: false,
            loading: false,
            paused: false,
            open_pending: false,
            more: false,
            show: true,
            tools: false,
            selected_file: 0,
            scroll: UniformListScrollHandle::new(),
            request: 0,
            selection: 0,
            cache: LogCache::default(),
        }
    }
    pub(super) fn reset(&mut self) {
        self.file_page = 0;
        self.request += 1;
        self.selection += 1;
        self.details = Default::default();
        self.error.clear();
        self.pending = false;
        self.loading = false;
        self.paused = false;
        self.open_pending = false;
        self.more = false;
        self.cache = LogCache::default();
        self.selected_file = 0;
    }
}
impl LogCache {
    fn merge(
        &mut self,
        more: &mut bool,
        log: &mut Vec<Commit>,
        query: &mut Query,
        load: Load,
        mut page: Vec<Commit>,
        compact: bool,
    ) -> isize {
        let capacity = if compact { 2 * PAGE } else { CACHE };
        let mut shift = 0;
        match load {
            Load::Refresh => {
                *self = Self::default();
                *more = page.len() == PAGE;
                *log = page;
            }
            Load::Older => {
                *more = page.len() == PAGE;
                log.append(&mut page);
                while log.len() > capacity {
                    log.drain(..PAGE);
                    query.offset += PAGE;
                    shift -= PAGE as isize;
                    self.earlier.push_back(std::mem::take(&mut self.seed));
                    if self.earlier.len() > 12 {
                        self.earlier.pop_front();
                    }
                    self.seed = std::mem::take(&mut self.next_seed);
                    if log.len() > capacity {
                        self.next_seed = layout_window(log, &self.seed, *more && query.unfiltered());
                    }
                }
            }
            Load::Newer => {
                shift = page.len() as isize;
                query.offset = query.offset.saturating_sub(page.len());
                page.append(log);
                if page.len() > capacity {
                    *more = true;
                    page.truncate(capacity);
                }
                *log = page;
                self.seed = self.earlier.pop_back().unwrap_or_default();
            }
        }
        self.next_seed = layout_window(log, &self.seed, *more && query.unfiltered());
        shift
    }
}

impl View {
    pub(super) fn fetch_log(&mut self, load: Load, cx: &mut Context<Self>) {
        if self.tabs.is_empty() || (load != Load::Refresh && (self.history.loading || self.busy)) {
            return;
        }
        let mut q = self.query.clone();
        let mut trim = 0;
        match load {
            Load::Older => q.offset += self.log.len(),
            Load::Newer => {
                trim = PAGE.saturating_sub(q.offset);
                q.offset = q.offset.saturating_sub(PAGE);
            }
            Load::Refresh => {}
        }
        self.history.request += 1;
        let ticket = self.history.request;
        self.history.loading = true;
        self.history.paused = false;
        self.job(
            cx,
            move |r| memory::read(|| r.history(&q)),
            move |s, result, cx| {
                if s.history.request != ticket {
                    return;
                }
                s.history.loading = false;
                let mut page = match result {
                    Ok(page) => page,
                    Err(e) => {
                        s.history.paused = true;
                        s.status(format!("{e:#}"), true, cx);
                        return;
                    }
                };
                if trim > 0 {
                    page.truncate(PAGE - trim)
                }
                if load == Load::Refresh
                    && !page.is_empty()
                    && (page.len() == PAGE || s.log.len() == page.len())
                    && s.log.len() >= page.len()
                    && s.log.iter().zip(&page).all(|(a, b)| a.id == b.id && a.refs == b.refs)
                {
                    return;
                }
                if load == Load::Refresh && page.is_empty() && s.query.offset > 0 {
                    s.reset_log(0, cx);
                    s.status(msg!(log_out_of_range), false, cx);
                    return;
                }
                if load == Load::Newer && page.is_empty() {
                    s.query.offset = 0;
                    return;
                }
                if load != Load::Refresh && page.iter().any(|p| s.log.iter().any(|c| c.id == p.id)) {
                    s.reset_log(0, cx);
                    return;
                }
                s.workspace.hover = None;
                let shift = s
                    .history
                    .cache
                    .merge(&mut s.history.more, &mut s.log, &mut s.query, load, page, memory::compact_history());
                if shift != 0 {
                    let scroll = s.log_scroll.0.borrow().base_handle.clone();
                    let offset = scroll.offset();
                    scroll.set_offset(point(offset.x, offset.y - px(shift as f32 * ROW_HEIGHT)));
                }
                if s.mode == Mode::History && (s.revision.is_none() || load == Load::Refresh && s.history_index().is_none()) {
                    let pos = s
                        .workspace
                        .restore
                        .take()
                        .and_then(|id| s.log.iter().position(|c| c.id == id))
                        .unwrap_or(0);
                    s.inspect(pos, cx);
                    if pos > 0 {
                        s.log_scroll.scroll_to_item_strict(pos, ScrollStrategy::Center);
                    }
                }
            },
        )
    }
    pub(super) fn reset_log(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.history.base.is_none() || !self.query.follow {
            self.history.base_file = None
        }
        self.workspace.hover = None;
        self.detail_gen += 1;
        self.reading = false;
        self.history.reset();
        self.revision = None;
        self.query.offset = offset;
        self.log.clear();
        self.log_scroll = UniformListScrollHandle::new();
        self.message.clear();
        self.error = false;
        self.fetch_log(Load::Refresh, cx)
    }
    pub(super) fn history_index(&self) -> Option<usize> {
        let selected = self.revision.as_ref()?;
        self.log.iter().position(|c| c.id == selected.id)
    }
    pub(super) fn inspect(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(c) = self.log.get(i).cloned() else {
            self.revision = None;
            self.history.selection += 1;
            self.history.pending = false;
            self.history.open_pending = false;
            self.history.details = Default::default();
            return;
        };
        self.inspect_commit(c, cx)
    }
    pub(super) fn inspect_commit(&mut self, c: Commit, cx: &mut Context<Self>) {
        self.inspect_page(c, 0, cx)
    }
    pub(super) fn inspect_page(&mut self, c: Commit, page: usize, cx: &mut Context<Self>) {
        self.history.file_page = page;
        let previous = self.history.base_file.clone();
        self.detail_gen += 1;
        self.reading = false;
        self.history.open_pending = false;
        self.revision = Some(c.clone());
        self.history.show = true;
        self.history.selection += 1;
        let ticket = self.history.selection;
        self.history.pending = false;
        self.history.selected_file = 0;
        self.history.details = Default::default();
        self.history.error.clear();
        self.history.scroll = UniformListScrollHandle::new();
        let base = self.history.base.clone();
        if base.as_ref() == Some(&c.id) {
            return;
        }
        self.history.pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(90)).await;
            let _ = this.update(cx, |s, cx| {
                if s.history.selection != ticket {
                    return;
                }
                s.job(
                    cx,
                    move |r| {
                        memory::read(|| {
                            if page == 0 && previous.is_none() {
                                r.details(&c, base.as_deref())
                            } else {
                                r.detail_page(&c, base.as_deref(), previous.as_ref(), page)
                            }
                        })
                    },
                    move |s, result, cx| {
                        if s.history.selection != ticket {
                            return;
                        }
                        s.history.pending = false;
                        match result {
                            Ok(details) => {
                                s.history.details = details;
                                if std::mem::take(&mut s.history.open_pending) {
                                    s.open_history_file(0, cx)
                                }
                            }
                            Err(e) => s.history.error = format!("{e:#}"),
                        }
                    },
                )
            });
        })
        .detach();
    }
    pub(super) fn move_revision(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.log.is_empty() || self.busy {
            return;
        }
        let i = self.history_index().map_or_else(
            || ((-self.log_scroll.0.borrow().base_handle.offset().y / px(ROW_HEIGHT)) as usize).min(self.log.len() - 1),
            |i| i.saturating_add_signed(delta).min(self.log.len() - 1),
        );
        self.inspect(i, cx);
        self.log_scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        cx.notify();
    }
    pub(super) fn open_history_file(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.history.pending && self.mode == Mode::History && !self.busy {
            self.history.open_pending = true;
            return;
        }
        if self.busy || self.mode != Mode::History || i >= self.history.details.files.len() {
            return;
        }
        self.history.selected_file = i;
        self.mode = Mode::Revision;
        self.select(i, cx);
        cx.notify();
    }
    pub(super) fn submit_search(&mut self, cx: &mut Context<Self>) {
        let text = self.history.search.value();
        if self.trusted() {
            self.remember_query();
            self.query.grep = text;
            self.reset_log(0, cx)
        } else {
            self.highlight = text;
            if !self.highlight.is_empty() {
                let start = self.history_index().map_or(0, |i| i + 1);
                if let Some(i) = (start..self.log.len())
                    .chain(0..start)
                    .find(|&i| self.log[i].matches(&self.highlight))
                {
                    self.log_scroll.scroll_to_item_strict(i, ScrollStrategy::Center);
                    self.inspect(i, cx);
                    self.status("", false, cx)
                } else {
                    self.status(msg!(log_not_found), false, cx)
                }
            }
        }
        cx.notify()
    }
    pub(super) fn log_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        if matches!(filter, Filter::Branch) {
            self.tool(Tool::Branches, cx);
            return;
        }
        let mut candidates = match filter {
            Filter::Since => vec![
                msg!(history_today).to_owned(),
                msg!(history_week).into(),
                msg!(history_month).into(),
            ],
            Filter::Author => self
                .log
                .iter()
                .map(|c| c.author.clone())
                .filter(|a| !a.is_empty())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .take(24)
                .collect(),
            Filter::Path => self
                .history
                .details
                .files
                .iter()
                .filter_map(|f| f.path.to_str().map(str::to_owned))
                .take(20)
                .collect(),
            Filter::Branch => unreachable!(),
        };
        let mut labels = vec![msg!(history_custom).to_owned(), msg!(log_clear).into(), String::new()];
        labels.extend(candidates.iter().map(|v| v.chars().take(76).collect()));
        self.dialog(
            cx,
            move || panel::choices(&labels),
            move |s, i, cx| {
                if i == 0 {
                    s.custom_filter(filter, cx);
                    return;
                }
                let v = if i == 1 {
                    String::new()
                } else if matches!(filter, Filter::Since) {
                    ["midnight", "7 days ago", "30 days ago"][i - 3].into()
                } else {
                    candidates.swap_remove(i - 3)
                };
                s.apply_filter(filter, v, cx);
            },
        )
    }
    fn custom_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        let (title, hint, value) = match filter {
            Filter::Author => (msg!(log_author), msg!(log_author_hint), &self.query.author),
            Filter::Since => (msg!(log_since), msg!(log_since_hint), &self.query.since),
            Filter::Branch => (msg!(log_branch), msg!(log_branch_hint), &self.query.branch),
            Filter::Path => (msg!(filter_by_path), msg!(filter_hint), &self.query.path),
        };
        let initial = value.clone();
        self.dialog(
            cx,
            move || panel::input(title, hint, &initial, true, msg!(apply)),
            move |s, v, cx| s.apply_filter(filter, v.trim().to_owned(), cx),
        )
    }
    fn apply_filter(&mut self, filter: Filter, v: String, cx: &mut Context<Self>) {
        self.remember_query();
        match filter {
            Filter::Author => self.query.author = v,
            Filter::Since => self.query.since = v,
            Filter::Path => {
                self.query.path = v;
                self.query.follow = false;
            }
            Filter::Branch => {
                self.query.branch = v;
                self.query.head_only = false;
                self.query.extra_branches.clear();
            }
        }
        self.reset_log(0, cx)
    }
    pub(super) fn hover_lane(&mut self, i: usize, over: bool, cx: &mut Context<Self>) {
        if let Some(row) = self.log.get(i) {
            let lane = row.graph.color as usize;
            if over {
                let passes = |n: usize| self.log[n].graph.below.iter().any(|e| e.color as usize == lane);
                let mut start = i;
                let mut end = i;
                while start > 0 && passes(start - 1) {
                    start -= 1
                }
                while end + 1 < self.log.len() && passes(end) {
                    end += 1
                }
                self.workspace.hover = Some((lane, start, end));
            } else if self.workspace.hover.is_some_and(|(l, _, _)| l == lane) {
                self.workspace.hover = None;
            }
            cx.notify()
        }
    }
    pub(super) fn log_menu(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(c) = self.log.get(i).cloned() else { return };
        let trusted = self.trusted();
        let comparing = self.history.base.is_some();
        if self.history_index() != Some(i) {
            self.inspect(i, cx);
        }
        self.dialog(
            cx,
            move || Some(panel::log_menu(trusted, c.parents.len() > 1, comparing)),
            move |s, action, cx| {
                if s.revision.as_ref().is_none_or(|r| r.id != c.id) {
                    return;
                }
                match action {
                    1 => s.act(Act::CopyHash, cx),
                    2 => s.act(Act::Base, cx),
                    3 => {
                        s.remember_query();
                        s.query.author = c.author;
                        s.reset_log(0, cx)
                    }
                    4..=6 => s.log_operation(action, c.id, cx),
                    10 if trusted => s.containing_branches(c.id, cx),
                    8 | 9 if trusted => {
                        let pos = crate::actions::Position::from(&s.state);
                        if pos.protected() || pos.head.len() != 40 {
                            s.status(msg!(branch_protected), true, cx);
                            return;
                        }
                        let title = if action == 9 { msg!(log_reword) } else { msg!(log_rebase_from) };
                        let detail = format!(msg!(plan_confirm), pos.branch, &c.id[..8], &pos.head[..8]);
                        s.dialog(
                            cx,
                            move || panel::confirm(title, &detail, msg!(continue)).then_some(()),
                            move |s, _, cx| {
                                let editor = crate::rebase::Editor::History {
                                    first: c.id.clone(),
                                    reword: action == 9,
                                };
                                let tx = Self::prompts(editor, cx);
                                s.write(cx, true, move |r| {
                                    let cmd = r.rebase_command(&pos, &c.id, true)?;
                                    r.interactive(cmd, false, tx, &std::env::current_exe()?)
                                });
                            },
                        );
                    }
                    7 if trusted => {
                        let pos = crate::actions::Position::from(&s.state);
                        let detail = format!(msg!(reset_confirm), pos.branch, pos.head, c.id);
                        s.dialog(
                            cx,
                            move || panel::confirm(msg!(reset_staged), &detail, msg!(continue)).then_some(()),
                            move |s, _, cx| s.write(cx, true, move |r| r.reset_staged(&pos, &c.id)),
                        );
                    }
                    _ => {}
                }
            },
        )
    }
    fn containing_branches(&mut self, id: String, cx: &mut Context<Self>) {
        let short = id[..8].to_owned();
        self.prepare(cx,move |r| memory::read(|| r.branches_containing(Some(&id))),move |s,branches,cx| {
            if branches.is_empty(){s.status(msg!(log_no_branches),false,cx); return}
            let labels=branches.iter().map(|b|{
                let kind=if b.remote {msg!(contains_remote)} else {msg!(contains_local)};
                format!("{}{}   {}",if b.current{"✓  "}else{""},b.name,kind)
            }).collect::<Vec<_>>();
            s.dialog(cx,move || {
                if labels.len()>128 {
                    let detail=if labels.len()>4096 {msg!(contains_limit)} else {msg!(contains_hint)};
                    panel::show(json!({"kind":"notice","title":msg!(log_containing),"label":short,"detail":detail,"value":labels.join("\n")}));
                    None
                } else {
                    panel::choices(&labels)
                }
            },move |s,i,cx|s.go_to(Query{branch:branches[i].reference.clone(),..Default::default()},cx));
        });
    }
    fn log_operation(&mut self, action: isize, id: String, cx: &mut Context<Self>) {
        if !self.trusted() {
            return;
        }
        let title = match action {
            4 => msg!(log_branch_from),
            5 => msg!(log_pick),
            _ => msg!(log_revert),
        };
        let branch = self.state.branch.clone();
        let head = self.state.head.clone();
        let detail = format!(msg!(log_action_confirm), title, &id[..8], branch);
        let short = id[..8].to_owned();
        self.dialog(
            cx,
            move || {
                if action == 4 {
                    panel::input(title, &format!("{} · {}", short, msg!(new_branch_name)), "", true, msg!(new_branch))
                } else {
                    panel::confirm(title, &detail, title).then(String::new)
                }
            },
            move |s, name, cx| {
                s.write(cx, true, move |r| {
                    let operation = match action {
                        4 => LogOperation::Branch(&name),
                        5 => LogOperation::Pick,
                        _ => LogOperation::Revert,
                    };
                    r.apply_commit(operation, &id, &branch, &head)
                })
            },
        )
    }
}

#[cfg(test)]
mod tests;
