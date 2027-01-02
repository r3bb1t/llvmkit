#![forbid(unsafe_code)]
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
mod implementation {
    use super::*;
    pub(super) struct BlockDominance<B> {
        pub reachable: HashSet<B>,
        dominators: Parents<B>,
    }
    include!("rpo.rs");
    fn explore(g: &[Vec<usize>], drop: Option<usize>) -> HashSet<usize> {
        let mut todo = vec![0];
        let mut seen = HashSet::new();
        while let Some(x) = todo.pop() {
            if Some(x) != drop && seen.insert(x) {
                todo.extend(g[x].iter().copied())
            }
        }
        seen
    }
    pub(super) fn check() {
        let mut state = 235601u32;
        let mut next = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            state
        };
        let mut pairs = 0;
        for _ in 0..800 {
            let n = 1 + next() as usize % 43;
            let mut adj = vec![Vec::<usize>::new(); n];
            let mut pred = adj.clone();
            for (i, s) in adj.iter_mut().enumerate() {
                for _ in 0..next() % 7 {
                    let j = next() as usize % n;
                    s.push(j);
                    pred[j].push(i);
                }
            }
            let ids: Vec<_> = (0..n).collect();
            let dt = compute_block_dominance(&ids, |b| &adj[b], |b| &pred[b]);
            let live = explore(&adj, None);
            assert_eq!(live, dt.reachable);
            for a in 0..n {
                let unavailable = explore(&adj, Some(a));
                for b in 0..n {
                    let expected = a == b || live.contains(&a) && !unavailable.contains(&b);
                    assert_eq!(expected, block_dominates(&live, &dt.dominators, a, b));
                    pairs += 1;
                }
            }
            for (&b, node) in &dt.dominators {
                let mut count = 0;
                let mut q = Some(b);
                while let Some(x) = q {
                    count += 1;
                    assert!(count <= n);
                    q = dt.dominators[&x].parent
                }
                assert_eq!(count, node.depth);
            }
        }
        println!("800 graphs, {pairs} ordered pairs against vertex removal, depths checked");
    }
}
fn main() {
    implementation::check()
}
