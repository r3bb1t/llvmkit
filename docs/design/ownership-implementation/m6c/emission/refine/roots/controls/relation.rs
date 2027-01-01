#![forbid(unsafe_code)]
use roots::*;
type Pair = fn(i64, i64) -> i64;
struct First;
impl ModuleBrand for First {}
struct Next;
impl ModuleBrand for Next {}
fn main() {
    let _second = Module::<Next>::branded();
    let mut f = OwnedFunction::<Pair, First>::new("wide").unwrap();
    let saved = f.visit(|b| {
        let (a, c) = b.params();
        let x = b.zext_to(a, 97).unwrap();
        let y = b.zext_to(c, 97).unwrap();
        b.retain_pair(x, y).unwrap()
    });
    #[cfg(retag)]
    let _: WidthPair<Next> = saved;
    #[cfg(substitute)]
    {
        saved.left = saved.right;
    }
    #[cfg(escape)]
    let _ = f.visit(|b| b.admit_pair(&saved).unwrap().1);
    f.visit(|b| {
        let (mut e, x, y) = b.admit_pair(&saved).unwrap();
        #[cfg(overlap)]
        let _ = b.admit_pair(&saved).unwrap();
        let sum = e.int_add(x, y);
        let low = e.low_word(sum);
        let (mut later, x, y) = b.admit_pair(&saved).unwrap();
        #[cfg(mix)]
        later.int_mul(x, sum);
        let fresh = later.int_add(x, y);
        let other = later.low_word(fresh);
        b.int_add(low, other);
    });
}
