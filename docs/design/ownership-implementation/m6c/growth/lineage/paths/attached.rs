//! Standalone bare function and an optional, inseparable owning SSA session.
use super::*;
use llvmkit_ir::IrBuilder;

pub struct Plain {
    module: Module<B>,
    fun: TypedFunctionId<i32, (i32,), B>,
}

impl Plain {
    pub fn declare() -> IrResult<Self> {
        let mut module = Module::dynamic("paths")?;
        let fun = module
            .layout_token()
            .globals()
            .add_typed_function::<i32, (i32,), _>("main", Linkage::External)?;
        Ok(Self { module, fun })
    }

    fn state(&mut self) -> IrResult<SsaState<B>> {
        let key = self.module.layout_token();
        let m = key.module();
        SsaState::for_function(m, m.resolve(self.fun)?.as_function())
    }

    #[expect(
        clippy::result_large_err,
        reason = "this layout control preserves the refused owner without adding a box"
    )]
    pub fn with_ssa(mut self) -> Result<Graph, (Self, IrError)> {
        match self.state() {
            Ok(state) => Ok(Graph {
                module: self.module,
                fun: self.fun,
                state,
            }),
            Err(e) => Err((self, e)),
        }
    }

    // Ordinary path used for all storage comparisons. No automatic SSA operations.
    pub fn simple(mut self) -> IrResult<String> {
        {
            let mut key = self.module.layout_token();
            let m = key.module();
            let f = m.resolve(self.fun)?;
            let (n,) = f.params();
            let first = f.append_basic_block(&mut key, "entry")?;
            let next = f.append_basic_block(&mut key, "next")?;
            IrBuilder::at_end(&mut key, first)?.br(next.id())?;
            let b = IrBuilder::at_end(&mut key, next)?;
            let value = b.int_add(n, 1i32, "sum")?;
            b.ret(value)?;
        }
        self.module.verify_borrowed()?;
        Ok(self.module.to_string())
    }

    // Instrumented comparison of representation costs, no access to the side data.
    pub fn measure(mode: &str) -> IrResult<String> {
        fn render<S>(pair: (Plain, S)) -> IrResult<String> {
            eprintln!("resident {}", std::mem::size_of_val(&pair));
            let ir = pair.0.simple()?;
            std::hint::black_box(pair.1);
            Ok(ir)
        }
        let mut plain = Plain::declare()?;
        match mode {
            "bare" => render((plain, ())),
            "eager" => {
                let state = plain.state()?;
                render((plain, state))
            }
            "lazy" => render((plain, None::<Box<SsaState<B>>>)),
            "boxed" => {
                let state = Box::new(plain.state()?);
                eprintln!("box {}", std::mem::size_of_val(&*state));
                render((plain, Some(state)))
            }
            _ => panic!("test driver selects a storage mode"),
        }
    }
}
