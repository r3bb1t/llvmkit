# Can a later branch break an earlier use?

[Design decision](../../decisions.md#availability-while-adding-paths) ·
[Finite model](growth.rs) ·
[Linked builder and Rust type experiments](#sending-a-value-to-an-already-built-block) ·
[One existing target and one continuation](mixed.md)

Consider this already emitted PHI. The left arm defines `x` before the
source sends it to the join. The source has a fixed predecessor list.

```text
entry ──► left (x) ──► middle ──► source ──► join (x from source)
  │                       ▲
  └─────► other ─ ─ ─ ─ ─ ┘
                possible new edge
```

Even a sealed source and a sealed join do not prevent the dashed edge.
The new path skips the definition. A check at the moment of insertion
would have given the wrong promise if it considered only existing edges.

## A sufficient rule for a stable use

For an ordinary definition already emitted in block D and a fixed use
point in block U, test same-block order separately. For a PHI incoming,
U is the source of the incoming edge. For other cross-block uses consider
the following finite graph.

1. Keep the actual entry, blocks and edges. Entry can never gain a predecessor.
2. Add **one temporary node in the analysis only**. Every source still
   able to add successors can reach it. It can reach every destination
   still open to incoming edges. Include unfinished terminators, switches,
   pending attachments and internal construction paths in that accounting.
3. If entry cannot reach U while avoiding D in this larger graph, growth
   cannot introduce a bypass. No graph mutation or speculative operand
   registration is necessary.

A new path between old blocks consists of old edges and added stretches.
Each added stretch leaves an old source that could grow and reenters
an old destination that could receive an edge. Compress each stretch to
the temporary node. A bypass in any permitted extension would then give
one in the analysis graph. Conversely, for unrestricted edge additions
between those sets, a visit to that node can be realized by a direct
edge. A simple path needs to visit it at most once. Accounting for switch
key exhaustion, distinct edge kinds, incompatible parameter types or
other restrictions can remove possible edges. Overestimating them can
decline a valid use, never admit an invalid one.

This can prove more than requiring every intermediate block to be
sealed. If D is the only reachable source which can grow, no new path
can bypass D, even when U remains open. Counting *only* unterminated
bodies would be wrong while switch cases can still be appended.

This argument requires a fixed entry, no deletion, movement, splitting,
reopening or replacement, and an accurate upper bound on all future
connections. It says nothing about operand type, local order, instruction
semantics, reachability as a positive fact, or availability of a result
defined on a particular successor edge. A disconnected use must not earn
a general operand proof merely because it is currently unreachable.
This is a candidate for dynamic admission. Known same-stream operands,
function arguments and structurally protected successors need no such scan.

## Reproduce the graph comparison

Run from this directory on the system with the named toolchains.

```sh
out=$(mktemp -d)
for c in 1.96.0 stable
do
    rustc +"$c" --version
    rustc +"$c" --edition 2024 -D warnings -O growth.rs -o "$out/check"
    "$out/check"
done
```

Using [d3e236e5](https://github.com/r3bb1t/llvmkit/commit/d3e236e5) as
the llvmkit baseline, the independent program printed the following with
both 1.96.0 and 1.101.0.

```text
PASS 2097152 graph and authority combinations, 13668356 extensions
```

The program enumerates directed graphs over four existing blocks,
including unreachable blocks, cycles and self loops. It varies the
definition, extendible sources and open destinations. It compares all
destinations reachable without the definition against the union from
independent traversals over every allowed subset of missing edges.
Extensions are counted per starting combination. There is no instruction
model here. Parallel edges have identical reachability. New intermediate
blocks are covered by the path argument above, not the enumeration.

## Cross-checks against actual IR

For each snippet, use `llvm-as < case.ll -o /dev/null` and compare
`llvmkit_asmparser::parse_dynamic(text)` followed by `module.verify()`.
The reference runs used LLVM 22.1.2 via `LLVMParseIRInContext` and
`LLVMVerifyModule`, and the llvmkit library at the baseline above,
built with `cargo +1.96.0 build --locked -p llvmkit-asmparser --lib`.

```llvm
define i32 @late(i1 %test, i32 %a) {
entry:
  br i1 %test, label %left, label %other
left:
  %x = add i32 %a, 1
  br label %middle
other:
  ret i32 0
middle:
  br label %source
source:
  br label %join
join:
  %p = phi i32 [ %x, %source ]
  ret i32 %p
}
```

The original passes both. With `other` branching to `%middle` instead
of returning, both parse and both reject at verification. The pair
represents two possible ways to finish an open `other` body. Rewriting
a return would itself be an edit.

```llvm
declare i32 @g()
define i32 @f(i1 %c) personality ptr @g {
entry:
  br i1 %c, label %call, label %normal
call:
  %y = invoke i32 @g() to label %normal unwind label %unwind
normal:
  %p = phi i32 [ %y, %call ], [ 1, %entry ]
  ret i32 %p
unwind:
  %exc = landingpad {ptr, i32} cleanup
  ret i32 0
}
```

Both accept this use of `%y` on the normal edge. Replace `ret i32 %p`
with `ret i32 %y` and both reject it during verification. Restoring the
original and placing `%q = phi i32 [ %y, %call ]` just before the landing
pad also fails verification. See [LLVM's unwind example](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/test/Verifier/dominates.ll#L11-L26)
and [llvmkit's handling of an invoke result](../../../../../../crates/llvmkit-ir/src/dominators.rs#L446).

## Sending a value to an already built block

The [linked caller](linked.rs) uses the real LLVMKit builders. It finishes
`join` before deciding where `right` goes. Run from this directory against
[57bc61ca](https://github.com/r3bb1t/llvmkit/commit/57bc61cab30e5ff026ed58026c457645f193f1f3)
with these experimental files. The [driver](check.py) also checks the
independent [Rust type experiment](incoming.rs).

```sh
out=$(mktemp -d)
for v in 1.96.0 stable
do
    python3 check.py "$v" > "$out/$v.ll" || exit 1
done
diff -u "$out/1.96.0.ll" "$out/stable.ll"
```

```text
                  entry computes base
                    /             \
         left computes x          right
                    \             /
                   join adds 3 to ?
```

In the linked runs on Rust 1.96.0 and 1.101.0, construction succeeded
in each row. The verification results agreed with LLVM 22.1.2. To repeat
the LLVM check, separate the output at the case comments and run
`llvm-as case.ll -o /dev/null` on each module. The reference run used
`LLVMParseIRInContext` and `LLVMVerifyModule` from the Rust 1.96.0 toolchain.

| Case | What join uses | How right ends | Verification |
| --- | --- | --- | --- |
| Entry | base | branch to join | Accept |
| LeftOnly | x | return early | Accept |
| Bypass | x | branch to join | Reject |
| Incoming | join parameter | send base to join, left sent x | Accept |
| WrongIncoming | join parameter | send x to join, left sent x | Reject |

In the direct cases, [protected admission](../../../../../../crates/llvmkit-ir/src/ir_builder/position.rs#L602)
accepted the argument, refused both saved instruction results, and the
ordinary builder emitted the add. In the parameter cases the protected
writer could already use the local parameter. The [typed call](../../../../../../crates/llvmkit-ir/src/basic_block.rs#L709)
checks the tuple shape. [Branch admission](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L10320)
checks membership but leaves the wrong source for verification. A PHI
selects the value sent by the path actually taken. It cannot make `x`
exist on the right.

### Keeping the source information

The type experiment uses [the earlier path types](../d13-probe/graph/src/lib.rs#L20).
It keeps an incoming value's definition site in its type until attachment.
The target is borrowed while the prepared argument is still needed. The
source is consumed at attachment. The entry value can be shared across
descendants. A sibling's local fails at the use with
`this definition is not available on the selected path`. The driver
also rejects an ID by itself, the wrong type and use after sealing.

This is a compile-time check for a fixed fork, with a single integer
parameter and an already distinct function identity. It emits no IR.
It returns an ID only to compare identities in the experiment. A real
publisher must preserve the admitted relationship through the write.
The experiment leaves dynamic worklists, erased storage, pending switch
cases and arbitrary future connections open.
