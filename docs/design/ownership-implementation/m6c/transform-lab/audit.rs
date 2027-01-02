//! Independent of the attach/detach implementation and its arity table.
use super::*;
fn filled<T: Clone>(n: usize, x: T) -> Result<Vec<T>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| Storage)?;
    v.resize(n, x);
    Ok(v)
}
fn require(b: bool) -> Result<()> {
    if b { Ok(()) } else { Err(Invalid) }
}
impl Module {
    pub fn audit(&self) -> Result<()> {
        self.clean()?;
        let p = &self.pool;
        let n = p.len;
        // The compact coordinate bound reserves two nonzero use coordinates per row.
        let mut seen = filled(n, 0usize)?;
        let mut input = filled(n, 0u8)?;
        let mut want = filled(n.checked_mul(2).ok_or(Storage)?, 0 as K)?;
        let mut arity = |i: K, r: &Row, arity: usize| -> Result<()> {
            for (s, l) in r.input.iter().enumerate() {
                if s < arity {
                    require(l.def != 0 && (l.def as usize) < n)?;
                    want[2 * i as usize + s] = l.def;
                } else {
                    require(l.def == 0)?
                }
            }
            Ok(())
        };
        let valid = |k: K| -> Result<&Row> {
            require(k != 0 && (k as usize) < n)?;
            Ok(p.at(k))
        };
        for (v, key) in [
            (0, self.zero),
            (2, self.two),
            (3, self.three),
            (5, self.five),
        ] {
            if v == 5 && key == 0 {
                continue;
            }
            let r = valid(key)?;
            require(r.op == Const && r.info == v)?;
            seen[key as usize] = usize::MAX;
        }
        require(valid(self.one)?.op == Flag)?;
        seen[self.one as usize] = usize::MAX;
        if self.echo != 0 {
            require(valid(self.echo)?.op == Callee)?;
            seen[self.echo as usize] = usize::MAX
        }
        for (i, b) in self.bodies.iter().enumerate() {
            let owner = i + 1;
            for (id, m) in [(b.x, 1), (b.y, 2)] {
                require(valid(id)?.op == Arg && seen[id as usize] == 0)?;
                seen[id as usize] = owner;
                input[id as usize] = m;
            }
            let mut prev = 0;
            let mut k = b.first;
            let mut branch = false;
            let mut phi = false;
            let mut active = 2;
            while k != 0 {
                let r = valid(k)?;
                require(r.serial != 0 && seen[k as usize] == 0 && r.prev == prev)?;
                if !b.sparse {
                    require(k >= b.start && k < b.limit && k > prev)?
                }
                let [a, d] = r.input.map(|x| x.def);
                let value = |id: K| -> Result<u8> {
                    let v = valid(id)?;
                    require(
                        v.op == Const
                            || seen[id as usize] == owner
                                && matches!(v.op, Arg | Add | Sub | Call | Phi),
                    )?;
                    Ok(input[id as usize])
                };
                let m = match r.op {
                    Add | Sub => {
                        require(!branch)?;
                        arity(k, r, 2)?;
                        active += 1;
                        value(a)? | value(d)?
                    }
                    Call => {
                        require(!branch && r.annotation && d == self.echo && d != 0)?;
                        arity(k, r, 2)?;
                        value(a)?
                    }
                    Cond => {
                        require(
                            !branch
                                && k == b.branch
                                && a == d
                                && valid(a)?.op == Label
                                && seen[a as usize] == 0,
                        )?;
                        seen[a as usize] = owner;
                        let side = valid(r.info)?;
                        require(
                            side.op == Side
                                && seen[r.info as usize] == 0
                                && side.input[0].def == self.one,
                        )?;
                        seen[r.info as usize] = owner;
                        arity(r.info, side, 1)?;
                        arity(k, r, 2)?;
                        branch = true;
                        0
                    }
                    Phi => {
                        require(branch && prev == b.branch && !phi && a == d)?;
                        arity(k, r, 2)?;
                        phi = true;
                        value(a)?
                    }
                    Ret => {
                        require(
                            k == b.last && r.next == 0 && branch == phi && (!phi || a == prev),
                        )?;
                        arity(k, r, 1)?;
                        value(a)?
                    }
                    _ => return Err(Invalid),
                };
                require(r.annotation == (r.op == Call))?;
                if let Some(q) = &b.facts
                    && q.valid
                    && matches!(r.op, Add | Sub | Call | Phi)
                {
                    require(k >= b.start && q.cells.get((k - b.start) as usize) == Some(&m))?;
                }
                input[k as usize] = m;
                seen[k as usize] = owner;
                prev = k;
                k = r.next;
            }
            require(branch == (b.branch != 0) && prev == b.last && valid(b.last)?.op == Ret)?;
            if let Some(q) = &b.facts
                && q.valid
            {
                require(q.active == active)?
            }
            let mut slot = b.free;
            while slot != 0 {
                let row = valid(slot)?;
                require(
                    row.op == Free
                        && row.head == 0
                        && row.serial != K::MAX
                        && seen[slot as usize] == 0,
                )?;
                seen[slot as usize] = usize::MAX;
                slot = row.next;
            }
        }
        for i in 1..n {
            let r = p.at(i as K);
            require(seen[i] != 0 || r.op == Free && r.serial == K::MAX && r.head == 0)?;
            let mut prior = 0;
            let mut cursor = r.head;
            while cursor != 0 {
                let v = want.get_mut(cursor as usize).ok_or(Invalid)?;
                require(*v == i as K)?;
                *v = 0;
                let e = valid(cursor / 2)?.input[(cursor % 2) as usize];
                require(e.prior == prior && e.def == i as K)?;
                prior = cursor;
                cursor = e.after;
            }
        }
        require(want.into_iter().all(|x| x == 0))
    }
}
