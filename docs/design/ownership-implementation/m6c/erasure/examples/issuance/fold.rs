//! Test the narrow authority of a single fold request.
use super::arena::{Error, Inserted, Instruction, Local, Writer};
use super::op::{Add, Arithmetic, Bits, Pair, Runtime};
use std::marker::PhantomData;

type Invariant<'r> = PhantomData<fn(&'r ()) -> &'r ()>;

// HRTB comparison. The folder receives an immutable request and cannot publish.
pub struct Request<'r, 'g, S> {
    pair: Pair<'g, S>,
    brand: Invariant<'r>,
}

pub struct Answer<'r, 'g, S>(Option<Local<'g, S>>, Invariant<'r>);

impl<'r, 'g, S: Arithmetic> Request<'r, 'g, S> {
    pub fn decline(self) -> Answer<'r, 'g, S> {
        Answer(None, PhantomData)
    }
    pub fn left(self) -> Answer<'r, 'g, S> {
        Answer(Some(self.pair.current()), PhantomData)
    }
}

fn invoke<'g, S: Arithmetic>(
    pair: Pair<'g, S>,
    rule: impl for<'r> FnOnce(Request<'r, 'g, S>) -> Answer<'r, 'g, S>,
) -> Option<Local<'g, S>> {
    rule(Request {
        pair,
        brand: PhantomData,
    })
    .0
}

// Simpler operation-relative proposal. Only the issuer can turn bits into a key.
enum ByteAction {
    Emit,
    Constant(u8),
    Left,
}
fn basic(x: Option<u8>, y: Option<u8>) -> ByteAction {
    match (x, y) {
        (Some(a), Some(b)) => ByteAction::Constant(a.wrapping_add(b)),
        _ => ByteAction::Emit,
    }
}

enum Path<'g, S: Arithmetic> {
    Reused(Local<'g, S>),
    Inserted(Inserted<'g, Add<'g, S>>),
}

pub struct Outcome<'g, S: Arithmetic>(Path<'g, S>);
impl<'g, S: Arithmetic> Outcome<'g, S> {
    pub fn value(&self) -> Local<'g, S> {
        match &self.0 {
            Path::Reused(v) => *v,
            Path::Inserted(i) => i.value(),
        }
    }
    pub fn inserted(&self) -> Option<Instruction> {
        match &self.0 {
            Path::Reused(_) => None,
            Path::Inserted(i) => Some(i.instruction()),
        }
    }
}

impl<'g> Writer<'_, 'g> {
    pub fn with_rule<S: Arithmetic>(
        &mut self,
        pair: Pair<'g, S>,
        rule: impl for<'r> FnOnce(Request<'r, 'g, S>) -> Answer<'r, 'g, S>,
    ) -> Outcome<'g, S> {
        Outcome(match invoke(pair, rule) {
            Some(v) => Path::Reused(v),
            None => Path::Inserted(self.insert_pair(pair)),
        })
    }

    // A separate admission trial for independently sourced dynamic candidates.
    // The normal request callback has no error type.
    fn external(
        &mut self,
        pair: Pair<'g, Runtime>,
        x: Local<'g, Runtime>,
    ) -> Result<Outcome<'g, Runtime>, Error> {
        if x.shape() != pair.current().shape() {
            return Err(Error::Mismatch);
        }
        Ok(Outcome(Path::Reused(x)))
    }

    fn bytes_with(
        &mut self,
        x: Local<'g, Bits<8>>,
        y: Local<'g, Bits<8>>,
        folder: impl FnOnce(Option<u8>, Option<u8>) -> ByteAction,
    ) -> Outcome<'g, Bits<8>> {
        let action = folder(self.byte_bits(x), self.byte_bits(y));
        Outcome(match action {
            ByteAction::Constant(n) => Path::Reused(self.byte(n)),
            ByteAction::Left => Path::Reused(x),
            ByteAction::Emit => Path::Inserted(self.int_add(x, y)),
        })
    }

    pub fn add_bytes(
        &mut self,
        x: Local<'g, Bits<8>>,
        y: Local<'g, Bits<8>>,
    ) -> Outcome<'g, Bits<8>> {
        self.bytes_with(x, y, basic)
    }
}

pub fn trial() -> Result<(), Error> {
    let mut g = super::Graph::new()?;
    let (emitted, operand, zero, folded, sum) = g.visit(|w| {
        let x = w.parameter(Bits::<8>);
        let zero = w.byte(0);
        let one = w.byte(1);
        let max = w.byte(255);
        let overflow = w.add_bytes(max, one);
        assert_eq!(overflow.value(), zero, "wrapping fold");
        assert!(overflow.inserted().is_none());
        let fresh = w.add_bytes(one, one);
        assert_eq!(w.byte_bits(fresh.value()), Some(2));
        assert!(fresh.inserted().is_none());
        let add = w.add_bytes(x, one);
        let inst = add.inserted().ok_or(Error::Absent)?;
        let reused = w.bytes_with(add.value(), zero, |_, step| {
            assert_eq!(step, Some(0));
            ByteAction::Left
        });
        assert!(reused.inserted().is_none());
        assert_eq!(
            reused.value(),
            add.value(),
            "selected old instruction result"
        );
        Ok((
            inst,
            x.save(),
            zero.save(),
            fresh.value().save(),
            add.value().save(),
        ))
    })?;
    assert_eq!(g.counts(), (6, 2));
    assert!(g.occurrences(operand)?.eq([(emitted, 0)]));
    assert_eq!(g.occurrences(zero)?.count(), 0);
    assert_eq!(g.occurrences(sum)?.count(), 0);
    g.visit(|w| {
        let two = w.resolve(folded)?;
        assert_eq!(w.byte_bits(two), Some(2));
        let a = w.parameter(Runtime::new(37)?);
        let b = w.parameter(Runtime::new(37)?);
        let c = w.parameter(Runtime::new(11)?);
        let pair = Pair::admit(a, b)?;
        let bad = w.external(pair, c);
        assert!(
            matches!(bad, Err(Error::Mismatch)),
            "mismatch is not a decline"
        );
        // Admission says nothing about equivalence. Do not install this as a rule.
        let typed = w.external(pair, b)?;
        assert_eq!(typed.value(), b);
        let reused = w.with_rule(pair, |q| q.left());
        assert_eq!(reused.value(), a, "dynamic left");
        let new = w.with_rule(pair, |q| q.decline());
        assert!(new.inserted().is_some());
        assert_eq!(new.value().shape(), a.shape());
        Ok(())
    })?;
    assert_eq!(g.counts(), (10, 4));
    Ok(())
}
