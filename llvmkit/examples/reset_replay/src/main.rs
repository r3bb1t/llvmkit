mod access_report;

use std::io::{self, Write};
use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use llvmkit::asmparser::{ParseError, parse_dynamic};
use llvmkit::ir::{
    AddressSpace, Align, Analyses, CallingConv, ConstantIntValue, DynBrand, FunctionParamList,
    GlobalId, GlobalVariable, GlobalsModRefAnalysis, GlobalsModRefRead, IntPredicate, IntValueId,
    IrError, IrResult, Linkage, ModRefInfo, Module, PointerValue, ReadOnly, Space, ThreadLocalMode,
    TypedFunctionId, Unverified, Verified, VerifiedRead, inspect_module, run_module_pass,
};

const ENTRY: &str = "step";
const WRAPPER: &str = "reset_replay";

#[derive(Clone, Copy, ValueEnum)]
enum Wrapper {
    /// Return the target's result.
    Replay,
    /// Return one when the target's result differs from the expected value.
    Check,
}

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("input must define @{0}")]
    MissingDefinition(String),
    #[error("wrapper mode requires an ordinary C-ABI i32 @{0}(i32)")]
    EntrySignature(String),
    #[error("input already defines or declares @reset_replay")]
    WrapperName,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Parse(#[from] ParseError),
    #[error(transparent)]
    Ir(#[from] IrError),
}

#[derive(Parser)]
#[command(about = "Generate a wrapper that restores selected LLVM IR globals")]
struct Arguments {
    #[arg(long, value_enum, required_unless_present = "report_only")]
    wrapper: Option<Wrapper>,
    /// Print reachable call and access evidence without rewriting the module.
    #[arg(long, conflicts_with = "wrapper")]
    report_only: bool,
    /// Name of the function where input enters the module.
    #[arg(long, default_value = ENTRY)]
    entry: String,
    /// Path to a self-contained textual LLVM IR module.
    input: PathBuf,
}

enum Decision {
    Reset { initializer: u32 },
    ReadOnly,
    NoWrite,
    Unknown,
    Unsupported,
}

impl Decision {
    fn classify(
        global: GlobalVariable<'_, DynBrand, ReadOnly>,
        effects: Option<ModRefInfo>,
    ) -> Self {
        if global.is_constant() {
            return Self::ReadOnly;
        }
        match effects {
            Some(ModRefInfo::NoModRef | ModRefInfo::Ref) => Self::NoWrite,
            None => Self::Unknown,
            Some(ModRefInfo::Mod | ModRefInfo::ModRef) => {
                if global.thread_local_mode() == ThreadLocalMode::NotThreadLocal
                    && global.address_space() == AddressSpace::DEFAULT
                    && !global.is_externally_initialized()
                    && let Some(initializer) = global.initializer()
                    && let Ok(value) = ConstantIntValue::<i32, _, _>::try_from(initializer)
                    && let Some(bits) = value.value_zext_u128()
                    && let Ok(initializer) = u32::try_from(bits)
                {
                    Self::Reset { initializer }
                } else {
                    Self::Unsupported
                }
            }
        }
    }

    fn description(&self) -> &'static str {
        match self {
            Self::Reset { .. } => "reset to IR initializer",
            Self::ReadOnly => "skip (constant)",
            Self::NoWrite => "skip (summary shows no write)",
            Self::Unknown => "skip (write effects unknown)",
            Self::Unsupported => "skip (unsupported storage or initializer)",
        }
    }
}

struct GlobalDecision {
    id: GlobalId<DynBrand>,
    decision: Decision,
}

struct Reset {
    global: GlobalId<DynBrand>,
    initializer: u32,
}

type Entry = TypedFunctionId<i32, (i32,), DynBrand>;

fn analyze(
    module: Module<DynBrand, Verified>,
    entry: Entry,
) -> IrResult<(Module<DynBrand, Verified>, Vec<GlobalDecision>)> {
    let globals: Vec<_> = module.globals().map(GlobalVariable::id).collect();
    let mut decisions = Vec::new();
    let mut analyses = Analyses::new();
    analyses.register_module_analysis(GlobalsModRefAnalysis);
    let module = run_module_pass(
        inspect_module(
            |read: VerifiedRead<'_, DynBrand>, effects: GlobalsModRefRead<'_, DynBrand>| {
                for &id in &globals {
                    let global = read.module().view(id);
                    let effect = effects.result().global_mod_ref(entry.as_function(), id)?;
                    decisions.push(GlobalDecision {
                        id,
                        decision: Decision::classify(global, effect),
                    });
                }
                Ok(())
            },
        ),
        module,
        &mut analyses,
    )?;
    drop(analyses);
    Ok((module, decisions))
}

fn emit<Params: FunctionParamList>(
    module: &mut Module<DynBrand, Unverified>,
    entry: Entry,
    wrapper: TypedFunctionId<i32, Params, DynBrand>,
    input: IntValueId<i32, DynBrand>,
    expected: Option<IntValueId<i32, DynBrand>>,
    resets: &[Reset],
) -> IrResult<()> {
    let mut layout = module.layout_token();
    let ir = layout.module();
    let block = ir
        .view(wrapper)
        .as_function()
        .append_basic_block(ir, "entry");
    let builder = block.builder(&mut layout)?;
    for reset in resets {
        let global = ir.view(reset.global);
        let initializer = ir.i32_type().const_int(reset.initializer);
        let pointer = PointerValue::<Space<0>, _, _>::try_from(global.as_erased())?;
        let alignment = global.align().align().unwrap_or(Align::ONE);
        builder.store_with_align(initializer, pointer, alignment)?;
    }
    let result = builder.call(entry, (input,), "result")?;
    let result = ir.view(result).result();
    if let Some(expected) = expected {
        let differs = builder.int_cmp(IntPredicate::Ne, result, expected, "differs")?;
        let status = builder.zext(differs, ir.i32_type(), "status")?;
        builder.ret(status)?;
    } else {
        builder.ret(result)?;
    }
    Ok(())
}

fn run() -> Result<(), Error> {
    let arguments = Arguments::parse();
    let module = parse_dynamic(std::fs::read(arguments.input)?)?.verify()?;
    let root = module
        .function_dyn(&arguments.entry)
        .filter(|&id| module.view(id).entry_block().is_some())
        .ok_or_else(|| Error::MissingDefinition(arguments.entry.clone()))?;
    let Some(wrapper) = arguments.wrapper else {
        access_report::write(module.verified_read(), root, &mut io::stdout().lock())?;
        return Ok(());
    };
    if module.function_dyn(WRAPPER).is_some()
        || module.global(WRAPPER).is_some()
        || module.alias(WRAPPER).is_some()
        || module.ifunc(WRAPPER).is_some()
    {
        return Err(Error::WrapperName);
    }
    let function = module
        .function::<i32>(&arguments.entry)?
        .ok_or_else(|| Error::EntrySignature(arguments.entry.clone()))?;
    let function = module.view(function);
    if function.entry_block().is_none()
        || function.calling_conv() != CallingConv::C
        || function.address_space() != AddressSpace::DEFAULT
    {
        return Err(Error::EntrySignature(arguments.entry));
    }
    let entry = function.with_typed_params::<(i32,)>()?;
    let (module, decisions) = analyze(module, entry)?;
    let resets: Vec<_> = decisions
        .iter()
        .filter_map(|row| match row.decision {
            Decision::Reset { initializer } => Some(Reset {
                global: row.id,
                initializer,
            }),
            _ => None,
        })
        .collect();
    let mut module = module.unverify();
    match wrapper {
        Wrapper::Replay => {
            let wrapper =
                module.add_typed_function::<i32, (i32,), _>(WRAPPER, Linkage::External)?;
            let (input,) = module.view(wrapper).params();
            let input = input.id();
            emit(&mut module, entry, wrapper, input, None, &resets)?;
        }
        Wrapper::Check => {
            let wrapper =
                module.add_typed_function::<i32, (i32, i32), _>(WRAPPER, Linkage::External)?;
            let (input, expected) = module.view(wrapper).params();
            let input = input.id();
            let expected = expected.id();
            emit(&mut module, entry, wrapper, input, Some(expected), &resets)?;
        }
    }
    let module = module.verify()?;
    let mut report = io::stderr().lock();
    for row in decisions {
        let global = module.view(row.id);
        writeln!(
            report,
            "@{}: {}",
            global.name().as_deref().unwrap_or("<unnamed>"),
            row.decision.description()
        )?;
    }
    write!(io::stdout().lock(), "{module}")?;
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
