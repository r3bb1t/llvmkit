//! Debug metadata for the loop fixture.

use llvmkit_ir::metadata::{
    DebugMetadataOperand, DebugRecord, DebugVariableRecord, DebugVariableRecordKind, DispFlags,
    MetadataAttachmentKind, MetadataField, MetadataFieldValue as Field, MetadataId, MetadataKind,
    SpecializedMetadataKind, SpecializedMetadataNode,
};
use llvmkit_ir::{
    DynBrand, FunctionValue, InstructionView, IrResult, LayoutToken, Module, ModuleFlagBehavior,
    NamedMetadataName, ValueId,
};

pub(super) const SOURCE_FILE: &str = "clone-loop.c";

// Numeric encodings from Dwarf.def and DICompileUnit::DebugEmissionKind.
const DW_LANG_C: i128 = 2;
const DW_ATE_SIGNED: i128 = 5;
const FULL_DEBUG: i128 = 1;

pub(super) struct LoopDebugInfo {
    variable: MetadataId<DynBrand>,
    expression: MetadataId<DynBrand>,
    location: MetadataId<DynBrand>,
}

impl LoopDebugInfo {
    pub(super) fn new<'module>(
        ir: &'module Module<DynBrand>,
        function: FunctionValue<'module, i32, DynBrand>,
    ) -> IrResult<Self> {
        use SpecializedMetadataKind::{
            DiBasicType, DiCompileUnit, DiExpression, DiFile, DiLocalVariable, DiLocation,
            DiSubprogram, DiSubroutineType,
        };

        let file = ir.metadata_specialized(SpecializedMetadataNode::new(DiFile).with_fields([
            MetadataField::new("filename", Field::String(SOURCE_FILE.into())),
            MetadataField::new("directory", Field::String(".".into())),
        ]))?;
        let unit = ir.metadata_specialized(
            SpecializedMetadataNode::new(DiCompileUnit)
                .distinct()
                .with_fields([
                    MetadataField::new("language", Field::Integer(DW_LANG_C)),
                    MetadataField::new("file", Field::Metadata(file)),
                    MetadataField::new("emissionKind", Field::Integer(FULL_DEBUG)),
                ]),
        )?;
        let units = ir.get_or_insert_named_metadata(NamedMetadataName::DbgCu);
        ir.named_metadata_add_operand(units, unit)?;
        ir.add_module_flag(
            ModuleFlagBehavior::Warning,
            "Debug Info Version",
            ir.metadata_constant(ir.i32_type().const_int(3_i32))?,
        )?;

        let int =
            ir.metadata_specialized(SpecializedMetadataNode::new(DiBasicType).with_fields([
                MetadataField::new("name", Field::String("int".into())),
                MetadataField::new("size", Field::Integer(32)),
                MetadataField::new("encoding", Field::Integer(DW_ATE_SIGNED)),
            ]))?;
        let types = ir.metadata_tuple([int, int, ir.metadata_node(MetadataKind::Null)?])?;
        let signature = ir.metadata_specialized(
            SpecializedMetadataNode::new(DiSubroutineType)
                .field(MetadataField::new("types", Field::Metadata(types))),
        )?;
        let scope = ir.metadata_specialized(
            SpecializedMetadataNode::new(DiSubprogram)
                .distinct()
                .with_fields([
                    MetadataField::new("name", Field::String("main".into())),
                    MetadataField::new("scope", Field::Metadata(file)),
                    MetadataField::new("file", Field::Metadata(file)),
                    MetadataField::new("line", Field::Integer(1)),
                    MetadataField::new("type", Field::Metadata(signature)),
                    MetadataField::new("scopeLine", Field::Integer(1)),
                    MetadataField::new("spFlags", Field::DispFlags(DispFlags::definition())),
                    MetadataField::new("unit", Field::Metadata(unit)),
                ]),
        )?;
        function.set_metadata(ir, MetadataAttachmentKind::Dbg, scope)?;

        Ok(Self {
            expression: ir.metadata_specialized(SpecializedMetadataNode::new(DiExpression))?,
            variable: ir.metadata_specialized(
                SpecializedMetadataNode::new(DiLocalVariable).with_fields([
                    MetadataField::new("name", Field::String("next".into())),
                    MetadataField::new("scope", Field::Metadata(scope)),
                    MetadataField::new("file", Field::Metadata(file)),
                    MetadataField::new("line", Field::Integer(2)),
                    MetadataField::new("type", Field::Metadata(int)),
                ]),
            )?,
            location: ir.metadata_specialized(
                SpecializedMetadataNode::new(DiLocation).with_fields([
                    MetadataField::new("line", Field::Integer(2)),
                    MetadataField::new("scope", Field::Metadata(scope)),
                ]),
            )?,
        })
    }

    pub(super) fn attach_location(
        &self,
        layout: &mut LayoutToken<'_, DynBrand>,
        instruction: &InstructionView<'_, DynBrand>,
    ) -> IrResult<()> {
        layout.set_instruction_metadata(
            instruction.to_erased().id(),
            MetadataAttachmentKind::Dbg,
            self.location,
        )
    }

    pub(super) fn record_next<'module>(
        &self,
        layout: &mut LayoutToken<'module, DynBrand>,
        before: &InstructionView<'module, DynBrand>,
        next: ValueId<DynBrand>,
    ) -> IrResult<()> {
        layout.push_instruction_debug_record(
            before.to_erased().id(),
            DebugRecord::Variable(DebugVariableRecord::new(
                DebugVariableRecordKind::Value,
                DebugMetadataOperand::Value(next),
                self.variable,
                self.expression,
                self.location,
            )),
        )
    }
}
