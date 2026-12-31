//! Small standalone counterexamples for the parameter record after binding.
#![forbid(unsafe_code)]
use std::marker::PhantomData;
#[derive(Default)]
struct Pointer {
    no_alias: bool,
}
#[derive(Default)]
struct Integer {
    extension: Option<Extension>,
}
type Invariant<'a> = PhantomData<fn(&'a ()) -> &'a ()>;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Extension {
    Zero,
    Sign,
}
struct Setting<'f, T, const N: usize>(T, Invariant<'f>);
struct Options<'f, T, const N: usize> {
    name: String,
    choice: Setting<'f, T, N>,
}
struct Bound<'f> {
    first: Options<'f, Pointer, 0>,
    second: Options<'f, Pointer, 1>,
    count: Options<'f, Integer, 2>,
}
impl<'f, T: Default, const N: usize> Options<'f, T, N> {
    fn empty(name: &str) -> Self {
        Self {
            name: name.into(),
            choice: Setting(T::default(), PhantomData),
        }
    }
}
impl<const N: usize> Options<'_, Pointer, N> {
    fn no_alias(&mut self) {
        self.choice.0.no_alias = true;
    }
}
impl<const N: usize> Options<'_, Integer, N> {
    fn set_extension(&mut self, e: Extension) {
        self.choice.0.extension = Some(e);
    }
}
fn bind<R>(use_it: impl for<'f> FnOnce(Bound<'f>) -> R) -> R {
    use_it(Bound {
        first: Options::empty("a"),
        second: Options::empty("b"),
        count: Options::empty("n"),
    })
}
struct Published<'f>(Bound<'f>);
impl<'f> Bound<'f> {
    fn with_params(
        &mut self,
        edit: impl FnOnce(
            &mut Options<'f, Pointer, 0>,
            &mut Options<'f, Pointer, 1>,
            &mut Options<'f, Integer, 2>,
        ),
    ) {
        edit(&mut self.first, &mut self.second, &mut self.count)
    }
    fn publish(self) -> Published<'f> {
        Published(self)
    }
}
fn main() {
    bind(|mut f| {
        f.first.no_alias();
        f.count.set_extension(Extension::Zero);
        f.with_params(|_, b, n| {
            b.name = "target".into();
            n.set_extension(Extension::Sign);
        });
        #[cfg(ordinal)]
        std::mem::swap(&mut f.first, &mut f.second);
        #[cfg(integer)]
        f.count.no_alias();
        bind(|mut g| {
            g.second.no_alias();
            #[cfg(same)]
            std::mem::swap(&mut f.first, &mut g.first);
            let a = f.publish();
            let b = g.publish();

            assert!(a.0.first.choice.0.no_alias && b.0.second.choice.0.no_alias);
            assert_eq!(a.0.second.name, "target");
            assert_eq!(a.0.count.choice.0.extension, Some(Extension::Sign));
            #[cfg(after)]
            {
                let mut x = a;
                let mut y = b;
                std::mem::swap(&mut x.0.count, &mut y.0.count);
            }
            #[cfg(choice)]
            {
                let mut x = a;
                let mut y = b;
                std::mem::swap(&mut x.0.count.choice, &mut y.0.count.choice);
            }
            #[cfg(raw)]
            {
                let mut x = a;
                let mut y = b;
                std::mem::swap(&mut x.0.count.choice.0, &mut y.0.count.choice.0);
                assert_eq!(x.0.count.choice.0.extension, None);
                println!("Whole bound fields resist substitution, naked settings still move");
            }
        });
    });
}
