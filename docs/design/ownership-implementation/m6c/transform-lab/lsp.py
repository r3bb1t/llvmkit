"""Invoke the archived stdio transport. Record actual downstream display strings."""
import sys,json,importlib.util
from pathlib import Path
here=Path(__file__).resolve().parent
spec=importlib.util.spec_from_file_location('wire',here.parent/'emission/editor.py')
wire=importlib.util.module_from_spec(spec)
spec.loader.exec_module(wire)
probes={'client.rs':[
 ("hover","let Some(add) = editor.next_add() {\n        let (lhs, rhs) = add.operands();\n        if rhs.is_zero() {\n            add.replace_with(lhs);","add"),
 ("hover","if rhs.is_zero() {\n            add.replace_with(lhs);","rhs"),
 ("hover","add.replace_with(lhs);","replace_with"),
 ("hover","mut work = Vec::new()","work"),
 ("hover","incoming in phi.incoming()","incoming"),
 ("completion","add.replace_with(lhs);","add."),
 ("completion","editor.simplify_cfg();","editor."),
 ("completion","call.callee(), call.argument()","call."),
 ("completion","if rhs.is_zero() {\n            add.replace_with(lhs);","rhs."),
 ("definition","add.replace_with(lhs);","replace_with"),
 ("definition","editor.simplify_cfg();","simplify_cfg"),
 ("references","fn pipeline(editor","pipeline"),
 ("references","fn combine(editor","combine")
],"opclient.rs":[
 ("hover","let Some(binary) = editor.next_binary()","binary"),
 ("hover","binary.set_operands(rhs, lhs)","set_operands"),
 ("completion","binary.set_operands(rhs, lhs)","binary."),
 ("definition","binary.set_operands(rhs, lhs)","set_operands"),
 ("references","fn identities(editor","identities")
]}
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
        if file.endswith(".rs"):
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

wire.run(here,run)
