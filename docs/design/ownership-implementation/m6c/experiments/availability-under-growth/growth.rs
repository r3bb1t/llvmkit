//! A finite graph experiment. No dependency on llvmkit or LLVM.
#![forbid(unsafe_code)]

const N: usize = 4;
const GRAPHS: usize = 1 << (N * (N - 1));
const BLOCKS: u16 = (1 << N) - 1;
const ENTRY: u16 = 1;
const FUTURE: u16 = 1 << N;
type Edges = [u16; N + 1];

fn decode(bits: usize) -> Edges {
    let mut edges = [0; N + 1];
    for (from, row) in edges.iter_mut().take(N).enumerate() {
        // No incoming edge to entry. Include self edges and cycles elsewhere.
        *row = ((bits >> (from * (N - 1))) as u16) << 1 & BLOCKS;
    }
    edges
}

fn possible_additions(sources: u16, targets: u16) -> usize {
    let mut mask = 0;
    for from in 0..N {
        if sources & (1 << from) != 0 {
            mask |= usize::from(targets >> 1) << (from * (N - 1));
        }
    }
    mask
}

fn augmented(mut edges: Edges, sources: u16, targets: u16) -> Edges {
    for (from, row) in edges.iter_mut().take(N).enumerate() {
        if sources & (1 << from) != 0 {
            *row |= FUTURE;
        }
    }
    edges[N] = targets;
    edges
}

// All nodes reachable from entry without executing the definition block.
fn avoiding(edges: Edges, def: u16) -> u16 {
    let mut seen = ENTRY & !def;
    loop {
        let before = seen;
        for (from, row) in edges.iter().enumerate() {
            if seen & (1 << from) != 0 {
                seen |= row & !def;
            }
        }
        if seen == before {
            return seen & BLOCKS;
        }
    }
}

// Independent stack traversal on a concrete graph, without a virtual node.
fn concrete(graph: usize, def: u16) -> u16 {
    let mut stack = vec![0];
    let mut visited = 0;
    while let Some(node) = stack.pop() {
        let bit = 1 << node;
        if bit & (visited | def) != 0 {
            continue;
        }
        visited |= bit;
        for dest in 1..N {
            if graph & (1 << (node * (N - 1) + dest - 1)) != 0 {
                stack.push(dest);
            }
        }
    }
    visited
}

fn main() {
    // entry -> D -> middle -> source. The source itself is sealed.
    // If entry can still add a case to middle, D is no longer guaranteed.
    let chain = [2, 4, 8, 0, 0];
    assert_eq!(avoiding(chain, 2) & 8, 0);
    assert_ne!(avoiding(augmented(chain, ENTRY, 4), 2) & 8, 0);
    // If only D can add the case, even open middle cannot bypass D.
    assert_eq!(avoiding(augmented(chain, 2, 4), 2) & 8, 0);

    let mut combinations: u64 = 0;
    let mut extensions: u64 = 0;
    for d in 0..N {
        let def = 1 << d;
        let concrete_graphs: Vec<_> = (0..GRAPHS).map(|g| concrete(g, def)).collect();
        for sources in 0..=BLOCKS {
            for targets in (0..=BLOCKS).step_by(2) {
                let allowed = possible_additions(sources, targets);
                for graph in 0..GRAPHS {
                    let predicted = avoiding(augmented(decode(graph), sources, targets), def);
                    let extra = allowed & !graph;
                    let mut subset = extra;
                    let mut observed = 0;
                    loop {
                        observed |= concrete_graphs[graph | subset];
                        extensions += 1;
                        if subset == 0 {
                            break;
                        }
                        subset = (subset - 1) & extra;
                    }
                    assert_eq!(predicted, observed, "{graph} {d} {sources} {targets}");
                    combinations += 1;
                }
            }
        }
    }
    println!("PASS {combinations} graph and authority combinations, {extensions} extensions");
}
