"""Invoke the archived stdio transport. Record actual downstream display strings."""
import sys,json,importlib.util
from pathlib import Path
here=Path(__file__).resolve().parent
spec=importlib.util.spec_from_file_location('wire',here.parent/'emission/editor.py')
wire=importlib.util.module_from_spec(spec)
spec.loader.exec_module(wire)
probes={
"examples/attached.rs":[("hover","key = reg.id","key"),("hover","previous = b.read","previous"),
("definition","b.assign(&reg","assign"),("completion","b.assign(&reg","b."),("completion","reg.id()","reg.")],
"examples/retained.rs":[("hover","plan = Words","plan"),("hover","pair = b.match_width","pair"),
("hover","pair = b.admit_pair","pair"),("hover","adjusted = b","adjusted"),
("definition","adjusted.retain_with","retain_with"),("completion","x.signed64","x."),("references","struct Work","Work")],
"examples/frontend.rs":[("hover","x = b.extend","x"),("definition","let x = b.extend","extend"),("hover","y = add_literal","y"),("hover","x: Word","Word"),
("hover","source = b.field_gep","source"),("definition","row, Row::PAYLOAD","PAYLOAD"),
("definition","row, Row::VALUE","VALUE"),("completion","row, Row::VALUE","Row::"),
("hover","reg = x","reg"),("hover","sum = b.int_add(reg","sum"),("references","fn generate<","generate")],
"examples/signatures.rs":[("hover","args = unpack","args"),("hover","args = b.params","args"),
("hover","call = b.variadic","call"),("hover","args = b.arguments","args"),
("completion","call.review_bundle","call."),("completion","args.push(a)","args."),
("definition","b.call_runtime(p, &wrong","call_runtime"),("references","type Packet =","Packet")],
"src/lists.rs":[("implementation","pub trait CallInput","CallInput")],
"examples/session.rs":[("hover","reg = out.local","reg"),("hover","head = b.destination","head"),
("hover","join = b.br","join"),("hover","previous = entry.admit","previous"),
("definition","join = b.br","br"),("definition","saved.assign","assign"),("completion","head.with_args","head."),("completion","join.param","join.")],

"examples/records.rs":[
("expand","derive(IrStruct)]\npub struct Header","IrStruct"),
("hover","records = entry","records"),
("hover","record = entry.array_gep","record"),
("hover","header = entry.field","header"),
("hover","offset = entry.field","offset"),
("hover","next = entry.int_add(old, 4","next"),
("hover","tail = list","tail"),
("hover","loaded = pick","loaded"),
("hover","access = p.interpret","access"),
("hover","input = dynamic","input"),
("completion","header = entry.field_gep(record, Record::HEADER)","Record::"),
("completion","let word = p.interpret","p."),
("definition","offset = entry.field_gep(header, Header::OFFSET)","OFFSET"),
("references","pub struct Header","Header"),
("definition","header = entry.field_gep","field_gep")],
"examples/calls.rs":[("hover","indirect = target","indirect"),("hover","first = block.call","first"),
("completion","callee = block.bind","block."),("definition","second = block.call","call")],
"examples/vectors.rs":[("hover","runtime = sum","runtime"),("hover","mask = s.vector","mask"),("hover","lane = f.extract","lane"),("definition","result = real.fadd","fadd")],
"src/memory.rs":[("implementation","pub trait Path:","Path"),("references","pub fn field_gep","field_gep")],
"examples/program.rs":[
("hover","a = entry.int_add","a"),
("hover","b = wide.zext","b"),
("hover","pair = dyn_math","pair"),
("hover","t = twice(&mut dyn_math","t"),
("hover","entry.int_add(x, y)","int_add"),
("completion","entry.int_add(x, y)","entry."),
("completion","out.int_add(x, x)","out."),
("definition","wide.zext::<i64>","zext"),
("references","fn twice<","twice"),
("expand","bind_module!(m","bind_module")],
"examples/symbols.rs":[
("hover","key = v.id","key"),("hover","slot = m.vacant","slot"),
("definition","m.declare::<Sum>","declare"),
("completion","Name::new(\"decl\")","Name::"),("completion","m.declare::<Sum>","m.")],
"src/numbers.rs":[("implementation","pub trait Exact:","Exact"),("references","pub fn int_add","int_add")],
}
def pos(s):
    return dict(line=s.count("\n"),character=len(s.split("\n")[-1].encode("utf-16-le"))//2)

def run():
    report={}
    for file,items in probes.items():
        path=here/file
        doc=dict(uri=path.as_uri())
        text=path.read_text()
        wire.send(method="textDocument/didOpen",params={"textDocument":dict(**doc,text=text,languageId="rust",version=1)})
        result={}
        if file.startswith("examples/"):
            hints=wire.call("textDocument/inlayHint",dict(textDocument=doc,range=dict(start=pos(""),end=pos(text))))
            result["hints"]=[(h["position"]["line"]+1,''.join(x['value'] for x in h['label']) if isinstance(h['label'],list) else h['label']) for h in hints if h.get("kind")==1]
        for kind,anchor,part in items:
            assert text.count(anchor)==1,(file,anchor)
            i=text.index(anchor)+anchor.index(part)+(len(part) if kind=="completion" else 0)
            method="rust-analyzer/expandMacro" if kind=="expand" else "textDocument/"+kind
            args=dict(textDocument=doc,position=pos(text[:i]))
            if kind=="references": args["context"]=dict(includeDeclaration=False)
            raw=wire.call(method,args)
            assert raw,(file,kind,anchor)
            if kind=="hover": val=raw["contents"]["value"].strip()
            elif kind=="completion":
                entries=raw["items"] if isinstance(raw,dict) else raw
                val=sorted(set(x["label"].split("(")[0] for x in entries if x.get("kind") in [2,3,5,6,10,20,21,22]))
            elif kind=="expand": val=raw["expansion"]
            else:
                val=[(r.get("uri") or r["targetUri"]).removeprefix(here.as_uri()+"/").split("file://")[-1].split("/.rustup/")[-1]+":"+str((r.get("range") or r["targetSelectionRange"])["start"]["line"]+1) for r in raw]
            result[kind+" "+anchor]=val
        report[file]=result
    print(json.dumps(report,indent=2,ensure_ascii=False))
if __name__=="__main__" and "--real" in sys.argv:
    import subprocess as sp,tempfile
    with tempfile.TemporaryDirectory() as d:
        path=Path(d)
        (path/"src").mkdir()
        (path/"src/main.rs").write_text((here/"current.rs").read_text())
        crates=here.parents[4]/"crates"
        (path/"Cargo.toml").write_text(f"""[package]
name="real-observer"
version="0.0.0"
edition="2024"
[dependencies]
llvmkit-ir={{path="{crates}/llvmkit-ir"}}
llvmkit-asmparser={{path="{crates}/llvmkit-asmparser"}}
[profile.dev]
debug=0
""")
        (path/"Cargo.lock").write_text((here.parents[4]/"Cargo.lock").read_text())
        sp.run(["cargo","metadata","--format-version=1"],cwd=path,check=True,stdout=sp.DEVNULL)
        here=path
        probes={"src/main.rs":[("hover","observed = m.resolve","observed"),
                ("hover","pair = b.resolve","pair"),("hover","admitted = checked","admitted"),
                ("hover","op = inst.classify","op"),("references","fn roles<","roles"),
                ("completion","observed.as_view","observed."),("completion","count(x: &impl Occurrences) -> usize {\\n        x.operands".replace("\\n","\n"),"x."),
                ("definition","= m.resolve(rebuilt)","resolve"),
                ("implementation","pub trait Occurrences","Occurrences")]}
        wire.run(path,run)
elif __name__=="__main__":wire.run(here,run)
