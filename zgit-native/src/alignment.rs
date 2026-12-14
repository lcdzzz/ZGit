use crate::diff::Row;
use std::ops::Range;

#[derive(Default, Debug)]
pub(crate) struct Alignment {
    pub pairs: Vec<Pair>,
    pub hunks: Vec<(usize, usize)>,
    pub added: usize,
    pub removed: usize,
    pub columns: usize,
    pub endings: bool,
}
#[derive(Default, Debug)]
pub(crate) struct Pair {
    pub left: Option<usize>,
    pub right: Option<usize>,
    pub old_line: usize,
    pub new_line: usize,
    pub left_mark: Range<usize>,
    pub right_mark: Range<usize>,
}

fn changed_span(a: &str, b: &str) -> (Range<usize>, Range<usize>) {
    let start = a
        .chars()
        .zip(b.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let tail = a[start..]
        .chars()
        .rev()
        .zip(b[start..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    (start..a.len() - tail, start..b.len() - tail)
}
impl Alignment {
    pub(crate) fn new(rows: &[Row]) -> Self {
        let mut layout = Self::default();
        for row in rows {
            let line = row.content.trim_end_matches(['\n', '\r']);
            let columns = unicode_width::UnicodeWidthStr::width(line) + line.matches('\t').count() * 8;
            layout.columns = layout.columns.max(columns);
        }
        let (mut old, mut new, mut i) = (0, 0, 0);
        while i < rows.len() {
            let h = rows[i].hunk;
            if h == 0 {
                old += 1;
                new += 1;
                layout.pairs.push(Pair {
                    left: Some(i),
                    right: Some(i),
                    old_line: old,
                    new_line: new,
                    ..Default::default()
                });
                i += 1;
                continue;
            }
            layout.hunks.push((i, layout.pairs.len()));
            let start = i;
            while i < rows.len() && rows[i].hunk == h && rows[i].sign == '-' {
                i += 1
            }
            let middle = i;
            while i < rows.len() && rows[i].hunk == h {
                i += 1
            }
            layout.removed += middle - start;
            layout.added += i - middle;
            for k in 0..(middle - start).max(i - middle) {
                let left = (start + k < middle).then_some(start + k);
                let right = (middle + k < i).then_some(middle + k);
                old += usize::from(left.is_some());
                new += usize::from(right.is_some());
                let (left_mark, right_mark) = match (left, right) {
                    (Some(a), Some(b)) => {
                        let ending = |s: &str| s.len() - s.trim_end_matches(['\r', '\n']).len();
                        layout.endings |= ending(&rows[a].content) != ending(&rows[b].content);
                        changed_span(
                            rows[a].content.trim_end_matches(['\n', '\r']),
                            rows[b].content.trim_end_matches(['\n', '\r']),
                        )
                    }
                    _ => Default::default(),
                };
                layout.pairs.push(Pair {
                    left,
                    right,
                    old_line: old,
                    new_line: new,
                    left_mark,
                    right_mark,
                })
            }
        }
        layout
    }
}

#[derive(Default)]
pub(crate) struct Projection {
    pub rows: Vec<(usize, usize)>,
    pub expanded: std::collections::BTreeSet<usize>,
}
impl Projection {
    pub(crate) fn build(&mut self, patch: &crate::diff::Patch, split: bool, fold: bool) {
        self.rows.clear();
        let count = if split { patch.layout.pairs.len() } else { patch.rows.len() };
        let unchanged = |i: usize| {
            if split {
                let p = &patch.layout.pairs[i];
                p.left == p.right
            } else {
                patch.rows[i].hunk == 0
            }
        };
        let mut i = 0;
        while i < count {
            if !fold || !unchanged(i) {
                self.rows.push((i, 0));
                i += 1;
                continue;
            }
            let start = i;
            while i < count && unchanged(i) {
                i += 1
            }
            if i - start <= 8 || self.expanded.contains(&(start + 3)) {
                self.rows.extend((start..i).map(|r| (r, 0)));
            } else {
                self.rows.extend((start..start + 3).map(|r| (r, 0)));
                self.rows.push((start + 3, i - start - 6));
                self.rows.extend((i - 3..i).map(|r| (r, 0)));
            }
        }
    }
    pub(crate) fn position(&self, line: usize) -> usize {
        self.rows.partition_point(|&(start, _)| start <= line).saturating_sub(1)
    }
}
