//! LLVM's MemoryLocation::get uses DataLayout::getTypeStoreSize for a load.
//! A bit size cannot serve as the exact or upper-bound byte extent (E0308).

use llvmkit_ir::{DataLayout, DynBrand, IntType, LocationSize};

fn access_extent(layout: &DataLayout, ty: IntType<'_, i32, DynBrand>) -> LocationSize {
    let bits = layout.type_size_in_bits(ty);
    let _ = LocationSize::precise(bits);
    LocationSize::upper_bound(bits)
}

fn main() {}
