"""Query the production callback boundary and handwritten dispatch."""
from pathlib import Path
import sys
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from symbols import IR, ROOT, query, editor


def production():
    for tail, anchor, token, method in [
        ("ir_builder/folder.rs", "pub trait IrBuilderFolder<'ctx", "IrBuilderFolder", "impl"),
        ("ir_builder/folder.rs", "fn fold_cast_dyn(", "fold_cast_dyn", "refs"),
        ("ir_builder.rs", ".fold_cast_dyn(self.fold_writer(), opcode, value, dest)", "fold_cast_dyn", "defn"),
        ("ir_builder.rs", "fn checked_folded_value(", "checked_folded_value", "refs"),
        ("ir_builder.rs", "fn accept_folded_cast_int<W:", "accept_folded_cast_int", "refs"),
        ("ir_builder/position.rs", "fn admit_fold_availability(", "admit_fold_availability", "refs"),
        ("ir_builder.rs", "self.int_add_with_flags::<W, Lhs, Rhs, Name>(lhs, rhs, AddFlags::new(), name)", "int_add_with_flags", "defn"),
        ("ir_builder.rs", "fn int_binop_outcome<W", "int_binop_outcome", "hover"),
    ]:
        locations = query(IR+tail,anchor,token,method)
        assert locations,token
        if method=="hover":
            print(locations["contents"]["value"][:500])
        else:
            print(token,method,len(locations),
                  sorted({(loc.get("uri") or loc["targetUri"]).split("/")[-1] for loc in locations})[:4],
                  flush=True)


editor.run(ROOT, production)
