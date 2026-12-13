use llvmkit_ir::{ByteSize, LocationExtent, LocationSize};

/// llvmkit-specific check of `llvm/include/llvm/Analysis/MemoryLocation.h::LocationSize` constructors.
#[test]
fn location_size_normalization() {
    let max = (1_u64 << 62) - 5;
    for constructor in [LocationSize::precise, LocationSize::upper_bound] {
        assert_eq!(
            constructor(ByteSize::fixed(0)).extent(),
            LocationExtent::Exact(ByteSize::fixed(0))
        );
        assert_eq!(
            constructor(ByteSize::fixed(max + 1)).extent(),
            LocationExtent::AfterPointer
        );
    }
    assert_eq!(
        LocationSize::precise(ByteSize::fixed(max)).extent(),
        LocationExtent::Exact(ByteSize::fixed(max))
    );
    assert_eq!(
        LocationSize::upper_bound(ByteSize::fixed(max)).extent(),
        LocationExtent::UpperBound(max)
    );
    assert_eq!(
        LocationSize::precise(ByteSize::scalable(16)).extent(),
        LocationExtent::Exact(ByteSize::scalable(16))
    );
    assert_eq!(
        LocationSize::precise(ByteSize::scalable(max + 1)).extent(),
        LocationExtent::AfterPointer
    );
    for minimum in [0, 16] {
        assert_eq!(
            LocationSize::upper_bound(ByteSize::scalable(minimum)).extent(),
            LocationExtent::AfterPointer
        );
    }
}

/// llvmkit-specific check of `llvm/include/llvm/Analysis/MemoryLocation.h::LocationSize::unionWith`.
#[test]
fn location_size_union() {
    let fixed = |bytes| LocationSize::precise(ByteSize::fixed(bytes));
    let scalable = |minimum| LocationSize::precise(ByteSize::scalable(minimum));
    let after = LocationSize::after_pointer();
    let either = LocationSize::before_or_after_pointer();

    for (left, right, expected) in [
        (fixed(3), fixed(4), LocationExtent::UpperBound(4)),
        (
            fixed(4),
            fixed(4),
            LocationExtent::Exact(ByteSize::fixed(4)),
        ),
        (
            scalable(4),
            scalable(4),
            LocationExtent::Exact(ByteSize::scalable(4)),
        ),
        (scalable(4), scalable(8), LocationExtent::AfterPointer),
        (scalable(4), fixed(4), LocationExtent::AfterPointer),
        (after, fixed(4), LocationExtent::AfterPointer),
        (either, after, LocationExtent::BeforeOrAfterPointer),
        (either, scalable(4), LocationExtent::BeforeOrAfterPointer),
    ] {
        assert_eq!(left.union_with(right).extent(), expected);
        assert_eq!(right.union_with(left).extent(), expected);
    }
}
