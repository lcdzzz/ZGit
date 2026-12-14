use super::*;
use std::path::Path;

#[derive(Clone, Default)]
pub(super) struct Changelists {
    pub names: BTreeSet<String>,
    pub active: Option<String>,
    pub groups: HashMap<PathBuf, String>,
    pub staged: usize,
    pub work: usize,
}

fn valid(name: &str) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= 80
        && !name.chars().any(char::is_control)
        && ![msg!(changelist_default), msg!(all_changes)]
            .iter()
            .any(|s| s.eq_ignore_ascii_case(name))
}

impl Changelists {
    pub(super) fn load(v: &serde_json::Value) -> Result<Self> {
        let mut lists = Self::default();
        if let Some(names) = v["lists"].as_array() {
            for name in names {
                let Some(name) = name.as_str().filter(|n| valid(n)) else {
                    anyhow::bail!(msg!(settings_invalid))
                };
                lists.names.insert(name.into());
            }
        }
        if let Some(groups) = v["groups"].as_object() {
            for (path, name) in groups {
                if let Some(name) = name.as_str().filter(|n| !n.is_empty()) {
                    let name = if valid(name) {
                        name.to_owned()
                    } else {
                        ensure!(v["lists"].is_null(), msg!(settings_invalid));
                        format!("⟡ {}", name.chars().filter(|c| !c.is_control()).take(78).collect::<String>())
                    };
                    lists.names.insert(name.clone());
                    lists.groups.insert(path.into(), name);
                }
            }
        }
        if let Some(name) = v["active"].as_str() {
            ensure!(name.is_empty() || lists.names.contains(name), msg!(settings_invalid));
            lists.active = Some(name.into());
        }
        Ok(lists)
    }

    pub(super) fn group(&self, path: &Path) -> &str {
        self.groups.get(path).map_or("", String::as_str)
    }

    pub(super) fn title(&self) -> &str {
        match self.active.as_deref() {
            None => msg!(all_changes),
            Some("") => msg!(changelist_default),
            Some(name) => name,
        }
    }

    pub(super) fn sort(&mut self, state: &mut State, tree: bool) {
        let sort = |files: &mut [File]| {
            if self.groups.is_empty() {
                if tree {
                    files.sort_unstable_by(|a, b| (a.kind == "?", &a.path).cmp(&(b.kind == "?", &b.path)));
                } else {
                    files.sort_by_key(|f| f.kind == "?");
                }
                return if self.active.as_deref().is_none_or(str::is_empty) {
                    files.len()
                } else {
                    0
                };
            }
            let hidden = |f: &File| self.active.as_deref().is_some_and(|n| self.group(&f.path) != n);
            files.sort_by(|a, b| {
                let key = |f: &File| (hidden(f), f.kind == "?", self.group(&f.path));
                key(a).cmp(&key(b)).then_with(|| a.path.cmp(&b.path))
            });
            files.partition_point(|f| !hidden(f))
        };
        (self.staged, self.work) = (sort(&mut state.staged), sort(&mut state.work));
    }

    fn replace(&mut self, old: &str, new: &str) {
        self.names.remove(old);
        self.groups.retain(|_, g| {
            if g == old {
                if new.is_empty() {
                    return false;
                }
                *g = new.to_owned();
            }
            true
        });
    }
}

enum Choice {
    Switch(Option<String>),
    New,
    Rename,
    Remove,
}

impl View {
    pub(super) fn scope(&self, mode: Mode) -> Option<BTreeSet<PathBuf>> {
        self.workspace.lists.active.as_ref()?;
        Some(self.list(mode).iter().map(|f| f.path.clone()).collect())
    }

    pub(super) fn choose_list(&self, moving: bool, cx: &mut Context<Self>) {
        if !self.in_commit() || !self.trusted() {
            return;
        }
        let file = if moving {
            let Some(file) = self.file.as_ref() else { return };
            Some(file.path.clone())
        } else {
            None
        };
        let lists = &self.workspace.lists;
        let mut entries = Vec::new();
        let mut counts = HashMap::<_, usize>::new();
        let paths = self
            .state
            .staged
            .iter()
            .chain(&self.state.work)
            .map(|f| &f.path)
            .collect::<BTreeSet<_>>();
        for path in &paths {
            *counts.entry(lists.group(path)).or_default() += 1;
        }
        if !moving {
            entries.push((format!("{}  ·  {}", msg!(all_changes), paths.len()), Choice::Switch(None)));
        }
        for name in std::iter::once("").chain(lists.names.iter().map(String::as_str)) {
            if file.as_ref().is_some_and(|p| lists.group(p) == name) {
                continue;
            }
            let title = if name.is_empty() { msg!(changelist_default) } else { name };
            let count = counts.get(name).copied().unwrap_or_default();
            entries.push((format!("{title}  ·  {count}"), Choice::Switch(Some(name.into()))));
        }
        entries.push((msg!(new_list).into(), Choice::New));
        if !moving && lists.active.as_ref().is_some_and(|n| !n.is_empty()) {
            entries.push((msg!(rename_list).into(), Choice::Rename));
            entries.push((msg!(remove_list).into(), Choice::Remove));
        }
        let current = lists.active.clone().unwrap_or_default();
        let (labels, actions): (Vec<_>, Vec<_>) = entries.into_iter().unzip();
        self.dialog(
            cx,
            move || {
                let action = &actions[panel::choices(&labels)?];
                let rename = matches!(action, Choice::Rename | Choice::Remove);
                let target = match action {
                    Choice::Switch(name) => name.clone(),
                    Choice::Remove => {
                        panel::confirm(msg!(remove_list), &format!(msg!(remove_list_hint), current), msg!(remove_list)).then_some(())?;
                        Some(String::new())
                    }
                    Choice::New | Choice::Rename => {
                        let title = if rename { msg!(rename_list) } else { msg!(new_list) };
                        let name = panel::input(title, msg!(changelist_hint), if rename { &current } else { "" }, true, msg!(apply))?;
                        Some(name.trim().to_owned())
                    }
                };
                Some((target, rename, matches!(action, Choice::Rename | Choice::New)))
            },
            move |s, (target, rename, creating), cx| {
                let name = target.as_deref().unwrap_or_default();
                if creating && (!valid(name) || s.workspace.lists.names.contains(name)) {
                    s.status(msg!(invalid_list), true, cx);
                    return;
                }
                if file.as_ref().is_some_and(|p| p.to_str().is_none()) {
                    s.status(msg!(invalid_path), true, cx);
                    return;
                }
                let mut lists = s.workspace.lists.clone();
                if rename && let Some(old) = lists.active.clone() {
                    lists.replace(&old, name);
                }
                if creating {
                    lists.names.insert(name.into());
                }
                if let Some(path) = &file {
                    if name.is_empty() {
                        lists.groups.remove(path);
                    } else {
                        lists.groups.insert(path.clone(), name.into());
                    }
                }
                lists.active = target.clone();
                if let Err(error) = s.save_settings(&lists) {
                    s.status(format!("{error:#}"), true, cx);
                    return;
                }
                s.remember_draft();
                let root = s.repo().root;
                if rename
                    && let Some(old) = s.workspace.lists.active.clone()
                    && let Some(text) = s.review.drafts.remove(&(root.clone(), Some(old)))
                    && creating
                {
                    s.review.drafts.insert((root.clone(), target.clone()), text);
                }
                s.workspace.lists = lists;
                s.workspace.folded.clear();
                s.review.reset(Some(&root), target);
                s.sort_groups();
                s.review.file_scroll.scroll_to_item(0, ScrollStrategy::Top);
                s.clear();
                s.review.show_after = file.map(|p| (s.mode, p));
                s.review_after_scan(true, cx);
            },
        );
    }
}

#[cfg(test)]
mod tests;
