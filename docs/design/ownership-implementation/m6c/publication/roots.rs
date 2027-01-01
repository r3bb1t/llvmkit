//! An alternative to fixed-width owner exhaustion. One issuer per identity universe.
#![forbid(unsafe_code)]
use kernel::Revision;
use std::mem::size_of;
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tag {
    Short(u64),
    Extended(Box<Revision>),
}

struct Issuer {
    last: AtomicU64,
    overflow: Mutex<Option<Revision>>,
}
impl Issuer {
    fn issue(&self) -> Tag {
        match self
            .last
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        {
            Ok(previous) => Tag::Short(previous),
            Err(_) => self.extended(),
        }
    }

    #[cold]
    fn extended(&self) -> Tag {
        // Prepare the successor separately. At unwind the mutex contains
        // either the complete previous ordinal or its complete successor.
        let mut current = self
            .overflow
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut next = current.clone().unwrap_or_default();
        next.advance();
        let tag = Tag::Extended(Box::new(next.clone()));
        *current = Some(next);
        tag
    }
}

// Near the switch point solely to exercise the slow path.
static SOURCE: Issuer = Issuer {
    last: AtomicU64::new(u64::MAX - 4),
    overflow: Mutex::new(None),
};

#[derive(Clone)]
struct Saved {
    owner: Tag,
    slot: usize,
}
struct Owner(Tag);
impl Owner {
    fn new() -> Self {
        Self(SOURCE.issue())
    }
    fn save(&self) -> Saved {
        Saved {
            owner: self.0.clone(),
            slot: 0,
        }
    }
    fn admits(&self, saved: &Saved) -> bool {
        self.0 == saved.owner && saved.slot == 0
    }
}

fn main() {
    let old = Owner::new();
    let a = old.save();
    drop(old);
    let mut list = Vec::new();
    std::thread::scope(|s| {
        let workers = std::array::from_fn::<_, 4, _>(|_| {
            s.spawn(|| std::array::from_fn::<_, 16, _>(|_| Owner::new()))
        });
        for worker in workers {
            list.extend(worker.join().unwrap());
        }
    });
    let mut short = 0;
    for (i, m) in list.iter().enumerate() {
        assert!(!m.admits(&a));
        short += usize::from(matches!(m.0, Tag::Short(_)));
        let x = m.save();
        for (j, other) in list.iter().enumerate() {
            assert_eq!(other.admits(&x), i == j);
        }
    }
    assert_eq!(short, 3);
    let m = Owner::new();
    let x = m.save();
    let saved = x.clone();
    std::thread::spawn(move || {
        assert!(m.admits(&x));
        assert!(m.admits(&saved));
        assert!(!Owner::new().admits(&x));
    })
    .join()
    .unwrap();
    println!(
        "Tag {} Saved {} Revision {}",
        size_of::<Tag>(),
        size_of::<Saved>(),
        size_of::<Revision>()
    );
}
