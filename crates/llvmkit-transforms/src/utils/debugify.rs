//! Synthetic module debug information from Transforms/Utils/Debugify.cpp.

use std::collections::HashMap;
use std::io::{self, Write};

use MetadataFieldValue::{Bool, Enum, Integer, Metadata, Null, String as Text};
use SpecializedMetadataKind::{
    DiBasicType, DiCompileUnit, DiExpression, DiFile, DiLocalVariable, DiLocation, DiSubprogram,
    DiSubroutineType,
};
use llvmkit_ir::metadata::{
    DebugMetadataOperand, DebugRecord, DebugVariableRecord, DebugVariableRecordKind, DispFlags,
};
use llvmkit_ir::pass_handler::{HandlerName, ModulePhases, named_iterative_module};
use llvmkit_ir::passes::pass_pipeline::DEBUGIFY;
use llvmkit_ir::{
    Callee, CastKind, Classified, FunctionValue, InstructionKind, InstructionView, IntrinsicId,
    IrError, IrResult, MetadataAttachmentKind, MetadataField, MetadataFieldValue, MetadataId,
    MetadataKind, Module, ModuleBrand, ModuleFlagBehavior, ModuleFlagKey, ModulePass,
    NamedMetadataName, RewriteModule, SizedType, SpecializedMetadataKind, SpecializedMetadataNode,
    TailCallKind, TerminatorKind, Type, Unverified,
};
use llvmkit_ir::{Dyn, ModuleEditor, ModuleView, User};

struct DebugifyName;

impl HandlerName for DebugifyName {
    const NAME: &'static str = DEBUGIFY.as_str();
}

/// Attach synthetic source locations and debug-variable records to a module.
pub fn debugify<B: ModuleBrand>() -> impl ModulePass<B, Access = RewriteModule, Requires = ()> {
    named_iterative_module::<B, _, DebugifyName>(|phases: &mut ModulePhases<'_, '_, '_, B>| {
        let already_has_debug_info = phases.read(|module: ModuleView<'_, B>| {
            module.named_metadata(&NamedMetadataName::DbgCu).is_some()
        })?;
        if already_has_debug_info {
            return writeln!(
                io::stderr().lock(),
                "ModuleDebugify: Skipping module with debug info"
            )
            .map_err(|error| IrError::DebugifyOutput { kind: error.kind() });
        }
        phases.edit(apply_debugify)
    })
}

fn node<B: ModuleBrand>(
    kind: SpecializedMetadataKind,
    fields: impl IntoIterator<Item = MetadataField<B>>,
) -> SpecializedMetadataNode<B> {
    SpecializedMetadataNode::new(kind).with_fields(fields)
}

/// Debugify.cpp::applyDebugifyMetadata, using records for debug values.
fn apply_debugify<B: ModuleBrand>(editor: &mut ModuleEditor<'_, B>) -> IrResult<()> {
    let module = editor.module_mut();
    let file = editor.metadata_specialized(node(
        DiFile,
        [
            MetadataField::new("filename", Text(module.name().to_owned())),
            MetadataField::new("directory", Text("/".into())),
        ],
    ))?;
    let unit = editor.metadata_specialized(
        node(
            DiCompileUnit,
            [
                MetadataField::new("language", Enum("DW_LANG_C".into())),
                MetadataField::new("file", Metadata(file)),
                MetadataField::new("producer", Text("debugify".into())),
                MetadataField::new("isOptimized", Bool(true)),
                MetadataField::new("runtimeVersion", Integer(0)),
                MetadataField::new("emissionKind", Enum("FullDebug".into())),
            ],
        )
        .distinct(),
    )?;
    let units = editor.get_or_insert_named_metadata(NamedMetadataName::DbgCu)?;
    editor.named_metadata_add_operand(units, unit)?;

    let mut synthetic = SyntheticDebugInfo {
        module,
        file,
        unit,
        types: HashMap::new(),
        next_line: 1,
        next_variable: 1,
    };
    for function in module.as_view().functions()? {
        let function = module.resolve(function.id())?;
        if function.has_exact_definition() {
            synthetic.function(editor, function)?;
        }
    }

    let counts = editor.get_or_insert_named_metadata(NamedMetadataName::Debugify)?;
    for count in [synthetic.next_line - 1, synthetic.next_variable - 1] {
        let constant = editor.metadata_constant(module.i32_type().const_int(count))?;
        let tuple = editor.metadata_tuple([constant])?;
        editor.named_metadata_add_operand(counts, tuple)?;
    }
    let version = ModuleFlagKey::from("Debug Info Version");
    if module.module_flag(&version)?.is_none() {
        let value = editor.metadata_constant(module.i32_type().const_int(3_u32))?;
        editor.add_module_flag(ModuleFlagBehavior::Warning, version, value)?;
    }
    Ok(())
}

struct SyntheticDebugInfo<'module, B: ModuleBrand> {
    module: &'module Module<B, Unverified>,
    file: MetadataId<B>,
    unit: MetadataId<B>,
    types: HashMap<u64, MetadataId<B>>,
    next_line: u32,
    next_variable: u32,
}

struct InstructionLocation<'module, B: ModuleBrand> {
    instruction: InstructionView<'module, B>,
    line: u32,
    metadata: MetadataId<B>,
}

impl<'module, B: ModuleBrand> SyntheticDebugInfo<'module, B> {
    fn function(
        &mut self,
        editor: &mut ModuleEditor<'module, B>,
        function: FunctionValue<'module, Dyn, B>,
    ) -> IrResult<()> {
        let scope = editor.metadata_reserve()?;
        let start = self.next_line;
        let mut variables = Vec::new();
        let mut first_terminator = None;
        for block in function.basic_blocks()? {
            let mut locations = Vec::new();
            for instruction in block.instructions()? {
                let line = next(&mut self.next_line)?;
                let metadata = editor.metadata_specialized(node(
                    DiLocation,
                    [
                        MetadataField::new("line", Integer(line.into())),
                        MetadataField::new("column", Integer(1)),
                        MetadataField::new("scope", Metadata(scope)),
                    ],
                ))?;
                editor.set_instruction_metadata(
                    instruction.to_erased().id(),
                    MetadataAttachmentKind::Dbg,
                    metadata,
                )?;
                locations.push(InstructionLocation {
                    instruction,
                    line,
                    metadata,
                });
            }
            let Some(terminator) = terminating_instruction(&locations) else {
                continue;
            };
            if first_terminator.is_none() {
                let location = &locations[terminator];
                first_terminator = Some(InstructionLocation {
                    instruction: location.instruction,
                    line: location.line,
                    metadata: location.metadata,
                });
            }
            let Some(mut insertion) = locations.iter().position(|location| {
                !matches!(
                    location.instruction.classify(),
                    Classified::Inst(InstructionKind::Phi(_))
                )
            }) else {
                continue;
            };
            if matches!(
                locations[insertion].instruction.classify(),
                Classified::Inst(
                    InstructionKind::LandingPad(_)
                        | InstructionKind::CatchPad(_)
                        | InstructionKind::CleanupPad(_)
                ) | Classified::Term(TerminatorKind::CatchSwitch(_))
            ) {
                continue;
            }
            for (index, location) in locations[..terminator].iter().enumerate() {
                if location.instruction.ty().is_void() {
                    continue;
                }
                if !matches!(
                    location.instruction.classify(),
                    Classified::Inst(InstructionKind::Phi(_))
                ) {
                    insertion = index + 1;
                }
                variables.push(self.variable(
                    editor,
                    scope,
                    location,
                    locations[insertion].instruction,
                )?);
            }
        }
        if variables.is_empty()
            && let Some(location) = first_terminator
        {
            variables.push(self.variable(editor, scope, &location, location.instruction)?);
        }

        let types = editor.metadata_tuple([])?;
        let subroutine = editor.metadata_specialized(node(
            DiSubroutineType,
            [MetadataField::new("types", Metadata(types))],
        ))?;
        let name = function.name().unwrap_or_default();
        let mut flags = DispFlags::definition().union(DispFlags::flag("DISPFlagOptimized"));
        if function.linkage().is_local() {
            flags = flags.union(DispFlags::flag("DISPFlagLocalToUnit"));
        }
        let program = node(
            DiSubprogram,
            [
                MetadataField::new("name", Text(name.clone())),
                MetadataField::new("linkageName", Text(name)),
                MetadataField::new("scope", Null),
                MetadataField::new("file", Metadata(self.file)),
                MetadataField::new("line", Integer(start.into())),
                MetadataField::new("type", Metadata(subroutine)),
                MetadataField::new("scopeLine", Integer(start.into())),
                MetadataField::new("spFlags", MetadataFieldValue::DispFlags(flags)),
                MetadataField::new("unit", Metadata(self.unit)),
                MetadataField::new("retainedNodes", Metadata(editor.metadata_tuple(variables)?)),
            ],
        )
        .distinct();
        editor.metadata_set(scope, MetadataKind::Specialized(program))?;
        editor
            .globals()
            .edit_function(function.id())?
            .set_metadata(MetadataAttachmentKind::Dbg, scope)
    }

    fn variable(
        &mut self,
        editor: &mut ModuleEditor<'module, B>,
        scope: MetadataId<B>,
        location: &InstructionLocation<'module, B>,
        anchor: InstructionView<'module, B>,
    ) -> IrResult<MetadataId<B>> {
        let module = self.module;
        let value = if location.instruction.ty().is_void() {
            module.i32_type().const_int(0_u32).as_constant().as_erased()
        } else {
            location.instruction.to_erased()
        };
        let variable_type = self.variable_type(editor, value.ty())?;
        let variable = editor.metadata_specialized(node(
            DiLocalVariable,
            [
                MetadataField::new("name", Text(next(&mut self.next_variable)?.to_string())),
                MetadataField::new("scope", Metadata(scope)),
                MetadataField::new("file", Metadata(self.file)),
                MetadataField::new("line", Integer(location.line.into())),
                MetadataField::new("type", Metadata(variable_type)),
            ],
        ))?;
        let expression = editor.metadata_specialized(node(DiExpression, []))?;
        editor.push_instruction_debug_record(
            anchor.to_erased().id(),
            DebugRecord::Variable(DebugVariableRecord::new(
                DebugVariableRecordKind::Value,
                DebugMetadataOperand::Value(value.id()),
                variable,
                expression,
                location.metadata,
            )),
        )?;
        Ok(variable)
    }

    fn variable_type(
        &mut self,
        editor: &mut ModuleEditor<'module, B>,
        ty: Type<'module, B>,
    ) -> IrResult<MetadataId<B>> {
        let size = SizedType::try_from(ty).map_or(0, |ty| {
            self.module
                .as_view()
                .data_layout()
                .type_alloc_size_in_bits(ty)
                .known_min_value()
        });
        if let Some(&ty) = self.types.get(&size) {
            return Ok(ty);
        }
        let ty = editor.metadata_specialized(node(
            DiBasicType,
            [
                MetadataField::new("name", Text(format!("ty{size}"))),
                MetadataField::new("size", Integer(size.into())),
                MetadataField::new("encoding", Enum("DW_ATE_unsigned".into())),
            ],
        ))?;
        self.types.insert(size, ty);
        Ok(ty)
    }
}

fn next(counter: &mut u32) -> IrResult<u32> {
    let current = *counter;
    *counter = current
        .checked_add(1)
        .ok_or(IrError::DebugifyCounterExhausted)?;
    Ok(current)
}

/// Debugify.cpp::findTerminatingInstruction, through the musttail and
/// deoptimize checks in BasicBlock.cpp.
fn terminating_instruction<B: ModuleBrand>(
    locations: &[InstructionLocation<'_, B>],
) -> Option<usize> {
    let last = locations.len().checked_sub(1)?;
    if let Classified::Term(TerminatorKind::Ret(ret)) = locations[last].instruction.classify()
        && let Some(previous) = last.checked_sub(1)
    {
        let before_return = locations[previous].instruction;
        let musttail = match ret.return_value() {
            None => Some(previous),
            Some(value) if value == before_return.to_erased() => {
                if matches!(
                    before_return.classify(),
                    Classified::Inst(InstructionKind::Cast(CastKind::BitCast(_)))
                ) {
                    previous.checked_sub(1).filter(|&candidate| {
                        before_return.operand(0)
                            == Some(locations[candidate].instruction.to_erased())
                    })
                } else {
                    Some(previous)
                }
            }
            Some(_) => None,
        };
        if let Some(index) = musttail
            && let Classified::Inst(InstructionKind::Call(call)) =
                locations[index].instruction.classify()
            && call.tail_call_kind() == TailCallKind::MustTail
        {
            return Some(index);
        }
        if let Classified::Inst(InstructionKind::Call(call)) = before_return.classify()
            && let Callee::Direct(callee) = call.classify_callee()
            && callee.intrinsic_id() == Some(IntrinsicId::EXPERIMENTAL_DEOPTIMIZE)
        {
            return Some(previous);
        }
    }
    Some(last)
}
