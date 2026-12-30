//! Plain trace rendering in the consumer, independent of the graph model.
use graph::Event;
use std::collections::BTreeMap;

pub fn render(events: &[Event]) -> String {
    let mut blocks = BTreeMap::<usize, Vec<String>>::new();
    for (index, event) in events.iter().copied().enumerate() {
        let (at, line) = match event {
            Event::Entry | Event::Child { .. } => continue,
            Event::Add { at, lhs, rhs } => (at, format!("%v{index} = add i64 %v{lhs}, %v{rhs}")),
            Event::Greater { at, x, limit } => {
                (at, format!("%v{index} = icmp sgt i64 %v{x}, {limit}"))
            }
            Event::Branch {
                at,
                condition,
                yes,
                no,
            } => (
                at,
                format!("br i1 %v{condition}, label %b{yes}, label %b{no}"),
            ),
            Event::Return { at, value } => (at, format!("ret i64 %v{value}")),
        };
        blocks.entry(at).or_default().push(line);
    }
    let mut s = String::from("define i64 @trace(i64 %v0) {\n");
    for (at, lines) in blocks {
        s += &format!("b{at}:\n");
        for line in lines {
            s += &format!("  {line}\n");
        }
    }
    s += "}\n";
    s
}
