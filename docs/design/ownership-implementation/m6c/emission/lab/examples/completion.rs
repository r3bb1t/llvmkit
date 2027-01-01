//! External caller. No terms for construction history in application state.
#![forbid(unsafe_code)]
use emission::*;
struct Batch {
    work: Vec<Declaration>,
    scale: i64,
}

fn adjust<'f, C>(b: &mut Block<'f, C>, v: Int<'f>, n: i64) -> Int<'f> {
    b.int_add(v, n)
}
fn end<C>(mut b: Block<'_, C>, n: i64) -> C {
    let (x, y, _) = b.params();
    let sum = b.int_add(x, y);
    let adjusted = b.with(|w| adjust(w, sum, n));
    b.ret(adjusted)
}
fn build_function(module: ModuleBuilder<'_>, declaration: Declaration) -> ModuleBuilder<'_> {
    make_guard!(function);
    let f = module.add_function(declaration, function);
    if declaration.0.is_multiple_of(2) {
        end(f.append_block(), 4)
    } else {
        make_guard!(yes);
        make_guard!(no);
        let c = f.condition();
        let left = f.cond_br(c, yes, no);
        let right = end(left, 2);
        end(right, 3)
    }
}
impl Batch {
    fn apply<'a>(&self, mut module: ModuleBuilder<'a>) -> ModuleBuilder<'a> {
        for &d in &self.work {
            module = build_function(module, d);
        }
        module.define(Declaration(90), |f| end(f.append_block(), self.scale))
    }
}
fn main() {
    let n = std::env::args()
        .nth(1)
        .map_or(12, |s| s.parse().expect("fixture count"));
    let mut s = Storage::default();
    let batch = Batch {
        work: (0..n).map(Declaration).collect(),
        scale: 8,
    };
    let module = batch.apply(s.module().unwrap());
    let ir = module.ir();
    assert_eq!(ir.matches("define ").count(), n as usize + 1);
    println!("; case repeated\n{ir}");
    let mut blocks = Blocks::default();
    for _ in 0..n {
        let label = blocks.discover();
        make_guard!(visit);
        let block = blocks.open(&label, visit).unwrap();
        let closed = end(block, 4);
        assert!(closed.ir().contains("ret i64"));
        make_guard!(later);
        assert!(blocks.open(&label, later).is_none());
    }
    let mut other = Storage::default();
    make_guard!(id);
    let mut b = other
        .module()
        .unwrap()
        .add_function(Declaration(0), id)
        .append_block();
    let x = b.params().0;
    b.int_add(x, 4i64);
    // An application wrapper with a real destructor. Forgetting it skips
    // cleanup, even though the block itself needs no Drop implementation.
    struct Wrapper<'a, B>(B, &'a std::cell::Cell<bool>);
    impl<B> Drop for Wrapper<'_, B> {
        fn drop(&mut self) {
            self.1.set(true);
        }
    }
    let cleaned = std::cell::Cell::new(false);
    std::mem::forget(Wrapper(b, &cleaned));
    assert!(!cleaned.get());
    assert_eq!(other.active_len(), 1);
    assert!(other.module().is_err());
}
