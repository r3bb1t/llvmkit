"""Production navigation using real rust-analyzer requests over stdio."""
from pathlib import Path
import sys
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"erasure"))
from symbols import IR, ROOT, editor, query


def inspect():
    for unit,anchor,symbol,mode in [
        ("basic_block", "fn retire_parameters(&self,", "retire_parameters","refs"),
        ("basic_block", "fn block_parameter_phis<'ctx,", "block_parameter_phis","refs"),
        ("ir_builder", "let params = block_parameter_phis(module, target.", "block_parameter_phis","defn"),
        ("ir_builder", "pub fn br_call<Params>", "br_call","refs"),
        ("ssa_builder", "self.state.preds.entry(target).or_default().push(src)", "preds","hover"),
        ("ssa_builder", "fn admit_target(&self", "admit_target","refs"),
        ("ssa_builder", "self.cursor.make_phi(&edit, block, data.ty)", "make_phi","defn"),
        ("ssa_builder", "fn try_remove_trivial_phi(", "try_remove_trivial_phi","refs"),
        ("ssa_builder", "handle.replace_and_erase_in(&edit, replacement);","replace_and_erase_in","defn"),
    ]:
        out=query(IR+unit+".rs",anchor,symbol,mode)
        assert out,symbol
        if mode=="hover":
            print(symbol,out["contents"]["value"][:210])
        else:
            print(symbol,mode,len(out),sorted(set((o.get("uri") or o["targetUri"]).split("/")[-1]
                                                  for o in out))[:12],flush=True)


editor.run(ROOT,inspect)
