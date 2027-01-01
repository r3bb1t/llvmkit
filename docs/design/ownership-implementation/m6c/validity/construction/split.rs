//! A fixed diamond. Typestate carries actual returned blocks. No guard per arm.
//! The direct and scoped paths share the same writer and terminal transitions.
#![forbid(unsafe_code)]
use std::marker::PhantomData;
type Exact<'f, A> = PhantomData<fn(&'f (), A) -> (&'f (), A)>;
struct Left;
struct Right;
struct Open<'f, A> {
    ops: Vec<i64>,
    exact: Exact<'f, A>,
}
struct Ended<'f, A> {
    ops: Vec<i64>,
    exact: Exact<'f, A>,
}
struct Module<'f> {
    left: Ended<'f, Left>,
    right: Ended<'f, Right>,
}
struct Fork<'f> {
    left: Open<'f, Left>,
    right: Open<'f, Right>,
}
impl<'f> Fork<'f> {
    fn start() -> Self {
        Self {
            left: Open {
                ops: Vec::new(),
                exact: PhantomData,
            },
            right: Open {
                ops: Vec::new(),
                exact: PhantomData,
            },
        }
    }
    fn scoped(
        self,
        yes: impl FnOnce(Open<'f, Left>) -> Ended<'f, Left>,
        no: impl FnOnce(Open<'f, Right>) -> Ended<'f, Right>,
    ) -> Module<'f> {
        Module {
            left: yes(self.left),
            right: no(self.right),
        }
    }
}
impl<'f, A> Open<'f, A> {
    fn add(&mut self, c: i64) {
        if c != 0 {
            self.ops.push(c)
        }
    }
    fn ret(self) -> Ended<'f, A> {
        Ended {
            ops: self.ops,
            exact: self.exact,
        }
    }
}
fn render<A>(arm: Ended<'_, A>, name: &str) {
    println!("{name}:");
    let mut current = "%x".to_string();
    for (i, imm) in arm.ops.into_iter().enumerate() {
        let next = format!("%{name}{i}");
        println!("  {next} = add i64 {current}, {imm}");
        current = next;
    }
    println!("  ret i64 {current}");
}
impl Module<'_> {
    fn emit(self, case: &str) {
        println!(
            "; case {case}\ndefine i64 @two(i1 %c, i64 %x) {{\nentry:\n  br i1 %c, label %yes, label %no"
        );
        render(self.left, "yes");
        render(self.right, "no");
        println!("}}");
    }
}
fn open<R>(use_both: impl for<'f> FnOnce(Fork<'f>) -> R) -> R {
    use_both(Fork::start())
}
fn manual(mut pair: Fork<'_>) -> Module<'_> {
    let (a, b) = (&mut pair.left, &mut pair.right);
    a.add(10);
    b.add(-10);
    a.add(2);
    b.add(-2);
    let no = pair.right.ret();
    let yes = pair.left.ret();
    #[cfg(reversed)]
    return Module {
        left: no,
        right: yes,
    };
    #[cfg(not(reversed))]
    Module {
        left: yes,
        right: no,
    }
}
fn main() {
    open(|f| manual(f).emit("direct"));
    open(|f| {
        f.scoped(
            |mut a| {
                a.add(10);
                a.add(2);
                a.ret()
            },
            |mut b| {
                b.add(-10);
                b.add(-2);
                b.ret()
            },
        )
        .emit("scoped")
    });
    #[cfg(unreturned)]
    open(|f| f.scoped(|a| std::mem::forget(a), |b| b.ret()).emit("bad"));
    #[cfg(swapped)]
    open(|mut a| open(|mut b| std::mem::swap(&mut a.left, &mut b.left)));
    #[cfg(cross)]
    open(|a| {
        open(|b| {
            Module {
                left: a.left.ret(),
                right: b.right.ret(),
            }
            .emit("bad")
        })
    });
    open(|mut a| {
        open(|mut b| {
            a.left.add(7);
            std::mem::swap(&mut a.left.ops, &mut b.left.ops);
            assert_eq!(b.left.ops, [7]);
        })
    });
}
