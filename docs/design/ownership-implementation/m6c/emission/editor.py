"""Ask a real rust-analyzer over stdio about the external Cargo examples."""
import json
import os
from pathlib import Path
import queue
import subprocess as sp
import threading
import time

inbox = queue.Queue()
counter = 0

def receive():
    while True:
        size = None
        while line := server.stdout.readline():
            if line.lower().startswith(b"content-length:"):
                size = int(line.split(b":")[1])
            if not line.strip():
                break
        if size is None:
            return
        inbox.put(json.loads(server.stdout.read(size)))

def send(**body):
    data=json.dumps(dict(jsonrpc="2.0",**body)).encode()
    server.stdin.write(f"Content-Length: {len(data)}\r\n\r\n".encode()+data)
    server.stdin.flush()

def message():
    m = inbox.get(timeout=240)
    if "id" in m and "method" in m:
        result = [None] * len(m["params"]["items"]) if m["method"]=="workspace/configuration" else None
        send(id=m["id"],result=result)
    return m

def call(method,params):
    global counter
    for _ in range(12):
        counter+=1
        send(id=counter,method=method,params=params)
        while True:
            m=message()
            if m.get("id")==counter and "method" not in m:
                break
        if "result" in m:
            return m["result"]
        if m["error"]["code"] not in (-32801,-32802):
            raise RuntimeError(m)
        time.sleep(.2)
    raise RuntimeError(method)

def initialize():
    folder=dict(uri=root.as_uri(),name=root.name)
    options={"cargo":{"buildScripts":{"enable":True},"extraArgs":["--locked"]},
             "procMacro":{"enable":True},"checkOnSave":False,"numThreads":2}
    caps={"experimental":{"serverStatusNotification":True},
          "workspace":{"workspaceFolders":True},
          "textDocument":{"completion":{"completionItem":{"snippetSupport":True}},
                          "hover":{"contentFormat":["markdown"]},"inlayHint":{}}}
    call("initialize",dict(processId=os.getpid(),rootUri=folder["uri"],workspaceFolders=[folder],
                           capabilities=caps,initializationOptions=options))
    send(method="initialized",params={})
    while True:
        m=message()
        if m.get("method")=="experimental/serverStatus" and m["params"]["quiescent"]:
            break

def inspect(filename,probes,validate=None):
    path = root / "examples" / (filename+".rs")
    text = path.read_text()
    doc = dict(uri=path.as_uri())
    send(method="textDocument/didOpen",params={"textDocument":dict(**doc,text=text,languageId="rust",version=1)})
    for kind,needle,part in probes:
        assert text.count(needle)==1, needle
        offset=text.index(needle)+needle.index(part)+(len(part) if kind=="completion" else 1)
        before=text[:offset]
        position=dict(line=before.count("\n"),character=len(before.split("\n")[-1].encode("utf-16-le"))//2)
        result=call("textDocument/"+kind,dict(textDocument=doc,position=position))
        if kind=="completion":
            labels=sorted({item["label"].split("(")[0] for item in result["items"] if item.get("kind")==2})
            print(filename,kind,part,json.dumps(labels),flush=True)
            assert labels
            if validate is not None:
                validate(needle, set(labels))
                continue
            if part == "entry.":
                assert {"ret","int_add","int_add_named","int_add_with","load","fp_add"} <= set(labels)
                assert not set(labels).intersection({"switch","cond_br","br","parameter"})
            if part == "closed.":
                assert not set(labels).intersection({"ret","int_add","store","switch"})
            if filename == "signatures":
                expected = {"sink.":{"ret_void"}, "fp.":{"ret"}}
                assert set(labels).intersection({"ret","ret_void"}) == expected[part], labels
            if filename == "flow":
                roles={"b.":{"cond_br","switch"}, "a.":{"br"}, "exit.":{"parameter"}}
                assert set(labels).intersection(set.union(*roles.values())) == roles[part], labels
        else:
            value=result["contents"]["value"]
            print(filename,kind,part,json.dumps(value),flush=True)
            assert "unknown" not in value and "{unknown}" not in value

def run(workspace, probes):
    global root, server
    root = workspace
    print(sp.check_output(["rust-analyzer","--version"],text=True).strip(),flush=True)
    server = sp.Popen(["rust-analyzer"],cwd=root,stdin=sp.PIPE,stdout=sp.PIPE)
    threading.Thread(target=receive,daemon=True).start()
    try:
        initialize()
        probes()
    finally:
        if server.poll() is None:
            call("shutdown",None)
            send(method="exit",params={})
            server.wait(timeout=20)


def original():
    inspect("arithmetic",[
        ("completion","let a = entry.int_add(x, y)","entry."),
        ("hover","let a = entry.int_add(x, y)","int_add"),
        ("hover","let wide = entry.zext","wide"),
        ("hover","let smaller = choose","smaller"),
        ("hover","let test = entry.fcmp","test"),
        ("hover","let lhs = e.int_add","lhs"),
        ("hover","let defaulted = e.int_add","defaulted")
    ])
    inspect("completion",[
        ("hover","let right = end(left","right"),
        ("hover","let left = f.cond_br","left"),
        ("hover","let module = batch.apply","module"),
        ("hover","b.ret(adjusted)","ret"),
        ("completion","assert!(closed.ir()","closed.")
    ])
    inspect("memory",[
        ("completion","let old = entry.load(offset)","entry."),
        ("hover","let offset = entry.field_gep","offset"),
        ("hover","let old = entry.load(offset)","old"),
        ("hover","let next = entry.int_add","next"),
        ("hover","let interpreted = entry.interpret","interpreted"),
        ("hover","let pair = entry.cmpxchg","pair"),
        ("hover","let current = reopened.admit","current"),
        ("hover","let saved = save","saved")
    ])
    inspect("width",[
        ("hover","let a = entry.zext_to","a"),
        ("hover","let combined = combine","combined"),
        ("hover","let result = entry.int_add","result")
    ])
    inspect("application",[
        ("hover","let a = program.evaluate","a"),
        ("hover","let c = entry.int_add","c"),
        ("hover","let mut entry = f.append_block","entry"),
        ("hover","module = build_function(module, d)","build_function")
    ])
    inspect("signatures",[
        ("hover","let mut entry = function.append_block","entry"),
        ("hover","let sum = entry.int_add","sum"),
        ("hover","let opposite = fp.fneg","opposite"),
        ("hover","b.ret(v)","ret"),
        ("completion","sink.ret_void()","sink."),
        ("completion","let opposite = fp.fneg","fp.")
    ])
    inspect("flow",[
        ("completion","b.cond_br(c, left, right)","b."),
        ("completion","a.br(join, sum)","a."),
        ("completion","exit.parameter()","exit."),
        ("hover","let input = exit.parameter","input"),
        ("hover","let sum = a.call","call"),
        ("hover","b.switch(x, left, [(7, right), (7, left)])","switch"),
        ("hover","let callee = f.binary","callee")
    ])


if __name__ == "__main__":
    run(Path(__file__).resolve().parent / "lab", original)
