# LLVMKit consumer review

Research against [3f43565b](../architecture.md). Proposed amendments
only. Production, published doctrines, CI and M7 remain untouched.

[Reproduction](README.md) · [Pointer guarantees](pointers.md) ·
[Every remaining question mark](fallibility.md) · [Evidence](evidence/)

## What the measurements establish

On x86-64, rustc 1.96.0, the actual opaque and typed pointer observations
were 24 and 32 bytes, their IDs 16 and 24, all aligned to 8. Production
retains a TypeSlot. The transcript uses a deliberately large inline source
including u128 constants. Its opaque pointer, static pointer and static ID
all occupy 48 bytes aligned to 16. The **incremental static marker cost**
is zero. This does not predict final handle size. The descriptor and
selector themselves are zero-sized. Runtime access and exact integers
occupy 64 bytes. The local width pair is 128, the retained packet 112.
The block and its reborrow target each occupy one 8-byte pointer.

[Optimized host output](evidence/costs.txt) merges projection, retention
and unchanged pointer into aliases of one 48-byte copy. No emitted LLVM
pointer cast, allocation or width check was needed. Dynamic access emits
a real unsigned range comparison. An exact-width read loads the stored
field. No allocator or panic references in these leaves cannot certify
the writer. The [instrumented client](metrics.rs) observed zero allocations
for retyping plus ID, readmission, constant addition and width matching.
The runtime argument collector allocated once (256 bytes). Transcript
formatting allocated 1,024 times and reallocated 1,544 times for 512 adds.
Those are real costs of this model. Avoid formatting on the writer path.

One pointer admission, two raw extensions and one equality check stayed at
four for both 1 and 512 rounds. [One input width](examples/frontend.rs)
instead validates once before entering its scope, then records zero builder
admissions. [Independent inputs](examples/retained.rs) matched once, kept
the exact pair over worker migration, rejected an unrelated function and
admitted the endpoints in the original body. Six checks in total, no
second width comparison. This model has one append point per resumed
function. It cannot certify general dominance, editing or loop sealing.

The width-dispatch microprobe yielded 17, 7 and 1 unoptimized slot bodies
for surface-generic, canonical-generic and shared code, then 7, 7 and 1
at O3. Median warm metadata times were 68.5, 76.2 and 74.5 ms, object
times 135.8, 100.2 and 103.6 ms. Samples overlap and include large outliers.
Keep small canonical typed fronts over a shared implementation where
the shared code can preserve the required relationships. No speed ranking
or production budget follows from seven samples. The consolidated
[performance gates](../architecture.md#performance-requirements) still apply.
