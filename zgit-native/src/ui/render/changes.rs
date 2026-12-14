use super::*;
use crate::diff::Row;
use std::ops::Range;

const GREEN: u32 = 0x73c991;
const RED: u32 = 0xf4837b;
const MUTED: u32 = 0x858b99;
const PANEL: f32 = 324.;

fn title(value: impl Into<String>) -> Div {
    div()
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .truncate()
        .child(value.into())
}
fn tool() -> Div {
    col()
        .w(px(PANEL))
        .h_full()
        .flex_none()
        .bg(rgb(SIDE))
        .border_r_1()
        .border_color(rgb(BORDER))
}
fn section(value: impl Into<String>) -> Div {
    row()
        .w_full()
        .h(px(31.))
        .flex_none()
        .px_3()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(value.into()))
}
fn check(yes: bool) -> Div {
    div()
        .w(px(15.))
        .h(px(15.))
        .rounded_sm()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(rgb(if yes { ACCENT } else { MUTED }))
        .bg(rgb(if yes { ACCENT } else { SIDE }))
        .text_size(px(12.))
        .text_color(rgb(0xffffff))
        .child(if yes { "✓" } else { "" })
}
pub(super) fn file_name(f: &File, group: &str) -> Div {
    file_label(f, group, false)
}
fn file_label(f: &File, group: &str, tree: bool) -> Div {
    let color = match f.kind.as_str() {
        "A" | "?" => GREEN,
        "D" => RED,
        _ => BLUE,
    };
    let dir = if tree {
        String::new()
    } else {
        label(f.path.parent().unwrap_or(std::path::Path::new("")))
    };
    row()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .text_size(px(11.))
                .text_color(rgb(color))
                .font_family(crate::platform::MONO)
                .child(f.kind.clone()),
        )
        .child(
            div()
                .max_w(px(178.))
                .truncate()
                .text_color(rgb(color))
                .child(label(f.path.file_name().unwrap_or_default().as_ref())),
        )
        .child(caption(format!("{group} {dir}")).flex_1().min_w_0().truncate())
}
impl View {
    pub(super) fn commit_tool(&self, cx: &mut Context<Self>) -> Div {
        let staged = self.list(Mode::Index).len();
        let work = self.list(Mode::Work).len();
        let scoped = self.workspace.lists.active.is_some();
        let blocked = scoped && !self.state.operation.is_empty();
        let hidden = self.state.staged.len() - staged;

        let amend = self.review.amend.is_some();
        let mut pane = tool().child(
            row()
                .h(px(43.))
                .px_3()
                .flex_none()
                .border_b_1()
                .border_color(rgb(BORDER))
                .child(title(msg!(commit)))
                .child(btn(
                    cx,
                    if self.workspace.tree { msg!(view_flat) } else { msg!(view_tree) },
                    Act::Tool(Tool::Tree),
                    self.workspace.tree,
                ))
                .child(div().flex_1())
                .child(
                    div()
                        .max_w(px(168.))
                        .truncate()
                        .text_color(rgb(BLUE))
                        .child(format!("⑂  {}", self.state.branch)),
                ),
        );
        pane = pane.child(
            row()
                .h(px(36.))
                .px_3()
                .flex_none()
                .border_b_1()
                .border_color(rgb(BORDER))
                .id("changelists")
                .cursor_pointer()
                .hover(|d| d.bg(rgb(BORDER)))
                .child(caption(msg!(changelist)))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_color(rgb(if scoped { BLUE } else { TEXT }))
                        .child(self.workspace.lists.title().to_owned()),
                )
                .child(caption("▾"))
                .on_click(cx.listener(|s, _, _, cx| s.act(Act::Lists, cx))),
        );
        let total = self.workspace.rows.len();
        if work + staged == 0 {
            pane = pane.child(col().flex_1().items_center().justify_center().child(caption(if self.loading {
                msg!(loading)
            } else if !self.state.conflicts.is_empty() {
                msg!(review_conflicts)
            } else if scoped {
                msg!(list_empty)
            } else {
                msg!(review_empty)
            })))
        } else {
            pane = pane.child(
                uniform_list(
                    "selection",
                    total,
                    cx.processor(move |s, range: Range<usize>, _, cx| {
                        range
                            .map(|idx| {
                                use crate::ui::tree::Item;
                                let (mode, i, depth) = match &s.workspace.rows[idx] {
                                    Item::Section(kind, count) => {
                                        let name = [msg!(included), msg!(excluded), msg!(new_files)][*kind];
                                        return section(format!("{name}  ·  {count}"))
                                            .when(*kind == 1, |d| {
                                                d.child(div().flex_1()).child(
                                                    caption(msg!(include_tracked))
                                                        .text_color(rgb(BLUE))
                                                        .id("all-tracked")
                                                        .cursor_pointer()
                                                        .on_click(cx.listener(|s, _, _, cx| s.act(Act::IncludeTracked, cx))),
                                                )
                                            })
                                            .into_any_element();
                                    }
                                    Item::Folder(_, group, path, depth, closed) => {
                                        let name = if path.as_os_str().is_empty() {
                                            if group.is_empty() {
                                                msg!(changelist_default).to_owned()
                                            } else {
                                                group.clone()
                                            }
                                        } else {
                                            label(path.file_name().unwrap_or_default().as_ref())
                                        };
                                        return row()
                                            .id(("folder", idx))
                                            .w_full()
                                            .h(px(31.))
                                            .pl(px(10. + depth.min(&12).to_owned() as f32 * 12.))
                                            .cursor_pointer()
                                            .hover(|e| e.bg(rgb(BORDER)))
                                            .child(caption(if *closed { "▸" } else { "▾" }))
                                            .child(div().text_color(rgb(BLUE)).truncate().child(name))
                                            .on_click(cx.listener(move |s, _, _, cx| s.act(Act::Tool(Tool::Folder(idx)), cx)))
                                            .into_any_element();
                                    }
                                    Item::File(m, i, depth) => (*m, *i, *depth),
                                };
                                let f = &s.list(mode)[i];
                                let active = s.mode == mode && s.file.as_ref() == Some(f);
                                let group = if scoped { "" } else { s.workspace.lists.group(&f.path) };
                                row()
                                    .id(("include", idx))
                                    .w_full()
                                    .h(px(31.))
                                    .gap_1()
                                    .px_2()
                                    .pl(px(8. + depth.min(12) as f32 * 12.))
                                    .cursor_pointer()
                                    .bg(rgb(if active { SELECT } else { SIDE }))
                                    .hover(|d| d.bg(rgb(0x383e49)))
                                    .child(
                                        row()
                                            .h_full()
                                            .px_2()
                                            .id(("toggle", idx))
                                            .child(check(mode == Mode::Index))
                                            .on_click(cx.listener(move |s, _, _, cx| {
                                                cx.stop_propagation();
                                                s.act(Act::Toggle(mode, i), cx)
                                            })),
                                    )
                                    .child(file_label(f, if depth == 0 { group } else { "" }, depth > 0 && depth < 16))
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |s, _, _, cx| {
                                            if !s.busy {
                                                s.act(Act::Pick(mode, i), cx);
                                                s.file_menu(cx);
                                            }
                                        }),
                                    )
                                    .on_click(cx.listener(move |s, _, _, cx| s.act(Act::Pick(mode, i), cx)))
                                    .into_any_element()
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.review.file_scroll)
                .flex_1()
                .min_h_0(),
            );
        }
        let note = if blocked {
            msg!(list_operation).into()
        } else if scoped {
            format!(msg!(list_scope), hidden)
        } else {
            msg!(selection_note).to_owned()
        };
        pane = pane.child(caption(note).px_3().py_2().flex_none());
        let mut bottom = col()
            .flex_none()
            .border_t_1()
            .border_color(rgb(BORDER))
            .p_3()
            .gap_2()
            .child(
                row().child(title(msg!(commit_message))).child(div().flex_1()).child(
                    row()
                        .id("amend")
                        .cursor_pointer()
                        .child(check(amend))
                        .child(msg!(amend))
                        .on_click(cx.listener(|s, _, _, cx| s.act(Act::Amend, cx))),
                ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(118.))
                    .bg(rgb(BG))
                    .border_1()
                    .rounded_md()
                    .border_color(rgb(0x52555e))
                    .p_px()
                    .child(self.review.editor.view.clone()),
            );
        if !self.state.conflicts.is_empty() {
            bottom = bottom.child(caption(msg!(review_conflicts)).text_color(rgb(WARN)))
        }
        let ready =
            !blocked && !self.busy && self.state.conflicts.is_empty() && (staged > 0 || amend || self.state.operation == msg!(merge));
        let label = if amend { msg!(amend_head) } else { msg!(commit_shortcut) };
        let mut actions = row();
        if ready {
            actions = actions
                .child(btn(cx, label, Act::Submit(false), true))
                .child(btn(cx, msg!(commit_push), Act::Submit(true), false));
        } else {
            for name in [label, msg!(commit_push)] {
                actions = actions.child(
                    row()
                        .h(px(28.))
                        .px_3()
                        .rounded_md()
                        .bg(rgb(BORDER))
                        .text_color(rgb(MUTED))
                        .child(name),
                );
            }
        }
        bottom = bottom.child(caption(msg!(commit_local_hint))).child(actions);
        pane.child(bottom)
    }
    fn changed_files(&self, cx: &mut Context<Self>) -> impl IntoElement {
        uniform_list(
            "revision-files",
            self.list(self.mode).len(),
            cx.processor(|s, range: Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let f = &s.list(s.mode)[i];
                        row()
                            .id(("rev-file", i))
                            .w_full()
                            .h(px(30.))
                            .px_3()
                            .cursor_pointer()
                            .bg(rgb(if s.file.as_ref() == Some(f) { SELECT } else { SIDE }))
                            .hover(|e| e.bg(rgb(BORDER)))
                            .child(file_name(f, ""))
                            .on_click(cx.listener(move |s, _, _, cx| s.act(Act::File(i), cx)))
                    })
                    .collect()
            }),
        )
        .flex_1()
        .min_h_0()
    }
    pub(super) fn revision_panel(&self, cx: &mut Context<Self>) -> Div {
        let mut pane = tool().child(row().p_3().child(btn(cx, msg!(back_to_history), Act::Mode(Mode::History), false)));
        if let Some(c) = &self.revision {
            pane = pane.child(
                col()
                    .px_3()
                    .gap_1()
                    .child(title(c.title.clone()))
                    .child(caption(format!("{}   {}   {}", &c.id[..8], c.author, c.date)).truncate()),
            )
        }
        if self.history.details.more || self.history.file_page > 0 {
            pane = pane.child(caption(format!(msg!(file_page), self.history.file_page + 1)).px_3())
        }
        if self.history.details.truncated && !self.history.details.more {
            pane = pane.child(caption(msg!(log_truncated)).px_3().mt_2().text_color(rgb(WARN)));
        }
        pane.child(section(format!("{}  ·  {}", msg!(push_files), self.list(self.mode).len())).mt_3())
            .child(self.changed_files(cx))
    }
    pub(super) fn push_panel(&self, cx: &mut Context<Self>) -> Div {
        let Some(targets) = &self.review.targets else { return tool() };
        let mut header = col()
            .p_3()
            .gap_2()
            .flex_none()
            .child(row().child(title(msg!(push_commits))).child(div().flex_1()).child(btn(
                cx,
                msg!(push_change),
                Act::Destination(None),
                false,
            )));
        let options = targets.options();
        if options.len() > 1 {
            let mut choices = row().id("push-targets").w_full().overflow_x_scroll();
            for (index, target) in options.iter().enumerate() {
                let active = self.review.plan.as_ref().is_some_and(|p| p.target == *target);
                choices = choices.child(btn(cx, target.name(), Act::Destination(Some(index)), active));
            }
            header = header.child(choices);
        }
        let Some(plan) = self.review.plan.as_ref() else {
            return tool()
                .child(header)
                .child(caption(msg!(choose_target)).px_3())
                .child(div().flex_1())
                .child(row().p_3().child(btn(cx, msg!(push_cancel), Act::Back, false)));
        };
        let summary = if plan.behind {
            msg!(push_diverged)
        } else if plan.base.is_none() {
            msg!(new_target)
        } else if plan.count == 0 && plan.multiple_urls() {
            msg!(push_multiple_current)
        } else if plan.count == 0 {
            msg!(push_empty)
        } else {
            msg!(push_local)
        };
        if let Some(notice) = plan.url_notice() {
            header = header.child(caption(notice).text_color(rgb(WARN)));
        }
        let mut pane = tool().child(
            header
                .child(div().text_color(rgb(BLUE)).child(plan.route()))
                .child(caption(summary).text_color(rgb(if plan.behind || plan.base.is_none() { WARN } else { SUB }))),
        );
        if let Some(id) = &self.review.last_commit {
            pane = pane.child(caption(format!(msg!(commit_local_done), id)).px_3().text_color(rgb(GREEN)))
        }
        pane = pane.child(section(plan.count_label()));
        if plan.count > plan.commits.len() {
            pane = pane.child(caption(format!(msg!(push_recent), plan.commits.len())).px_3())
        }
        pane = pane
            .child(
                uniform_list(
                    "outgoing",
                    plan.commits.len(),
                    cx.processor(|s, range: Range<usize>, _, cx| {
                        range
                            .map(|i| {
                                let c = &s.review.plan.as_ref().unwrap().commits[i];
                                col()
                                    .id(("out", i))
                                    .h(px(47.))
                                    .w_full()
                                    .px_3()
                                    .justify_center()
                                    .cursor_pointer()
                                    .bg(rgb(if s.review.outgoing == i { SELECT } else { SIDE }))
                                    .hover(|d| d.bg(rgb(BORDER)))
                                    .child(div().truncate().child(c.title.clone()))
                                    .child(caption(format!("{}   {}   {}", &c.id[..8], c.author, c.date)).truncate())
                                    .on_click(cx.listener(move |s, _, _, cx| s.act(Act::Outgoing(i), cx)))
                            })
                            .collect()
                    }),
                )
                .flex_1()
                .min_h_0(),
            )
            .child(
                section(format!("{}  ·  {}", msg!(push_files), self.files.len()))
                    .border_t_1()
                    .border_color(rgb(BORDER)),
            )
            .child(self.changed_files(cx));
        let mut buttons = row()
            .flex_none()
            .p_3()
            .border_t_1()
            .border_color(rgb(BORDER))
            .child(btn(cx, msg!(push_cancel), Act::Back, false))
            .child(div().flex_1());
        if plan.behind && plan.target.name() == self.state.upstream {
            buttons = buttons.child(btn(cx, msg!(update_project), Act::Action(Action::Update), true))
        }
        if plan.can_push() && !self.busy {
            let name = plan.target.name();
            let label = if name.len() <= 18 {
                format!(msg!(push_to), name)
            } else {
                msg!(push_ready).to_owned()
            };
            buttons = buttons.child(btn(cx, label, Act::Push, true));
            pane = pane.child(caption(msg!(push_waiting)).px_3().py_2().text_color(rgb(BLUE)));
        }
        pane.child(buttons)
    }
    pub(super) fn comparison(&self, cx: &mut Context<Self>) -> Div {
        let split = self.review.split;
        let layout = &self.patch.layout;
        let mut header = row()
            .h(px(43.))
            .flex_none()
            .border_b_1()
            .border_color(rgb(BORDER))
            .bg(rgb(SIDE))
            .px_3();
        if let Some(f) = &self.file {
            header = header.child(title(label(&f.path)).flex_1().min_w_0());
            if !layout.hunks.is_empty() {
                header = header
                    .child(caption(format!("+{}", layout.added)).text_color(rgb(GREEN)))
                    .child(caption(format!("−{}", layout.removed)).text_color(rgb(RED)))
                    .child(btn(cx, "↑", Act::Seek(-1), false))
                    .child(caption(format!(msg!(hunk_count), self.review.change + 1, layout.hunks.len())))
                    .child(btn(cx, "↓", Act::Seek(1), false))
            }
            if !self.patch.rows.is_empty() {
                header = header
                    .child(btn(cx, if split { msg!(unified) } else { msg!(split) }, Act::Split, false))
                    .child(btn(cx, msg!(shortcut_diff), Act::Full, false));
            }
        }
        let mut main = col().h_full().flex_1().child(header);
        let pair = self.history.base.as_ref().zip(self.revision.as_ref());
        let (left, right) = match (self.mode, pair) {
            (Mode::Revision, Some((base, revision))) => (&base[..8], &revision.id[..8]),
            (Mode::Work, _) => (msg!(commit_work_left), msg!(commit_work_right)),
            (Mode::Index, _) => (msg!(commit_left), msg!(commit_right)),
            _ => (msg!(push_before), msg!(push_after)),
        };
        if self.in_commit() && self.file.is_some() {
            let mut tools = row().h(px(38.)).flex_none().px_3().border_b_1().border_color(rgb(BORDER));
            tools = tools
                .child(
                    caption(if self.mode == Mode::Index { msg!(included) } else { msg!(excluded) })
                        .text_color(rgb(if self.mode == Mode::Index { GREEN } else { SUB })),
                )
                .child(div().flex_1())
                .child(btn(cx, msg!(group), Act::Group, false));
            if self.mode == Mode::Work && self.patch.snap.is_some() {
                tools = tools.child(btn(
                    cx,
                    if self.selected.is_empty() {
                        msg!(rollback_file)
                    } else {
                        msg!(rollback_lines)
                    },
                    Act::Action(Action::Rollback),
                    false,
                ))
            }
            if !self.selected.is_empty() {
                let count = self.selected.len();
                let action = if self.mode == Mode::Index {
                    format!(msg!(unstage_lines), count)
                } else {
                    format!(msg!(stage_lines), count)
                };
                tools = tools.child(btn(cx, action, Act::Partial, true))
            }
            main = main.child(tools)
        }
        if self.in_commit()
            && !self.review.ignore
            && self.file.as_ref().is_some_and(|f| f.partial)
            && self.patch.snap.is_none()
            && !self.reading
        {
            main = main.child(caption(msg!(unsafe_text)).text_color(rgb(WARN)).px_3());
        }
        if let Some((before, after)) = self.file.as_ref().and_then(|f| f.modes.split_once(' '))
            && before != after
            && before != "000000"
            && after != "000000"
        {
            main = main.child(caption(format!(msg!(file_mode_change), before, after)).text_color(rgb(WARN)).px_3());
        }
        if self.trusted()
            && self
                .file
                .as_ref()
                .is_some_and(|f| f.kind != "?" && !(self.in_commit() && f.kind == "A"))
            && (self.in_commit() || self.mode == Mode::Revision)
        {
            main = main.child(
                row()
                    .px_3()
                    .py_1()
                    .flex_none()
                    .child(btn(cx, msg!(file_log), Act::Tool(Tool::FileLog), false))
                    .when(self.in_commit() || self.file.as_ref().is_some_and(|f| f.kind != "D"), |d| {
                        d.child(btn(cx, msg!(file_blame), Act::Tool(Tool::Blame), false))
                    }),
            );
        }
        if self.patch.rows.is_empty() {
            let message = if self.reading {
                msg!(reading)
            } else if self.error {
                &self.message
            } else if self.file.is_some() {
                msg!(no_text_changes_to_show)
            } else if self.mode == Mode::Push && self.review.plan.as_ref().is_some_and(|p| p.behind) {
                msg!(push_diverged)
            } else if self.mode == Mode::Push && self.review.plan.as_ref().is_some_and(|p| !p.can_push()) {
                msg!(push_empty)
            } else if self.mode == Mode::Push && self.review.plan.as_ref().is_some_and(|p| p.multiple_urls() && p.count == 0) {
                msg!(push_multiple_current)
            } else {
                msg!(review_hint)
            };
            return main.child(col().flex_1().p_4().items_center().justify_center().child(caption(message)));
        }
        let mut labels = row()
            .gap_0()
            .h(px(30.))
            .flex_none()
            .bg(rgb(0x252629))
            .border_b_1()
            .border_color(rgb(BORDER));
        let controls = row()
            .gap_1()
            .pr_2()
            .flex_none()
            .child(btn(cx, msg!(diff_context), Act::Tool(Tool::Fold), self.review.fold))
            .child(btn(cx, msg!(diff_space), Act::Tool(Tool::Ignore), self.review.ignore));
        if split {
            labels = labels.child(caption(left).px_3().flex_1().min_w_0().truncate()).child(
                row()
                    .flex_1()
                    .min_w_0()
                    .border_l_1()
                    .border_color(rgb(BORDER))
                    .child(caption(right).px_3().flex_1().truncate())
                    .child(controls),
            );
        } else {
            labels = labels
                .child(caption(format!("{left}  →  {right}")).px_3().flex_1().truncate())
                .child(controls);
        }
        main = main.child(labels);
        if self.review.ignore {
            main = main.child(caption(msg!(diff_spaces_hint)).text_color(rgb(WARN)).px_3())
        }
        let count = self.review.projection.rows.len();
        main = main.child(
            uniform_list(
                "compare",
                count,
                cx.processor(|s, range: Range<usize>, _, cx| {
                    range
                        .map(|index| {
                            let (i, skip) = s.review.projection.rows[index];
                            if skip > 0 {
                                return row()
                                    .id(("expand", i))
                                    .w_full()
                                    .h(px(23.))
                                    .justify_center()
                                    .bg(rgb(0x283445))
                                    .text_color(rgb(BLUE))
                                    .cursor_pointer()
                                    .child(format!(msg!(diff_skipped), skip))
                                    .on_click(cx.listener(move |s, _, _, cx| s.act(Act::Tool(Tool::Expand(i)), cx)))
                                    .into_any_element();
                            }
                            let line = row()
                                .w_full()
                                .h(px(23.))
                                .gap_0()
                                .font_family(crate::platform::MONO)
                                .text_size(px(12.))
                                .on_scroll(cx.listener(|s, event: &ScrollEvent, window, cx| {
                                    let delta = event.delta.pixel_delta(px(23.));
                                    let dx = if event.shift && delta.x == px(0.) { delta.y } else { delta.x };
                                    if dx == px(0.) {
                                        return;
                                    }
                                    let width = (window.viewport_size().width - px(PANEL)) / if s.review.split { 2. } else { 1. };
                                    let layout = &s.patch.layout;
                                    let content = px(layout.columns as f32 * 7.3 + if layout.endings { 145. } else { 96. });
                                    s.review.horizontal = (s.review.horizontal - dx).clamp(px(0.), (content - width).max(px(0.)));
                                    cx.notify()
                                }));
                            if s.review.split {
                                let p = &s.patch.layout.pairs[i];
                                line.child(s.cell(i, false, p.left, p.old_line, p.left_mark.clone(), cx))
                                    .child(s.cell(i, true, p.right, p.new_line, p.right_mark.clone(), cx))
                            } else {
                                line.child(s.cell(i, false, Some(i), s.patch.rows[i].number, 0..0, cx))
                            }
                            .into_any_element()
                        })
                        .collect()
                }),
            )
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0(),
        );
        if self.patch.snap.is_some() {
            main = main.child(caption(msg!(selection_hint)).flex_none().px_3().py_2())
        }
        main
    }
    fn cell(
        &self,
        pos: usize,
        right: bool,
        index: Option<usize>,
        number: usize,
        mark: Range<usize>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = pos * 2 + usize::from(right);
        let line = row()
            .id(("cell", id))
            .h_full()
            .flex_1()
            .min_w_0()
            .gap_1()
            .overflow_hidden()
            .when(right, |e| e.border_l_1().border_color(rgb(0x515459)));
        let Some(i) = index else { return line.bg(rgb(0x28292d)) };
        let r = if self.review.split && !right {
            self.patch.original.get(&i).unwrap_or(&self.patch.rows[i])
        } else {
            &self.patch.rows[i]
        };
        let selected = self.selected.contains(&i);
        let (bg, accent) = match r.sign {
            '-' => (0x422c30, RED),
            '+' => (0x264033, GREEN),
            _ => (BG, MUTED),
        };
        let pick = self.patch.snap.is_some() && r.hunk != 0;
        let offset = self.review.horizontal;
        line.bg(rgb(if selected { SELECT } else { bg }))
            .child(div().w(px(3.)).flex_none().h_full().bg(rgb(if r.hunk > 0 { accent } else { bg })))
            .child(
                div()
                    .id(("hunk", id))
                    .flex_none()
                    .w(px(14.))
                    .text_color(rgb(accent))
                    .child(if pick { if selected { "◆" } else { "◇" } } else { "" })
                    .when(pick, |d| {
                        d.cursor_pointer().on_click(cx.listener(move |s, _, _, cx| {
                            cx.stop_propagation();
                            s.act(Act::Line(i, true), cx)
                        }))
                    }),
            )
            .child(div().w(px(39.)).flex_none().text_color(rgb(MUTED)).child(format!("{number:>5}")))
            .child(div().w(px(10.)).flex_none().text_color(rgb(accent)).child(r.sign.to_string()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .relative()
                            .left(-offset)
                            .whitespace_nowrap()
                            .child(styled(r, mark, self.patch.layout.endings)),
                    ),
            )
            .when(pick, |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(move |s, _, _, cx| s.act(Act::Line(i, false), cx)))
            })
    }
}
fn styled(r: &Row, mark: Range<usize>, endings: bool) -> StyledText {
    let source = r.content.trim_end_matches(['\n', '\r']);
    let mut highlights = vec![];
    for &(start, end, color) in &r.syntax {
        if end > source.len() {
            continue;
        }
        let style = HighlightStyle {
            color: Some(rgb(color).into()),
            ..Default::default()
        };
        if mark.is_empty() || start >= mark.end || end <= mark.start {
            highlights.push((start..end, style))
        } else {
            if start < mark.start {
                highlights.push((start..mark.start, style))
            }
            if end > mark.end {
                highlights.push((mark.end..end, style))
            }
        }
    }
    if !mark.is_empty() {
        highlights.push((
            mark,
            HighlightStyle {
                background_color: Some(rgb(if r.sign == '-' { 0x783c40 } else { 0x346b48 }).into()),
                ..Default::default()
            },
        ));
        highlights.sort_by_key(|(range, _)| range.start);
    }
    let mut text = source.to_owned();
    if endings && r.hunk != 0 {
        let label = if r.content.ends_with("\r\n") {
            msg!(crlf)
        } else if r.content.ends_with('\n') {
            msg!(lf)
        } else {
            msg!(no_eol)
        };
        text.push_str("  ");
        text.push_str(label);
        highlights.push((
            source.len()..text.len(),
            HighlightStyle {
                color: Some(rgb(WARN).into()),
                ..Default::default()
            },
        ));
    }
    StyledText::new(text).with_highlights(highlights)
}
