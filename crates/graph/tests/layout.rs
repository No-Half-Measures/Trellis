use graph::{EdgeKind, Layout, layout};

fn cols(l: &Layout) -> Vec<u16> {
    (0..l.len()).map(|r| l.node(r).col).collect()
}

#[test]
fn linear_history_is_one_lane() {
    let l = layout(&[vec![1], vec![2], vec![]]);
    assert_eq!(cols(&l), [0, 0, 0]);
    assert_eq!(l.max_cols(), 1);
    assert!(l.passes(0, 3).iter().all(Vec::is_empty));
}

#[test]
fn merge_and_branch() {
    // 0: merge(1, 2); 1 -> 3; 2 -> 3; 3: root
    let l = layout(&[vec![1, 2], vec![3], vec![3], vec![]]);
    assert_eq!(cols(&l), [0, 0, 1, 0]);
    // Row 1 sees the side lane passing through column 1.
    assert_eq!(
        l.passes(1, 2)[0].iter().map(|p| p.col).collect::<Vec<_>>(),
        [1]
    );
    // Row 3 has two incoming edges converging.
    let ins: Vec<_> = l
        .edges(3)
        .iter()
        .filter(|e| e.kind == EdgeKind::In)
        .map(|e| e.col)
        .collect();
    assert_eq!(ins, [0, 1]);
}

#[test]
fn two_tips_share_history() {
    // 0 and 1 are both tips with parent 2.
    let l = layout(&[vec![2], vec![2], vec![]]);
    assert_eq!(cols(&l), [0, 1, 0]);
    assert_eq!(l.max_cols(), 2);
}

#[test]
fn ignores_missing_and_backward_parents() {
    let l = layout(&[vec![5, 0], vec![]]);
    assert_eq!(cols(&l), [0, 0]);
    assert!(l.edges(0).is_empty());
}

/// Random DAGs: every lane that leaves a row must arrive at a later row in the
/// same column, either as a pass or an incoming edge, and replayed passes
/// must match from any start row.
#[test]
fn random_dags_are_continuous() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut rand = move |m: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % m as u64) as u32
    };
    for _ in 0..50 {
        let n = 300 + rand(700) as usize;
        let parents: Vec<Vec<u32>> = (0..n as u32)
            .map(|i| {
                let left = n as u32 - i - 1;
                let k = if left == 0 {
                    0
                } else {
                    [1, 1, 1, 2, 0][rand(5) as usize].min(left)
                };
                (0..k).map(|_| i + 1 + rand(left.min(30))).collect()
            })
            .collect();
        let l = layout(&parents);
        let all = l.passes(0, n);
        for row in 0..n - 1 {
            for e in l.edges(row).iter().filter(|e| e.kind == EdgeKind::Out) {
                let next = row + 1;
                let continues = all[next].iter().any(|p| p.col == e.col)
                    || l.edges(next)
                        .iter()
                        .any(|i| i.kind == EdgeKind::In && i.col == e.col);
                assert!(continues, "lane {} from row {row} breaks", e.col);
            }
            // No pass may share a column with this row's node.
            assert!(all[row].iter().all(|p| p.col != l.node(row).col));
        }
        let start = rand(n as u32) as usize;
        assert_eq!(l.passes(start, n), all[start..]);
    }
}
