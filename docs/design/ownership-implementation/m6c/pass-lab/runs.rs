// Sequential storage is a prediction. Check every logical successor, including in recycled pages.
impl Table<Row> {
    #[inline]
    fn suffix(&self, n: usize) -> Result<&[Row]> {
        #[cfg(pages)]
        let slice = self.data.get(n / PAGE).and_then(|b| b.get(n % PAGE..));
        #[cfg(not(pages))]
        let slice = self.data.get(n..);
        slice.filter(|s| !s.is_empty()).ok_or(Corrupt)
    }
}
#[inline]
fn walk(g: &Body, mut visit: impl FnMut(&Row) -> Result<()>) -> Result<()> {
    if g.pending {
        return Err(Interrupted);
    }
    // The pinned first add in this fixture is at slot two.
    let mut next = pack(2)?;
    // On the first broken run let direct links handle the remaining fragment.
    #[cfg(adapt)]
    let mut scattered = false;
    while next != 0 {
        #[cfg(adapt)]
        if scattered {
            while next != 0 {
                let row = g.pool.read(next)?;
                visit(row)?;
                next = row.links[1];
            }
            break;
        }
        let start = next as usize;
        for (off, row) in g.pool.data.suffix(start)?.iter().enumerate() {
            visit(row)?;
            next = row.links[1];
            // start + off indexes an actual row in this table.
            if Some(next as usize) != start.checked_add(off).and_then(|i| i.checked_add(1)) {
                #[cfg(adapt)]
                {
                    scattered = true;
                }
                break;
            }
        }
    }
    Ok(())
}
fn check_run(g: &Body, n: usize) -> Result<()> {
    let mut here = pack(2)?;
    let mut visited = 0;
    walk(g, |row| {
        if !std::ptr::eq(row, g.pool.read(here)?) {
            return Err(Corrupt);
        }
        here = row.links[1];
        visited += 1;
        Ok(())
    })?;
    if visited != n + 1 || here != 0 {
        return Err(Corrupt);
    }
    Ok(())
}
