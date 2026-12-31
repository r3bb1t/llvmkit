//! A pass first collects exact results using read-only classified
//! observations, releases every borrow, and only then requests edits.
use composition::{AddInst, Edit, Id, Module, Plan};

#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    pub before: String,
    pub after: String,
    pub cases: usize,
    pub edits: usize,
}

fn inspect_add<'f>(add: AddInst<'_, 'f>) -> Option<Plan<'f>> {
    add.remove_zero()
}

fn candidates<'f>(m: &Module<'f>) -> Vec<Plan<'f>> {
    m.adds().filter_map(inspect_add).collect()
}

pub fn run<'f>(
    mut m: Module<'f>,
    saved: Id<'f, i64>,
    expected: fn(i64) -> i64,
) -> Result<Report, String> {
    let before = m.to_string();
    assert!(m.observe(saved).is_some());
    let mut plans = m.inspect(candidates);
    assert_eq!(plans, candidates(&m));
    let first = plans.first().copied().ok_or("expected an identity add")?;
    let inputs: Vec<_> = (-32..=32).chain([i64::MIN, i64::MAX]).collect();
    let check = |module: &Module<'f>| {
        for &arg in &inputs {
            assert_eq!(module.evaluate(arg), Some(expected(arg)), "input {arg}");
        }
    };
    check(&m);
    assert_eq!(m.apply(first)?, Edit::Applied);
    assert!(m.observe(saved).is_none());
    assert_eq!(m.apply(first)?, Edit::Retired);
    check(&m);
    let mut edits = 1;

    // The second add still exists. Replacing the first add changed
    // its left operand, so an old plan for it must be refused.
    let second = *plans.get(1).ok_or("missing dependent add")?;
    let unchanged = m.to_string();
    assert_eq!(m.apply(second)?, Edit::Changed);
    assert_eq!(m.to_string(), unchanged);
    plans = m.inspect(candidates);
    assert_eq!(plans.len(), 1);
    assert_ne!(plans.first(), Some(&second));
    while let Some(plan) = plans.pop() {
        assert_eq!(m.apply(plan)?, Edit::Applied);
        edits += 1;
        check(&m);
    }
    let after = m.to_string();
    assert_ne!(before, after);
    Ok(Report {
        before,
        after,
        cases: inputs.len(),
        edits,
    })
}
