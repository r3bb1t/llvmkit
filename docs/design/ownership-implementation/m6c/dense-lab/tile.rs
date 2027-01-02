// Fresh slot chosen only here. Single-threaded publication with no callback
// between reading count and committing it. No previously exposed row moves.
#[derive(Debug, Default)]
struct Tiles {
    pages: boxcar::Vec<Box<[std::cell::OnceCell<ValueData>; 64]>>,
    count: std::cell::Cell<usize>,
}
impl Tiles {
    fn count(&self) -> usize {
        self.count.get()
    }
    #[inline]
    fn get(&self, i: usize) -> Option<&ValueData> {
        self.pages.get(i / 64)?[i % 64].get()
    }
    #[cold]
    fn first(&self, data: ValueData) {
        let mut page = Box::new(core::array::from_fn(|_| std::cell::OnceCell::new()));
        page[0] = std::cell::OnceCell::from(data);
        self.pages.push(page);
    }
    #[inline]
    fn push(&self, data: ValueData) -> usize {
        let i = self.count.get();
        // Invariant by induction. Pages exist exactly for ceil(count/64) rows
        // of the directory, and only the prefix [0,count) is initialized.
        match self.pages.get(i / 64) {
            None => self.first(data),
            Some(page) => {
                page[i % 64].get_or_init(|| data);
            }
        }
        self.count.set(i + 1);
        i
    }
}
