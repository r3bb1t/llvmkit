// Storage overlay for the old crate. All stored coordinates denote registered users.
#[derive(Debug, Default)]
pub(crate) enum UseList {
    #[default]
    Empty,
    Interval(core::ops::Range<usize>),
    Single(ValueUse),
    Other(Box<Irregular>),
}
impl UseList {
    pub(crate) fn new() -> Self {
        Self::Empty
    }
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Empty => 0,
            Self::Single(_) => 1,
            Self::Interval(r) => r.len(),
            Self::Other(o) => o.len(),
        }
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub(crate) fn iter(&self) -> impl DoubleEndedIterator<Item = ValueUse> + '_ {
        let (range, single, spill) = match self {
            Self::Empty => (0..0, None, None),
            Self::Interval(r) => (r.clone(), None, None),
            Self::Single(s) => (0..0, Some(*s), None),
            Self::Other(o) => (0..0, None, Some(o)),
        };
        range
            .rev()
            .map(|i| ValueUse::Instruction(crate::value::ValueSlot::from_index(i)))
            .chain(single)
            .chain(spill.into_iter().flat_map(|o| o.iter()))
    }
    pub(crate) fn clear(&mut self) {
        *self = Self::Empty
    }
    pub(crate) fn to_vec(&self) -> Vec<ValueUse> {
        self.iter().collect()
    }
    pub(crate) fn replace_head_first(&mut self, v: Vec<ValueUse>) {
        self.clear();
        for e in v.into_iter().rev() {
            self.push_front(e)
        }
    }
    #[cold]
    fn irregular<R>(&mut self, f: impl FnOnce(&mut Irregular) -> R) -> R {
        if let Self::Other(v) = self {
            return f(v);
        }
        let mut list = Box::<Irregular>::default();
        for e in self.iter().rev() {
            list.push_front(e)
        }
        let r = f(&mut list);
        *self = Self::Other(list);
        r
    }
    #[inline]
    pub(crate) fn push_front(&mut self, e: ValueUse) {
        match self {
            Self::Empty => {
                *self = match number(e).and_then(|i| Some(i..i.checked_add(1)?)) {
                    Some(r) => Self::Interval(r),
                    None => Self::Single(e),
                }
            }
            Self::Interval(r) if number(e) == Some(r.end) && r.end < usize::MAX => r.end += 1,
            Self::Other(v) => v.push_front(e),
            _ => self.irregular(|l| l.push_front(e)),
        }
    }
    pub(crate) fn pop_front(&mut self) -> Option<ValueUse> {
        match self {
            Self::Empty => None,
            Self::Other(l) => l.pop_front(),
            _ => {
                let e = self.iter().next()?;
                if let Self::Interval(r) = self {
                    r.next_back();
                    if r.is_empty() {
                        self.clear()
                    }
                } else {
                    self.clear()
                }
                Some(e)
            }
        }
    }
    pub(crate) fn remove_first(&mut self, e: ValueUse) -> bool {
        if self.iter().next() == Some(e) {
            self.pop_front();
            return true;
        }
        if self.excludes(e) {
            return false;
        }
        self.irregular(|l| l.remove_first(e))
    }
    fn excludes(&self, e: ValueUse) -> bool {
        match self {
            Self::Empty => true,
            Self::Single(k) => *k != e,
            Self::Interval(r) => !number(e).is_some_and(|i| r.contains(&i)),
            Self::Other(_) => false,
        }
    }
    pub(crate) fn remove_all(&mut self, e: ValueUse) -> usize {
        if let Self::Other(l) = self {
            return l.remove_all(e);
        }
        usize::from(self.remove_first(e))
    }
    pub(crate) fn replace_first(&mut self, old: ValueUse, new: ValueUse) -> bool {
        if self.excludes(old) {
            return false;
        }
        self.irregular(|l| l.replace_first(old, new))
    }
}
