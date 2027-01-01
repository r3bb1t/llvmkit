//! Rejected reverse-head variation, reduced to its ownership effect.
#![forbid(unsafe_code)]
use std::cell::Cell;

pub struct Link {
    pub occurrence: usize,
    next: Option<Box<Link>>,
}

#[derive(Default)]
pub struct Head(Cell<Option<Box<Link>>>);

impl Head {
    fn link(&self, mut link: Box<Link>) {
        link.next = self.0.take();
        self.0.set(Some(link));
    }
}

impl Drop for Head {
    fn drop(&mut self) {
        let mut edge = self.0.take();
        while let Some(mut item) = edge {
            edge = item.next.take();
        }
    }
}

#[inline(never)]
pub fn publish(x: &Head, y: &Head, left: Box<Link>, right: Box<Link>) {
    x.link(left);
    y.link(right);
}

pub fn prepare(x: &Head, y: &Head) {
    let edge = |occurrence| {
        Box::new(Link {
            occurrence,
            next: None,
        })
    };
    publish(x, y, edge(0), edge(1));
}
