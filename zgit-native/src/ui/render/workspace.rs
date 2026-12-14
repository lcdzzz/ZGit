use super::*;
use std::ops::Range;
impl View {
    pub(super) fn branches_panel(&self, cx: &mut Context<Self>) -> Div {
        let w = &self.workspace;
        let items = w.visible.clone();
        let mut panel = col()
            .w(px(226.))
            .h_full()
            .flex_none()
            .bg(rgb(SIDE))
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(
                row()
                    .h(px(43.))
                    .px_2()
                    .flex_none()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(msg!(branch_list)))
                    .child(caption(items.len().to_string()))
                    .child(div().flex_1())
                    .child(btn(cx, "×", Act::Tool(Tool::Branches), false)),
            )
            .child(
                row().px_2().pb_2().flex_none().child(
                    div()
                        .id("find-branch")
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(rgb(BG))
                        .text_color(rgb(if w.filter.is_empty() { SUB } else { TEXT }))
                        .child(if w.filter.is_empty() {
                            msg!(branch_find).to_owned()
                        } else {
                            w.filter.clone()
                        })
                        .on_click(cx.listener(|s, _, _, cx| s.act(Act::Tool(Tool::FindBranch), cx))),
                ),
            )
            .child(caption(msg!(branch_one)).px_2().pb_2().text_size(px(11.)));
        if w.branches.len() > 4096 {
            panel = panel.child(caption(msg!(branch_more)).text_color(rgb(WARN)).px_2())
        }
        if items.is_empty() {
            return panel.child(caption(if w.loading { msg!(loading) } else { msg!(branch_no_matches) }).p_3());
        }
        panel.child(
            uniform_list(
                "branch-list",
                items.len(),
                cx.processor(move |s, range: Range<usize>, _, cx| {
                    range
                        .map(|idx| {
                            let i = items[idx];
                            let b = &s.workspace.branches[i];
                            let star = s.workspace.favorites.contains(&b.reference);
                            let active = b.reference == s.query.branch || s.query.extra_branches.contains(&b.reference);
                            let mut meta = if b.remote {
                                msg!(branch_remote).to_string()
                            } else if b.upstream.is_empty() {
                                msg!(branch_local).to_string()
                            } else {
                                b.upstream.clone()
                            };
                            if !b.tracking.is_empty() {
                                meta = format!("{}  ·  {}", b.tracking, meta)
                            }
                            row()
                                .w_full()
                                .h(px(44.))
                                .px_2()
                                .gap_1()
                                .id(("branch", i))
                                .bg(rgb(if active { SELECT } else { SIDE }))
                                .hover(|e| e.bg(rgb(BORDER)))
                                .cursor_pointer()
                                .child(
                                    div()
                                        .id(("star", i))
                                        .text_size(px(17.))
                                        .text_color(rgb(if star { 0xf6c177 } else { SUB }))
                                        .child(if star { "★" } else { "☆" })
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            cx.stop_propagation();
                                            s.act(Act::Tool(Tool::Star(i)), cx)
                                        })),
                                )
                                .child(
                                    col()
                                        .flex_1()
                                        .child(
                                            div()
                                                .truncate()
                                                .text_color(rgb(if b.current {
                                                    0x80d69a
                                                } else if b.remote {
                                                    0xcfadff
                                                } else {
                                                    TEXT
                                                }))
                                                .child(format!("{}{}", if b.current { "✓ " } else { "" }, b.name)),
                                        )
                                        .child(caption(meta).text_size(px(11.)).truncate()),
                                )
                                .child(
                                    div()
                                        .id(("branch-menu", i))
                                        .text_color(rgb(SUB))
                                        .px_1()
                                        .child("•••")
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            cx.stop_propagation();
                                            s.act(Act::Tool(Tool::Menu(i)), cx)
                                        })),
                                )
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |s, _, _, cx| s.act(Act::Tool(Tool::Menu(i)), cx)),
                                )
                                .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                                    s.act(Act::Tool(Tool::Branch(i, crate::platform::primary(&e.modifiers()))), cx)
                                }))
                        })
                        .collect()
                }),
            )
            .flex_1()
            .min_h_0(),
        )
    }

    pub(super) fn blame_panel(&self, cx: &mut Context<Self>) -> Div {
        let data = self.workspace.blame.as_ref().unwrap();
        let panel = col().size_full().child(
            row()
                .h(px(43.))
                .bg(rgb(SIDE))
                .px_3()
                .flex_none()
                .child(btn(cx, "‹", Act::Tool(Tool::CloseBlame), false))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.workspace.blame_title.clone()),
                )
                .child(caption(msg!(blame_hint))),
        );
        if data.lines.is_empty() {
            return panel.child(caption(msg!(blame_empty)).p_4());
        }
        panel.child(
            uniform_list(
                "blame",
                data.lines.len(),
                cx.processor(|s, range: Range<usize>, _, cx| {
                    let data = s.workspace.blame.as_ref().unwrap();
                    range
                        .map(|i| {
                            let (id, text) = &data.lines[i];
                            let id = *id;
                            let a = &data.commits[id];
                            row()
                                .w_full()
                                .h(px(24.))
                                .id(("blame-line", i))
                                .px_2()
                                .cursor_pointer()
                                .bg(rgb(if id.is_multiple_of(2) { BG } else { 0x242629 }))
                                .hover(|e| e.bg(rgb(SELECT)))
                                .child(
                                    caption(a.id[..8].to_string())
                                        .w(px(67.))
                                        .text_color(rgb(BLUE))
                                        .font_family(crate::platform::MONO),
                                )
                                .child(caption(a.date.clone()).w(px(81.)))
                                .child(div().truncate().w(px(105.)).child(a.author.clone()))
                                .child(caption(a.summary.clone()).w(px(151.)).truncate())
                                .child(caption(format!("{:>5}", i + 1)).font_family(crate::platform::MONO).w(px(45.)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .border_l_1()
                                        .border_color(rgb(BORDER))
                                        .pl_2()
                                        .font_family(crate::platform::MONO)
                                        .text_size(px(12.))
                                        .truncate()
                                        .child(text.replace('\t', "    ")),
                                )
                                .on_click(cx.listener(move |s, _, _, cx| s.act(Act::Tool(Tool::Origin(id)), cx)))
                        })
                        .collect()
                }),
            )
            .flex_1()
            .min_h_0(),
        )
    }
}
