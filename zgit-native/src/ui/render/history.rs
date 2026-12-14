use super::*;
use crate::graph::Edge;

const COLORS: [u32; 8] = [0xb64c4c, 0x42ac54, 0x7652b9, 0x54a4ee, 0xf1ad55, 0x47bdb4, 0xd978ae, 0xb2bd58];

fn color(lane: usize) -> Rgba {
    rgb(COLORS[lane % COLORS.len()])
}

pub(super) fn spacing(log: &[Commit]) -> f32 {
    let last = log.iter().map(|c| c.graph.last_lane()).max().unwrap_or(0);
    (144. / last.max(1) as f32).min(18.)
}

pub(super) fn graph(log: &[Commit], i: usize, spacing: f32, hover: Option<(usize, usize, usize)>) -> impl IntoElement {
    let row = &log[i].graph;
    let lane = row.lane;
    let tint = row.color as usize;
    let head = log[i].refs.split(", ").any(|r| r == "HEAD" || r.starts_with("HEAD -> "));
    let active = hover.filter(|&(_, a, b)| a <= i && i <= b).map(|(l, _, _)| l);
    let edges = |commit: &Commit| {
        let mut edges = commit.graph.below.clone();
        if commit.parents.len() > 1 {
            for edge in &mut edges {
                if edge.from as usize == commit.graph.lane {
                    edge.color = commit.graph.color;
                }
            }
        }
        edges
    };
    let above = i.checked_sub(1).map(|prev| edges(&log[prev])).unwrap_or_default();
    let below = edges(&log[i]);
    let last = above
        .iter()
        .fold(row.last_lane(), |last, edge| last.max(edge.from as usize).max(edge.to as usize));
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let x = |slot: usize| bounds.origin.x + px(7. + spacing * slot as f32);
            let y = bounds.center().y;
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                let mut paint = |edges: &[Edge], start: Pixels| {
                    for edge in edges {
                        let tint = if active.is_some_and(|l| l != edge.color as usize) {
                            rgb(0x555b65)
                        } else {
                            color(edge.color as usize)
                        };
                        if edge.from == edge.to {
                            let bounds = Bounds::new(point(x(edge.from as usize) - px(0.8), start), size(px(1.6), bounds.size.height));
                            window.paint_quad(fill(bounds, tint));
                            continue;
                        }
                        let mut line = PathBuilder::stroke(px(1.7));
                        line.move_to(point(x(edge.from as usize), start));
                        line.line_to(point(x(edge.to as usize), start + bounds.size.height));
                        if let Ok(path) = line.build() {
                            window.paint_path(path, tint);
                        }
                    }
                };
                paint(&above, y - bounds.size.height);
                paint(&below, y);
            });
            let radius = px(if head {
                6.5
            } else if active == Some(tint) {
                5.5
            } else {
                4.25
            });
            let dot = Bounds::new(point(x(lane) - radius, y - radius), size(radius * 2., radius * 2.));
            window.paint_quad(fill(dot, color(tint)).corner_radii(radius));
            if head {
                for (r, fill_color) in [(4.5, rgb(BG)), (2.5, color(tint))] {
                    let inner = Bounds::new(point(x(lane) - px(r), y - px(r)), size(px(2. * r), px(2. * r)));
                    window.paint_quad(fill(inner, fill_color).corner_radii(px(r)));
                }
            }
        },
    )
    .flex_none()
    .h_full()
    .w(px(14. + spacing * last as f32))
}

fn badge(reference: &str) -> Div {
    let (fg, bg) = if reference.starts_with("HEAD") {
        (0x88dca1, 0x243e31)
    } else if reference.starts_with("tag: ") {
        (0xf6c177, 0x483622)
    } else if reference.starts_with("refs/remotes/") {
        (0xcfadff, 0x3d3053)
    } else {
        (BLUE, 0x263b54)
    };
    let text = reference
        .replace("refs/heads/", "")
        .replace("refs/remotes/", "")
        .replace("refs/tags/", "");
    div()
        .px_1()
        .rounded_sm()
        .text_size(px(11.))
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .truncate()
        .max_w(px(132.))
        .child(text)
}

fn row_badges(refs: &str, compact: bool) -> Div {
    let mut names: Vec<_> = refs.split(", ").filter(|v| !v.is_empty()).collect();
    names.sort_by_key(|name| {
        let order = if name.starts_with("HEAD") {
            0
        } else if name.starts_with("refs/heads/") {
            1
        } else if name.starts_with("refs/remotes/") {
            2
        } else {
            3
        };
        (order, *name)
    });
    let count = if compact { 1 } else { 2 };
    let mut badges = row().gap_1().flex_none();
    for name in names.iter().take(count) {
        let mut item = badge(name);
        if let Some(branch) = name.strip_prefix("HEAD -> refs/heads/") {
            item = badge(branch).bg(rgb(0x243e31)).text_color(rgb(0x88dca1));
        }
        badges = badges.child(item.max_w(px(102.)));
    }
    if names.len() > count {
        badges = badges.child(caption(format!("+{}", names.len() - count)));
    }
    badges
}

fn branch_label(q: &Query) -> String {
    if q.follow {
        return msg!(history_follow).to_owned();
    }
    let name = q.branch.trim_start_matches("refs/heads/").trim_start_matches("refs/remotes/");
    if q.extra_branches.is_empty() {
        name.to_owned()
    } else {
        format!("{} +{}", name.chars().take(9).collect::<String>(), q.extra_branches.len())
    }
}
fn filter(cx: &mut Context<View>, title: &str, value: &str, action: Filter) -> impl IntoElement {
    let label = if value.is_empty() {
        title.to_owned()
    } else {
        value.chars().take(14).collect()
    };
    row()
        .id(format!("filter-{action:?}"))
        .h(px(27.))
        .px_1()
        .flex_none()
        .rounded_sm()
        .cursor_pointer()
        .text_color(rgb(if value.is_empty() { SUB } else { BLUE }))
        .hover(|e| e.bg(rgb(BORDER)))
        .child(format!("{label}  ﹀"))
        .on_click(cx.listener(move |s, _, _, cx| s.act(Act::Filter(action), cx)))
}

impl View {
    pub(super) fn history(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let trusted = self.trusted();
        let width = window.viewport_size().width
            - if self.history.tools || self.workspace.open {
                px(226.)
            } else {
                px(0.)
            };
        let details = self.history.show && width >= px(830.);
        let compact = width < px(1060.);
        let mut bar = row()
            .flex_none()
            .px_2()
            .h(px(43.))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(btn(cx, msg!(log_tools), Act::ToggleTools, self.history.tools))
            .child(
                div()
                    .flex_1()
                    .min_w(px(112.))
                    .max_w(px(302.))
                    .h(px(27.))
                    .border_1()
                    .border_color(rgb(0x50535a))
                    .rounded_sm()
                    .overflow_hidden()
                    .child(self.history.search.view.clone()),
            )
            .child(btn(cx, msg!(log_find), Act::Find, false));
        if trusted {
            bar = bar.child(btn(
                cx,
                match (self.query.regex, self.query.match_case) {
                    (true, true) => ".* Aa",
                    (true, false) => ".* ✓",
                    (false, true) => "Aa ✓",
                    _ => ".*",
                },
                Act::Tool(Tool::SearchOptions),
                self.query.regex || self.query.match_case,
            ));
            bar = bar
                .child(filter(cx, msg!(log_branch), &branch_label(&self.query), Filter::Branch))
                .child(filter(cx, msg!(log_author), &self.query.author, Filter::Author))
                .child(filter(cx, msg!(log_since), &self.query.since, Filter::Since))
                .child(filter(cx, msg!(path), &self.query.path, Filter::Path));
        } else if !compact {
            bar = bar.child(caption(msg!(log_local)));
        }
        bar = bar.child(btn(
            cx,
            if self.query.all_refs() {
                msg!(all_refs)
            } else if self.query.branch.is_empty() {
                "HEAD"
            } else {
                msg!(selected_refs)
            },
            Act::All,
            self.query.all_refs(),
        ));
        if trusted && !self.workspace.previous.is_empty() {
            bar = bar.child(btn(cx, "‹", Act::Tool(Tool::Travel(false)), false));
        }
        if trusted && !self.workspace.next.is_empty() {
            bar = bar.child(btn(cx, "›", Act::Tool(Tool::Travel(true)), false));
        }
        if !self.query.unfiltered() || self.query.head_only || !self.query.branch.is_empty() || !self.highlight.is_empty() {
            bar = bar.child(btn(cx, msg!(log_clear), Act::ResetLog, false))
        }
        bar = bar
            .child(div().flex_1())
            .child(btn(
                cx,
                format!(
                    "{}–{}",
                    self.query.offset + usize::from(!self.log.is_empty()),
                    self.query.offset + self.log.len()
                ),
                Act::Jump,
                false,
            ))
            .child(btn(cx, msg!(log_details), Act::ToggleDetails, details));
        let mut body = row().gap_0().items_start().flex_1().min_h_0().w_full();
        let mut list = col().flex_1().h_full().overflow_hidden();
        if self.log.is_empty() {
            list = list.child(
                caption(if self.history.loading {
                    msg!(reading_history)
                } else {
                    msg!(no_commits_on_this_page)
                })
                .p_4(),
            );
        } else {
            let step = spacing(&self.log);
            let name_width = self.log.iter().map(|c| c.author.chars().count()).max().unwrap_or_default() as f32 * 7.5;
            let author = px(name_width.clamp(58., if compact { 85. } else { 106. }));
            let show_id = !details || width >= px(1130.);
            let selected = self.history_index();
            list = list.child(
                row()
                    .h(px(28.))
                    .flex_none()
                    .px_3()
                    .bg(rgb(SIDE))
                    .child(caption(msg!(heading_author)).w(author).flex_none())
                    .child(caption(msg!(heading_date)).w(px(112.)).flex_none())
                    .child(caption(msg!(heading_commit)).flex_1())
                    .when(show_id, |r| r.child(caption(msg!(heading_id)).w(px(66.)).flex_none())),
            );
            list = list.child(
                uniform_list(
                    "history",
                    self.log.len(),
                    cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                        if range.len() > 1 && !s.history.loading && !s.history.paused {
                            if range.end + 24 >= s.log.len() && s.history.more {
                                s.fetch_log(Load::Older, cx)
                            } else if range.start < 16 && s.query.offset > 0 {
                                s.fetch_log(Load::Newer, cx)
                            }
                        }
                        range
                            .map(|i| {
                                let c = &s.log[i];
                                let active = selected == Some(i);
                                let matched = !s.highlight.is_empty() && c.matches(&s.highlight);
                                let dim = c.parents.len() > 1 && !active;
                                let text = if dim { 0x9095a2 } else { TEXT };
                                let meta = if active {
                                    TEXT
                                } else if dim {
                                    0x8b909d
                                } else {
                                    SUB
                                };
                                let base = s.history.base.as_ref() == Some(&c.id);
                                row()
                                    .w_full()
                                    .id(("log", i))
                                    .px_3()
                                    .h(px(ROW_HEIGHT))
                                    .cursor_pointer()
                                    .bg(rgb(if active {
                                        SELECT
                                    } else if base {
                                        0x244238
                                    } else if matched {
                                        0x544326
                                    } else {
                                        BG
                                    }))
                                    .when(!active, |d| d.hover(|e| e.bg(rgb(SIDE))))
                                    .child(caption(c.author.clone()).text_color(rgb(meta)).truncate().flex_none().w(author))
                                    .child(caption(c.date.clone()).text_color(rgb(meta)).flex_none().w(px(112.)))
                                    .child(
                                        div()
                                            .id(("lane", i))
                                            .flex_none()
                                            .h_full()
                                            .child(graph(&s.log, i, step, s.workspace.hover))
                                            .on_hover(cx.listener(move |s, over: &bool, _, cx| s.hover_lane(i, *over, cx)))
                                            .on_click(cx.listener(move |s, _, w, cx| {
                                                w.focus(&s.focus, cx);
                                                cx.stop_propagation();
                                                let target = if s.history_index() == Some(i) {
                                                    s.log[i]
                                                        .parents
                                                        .first()
                                                        .and_then(|id| s.log.iter().position(|r| &r.id == id))
                                                        .unwrap_or(i)
                                                } else {
                                                    i
                                                };
                                                s.act(Act::Revision(target), cx);
                                                s.log_scroll.scroll_to_item(target, ScrollStrategy::Nearest);
                                            })),
                                    )
                                    .child(div().flex_1().min_w_0().truncate().text_color(rgb(text)).child(c.title.clone()))
                                    .when(!c.refs.is_empty(), |r| r.child(row_badges(&c.refs, details && width < px(986.))))
                                    .when(show_id, |r| {
                                        r.child(caption(&c.id[..8]).flex_none().w(px(66.)).font_family(crate::platform::MONO))
                                    })
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |s, _, w, cx| {
                                            w.focus(&s.focus, cx);
                                            if !s.busy {
                                                s.log_menu(i, cx)
                                            }
                                        }),
                                    )
                                    .on_click(cx.listener(move |s, ev: &ClickEvent, w, cx| {
                                        w.focus(&s.focus, cx);
                                        if crate::platform::primary(&ev.modifiers()) && !active && !s.busy {
                                            s.history.base_file = s.revision.as_ref().and_then(|c| c.followed.clone());
                                            s.history.base = s.revision.as_ref().map(|c| c.id.clone());
                                            s.act(Act::Revision(i), cx);
                                        } else if ev.click_count() == 2 && s.history_index() == Some(i) {
                                            s.open_history_file(0, cx)
                                        } else if !active || !s.history.show {
                                            s.act(Act::Revision(i), cx)
                                        }
                                    }))
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.log_scroll)
                .flex_1()
                .min_h_0(),
            );
        }
        body = body.child(list);
        if details {
            body = body.child(self.inspector(compact, cx))
        }
        col()
            .flex_1()
            .h_full()
            .child(div().id("history-tools").overflow_x_scroll().flex_none().child(bar))
            .child(body)
    }

    fn inspector(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        let h = &self.history;
        let mut pane = col()
            .h_full()
            .w(px(if compact { 269. } else { 312. }))
            .flex_none()
            .bg(rgb(SIDE))
            .border_l_1()
            .border_color(rgb(BORDER));
        let Some(commit) = self.revision.as_ref() else {
            return pane.child(caption(msg!(log_select)).p_3());
        };
        let files = &h.details.files;
        let add = files.iter().filter(|f| f.kind == "A").count();
        let del = files.iter().filter(|f| f.kind == "D").count();
        let mut head = row()
            .h(px(32.))
            .flex_none()
            .px_3()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(msg!(log_files)))
            .child(caption(format!("{}{}", files.len(), if h.details.truncated { "+" } else { "" })))
            .child(div().flex_1());
        if !files.is_empty() {
            head = head.child(
                caption(msg!(log_diff))
                    .text_color(rgb(BLUE))
                    .id("open-history-file")
                    .cursor_pointer()
                    .on_click(cx.listener(|s, _, _, cx| s.open_history_file(s.history.selected_file, cx))),
            );
        }
        pane = pane.child(head);
        if let Some(base) = &h.base {
            pane = pane.child(
                caption(format!("{}  →  {}", &base[..8], &commit.id[..8]))
                    .text_color(rgb(BLUE))
                    .px_3()
                    .pb_2(),
            );
        }
        if !h.pending && (h.file_page > 0 || h.details.more) {
            let page = h.file_page;
            pane = pane.child(
                row()
                    .flex_none()
                    .px_3()
                    .pb_1()
                    .when(page > 0, |r| r.child(btn(cx, "‹", Act::FilePage(page - 1), false)))
                    .child(caption(format!(msg!(file_page), page + 1)))
                    .when(h.details.more, |r| r.child(btn(cx, "›", Act::FilePage(page + 1), false))),
            );
        }
        if h.details.truncated && !h.details.more {
            pane = pane.child(caption(msg!(log_truncated)).text_color(rgb(WARN)).px_3().pb_2())
        }
        if files.is_empty() {
            let message = if h.pending {
                msg!(reading)
            } else if !h.error.is_empty() {
                &h.error
            } else if h.base.as_ref() == Some(&commit.id) {
                msg!(log_compare)
            } else {
                msg!(log_empty)
            };
            pane = pane.child(caption(message).p_3().flex_1())
        } else {
            pane = pane
                .child(caption(format!(msg!(log_stats), add, files.len() - add - del, del)).px_3().pb_2())
                .child(
                    uniform_list(
                        "log-files",
                        files.len(),
                        cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                            range
                                .map(|i| {
                                    let f = &s.history.details.files[i];
                                    row()
                                        .id(("log-file", i))
                                        .w_full()
                                        .h(px(28.))
                                        .px_3()
                                        .cursor_pointer()
                                        .bg(rgb(if s.history.selected_file == i { SELECT } else { SIDE }))
                                        .hover(|e| e.bg(rgb(BORDER)))
                                        .child(changes::file_name(f, ""))
                                        .on_mouse_down(
                                            MouseButton::Right,
                                            cx.listener(move |s, _, _, cx| {
                                                if s.trusted() && !s.busy {
                                                    s.history.selected_file = i;
                                                    s.file_menu(cx);
                                                    cx.notify()
                                                }
                                            }),
                                        )
                                        .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                                            w.focus(&s.focus, cx);
                                            s.history.selected_file = i;
                                            if e.click_count() == 2 {
                                                s.open_history_file(i, cx)
                                            }
                                            cx.notify()
                                        }))
                                })
                                .collect()
                        }),
                    )
                    .track_scroll(&h.scroll)
                    .flex_1()
                    .min_h_0(),
                )
        }
        let text = if h.details.message.is_empty() {
            commit.title.clone()
        } else {
            h.details.message.clone()
        };
        let mut info = col()
            .id("log-info")
            .overflow_y_scroll()
            .h(px(212.))
            .flex_none()
            .border_t_1()
            .border_color(rgb(BORDER))
            .p_3()
            .gap_2()
            .child(
                row()
                    .child(
                        div()
                            .font_family(crate::platform::MONO)
                            .text_color(rgb(BLUE))
                            .child(commit.id[..8].to_string()),
                    )
                    .child(caption(commit.date.clone())),
            )
            .child(div().font_weight(FontWeight::SEMIBOLD).child(commit.author.clone()))
            .child(div().child(text));
        if self.trusted() && !files.is_empty() {
            info = info.child(
                row()
                    .flex_none()
                    .child(btn(cx, msg!(file_log), Act::Tool(Tool::FileLog), false))
                    .when(files.get(self.history.selected_file).is_some_and(|f| f.kind != "D"), |d| {
                        d.child(btn(cx, msg!(file_blame), Act::Tool(Tool::Blame), false))
                    }),
            );
        }
        if !commit.refs.is_empty() {
            info = info.child(row().flex_wrap().children(commit.refs.split(", ").take(8).map(badge)))
        }
        if !commit.parents.is_empty() {
            let mut links = row().flex_wrap().child(caption(msg!(log_parent)));
            for (n, parent) in commit.parents.iter().take(5).enumerate() {
                let label = caption(parent.chars().take(8).collect::<String>());
                if let Some(i) = self.log.iter().position(|row| row.id == *parent) {
                    links = links.child(
                        label
                            .id(("parent", n))
                            .cursor_pointer()
                            .text_color(rgb(BLUE))
                            .hover(|e| e.underline())
                            .on_click(cx.listener(move |s, _, w, cx| {
                                w.focus(&s.focus, cx);
                                s.act(Act::Revision(i), cx);
                                s.log_scroll.scroll_to_item_strict(i, ScrollStrategy::Center);
                            })),
                    );
                } else {
                    links = links.child(label);
                }
            }
            info = info.child(links);
        }
        pane.child(info).child(
            row()
                .flex_none()
                .px_3()
                .h(px(42.))
                .child(btn(cx, msg!(log_copy), Act::CopyHash, false))
                .child(btn(
                    cx,
                    if h.base.is_some() { msg!(log_stop) } else { msg!(log_base) },
                    Act::Base,
                    h.base.is_some(),
                )),
        )
    }
}
