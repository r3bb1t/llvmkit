// Private analysis on an admitted linear chain, the only edit replaces a formal RHS.
// Bits mean transitive structural reference, not nonzero mathematical dependence.
struct Chain {
    body: Body,
    facts: Vec<u8>,
    site: Id,
    current: bool,
}
impl Chain {
    fn build(s: &str, n: usize) -> Result<Self> {
        let mut body = Body::new(64)?;
        let x = body.id(0)?;
        let y = body.id(1)?;
        let site = if s == "carry" {
            0
        } else if s == "stop" {
            n / 2
        } else {
            n.checked_sub(1).ok_or(Unavailable)?
        };
        body.visit(|mut w| {
            let a = w.resolve(x)?;
            let b = w.resolve(y)?;
            let mut v = b;
            for i in 0..n {
                v = w.add(v, if s == "stop" && i == 0 { a } else { b })?;
            }
            w.ret(v)
        })?;
        let site = body.id(pack(site.checked_add(2).ok_or(Storage)?)?)?;
        Ok(Self {
            body,
            site,
            facts: Vec::new(),
            current: false,
        })
    }
    fn compute(&mut self, fresh: bool) -> Result<usize> {
        let g = &self.body;
        if g.pending {
            return Err(Interrupted);
        }
        self.current = false;
        let n = g.pool.len().checked_sub(3).ok_or(Corrupt)?;
        if fresh {
            self.facts.try_reserve(n).map_err(|_| Storage)?;
            self.facts.resize(n, 0);
        }
        let start = if fresh || !cfg!(any(maintain, hybrid)) {
            0
        } else {
            (self.site.slot as usize).checked_sub(2).ok_or(Corrupt)?
        };
        let mut mask = match start.checked_sub(1) {
            None => 2,
            Some(i) => *self.facts.get(i).ok_or(Corrupt)?,
        };
        let mut visits = 0;
        let mut rest = self.facts.iter_mut().enumerate().skip(start);
        let budget = if cfg!(hybrid) { 16 } else { usize::MAX };
        for (i, d) in rest.by_ref().take(budget) {
            // i < n = pool.len() - 3. No reorder, deletion or reuse in this domain.
            let Known::Sum(pair) = classify(g.pool.read(pack(i + 2)?)?)? else {
                return Err(Corrupt);
            };
            mask |= match pair.rhs() {
                0 => 1,
                1 => 2,
                _ => return Err(Corrupt),
            };
            visits += 1;
            if cfg!(any(maintain, hybrid)) && !fresh && mask == *d {
                self.current = true;
                return Ok(visits);
            }
            *d = mask;
        }
        #[cfg(hybrid)]
        for (i, d) in rest {
            // i < n = pool.len() - 3. No reorder, deletion or reuse in this domain.
            let Known::Sum(pair) = classify(g.pool.read(pack(i + 2)?)?)? else {
                return Err(Corrupt);
            };
            mask |= match pair.rhs() {
                0 => 1,
                1 => 2,
                _ => return Err(Corrupt),
            };
            visits += 1;
            *d = mask;
        }
        self.current = true;
        Ok(visits)
    }
    fn edit(&mut self, new: K) -> Result<usize> {
        let g = &mut self.body;
        let rhs = g.id(new)?;
        let stamp = g.snapshot()?;
        self.current = false;
        g.change(stamp, self.site, Some(rhs))?;
        self.compute(false)
    }
    fn answer(&self) -> Result<u8> {
        if self.body.pending || !self.current {
            return Err(Interrupted);
        }
        self.facts.last().copied().ok_or(Corrupt)
    }
    fn audit(&self) -> Result<()> {
        let g = &self.body;
        inspect(g, false)?;
        // Independent full transfer from both actual operand roles, without a chain shortcut.
        let mut m = vec![1u8, 2];
        for i in 2..g.pool.len() {
            match classify(g.pool.read(pack(i)?)?)? {
                Known::Sum(a) => {
                    assert_eq!(a.lhs() as usize, i - 1);
                    assert!(a.rhs() < 2);
                    m.push(m[a.lhs() as usize] | m[a.rhs() as usize]);
                }
                Known::Exit(k) => assert_eq!(k as usize, i - 1),
            }
        }
        assert_eq!(self.facts, m[2..]);
        assert_eq!(self.answer()?, *m.last().unwrap());
        Ok(())
    }
}
fn step(s: &str, n: usize, r: usize, assert_each: bool) -> Result<Trace> {
    let t0 = tick();
    let mut fs = (0..8)
        .map(|_| Chain::build(s, n))
        .collect::<Result<Vec<_>>>()?;
    let t1 = tick();
    for x in &fs {
        inspect(&x.body, true)?;
    }
    let t2 = tick();
    for x in &mut fs {
        x.compute(true)?;
    }
    let t3 = tick();
    let mut visits = 0usize;
    let mut digest = 0usize;
    for i in 0..r {
        let x = fs.get_mut(i % 8).ok_or(Corrupt)?;
        visits = visits
            .checked_add(x.edit(pack((i / 8) % 2)?)?)
            .ok_or(Storage)?;
        if assert_each {
            x.audit()?;
        }
        for f in &fs {
            digest = digest.rotate_left(7) ^ usize::from(std::hint::black_box(f.answer()?));
        }
    }
    let t4 = tick();
    for x in &fs {
        x.audit()?;
    }
    let t5 = tick();
    if assert_each {
        let x = fs.first_mut().ok_or(Corrupt)?;
        assert_eq!(x.edit(x.site.slot), Err(Unavailable));
        assert_eq!(x.answer(), Err(Interrupted));
    }
    let t6 = tick();
    drop(fs);
    let t7 = tick();
    Ok(Trace {
        count: n * 8,
        uses: digest,
        bytes: visits,
        phases: [t0, t1, t2, t3, t4, t5, t6, t7],
    })
}
fn main() {
    serve(|s, n, r, _, o| step(s, n, r, o.is_some()).unwrap())
}
