// Independent assertions, text oracle and time boundaries. No graph mutators in audit.
fn inspect(g: &Body, ordered: bool) -> Result<(usize, usize)> {
    let mut count = 0;
    let mut total = 0;
    let mut seen = vec![false; g.pool.len() * 2];
    let mut prev = 0;
    for i in 0..g.pool.len() {
        let id = pack(i)?;
        let r = match g.view(g.id(id)) {
            Err(Dead) => continue,
            o => o?,
        };
        let mut k = r.head;
        let mut earlier = 0;
        while k != 0 {
            let e = g.pool.read(k / 2)?.inputs[(k & 1) as usize];
            assert_eq!(e.def, id);
            assert_eq!(e.prev, earlier);
            if ordered && earlier != 0 {
                assert!(k < earlier)
            }
            assert!(!std::mem::replace(&mut seen[k as usize], true));
            earlier = k;
            k = e.next;
            total += 1;
        }
        if !matches!(r.op, Code::Arg | Code::Const) {
            if r.op != Code::More {
                count += 1;
            }
            #[cfg(ordered)]
            {
                assert_eq!(r.links[0], prev);
                if prev != 0 {
                    assert_eq!(g.pool.read(prev)?.links[1], id)
                }
                prev = id;
            }
        } else if r.op == Code::Const {
            assert_eq!(g.constants.get(&g.payload[&id]), Some(&id))
        }
    }
    #[cfg(ordered)]
    assert_eq!(prev, g.tail);
    for i in 0..g.pool.len() {
        let id = pack(i)?;
        if let Err(Dead) = g.view(g.id(id)) {
            assert!(!seen[i * 2] && !seen[i * 2 + 1]);
            continue;
        }
        let r = g.view(g.id(id))?;
        let arity = match r.op {
            Code::Arg | Code::Const | Code::Slot => 0,
            Code::Store | Code::Call | Code::Add => 2,
            _ => 1,
        };
        for j in 0..2 {
            assert_eq!(seen[2 * i + j], j < arity);
            if j < arity {
                let d = r.inputs[j].def;
                let op = g.view(g.id(d))?.op;
                assert!(d < id || op == Code::Const);
                match (r.op, j) {
                    (Code::Load, _) | (Code::Store, 1) => assert_eq!(op, Code::Field),
                    (Code::Field, _) => assert_eq!(op, Code::Slot),
                    _ => assert!(matches!(
                        op,
                        Code::Add | Code::Call | Code::Load | Code::Arg | Code::Const
                    )),
                }
            }
        }
    }
    Ok((count, total))
}
fn render(g: &Body, j: usize, text: &mut String) -> Result<()> {
    let w = g.width;
    writeln!(text, "define i{w} @f{j}(i{w} %0, i{w} %1) {{\nentry:").unwrap();
    let mut next = 0;
    let mut nums = vec![0; g.pool.len()];
    for i in 0..g.pool.len() {
        let id = pack(i)?;
        let r = match g.view(g.id(id)) {
            Err(Dead) => continue,
            o => o?,
        };
        let input = |text: &mut String, d: K| {
            if let Some(c) = g.payload.get(&d) {
                write!(text, "{c}").unwrap()
            } else {
                write!(text, "%{}", nums[d as usize]).unwrap()
            }
        };
        let a = r.inputs[0].def;
        let b = r.inputs[1].def;
        match r.op {
            Code::Arg => {
                nums[i] = next;
                next += 1;
                continue;
            }
            Code::Const | Code::Gone | Code::More => continue,
            Code::Store => {
                write!(text, "  store i{w} ").unwrap();
                input(text, a);
                text.push_str(", ptr ");
                input(text, b);
                text.push('\n');
                continue;
            }
            Code::Ret => {
                write!(text, "  ret i{w} ").unwrap();
                input(text, a);
                text.push('\n');
                continue;
            }
            _ => {}
        }
        write!(text, "  %{next} = ").unwrap();
        match r.op {
            Code::Slot => write!(text, "alloca {{ i32, {{ i8, i{w} }} }}").unwrap(),
            Code::Field => {
                write!(text, "getelementptr {{ i32, {{ i8, i{w} }} }}, ptr ").unwrap();
                input(text, a);
                text.push_str(", i32 0, i32 1, i32 1")
            }
            Code::Load => {
                write!(text, "load i{w}, ptr ").unwrap();
                input(text, a)
            }
            Code::Add => {
                write!(text, "add i{w} ").unwrap();
                input(text, a);
                text.push_str(", ");
                input(text, b)
            }
            Code::Call => {
                let extra = g.pool.read(id + 1)?;
                assert_eq!(extra.op, Code::More);
                write!(text, "call i64 @mix(i64 ").unwrap();
                input(text, a);
                text.push_str(", i64 ");
                input(text, b);
                text.push_str(", i64 ");
                input(text, extra.inputs[0].def);
                text.push(')')
            }
            _ => panic!("harness"),
        }
        text.push('\n');
        nums[i] = next;
        next += 1;
    }
    text.push_str("}\n");
    Ok(())
}
fn decline<'p>(_: Num<'p>, _: Num<'p>) -> Option<Num<'p>> {
    None
}
fn bench(s: &str, n: usize, groups: usize, chunk: usize, out: Option<&str>) -> Result<Trace> {
    let t0 = tick();
    let mut app = Vec::new();
    for _ in 0..groups {
        let mut g = Body::new(if s == "narrow" { 37 } else { 64 })?;
        if s == "callback" {
            g.folder = Some(std::hint::black_box(decline))
        }
        let (a, v) = (g.id(0), g.id(1));
        app.push((g, a, v))
    }
    let t1 = tick();
    for start in (0..n).step_by(chunk) {
        for (g, a, v) in &mut app {
            if s == "churn" {
                for _ in start..(start + chunk).min(n) {
                    let id = g.visit(|mut b| {
                        let x = b.resolve(*a)?;
                        let y = b.resolve(*v)?;
                        let z = b.add(x, y)?;
                        Ok(b.keep(z))
                    })?;
                    let t = g.snapshot()?;
                    g.change(t, id, Some(*a))?;
                    let t = g.snapshot()?;
                    g.change(t, id, None)?;
                }
                continue;
            }
            (*a, *v) = g.visit(|mut b| {
                let x = b.resolve(b.g.id(0))?;
                let mut left = b.resolve(*a)?;
                let mut y = b.resolve(*v)?;
                let range = start..(start + chunk).min(n);
                match s {
                    "high" | "narrow" | "callback" => {
                        for _ in range {
                            y = b.add(x, y)?
                        }
                    }
                    "bounded" => {
                        for _ in range {
                            let z = b.add(left, y)?;
                            left = y;
                            y = z
                        }
                    }
                    "repeat" => {
                        for _ in range {
                            y = b.add(y, y)?
                        }
                    }
                    "literal" => {
                        for i in range {
                            let c = b.literal((i + 1) as i64)?;
                            y = b.add(y, c)?
                        }
                    }
                    "fold" => {
                        for i in range {
                            let c = b.literal((i + 1) as i64)?;
                            let d = b.literal(7)?;
                            y = b.add(c, d)?
                        }
                    }
                    "notes" => {
                        for i in range {
                            y = b.add(x, y)?;
                            b.record(y, format!("line{i}"), i)?
                        }
                    }
                    "bind" => {
                        for _ in range {
                            y = b.add(x, y)?;
                            b.assign(3, y)?
                        }
                    }
                    "mixed" => {
                        let base = b.slot()?;
                        let ptr = b.field(base)?;
                        for _ in range {
                            b.store(y, ptr)?;
                            let old = b.load(ptr)?;
                            y = b.call3(old, x, x)?;
                        }
                    }
                    _ => panic!("unsupported harness case"),
                }
                Ok((b.keep(left), b.keep(y)))
            })?;
        }
    }
    let t2 = tick();
    for (g, _, v) in &mut app {
        g.visit(|b| {
            let r = b.resolve(*v)?;
            b.ret(r)
        })?;
    }
    let t3 = tick();
    let mut uses = 0;
    let mut count = 0;
    for (g, _, _) in &app {
        uses += g.uses(0)?;
        for i in 0..g.pool.len() {
            match g.view(g.id(pack(i)?)) {
                Err(Dead) => continue,
                Ok(r) if matches!(r.op, Code::Arg | Code::Const | Code::More) => continue,
                other => {
                    other?;
                    count += 1
                }
            }
        }
    }
    let t4 = tick();
    let mut audited = 0;
    for (g, _, _) in &app {
        audited += inspect(g, true)?.0;
    }
    assert_eq!(count, audited);
    let t5 = tick();
    let mut text = String::new();
    if s == "mixed" {
        text.push_str("define i64 @mix(i64 %a,i64 %b,i64 %c){\n %d=add i64 %a,%b\n %e=add i64 %d,%c\n ret i64 %e\n}\n")
    }
    for (j, (g, _, _)) in app.iter().enumerate() {
        if j != 0 {
            text.push('\n')
        }
        render(g, j, &mut text)?
    }
    let bytes = std::hint::black_box(&text).len();
    let t6 = tick();
    if let Some(f) = out {
        std::fs::write(f, &text).unwrap()
    }
    drop(text);
    drop(app);
    let t7 = tick();
    Ok(Trace {
        phases: [t0, t1, t2, t3, t4, t5, t6, t7],
        count,
        uses,
        bytes,
    })
}
fn main() {
    eprintln!(
        "row {} align {} edge {} graph {} id {} local {}",
        size_of::<Row>(),
        align_of::<Row>(),
        size_of::<Edge>(),
        size_of::<Body>(),
        size_of::<Id>(),
        size_of::<Num>()
    );
    serve(|s, n, g, c, o| bench(s, n, g, c, o).unwrap())
}
