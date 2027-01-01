"""Inventory calls to the current publication mechanism, including exclusions.
Run from the checkout. Pure source indexing, no build or source changes.
"""
import re
from collections import Counter
from pathlib import Path

SRC = Path(__file__).resolve().parents[6] / 'crates/llvmkit-ir/src'
tests = {
    'analysis/value_tracking.rs': {
        'fabricate_instruction': 1,
    },
    'constant_fold.rs': {
        'public_mask_decode_rejects_an_interrupted_owner': 1,
    },
    'module/identity_admission_tests.rs': {
        'interrupted_globals_refuse_new_snapshots_and_preserve_old_membership': 1,
        'interrupted_metadata_refuses_new_ids_and_flag_snapshots': 1,
        'interrupted_type_and_comdat_indexes_refuse_new_lookups': 1,
        'interrupted_owner_refuses_fresh_signature_evidence': 1,
        'interrupted_symbol_table_cannot_issue_named_ids': 1,
        'only_live_instructions_can_narrow_for_edits': 1,
        'validate': 1,
        'interrupted_aggregate_cannot_be_folded_by_projection': 1,
        'verified_pass_exit_reuses_only_current_walks': 2,
    },
    'module/publication_authority.rs': {
        'begin_semantic_edit': 1,
        'begin_publication': 1,
    },
    'module.rs': {
        'flag_changes_expire_matches_on_a_shared_revision': 1,
        'void_producers_report_only_publication_failures': 1,
        'use_order_checks_owner_and_publishes_only_real_changes': 1,
        'interrupt': 1,
        'interrupted_emission_cannot_publish_verification': 3,
    },
    'pass_context.rs': {
        'body_snapshot_and_worklist_require_coherence_at_capture': 1,
        'analysis_repaired_reflects_the_edit': 1,
    },
    'value_symbol_table.rs': {
        'create_value_name': 1,
        'the_unique_name_counter_wraps_like_upstreams_uint32_t': 2,
        'checked_name_publication_preserves_the_next_suffix_on_refusal': 1,
    },
    'value_symbol_table_tests/exhaustion.rs': {
        'a_full_suffix_cycle_refuses_insertion_without_changing_bindings': 2,
        'suffix_exhaustion_inside_a_parameter_batch_is_atomic': 1,
    },
    'verifier.rs': {
        'fabricate_instruction': 1,
    },
}
classes = {
    "Builder": "ir_builder layout_token ssa_builder",
    "Structure": "basic_block phi_insertion cfg_edit_plan region_clone",
    "Edits": "pass_context instruction instructions value analysis/demanded_bits",
    "Declarations": "function global_value module inline_asm module/identified_types struct_schema value_symbol_table",
    "References": "module/metadata_edit module/named_metadata constants auto_upgrade",
    "Dispatch": "module/publication_authority",
    "Constant users": "llvm_context",
}
families = {path+'.rs':family for family,paths in classes.items() for path in paths.split()}
counts = Counter()
excluded = Counter()
print('| Family | Start | Enclosing source location |')
print('| --- | --- | --- |')
for path in sorted(SRC.rglob('*.rs')):
    name = path.relative_to(SRC).as_posix()
    func = None
    for line in path.read_text().splitlines():
        code = line.split('//')[0]
        header = re.search(r'\bfn\s+(\w+)',code)
        if header:
            func = header[1]
        start = re.search(r'\.(begin_publication|begin_semantic_edit|publishing_constant\.replace)\(', code)
        if not start:
            continue
        # The non-test impl on PublicationAuthority delegates to the public gate.
        dispatch = (name == 'module/publication_authority.rs' and
                    func == 'begin_semantic_edit' and 'self.begin_publication(None)' in code)
        if func in tests.get(name, ()) and not dispatch:
            excluded[name,func] += 1
            continue
        family = families[name]
        counts[family] += 1
        link = f'../../../../../../crates/llvmkit-ir/src/{name}'
        print(f'| {family} | {start[1]} | [`{name} → {func}`]({link}) |')
assert excluded == {(name,f):n for name,group in tests.items() for f,n in group.items()}
print(f'\n{sum(counts.values())} locations. {sum(excluded.values())} test locations excluded.\n')
for family, count in sorted(counts.items()):
    print(f'* {family} {count}')
