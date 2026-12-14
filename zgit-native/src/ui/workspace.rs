use super::*;
use crate::inspect::{Blame, Branch};
use std::io::{Read, Write};

#[derive(Default)]
pub(super) struct Workspace {
    pub lists: changelists::Changelists,
    pub undo: Option<Arc<crate::actions::Replacement>>,
    pub branches: Vec<Branch>,
    pub visible: Arc<Vec<usize>>,
    pub filter: String,
    pub open: bool,
    pub loading: bool,
    pub favorites: BTreeSet<String>,
    pub blame: Option<Blame>,
    pub blame_title: String,
    pub tree: bool,
    pub settings_blocked: bool,
    pub rows: Vec<tree::Item>,
    pub folded: BTreeSet<(usize, String, PathBuf)>,
    pub generation: u64,
    pub previous: Vec<(Query, Option<String>)>,
    pub next: Vec<(Query, Option<String>)>,
    pub restore: Option<String>,
    pub hover: Option<(usize, usize, usize)>,
}
impl Workspace {
    fn update_visible(&mut self) {
        let needle = self.filter.to_lowercase();
        let mut ids: Vec<_> = self
            .branches
            .iter()
            .take(4096)
            .enumerate()
            .filter(|(_, b)| needle.is_empty() || b.name.to_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect();
        ids.sort_by_key(|&i| {
            let b = &self.branches[i];
            (!self.favorites.contains(&b.reference), b.remote, !b.current)
        });
        self.visible = Arc::new(ids);
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Tool {
    Branches,
    FindBranch,
    Star(usize),
    Branch(usize, bool),
    Menu(usize),
    FileLog,
    Blame,
    CloseBlame,
    Origin(usize),
    Fold,
    Expand(usize),
    Ignore,
    Tree,
    Folder(usize),
    SearchOptions,
    Travel(bool),
}

impl View {
    fn snapshot(&self) -> (Query, Option<String>) {
        let mut q = self.query.clone();
        if let Some(index) = self.history_index() {
            q.offset += index / PAGE * PAGE;
        }
        (q, self.revision.as_ref().map(|c| c.id.clone()))
    }
    pub(super) fn remember_query(&mut self) {
        if self.workspace.previous.len() >= 32 {
            self.workspace.previous.remove(0);
        }
        self.workspace.previous.push(self.snapshot());
        self.workspace.next.clear();
        self.workspace.restore = None;
    }
    fn navigate(&mut self, forward: bool, cx: &mut Context<Self>) {
        let target = if forward {
            self.workspace.next.pop()
        } else {
            self.workspace.previous.pop()
        };
        if let Some((q, id)) = target {
            let current = self.snapshot();
            if forward {
                self.workspace.previous.push(current)
            } else {
                self.workspace.next.push(current)
            }
            self.workspace.restore = id;
            self.query = q;
            self.history.base = None;
            self.history.search.set(&self.query.grep);
            self.reset_log(self.query.offset, cx);
        }
    }
    pub(super) fn load_settings(&mut self) -> Result<()> {
        let file = self.repo().trusted()?.dir.join("zgit-view-v1.json");
        if !file.try_exists()? && !file.is_symlink() {
            return Ok(());
        }
        let handle = crate::platform::filesystem::open(&file)?;
        let meta = handle.metadata()?;
        ensure!(meta.is_file() && meta.len() <= 512 * 1024, msg!(invalid_path));
        let v: serde_json::Value = serde_json::from_reader(handle.take(512 * 1024))?;
        ensure!(v.is_object(), msg!(invalid_path));
        self.workspace.tree = v["tree"].as_bool().unwrap_or(false);
        if let Some(stars) = v["stars"].as_array() {
            self.workspace.favorites = stars.iter().filter_map(|a| a.as_str().map(str::to_owned)).collect();
        }
        self.workspace.lists = changelists::Changelists::load(&v)?;
        Ok(())
    }
    pub(super) fn save_settings(&self, lists: &changelists::Changelists) -> Result<()> {
        ensure!(!self.workspace.settings_blocked, msg!(settings_invalid));
        let repo = self.repo();
        let dir = &repo.trusted()?.dir;
        let bytes = serde_json::to_vec(
            &json!({"tree":self.workspace.tree,"groups":lists.groups,"stars":self.workspace.favorites,"lists":lists.names,"active":lists.active}),
        )?;
        ensure!(bytes.len() <= 512 * 1024, msg!(output_too_large));
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&bytes)?;
        file.persist(dir.join("zgit-view-v1.json"))?;
        Ok(())
    }
    pub(super) fn persist(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.save_settings(&self.workspace.lists) {
            self.status(format!("{e:#}"), true, cx)
        }
    }
    pub(super) fn load_branches(&mut self, cx: &mut Context<Self>) {
        if !self.trusted() || self.workspace.loading {
            return;
        }
        self.workspace.loading = true;
        let g = self.workspace.generation;
        self.job(
            cx,
            |r| memory::read(|| r.branches()),
            move |s, result, cx| {
                if s.workspace.generation != g {
                    return;
                }
                s.workspace.loading = false;
                match result {
                    Ok(v) => {
                        s.workspace.branches = v;
                        s.workspace.update_visible()
                    }
                    Err(e) => s.status(format!("{e:#}"), true, cx),
                }
            },
        );
    }
    fn branch_menu(&mut self, i: usize, cx: &mut Context<Self>) {
        let b = &self.workspace.branches[i];
        let mut labels = vec![
            msg!(branch_view).into(),
            msg!(branch_compare).into(),
            if self.workspace.favorites.contains(&b.reference) {
                msg!(branch_unstar)
            } else {
                msg!(branch_star)
            }
            .into(),
            if b.current {
                ""
            } else if b.remote {
                msg!(branch_track)
            } else {
                msg!(switch)
            }
            .into(),
        ];
        let extra = self.branch_actions(b);
        labels.push(String::new());
        labels.extend(extra.iter().map(|(_, name)| name.to_string()));
        let reference = b.reference.clone();
        let tip = b.tip.clone();
        let name = b.name.clone();
        let head = self.state.head.clone();
        let branch = self.state.branch.clone();
        self.dialog(
            cx,
            move || panel::choices(&labels),
            move |s, choice, cx| {
                let Some(i) = s.workspace.branches.iter().position(|b| b.reference == reference && b.tip == tip) else {
                    return;
                };
                match choice {
                    0 => s.tool(Tool::Branch(i, false), cx),
                    1 => {
                        if head.len() != 40 {
                            s.status(msg!(cannot_verify_head), true, cx);
                            return;
                        }
                        s.go_to(
                            Query {
                                grep: tip,
                                ..Default::default()
                            },
                            cx,
                        );
                        s.history.base = Some(head);
                    }
                    2 => s.tool(Tool::Star(i), cx),
                    3 => {
                        let desc = format!(msg!(branch_switch), branch, name);
                        s.dialog(
                            cx,
                            move || panel::confirm(msg!(switch), &desc, msg!(switch)).then_some(()),
                            move |s, _, cx| s.write(cx, true, move |r| r.switch_branch(&reference, &tip, &head, &branch)),
                        );
                    }
                    n if n >= 5 => {
                        if let Some(&(action, title)) = extra.get(n - 5) {
                            s.branch_action(i, action, title, cx)
                        }
                    }
                    _ => {}
                }
            },
        );
    }
    pub(super) fn go_to(&mut self, q: Query, cx: &mut Context<Self>) {
        self.remember_query();
        self.clear();
        self.mode = Mode::History;
        self.workspace.blame = None;
        self.workspace.open = false;
        self.history.tools = false;
        self.history.base = None;
        self.query = q;
        self.history.search.set(&self.query.grep);
        self.reset_log(0, cx);
    }
    pub(super) fn file_menu(&mut self, cx: &mut Context<Self>) {
        let Some((f, rev)) = self.selected_source() else { return };
        let key = f.path.clone();
        let mut options = Vec::new();
        if self.in_commit() {
            options.push((msg!(group).to_string(), Act::Group));
            options.push((msg!(stash_file).into(), Act::Action(Action::StashFile)));
        } else if f.kind != "D" {
            options.push((msg!(restore_version).into(), Act::Action(Action::RestoreFile)));
        }
        if f.kind != "?" && !(self.in_commit() && f.kind == "A") {
            options.push((msg!(file_log).into(), Act::Tool(Tool::FileLog)));
            if f.kind != "D" || self.in_commit() {
                options.push((msg!(file_blame).into(), Act::Tool(Tool::Blame)))
            }
        }
        let (labels, actions): (Vec<_>, Vec<_>) = options.into_iter().unzip();
        self.dialog(
            cx,
            move || panel::choices(&labels),
            move |s, i, cx| {
                if s.selected_source().is_some_and(|(f, r)| f.path == key && r == rev) {
                    s.act(actions[i], cx)
                }
            },
        )
    }
    pub(super) fn selected_source(&self) -> Option<(&File, String)> {
        match self.mode {
            Mode::History => Some((
                self.history.details.files.get(self.history.selected_file)?,
                self.revision.as_ref()?.id.clone(),
            )),
            Mode::Revision => Some((self.file.as_ref()?, self.revision.as_ref()?.id.clone())),
            Mode::Index | Mode::Work => Some((self.file.as_ref()?, "HEAD".into())),
            _ => None,
        }
    }
    pub(super) fn tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if self.busy || !self.trusted() && !matches!(tool, Tool::Fold | Tool::Expand(_) | Tool::Ignore) {
            return;
        }
        match tool {
            Tool::Travel(f) => self.navigate(f, cx),
            Tool::Branches => {
                self.workspace.open = !self.workspace.open;
                self.history.tools = false;
                if self.workspace.open {
                    self.load_branches(cx)
                }
            }
            Tool::FindBranch => {
                let initial = self.workspace.filter.clone();
                self.dialog(
                    cx,
                    move || panel::input(msg!(branch_find), msg!(branch_filter), &initial, true, msg!(log_find)),
                    |s, v, _| {
                        s.workspace.filter = v.trim().to_string();
                        s.workspace.update_visible()
                    },
                )
            }
            Tool::Star(i) => {
                let name = &self.workspace.branches[i].reference;
                if !self.workspace.favorites.remove(name) {
                    self.workspace.favorites.insert(name.clone());
                }
                self.workspace.update_visible();
                self.persist(cx);
            }
            Tool::Menu(i) => self.branch_menu(i, cx),
            Tool::Branch(i, add) => {
                let mut q = self.query.clone();
                let name = self.workspace.branches[i].reference.clone();
                if !add || q.branch.is_empty() {
                    q.branch = name;
                    q.extra_branches.clear()
                } else if q.branch == name {
                    q.branch = if q.extra_branches.is_empty() {
                        String::new()
                    } else {
                        q.extra_branches.remove(0)
                    };
                } else if q.extra_branches.contains(&name) {
                    q.extra_branches.retain(|n| n != &name)
                } else if q.extra_branches.len() < 31 {
                    q.extra_branches.push(name)
                }
                q.head_only = false;
                q.follow = false;
                if q.grep.len() >= 7 && q.grep.bytes().all(|b| b.is_ascii_hexdigit()) {
                    q.grep.clear()
                }
                self.go_to(q, cx);
                self.workspace.open = add;
            }
            Tool::FileLog | Tool::Blame => {
                let Some((file, revision)) = self.selected_source() else { return };
                let path = file.path.clone();
                if matches!(tool, Tool::FileLog) {
                    let Some(text) = path.to_str() else {
                        self.status(msg!(invalid_path), true, cx);
                        return;
                    };
                    self.go_to(
                        Query {
                            path: text.into(),
                            follow: true,
                            branch: if revision == "HEAD" { String::new() } else { revision },
                            ..Default::default()
                        },
                        cx,
                    );
                } else {
                    self.workspace.blame_title = format!(
                        "{}    {}",
                        label(&path),
                        format_args!(msg!(blame_at), revision.chars().take(8).collect::<String>())
                    );
                    self.workspace.open = false;
                    self.workspace.blame = None;
                    self.detail_gen += 1;
                    let g = self.detail_gen;
                    self.reading = true;
                    self.job(
                        cx,
                        move |r| memory::read(|| r.blame(&revision, &path)),
                        move |s, result, cx| {
                            if g != s.detail_gen {
                                return;
                            }
                            s.reading = false;
                            match result {
                                Ok(data) => s.workspace.blame = Some(data),
                                Err(e) => s.status(format!("{e:#}"), true, cx),
                            }
                        },
                    )
                }
            }
            Tool::Origin(i) => {
                let id = self.workspace.blame.as_ref().unwrap().commits[i].id.clone();
                self.go_to(
                    Query {
                        grep: id,
                        ..Default::default()
                    },
                    cx,
                )
            }
            Tool::CloseBlame => self.workspace.blame = None,
            Tool::Fold | Tool::Expand(_) => {
                if let Tool::Expand(i) = tool {
                    self.review.projection.expanded.insert(i);
                } else {
                    self.review.fold = !self.review.fold;
                    self.review.projection.expanded.clear();
                }
                self.project();
                if matches!(tool, Tool::Fold) {
                    self.seek(0)
                }
            }
            Tool::Ignore => {
                self.review.ignore = !self.review.ignore;
                if let Some(i) = self.list(self.mode).iter().position(|f| Some(f) == self.file.as_ref()) {
                    self.select(i, cx);
                }
            }
            Tool::Tree => {
                self.workspace.tree = !self.workspace.tree;
                self.sort_groups();
                self.persist(cx)
            }
            Tool::Folder(i) => self.toggle_folder(i),
            Tool::SearchOptions => {
                let choices = vec![
                    if self.query.regex {
                        msg!(history_literal)
                    } else {
                        msg!(history_regex)
                    }
                    .into(),
                    format!("{}{}", if self.query.match_case { "✓ " } else { "" }, msg!(history_match)),
                ];
                self.dialog(
                    cx,
                    move || panel::choices(&choices),
                    |s, i, cx| {
                        s.remember_query();
                        if i == 0 {
                            s.query.regex = !s.query.regex
                        } else {
                            s.query.match_case = !s.query.match_case
                        }
                        s.query.grep = s.history.search.value();
                        s.reset_log(0, cx);
                    },
                )
            }
        }
        cx.notify()
    }
    pub(super) fn project(&mut self) {
        self.review.projection.build(&self.patch, self.review.split, self.review.fold);
    }
}
