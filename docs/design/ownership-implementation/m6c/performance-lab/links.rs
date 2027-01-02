// Second copy only. A compact consecutive prefix and ordinary sparse remainder.
pub(crate) trait Number: Copy + Eq + Hash {
    fn number(self) -> usize;
}
impl Number for crate::value::ValueSlot {
    fn number(self) -> usize {
        self.arena_index()
    }
}
#[cfg(test)]
impl Number for u32 {
    fn number(self) -> usize {
        self as usize
    }
}
#[derive(Clone)]
struct Links<K: Number> {
    first: Option<usize>,
    dense: Vec<Option<Link<K>>>,
    live: usize,
    rest: SlotMap<K, Link<K>>,
}
impl<K: Number> Default for Links<K> {
    fn default() -> Self {
        Self {
            first: None,
            dense: Vec::new(),
            live: 0,
            rest: SlotMap::default(),
        }
    }
}
impl<K: Number> Links<K> {
    fn len(&self) -> usize {
        self.live + self.rest.len()
    }
    fn is_empty(&self) -> bool {
        self.live == 0 && self.rest.is_empty()
    }
    fn offset(&self, k: &K) -> Option<usize> {
        k.number().checked_sub(self.first?)
    }
    fn get(&self, k: &K) -> Option<&Link<K>> {
        if let Some(v) = self.offset(k).and_then(|i| self.dense.get(i)) {
            v.as_ref()
        } else {
            self.rest.get(k)
        }
    }
    fn get_mut(&mut self, k: &K) -> Option<&mut Link<K>> {
        if let Some(v) = self.offset(k).and_then(|i| self.dense.get_mut(i)) {
            v.as_mut()
        } else {
            self.rest.get_mut(k)
        }
    }
    fn contains_key(&self, k: &K) -> bool {
        self.get(k).is_some()
    }
    fn remove(&mut self, k: &K) -> Option<Link<K>> {
        if let Some(v) = self.offset(k).and_then(|i| self.dense.get_mut(i)) {
            let old = v.take()?;
            self.live -= 1;
            Some(old)
        } else {
            self.rest.remove(k)
        }
    }
    fn insert(&mut self, k: K, v: Link<K>) {
        if self.first.is_none() && crate::use_list::experiment() & 32 != 0 {
            self.first = Some(k.number())
        }
        if let Some(i) = self.offset(&k) {
            if let Some(slot) = self.dense.get_mut(i) {
                if slot.replace(v).is_none() {
                    self.live += 1
                }
                return;
            }
            if self.rest.is_empty() && i == self.dense.len() && self.dense.try_reserve(1).is_ok() {
                self.dense.push(Some(v));
                self.live += 1;
                return;
            }
        }
        self.rest.insert(k, v);
    }
}
