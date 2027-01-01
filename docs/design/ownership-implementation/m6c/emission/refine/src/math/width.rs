use super::*;

/// The only sources in this trial are admitted i64 extensions.
pub struct Runtime;
pub struct ExactWidth<'eq>(Exact<&'eq ()>);
impl sealed::Shape for Runtime {}
impl Shape for Runtime {
    type Facts = u32;
}
impl sealed::Shape for ExactWidth<'_> {}
impl Shape for ExactWidth<'_> {
    type Facts = u32;
}
impl sealed::Integer for ExactWidth<'_> {}
impl Integer for ExactWidth<'_> {
    fn bits(facts: u32) -> u32 {
        facts
    }
}

#[derive(Debug, PartialEq)]
pub enum WidthError {
    InvalidExtension(u32),
    Mismatch(u32, u32),
}
pub type Matched<'a, P> = (
    Emitter<'a, P>,
    Value<P, ExactWidth<'a>>,
    Value<P, ExactWidth<'a>>,
);
impl<P, S: Signature, O, B: ModuleBrand> Block<'_, P, S, O, B> {
    pub fn zext_to(&mut self, x: Int<P>, bits: u32) -> Result<Value<P, Runtime>, WidthError> {
        if !(65..=llvmkit_ir::MAX_INT_BITS).contains(&bits) {
            return Err(WidthError::InvalidExtension(bits));
        }
        Ok(Value::from_parts(
            self.emitter().push(Row::Zext(x.raw, bits)),
            bits,
        ))
    }
    /// Establish one exact width within an exclusive emission interval.
    pub fn match_width(
        &mut self,
        x: Value<P, Runtime>,
        y: Value<P, Runtime>,
    ) -> Result<Matched<'_, P>, WidthError> {
        if x.facts != y.facts {
            return Err(WidthError::Mismatch(x.facts, y.facts));
        }
        Ok((
            self.emitter(),
            Value::from_parts(x.raw, x.facts),
            Value::from_parts(y.raw, y.facts),
        ))
    }
    pub fn with_same_width<R>(
        &mut self,
        x: Value<P, Runtime>,
        y: Value<P, Runtime>,
        run: impl for<'a> FnOnce(
            Emitter<'a, P>,
            Value<P, ExactWidth<'a>>,
            Value<P, ExactWidth<'a>>,
        ) -> R,
    ) -> Result<R, WidthError> {
        let (e, x, y) = self.match_width(x, y)?;
        Ok(run(e, x, y))
    }
}
impl<P> Emitter<'_, P> {
    /// An explicit truncation. Only widths above 64 exist in this trial.
    pub fn low_word(&mut self, x: Value<P, ExactWidth<'_>>) -> Int<P> {
        Value::new(self.push(Row::Trunc(x.facts, x.raw)))
    }
}
