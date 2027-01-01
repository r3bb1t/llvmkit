//! Downstream Rust consumer of the independent restricted kernel.
#![forbid(unsafe_code)]
use kernel::{Block, Choice, Int, scope};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn twice<'p>(b: &mut Block<'p>, x: Int<'p>) -> Int<'p> {
    b.int_add(x, x)
}
fn interrupt() -> ! {
    std::panic::resume_unwind(Box::new("downstream"))
}
struct User;
impl Drop for User {
    fn drop(&mut self) {
        interrupt()
    }
}

fn main() {
    kernel::check_install(true);
    kernel::check_install(false);
    kernel::check_carries();
    #[cfg(cuts)]
    if let Ok(phase) = std::env::var("CUT") {
        for same in [false, true] {
            kernel::interrupted(phase.parse().unwrap(), same);
        }
        return;
    }
    let output = scope(|mut b| {
        let x = b.argument();
        let k = b.int_add(b.literal(40), b.literal(2));
        let v = twice(&mut b, x);
        let before = b.revision();
        assert_eq!(b.int_add(v, b.literal(0)), v);
        let reject = b.try_add(v, x, |_, _| Err("folder refused"));
        assert_eq!(reject, Err("folder refused"));
        let custom = b.try_add(v, b.literal(0), |a, _| Ok::<_, ()>(Choice::Custom(a)));
        assert_eq!(custom, Ok(v));
        let unwind = catch_unwind(AssertUnwindSafe(|| {
            b.try_add::<()>(v, x, |_, _| interrupt())
        }));
        assert!(unwind.is_err());
        let destructor = catch_unwind(AssertUnwindSafe(|| {
            let resource = User;
            b.try_add::<()>(v, x, move |_, _| {
                let _held = &resource;
                Ok(Choice::Decline)
            })
        }));
        assert!(destructor.is_err());
        assert_eq!(b.revision(), before);
        // Notification after publication cannot retract its completed prefix.
        let unwind = catch_unwind(AssertUnwindSafe(|| {
            let _emitted = b.int_add(x, b.literal(1));
            interrupt()
        }));
        assert!(unwind.is_err());
        assert_ne!(b.revision(), before);
        let y = b.try_add::<()>(v, k, |_, _| Ok(Choice::Decline)).unwrap();
        b.ret(y)
    });
    let text = output.ir();
    assert_eq!(text.matches(" = add ").count(), 3);
    print!("{text}");
}
