//! Callback discovery from `IR/AbstractCallSite.cpp`.

use crate::IrError::InvalidCallbackCalleeMetadata;
use crate::constant_range::metadata_constant_int;
use crate::instr_types::CallBaseParts;
use crate::metadata::{MetadataAttachmentKind, MetadataKind};
use crate::module::ModuleRef;
use crate::module_flags::resolve_metadata_ref;
use crate::{IrResult, ModuleBrand, ReadOnly};

/// `AbstractCallSite::getCallbackUses`, retaining entry order and duplicates.
/// The eager call graph only reads the callback-callee operand, so the
/// forwarding map for callback arguments is left to consumers that need it.
pub(crate) fn callback_callee_indices<B: ModuleBrand>(
    call: CallBaseParts<'_>,
    module: ModuleRef<'_, B, ReadOnly>,
) -> IrResult<Vec<usize>> {
    let Some(broker) = call.called_function(module) else {
        return Ok(Vec::new());
    };
    let Some(attachment) = broker.metadata()?.get(&MetadataAttachmentKind::Callback) else {
        return Ok(Vec::new());
    };

    let metadata = module.module().metadata_store();
    let node = |slot| resolve_metadata_ref(&metadata, slot).and_then(|id| metadata.get(id));
    let Some(MetadataKind::Tuple { operands, .. }) = node(attachment.slot_in(module.id())?) else {
        return Err(InvalidCallbackCalleeMetadata);
    };

    let mut indices = Vec::with_capacity(operands.len());
    for operand in operands {
        let Some(MetadataKind::Tuple { operands, .. }) = node(operand.slot_trusting_same_module())
        else {
            return Err(InvalidCallbackCalleeMetadata);
        };
        let Some(index) = operands.first().filter(|_| operands.len() >= 2) else {
            return Err(InvalidCallbackCalleeMetadata);
        };
        let index = resolve_metadata_ref(&metadata, index.slot_trusting_same_module())
            .and_then(|index| metadata_constant_int(module.module(), &metadata, index))
            .filter(|(_, value)| value.bit_width() == 64)
            .and_then(|(_, value)| value.try_zext_u64())
            .ok_or(InvalidCallbackCalleeMetadata)?;
        // Upstream skips a metadata index past the end of the actual call.
        if let Ok(index) = usize::try_from(index)
            && index < call.args.len()
        {
            indices.push(index);
        }
    }
    Ok(indices)
}
