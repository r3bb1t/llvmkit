//! These consumers are outside the model library.
#![forbid(unsafe_code)]
mod frontend;
mod pass;
mod records;
mod translator;
use composition::{Id, Start, Value, Writer, make_guard};
use translator::{Instruction, Translator};

// The same ordinary helper runs inside either style of visit.
// In the probe, only literal pairs fold at construction. Leave x + 0
// for the pass so that its use-replacement behavior is observable.
fn add<'f, P>(w: &mut Writer<'_, 'f, P>, x: Value<'f, i64, P>, n: i64) -> Value<'f, i64, P> {
    let literal = w.constant(n);
    w.int_add(x, literal)
}

fn finish<'f>(
    draft: composition::Draft<'f>,
    saved: Id<'f, i64>,
    expected: fn(i64) -> i64,
) -> Result<pass::Report, String> {
    let module = draft.finish().map_err(|(_, e)| e)?;
    pass::run(module, saved, expected)
}

fn main() -> Result<(), String> {
    make_guard!(key);
    let ordinary = frontend::compile(Start::new(key), false)?;
    let scoped = Start::scope(|s| frontend::compile(s, true))?;
    assert_eq!(ordinary, scoped);
    records::exercise()?;

    // Independent jobs can be moved and interleaved. The instruction
    // borrow and the result of a step have no link to the next loan.
    let mut first = Translator::new();
    let mut second = Translator::new();
    let input = Instruction::Add(0, 1);
    let info = first.step(&input)?;
    assert_eq!(info, second.step(&input)?);
    let mut moved = vec![first, second];
    let mut reports = Vec::new();
    while let Some(mut job) = moved.pop() {
        let mut events = vec![info];
        while let Some(pc) = job.next() {
            let insn = translator::decode(pc).ok_or("missing input")?;
            events.push(job.step(&insn)?);
        }
        assert!(
            events
                .iter()
                .any(|e| matches!(e, translator::Event::Branch(..)))
        );
        reports.push(job.finish()?);
    }
    assert_eq!(reports.first(), reports.last());
    let incremental = reports.first().ok_or("missing job report")?;
    println!("frontend (ordinary = scoped)\n{}", ordinary.before);
    println!(
        "translator before\n{}translator after\n{}",
        incremental.before, incremental.after
    );
    println!(
        "checked {} inputs per build, {} frontend and {} translator rewrites",
        ordinary.cases, ordinary.edits, incremental.edits
    );
    Ok(())
}
