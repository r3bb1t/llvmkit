//! Closed finite model for the first block, linkage, a forward call and one required flag.
#![forbid(unsafe_code)]
use std::collections::{BTreeSet, VecDeque};
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Link {
    External,
    ExternalWeak,
    Internal,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
enum Body {
    #[default]
    Absent,
    Open,
    Ended,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
struct Draft {
    function: Option<Link>,
    body: Body,
    caller: bool,
    needs_body: bool,
    flag: Option<bool>,
    require: Option<bool>,
    needs_flag: bool,
}
#[derive(Clone, Copy, Debug)]
enum Step {
    Set(Link),
    Call,
    Attach,
    Ret,
    SetFlag(bool),
    RemoveFlag,
    Require(bool),
    RemoveRequirement,
}
struct Writer<'a>(&'a mut Draft);
impl Writer<'_> {
    fn ret(self) {
        self.0.body = Body::Ended;
        self.0.needs_body = false;
    }
}
impl Draft {
    fn start(&mut self) -> Option<Writer<'_>> {
        if !matches!(self.function, Some(Link::External | Link::Internal))
            || self.body != Body::Absent
        {
            return None;
        }
        self.needs_body = true;
        self.body = Body::Open;
        Some(Writer(self))
    }
    fn apply(&mut self, step: Step) -> bool {
        use Step::*;
        match step {
            Set(link) => {
                if link == Link::ExternalWeak && self.body != Body::Absent {
                    return false;
                }
                self.function = Some(link);
                self.needs_body = match self.body {
                    Body::Absent => link == Link::Internal,
                    Body::Open => true,
                    Body::Ended => false,
                };
            }
            Call if self.function.is_some() && !self.caller => self.caller = true,
            Attach => match self.start() {
                Some(w) => std::mem::forget(w),
                None => return false,
            },
            Ret if self.body == Body::Open => Writer(self).ret(),
            SetFlag(x) if self.require.is_none_or(|r| r == x) => {
                self.flag = Some(x);
                self.needs_flag = false;
            }
            RemoveFlag if self.flag.is_some() => {
                self.flag = None;
                self.needs_flag = self.require.is_some();
            }
            Require(x) if self.require.is_none() && self.flag.is_none_or(|f| x == f) => {
                self.require = Some(x);
                self.needs_flag = self.flag.is_none();
            }
            RemoveRequirement if self.require.is_some() => {
                self.require = None;
                self.needs_flag = false;
            }
            _ => return false,
        }
        true
    }
    fn ready(self) -> bool {
        !self.needs_body && !self.needs_flag
    }
    fn recompute(self) -> bool {
        let body_ok = match (self.function, self.body) {
            (None, Body::Absent) => !self.caller,
            (Some(Link::External | Link::ExternalWeak), Body::Absent)
            | (Some(Link::External | Link::Internal), Body::Ended) => true,
            _ => false,
        };
        body_ok && (self.require.is_none() || self.flag == self.require)
    }
}
fn main() {
    use Step::*;
    let actions = [
        Set(Link::External),
        Set(Link::ExternalWeak),
        Set(Link::Internal),
        Call,
        Attach,
        Ret,
        SetFlag(true),
        SetFlag(false),
        RemoveFlag,
        Require(true),
        Require(false),
        RemoveRequirement,
    ];
    let mut q = VecDeque::from([Draft::default()]);
    let mut visited = BTreeSet::new();
    let (mut total, mut refused, mut good) = (0, 0, 0);
    while let Some(d) = q.pop_front() {
        if !visited.insert(d) {
            continue;
        }
        assert_eq!(d.ready(), d.recompute(), "{d:?}");
        good += usize::from(d.ready());
        for step in actions {
            let mut next = d;
            total += 1;
            if next.apply(step) {
                q.push_back(next)
            } else {
                refused += 1;
                assert_eq!(next, d);
            }
        }
    }
    let mut f = Draft::default();
    for (step, want) in [
        (Set(Link::Internal), false),
        (Call, false),
        (Attach, false),
        (Set(Link::External), false),
        (Ret, true),
        (Require(true), false),
        (SetFlag(true), true),
        (RemoveFlag, false),
        (RemoveRequirement, true),
    ] {
        assert!(f.apply(step));
        assert_eq!(f.ready(), want);
    }
    assert!(!f.apply(Set(Link::ExternalWeak)));
    println!(
        "{} states, {good} ready, {total} transitions, {refused} refusals",
        visited.len()
    );
}
