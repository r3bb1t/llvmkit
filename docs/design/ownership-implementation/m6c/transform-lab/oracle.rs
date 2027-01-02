//! Feature-gated independent assertion, rendering and measurement code. Never part of an editor.
use super::*;
use std::fmt::Write as _;
pub fn sizes() -> (usize, usize, usize, usize) {
    (
        size_of::<Row>(),
        align_of::<Row>(),
        size_of::<Body>(),
        size_of::<IntId>(),
    )
}
pub fn usage(m: &Module) -> (usize, usize, usize, usize, usize, usize) {
    let p = &m.pool;
    #[cfg(flat)]
    let capacity = p.rows.capacity();
    #[cfg(not(flat))]
    let capacity = p.pages.iter().map(|x| x.capacity()).sum();
    let scans = m
        .bodies
        .iter()
        .filter_map(|b| b.facts.as_ref().map(|q| q.scans))
        .sum();
    let heap = m
        .bodies
        .iter()
        .filter_map(|b| b.facts.as_ref().map(|q| q.cells.capacity()))
        .sum();
    let mut count = 0;
    let mut links = 0;
    for i in 1..p.len {
        let row = p.at(i as K);
        count += usize::from(matches!(row.op, Add | Sub | Ret | Cond | Call | Phi));
        if row.op != Free {
            links += row.op.arity()
        }
    }
    (p.len, capacity, count, links, scans, heap)
}
pub fn result(m: &Module) -> usize {
    let b = m.bodies.first().unwrap();
    let q = b.facts.as_ref().unwrap();
    assert!(q.valid);
    q.active
}
fn name(row: &Row, index: usize) -> String {
    match row.name {
        0 => format!("%{index}"),
        1 => "%seed".to_owned(),
        i if i % 2 == 0 => format!("%dust{}", (i - 2) / 2),
        i => format!("%v{}", (i - 3) / 2),
    }
}
pub fn emit(m: &Module) -> (String, usize) {
    m.clean().unwrap();
    let p = &m.pool;
    let mut s = String::new();
    if m.echo != 0 {
        s.push_str("declare i64 @echo(i64)\n\n")
    }
    let mut number = vec![0usize; p.len];
    let mut count = 0;
    for (i, b) in m.bodies.iter().enumerate() {
        writeln!(s, "define i64 @f{i}(i64 %x, i64 %y) {{\nentry:").unwrap();
        let mut next = 0;
        let mut k = b.first;
        while k != 0 {
            let r = p.at(k);
            number[k as usize] = next;
            let val = |a: K| -> String {
                if a == b.x {
                    "%x".to_owned()
                } else if a == b.y {
                    "%y".to_owned()
                } else {
                    let d = p.at(a);
                    if d.op == Const {
                        d.info.to_string()
                    } else {
                        name(d, number[a as usize])
                    }
                }
            };
            let [a, d] = r.input.map(|x| x.def);
            if !matches!(r.op, Cond | Ret) {
                write!(s, "  {} = ", name(r, next)).unwrap();
                if r.name == 0 {
                    next += 1
                }
            }
            match r.op {
                Add | Sub => writeln!(
                    s,
                    "{} i64 {}, {}",
                    if r.op == Add { "add" } else { "sub" },
                    val(a),
                    val(d)
                ),
                Ret => writeln!(s, "  ret i64 {}", val(a)),
                Cond => writeln!(s, "  br i1 true, label %join, label %join\n\njoin:"),
                Phi => writeln!(s, "phi i64 [ {}, %entry ], [ {}, %entry ]", val(a), val(d)),
                Call => writeln!(s, "call i64 @echo(i64 {}), !annotation !0", val(a)),
                _ => panic!("invalid instruction in oracle"),
            }
            .unwrap();
            count += 1;
            k = r.next;
        }
        s.push_str("}\n\n");
    }
    if m.echo != 0 {
        s.push_str("!0 = !{!\"step\"}\n")
    }
    (s, count)
}
