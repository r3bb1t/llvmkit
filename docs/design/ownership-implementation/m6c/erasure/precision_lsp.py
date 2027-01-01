"""Production workspace queries, sharing the M6C rust-analyzer stdio client."""
from symbols import IR, ROOT, editor, query


def run():
    probes = [
        ("analysis/demanded_bits.rs", "pub fn demanded_bits<'ctx", "demanded_bits", "refs"),
        ("analysis/demanded_bits.rs", "pub fn is_instruction_dead<'ctx", "is_instruction_dead", "refs"),
        ("analysis/demanded_bits.rs", "self.alive_bits.get(&value.slot_trusting_same_module())",
         "slot_trusting_same_module", "defn"),
        ("value_id.rs", "pub trait ViewIn<'ctx", "ViewIn", "impl"),
        ("int_width.rs", "pub trait WiderThan<W", "WiderThan", "impl"),
        ("vec_len.rs", "pub trait VecLen:", "VecLen", "impl"),
        ("derived_types.rs", "pub struct VectorType<'ctx", "VectorType", "refs"),
        ("ir_builder.rs", "pub fn trunc_dyn<", "trunc_dyn", "refs"),
        ("ir_builder.rs", "pub fn vector_extract<", "vector_extract", "hover"),
        ("ir_builder.rs", "pub fn load<T, P, Name>", "load", "hover"),
        ("ir_builder.rs", "pub fn fp_trunc_dyn<", "fp_trunc_dyn", "hover"),
    ]
    for file, needle, name, kind in probes:
        answer = query(IR + file, needle, name, kind)
        if kind == "hover":
            print(name, answer["contents"]["value"][:480], flush=True)
        else:
            paths = [(x.get("uri") or x["targetUri"]).removeprefix(ROOT.as_uri() + "/")
                     for x in answer]
            print(name, kind, len(paths), sorted(set(paths))[:6], flush=True)


if __name__ == "__main__":
    editor.run(ROOT, run)
