//! Nonrecursive postorder traversal from `llvm/ADT/SCCIterator.h`.

use std::collections::{HashMap, hash_map::Entry};
use std::hash::Hash;

enum Visit {
    Active(usize),
    Complete,
}

struct Frame<N, I> {
    node: N,
    children: I,
    number: usize,
    minimum: usize,
}

pub(crate) struct SccIterator<N, I, F> {
    children: F,
    visits: HashMap<N, Visit>,
    frames: Vec<Frame<N, I>>,
    active: Vec<N>,
}

impl<N: Copy + Eq + Hash, I: Iterator<Item = N>, F: Fn(N) -> I> SccIterator<N, I, F> {
    pub(crate) fn new(entry: N, children: F) -> Self {
        Self {
            visits: HashMap::from([(entry, Visit::Active(0))]),
            frames: vec![Frame {
                node: entry,
                children: children(entry),
                number: 0,
                minimum: 0,
            }],
            active: vec![entry],
            children,
        }
    }
}

impl<N: Copy + Eq + Hash, I: Iterator<Item = N>, F: Fn(N) -> I> Iterator for SccIterator<N, I, F> {
    type Item = Vec<N>;

    fn next(&mut self) -> Option<Self::Item> {
        // DFSVisitChildren: continue DFS on a fresh child and narrow the
        // minimum on an active child. A completed child cannot lower it.
        while let Some(frame) = self.frames.last_mut() {
            if let Some(child) = frame.children.next() {
                let number = self.visits.len();
                match self.visits.entry(child) {
                    Entry::Vacant(entry) => {
                        entry.insert(Visit::Active(number));
                        self.active.push(child);
                        self.frames.push(Frame {
                            node: child,
                            children: (self.children)(child),
                            number,
                            minimum: number,
                        });
                    }
                    Entry::Occupied(entry) => {
                        if let Visit::Active(number) = entry.get() {
                            frame.minimum = frame.minimum.min(*number);
                        }
                    }
                }
                continue;
            }

            // GetNextSCC: propagate the minimum before checking whether the
            // finished frame is the first member visited in its component.
            let frame = self.frames.pop()?;
            if let Some(parent) = self.frames.last_mut() {
                parent.minimum = parent.minimum.min(frame.minimum);
            }
            if frame.minimum != frame.number {
                continue;
            }
            let mut members = Vec::new();
            while let Some(node) = self.active.pop() {
                self.visits.insert(node, Visit::Complete);
                members.push(node);
                if node == frame.node {
                    break;
                }
            }
            return Some(members);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::SccIterator;

    /// Port of `llvm/unittests/ADT/SCCIteratorTest.cpp::AllSmallGraphs`.
    #[test]
    fn all_small_graphs() {
        const NODES: usize = 4;
        for descriptor in 0..(1 << (NODES * (NODES - 1))) {
            let mut adjacency = [0usize; NODES];
            let mut remaining = descriptor;
            for (source, edges) in adjacency.iter_mut().enumerate() {
                for target in 0..NODES {
                    if source == target || remaining & 1 == 1 {
                        *edges |= 1 << target;
                    }
                    if source != target {
                        remaining >>= 1;
                    }
                }
            }
            let children = |source: usize| {
                (0..NODES).filter(move |&target| adjacency[source] & (1 << target) != 0)
            };
            let reachable = |root| {
                let mut seen = 0;
                let mut pending = vec![root];
                while let Some(node) = pending.pop() {
                    let bit = 1 << node;
                    if seen & bit == 0 {
                        seen |= bit;
                        pending.extend(children(node));
                    }
                }
                seen
            };

            let mut seen = 0;
            for component in SccIterator::new(0, children) {
                let members = component
                    .iter()
                    .fold(0, |members, &node| members | (1 << node));
                assert_ne!(members, 0, "{descriptor:#x}");
                for &node in &component {
                    assert_eq!(members & !reachable(node), 0, "{descriptor:#x}");
                }
                let reachable_from_component = reachable(component[0]);
                let reachable_outside = reachable_from_component & !members;
                for node in 0..NODES {
                    if reachable_outside & (1 << node) != 0 {
                        assert_eq!(reachable(node) & members, 0, "{descriptor:#x}");
                    }
                }
                assert_eq!(seen & members, 0, "{descriptor:#x}");
                seen |= members;
                assert_eq!(reachable_from_component & !seen, 0, "{descriptor:#x}");
            }
            assert_eq!(seen, reachable(0), "{descriptor:#x}");
        }
    }
}
