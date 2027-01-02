"""Production LSP through the existing M6C client."""
from pathlib import Path
import sys
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"erasure"))
from symbols import IR, ROOT, editor, query
def inspect():
    for unit,anchor,symbol,kind in [
        ("ir_builder","pub fn int_add<W, Lhs, Rhs, Name>","int_add","hover"),
        ("ir_builder","self.int_add_with_flags::<W, Lhs, Rhs, Name>","int_add_with_flags","defn"),
        ("ir_builder","fn append_unnamed_value_with(","append_unnamed_value_with","refs"),
        ("ir_builder","let id = push_instruction(edit, ty, Some(bb_id), kind, name);","push_instruction","defn"),
        ("ir_builder","None => bb.append_instruction(edit, id),","append_instruction","defn"),
        ("llvm_context","pub(crate) fn add_use(&self, value: ValueSlot, edge: ValueUse)","add_use","refs"),
        ("llvm_context","self.use_list_mut(value).push_front(edge);","push_front","defn"),
        ("value","pub(super) struct ValueData {","ValueData","refs"),
        ("instruction","pub(super) enum InstructionKindData {","InstructionKindData","refs"),
    ]:
        answer=query(IR+unit+".rs",anchor,symbol,kind)
        assert answer,anchor
        if kind=="hover":
            print(symbol,answer["contents"]["value"].strip())
        else:
            paths=sorted({(a.get("uri") or a["targetUri"]).split("/")[-1]+":"+str((a.get("range") or a["targetSelectionRange"])["start"]["line"]+1) for a in answer})
            print(symbol,kind,len(answer),paths[:12])
if __name__=="__main__":
    editor.run(ROOT,inspect)
