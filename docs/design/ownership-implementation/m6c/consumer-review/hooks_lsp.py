"""Second production visit. Include the actual external step and arm calls."""
from production_lsp import query,IR,ROOT,editor

def inspect():
    for tail,anchor,symbol,kind in [
        ("function_signature","fn next_function_param<'ctx","next_function_param","refs"),
        ("function_signature","pub trait FunctionParamList:","FunctionParamList","impl"),
        ("function_signature","pub trait FunctionParam:","FunctionParam","impl"),
        ("function_signature","pub trait CallArgs<","CallArgs","impl"),
        ("module","pub fn add_typed_function_of<","add_typed_function_of","refs"),
        ("basic_block","pub fn call<A>(self, args: A)","call","refs"),
        ("ir_builder","pub fn br_call<","br_call","refs"),
        ("instruction","pub fn operand_occurrences(","operand_occurrences","hover"),
        ("ssa_builder","pub fn declare_int_var<","declare_int_var","refs"),
        ("step","pub fn step(&mut self)","step","refs"),
        ("step","let next = b.ins()?.int_sub","next","hover"),
        ("step","b.ins()?.int_sub","int_sub","defn"),
        ("step","let regs = self.registers;","regs","hover"),
    ]:
        file=IR+tail+".rs" if tail!="step" else "crates/llvmkit-ir/examples/lifter_session/src/main.rs"
        assert (ROOT/file).read_text().count(anchor)==1,anchor
        r=query(file,anchor,symbol,kind)
        if kind=="hover":
            print(symbol, r["contents"]["value"].strip())
        else:
            print(symbol,kind,len(r),sorted({(v.get("uri") or v["targetUri"]).split("/")[-1] for v in r})[:8])
if __name__=="__main__":
    editor.run(ROOT,inspect)
