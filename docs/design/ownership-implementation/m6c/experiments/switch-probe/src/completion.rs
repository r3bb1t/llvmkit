//! Alternative to the historical explicit-seal experiment in lib.rs.
//! Only this module creates Finished. Completion needs no writes to the graph.
use super::{Arguments, Error, Function, Rejected, Terminator};

#[derive(Debug)]
pub struct Finished<'f>(Function<'f>);

impl<'f> Finished<'f> {
    pub fn graph(&self) -> &Function<'f> {
        &self.0
    }
}

impl<'f> Function<'f> {
    fn check_obligations(&self) -> Result<(), Error> {
        for block in &self.blocks {
            match &block.terminator {
                None => return Err(Error::UnfinishedBlock),
                Some(Terminator::Switch(s)) if !s.finished => return Err(Error::UnfinishedSwitch),
                Some(_) => {}
            }
        }
        // The archived model represents an unfilled late input by Empty.
        // Test the obligation even if the destination handle has been lost.
        for edge in self.blocks.iter().flat_map(super::Block::edges) {
            let target = self.blocks.get(edge.target).ok_or(Error::MissingRecord)?;
            if target.late_phi && edge.arguments == Arguments::Empty {
                return Err(Error::MissingIncoming);
            }
        }
        Ok(())
    }

    /// The new finish contract. Keep the old name free for the historical driver.
    /// A surviving target cannot reopen this function.
    ///
    /// ```compile_fail,E0308
    /// use switch_probe::*;
    /// make_guard!(key);
    /// let (mut f, entry) = Function::new(key).unwrap();
    /// let (exit, body) = f.append_block::<()>().unwrap();
    /// entry.br(&mut f, &exit).unwrap();
    /// body.ret(&mut f, 1).unwrap();
    /// let done = f.complete().unwrap();
    /// exit.add_phi::<i64>(done.graph()).unwrap();
    /// ```
    pub fn complete(self) -> Result<Finished<'f>, Rejected<Self>> {
        match self.check_obligations() {
            Ok(()) => Ok(Finished(self)),
            Err(reason) => Err(Rejected {
                reason,
                original: self,
            }),
        }
    }
}
