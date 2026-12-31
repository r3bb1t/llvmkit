//! Bind each newly allocated label to its place and one edge role.
//! Construction sees a single route. Code holding both arms may read
//! them but cannot independently reassemble their labels.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Arm<'f, Side>(Edge<'f>, Exact<Side>);

impl<'f> Graph<'f> {
    pub(super) fn child<'p, 'c, Side>(
        &mut self,
        _: Route<'p, 'c, Side>,
    ) -> (Place<'f, Tag<'c>>, Arm<'f, Side>) {
        let at = self.fresh();
        (Place(at, PhantomData), Arm(Edge::Fresh(at), PhantomData))
    }
}

impl<'f> Arm<'f, Yes> {
    pub(super) fn send<P>(to: &Target<'f>, arg: Value<'f, i64, P>) -> Self {
        Arm(Edge::Send(to.0, arg.id()), PhantomData)
    }
}

impl<'f, Side> Arm<'f, Side> {
    pub(super) fn edge(self) -> Edge<'f> {
        self.0
    }

    pub(super) fn rewrite(&mut self, plan: Plan<'f>) {
        self.0.rewrite(plan);
    }
}
