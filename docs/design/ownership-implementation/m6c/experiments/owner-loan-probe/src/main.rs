#![forbid(unsafe_code)]
use owner_loan_probe::*;
use std::collections::HashMap;

struct Job {
    graph: Graph,
    block: Block,
    saved: HashMap<u32, IntId<i64>>,
}

fn ordinary<'p, 's>(w: &mut Writer<'p, 's>, x: Int<'p, 's, i64>) -> Result<Int<'p, 's, i64>> {
    w.int_add(x, w.parameter())
}

fn start() -> Result<Job> {
    let mut graph = Graph::new()?;
    let mut block = graph.block()?;
    let mut other = graph.block()?;
    let saved = {
        make_guard!(key);
        let mut bound = graph.bind(key);
        let mut w = bound.writer(&mut block)?;
        let arg = w.parameter();
        let x = ordinary(&mut w, arg)?;
        let y = w.with_position(|here| ordinary(here, x))?;
        let id = w.int_add(x, y)?.id();
        let second = bound.writer(&mut other)?;
        assert!(matches!(second.admit(id), Err(Error::OtherBlock)));
        HashMap::from([(0, id)])
    };
    Ok(Job {
        graph,
        block,
        saved,
    })
}

fn main() -> Result<()> {
    let mut jobs = vec![start()?, start()?];
    let mut job = jobs.pop().ok_or(Error::Missing)?;
    let mut another = jobs.pop().ok_or(Error::Missing)?;
    let id = *job.saved.get(&0).ok_or(Error::Missing)?;
    let next = job.graph.with_writer(&mut job.block, |w| {
        let x = w.admit(id)?;
        Ok(ordinary(w, x)?.id())
    })?;
    assert_eq!(
        another.graph.with_writer(&mut job.block, |_| Ok(())),
        Err(Error::Foreign)
    );
    make_guard!(a);
    make_guard!(b);
    let mut first = job.graph.bind(a);
    let mut second = another.graph.bind(b);
    let mut left = first.writer(&mut job.block)?;
    let right = second.writer(&mut another.block)?;
    assert!(matches!(right.admit(next), Err(Error::Foreign)));
    let x = left.admit(next)?;
    let final_id = ordinary(&mut left, x)?.id();
    assert_ne!(id, final_id);
    println!("PASS owned state, reborrow, shared helper, foreign owner and sibling");
    Ok(())
}
