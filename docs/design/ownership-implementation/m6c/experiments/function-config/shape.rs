//! Rust ergonomics and substitution experiment for one concrete declaration.
//! This is an isolated caller of llvmkit-ir. See README.md for limitations.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    CallingConv, FunctionParam, FunctionParamList, FunctionSignature, IrError, Linkage, Module,
    ModuleBrand, ParameterAttributeFlag as Flag, Ptr, TypedFunctionValue, module_new,
};
use std::marker::PhantomData;

// An isolated model. These types do not confer permission to publish IR.
mod config {
    use super::*;
    type Invariant<T> = PhantomData<fn(T) -> T>;
    #[derive(Default)]
    pub enum PtrOptions<const N: usize> {
        #[default]
        Ordinary,
        NoAlias,
    }
    #[derive(Default)]
    pub enum IntOptions<const N: usize> {
        #[default]
        Ordinary,
        Zero,
        Sign,
    }
    #[derive(Clone, Copy)]
    pub enum Extension {
        Sign,
        Zero,
    }
    pub trait Kind: FunctionParam {
        type Options<const I: usize>: Default;
    }
    impl<const N: u32> Kind for Ptr<N> {
        type Options<const I: usize> = PtrOptions<I>;
    }
    impl Kind for i32 {
        type Options<const I: usize> = IntOptions<I>;
    }
    impl Kind for i64 {
        type Options<const I: usize> = IntOptions<I>;
    }
    pub struct Slot<T: Kind, const N: usize> {
        pub(super) name: Option<String>,
        pub(super) options: T::Options<N>,
        item: Invariant<T>,
    }
    impl<T: Kind, const N: usize> Default for Slot<T, N> {
        fn default() -> Self {
            Self {
                name: None,
                options: Default::default(),
                item: PhantomData,
            }
        }
    }
    pub struct Param<'a, T: Kind, const N: usize>(&'a mut Slot<T, N>);
    impl<T: Kind, const N: usize> Param<'_, T, N> {
        pub fn name(self, name: &str) -> Self {
            self.0.name = Some(name.to_owned());
            self
        }
    }
    impl<const A: u32, const N: usize> Param<'_, Ptr<A>, N> {
        pub fn no_alias(self) {
            self.0.options = PtrOptions::NoAlias;
        }
    }
    impl<T: Kind<Options<N> = IntOptions<N>>, const N: usize> Param<'_, T, N> {
        pub fn set_extension(self, x: Extension) {
            self.0.options = match x {
                Extension::Zero => IntOptions::Zero,
                Extension::Sign => IntOptions::Sign,
            };
        }
    }

    pub trait Parameters: FunctionParamList {
        type Slots: Default;
        type Views<'a>;
        fn views(slots: &mut Self::Slots) -> Self::Views<'_>;
    }
    impl Parameters for () {
        type Slots = ();
        type Views<'a> = ();
        fn views(_: &mut ()) {}
    }
    macro_rules! tuple {
        ($($p:ident : $n:tt),*) => {
            impl<$($p:Kind),*> Parameters for ($($p,)*) {
                type Slots=($(Slot<$p,$n>,)*);
                type Views<'a>=($(Param<'a,$p,$n>,)*);
                fn views(slots:&mut Self::Slots)->Self::Views<'_>{ ($(Param(&mut slots.$n),)*) }
            }
        };
    }
    tuple!(A:0);
    tuple!(A:0,B:1);
    tuple!(A:0,B:1,C:2);

    pub enum Fixed {}
    pub enum Variadic {}
    pub trait Form {
        type Convention: Default;
    }
    #[derive(Default)]
    pub enum FixedCC {
        #[default]
        C,
        Fast,
    }
    impl Form for Fixed {
        type Convention = FixedCC;
    }
    impl Form for Variadic {
        type Convention = ();
    }
    pub enum FunctionLinkage {
        External,
        Internal,
    }
    pub struct FunctionConfig<S: FunctionSignature, F: Form = Fixed>
    where
        S::Params: Parameters,
    {
        pub(super) name: String,
        pub(super) linkage: FunctionLinkage,
        pub(super) convention: F::Convention,
        pub(super) fields: <S::Params as Parameters>::Slots,
        marker: Invariant<(S, F)>,
    }
    impl<S: FunctionSignature, F: Form> FunctionConfig<S, F>
    where
        S::Params: Parameters,
    {
        pub fn new(name: &str, linkage: FunctionLinkage) -> Self {
            Self {
                name: name.into(),
                linkage,
                fields: Default::default(),
                convention: Default::default(),
                marker: PhantomData,
            }
        }
        pub fn external(name: &str) -> Self {
            Self::new(name, FunctionLinkage::External)
        }
        pub fn internal(name: &str) -> Self {
            Self::new(name, FunctionLinkage::Internal)
        }
        pub fn params_mut(&mut self) -> <S::Params as Parameters>::Views<'_> {
            S::Params::views(&mut self.fields)
        }
        pub fn with_params(
            mut self,
            set: impl FnOnce(<S::Params as Parameters>::Views<'_>),
        ) -> Self {
            set(self.params_mut());
            self
        }
    }
    impl<S: FunctionSignature> FunctionConfig<S, Fixed>
    where
        S::Params: Parameters,
    {
        pub fn fastcc(mut self) -> Self {
            self.convention = FixedCC::Fast;
            self
        }
    }

    // A standalone observation of the ordered parameter records.
    // These examples use fixed valid LLVM spelling for local names.
    impl<const I: usize> Slot<Ptr, I> {
        fn render(self) -> String {
            let alias = match self.options {
                PtrOptions::Ordinary => "",
                PtrOptions::NoAlias => " noalias",
            };
            format!(
                "ptr{alias}{}",
                self.name
                    .as_ref()
                    .map_or(String::new(), |n| format!(" %{n}"))
            )
        }
    }
    impl<const I: usize> Slot<i32, I> {
        fn render(self) -> String {
            let ext = match self.options {
                IntOptions::Ordinary => "",
                IntOptions::Zero => " zeroext",
                IntOptions::Sign => " signext",
            };
            format!(
                "i32{ext}{}",
                self.name
                    .as_ref()
                    .map_or(String::new(), |n| format!(" %{n}"))
            )
        }
    }
    fn print_pair(data: Slot<Ptr, 0>, index: Slot<i32, 1>) -> String {
        format!("{}, {}", data.render(), index.render())
    }
    impl FunctionConfig<Lookup> {
        pub fn observation(self) -> String {
            let cc = match self.convention {
                FixedCC::C => "",
                FixedCC::Fast => "fastcc ",
            };
            let link = match self.linkage {
                FunctionLinkage::External => "",
                FunctionLinkage::Internal => "internal ",
            };
            let args = print_pair(self.fields.0, self.fields.1);
            format!(
                "define {link}{cc}i32 @{}({args}) {{\nentry:\n  ret i32 %index\n}}",
                self.name
            )
        }
    }
    // INTERNAL (check.py inserts probes into this module)
}
use config::*;
type Lookup = fn(Ptr, i32) -> i32;

fn configure(c: &mut FunctionConfig<Lookup>) {
    let (data, index) = c.params_mut();
    data.name("data").no_alias();
    index.name("index").set_extension(Extension::Zero);
}

// Compatibility bridge for a single signature. The old builder uses numeric
// slots, checks the return type again and returns only a return-typed ID.
fn emit<B: ModuleBrand>(
    module: &mut Module<B>,
    c: FunctionConfig<Lookup>,
) -> Result<String, IrError> {
    let mut key = module.layout_token();
    let m = key.module();
    let ty = key.types().typed_function_type_of::<Lookup>()?;
    let (data, index) = c.fields;
    let mut b = key
        .globals()
        .function_builder::<i32, _>(c.name, ty)
        .linkage(match c.linkage {
            FunctionLinkage::External => Linkage::External,
            FunctionLinkage::Internal => Linkage::Internal,
        })
        .calling_conv(match c.convention {
            FixedCC::Fast => CallingConv::FAST,
            FixedCC::C => CallingConv::C,
        });
    if let Some(name) = data.name {
        b = b.param_name(0, name);
    }
    if let Some(name) = index.name {
        b = b.param_name(1, name);
    }
    if matches!(data.options, PtrOptions::NoAlias) {
        b = b.param_attribute(0, Flag::NO_ALIAS);
    }
    b = match index.options {
        IntOptions::Ordinary => b,
        IntOptions::Sign => b.param_attribute(1, Flag::SIGN_EXT),
        IntOptions::Zero => b.param_attribute(1, Flag::ZERO_EXT),
    };
    let raw = b.build()?;
    let id = TypedFunctionValue::<i32, (Ptr, i32), B>::try_from_function(m.resolve(raw)?)?.id();
    let entry = m.resolve(id)?.append_basic_block(&mut key, "entry")?;
    let (_, index) = m.resolve(id)?.params();
    let b = m
        .resolve(id)?
        .builder(&mut key)
        .try_position_at_end(entry)?;
    b.ret(index)?;
    let ir = m.to_string();
    module.verify_borrowed()?;
    Ok(ir)
}

fn scoped<R>(
    f: impl FnOnce(&mut Module<llvmkit_ir::DynBrand>) -> Result<R, IrError>,
) -> Result<R, IrError> {
    let mut m = Module::dynamic("probe")?;
    f(&mut m)
}
fn main() -> Result<(), IrError> {
    let _simple = FunctionConfig::<fn() -> i32>::external("main");
    let _pair =
        FunctionConfig::<fn(Ptr, i32)>::external("read").with_params(|(data, _)| data.no_alias());
    let _printf = FunctionConfig::<fn(Ptr) -> i32, Variadic>::external("printf");
    let mut wide = FunctionConfig::<fn(i64, i64, i64) -> i64>::external("add");
    let (a, _, _) = wide.params_mut();
    a.name("lhs").set_extension(Extension::Sign);
    let mut c = FunctionConfig::<Lookup>::internal("lookup").fastcc();
    configure(&mut c);
    let mut module = module_new!("probe")?;
    let ordinary = emit(&mut module, c)?;
    let borrowed = scoped(|m| {
        let cfg = FunctionConfig::<Lookup>::internal("lookup")
            .fastcc()
            .with_params(|(data, index)| {
                data.name("data").no_alias();
                index.name("index").set_extension(Extension::Zero);
            });
        emit(m, cfg)
    })?;
    assert_eq!(ordinary, borrowed);
    // Compare the bridge to a separate projection for this one fixed body.
    // The test fixture always has two named parameters, data and index.
    let mut observation = FunctionConfig::<Lookup>::internal("lookup").fastcc();
    configure(&mut observation);
    println!("; case lookup\n{ordinary}");
    let expected = format!("; ModuleID = 'probe'\n\n{}\n", observation.observation());
    assert_eq!(ordinary, expected);
    let mut other = FunctionConfig::<fn(i32)>::external("other");
    let (a,) = other.params_mut();
    a.set_extension(Extension::Sign);
    // CLIENT (check.py inserts caller probes here)
    Ok(())
}
