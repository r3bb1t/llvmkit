//! A factory, a long-lived job queue, short writer visits and a nested independent library.
#![forbid(unsafe_code)]
use roots::*;
type Pair = fn(i64, i64) -> i64;

struct Session {
    function: OwnedFunction<Pair>,
    current: Option<Id<i64>>,
    visits: usize,
}

fn update<P>(mut e: Emitter<'_, P>, old: Int<P>, increment: Int<P>, rounds: usize) -> Int<P> {
    let mut acc = old;
    for _ in 0..rounds {
        let next = e.int_add(acc, increment);
        acc = e.int_mul(next, 2i64);
    }
    acc
}

impl Session {
    fn new() -> Result<Self, Error> {
        Ok(Self {
            function: OwnedFunction::new("advance")?,
            current: None,
            visits: 0,
        })
    }
    fn step(&mut self, n: usize) -> Result<(), Admission> {
        let id = self.function.visit(|entry| {
            let (x, step) = entry.params();
            let old = match &self.current {
                None => x,
                Some(id) => entry.admit(id)?,
            };
            let value = update(entry.emitter(), old, step, n);
            Ok(entry.id(value))
        })?;
        self.current = Some(id);
        self.visits += 1;
        Ok(())
    }
}

fn library() -> Result<Session, Error> {
    let mut session = Session::new()?;
    session.step(1).unwrap();
    Ok(session)
}
fn main() -> Result<(), Error> {
    let mut queue = vec![library()?, library()?];
    for n in [2, 0, 3] {
        queue.reverse();
        for job in &mut queue {
            job.step(n).unwrap();
        }
    }
    let [first, second] = queue.as_mut_slice() else {
        unreachable!()
    };
    let from_second = second.current.as_ref().unwrap();
    first.function.visit(|a| {
        let v = a.admit(first.current.as_ref().unwrap()).unwrap();
        assert!(matches!(a.admit(from_second), Err(Admission::ForeignOwner)));
        let mut child = library().unwrap();
        child.step(2).unwrap();
        child.function.visit(|other| {
            let local = other.admit(child.current.as_ref().unwrap()).unwrap();
            let total = other.int_add(local, local);
            child.current = Some(other.id(total));
            let value = a.int_mul(v, 2i64);
            first.current = Some(a.id(value));
        });
        // The independently owned dependency can be lost without blocking a third owner.
        let _abandoned = std::mem::ManuallyDrop::new(child);
        let _fresh = library().unwrap();
    });
    for (i, session) in queue.into_iter().enumerate() {
        assert_eq!(session.visits, 4);
        let Session {
            function, current, ..
        } = session;
        let Ok(mut module) = function.try_with_entry(|mut b| {
            let result = b.admit(current.as_ref().unwrap())?;
            let adjusted = b.int_add(result, 4i64);
            Ok::<_, Admission>(b.ret(adjusted))
        }) else {
            panic!("session retained the wrong owner")
        };
        let text = module.ir()?;
        assert_eq!(text.matches(" = add ").count(), 7);
        assert_eq!(text.matches(" = mul ").count(), if i == 0 { 7 } else { 6 });
        println!("; case moved-{i}\n{text}");
    }
    Ok(())
}
