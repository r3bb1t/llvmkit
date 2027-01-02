"""Invoke the archived stdio transport. Record actual downstream display strings."""
import sys,json,importlib.util
from pathlib import Path
here=Path(__file__).resolve().parent
spec=importlib.util.spec_from_file_location('wire',here.parent/'emission/editor.py')
wire=importlib.util.module_from_spec(spec)
spec.loader.exec_module(wire)
probes={
 "consumer.rs":[("hover","saved = entry.call","saved"),("hover","summary = Query::new","summary"),("hover","captured = module.view()","captured"),("hover","local = editor.local()","local"),("completion","saved = entry.call","entry."),("completion","local.replace_left(captured, x)","local."),("completion","local = editor.local()","editor."),("completion","module.run((simplify","module."),("definition","module.run((simplify","run"),("definition","local.replace_left(captured, x)","replace_left"),("references","fn simplify(e:","simplify")],
 "lib.rs":[("references","pub fn left(self","left"),("references","pub fn replace_left(","replace_left")]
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
        if file=="consumer.rs":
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
                val=[(r.get("uri") or r["targetUri"]).removeprefix(here.as_uri()+"/").removeprefix(original.as_uri()+"/").split("file://")[-1].split("/.rustup/")[-1]+":"+str((r.get("range") or r["targetSelectionRange"])["start"]["line"]+1) for r in raw]
            result[kind+" "+anchor]=val
        report[file]=result
    print(json.dumps(report,indent=2,ensure_ascii=False))

if __name__=="__main__":
    import os,subprocess
    # In the main harness the same file is also an internal cfg(test) module.
    # Ask about the public consumer from a separate Cargo root to avoid that ambiguity.
    original=here
    here=Path(os.environ['U'])/'standalone'
    here.mkdir(exist_ok=True)
    (here/'consumer.rs').write_text((original/'consumer.rs').read_text())
    (here/'Cargo.toml').write_text(f"""[package]
name="standalone"
version="0.0.0"
edition="2024"
[workspace]
[[bin]]
name="probe"
path="consumer.rs"
[dependencies]
editlab={{path="{original}"}}
""")
    subprocess.run(["cargo","generate-lockfile","--offline"],cwd=here,check=True)
    probes.pop('lib.rs')
    wire.run(here,run)
