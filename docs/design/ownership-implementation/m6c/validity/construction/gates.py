"""Inventory calls to the current publication mechanism, including exclusions.
Run from the checkout. Pure source indexing, no build or source changes.
"""
import re
from collections import Counter
from pathlib import Path

SRC = Path(__file__).resolve().parents[6] / 'crates/llvmkit-ir/src'
tests = {
    'analysis/value_tracking.rs': (7564,),
    'constant_fold.rs': (3978,),
    'module/identity_admission_tests.rs': (21,69,114,172,245,313,363,419,472,480),
    'module/publication_authority.rs': (163,174),
    'module.rs': (1607,1838,1894,2026,2088,2093,2096),
    'pass_context.rs': (5131,5364),
    'value_symbol_table.rs': (290,346,354,384),
    'value_symbol_table_tests/exhaustion.rs': (26,44,164),
    'verifier.rs': (7433,),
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
excluded = set()
print('| Family | Start | Enclosing source location |')
print('| --- | --- | --- |')
for path in sorted(SRC.rglob('*.rs')):
    name = path.relative_to(SRC).as_posix()
    func = None
    for i,line in enumerate(path.read_text().splitlines(),1):
        code = line.split('//')[0]
        header = re.search(r'\bfn\s+(\w+)',code)
        if header:
            func = header[1]
        start = re.search(r'\.(begin_publication|begin_semantic_edit|publishing_constant\.replace)\(', code)
        if not start:
            continue
        if i in tests.get(name, ()):
            excluded.add((name,i))
            continue
        family = families[name]
        counts[family] += 1
        link = f'../../../../../../crates/llvmkit-ir/src/{name}#L{i}'
        print(f'| {family} | {start[1]} | [`{name}:{i} {func}`]({link}) |')
assert excluded == {(name,i) for name,rows in tests.items() for i in rows}
print(f'\n{sum(counts.values())} locations. {len(excluded)} test locations excluded.\n')
for family, count in sorted(counts.items()):
    print(f'* {family} {count}')
