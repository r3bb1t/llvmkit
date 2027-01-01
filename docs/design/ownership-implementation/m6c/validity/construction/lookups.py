"""Repeat rust-analyzer definition lookups by symbol and source expression."""
from pathlib import Path
import re
import subprocess as sp

REPO = Path(__file__).resolve().parents[6]
anchors = [
    ('ir_builder.rs', 'ret', 'admit_return', 'let v = admit_return::<R, _, _>(value, self.mutable_ref(), || {'),
    ('ir_builder.rs', 'ret', 'append_ret', 'let inst = self.append_ret(Some(v))?;'),
    ('ir_builder.rs', 'switch_over_seeded_edges', 'require_room', 'crate::instr_types::HungOffOperands::Switch.require_room(0, cases.len())?;'),
    ('ssa_builder.rs', 'seal_block', 'complete_block', 'self.complete_block(block_id)'),
    ('verifier.rs', 'check_call', 'fn_ty_data', 'let Some((_ret, params, is_var_arg)) = fn_ty_data.as_function() else {'),
    ('ir_builder.rs', 'publish_void', 'append_unnamed_value', 'self.append_unnamed_value(self.module.context().void(), kind)'),
    ('ir_builder.rs', 'append_unnamed_value_with', 'begin_publication', '.begin_publication(S::writer_revision(&self.publication))?;'),
    ('module/publication_authority.rs', 'begin_publication', 'require_publishable', 'owner.require_publishable()?;'),
    ('module.rs', 'require_uninterrupted', 'publishing_constant', 'if self.context().publishing_constant()'),
    ('pass_context.rs', 'apply_cfg_edit', 'apply', 'crate::cfg_edit_plan::apply('),
    ('cfg_edit_plan.rs', 'apply', 'admit', '.admit(module.capability_ref(), CfgPlanError::StalePremise)?;'),
    ('pass_context.rs', 'into_pa', 'matches_analysis_revision', '&& module.matches_analysis_revision(self.revision)'),
    ('function.rs', 'append_basic_block', 'block_declarations', 'layout.block_declarations(self)?.append(name)'),
    ('ir_builder.rs', 'at_end', 'try_position_at_end', 'IrBuilder::new_for::<R>(key).try_position_at_end(bb)'),
    ('ir_builder.rs', 'int_add', 'int_add_with_flags', 'self.int_add_with_flags::<W, Lhs, Rhs, Name>(lhs, rhs, AddFlags::new(), name)'),
    ('ir_builder.rs', 'append_ret', 'publish_void', 'self.publish_void(InstructionKindData::Ret(payload))'),
]
for file, method, symbol, expression in anchors:
    relative = Path("crates/llvmkit-ir/src") / file
    candidates = []
    parent = None
    for number, line in enumerate((REPO / relative).read_text().splitlines(), 1):
        m = re.search(r'\bfn\s+(\w+)', line.split('//')[0])
        if m:
            parent = m[1]
        if parent == method and line.strip() == expression:
            word = re.search(r"\b" + symbol + r"\b", line)
            candidates.append((str(number), str(word.start() + 1)))
    position, = candidates
    hit = sp.check_output(["ra", "def", relative, *position], text=True, cwd=REPO).strip()
    assert hit, (file, method, symbol)
    print(f"{file} {method} -> {symbol}   {hit}")
