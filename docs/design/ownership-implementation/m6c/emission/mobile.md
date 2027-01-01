# LLVMKit on a phone

![The Rust builder adds two i64 arguments and returns their sum. The emitted LLVM function contains an add and a ret.](llvmkit-sum.png)

[Read the recommendation](recommendation.md) · [Browse instructions](reference.md) · [Full PDF](llvmkit-emission.pdf)

## Rust and emitted LLVM IR

Tap **Rust** or **LLVM IR** under any example. The source and output come from the [experimental handout at e36aadf8](https://github.com/r3bb1t/llvmkit/commit/e36aadf89638a0abb955433e7a40d1735794da20). The prototype tests the proposed interface. Production writes still have real failure paths.

### Integer, floating and void returns

The first function adds its arguments. The next negates a floating-point value. The last returns void. Each path returns the same module builder to the loop.

<details>
<summary>Rust · signatures.rs</summary>

```rust
//! Select the signature in Rust, keep the same module on every path.
#![forbid(unsafe_code)]
use emission::*;
use llvmkit_ir::FunctionSignature;

fn return_value<'v, C, S: FunctionSignature>(b: Block<'v, C, S>, v: Value<'v, S::Ret>) -> C
where
    S::Ret: Shape,
{
    b.ret(v)
}
fn twice<'v, C, S>(b: &mut Block<'v, C, S>, x: Int<'v>) -> Int<'v> {
    b.int_mul(x, 2i64)
}
enum Item {
    Sum,
    Negate,
    Consume,
}
fn build_function(module: ModuleBuilder<'_>, d: Declaration, item: Item) -> ModuleBuilder<'_> {
    match item {
        Item::Sum => {
            make_guard!(identity);
            let function = module.add_function(d.typed::<fn(i64, i64) -> i64>(), identity);
            let mut entry = function.append_block();
            let (x, y) = entry.params();
            let sum = entry.int_add(x, y);
            return_value(entry, sum)
        }
        Item::Negate => module.define(d.typed::<fn(f64) -> f64>(), |f| {
            let mut fp = f.append_block();
            let (x,) = fp.params();
            let opposite = fp.fneg(x);
            return_value(fp, opposite)
        }),
        Item::Consume => module.define(d.typed::<fn(i64)>(), |f| {
            let mut sink = f.append_block();
            let (x,) = sink.params();
            let offset = sink.alloca::<i64>();
            let result = twice(&mut sink, x);
            sink.store(result, offset);
            sink.ret_void()
        }),
    }
}
fn main() {
    let mut storage = Storage::default();
    let mut module = storage.module().unwrap();
    let n = std::env::args()
        .nth(1)
        .map_or(6, |s| s.parse::<u32>().unwrap());
    for i in 0..n {
        let item = match i % 3 {
            0 => Item::Sum,
            1 => Item::Negate,
            _ => Item::Consume,
        };
        module = build_function(module, Declaration(i), item);
    }
    let ir = module.ir();
    assert_eq!(ir.matches("define ").count(), n as usize);
    if n >= 3 {
        assert!(ir.contains("define i64 @f0_0(i64 %x, i64 %y)"));
        assert!(ir.contains("ret double %v0") && ir.contains("ret void"));
    }
    println!("; case mixed\n{ir}");
}
```

</details>

<details>
<summary>LLVM IR</summary>

```llvm
; case mixed
define i64 @f0_0(i64 %x, i64 %y) {
entry:
  %v0 = add i64 %x, %y
  ret i64 %v0
}
define double @f1_1(double %x) {
entry:
  %v0 = fneg double %x
  ret double %v0
}
define void @f2_2(i64 %x) {
entry:
  %v0 = alloca i64, align 8
  %v1 = mul i64 %x, 2
  store i64 %v1, ptr %v0, align 8
  ret void
}
```

</details>

### Load, add and store

The field selector gives the address its type. Follow the two calls to `advance` through the loads, adds and stores.

<details>
<summary>Rust · memory.rs</summary>

```rust
//! Persistent identities and a composed update. This is a compile/verify fixture.
#![forbid(unsafe_code)]
use emission::*;

fn advance<'f, C>(entry: &mut Block<'f, C>, offset: Address<'f, i64>) -> Int<'f> {
    let old = entry.load(offset);
    let next = entry.int_add(old, 4i64);
    entry.store(next, offset);
    next
}
fn record<C>(mut entry: Block<'_, C>) -> C {
    let (x, y, condition) = entry.params();
    let page = entry.alloca::<Page>();
    let header = entry.field_gep(page, PageFields::HEADER);
    let offset = entry.field_gep(header, RecordFields::OFFSET);
    let count = entry.field_gep(header, RecordFields::COUNT);
    entry.store(1i32, count);
    entry.store(x, offset);
    let _ = advance(&mut entry, offset);
    let value = entry.with(|b| advance(b, offset));
    let aggregate = entry.load(header);
    let updated = entry.insert_value(aggregate, value, RecordFields::OFFSET);
    let extracted = entry.extract_value(updated, RecordFields::OFFSET);
    let counters = entry.field_gep(page, PageFields::COUNTERS);
    let index = entry.select(condition, entry.int_value(1), entry.int_value(2));
    let slot = entry.array_gep(counters, index);
    let interpreted = entry.interpret::<i64>(slot.pointer());
    entry.store(extracted, interpreted);
    let reread = entry.load(interpreted);
    assert!(entry.field_at(header, 9).is_err());
    let RecordField::Offset(dynamic) = entry.field_at(header, 1).unwrap() else {
        panic!("fixture field")
    };
    entry.atomic_store(reread, dynamic, AtomicStoreOrdering::Release);
    let current = entry.atomic_load(offset, AtomicLoadOrdering::Acquire);
    let before = entry.atomic_add(offset, y, AtomicRmwOrdering::Monotonic);
    let pair = entry.cmpxchg(
        offset,
        before,
        current,
        CmpXchgSuccessOrdering::AcquireRelease,
        CmpXchgFailureOrdering::Acquire,
    );
    let success = entry.extract_success(pair);
    let original = entry.extract_old(pair);
    entry.fence(FenceOrdering::SequentiallyConsistent);
    let result = entry.select(success, original, current);
    entry.ret(result)
}

struct Saved {
    last: Id<i64>,
}
fn save(blocks: &mut Blocks, n: &BlockId) -> Saved {
    make_guard!(visit);
    let mut b = blocks.open(n, visit).unwrap();
    let x = b.params().0;
    let v = b.int_add(x, 1i64);
    Saved { last: b.id(v) }
}
fn main() {
    let mut store = Storage::default();
    let module = store
        .module()
        .unwrap()
        .define(Declaration(2), |f| record(f.append_block()));
    let text = module.ir();
    assert_eq!(text.matches("add i64 ").count(), 2);
    assert_eq!(text.matches("getelementptr ").count(), 6);
    assert!(text.contains("cmpxchg ptr") && text.contains("acq_rel acquire"));
    println!("; case memory\n{text}");

    let mut blocks = Blocks::default();
    let label = blocks.discover();
    let saved = save(&mut blocks, &label);
    let mut unrelated = Blocks::default();
    let _ = unrelated.discover();
    make_guard!(different_owner);
    assert!(unrelated.open(&label, different_owner).is_none());
    let other = blocks.discover();
    make_guard!(foreign);
    let mut different = blocks.open(&other, foreign).unwrap();
    assert!(matches!(different.admit(&saved.last), Err(WrongBlock)));
    make_guard!(again);
    let mut reopened = blocks.open(&label, again).unwrap();
    let current = reopened.admit(&saved.last).unwrap();
    let a = reopened.int_add(current, 1i64);
    let b = reopened.int_mul(a, 2i64);
    assert!(reopened.ret(b).ir().contains("mul i64 %v1, 2"));
}
```

</details>

<details>
<summary>LLVM IR</summary>

```llvm
; case memory
define i64 @f2_0(i64 %x, i64 %y, i1 %cond) {
entry:
  %v0 = alloca {{i32, i64}, [4 x i64]}, align 8
  %v1 = getelementptr {{i32, i64}, [4 x i64]}, ptr %v0, i32 0, i32 0
  %v2 = getelementptr {i32, i64}, ptr %v1, i32 0, i32 1
  %v3 = getelementptr {i32, i64}, ptr %v1, i32 0, i32 0
  store i32 1, ptr %v3, align 4
  store i64 %x, ptr %v2, align 8
  %v6 = load i64, ptr %v2, align 8
  %v7 = add i64 %v6, 4
  store i64 %v7, ptr %v2, align 8
  %v9 = load i64, ptr %v2, align 8
  %v10 = add i64 %v9, 4
  store i64 %v10, ptr %v2, align 8
  %v12 = load {i32, i64}, ptr %v1, align 8
  %v13 = insertvalue {i32, i64} %v12, i64 %v10, 1
  %v14 = extractvalue {i32, i64} %v13, 1
  %v15 = getelementptr {{i32, i64}, [4 x i64]}, ptr %v0, i32 0, i32 1
  %v16 = select i1 %cond, i64 1, i64 2
  %v17 = getelementptr [4 x i64], ptr %v15, i32 0, i64 %v16
  store i64 %v14, ptr %v17, align 1
  %v19 = load i64, ptr %v17, align 1
  %v20 = getelementptr {i32, i64}, ptr %v1, i32 0, i32 1
  store atomic i64 %v19, ptr %v20 release, align 8
  %v22 = load atomic i64, ptr %v2 acquire, align 8
  %v23 = atomicrmw add ptr %v2, i64 %y monotonic, align 8
  %v24 = cmpxchg ptr %v2, i64 %v23, i64 %v22 acq_rel acquire, align 8
  %v25 = extractvalue {i64, i1} %v24, 1
  %v26 = extractvalue {i64, i1} %v24, 0
  fence seq_cst
  %v28 = select i1 %v25, i64 %v26, i64 %v22
  ret i64 %v28
}
```

</details>

### Expressions and folding

The literal sum 40 + 2 folds to 42. The addition involving an argument emits an instruction. Both paths return usable values.

<details>
<summary>Rust · arithmetic.rs</summary>

```rust
//! Shape, folding and helper probes from outside the library.
#![forbid(unsafe_code)]
use emission::*;

fn twice<'f, C>(block: &mut Block<'f, C>, v: Int<'f>) -> Int<'f> {
    block.int_mul(v, 2i64)
}
fn choose<'f, C, T: Integer>(
    block: &mut Block<'f, C>,
    x: Value<'f, T>,
    y: Value<'f, T>,
) -> Value<'f, T> {
    let c = block.icmp(IntPredicate::Slt, x, y);
    block.select(c, x, y)
}
fn arithmetic<C>(mut entry: Block<'_, C>) -> C {
    let (x, y, cond) = entry.params();
    let a = entry.int_add(x, y);
    let b = twice(&mut entry, a);
    let c = entry.with(|w| w.int_add(a, b));

    let wide = entry.zext::<Width<137>>(c);
    let total = entry.int_add(wide, wide);
    let narrow = entry.trunc::<i64>(total);
    let score = entry.sitofp::<f64>(narrow);
    let negative = entry.fneg(score);
    let offset = entry.fp_add(negative, 0.25f64);
    let test = entry.fcmp(FloatPredicate::Olt, score, offset);
    let selected = entry.select(test, narrow, c);

    let seed = entry.poison::<Vector<i64, Len<4>>>();
    let fixed = entry.insert_element(seed, x, 0);
    let splat = entry.shuffle_zero(fixed, fixed, Len::<2>);
    let lane = entry.extract_element(splat, 1);
    let result = choose(&mut entry, selected, lane);

    let initial = entry.poison::<Vector<i64, ScalableLen<4>>>();
    let vector = entry.insert_element(initial, y, 0);
    let broadcast = entry.shuffle_zero(vector, vector, ScalableLen::<4>);
    let added = entry.int_add(broadcast, broadcast);
    let smaller = choose(&mut entry, added, broadcast);
    let first = entry.extract_element(smaller, 0);

    let report = entry.int_add_with(40i64, 2i64, AddOptions::default().named("unused"));
    let Emission::Reused(answer) = report else {
        panic!("fixture requires folding")
    };
    assert_eq!(answer.as_constant_int(), Some(42));
    let named = entry.int_add_named(result, answer, "sum");
    let added = entry.int_add_with(first, named, AddOptions::default().nsw());
    let Emission::Inserted(add) = added else {
        panic!("fixture requires insertion")
    };
    let output = entry.select(cond, add.result(), named);
    entry.ret(output)
}
fn literals<C>(mut e: Block<'_, C>) -> C {
    let x = e.params().0;
    let rhs = e.int_add(x, 4);
    let lhs = e.int_add(4, x);
    let predicted: Int<'_> = e.int_add(4, 5);
    let defaulted = e.int_add(4, 5);
    let result = e.int_add(lhs, rhs);
    let _ = (predicted, defaulted);
    e.ret(result)
}
fn main() {
    let mut fixture = Storage::default();
    make_guard!(literal);
    let literal_ir = literals(
        fixture
            .module()
            .unwrap()
            .add_function(Declaration(0), literal)
            .append_block(),
    )
    .ir();
    assert!(literal_ir.contains("add i32 4, 5"));
    assert!(literal_ir.contains("add i64 4, %x") && literal_ir.contains("add i64 %x, 4"));
    println!("; case literals\n{literal_ir}");
    let mut one = Storage::default();
    make_guard!(id);
    let f = one.module().unwrap().add_function(Declaration(0), id);
    let text = arithmetic(f.append_block()).ir();
    let mut two = Storage::default();
    let scoped = two
        .module()
        .unwrap()
        .define(Declaration(0), |f| arithmetic(f.append_block()));
    assert_eq!(text, scoped.ir());
    for part in [
        "zext i64",
        "add i137",
        "add nsw i64",
        "<vscale x 4 x i1>",
        "<2 x i64>",
        ", 42",
    ] {
        assert!(text.contains(part), "{part}");
    }
    assert!(!text.contains("add i64 40, 2"));
    println!("; case arithmetic\n{text}");
}
```

</details>

<details>
<summary>LLVM IR</summary>

```llvm
; case literals
define i64 @f0_0(i64 %x, i64 %y, i1 %cond) {
entry:
  %v0 = add i64 %x, 4
  %v1 = add i64 4, %x
  %v2 = add i32 4, 5
  %v3 = add i64 %v1, %v0
  ret i64 %v3
}

; case arithmetic
define i64 @f0_0(i64 %x, i64 %y, i1 %cond) {
entry:
  %v0 = add i64 %x, %y
  %v1 = mul i64 %v0, 2
  %v2 = add i64 %v0, %v1
  %v3 = zext i64 %v2 to i137
  %v4 = add i137 %v3, %v3
  %v5 = trunc i137 %v4 to i64
  %v6 = sitofp i64 %v5 to double
  %v7 = fneg double %v6
  %v8 = fadd double %v7, 0x3FD0000000000000
  %v9 = fcmp olt double %v6, %v8
  %v10 = select i1 %v9, i64 %v5, i64 %v2
  %v11 = insertelement <4 x i64> poison, i64 %x, i32 0
  %v12 = shufflevector <4 x i64> %v11, <4 x i64> %v11, <2 x i32> zeroinitializer
  %v13 = extractelement <2 x i64> %v12, i32 1
  %v14 = icmp slt i64 %v10, %v13
  %v15 = select i1 %v14, i64 %v10, i64 %v13
  %v16 = insertelement <vscale x 4 x i64> poison, i64 %y, i32 0
  %v17 = shufflevector <vscale x 4 x i64> %v16, <vscale x 4 x i64> %v16, <vscale x 4 x i32> zeroinitializer
  %v18 = add <vscale x 4 x i64> %v17, %v17
  %v19 = icmp slt <vscale x 4 x i64> %v18, %v17
  %v20 = select <vscale x 4 x i1> %v19, <vscale x 4 x i64> %v18, <vscale x 4 x i64> %v17
  %v21 = extractelement <vscale x 4 x i64> %v20, i32 0
  %".22.\73\75\6D" = add i64 %v15, 42
  %v23 = add nsw i64 %v21, %".22.\73\75\6D"
  %v24 = select i1 %cond, i64 %v23, i64 %".22.\73\75\6D"
  ret i64 %v24
}
```

</details>

### PHIs, switches and calls

The left arm supplies the call result. The right arm supplies twice the input. The PHI picks the value from the arm that actually ran, even though the builder visited the join before the right arm.

<details>
<summary>Rust · flow.rs</summary>

```rust
//! A dynamic branch table and a late PHI predecessor. Only the driver chooses control flow.
#![forbid(unsafe_code)]
use emission::*;

fn build(mut f: Flow<'_, '_>, use_switch: bool) {
    let entry = f.entry();
    let left = f.arm(Arm::Left);
    let right = f.arm(Arm::Right);
    let join = f.join();
    let callee = f.binary();
    let tail = f.next_function();
    make_guard!(visit);
    let b = f.block(entry, visit).unwrap();
    let (x, _, c) = b.params();
    if use_switch {
        let Err((b, DuplicateCase(7))) = b.switch(x, left, [(7, right), (7, left)]) else {
            panic!("duplicate")
        };
        assert!(b.switch(x, left, [(7, right), (9, right)]).is_ok());
    } else {
        b.cond_br(c, left, right);
    }
    f.with_block(left, |mut a| {
        let (x, y, _) = a.params();
        let sum = a.call(callee, (x, y));
        a.br(join, sum);
    })
    .unwrap();
    f.with_block(join, |mut exit| {
        let input = exit.parameter();
        let value = exit.int_add(input, 4i64);
        let (_, y, c) = exit.params();
        exit.musttail_ret(tail, (value, y, c));
    })
    .unwrap();
    // A new incoming edge can arrive after the destination's return.
    make_guard!(other);
    let mut b = f.block(right, other).unwrap();
    let (_, y, _) = b.params();
    let twice = b.int_mul(y, 2i64);
    b.br(join, twice);
}
fn main() {
    for flag in [false, true] {
        let mut storage = FunctionStorage::default();
        storage.scope(|f| build(f, flag));
        let ir = storage.completed().unwrap().ir();
        assert!(ir.contains("%input = phi i64 [ %lv0, %left ], [ %rv0, %right ]"));
        assert!(ir.contains("musttail call") && ir.contains("ret i64 %tail"));
        println!("; case flow_{flag}\n{ir}");
    }
    let mut storage = FunctionStorage::default();
    make_guard!(owner);
    let mut f = storage.open(owner);
    let entry = f.entry();
    f.with_block(entry, |mut b| {
        let x = b.params().0;
        b.int_add(x, 1i64);
        // Return early. The ordinary example separately exercises mem::forget.
    })
    .unwrap();
    assert!(storage.completed().is_none());
}
```

</details>

<details>
<summary>LLVM IR</summary>

```llvm
; case flow_false
declare i64 @binary(i64, i64)
declare i64 @next(i64, i64, i1)
define i64 @run(i64 %x, i64 %y, i1 %cond) {
entry:
  br i1 %cond, label %left, label %right
left:
  %lv0 = call i64 @binary(i64 %x, i64 %y)
  br label %join
right:
  %rv0 = mul i64 %y, 2
  br label %join
join:
  %input = phi i64 [ %lv0, %left ], [ %rv0, %right ]
  %jv0 = add i64 %input, 4
  %tail = musttail call i64 @next(i64 %jv0, i64 %y, i1 %cond)
  ret i64 %tail
}

; case flow_true
declare i64 @binary(i64, i64)
declare i64 @next(i64, i64, i1)
define i64 @run(i64 %x, i64 %y, i1 %cond) {
entry:
  switch i64 %x, label %left [
    i64 7, label %right
    i64 9, label %right
  ]
left:
  %lv0 = call i64 @binary(i64 %x, i64 %y)
  br label %join
right:
  %rv0 = mul i64 %y, 2
  br label %join
join:
  %input = phi i64 [ %lv0, %left ], [ %rv0, %right ]
  %jv0 = add i64 %input, 4
  %tail = musttail call i64 @next(i64 %jv0, i64 %y, i1 %cond)
  ret i64 %tail
}
```

</details>

### A runtime integer width

The caller establishes equal widths once. The same arithmetic helper then works with a static integer or a matched pair of runtime integers.

<details>
<summary>Rust · width.rs</summary>

```rust
//! The operation body knows nothing about the origin of its shape.
#![forbid(unsafe_code)]
use emission::*;

fn combine<'f, C, T: Arithmetic>(
    e: &mut Block<'f, C>,
    x: Value<'f, T>,
    y: Value<'f, T>,
) -> Value<'f, T> {
    let a = e.int_add(x, y);
    e.int_mul(a, x)
}
fn calculate<C>(mut entry: Block<'_, C>, n: u32) -> C {
    let (x, y, _) = entry.params();
    let base = combine(&mut entry, x, y);
    assert!(matches!(
        entry.zext_to(base, 64),
        Err(WidthError::Invalid(64))
    ));
    let a = entry.zext_to(base, n).unwrap();
    let b = entry.zext_to(y, n).unwrap();
    let wrong = entry.zext_to(y, if n == 65 { 66 } else { 65 }).unwrap();
    assert!(matches!(
        entry.with_same_width(a, wrong, |_, _, _| unreachable!()),
        Err(WidthError::Mismatch(..))
    ));
    make_guard!(width);
    let (l, r) = entry.match_width(a, b, width).unwrap();
    let combined = combine(&mut entry, l, r);
    let part = entry.low_word(combined);
    let rest = entry
        .with_same_width(a, b, |w, i, j| {
            let product = combine(w, i, j);
            w.low_word(product)
        })
        .unwrap();
    let result = entry.int_add(part, rest);
    entry.ret(result)
}
struct Pair(Id<Runtime>, Id<Runtime>);
fn save(blocks: &mut Blocks, label: &BlockId, n: u32) -> Pair {
    make_guard!(visit);
    let mut b = blocks.open(label, visit).unwrap();
    let (x, y, _) = b.params();
    let a = b.zext_to(x, n).unwrap();
    let c = b.zext_to(y, n).unwrap();
    Pair(b.id(a), b.id(c))
}
fn main() {
    let bits = std::env::args().nth(1).map_or(137, |s| s.parse().unwrap());
    let mut storage = Storage::default();
    let m = storage
        .module()
        .unwrap()
        .define(Declaration(12), |f| calculate(f.append_block(), bits));
    let ir = m.ir();
    assert_eq!(ir.matches(&format!("mul i{bits} ")).count(), 2);
    assert_eq!(ir.matches("zext i64").count(), 3);
    println!("; case width\n{ir}");
    let mut blocks = Blocks::default();
    let label = blocks.discover();
    let saved = save(&mut blocks, &label, bits);
    make_guard!(later);
    let mut b = blocks.open(&label, later).unwrap();
    let x = b.admit(&saved.0).unwrap();
    let y = b.admit(&saved.1).unwrap();
    let answer = b
        .with_same_width(x, y, |w, l, r| {
            let t = combine(w, l, r);
            w.low_word(t)
        })
        .unwrap();
    assert!(b.ret(answer).ir().contains(&format!("add i{bits} ")));
}
```

</details>

<details>
<summary>LLVM IR</summary>

```llvm
; case width
define i64 @f12_0(i64 %x, i64 %y, i1 %cond) {
entry:
  %v0 = add i64 %x, %y
  %v1 = mul i64 %v0, %x
  %v2 = zext i64 %v1 to i137
  %v3 = zext i64 %y to i137
  %v4 = zext i64 %y to i65
  %v5 = add i137 %v2, %v3
  %v6 = mul i137 %v5, %v2
  %v7 = trunc i137 %v6 to i64
  %v8 = add i137 %v2, %v3
  %v9 = mul i137 %v8, %v2
  %v10 = trunc i137 %v9 to i64
  %v11 = add i64 %v7, %v10
  ret i64 %v11
}
```

</details>

### An application-owned algorithm

An application owns the state and runs the same arithmetic algorithm with either a native backend or the IR writer.

<details>
<summary>Rust · application.rs</summary>

```rust
//! An application owns its input program and supplies arithmetic.
#![forbid(unsafe_code)]
use emission::*;
use std::panic::{AssertUnwindSafe, catch_unwind};

trait Math {
    type Word: Copy;
    fn add(&mut self, x: Self::Word, y: Self::Word) -> Self::Word;
    fn scale(&mut self, x: Self::Word, k: i64) -> Self::Word;
}
struct Native;
impl Math for Native {
    type Word = i64;
    fn add(&mut self, x: i64, y: i64) -> i64 {
        x.wrapping_add(y)
    }
    fn scale(&mut self, x: i64, k: i64) -> i64 {
        x.wrapping_mul(k)
    }
}
impl<'v, C> Math for Block<'v, C> {
    type Word = Int<'v>;
    fn add(&mut self, x: Int<'v>, y: Int<'v>) -> Int<'v> {
        self.int_add(x, y)
    }
    fn scale(&mut self, x: Int<'v>, k: i64) -> Int<'v> {
        self.int_mul(x, k)
    }
}
struct State<T> {
    total: T,
    increment: T,
}
impl<T: Copy> State<T> {
    fn current(&self) -> T {
        self.total
    }
    fn update(&mut self, x: T) {
        self.total = x
    }
}
fn step<M: Math>(m: &mut M, state: &mut State<M::Word>, factor: i64) {
    let value = m.add(state.current(), state.increment);
    let next = m.scale(value, factor);
    state.update(next);
}
struct Program(Vec<i64>);
impl Program {
    fn evaluate<M: Math>(&self, m: &mut M, x: M::Word, y: M::Word) -> M::Word {
        let mut state = State {
            total: x,
            increment: y,
        };
        for &factor in &self.0 {
            step(m, &mut state, factor)
        }
        state.current()
    }
}
fn build_function(module: ModuleBuilder<'_>, d: Declaration) -> ModuleBuilder<'_> {
    let program = if d.0.is_multiple_of(2) {
        Program(vec![2, 3])
    } else {
        Program(vec![5])
    };
    module.define(d, |f| {
        let mut entry = f.append_block();
        let (x, y, _) = entry.params();
        let a = program.evaluate(&mut entry, x, y);
        let b = entry.int_mul(a, 2i64);
        let c = entry.int_add(a, b);
        entry.ret(c)
    })
}
fn interrupt<C>(mut b: Block<'_, C>) -> C {
    let (x, y, _) = b.params();
    b.int_add(x, y);
    panic!("injected application failure after a complete instruction")
}
fn main() {
    assert_eq!(Program(vec![2, 3]).evaluate(&mut Native, 1, 2), 24);
    let mut storage = Storage::default();
    let mut module = storage.module().unwrap();
    let n = std::env::args().nth(1).map_or(4, |s| s.parse().unwrap());
    let declarations = (0..n).map(Declaration);
    for d in declarations {
        module = build_function(module, d);
    }
    let ir = module.ir();
    assert_eq!(ir.matches("ret i64").count(), n as usize);
    println!("; case application\n{ir}");

    let mut abandoned = Storage::default();
    let failed = catch_unwind(AssertUnwindSafe(|| {
        abandoned
            .module()
            .unwrap()
            .define(Declaration(0), |f| interrupt(f.append_block()));
    }));
    assert!(failed.is_err());
    assert_eq!(abandoned.active_len(), 1);
    assert!(abandoned.module().is_err());
}
```

</details>

<details>
<summary>LLVM IR</summary>

```llvm
; case application
define i64 @f0_0(i64 %x, i64 %y, i1 %cond) {
entry:
  %v0 = add i64 %x, %y
  %v1 = mul i64 %v0, 2
  %v2 = add i64 %v1, %y
  %v3 = mul i64 %v2, 3
  %v4 = mul i64 %v3, 2
  %v5 = add i64 %v3, %v4
  ret i64 %v5
}
define i64 @f1_1(i64 %x, i64 %y, i1 %cond) {
entry:
  %v0 = add i64 %x, %y
  %v1 = mul i64 %v0, 5
  %v2 = mul i64 %v1, 2
  %v3 = add i64 %v1, %v2
  ret i64 %v3
}
```

</details>

### One helper, different parents

The helper ends a sole block, a branch arm or a discovered block. Rust infers which object the caller gets back.

<details>
<summary>Rust · completion.rs</summary>

```rust
//! External caller. No terms for construction history in application state.
#![forbid(unsafe_code)]
use emission::*;
struct Batch {
    work: Vec<Declaration>,
    scale: i64,
}

fn adjust<'f, C>(b: &mut Block<'f, C>, v: Int<'f>, n: i64) -> Int<'f> {
    b.int_add(v, n)
}
fn end<C>(mut b: Block<'_, C>, n: i64) -> C {
    let (x, y, _) = b.params();
    let sum = b.int_add(x, y);
    let adjusted = b.with(|w| adjust(w, sum, n));
    b.ret(adjusted)
}
fn build_function(module: ModuleBuilder<'_>, declaration: Declaration) -> ModuleBuilder<'_> {
    make_guard!(function);
    let f = module.add_function(declaration, function);
    if declaration.0.is_multiple_of(2) {
        end(f.append_block(), 4)
    } else {
        make_guard!(yes);
        make_guard!(no);
        let c = f.condition();
        let left = f.cond_br(c, yes, no);
        let right = end(left, 2);
        end(right, 3)
    }
}
impl Batch {
    fn apply<'a>(&self, mut module: ModuleBuilder<'a>) -> ModuleBuilder<'a> {
        for &d in &self.work {
            module = build_function(module, d);
        }
        module.define(Declaration(90), |f| end(f.append_block(), self.scale))
    }
}
fn main() {
    let n = std::env::args()
        .nth(1)
        .map_or(12, |s| s.parse().expect("fixture count"));
    let mut s = Storage::default();
    let batch = Batch {
        work: (0..n).map(Declaration).collect(),
        scale: 8,
    };
    let module = batch.apply(s.module().unwrap());
    let ir = module.ir();
    assert_eq!(ir.matches("define ").count(), n as usize + 1);
    println!("; case repeated\n{ir}");
    let mut blocks = Blocks::default();
    for _ in 0..n {
        let label = blocks.discover();
        make_guard!(visit);
        let block = blocks.open(&label, visit).unwrap();
        let closed = end(block, 4);
        assert!(closed.ir().contains("ret i64"));
        make_guard!(later);
        assert!(blocks.open(&label, later).is_none());
    }
    let mut other = Storage::default();
    make_guard!(id);
    let mut b = other
        .module()
        .unwrap()
        .add_function(Declaration(0), id)
        .append_block();
    let x = b.params().0;
    b.int_add(x, 4i64);
    // An application wrapper with a real destructor. Forgetting it skips
    // cleanup, even though the block itself needs no Drop implementation.
    struct Wrapper<'a, B>(B, &'a std::cell::Cell<bool>);
    impl<B> Drop for Wrapper<'_, B> {
        fn drop(&mut self) {
            self.1.set(true);
        }
    }
    let cleaned = std::cell::Cell::new(false);
    std::mem::forget(Wrapper(b, &cleaned));
    assert!(!cleaned.get());
    assert_eq!(other.active_len(), 1);
    assert!(other.module().is_err());
}
```

</details>

<details>
<summary>LLVM IR</summary>

```llvm
; case repeated
define i64 @f0_0(i64 %x, i64 %y, i1 %cond) {
entry:
  %v0 = add i64 %x, %y
  %v1 = add i64 %v0, 4
  ret i64 %v1
}
define i64 @f1_1(i64 %x, i64 %y, i1 %cond) {
entry:
  br i1 %cond, label %yes, label %no
yes:
  %yv0 = add i64 %x, %y
  %yv1 = add i64 %yv0, 2
  ret i64 %yv1
no:
  %nv0 = add i64 %x, %y
  %nv1 = add i64 %nv0, 3
  ret i64 %nv1
}
define i64 @f90_2(i64 %x, i64 %y, i1 %cond) {
entry:
  %v0 = add i64 %x, %y
  %v1 = add i64 %v0, 8
  ret i64 %v1
}
```

</details>

### Typed internal records

The smaller experiment stores typed operand roles. The [private writer](lab/examples/typed/mod.rs) issues the result. No instruction is needed for the folded constant.

<details>
<summary>Rust · record.rs</summary>

```rust
//! This is the private operation layer, outside the trusted issuing module.
#![forbid(unsafe_code)]
mod typed;
use emission::make_guard;
use std::panic::{AssertUnwindSafe, catch_unwind};
use typed::*;

impl<'v> Block<'v, '_> {
    fn load(&mut self, address: Address<'v>) -> Word<'v> {
        self.emit(Expression::Load(address))
    }
    fn int_add(&mut self, x: Word<'v>, y: Word<'v>) -> Word<'v> {
        self.emit(Expression::Add(x, y))
    }
    fn int_mul(&mut self, x: Word<'v>, y: Word<'v>) -> Word<'v> {
        self.emit(Expression::Mul(x, y))
    }
}
fn advance<'v>(e: &mut Block<'v, '_>, offset: Address<'v>) -> Word<'v> {
    let old = e.load(offset);
    let next = e.int_add(old, e.number(4));
    e.store(next, offset);
    next
}
fn main() {
    let mut body = Body::default();
    make_guard!(point);
    let mut entry = body.open(point).unwrap();
    let offset = entry.offset();
    let two = entry.int_add(entry.number(1), entry.number(1));
    assert_eq!(entry.len(), 0);
    let next = advance(&mut entry, offset);
    let interrupted = catch_unwind(AssertUnwindSafe(|| {
        entry.int_mul(next, two);
        panic!("application failure between complete rows")
    }));
    assert!(interrupted.is_err());
    assert_eq!(entry.len(), 4);
    let both = entry.int_add(next, next);
    let ir = entry.ret(both).ir();
    assert!(ir.contains("%w3 = mul i64 %w1, 2"));
    assert!(ir.contains("add i64 %w1, %w1"));
    make_guard!(retry);
    assert!(body.open(retry).is_none());
    println!("; case typed\n{ir}");
}
```

</details>

<details>
<summary>LLVM IR</summary>

```llvm
; case typed
define i64 @advance(ptr %offset) {
entry:
  %w0 = load i64, ptr %offset, align 1
  %w1 = add i64 %w0, 4
  store i64 %w1, ptr %offset, align 1
  %w3 = mul i64 %w1, 2
  %w4 = add i64 %w1, %w1
  ret i64 %w4
}
```

</details>
