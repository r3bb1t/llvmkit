//! External caller, x86-64 subset. Only the zero flag is modelled. See UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    ConstantFolder, DynBrand, IntDyn, IntPredicate, IntValueId, IntWidth, IntoIntValue, IrBuilder,
    IrResult, Linkage, Module, PositionedAtEnd,
};
use std::collections::HashSet;

type Int<W> = IntValueId<W, DynBrand>;
type Block<'k, 'm> = IrBuilder<'k, 'm, DynBrand, ConstantFolder, PositionedAtEnd, i64>;

#[derive(Clone, Copy)]
enum Reg {
    Rax,
    Rbx,
}
#[derive(Clone, Copy)]
enum Width {
    Dword,
    Qword,
}

#[derive(Clone, Copy)]
struct Cpu {
    rax: Int<i64>,
    rbx: Int<i64>,
    zf: Int<bool>,
}

impl Cpu {
    fn read(&self, reg: Reg) -> Int<i64> {
        match reg {
            Reg::Rax => self.rax,
            Reg::Rbx => self.rbx,
        }
    }
    fn write(&mut self, reg: Reg, value: Int<i64>) {
        match reg {
            Reg::Rax => self.rax = value,
            Reg::Rbx => self.rbx = value,
        }
    }

    // Decoder picks the view. The common arithmetic helper never inspects a type.
    fn lift_add<'m>(
        &mut self,
        b: &Block<'_, 'm>,
        m: &'m Module<DynBrand>,
        width: Width,
        dst: Reg,
        src: Reg,
    ) -> IrResult<()> {
        let x = self.read(dst);
        let y = self.read(src);
        let (word, zero) = match width {
            Width::Dword => {
                let low = b.trunc(x, m.i32_type(), "low")?;
                let rhs = b.trunc(y, m.i32_type(), "rhs")?;
                let (sum, flag) = add(b, low, rhs, 0_i32)?;
                (b.zext(sum, m.i64_type(), "word")?, flag)
            }
            Width::Qword => add(b, x, y, 0_i64)?,
        };
        self.write(dst, word);
        self.zf = zero;
        Ok(())
    }
}

fn add<'m, W>(b: &Block<'_, 'm>, x: Int<W>, y: Int<W>, zero: W) -> IrResult<(Int<W>, Int<bool>)>
where
    W: IntWidth + IntoIntValue<'m, W, DynBrand>,
{
    let result = b.int_add(x, y, "sum")?;
    let flag = b.int_cmp(IntPredicate::Eq, result, zero, "zf")?;
    Ok((result, flag))
}

fn build(case: &str, width: Width) -> IrResult<()> {
    let mut module = Module::dynamic(case)?;
    {
        let mut key = module.layout_token();
        let m = key.module();
        let f = key
            .globals()
            .add_typed_function::<i64, (i64, i64, bool), _>(case, Linkage::External)?;
        let f = m.resolve(f)?;
        let (ax, bx, zf) = f.params();
        let mut cpu = Cpu {
            rax: ax.id(),
            rbx: bx.id(),
            zf: zf.id(),
        };
        let entry = f.append_basic_block(&mut key, "entry")?;
        let next = f.append_basic_block(&mut key, "next")?;
        let b = IrBuilder::at_end(&mut key, entry)?;
        let before = cpu;
        cpu.lift_add(&b, m, width, Reg::Rax, Reg::Rbx)?;
        b.br(next.id())?;

        // Independent cache experiment. Keep the original typed state for emission.
        assert_eq!(before.rbx, cpu.rbx);
        assert_ne!(before.rax, cpu.rax);
        assert_ne!(before.zf, cpu.zf);
        let mut seen = HashSet::<Int<IntDyn>>::new();
        assert!(seen.insert(cpu.rax.as_dyn()));
        assert!(seen.insert(cpu.zf.as_dyn()));
        assert!(!seen.insert(cpu.rax.as_dyn()));

        // Second loan, unique predecessor. Model cmovz rax, rbx.
        let b = IrBuilder::at_end(&mut key, next)?;
        let chosen = b.select(cpu.zf, cpu.read(Reg::Rbx), cpu.read(Reg::Rax), "chosen")?;
        cpu.write(Reg::Rax, chosen);
        b.ret(cpu.read(Reg::Rax))?;
    }
    println!("; case {case}\n{}", module.verify()?);
    Ok(())
}

fn main() -> IrResult<()> {
    build("add32", Width::Dword)?;
    build("add64", Width::Qword)
}
