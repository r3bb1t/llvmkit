//! Downstream-only composition probe. The trait and state stay with the consumer.
//! References and reproduction are in client.md.
use super::ir::{Block, Int, Module, Storage};

trait Arithmetic {
    type Word: Copy;
    fn add(&mut self, a: Self::Word, b: Self::Word) -> Self::Word;
    fn known(&self, a: Self::Word) -> Option<i64>;
}
impl<'id, S> Arithmetic for Block<'_, 'id, S> {
    type Word = Int<'id>;
    fn add(&mut self, a: Self::Word, b: Self::Word) -> Self::Word {
        self.int_add(a, b)
    }
    fn known(&self, v: Self::Word) -> Option<i64> {
        v.as_constant_int()
    }
}
struct Concrete;
impl Arithmetic for Concrete {
    type Word = i64;
    fn add(&mut self, a: i64, b: i64) -> i64 {
        a.wrapping_add(b)
    }
    fn known(&self, v: i64) -> Option<i64> {
        Some(v)
    }
}
#[derive(Clone, Copy)]
enum Slot {
    A,
    B,
    Address,
    Offset,
}
enum Decoded {
    Plus(Slot, Slot),
    Target(Slot),
}
enum Event<W> {
    Continue,
    Exact(i64),
    Symbolic(W),
}
struct Session<W> {
    words: [W; 4],
}
impl<W: Copy> Session<W> {
    fn get(&self, slot: Slot) -> W {
        self.words[slot as usize]
    }
    fn set(&mut self, slot: Slot, v: W) {
        self.words[slot as usize] = v
    }
    fn step<B: Arithmetic<Word = W>>(&mut self, insn: Decoded, b: &mut B) -> Event<W> {
        match insn {
            Decoded::Plus(lhs, rhs) => {
                self.set(lhs, b.add(self.get(lhs), self.get(rhs)));
                Event::Continue
            }
            Decoded::Target(source) => {
                let v = self.get(source);
                match b.known(v) {
                    Some(n) => Event::Exact(n),
                    None => Event::Symbolic(v),
                }
            }
        }
    }
}
use Decoded::{Plus, Target};
use Slot::{A, Address, B, Offset};

fn drive<'a, 'id>(mut entry: Block<'a, 'id>) -> Module<'a, &'id ()> {
    let (x, y, _) = entry.params();
    let mut app = Session {
        words: [x, y, entry.constant(40), entry.constant(2)],
    };
    let _ = app.step(Plus(A, B), &mut entry);
    entry.with(|w| app.step(Plus(Address, Offset), w));
    assert!(matches!(
        app.step(Target(Address), &mut entry),
        Event::Exact(42)
    ));
    // The driver chooses where to branch. These arithmetic loans cannot do it.
    let mut next = entry.br();
    #[cfg(stale_entry)]
    let _ = app.step(Plus(A, B), &mut entry);
    let _ = app.step(Plus(A, Address), &mut next);
    let event = next.with(|w| app.step(Target(A), w));
    let Event::Symbolic(word) = event else {
        panic!("expected a symbolic sum")
    };
    next.ret(word)
}
pub fn exercise() {
    let mut reference = Session {
        words: [1, 2, 40, 2],
    };
    let mut cpu = Concrete;
    for insn in [Plus(A, B), Plus(Address, Offset), Plus(A, Address)] {
        reference.step(insn, &mut cpu);
    }
    assert!(matches!(
        reference.step(Target(A), &mut cpu),
        Event::Exact(45)
    ));
    let mut storage = Storage::default();
    generativity::make_guard!(key);
    drive(storage.entry(key)).print("plain");
    storage.scoped(|b| drive(b)).print("scoped");
    #[cfg(mixed_state)]
    {
        generativity::make_guard!(first);
        let x = storage.entry(first).params().0;
        let mut app = Session { words: [x; 4] };
        generativity::make_guard!(second);
        let _ = app.step(Plus(A, B), &mut storage.entry(second));
    }
}
