//! LLVM's MemoryLocation::get uses DataLayout::getTypeStoreSize for a load.
//! Supplying DataLayout::getTypeSizeInBits as the byte extent fails at E0308.

use llvmkit_ir::{DataLayout, DynBrand, IntType, LocationSize};

fn access_extent(layout: &DataLayout, ty: IntType<'_, i32, DynBrand>) -> LocationSize {
    LocationSize::precise(layout.type_size_in_bits(ty))
}

fn main() {}
