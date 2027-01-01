//! Consumer-owned byte references like Mergen's integer memory buffer. See UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    ConstantFolder, DynBrand, IntDyn, IntValue, IntValueId, IntWidth, IrBuilder, IrResult, Linkage,
    Module, PositionedAtEnd,
};

type Id<W> = IntValueId<W, DynBrand>;
type Block<'k, 'm> = IrBuilder<'k, 'm, DynBrand, ConstantFolder, PositionedAtEnd, i8>;

mod memory {
    use super::*;

    // One consumer-specific role. No builder borrow or universal value.
    #[derive(Clone, Copy)]
    pub struct ByteRef {
        source: Id<IntDyn>,
        shift: u32,
    }

    impl ByteRef {
        // Only complete, whole-byte integers are part of this buffer's domain.
        pub fn at<W: IntWidth>(source: IntValue<'_, W, DynBrand>, index: u32) -> Option<Self> {
            let bits = source.ty().bit_width();
            if !bits.is_multiple_of(8) || index >= bits / 8 {
                return None;
            }
            Some(Self {
                source: source.id().as_dyn(),
                shift: index * 8,
            })
        }

        pub fn read<'m>(self, m: &'m Module<DynBrand>, b: &Block<'_, 'm>) -> IrResult<Id<i8>> {
            let value = m.resolve(self.source)?;
            let shifted = if self.shift == 0 {
                self.source
            } else {
                let amount = value.ty().const_int_checked(self.shift)?;
                b.int_lshr(value, amount, "shifted")?
            };
            let byte = if value.ty().bit_width() == 8 {
                shifted
            } else {
                b.trunc_dyn(shifted, m.i8_type().as_dyn(), "byte")?
            };
            // Current trunc_dyn forgets the already known destination width.
            let result: IntValue<'_, i8, _> = m.resolve(byte)?.try_into()?;
            Ok(result.id())
        }
    }
}

use memory::ByteRef;

fn main() -> IrResult<()> {
    let other = Module::dynamic("other")?;
    let mut module = Module::dynamic("bytes")?;
    {
        let mut key = module.layout_token();
        let m = key.module();
        let f = key
            .globals()
            .add_typed_function::<i8, (i32, i64, i8, bool), _>("read_bytes", Linkage::External)?;
        let f = m.resolve(f)?;
        let (x, y, z, flag) = f.params();
        let entry = f.append_basic_block(&mut key, "entry")?;
        let next = f.append_basic_block(&mut key, "next")?;
        let b = IrBuilder::at_end(&mut key, entry)?;
        let sum = b.int_add(x, 1_i32, "sum")?;
        let after = m.resolve(sum)?;
        assert!(ByteRef::at(flag, 0).is_none());
        assert!(ByteRef::at(after, 4).is_none());
        assert!(ByteRef::at(y, u32::MAX).is_none());
        let saved = [
            ByteRef::at(after, 1).unwrap(),
            ByteRef::at(y, 7).unwrap(),
            ByteRef::at(z, 0).unwrap(),
        ];
        b.br(next.id())?;
        let b = IrBuilder::at_end(&mut key, next)?;
        assert!(matches!(
            saved[0].read(&other, &b),
            Err(llvmkit_ir::IrError::ForeignValueId)
        ));
        let mut acc = saved[0].read(m, &b)?;
        for cell in &saved[1..] {
            let byte = cell.read(m, &b)?;
            acc = b.int_xor(acc, byte, "combine")?;
        }
        b.ret(acc)?;
    }
    println!("; case bytes\n{}", module.verify()?);
    Ok(())
}
