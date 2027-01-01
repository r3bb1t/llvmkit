//! D5/D7/D8 interruption controls. One add of a parameter to itself.
//! Source below is included unchanged. Only the argument type is a stand-in.
#![forbid(unsafe_code)]
#[path = "../../../../../../crates/llvmkit-ir/src/publication_cell.rs"]
mod cells;
mod module {
    pub struct PendingSemanticEdit<'a>(pub &'a u8);
}
use cells::{PublicationCell, PublicationStorage};
use module::PendingSemanticEdit;
use std::{
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};
fn complete(edit: PendingSemanticEdit<'_>) -> u8 {
    *edit.0
}
fn cell_control() {
    let owner_a = 1_u8;
    let mut b = PublicationCell::new(0);
    let mut slots = PublicationStorage::new(Vec::<u8>::new());
    *b.get_mut() = 1;
    slots.get_mut().push(2);
    let edit = PendingSemanticEdit(&owner_a);
    b.set(&edit, 3);
    assert_eq!(b.replace(&edit, 4), 3);
    let mut write = slots.write(&edit);
    write.push(7);
    assert!(slots.try_borrow().is_err());
    #[cfg(live)]
    {
        let _ = complete(edit);
        write.push(8);
    }
    drop(write);
    assert_eq!(complete(edit), 1);
    assert_eq!(b.get(), 4);
    assert_eq!(&*slots.borrow(), &[2, 7]);
    println!("Actual cell API accepts an unrelated pending edit shape");
}

// Avoid finite revision counters in this model. The stamps are shared
// only with outstanding observations. An old observation keeps its
// allocation alive. Use a separate identity for each changing subject.
#[derive(Clone)]
struct Stamp(Rc<()>);
impl Stamp {
    fn new() -> Self {
        Self(Rc::new(()))
    }
    fn same(&self, s: &Self) -> bool {
        Rc::ptr_eq(&self.0, &s.0)
    }
}
struct Read {
    owner: Stamp,
    subject: Stamp,
    analysis: Stamp,
}
struct Graph {
    owner: Stamp,
    subject: Stamp,
    analysis: Stamp,
    writes: Vec<i64>,
    uses: Vec<(usize, u8)>,
    term: u8,
    writing: bool,
}
#[derive(Debug, PartialEq, Eq)]
enum Error {
    Interrupted,
    Rejected,
}
struct Prepared {
    value: i64,
    change: Stamp,
}
impl Graph {
    fn new() -> Self {
        Self {
            owner: Stamp::new(),
            subject: Stamp::new(),
            analysis: Stamp::new(),
            writes: Vec::new(),
            uses: Vec::new(),
            term: 0,
            writing: false,
        }
    }
    fn admit(&self) -> Result<(), Error> {
        if self.writing {
            Err(Error::Interrupted)
        } else {
            Ok(())
        }
    }
    fn read(&self) -> Result<Read, Error> {
        self.admit()?;
        Ok(Read {
            owner: self.owner.clone(),
            subject: self.subject.clone(),
            analysis: self.analysis.clone(),
        })
    }
    fn inspect(&self, p: &Read) -> Result<(bool, bool), Error> {
        self.admit()?;
        let owned = self.owner.same(&p.owner);
        Ok((
            owned && self.subject.same(&p.subject),
            owned && self.analysis.same(&p.analysis),
        ))
    }
    fn prepare(&mut self, input: Option<i64>) -> Result<Prepared, Error> {
        self.admit()?;
        let value = input.ok_or(Error::Rejected)?;
        self.writes.reserve(1);
        self.uses.reserve(2);
        Ok(Prepared {
            value,
            change: Stamp::new(),
        })
    }
    fn append(&mut self, input: Option<i64>, fault: u8) -> Result<(), Error> {
        let p = self.prepare(input)?;
        stop(fault, 1);
        let i = self.writes.len();
        self.writing = true;
        stop(fault, 2);
        self.writes.push(p.value);
        stop(fault, 3);
        self.uses.push((i, 0));
        stop(fault, 4);
        self.uses.push((i, 1));
        stop(fault, 5);
        self.analysis = p.change;
        stop(fault, 6);
        self.writing = false;
        stop(fault, 7);
        Ok(())
    }
    fn redirect(&mut self, target: u8) -> Result<(), Error> {
        self.admit()?;
        let fresh = (Stamp::new(), Stamp::new());
        self.term = target;
        (self.subject, self.analysis) = fresh;
        Ok(())
    }
}
fn stop(fault: u8, i: u8) {
    if fault == i {
        std::panic::panic_any(i)
    }
}
fn interrupted() {
    for fault in 1..=7 {
        let mut g = Graph::new();
        g.append(Some(4), 0).unwrap();
        let before = g.read().unwrap();
        assert_eq!(g.append(None, 0), Err(Error::Rejected));
        mem::forget(g.prepare(Some(9)).unwrap());
        assert_eq!(g.inspect(&before), Ok((true, true)));
        let err = catch_unwind(AssertUnwindSafe(|| g.append(Some(5), fault))).unwrap_err();
        assert_eq!(err.downcast_ref::<u8>(), Some(&fault));
        match fault {
            1 => {
                assert_eq!(g.writes, [4]);
                assert_eq!(g.uses.len(), 2);
                assert_eq!(g.inspect(&before), Ok((true, true)));
            }
            7 => {
                assert_eq!(g.writes, [4, 5]);
                assert_eq!(g.uses, [(0, 0), (0, 1), (1, 0), (1, 1)]);
                assert_eq!(g.inspect(&before), Ok((true, false)));
            }
            _ => {
                assert!(matches!(g.read(), Err(Error::Interrupted)));
                assert_eq!(g.inspect(&before), Err(Error::Interrupted));
                assert_eq!(g.redirect(2), Err(Error::Interrupted));
                assert_eq!(g.append(Some(7), 0), Err(Error::Interrupted));
            }
        }
    }
}
fn freshness() {
    let mut g = Graph::new();
    let other = Graph::new();
    let before = g.read().unwrap();
    assert_eq!(other.inspect(&before), Ok((false, false)));
    g.append(Some(1), 0).unwrap();
    assert_eq!(g.inspect(&before), Ok((true, false)));
    let after = g.read().unwrap();
    g.redirect(2).unwrap();
    g.redirect(0).unwrap();
    assert_eq!(g.term, 0);
    assert_eq!(g.inspect(&after), Ok((false, false)));
}
fn main() {
    cell_control();
    interrupted();
    freshness();
    println!("7 unwind points checked, foreign owner and restored target rejected");
}
