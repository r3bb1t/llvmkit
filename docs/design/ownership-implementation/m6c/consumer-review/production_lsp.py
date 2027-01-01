"""Query the unchanged source through the previous study's stdio client."""
from pathlib import Path
import sys
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"erasure"))
from symbols import IR, ROOT, editor, query

def inspect():
    for unit,anchor,symbol,kind in [
        ("typed_pointer_value","pub struct TypedPointerValue<","TypedPointerValue","refs"),
        ("typed_pointer_value","pub struct TypedPointerValueId<","TypedPointerValueId","refs"),
        ("typed_pointer_value","access.slot_trusting_same_module(),","slot_trusting_same_module","defn"),
        ("typed_pointer_value","pub fn access_type(self)","access_type","hover"),
        ("struct_schema","pub trait IrField:","IrField","impl"),
        ("int_width","pub trait IntWidth:","IntWidth","impl"),
        ("int_width","pub struct Width<const","Width","refs"),
        ("ir_builder","pub fn field_gep<","field_gep","hover"),
        ("ir_builder","pub fn typed_load<","typed_load","hover"),
        ("ir_builder","pub fn typed_load<","typed_load","refs"),
        ("ir_builder","pub fn zext<","zext","hover"),
        ("ir_builder","pub fn trunc_dyn<","trunc_dyn","hover"),
        ("ir_builder","pub fn typed_store<","typed_store","hover"),
        ("ir_builder","pub fn load_dynamic_access<","load_dynamic_access","refs"),
    ]:
        answer=query(IR+unit+".rs",anchor,symbol,kind)
        assert answer,anchor
        if kind=="hover":
            print(symbol,answer["contents"]["value"].split("```rust")[-1].split("```")[0][:850].lstrip("\n"),flush=True)
        else:
            paths=sorted({(a.get("uri") or a["targetUri"]).split("/")[-1] for a in answer})
            print(symbol,kind,len(answer),paths[:10],flush=True)
if __name__=="__main__":
    editor.run(ROOT,inspect)
