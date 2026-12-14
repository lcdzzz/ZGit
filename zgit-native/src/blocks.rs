use std::ffi::{CStr, c_char};

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct Block {
    pub(crate) start: usize,
    pub(crate) left: usize,
    pub(crate) left_end: usize,
    pub(crate) right: usize,
    pub(crate) right_end: usize,
    pub(crate) end: usize,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Selection {
    pub(crate) block: Block,
    pub(crate) index: usize,
    pub(crate) count: usize,
    pub(crate) invalid: usize,
}

// Both native editors use UTF-16 offsets even when Git stores the file as UTF-8.
fn parse(value: &str, width: usize) -> Option<Vec<Block>> {
    let mut offset = 0;
    let mut blocks = Vec::new();
    let mut open = None;
    for line in value.split_inclusive('\n') {
        let start = offset;
        offset += line.encode_utf16().count();
        let line = line.trim_end_matches(['\n', '\r']).as_bytes();
        let Some(&sign @ (b'<' | b'|' | b'=' | b'>')) = line.first() else {
            continue;
        };
        let n = line.iter().take_while(|&&b| b == sign).count();
        if n != width || (n < line.len() && (sign == b'=' || !line[n].is_ascii_whitespace())) {
            continue;
        }
        match (sign, open.as_mut()) {
            (b'<', None) => {
                open = Some(Block {
                    start,
                    left: offset,
                    ..Default::default()
                })
            }
            (b'|', Some(b)) if b.left_end == 0 && b.right == 0 => b.left_end = start,
            (b'=', Some(b)) if b.right == 0 => {
                if b.left_end == 0 {
                    b.left_end = start;
                }
                b.right = offset;
            }
            (b'>', Some(b)) if b.right != 0 => {
                b.right_end = start;
                b.end = offset;
                blocks.push(*b);
                open = None;
            }
            _ => return None,
        }
    }
    open.is_none().then_some(blocks)
}

pub(crate) fn resolved(value: &str, width: usize) -> bool {
    parse(value, width).is_some_and(|blocks| blocks.is_empty())
}

pub(crate) fn selection(value: &str, width: usize, cursor: usize, step: i32) -> Selection {
    let Some(blocks) = parse(value, width) else {
        return Selection {
            invalid: 1,
            ..Default::default()
        };
    };
    let count = blocks.len();
    if count == 0 {
        return Selection::default();
    }
    let current = blocks.partition_point(|b| b.end <= cursor);
    let index = match step {
        -1 => (current + count - 1) % count,
        1 => (current + 1) % count,
        _ => current % count,
    };
    Selection {
        block: blocks[index],
        index: index + 1,
        count,
        invalid: 0,
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn zgit_block(value: *const c_char, width: usize, cursor: usize, step: i32) -> Selection {
    if !value.is_null() {
        // The native editor keeps its UTF-8 string alive for this call.
        if let Ok(s) = unsafe { CStr::from_ptr(value) }.to_str()
            && crate::diff::text(s.as_bytes()).is_ok()
        {
            return selection(s, width, cursor, step);
        }
    }
    Selection {
        invalid: 1,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff3_skips_the_base_and_preserves_both_line_endings() {
        let text = "🦊\r\n<<<<<<< HEAD\r\n本地\r\n||||||| base\r\ncommon\r\n=======\r\ntopic\r\n>>>>>>> branch\r\nafter";
        let s = selection(text, 7, 0, 0);
        assert_eq!((s.index, s.count), (1, 1));
        let b = s.block;
        let units = text.encode_utf16().collect::<Vec<_>>();
        let read = |range| String::from_utf16(&units[range]).unwrap();
        assert_eq!(read(0..b.start), "🦊\r\n");
        assert_eq!(read(b.left..b.left_end), "本地\r\n");
        assert_eq!(read(b.right..b.right_end), "topic\r\n");
        assert_eq!(read(b.end..units.len()), "after");
    }

    #[test]
    fn empty_sides_and_navigation_wrap() {
        let text = "<<< A\n===\nright\n>>> B\ncontext\n<<< A\nleft\n===\n>>> B";
        let first = selection(text, 3, 0, 0);
        let next = selection(text, 3, first.block.start, 1);
        assert_eq!((first.index, next.index, next.count), (1, 2, 2));
        assert_eq!(first.block.left, first.block.left_end);
        assert_eq!(next.block.right, next.block.right_end);
        assert_eq!(selection(text, 3, 0, -1).block, next.block);
        assert_eq!(selection(text, 3, next.block.start, 1).block, first.block);
        assert_eq!(selection(text, 3, first.block.end, 0).block, next.block);
    }

    #[test]
    fn incomplete_or_nested_markers_block_saving() {
        for text in [
            "<<<<<<< HEAD\n",
            "||||||| base\n",
            "=======\n",
            ">>>>>>> B",
            "<<<<<<< A\n<<<<<<< B\n=======\n>>>>>>> C",
        ] {
            assert_eq!(selection(text, 7, 0, 0).invalid, 1);
            assert!(!resolved(text, 7));
        }
        assert!(resolved("a == b\n// =======\n", 7));
    }
}
