use super::*;
use std::fmt::{self, Display, Formatter};

impl<T: Display> Display for Id<'_, T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Atom::Argument => f.write_str("%arg"),
            Atom::Literal(v) => v.fmt(f),
            Atom::Local(n) => write!(f, "%v{n}"),
        }
    }
}

impl Display for Edge<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let (Self::Fresh(label) | Self::Send(label, _)) = self;
        write!(f, "label %b{}", label.0)
    }
}

impl<'f> Graph<'f> {
    pub(super) fn inputs(&self, at: Label<'f>) -> impl Iterator<Item = (Label<'f>, Int<'f>)> {
        self.0
            .iter()
            .flat_map(move |record| {
                let from = |source, edge| match edge {
                    Edge::Send(target, v) if target == at => Some((source, v)),
                    _ => None,
                };
                match *record {
                    Record::Term(s, End::Br(a)) => [from(s, a), None],
                    Record::Term(s, End::Cond(_, a, b)) => [from(s, a.edge()), from(s, b.edge())],
                    _ => [None, None],
                }
            })
            .flatten()
    }

    pub(super) fn check(&self) -> Result<(), String> {
        for record in &self.0 {
            if let Record::Block(at, param) = record {
                if !self
                    .0
                    .iter()
                    .any(|r| matches!(r, Record::Term(s,_) if s==at))
                {
                    return Err(format!("unfinished body b{}", at.0));
                }
                if param.is_some() && !self.0.iter().any(|r| matches!(r, Record::Seal(s) if s==at))
                {
                    return Err(format!("open inputs b{}", at.0));
                }
            }
        }
        llvmkit_asmparser::parse_assembly(self.to_string(), |m, _| m.verify_borrowed())
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())
    }
}

// Render from the authoritative records. The toy graph favors a simple
// scan over auxiliary indices. Parameters are read from real source edges.
impl Display for Graph<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.memory_types(f)?;
        writeln!(f, "define i64 @example(i64 %arg) {{")?;
        for record in &self.0 {
            let Record::Block(at, param) = *record else {
                continue;
            };
            writeln!(f, "b{}:", at.0)?;
            if let Some(v) = param {
                write!(f, "  {v} = phi i64 ")?;
                for (i, (s, arg)) in self.inputs(at).enumerate() {
                    if i != 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "[ {arg}, %b{} ]", s.0)?;
                }
                writeln!(f)?;
            }
            for event in &self.0 {
                match *event {
                    Record::Add(s, a) if s == at => {
                        writeln!(f, "  {} = add i64 {}, {}", a.out, a.lhs, a.rhs)?
                    }
                    Record::Positive(s, c, x) if s == at => {
                        writeln!(f, "  {c} = icmp sgt i64 {x}, 0")?
                    }
                    Record::Memory(s, op) if s == at => writeln!(f, "  {op}")?,
                    Record::Term(s, e) if s == at => match e {
                        End::Ret(v) => writeln!(f, "  ret i64 {v}")?,
                        End::Br(a) => writeln!(f, "  br {a}")?,
                        End::Cond(c, a, b) => {
                            writeln!(f, "  br i1 {c}, {}, {}", a.edge(), b.edge())?
                        }
                    },
                    _ => {}
                }
            }
        }
        writeln!(f, "}}")
    }
}

impl Display for Module<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
