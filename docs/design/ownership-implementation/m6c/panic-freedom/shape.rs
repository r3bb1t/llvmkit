//! External feasibility model. Deliberately keep host materialization separate.
#![forbid(unsafe_code)]
use llvmkit_ir::{ShuffleMaskElem, create_interleave_mask, create_replicated_mask};
use std::alloc::Layout;

#[derive(Clone, Copy)]
enum Kind {
    Repeat,
    Interleave,
}
#[derive(Clone, Copy)]
struct Mask {
    lanes: u32,
    count: u32,
    kind: Kind,
}
#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    Lane,
    Layout,
}

impl Mask {
    fn repeat(count: u32, lanes: u32) -> Self {
        Self {
            lanes,
            count,
            kind: Kind::Repeat,
        }
    }

    fn interleave(lanes: u32, count: u32) -> Result<Self, Refusal> {
        let mask = Self {
            lanes,
            count,
            kind: Kind::Interleave,
        };
        if mask.length() > u64::from(u32::MAX) + 1 {
            return Err(Refusal::Lane);
        }
        Ok(mask)
    }

    fn length(self) -> u64 {
        // The entire product of two u32s fits in u64.
        u64::from(self.lanes) * u64::from(self.count)
    }

    fn iter(self) -> impl Iterator<Item = ShuffleMaskElem> {
        let end = if self.count == 0 { 0 } else { self.lanes };
        (0..end).flat_map(move |i| {
            (0..self.count).map(move |j| {
                let lane = match self.kind {
                    Kind::Repeat => i,
                    // Both factors nonzero here. j * lanes + i <= length - 1.
                    Kind::Interleave => j * self.lanes + i,
                };
                ShuffleMaskElem::Lane(lane)
            })
        })
    }

    fn materialize(self) -> Result<Vec<ShuffleMaskElem>, Refusal> {
        let n = usize::try_from(self.length()).map_err(|_| Refusal::Layout)?;
        Layout::array::<ShuffleMaskElem>(n).map_err(|_| Refusal::Layout)?;
        let mut v = Vec::with_capacity(n);
        for lane in self.iter() {
            v.push(lane);
        }
        Ok(v)
    }
}

fn main() {
    for lanes in 0..=32 {
        for count in 0..=32 {
            let a = Mask::repeat(count, lanes).materialize().unwrap();
            let b = Mask::interleave(lanes, count)
                .unwrap()
                .materialize()
                .unwrap();
            assert_eq!(a, create_replicated_mask(count, lanes));
            assert_eq!(Some(b), create_interleave_mask(lanes, count));
        }
    }
    let huge = Mask::repeat(u32::MAX, u32::MAX);
    assert_eq!(
        huge.iter().take(2).collect::<Vec<_>>(),
        [ShuffleMaskElem::Lane(0); 2]
    );
    assert_eq!(huge.materialize(), Err(Refusal::Layout));
    assert!(matches!(
        Mask::interleave(u32::MAX, u32::MAX),
        Err(Refusal::Lane)
    ));
    let last = Mask::interleave(65536, 65536).unwrap();
    assert_eq!(last.length(), 1u64 << 32);
    assert_eq!(last.iter().nth(1), Some(ShuffleMaskElem::Lane(65536)));
    assert!(matches!(Mask::interleave(65536, 65537), Err(Refusal::Lane)));
    assert_eq!(Mask::repeat(0, u32::MAX).iter().next(), None);
    assert_eq!(Mask::interleave(u32::MAX, 0).unwrap().iter().next(), None);
}
