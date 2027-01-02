// Stage A2. Build the incoming pair while the installed payload is still private.
impl Pool {
    #[inline]
    fn prepend(&mut self, k: K, d: K) -> Result<Edge> {
        let old = std::mem::replace(&mut self.write(d)?.head, k);
        if old != 0 {
            self.edge(old)?.prev = k
        }
        Ok(Edge {
            def: d,
            prev: 0,
            next: old,
        })
    }
}
#[derive(Default)]
struct Prefix {
    dense: Vec<K>,
    sparse: HashMap<i64, K>,
}
impl Prefix {
    fn get(&self, k: &i64) -> Option<&K> {
        if let Ok(i) = usize::try_from(*k)
            && let Some(v) = self.dense.get(i)
            && *v != 0
        {
            return Some(v);
        }
        self.sparse.get(k)
    }
    fn plan(&mut self, c: i64) -> Result<bool> {
        if let Ok(i) = usize::try_from(c)
            && i.saturating_sub(self.dense.len()) <= 16
        {
            let n = i.checked_add(1).ok_or(Storage)?;
            if n > self.dense.len() {
                self.dense
                    .try_reserve(n - self.dense.len())
                    .map_err(|_| Storage)?;
                self.dense.resize(n, 0)
            }
            return Ok(true);
        }
        self.sparse.try_reserve(1).map_err(|_| Storage)?;
        Ok(false)
    }
}
impl Row {
    fn constant(self) -> i64 {
        let lo = u64::from(self.inputs[0].def);
        let hi = u64::from(self.inputs[1].def);
        (lo | (hi << 32)) as i64
    }
}
