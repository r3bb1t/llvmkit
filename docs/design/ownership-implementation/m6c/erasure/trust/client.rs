//! External policies on the same operation. The fixture records the chosen identity.
#![forbid(unsafe_code)]
use folder::*;

struct Inverse;
impl Policy for Inverse {
    fn choose<'q>(&self, q: Request<'q>) -> Option<Recognized<'q>> {
        q.cancel_zext()
    }
}

struct Choose(Param);
impl Custom for Choose {
    fn fold<'q>(&self, q: Request<'q>) -> Option<Substitution<'q>> {
        Some(q.substitute(q.argument(self.0)))
    }
}

fn main() {
    use Outcome::{Existing, InsertTrunc};
    use Param::{X, Y};
    assert_eq!(builtin(&Never), InsertTrunc);
    assert_eq!(builtin(&Simplify), Existing(X));
    assert_eq!(policy(&Inverse), Existing(X));
    assert_eq!(other(&Inverse), InsertTrunc);
    inspect(|q| {
        assert!(q.check_inverse(q.argument(X)).is_ok());
        assert_eq!(
            q.check_inverse(q.argument(Y)).err(),
            Some(Mismatch::DifferentDefinition)
        );
    });
    assert_eq!(custom(&Choose(X)), Existing(X));
    // Structurally admissible. Observe the wrong answer instead of hiding it.
    assert_eq!(custom(&Choose(Y)), Existing(Y));
}
