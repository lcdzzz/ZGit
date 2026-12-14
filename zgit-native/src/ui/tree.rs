use super::*;
use std::ops::Range;

pub(super) enum Item {
    Section(usize, usize),
    Folder(usize, String, PathBuf, usize, bool),
    File(Mode, usize, usize),
}
impl View {
    pub(super) fn rebuild_tree(&mut self) {
        let tracked = self.list(Mode::Work).partition_point(|f| f.kind != "?");
        let mut rows = Vec::new();
        for (section, mode, range) in [
            (0, Mode::Index, 0..self.list(Mode::Index).len()),
            (1, Mode::Work, 0..tracked),
            (2, Mode::Work, tracked..self.list(Mode::Work).len()),
        ] {
            if section > 0 && range.is_empty() {
                continue;
            }
            rows.push(Item::Section(section, range.len()));
            if self.workspace.tree && !range.is_empty() && range.len() <= 4096 {
                self.directory(section, mode, range, &mut rows)
            } else {
                rows.extend(range.map(|i| Item::File(mode, i, 0)))
            }
        }
        self.workspace.rows = rows;
    }

    fn directory(&self, section: usize, mode: Mode, range: Range<usize>, rows: &mut Vec<Item>) {
        let files = self.list(mode);
        let group = |i: usize| self.workspace.lists.group(&files[i].path);
        let grouped = self.workspace.lists.active.is_none() && range.clone().any(|i| !group(i).is_empty());
        let mut prior: Option<usize> = None;
        let mut visible = true;
        let mut depth = 0;
        for i in range {
            let file = &files[i];
            let parent = file.path.parent().unwrap_or(std::path::Path::new(""));
            let g = if grouped { group(i) } else { "" };
            let same = prior.is_some_and(|j| !grouped || group(j) == g);
            let prev = prior.and_then(|j| files[j].path.parent()).unwrap_or(std::path::Path::new(""));
            if !same || prev != parent {
                let mut hidden = false;
                depth = 0;
                if grouped {
                    let closed = self.workspace.folded.contains(&(section, g.into(), PathBuf::new()));
                    if !same {
                        rows.push(Item::Folder(section, g.into(), PathBuf::new(), 0, closed));
                    }
                    hidden = closed;
                    depth += 1;
                }
                if !hidden && !parent.as_os_str().is_empty() {
                    let mut path = PathBuf::new();
                    for component in parent.components().take(16) {
                        path.push(component);
                        let closed = self.workspace.folded.contains(&(section, g.into(), path.clone()));
                        if !same || !prev.starts_with(&path) {
                            rows.push(Item::Folder(section, g.into(), path.clone(), depth, closed));
                        }
                        if closed {
                            hidden = true;
                            break;
                        }
                        depth += 1;
                    }
                }
                visible = !hidden;
            }
            if visible {
                rows.push(Item::File(mode, i, depth));
            }
            prior = Some(i);
        }
    }
    pub(super) fn toggle_folder(&mut self, i: usize) {
        if let Some(Item::Folder(section, g, p, _, _)) = self.workspace.rows.get(i) {
            let key = (*section, g.clone(), p.clone());
            if !self.workspace.folded.remove(&key) {
                self.workspace.folded.insert(key);
            }
            self.rebuild_tree();
        }
    }
}
