//! Isolated model of one binary operation. The driver deliberately unwinds.
#![forbid(unsafe_code)]
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

mod model {
    #[derive(Debug, Copy, Clone, PartialEq, Eq)]
    pub enum Error {
        Capacity,
        Exhausted,
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Graph {
        instructions: Vec<Add>,
        occurrences: Vec<(usize, usize, u32)>,
        revision: u8,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Add {
        name: String,
        operands: [u32; 2],
    }

    // Only owned, library-controlled data and an exclusive reference.
    struct Ready<'a> {
        graph: &'a mut Graph,
        next: u8,
        add: Add,
    }

    impl Graph {
        fn prepare(
            &mut self,
            operands: [u32; 2],
            name: impl AsRef<str>,
        ) -> Result<Ready<'_>, Error> {
            let mut owned = String::new();
            let text = name.as_ref();
            owned.try_reserve(text.len()).map_err(|_| Error::Capacity)?;
            owned.push_str(text);
            // A downstream destructor can unwind even after AsRef has succeeded.
            drop(name);
            let next = self.revision.checked_add(1).ok_or(Error::Exhausted)?;
            self.instructions
                .try_reserve(1)
                .map_err(|_| Error::Capacity)?;
            self.occurrences
                .try_reserve(operands.len())
                .map_err(|_| Error::Capacity)?;
            Ok(Ready {
                graph: self,
                next,
                add: Add {
                    name: owned,
                    operands,
                },
            })
        }

        pub fn add(&mut self, operands: [u32; 2], name: impl AsRef<str>) -> Result<usize, Error> {
            Ok(self.prepare(operands, name)?.commit())
        }

        pub fn count(&self) -> usize {
            self.instructions.len()
        }

        pub fn uses(&self) -> &[(usize, usize, u32)] {
            &self.occurrences
        }
    }

    impl Ready<'_> {
        fn commit(self) -> usize {
            let index = self.graph.instructions.len();
            for (role, value) in self.add.operands.into_iter().enumerate() {
                self.graph.occurrences.push((index, role, value));
            }
            self.graph.instructions.push(self.add);
            self.graph.revision = self.next;
            index
        }
    }

    // Driver-only controls have private access to exercise the boundary.
    pub fn abandon(g: &mut Graph) {
        std::mem::forget(g.prepare([7, 7], "").unwrap());
    }

    pub fn weak(g: &mut Graph, name: impl AsRef<str>) {
        g.occurrences.push((g.instructions.len(), 0, 7));
        drop(name);
    }
}

enum Name {
    FailRead,
    FailDrop,
}
impl AsRef<str> for Name {
    fn as_ref(&self) -> &str {
        match self {
            Self::FailRead => resume_unwind(Box::new("consumer conversion")),
            Self::FailDrop => "name",
        }
    }
}
impl Drop for Name {
    fn drop(&mut self) {
        if matches!(self, Self::FailDrop) {
            resume_unwind(Box::new("consumer destructor"));
        }
    }
}

fn expect_unwind<T>(result: std::thread::Result<T>, expected: &'static str) {
    let Err(payload) = result else {
        panic!("driver expected an unwind");
    };
    assert_eq!(payload.downcast_ref::<&str>(), Some(&expected));
}

fn main() {
    let mut g = model::Graph::default();
    let mut weak = g.clone();
    expect_unwind(
        catch_unwind(AssertUnwindSafe(|| model::weak(&mut weak, Name::FailDrop))),
        "consumer destructor",
    );
    assert_eq!(weak.count(), 0);
    assert_eq!(weak.uses().len(), 1);
    let first = g.add([7, 7], "first").unwrap();
    assert_eq!(g.uses(), &[(first, 0, 7), (first, 1, 7)]);
    let before = g.clone();
    for (name, reason) in [
        (Name::FailRead, "consumer conversion"),
        (Name::FailDrop, "consumer destructor"),
    ] {
        expect_unwind(
            catch_unwind(AssertUnwindSafe(|| g.add([1, 2], name))),
            reason,
        );
        assert_eq!(g, before);
    }
    model::abandon(&mut g);
    assert_eq!(g, before);
    let after = catch_unwind(AssertUnwindSafe(|| {
        let id = g.add([3, 4], "next").unwrap();
        assert_eq!(id, 1);
        resume_unwind(Box::new("consumer after publication"));
    }));
    expect_unwind(after, "consumer after publication");
    assert_eq!(g.count(), 2);
    assert_eq!(g.uses().len(), 4);
    for _ in 2..u8::MAX {
        g.add([1, 1], "").unwrap();
    }
    let full = g.clone();
    assert_eq!(g.add([1, 1], ""), Err(model::Error::Exhausted));
    assert_eq!(g, full);
    println!(
        "PASS partial-write control, two precommit unwinds, abandon, postcommit unwind and exhaustion"
    );
}
