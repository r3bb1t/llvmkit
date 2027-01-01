# Confirmed production failures PF-1 and PF-2

**Open, reproduced on unmodified llvmkit-ir, research only.** Neither
case requires allocator exhaustion, invalid IR, a callback or an
internal invariant violation. Run `python3 capacity.py` on the same
64-bit host as the other experiments. This is a red reproducer. Invert
the expectations when production changes.

| Public call at 23ae5804 | Source in analysis/vector_utils.rs | Observed with overflow checks in both profiles |
|---|---|---|
| PF-1 `create_replicated_mask(u32::MAX, u32::MAX)` | 707–719 | Process exited 101, `alloc::raw_vec::capacity_overflow` via `Vec::with_capacity` |
| PF-2 `create_interleave_mask(u32::MAX, u32::MAX)` | 727–742 | Same exit and stack origin before the documented lane refusal |

[External caller](capacity.rs) first verifies that
`Layout::array::<ShuffleMaskElem>(n)` rejects the requested layout.
The product fits a 64-bit usize, so the existing saturating multiply
does nothing. The contiguous **byte** count still cannot be represented.
Rust must reject it before any such allocation. A safe API can cause
this with eight bytes of arguments. On narrower targets the count can
also fail to fit usize. Saturating it loses the requested shape.

## Preserve useful direct returns

The [alternative](shape.rs) separates three effects.

* A repeated mask description is total. Its u64 length fits the product
  of any two u32s. It emits lanes lazily. Neither dimension needs an
  allocation or a host-size check. A zero factor produces an empty
  iterator without walking the other dimension.
* Interleave first checks representability of the last lane. For positive
  factors, the maximum j × VF + i is exactly count × VF − 1. Thus a
  length of 2³² is valid. Zero gives no lane. Every intermediate of the
  admitted formula is bounded. Iteration returns each element directly.
* Materializing a **contiguous** Vec is a different promise. Check
  conversion and Layout before allocating, reserve the exact count,
  emit that many elements. Under ordinary allocation policy this leaves
  the host layout error. A recoverable resource contract would also
  need fallible reservation. A streaming instruction consumer can
  instead check its own LLVM shape and operand bounds at admission.

Both profiles matched current outputs on all 1,089 small shapes per
family (0 through 32 in each dimension). Both extreme cases yielded the
intended precise refusal at the appropriate boundary. Tests also cover
a lazy prefix, the exact u32 lane boundary and one larger factor.
These are differential port checks. Only the small products are
materialized successfully. No claim about running huge allocations.

The two constructors have no arithmetic/indexing/explicit panic
diagnostic from the selected Clippy set at their capacity calls.
Inspection needs call effects, even for apparently defensive arithmetic.
Audit all user-controlled cardinalities including string expansion,
arrays and intermediate products the same way. Keep these findings
alongside earlier open production issues. This experiment fixes none.
