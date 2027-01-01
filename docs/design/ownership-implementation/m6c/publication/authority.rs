//! Authority-only control. A record stands for a prepared write, not executable IR.
#![forbid(unsafe_code)]
use std::panic::{AssertUnwindSafe, catch_unwind};

mod graph {
    use std::collections::LinkedList;
    #[derive(Debug, PartialEq, Eq)]
    pub enum Error {
        Interrupted,
        Ineligible,
    }

    #[derive(Default)]
    pub struct Owner {
        rows: LinkedList<u32>,
        reverse: LinkedList<u32>,
        interrupted: bool,
    }
    pub struct Writer<'a> {
        rows: &'a mut LinkedList<u32>,
        reverse: &'a mut LinkedList<u32>,
    }
    impl Owner {
        pub fn writer(&mut self) -> Result<Writer<'_>, Error> {
            if self.interrupted {
                return Err(Error::Interrupted);
            }
            Ok(Writer {
                rows: &mut self.rows,
                reverse: &mut self.reverse,
            })
        }
        pub fn scoped<T>(&mut self, f: impl FnOnce(Writer<'_>) -> T) -> Result<T, Error> {
            Ok(f(self.writer()?))
        }
        pub fn count(&self) -> Result<usize, Error> {
            if self.interrupted {
                return Err(Error::Interrupted);
            }
            assert_eq!(self.rows, self.reverse);
            Ok(self.rows.len())
        }

        // Test route representing an effect whose commit has no totality proof.
        pub fn interruptible(&mut self) -> Result<(), Error> {
            if self.interrupted {
                return Err(Error::Interrupted);
            }
            self.interrupted = true;
            self.rows.push_back(4);
            std::panic::resume_unwind(Box::new("inside edit"));
        }
    }

    impl Writer<'_> {
        pub fn publish(&mut self, n: u32) {
            let mut rows = LinkedList::from([n]);
            let mut uses = LinkedList::from([n]);
            self.rows.append(&mut rows);
            self.reverse.append(&mut uses);
        }
        pub fn checked(&mut self, x: Option<u32>) -> Result<(), Error> {
            let v = x.ok_or(Error::Ineligible)?;
            self.publish(v);
            Ok(())
        }
    }
}

use graph::{Error, Owner, Writer};

fn lower(b: &mut Writer<'_>) {
    b.publish(1);
    assert_eq!(b.checked(None), Err(Error::Ineligible));
    b.publish(2);
}

fn main() -> Result<(), Error> {
    let mut m = Owner::default();
    let mut b = m.writer()?;
    lower(&mut b);
    std::mem::forget(b);
    m.scoped(|mut b| lower(&mut b))?;
    assert_eq!(m.count(), Ok(4));
    let failure = catch_unwind(AssertUnwindSafe(|| m.interruptible()));
    assert!(matches!(failure,Err(e) if e.downcast_ref::<&str>()==Some(&"inside edit")));
    assert_eq!(m.count(), Err(Error::Interrupted));
    assert!(matches!(m.writer(), Err(Error::Interrupted)));
    assert_eq!(m.scoped(|_| ()), Err(Error::Interrupted));
    Ok(())
}
