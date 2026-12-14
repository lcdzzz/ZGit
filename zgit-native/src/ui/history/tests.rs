use super::{CACHE, Commit, Load, LogCache, PAGE, Query};

fn page(start: usize, count: usize) -> Vec<Commit> {
    (start..start + count)
        .map(|i| Commit {
            id: i.to_string(),
            parents: vec![(i + 1).to_string()],
            ..Default::default()
        })
        .collect()
}

#[test]
fn scrolling_uses_three_pages_and_keeps_a_long_branch() {
    let mut cache = LogCache::default();
    let mut log = vec![];
    let mut q = Query::default();
    let mut more = false;
    let mut first = page(0, PAGE);
    first[0].parents.insert(0, "20000".into());
    cache.merge(&mut more, &mut log, &mut q, Load::Refresh, first, false);
    for i in 1..=10 {
        let shift = cache.merge(&mut more, &mut log, &mut q, Load::Older, page(i * PAGE, PAGE), false);
        assert_eq!(shift, if i < 3 { 0 } else { -(PAGE as isize) });
        assert!(log.len() <= CACHE);
        assert_eq!(log[0].id, q.offset.to_string());
        assert_eq!(log.last().unwrap().graph.lane, 1);
        assert!(more);
    }
    for _ in 0..7 {
        let start = q.offset - PAGE;
        let shift = cache.merge(&mut more, &mut log, &mut q, Load::Newer, page(start, PAGE), false);
        assert_eq!(shift, PAGE as isize);
        assert_eq!(log[0].graph.lane, 1);
        assert_eq!(log.len(), CACHE);
        assert_eq!(log[0].id, start.to_string());
    }
    let end = q.offset + CACHE;
    cache.merge(&mut more, &mut log, &mut q, Load::Older, page(end, 5), false);
    assert!(!more);
    assert_eq!(log.len(), 2 * PAGE + 5);
}

#[test]
fn shrinking_the_cache_keeps_offsets_and_graph_lanes() {
    let mut cache = LogCache::default();
    let mut log = vec![];
    let mut q = Query::default();
    let mut more = false;
    let mut first = page(0, PAGE);
    first[0].parents.insert(0, "20000".into());
    cache.merge(&mut more, &mut log, &mut q, Load::Refresh, first, false);
    for start in [PAGE, 2 * PAGE] {
        cache.merge(&mut more, &mut log, &mut q, Load::Older, page(start, PAGE), false);
    }
    let shift = cache.merge(&mut more, &mut log, &mut q, Load::Older, page(CACHE, PAGE), true);
    assert_eq!(shift, -2 * PAGE as isize);
    assert_eq!(q.offset, 2 * PAGE);
    assert_eq!(log.len(), 2 * PAGE);
    assert_eq!(log[0].id, q.offset.to_string());
    assert_eq!(log.last().unwrap().graph.lane, 1);
    for start in [PAGE, 0] {
        let mut newer = page(start, PAGE);
        if start == 0 {
            newer[0].parents.insert(0, "20000".into());
        }
        let shift = cache.merge(&mut more, &mut log, &mut q, Load::Newer, newer, true);
        assert_eq!(shift, PAGE as isize);
        assert_eq!(q.offset, start);
        assert_eq!(log[0].id, start.to_string());
        assert_eq!(log.len(), 2 * PAGE);
        assert_eq!(log.last().unwrap().graph.lane, 1);
        assert!(more);
    }
    cache.merge(&mut more, &mut log, &mut q, Load::Older, page(2 * PAGE, PAGE), false);
    assert_eq!(log.len(), CACHE);
    assert_eq!(q.offset, 0);
}
