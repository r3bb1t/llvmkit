"""A cross-check of the recommendation, not a proof of implementation coverage."""
from collections import Counter
import os
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parent
SRC = HERE.parents[4] / "crates/llvmkit-ir/src"
# A primary table is chosen for every public spelling. Effects compose.
RULES = [
    ("Excluded surface", r".*erased.*|declare_intrinsic_in|intrinsic_.*"),
    ("SSA construction", r"declare_.*|def_.*|use_.*|for_function|state|.*positioned|create_block|seal_block|ins|current_block|switch_to_block|clear_position|owner|.*_count|finish|with_folder_for_function"),
    ("Identity and loans", r"position_.*|.*insert_point|unposition|at_end|try_position_.*|with_position|insert_block|into_insert_block|try_view|resolve|available_value|id|with_folder|fold_writer|admit_integer_pair"),
    ("Block contracts", r"append_block.*|.*phi.*|br.*|cond_br.*|switch.*|ret|ret_void|unreachable|indirectbr"),
    ("Calls and special control", r"typed_call_builder|call.*|indirect_.*|inline_asm.*|invoke.*|va_arg|varargs_call|landingpad|resume|catch_.*|cleanup_.*|attrs.*|tail|no_tail|must_tail|operand_bundles.*|arg"),
    ("Memory", r".*alloca.*|.*_gep.*|gep.*|.*ptr_add|.*load.*|store.*|typed_store.*|read_field|write_field|admit_memory_address|atomic.*|fence|volatile|align|sync_scope|swifterror|addr_space|global_string|extract_cmpxchg.*"),
    ("Casts", r"bitcast.*|addrspace_cast|fp_(?:ext|trunc|to_).*|(?:ui|si)_to_fp.*|int_to_ptr|ptr_to_.*|pointer_cast|(?:trunc|zext|sext).*"),
    ("Selection and projections", r"select.*|extract_.*|insert_.*|array_.*|vector_(?:extract|insert|splat).*|shuffle_vector|struct_poison|try_struct_poison"),
    ("Arithmetic", r"int_.*|vector_int_.*|fp_.*|icmp_.*|fcmp_.*|pointer_cmp|is_null|is_not_null|freeze|literal|.*fast_math_flags"),
    ("Shared effects", r"typed.*|new.*|int|fp|pointer|array|name|build|push_instruction_debug_record"),
]


def surface():
    groups = {label: set() for label, _ in RULES}
    for path in ["ir_builder.rs", "ir_builder/position.rs", "ir_builder/folder.rs", "ssa_builder.rs"]:
        source = (SRC / path).read_text()
        names = set(re.findall(r"^\s*pub (?:const )?fn (\w+)", source, re.M))
        outcomes = set(re.findall(r"^\s+(\w+_outcome),\s*\w+,", source, re.M))
        assert source.count("_binary_outcome!(") == len(outcomes)
        print(path, len(names), "spellings +", len(outcomes), "macro outcomes", file=sys.stderr)
        for name in sorted(names | outcomes):
            for label, pattern in RULES:
                if re.fullmatch(pattern, name):
                    groups[label].add(name)
                    break
            else:
                raise ValueError((path, name))
    index = (HERE / "methods.md").read_text() if "--surface" not in sys.argv else None
    for label, methods in groups.items():
        anchor = label.replace(" ", "-").lower()
        heading = f"### [{label}](matrix.md#{anchor})"
        if index is not None:
            section = index.split(heading + "\n", 1)[1].split("\n### ", 1)[0]
            actual = set(re.findall(r"\x60(\w+)\x60", section))
            assert methods == actual, (label, methods-actual, actual-methods)
        print(heading + "\n")
        print(" ".join(f"\x60{m}\x60" for m in sorted(methods)), end="\n\n")


def check():
    src = Path(os.environ["LLVM_SOURCE"]) / "include/llvm/IR/Instruction.def"
    names = re.findall(r"^HANDLE_\w+_INST\s*\(\s*\d+,\s*(\w+)\s*,", src.read_text(), re.M)
    doc = (HERE / "matrix.md").read_text()
    groups = re.findall(r"^\| ([A-Z]\w*(?:, [A-Z]\w*)*) \|", doc, re.M)
    actual = Counter(x for group in groups for x in group.split(", "))
    expected = Counter(names)
    assert expected and actual == expected, (expected-actual, actual-expected)
    for label, _ in RULES:
        assert "\n## " + label + "\n" in doc, label
    print(len(names), "release opcodes, exactly once", file=sys.stderr)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Require Python assertions")
    surface()
    if "--surface" not in sys.argv:
        check()
