//! Constrained CFG fixture. Explicit incoming values and single-occurrence call targets.
use super::*;
use llvmkit_ir::FunctionSignature;
use std::collections::BTreeSet;
#[derive(Clone, Copy)]
pub struct Start;
#[derive(Clone, Copy)]
pub enum Arm {
    Left,
    Right,
}
impl Arm {
    fn name(self) -> &'static str {
        match self {
            Arm::Left => "left",
            Arm::Right => "right",
        }
    }
}
#[derive(Clone, Copy)]
pub struct Join;
pub(super) enum Suffix {
    Cond(Raw, Arm, Arm),
    Cases(Raw, Arm, Vec<(i64, Arm)>),
    ToJoin(Raw),
    Tail(Raw, Raw, Raw),
}
impl Suffix {
    pub(super) fn render(&self, out: &mut String) {
        match self {
            Self::Cond(c, y, n) => out.push_str(&format!(
                "  br i1 {c}, label %{}, label %{}\n",
                y.name(),
                n.name()
            )),
            Self::Cases(v, default, cases) => {
                out.push_str(&format!("  switch i64 {v}, label %{} [\n", default.name()));
                for (key, arm) in cases {
                    out.push_str(&format!("    i64 {key}, label %{}\n", arm.name()));
                }
                out.push_str("  ]\n");
            }
            Self::ToJoin(_) => out.push_str("  br label %join\n"),
            Self::Tail(x, y, c) => out.push_str(&format!(
                "  %tail = musttail call i64 @next(i64 {x}, i64 {y}, i1 {c})\n  ret i64 %tail\n"
            )),
        }
    }
}
#[derive(Default)]
pub struct FunctionStorage {
    start: Body,
    left: Body,
    right: Body,
    join: Body,
}
pub struct Flow<'s, 'm> {
    s: &'s mut FunctionStorage,
    origin: Exact<&'m ()>,
}
#[derive(Clone, Copy)]
pub struct Label<'m, R> {
    role: R,
    origin: Exact<&'m ()>,
    body: fn(&mut FunctionStorage, R) -> Option<&mut Body>,
}
pub struct Closed<'a, 'm, R> {
    body: &'a mut Body,
    role: Label<'m, R>,
}
impl<'m, R: Copy> Closed<'_, 'm, R> {
    pub fn label(&self) -> Label<'m, R> {
        self.role
    }
}
#[derive(Clone, Copy)]
pub struct Callee<'m, S: FunctionSignature>(Exact<(&'m (), S)>);
pub type Binary = fn(i64, i64) -> i64;
pub type Same = fn(i64, i64, bool) -> i64;
pub struct Function<'a>(&'a FunctionStorage);
#[derive(Debug, PartialEq)]
pub struct DuplicateCase(pub i64);

impl FunctionStorage {
    pub fn open<'m>(&mut self, _: Guard<'m>) -> Flow<'_, 'm> {
        self.left.prefix = "l";
        self.right.prefix = "r";
        self.join.prefix = "j";
        Flow {
            s: self,
            origin: PhantomData,
        }
    }
    pub fn scope<T>(&mut self, f: impl for<'m> FnOnce(Flow<'_, 'm>) -> T) -> T {
        make_guard!(id);
        f(self.open(id))
    }
    fn incoming(&self) -> impl Iterator<Item = (Raw, Arm)> {
        [(&self.left, Arm::Left), (&self.right, Arm::Right)]
            .into_iter()
            .filter_map(|(b, a)| match b.end {
                Some(End::Flow(Suffix::ToJoin(x))) => Some((x, a)),
                _ => None,
            })
    }
    /// Observe the owner at an arbitrary point. No mutation and no repair.
    pub fn completed(&self) -> Option<Function<'_>> {
        self.start.end.as_ref()?;
        self.left.end.as_ref()?;
        self.right.end.as_ref()?;
        if self.incoming().next().is_some() {
            self.join.end.as_ref()?;
        }
        Some(Function(self))
    }
}
impl Function<'_> {
    pub fn ir(&self) -> String {
        let mut out = String::from(
            "declare i64 @binary(i64, i64)\ndeclare i64 @next(i64, i64, i1)\ndefine i64 @run(i64 %x, i64 %y, i1 %cond) {\nentry:\n",
        );
        self.0.start.render(&mut out, result_name::<Declaration>());
        out.push_str("left:\n");
        self.0.left.render(&mut out, result_name::<Declaration>());
        out.push_str("right:\n");
        self.0.right.render(&mut out, result_name::<Declaration>());
        let list = self
            .0
            .incoming()
            .map(|(v, a)| format!("[ {v}, %{} ]", a.name()))
            .collect::<Vec<_>>();
        if !list.is_empty() {
            out.push_str(&format!("join:\n  %input = phi i64 {}\n", list.join(", ")));
            self.0.join.render(&mut out, result_name::<Declaration>());
        }
        out.push_str("}\n");
        out
    }
}
impl<'m> Flow<'_, 'm> {
    pub fn entry(&self) -> Label<'m, Start> {
        Label {
            role: Start,
            origin: PhantomData,
            body: |s, _| Some(&mut s.start),
        }
    }
    pub fn arm(&self, role: Arm) -> Label<'m, Arm> {
        Label {
            role,
            origin: PhantomData,
            body: |s, a| {
                Some(match a {
                    Arm::Left => &mut s.left,
                    Arm::Right => &mut s.right,
                })
            },
        }
    }
    pub fn join(&self) -> Label<'m, Join> {
        Label {
            role: Join,
            origin: PhantomData,
            body: |s, _| {
                let active = s.incoming().next().is_some();
                if active { Some(&mut s.join) } else { None }
            },
        }
    }
    pub fn binary(&self) -> Callee<'m, Binary> {
        Callee(PhantomData)
    }
    pub fn next_function(&self) -> Callee<'m, Same> {
        Callee(PhantomData)
    }
    pub fn block<'v, R: Copy>(
        &mut self,
        label: Label<'m, R>,
        _: Guard<'v>,
    ) -> Option<Block<'v, Closed<'_, 'm, R>>> {
        let body = (label.body)(self.s, label.role)?;
        if body.end.is_some() {
            return None;
        }
        Some(Block {
            destination: Closed { body, role: label },
            access: |c| c.body,
            origin: PhantomData,
        })
    }
    pub fn with_block<R: Copy, T>(
        &mut self,
        label: Label<'m, R>,
        f: impl for<'v> FnOnce(Block<'v, Closed<'_, 'm, R>>) -> T,
    ) -> Option<T> {
        make_guard!(visit);
        self.block(label, visit).map(f)
    }
}
impl<'v, 'a, 'm, R> Block<'v, Closed<'a, 'm, R>> {
    fn terminate(mut self, exit: Suffix) -> Closed<'a, 'm, R> {
        self.body().end = Some(End::Flow(exit));
        self.destination
    }
    pub fn call(&mut self, _: Callee<'m, Binary>, (x, y): (Int<'v>, Int<'v>)) -> Int<'v> {
        self.instruction(format!("call i64 @binary(i64 {}, i64 {})", x.raw, y.raw))
    }
    pub fn musttail_ret(
        self,
        _: Callee<'m, Same>,
        (x, y, c): (Int<'v>, Int<'v>, Int<'v, bool>),
    ) -> Closed<'a, 'm, R> {
        self.terminate(Suffix::Tail(x.raw, y.raw, c.raw))
    }
}
impl<'v, 'a, 'm> Block<'v, Closed<'a, 'm, Start>> {
    pub fn cond_br(
        self,
        c: Int<'v, bool>,
        yes: Label<'m, Arm>,
        no: Label<'m, Arm>,
    ) -> Closed<'a, 'm, Start> {
        self.terminate(Suffix::Cond(c.raw, yes.role, no.role))
    }
    pub fn switch(
        self,
        v: Int<'v>,
        default: Label<'m, Arm>,
        cases: impl IntoIterator<Item = (i64, Label<'m, Arm>)>,
    ) -> Result<Closed<'a, 'm, Start>, (Self, DuplicateCase)> {
        let mut seen = BTreeSet::new();
        let mut table = Vec::new();
        for (key, arm) in cases {
            if !seen.insert(key) {
                return Err((self, DuplicateCase(key)));
            }
            table.push((key, arm.role));
        }
        Ok(self.terminate(Suffix::Cases(v.raw, default.role, table)))
    }
}
impl<'v, 'a, 'm> Block<'v, Closed<'a, 'm, Arm>> {
    pub fn br(self, _: Label<'m, Join>, value: Int<'v>) -> Closed<'a, 'm, Arm> {
        self.terminate(Suffix::ToJoin(value.raw))
    }
}
impl<'v, 'a, 'm> Block<'v, Closed<'a, 'm, Join>> {
    pub fn parameter(&self) -> Int<'v> {
        Value::from_raw(Raw::Incoming)
    }
}
