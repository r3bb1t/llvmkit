// Disposable extension to the direct history module. The only transition
// here is the lab's existing SSA completion and independent verification.
pub struct Settled(Graph);
pub struct ExactGraph(Module<B>);

impl Graph {
    pub fn checked_graph(mut self) -> Result<Settled, (Self, IrError)> {
        if let Err(error) = self.verified() {
            return Err((self, error));
        }
        Ok(Settled(self))
    }
}

impl Settled {
    // Diagnostic backend uses an unpositioned writer for path compression.
    // No instruction emission or evidence of availability at a use.
    pub fn exact(&mut self, d: Definition) -> IrResult<Id> {
        let winner = self.0.scope(|r| r.writer()?.lab_follow(d.saved))?;
        match self.0.module.resolve(d.original) {
            Ok(old) => assert_eq!(old.id(), winner),
            Err(IrError::ErasedValueId) => assert_ne!(d.original, winner),
            Err(e) => return Err(e),
        }
        Ok(winner)
    }
    pub fn release_history(self) -> ExactGraph {
        ExactGraph(self.0.module)
    }
}

impl ExactGraph {
    pub fn observe(&self, id: Id) -> IrResult<Id> {
        Ok(self.0.resolve(id)?.id())
    }
    pub fn ir(&self) -> String {
        self.0.to_string()
    }
}
