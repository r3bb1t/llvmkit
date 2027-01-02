// Private replacement for set construction, for both live and projected CFGs.
// RPO intersection after Cooper, Harvey and Kennedy, "A Simple, Fast Dominance Algorithm".
#[derive(Clone, Debug)]
struct RangeNode<B> {
    parent: Option<B>,
    depth: usize,
    open: usize,
    end: usize,
}
type Parents<B> = HashMap<B, RangeNode<B>>;
pub(super) fn compute_block_dominance<'graph, B: Copy + Eq + Hash + 'graph>(
    blocks: &[B],
    successors: impl Fn(B) -> &'graph [B],
    predecessors: impl Fn(B) -> &'graph [B],
) -> BlockDominance<B> {
    let mut reachable = HashSet::with_capacity(blocks.len());
    let mut dominators = Parents::with_capacity(blocks.len());
    let Some(&entry) = blocks.first() else {
        return BlockDominance {
            reachable,
            dominators,
        };
    };
    let mut order = Vec::with_capacity(blocks.len());
    let mut dfs = vec![(entry, successors(entry).iter())];
    reachable.insert(entry);
    while let Some((_, edges)) = dfs.last_mut() {
        if let Some(&v) = edges.next() {
            if reachable.insert(v) {
                dfs.push((v, successors(v).iter()))
            }
        } else if let Some((v, _)) = dfs.pop() {
            order.push(v)
        }
    }
    order.reverse();
    let rank: HashMap<_, _> = order
        .iter()
        .copied()
        .enumerate()
        .map(|(i, b)| (b, i))
        .collect();
    // Each parent is an earlier RPO node or the root itself. Fresh nodes
    // are omitted as predecessor candidates until they have an idom.
    let mut idom = vec![None; order.len()];
    idom[0] = Some(0usize);
    loop {
        let mut changed = false;
        for (i, &v) in order.iter().enumerate().skip(1) {
            let next = predecessors(v)
                .iter()
                .filter_map(|b| rank.get(b).copied())
                .filter(|&p| idom[p].is_some())
                .reduce(|mut x, mut y| {
                    while x != y {
                        if x > y {
                            if let Some(z) = idom[x] {
                                x = z
                            }
                        } else if let Some(z) = idom[y] {
                            y = z
                        }
                    }
                    x
                });
            if next != idom[i] {
                changed = true;
                idom[i] = next;
            }
        }
        if !changed {
            break;
        }
    }
    // Linked siblings avoid one allocation per block. The DFS clock advances
    // once per visit. Its upper bound is the number of reachable nodes.
    let mut first = vec![None; order.len()];
    let mut sibling = vec![None; order.len()];
    for (i, &p) in idom.iter().enumerate().skip(1) {
        if let Some(p) = p {
            sibling[i] = first[p].replace(i)
        }
    }
    let mut stack = vec![(0usize, 1usize, false)];
    while let Some((i, d, leaving)) = stack.pop() {
        let v = order[i];
        if leaving {
            let end = dominators.len();
            if let Some(node) = dominators.get_mut(&v) {
                node.end = end
            }
        } else {
            let parent = idom[i].filter(|&p| p != i).map(|p| order[p]);
            let open = dominators.len();
            dominators.insert(
                v,
                RangeNode {
                    parent,
                    depth: d,
                    open,
                    end: open,
                },
            );
            stack.push((i, d, true));
            let mut child = first[i];
            while let Some(j) = child {
                stack.push((j, d + 1, false));
                child = sibling[j];
            }
        }
    }
    BlockDominance {
        reachable,
        dominators,
    }
}
fn block_dominates<B: Copy + Eq + Hash>(
    reachable: &HashSet<B>,
    nodes: &Parents<B>,
    a: B,
    b: B,
) -> bool {
    if a == b {
        return true;
    }
    if !reachable.contains(&b) {
        return reachable.contains(&a);
    }
    matches!((nodes.get(&a),nodes.get(&b)),(Some(x),Some(y)) if x.open<=y.open && y.open<x.end)
}
