//! Isolated model. See graph.md for evidence and limitations. Each input line is a program.
//! Tokens are r (return), t (tail-return), n (branch), n,m (conditional).
//! Symbolic block numbers are names, not LLVMKit IDs. Entry has no such name.
#![forbid(unsafe_code)]
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt::Write,
    io::{self, BufRead},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Label(u32);
#[derive(Clone, Copy)]
enum End {
    Ret,
    TailRet,
    Br(Label),
    Cond(Label, Label),
}
// The allocation itself denotes the source's i32 result. Its contents cannot
// be detached and installed as a different source's number.
struct Origin<M>(std::marker::PhantomData<fn(M) -> M>);
type Output<M> = std::rc::Rc<Origin<M>>;
enum Incoming<M> {
    Entry(std::marker::PhantomData<fn(M) -> M>),
    From(Output<M>),
}
struct Prefix<M> {
    incoming: Vec<Incoming<M>>,
    adds: Vec<i32>,
}
struct Body<M> {
    source: Output<M>,
    head: Prefix<M>,
    end: End,
}
struct Draft<M> {
    // Arrivals for destinations without a complete body. Each reference is
    // registered immediately. Merge only that label's arrivals on next visit.
    waiting: BTreeMap<Label, Vec<Incoming<M>>>,
    open: BTreeMap<Label, Prefix<M>>,
    done: BTreeMap<Label, Body<M>>,
}
struct Complete<M>(BTreeMap<Label, Body<M>>);
struct Block<'a, M> {
    body: std::collections::btree_map::OccupiedEntry<'a, Label, Prefix<M>>,
    waiting: &'a mut BTreeMap<Label, Vec<Incoming<M>>>,
    done: &'a mut BTreeMap<Label, Body<M>>,
}
struct Tail<'a, M>(Block<'a, M>);
enum State<M> {
    Pending(Draft<M>),
    Complete(Complete<M>),
}

impl<M> Draft<M> {
    fn new() -> Self {
        let first = Prefix {
            incoming: vec![Incoming::Entry(std::marker::PhantomData)],
            adds: vec![],
        };
        Self {
            waiting: BTreeMap::new(),
            open: BTreeMap::from([(Label(0), first)]),
            done: BTreeMap::new(),
        }
    }
    fn block(&mut self, label: Label) -> Option<Block<'_, M>> {
        if let Some(mut edges) = self.waiting.remove(&label) {
            self.open
                .entry(label)
                .or_insert_with(|| Prefix {
                    incoming: Vec::new(),
                    adds: Vec::new(),
                })
                .incoming
                .append(&mut edges);
        }
        let std::collections::btree_map::Entry::Occupied(body) = self.open.entry(label) else {
            return None;
        };
        Some(Block {
            body,
            waiting: &mut self.waiting,
            done: &mut self.done,
        })
    }
    fn with_block<T>(&mut self, label: Label, body: impl FnOnce(Block<'_, M>) -> T) -> Option<T> {
        self.block(label).map(body)
    }
    fn state(self) -> State<M> {
        if self.open.is_empty() && self.waiting.is_empty() {
            State::Complete(Complete(self.done))
        } else {
            State::Pending(self)
        }
    }
}
impl<'a, M> Block<'a, M> {
    fn int_add(&mut self, k: i32) {
        self.body.get_mut().adds.push(k);
    }
    fn br(self, to: Label) {
        self.end(End::Br(to))
    }
    fn cond_br(self, a: Label, b: Label) {
        self.end(End::Cond(a, b))
    }
    fn ret(self) {
        self.end(End::Ret)
    }
    fn must_tail_call(self) -> Tail<'a, M> {
        Tail(self)
    }
    fn end(self, end: End) {
        let Self {
            body,
            waiting,
            done,
        } = self;
        let (label, head) = body.remove_entry();
        let source = std::rc::Rc::new(Origin(std::marker::PhantomData));
        done.insert(
            label,
            Body {
                head,
                end,
                source: source.clone(),
            },
        );
        // Register the exact edge multiplicity, including self-loops and repeated targets.
        // Every edge supplies its source's same i32 output. No user callbacks here.
        let mut link = |to: Label| {
            let incoming = match done.get_mut(&to) {
                Some(body) => &mut body.head.incoming,
                None => waiting.entry(to).or_default(),
            };
            incoming.push(Incoming::From(source.clone()));
        };
        match end {
            End::Ret | End::TailRet => {}
            End::Br(x) => link(x),
            End::Cond(x, y) => {
                link(x);
                link(y);
            }
        }
    }
}
impl<M> Tail<'_, M> {
    fn ret(self) {
        self.0.end(End::TailRet)
    }
}
impl<M> Complete<M> {
    // This is a printer. It does not repair, validate, or discover predecessors.
    fn print(&self) -> String {
        print_bodies(&self.0)
    }
}
fn print_bodies<M>(bodies: &BTreeMap<Label, Body<M>>) -> String {
    let mut text = String::from(
        "declare i32 @callee(i32, i1)\ndefine i32 @run(i32 %seed, i1 %cond) {\nentry:\n  br label %b0\n",
    );
    // Only the text writer needs printable names. No address is printed.
    let names: std::collections::HashMap<_, _> = bodies
        .iter()
        .map(|(k, b)| (std::rc::Rc::as_ptr(&b.source), *k))
        .collect();
    for (Label(n), body) in bodies {
        let incoming = body
            .head
            .incoming
            .iter()
            .map(|p| match p {
                Incoming::Entry(_) => "[ %seed, %entry ]".to_owned(),
                Incoming::From(src) => {
                    let Label(k) = names[&std::rc::Rc::as_ptr(src)];
                    format!("[ %out{k}, %b{k} ]")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(text, "b{n}:\n  %p{n} = phi i32 {incoming}").unwrap();
        let mut current = format!("%p{n}");
        for (j, v) in body.head.adds.iter().enumerate() {
            let next = format!("%a{n}_{j}");
            writeln!(text, "  {next} = add i32 {current}, {v}").unwrap();
            current = next;
        }
        // A fixed last operation in the grammar gives each block one named result.
        writeln!(text, "  %out{n} = xor i32 {current}, 17").unwrap();
        match body.end {
            End::Ret => writeln!(text, "  ret i32 %out{n}"),
            End::TailRet => writeln!(
                text,
                "  %tail{n} = musttail call i32 @callee(i32 %out{n}, i1 %cond)\n  ret i32 %tail{n}"
            ),
            End::Br(Label(k)) => writeln!(text, "  br label %b{k}"),
            End::Cond(Label(x), Label(y)) => {
                writeln!(text, "  br i1 %cond, label %b{x}, label %b{y}")
            }
        }
        .unwrap();
    }
    text.push_str("}\n");
    text
}

// Outside the builder. The application owns the schedule and discovers edges.
fn lookup(s: &str) -> End {
    match s {
        "r" => End::Ret,
        "t" => End::TailRet,
        _ => match s.split_once(',') {
            None => End::Br(Label(s.parse().unwrap())),
            Some((a, b)) => End::Cond(Label(a.parse().unwrap()), Label(b.parse().unwrap())),
        },
    }
}
fn helper<M>(b: &mut Block<'_, M>, k: i32) {
    b.int_add(k);
}
fn terminate<M>(mut b: Block<'_, M>, inst: End, todo: &mut VecDeque<Label>) {
    helper(&mut b, 2);
    match inst {
        End::Ret => b.ret(),
        End::TailRet => b.must_tail_call().ret(),
        End::Br(to) => {
            todo.push_back(to);
            b.br(to);
        }
        End::Cond(t, f) => {
            todo.push_back(t);
            todo.push_back(f);
            b.cond_br(t, f);
        }
    }
}
struct Scoped<'id>(std::marker::PhantomData<fn(&'id ()) -> &'id ()>);
fn fresh<T>(body: impl for<'id> FnOnce(Draft<Scoped<'id>>) -> T) -> T {
    body(Draft::new())
}
fn translation<M>(mut f: Draft<M>, program: &[&str], scoped: bool, reverse: bool) -> String {
    let mut seen = BTreeSet::new();
    let mut todo = VecDeque::from([Label(0)]);
    while let Some(k) = if reverse {
        todo.pop_back()
    } else {
        todo.pop_front()
    } {
        if !seen.insert(k) {
            continue;
        }
        let op = lookup(program[k.0 as usize]);
        helper(&mut f.block(k).unwrap(), 1);
        // The first loan ended. This visit continues the very same prefix.
        if scoped {
            f.with_block(k, |block| terminate(block, op, &mut todo))
                .unwrap();
        } else {
            terminate(f.block(k).unwrap(), op, &mut todo);
        }
        assert!(f.block(k).is_none());
    }
    match f.state() {
        State::Complete(module) => module.print(),
        State::Pending(_) => panic!("driver missed work"),
    }
}
#[derive(Default)]
struct App;
fn controls() {
    let mut f = Draft::<App>::new();
    let start = Label(0);
    f.block(start).unwrap().cond_br(Label(1), Label(2));
    f.block(Label(1)).unwrap().ret();
    let b = f.block(Label(2)).unwrap();
    std::mem::forget(Box::new(b));
    let State::Pending(mut f) = f.state() else {
        panic!("forgotten unfinished body")
    };
    assert_eq!(f.open.keys().copied().collect::<Vec<_>>(), [Label(2)]);
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        f.with_block(Label(2), |mut b| {
            b.int_add(7);
            panic!("deliberate interruption before terminator")
        });
    }));
    let State::Pending(mut f) = f.state() else {
        panic!("unwound unfinished body")
    };
    f.block(Label(2)).unwrap().br(Label(1));
    let State::Complete(done) = f.state() else {
        panic!("unfinished after retry")
    };
    assert_eq!(done.0[&Label(1)].head.incoming.len(), 2);
    assert_eq!(done.0[&Label(2)].head.adds, [7]);
    #[cfg(after_tail)]
    {
        let mut f = Draft::<App>::new();
        let mut tail = f.block(start).unwrap().must_tail_call();
        tail.int_add(1);
    }
    #[cfg(twice)]
    {
        let mut f = Draft::<App>::new();
        let b = f.block(start).unwrap();
        b.ret();
        b.ret();
    }
    #[cfg(unfinished)]
    {
        let _ = Draft::<App>::new().print();
    }
    #[cfg(wrong_width)]
    {
        let mut f = Draft::<App>::new();
        f.block(start).unwrap().int_add(4_i64);
    }
    #[cfg(escape)]
    {
        let mut f = Draft::<App>::new();
        let _out = f.with_block(start, |b| b);
    }
}
// A named role can be shared by two drafts. This adapter seals each draft in a
// separate capture. No visitor receives two unbranded maps together.
struct Work<'id> {
    graph: Draft<Scoped<'id>>,
    seen: BTreeSet<Label>,
    queue: VecDeque<Label>,
}
type Visitor<'call> = dyn for<'id> FnMut(&mut Work<'id>) + 'call;
type Job = Box<dyn for<'call> FnMut(&'call mut Visitor<'call>)>;

fn bare_owner() -> impl for<'call> FnMut(&'call mut Visitor<'call>) {
    let mut work = Work {
        graph: Draft::new(),
        seen: BTreeSet::new(),
        queue: VecDeque::from([Label(0)]),
    };
    move |visit| visit(&mut work)
}
fn owner() -> Job {
    Box::new(bare_owner())
}
fn step(w: &mut Work<'_>, program: &[&str], reverse: bool) -> bool {
    while let Some(k) = if reverse {
        w.queue.pop_back()
    } else {
        w.queue.pop_front()
    } {
        if !w.seen.insert(k) {
            continue;
        }
        let op = lookup(program[k.0 as usize]);
        helper(&mut w.graph.block(k).unwrap(), 1);
        w.graph
            .with_block(k, |block| terminate(block, op, &mut w.queue))
            .unwrap();
        return true;
    }
    false
}
fn owned(
    mut job: impl for<'call> FnMut(&'call mut Visitor<'call>),
    program: &[&str],
    reverse: bool,
) -> String {
    loop {
        let mut more = false;
        job(&mut |w| more = step(w, program, reverse));
        if !more {
            break;
        }
    }
    // Print inside the final visit. The work is dropped on return.
    let mut output = String::new();
    job(&mut |w| {
        assert!(w.graph.open.is_empty() && w.graph.waiting.is_empty());
        output = print_bodies(&w.graph.done);
    });
    output
}
fn binding_controls() {
    let mut a = owner();
    let mut b = owner();
    a(&mut |w| w.graph.block(Label(0)).unwrap().br(Label(1)));
    #[cfg(sealed_leaf)]
    {
        b(&mut |w| w.graph.block(Label(0)).unwrap().br(Label(1)));
        a(&mut |x| {
            b(&mut |y| {
                let u = x.graph.waiting.get_mut(&Label(1)).unwrap();
                let v = y.graph.waiting.get_mut(&Label(1)).unwrap();
                if let (Incoming::From(l), Incoming::From(r)) = (&mut u[0], &mut v[0]) {
                    std::mem::swap(l, r);
                }
            })
        });
    }
    a(&mut |x| {
        b(&mut |y| {
            #[cfg(sealed_graph)]
            std::mem::swap(&mut x.graph, &mut y.graph);
            let mut u = x.graph.block(Label(1)).unwrap();
            let mut v = y.graph.block(Label(0)).unwrap();
            helper(&mut u, 11);
            helper(&mut v, 22);
            #[cfg(sealed_body)]
            std::mem::swap(&mut u.body, &mut v.body);
            #[cfg(sealed_done)]
            std::mem::swap(&mut u.done, &mut v.done);
            #[cfg(sealed_waiting)]
            std::mem::swap(&mut u.waiting, &mut v.waiting);
            u.ret();
            v.ret();
        });
    });
    a(&mut |x| assert_eq!(x.graph.done[&Label(1)].head.adds, [11]));
    b(&mut |y| assert_eq!(y.graph.done[&Label(0)].head.adds, [22]));
}

fn main() {
    binding_controls();
    #[cfg(scopes)]
    fresh(|mut a| {
        fresh(|mut b| {
            let mut x = a.block(Label(0)).unwrap();
            let mut y = b.block(Label(0)).unwrap();
            std::mem::swap(&mut x.body, &mut y.body);
        })
    });
    // Deliberately hostile internal control. No external API gives out these fields.
    // Model A's body is block 1. Model B's body is block 0 in another function.
    #[cfg(any(mix, unique, swap_done, swap_waiting))]
    {
        let mut a = Draft::<App>::new();
        #[cfg(mix)]
        type Other = App;
        #[cfg(not(mix))]
        #[derive(Default)]
        struct Other;
        let mut b = Draft::<Other>::new();
        a.block(Label(0)).unwrap().br(Label(1));
        let mut x = a.block(Label(1)).unwrap();
        let mut y = b.block(Label(0)).unwrap();
        #[cfg(any(mix, unique))]
        std::mem::swap(&mut x.body, &mut y.body);
        #[cfg(swap_waiting)]
        std::mem::swap(&mut x.waiting, &mut y.waiting);
        #[cfg(swap_done)]
        std::mem::swap(&mut x.done, &mut y.done);
        x.ret();
        y.ret();
        let State::Complete(wrong) = b.state() else {
            panic!("expected the negative control to slip through")
        };
        // A missing label is enough to falsify the completion claim.
        // Do not invoke the printer with dangling references.
        assert!(!wrong.0.contains_key(&Label(0)));
        eprintln!("False completion: missing b0");
    }
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    controls();
    std::panic::set_hook(hook);
    for (idx, line) in io::stdin().lock().lines().enumerate() {
        let input = line.unwrap();
        let program: Vec<_> = input.split_whitespace().collect();
        for rev in [false, true] {
            let direct = translation(Draft::<App>::new(), &program, false, rev);
            assert_eq!(direct, owned(owner(), &program, rev));
            assert_eq!(direct, owned(bare_owner(), &program, rev));
            assert_eq!(
                direct,
                translation(Draft::<App>::new(), &program, true, rev)
            );
            assert_eq!(direct, fresh(|f| translation(f, &program, true, rev)));
            println!(
                "; case {idx}_{}\n{direct}",
                if rev { "stack" } else { "queue" }
            );
        }
    }
}
