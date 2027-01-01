//! Synthetic one-slot stress test for the identity rule. See UPSTREAM.md.
#![forbid(unsafe_code)]
use std::collections::HashSet;
use std::num::NonZeroU64;

// A fresh owner is assumed. Production issues a ModuleId. Here slot zero is implicit.
#[derive(Clone, Copy, Eq, PartialEq, Hash)]
struct Key {
    owner: NonZeroU64,
    generation: u8,
}

struct Slot {
    owner: NonZeroU64,
    next: Option<u8>,
    active: Option<Key>,
}

impl Slot {
    fn empty(owner: NonZeroU64) -> Self {
        Self {
            owner,
            next: Some(0),
            active: None,
        }
    }
    fn issue(&mut self) -> Option<Key> {
        if self.active.is_some() {
            return None;
        }
        let generation = self.next?;
        let key = Key {
            owner: self.owner,
            generation,
        };
        self.next = generation.checked_add(1);
        self.active = Some(key);
        Some(key)
    }
    fn erase(&mut self, key: Key) -> bool {
        if self.active != Some(key) {
            return false;
        }
        self.active = None;
        true
    }
}

fn main() {
    let mut a = Slot::empty(NonZeroU64::MIN);
    let mut b = Slot::empty(NonZeroU64::MAX);
    let foreign = b.issue().unwrap();
    let mut history = HashSet::new();
    for _ in 0..=u8::MAX {
        let key = a.issue().unwrap();
        assert!(!a.erase(foreign));
        assert!(a.issue().is_none());
        for old in &history {
            assert!(!a.erase(*old));
        }
        assert!(history.insert(key));
        assert!(a.erase(key));
        assert!(!a.erase(key));
    }
    assert!(a.issue().is_none());
    // Counterexample for a proposed wrapping issuer, with the same implicit slot.
    let bad = Key {
        owner: a.owner,
        generation: u8::MAX.wrapping_add(1),
    };
    assert!(history.contains(&bad));
}
