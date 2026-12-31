use super::*;
use std::collections::BTreeMap;

pub struct AddInst<'a, 'f>(&'a Add<'f>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan<'f> {
    from: Int<'f>,
    to: Int<'f>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Edit {
    Applied,
    Retired,
    Changed,
}

impl<'f> AddInst<'_, 'f> {
    pub fn operands(&self) -> (Int<'f>, Int<'f>) {
        (self.0.lhs, self.0.rhs)
    }
    pub fn result(&self) -> Int<'f> {
        self.0.out
    }
    pub fn remove_zero(&self) -> Option<Plan<'f>> {
        let (x, y) = self.operands();
        (y.0 == Atom::Literal(0)).then_some(Plan {
            from: self.result(),
            to: x,
        })
    }
}

impl<'f> Edge<'f> {
    pub(super) fn rewrite(&mut self, plan: Plan<'f>) {
        if let Edge::Send(_, v) = self
            && *v == plan.from
        {
            *v = plan.to;
        }
    }
}

impl<'f> Graph<'f> {
    pub(super) fn add(&self, id: Int<'f>) -> Option<AddInst<'_, 'f>> {
        self.0.iter().find_map(|r| match r {
            Record::Add(_, a) if a.out == id => Some(AddInst(a)),
            _ => None,
        })
    }

    fn rewrite(&mut self, plan: Plan<'f>) {
        let replace = |v: &mut Int<'f>| {
            if *v == plan.from {
                *v = plan.to;
            }
        };
        for r in &mut self.0 {
            match r {
                Record::Add(_, a) if a.out == plan.from => *r = Record::Retired,
                Record::Add(_, a) => {
                    replace(&mut a.lhs);
                    replace(&mut a.rhs);
                }
                Record::Positive(_, _, v) | Record::Term(_, End::Ret(v)) => replace(v),
                Record::Memory(_, op) => op.rewrite(replace),
                Record::Term(_, End::Br(a)) => a.rewrite(plan),
                Record::Term(_, End::Cond(_, a, b)) => {
                    a.rewrite(plan);
                    b.rewrite(plan);
                }
                Record::Block(..) | Record::Seal(_) | Record::Retired => {}
            }
        }
    }
}

impl<'f> Module<'f> {
    pub fn observe(&self, id: Int<'f>) -> Option<AddInst<'_, 'f>> {
        self.0.add(id)
    }

    pub fn adds(&self) -> impl Iterator<Item = AddInst<'_, 'f>> {
        self.0.0.iter().filter_map(|r| match r {
            Record::Add(_, a) => Some(AddInst(a)),
            _ => None,
        })
    }

    pub fn inspect<R>(&self, run: impl for<'a> FnOnce(&'a Self) -> R) -> R {
        run(self)
    }

    // Recheck the exact match, including its replacement. An earlier
    // rewrite can leave the instruction alive with different operands.
    pub fn apply(&mut self, plan: Plan<'f>) -> Result<Edit, String> {
        let Some(current) = self.observe(plan.from) else {
            return Ok(Edit::Retired);
        };
        if current.remove_zero() != Some(plan) {
            return Ok(Edit::Changed);
        }
        let mut candidate = Graph(self.0.0.clone());
        candidate.rewrite(plan);
        candidate.check()?;
        self.0 = candidate;
        Ok(Edit::Applied)
    }

    // Interpret the same ledger independently of the textual IR printer.
    // The test programs are acyclic. A larger trace can exceed this budget.
    pub fn evaluate(&self, arg: i64) -> Option<i64> {
        fn int(values: &BTreeMap<usize, i64>, id: Int<'_>, arg: i64) -> Option<i64> {
            match id.0 {
                Atom::Argument => Some(arg),
                Atom::Literal(v) => Some(v),
                Atom::Local(n) => values.get(&n).copied(),
            }
        }
        let mut values = BTreeMap::new();
        let mut flags = BTreeMap::new();
        let mut memory = memory::Machine::default();
        let mut at = Label(0, PhantomData);
        let mut input = None;
        for _ in 0..=self.0.0.len() {
            let mut jump = None;
            for r in &self.0.0 {
                match *r {
                    Record::Block(s, Some(Id(Atom::Local(n), _))) if s == at => {
                        values.insert(n, input.take()?);
                    }
                    Record::Add(s, a) if s == at => {
                        let Atom::Local(n) = a.out.0 else { return None };
                        let x = int(&values, a.lhs, arg)?;
                        let y = int(&values, a.rhs, arg)?;
                        values.insert(n, x.wrapping_add(y));
                    }
                    Record::Positive(s, Id(Atom::Local(n), _), v) if s == at => {
                        flags.insert(n, int(&values, v, arg)? > 0);
                    }
                    Record::Memory(s, op) if s == at => memory.step(op, &mut values, arg)?,
                    Record::Term(s, e) if s == at => {
                        jump = Some(match e {
                            End::Ret(v) => return int(&values, v, arg),
                            End::Br(edge) => edge,
                            End::Cond(Id(Atom::Local(n), _), a, b) => {
                                if *flags.get(&n)? {
                                    a.edge()
                                } else {
                                    b.edge()
                                }
                            }
                            End::Cond(..) => return None,
                        });
                        break;
                    }
                    _ => {}
                }
            }
            match jump? {
                Edge::Fresh(s) => at = s,
                Edge::Send(s, v) => {
                    input = Some(int(&values, v, arg)?);
                    at = s;
                }
            }
        }
        None
    }
}
