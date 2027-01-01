"""Rebuild one offline artifact from the exact callers, LSP snapshots and IR."""
from pathlib import Path
import json
from html import escape
from pygments import highlight
from pygments.lexers import RustLexer, LlvmLexer
from pygments.formatters import HtmlFormatter

out=Path('review.html')
fmt=HtmlFormatter(nowrap=True,style='github-dark')
def read(p):
    return Path(p).read_text()
ra=json.loads(read("evidence/editor.json"))
reader=json.loads(read("evidence/reader-editor.json"))["src/main.rs"]
chapters=[
("records","Typed pointers","Access is a choice on a pointer","Ptr<Record> selects a schema. The emitted addresses stay opaque. One pointer can support several explicit interpretations. Look for align 1 and the absence of pointer bitcasts.","offset = entry.field","55"),
("program","Integer arithmetic","Three spellings, one width","i32, u32 and I<32> agree. Look for i137, one ordinary helper and an unnamed definition that returns the folded constant 42.","a = entry.int_add","94"),
("frontend","Runtime frontend","Admit the width once","The declaration determines one width. Both extensions use it. Arithmetic then needs no equality check. Compare the two field jumps in the editor.","x = b.extend","32"),
("retained","Resuming arithmetic","Keep a relationship across visits","Save both exact endpoints together. The second function can reuse the layout plan. It cannot consume the first function’s operands.","pair = b.match_width","42"),
("calls","Calls and globals","Bind the callee once","A direct declaration and an interpreted indirect target drive the same call method. The client owns the ABI promise. Only one select survives construction.","indirect = target","125"),
("attached","Attached variable","Assignment belongs to the writer","This one-variable probe attaches at entry. Forgetting the writer leaves the binding in the graph. Plain resumption is rejected. Compare the Rust local in the runtime frontend.","previous = b.read","42"),
("session","Session and branch","A cursor belongs to the application","The stage advances before the failing notification. The next visit admits a saved identity once. The second function tests one declared pointer parameter at a join.","head = b.destination","42"),
("vectors","Vectors and floats","Preserve the known element","A partial vector still yields an exact integer. The scalable mask and extra formats are verified only. Execution covers the fixed vector.","mask = s.vector","18"),
("signatures","Large signatures","A record can describe 17 parameters","The parameter packet is flat in LLVM. The custom bundle is verified only. The host executes a separate plain call. Compare the editor’s named and expanded argument types.","args = unpack","133"),
("symbols","Symbols","A valid name can still collide","A declaration keeps its identity through definition. Exact spelling and availability are separate checks. Unnamed internal construction bypasses name lookup.","slot = m.vacant","42"),
("current","Production reader","Two operands, two ordered roles","This client uses the actual crates. The checked adapter covers a verified AddInst. The generic production reader still checks occurrences. The second add swaps the original inputs.","observed = m.resolve","42"),
("lifted","Lifter recovery","One interrupted step added two instructions","The temporary test uses the real LifterSession with a refused name after addition. Recovery preserves the published PHI and sum. Its final IR matches the original byte for byte.","let error = session.step","15")]
def highlight_lines(content,lexer,targets):
    spans=highlight(content,lexer,fmt).splitlines()
    output=[]
    for i,sp in enumerate(spans,1):
        extra=""
        if i in targets:
            key,val=targets[i]
            extra=f' role="button" class="probe" title="{escape(val)}" tabindex="0" data-probe="{key}"'
        output.append(f'<span data-n="{i}"{extra}>{sp or " "}</span>')
    return '<pre class="code">'+''.join(output)+'</pre>'
def editor(data,source,focus):
    items=[]
    targets={}
    first=None
    for name,value in data.items():
        if name=='hints': continue
        kind,anchor=name.split(" ",1)
        if isinstance(value,list): value=("\n" if kind!='completion' else '   ').join(value)
        label=kind.title()+'  ·  '+anchor.replace('\n',' ')
        if kind=='hover' and anchor in source:
            line=source[:source.index(anchor)].count('\n')+1
            targets[line]=len(items),value.replace('```rust','').replace('```','').strip()
            if anchor==focus:first=len(items)
        items.append((label,value))
    if data.get("hints"):
        items.append(("Inlay hints  ·  line numbers",'\n'.join(f'{n:>3}   {hint}' for n,hint in data["hints"])))
    if not items:items=[("Actual test log  ·  no LSP probe",read("evidence/recovery.txt"))]
    opts,views=[],[]
    for i,(name,detail) in enumerate(items):
        selected=i==(first or 0)
        opts.append(f'<option value="{i}" {"selected" if selected else ""}>{escape(name)}</option>')
        detail=detail.replace('```rust','').replace('```','').strip()
        views.append(f'<pre class="detail" {"" if selected else "hidden"}>{escape(detail)}</pre>')
    return '<select aria-label="Editor results">'+''.join(opts)+'</select>'+''.join(views),targets

options=[]
cards=[]
for j,(key,label,title,desc,focus,result) in enumerate(chapters,1):
    path={'current':'current.rs','lifted':'resumption.rs'}.get(key,'examples/'+key+'.rs')
    rust=read(path)
    ir=read(f'evidence/{key}.ll')
    details,targets=editor(ra.get(path,reader if key=='current' else {}),rust,focus)
    options.append(f'<option value="{j-1}">{j:02d}   {label}</option>')
    line=rust[:rust.index(focus)].count('\n')+1
    badge="RESEARCH CRATE" if key not in ("current","lifted") else "REAL CRATES"
    cards.append(f"""<article data-focus="{line}" {'' if j==1 else 'hidden'}>
        <div class="summary"><div><div class="meta">{badge} &nbsp; / &nbsp; {j:02d} &nbsp; {label.upper()}</div>
        <h1>{escape(title)}</h1><p>{escape(desc)}</p></div>
        <div class="result"><b>✓</b> Raw + O2 &nbsp; <strong>{result}</strong></div></div>
        <div class="grid">
        <section class="pane rust"><header><i></i>{path}<button class="top">Top</button></header>
        {highlight_lines(rust,RustLexer(),targets)}</section>
        <div class="other"><section class="pane inspect"><header><i></i>{"rust-analyzer 1.96" if key!="lifted" else "Interruption log"}</header>
        <div class="inner">{details}</div></section>
        <section class="pane llvm"><header><i></i>{key}.ll<button class="top">Top</button></header>
        {highlight_lines(ir,LlvmLexer(),{})}</section></div></div></article>""")
html="""<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'">
<title>LLVMKit · Consumer field guide</title>
<style>"""+fmt.get_style_defs('.code')+"""
*{box-sizing:border-box} [hidden]{display:none!important}
:root{color-scheme:dark;--bg:#0b121e;--card:#111e2f;--border:#2a3a50;--mint:#79e6c6;--text:#eaf1f9}
body{margin:0 auto;background:var(--bg);color:var(--text);font:15px/1.5 system-ui,sans-serif;max-width:1670px;padding:0 3vw}
nav,.chooser,header,.summary,.brand,.result,footer,.tabs{display:flex;align-items:center;gap:12px}
nav,.summary,footer{justify-content:space-between}
nav{height:74px;border-bottom:1px solid var(--border)}
.brand{font-size:20px;letter-spacing:-.7px;font-weight:700}
.brand svg{height:28px;width:28px}
.brand small{font-weight:500;letter-spacing:0;font-size:14px;color:#a0b2ca}
button,select{font:inherit;background:#18283d;color:var(--text);border:1px solid #3c516b;padding:7px 12px;border-radius:8px;cursor:pointer;min-width:0}
button:hover,select:hover,.probe:hover{background:#263f59}
button:focus-visible,select:focus-visible,.probe:focus-visible{outline:2px solid var(--mint);outline-offset:-2px}
.chooser select{width:255px;font-weight:600}.chooser{gap:7px}
.meta{font-size:11px;letter-spacing:1.55px;font-weight:650;color:var(--mint)}
h1{font-size:clamp(23px,2.1vw,34px);line-height:1.18;letter-spacing:-.7px;margin:6px 0 8px}
p{margin:0;color:#b5c5d9;max-width:80ch;font-size:15px}
.summary{padding:21px 0 20px}
.result{font-size:13px;border:1px solid #2a534c;background:#12302e;padding:9px 14px;border-radius:22px;color:var(--mint);white-space:nowrap;gap:4px}
.grid{display:grid;grid-template-columns:1.1fr 1fr;gap:14px;height:clamp(480px,calc(100dvh - 322px),1030px)}
.other{display:grid;grid-template-rows:minmax(183px,35%) 1fr;gap:14px;min-width:0;min-height:0}
.pane{display:flex;min-width:0;min-height:0;flex-direction:column;background:#0d1624;border:1px solid var(--border);border-radius:13px;overflow:hidden}
header{height:43px;flex-shrink:0;background:var(--card);border-bottom:1px solid var(--border);padding:0 15px;font:13px ui-monospace,monospace}
header button{margin-left:auto;padding:3px 8px;font-size:12px}
i{border-radius:50%;height:8px;width:8px;background:#ffb481}.llvm i{background:#91b9ff}.inspect i{background:var(--mint)}
pre{margin:0;font:13.5px/1.64 ui-monospace,Consolas,monospace;tab-size:4}
.code{padding:12px 0 25px;overflow:auto;flex:1;background:transparent;color:#e3edf8}
.code>span{display:block;min-width:100%;width:max-content;padding-right:20px}
.code>span:before{content:attr(data-n);display:inline-block;width:3.2em;text-align:right;padding-right:1.2em;color:#7a92ab;user-select:none}
.code .probe{cursor:pointer;background:#112b32}.code .probe:before{color:var(--mint)}
.code .probe.active{background:#1b4647;box-shadow:inset 3px 0 var(--mint)}
.inner{display:flex;flex-direction:column;min-height:0;padding:11px 15px;gap:10px}
.inner select{width:100%;font-size:13px;flex-shrink:0}
.detail{white-space:pre-wrap;overflow-wrap:anywhere;overflow:auto;color:#a6f6da;line-height:1.53}
footer{padding:15px 0;color:#a5b8d0;font-size:13px}
.tabs,.mobile{display:none}
@media screen and (max-width:850px){
body{padding:0 13px}.brand{font-size:18px}.brand small{font-size:12px}
nav{height:auto;align-items:stretch;flex-direction:column;padding:11px 0;gap:9px}
.chooser select{flex:1;width:0}.chooser button{padding-inline:14px}
.summary{padding:13px 0;display:block}.meta{font-size:10px}p{font-size:14px}.result{margin-top:11px;display:inline-flex;font-size:12px;padding:3px 10px}
.tabs{display:flex;gap:5px;margin-bottom:8px}.tabs button{flex:1;font-size:14px}.tabs .chosen{background:#93eed6;color:#0f2730;font-weight:600}
.grid,.other{display:block;height:auto}.pane{height:clamp(310px,55dvh,730px)}
body[data-tab=rust] .other,body[data-tab=inspect] .rust,body[data-tab=llvm] .rust,body[data-tab=inspect] .llvm,body[data-tab=llvm] .inspect{display:none}
.code>span{width:auto;white-space:pre-wrap;overflow-wrap:anywhere;padding:1px 5px 1px 2.8em;text-indent:-2.8em}
.code>span:before{width:2.8em;padding-right:.8em;text-indent:0}pre{font-size:12.5px}.detail{font-size:14px}
header{font-size:12px;height:37px}.mobile{display:block}footer{align-items:flex-start;flex-direction:column;gap:6px}}
@media print{
@page{size:A3 portrait;margin:9mm}
body{padding:0;print-color-adjust:exact}
article[hidden],.pane,.other{display:block!important}article{break-before:page}
nav,footer,.tabs,button,select{display:none!important}
.grid{height:auto;display:grid;grid-template-columns:1.1fr 1fr}.pane{height:auto!important;overflow:visible;margin-bottom:8px}
.summary{padding:5px 0 10px}header{height:24px}h1{font-size:22px}p{font-size:12px}
.code{font-size:9px;line-height:1.21;padding:4px 0;overflow:visible}
.code>span{width:auto;overflow-wrap:anywhere;white-space:pre-wrap}
.detail{font-size:10px;overflow:visible}.pane{border-radius:4px}.inner{padding:7px}
}
</style></head><body data-tab="rust">
<nav><div class="brand"><svg viewBox="0 0 32 32" aria-hidden="true"><path fill="#79e6c6" d="M1 3h7v19h19v7H1z"/><path fill="#8cbaff" d="M12 3h17L18 14l5 5H12z"/></svg>LLVMKit <small>Consumer field guide</small></div>
<div class="chooser"><button id="prev" aria-label="Previous example">←</button><select id="book" aria-label="Example">"""+''.join(options)+"""</select><button id="next" aria-label="Next example">→</button></div></nav>
<div class="tabs"><button class="chosen" data-choice="rust">Rust</button><button data-choice="inspect">Editor</button><button data-choice="llvm">LLVM IR</button></div>
<main>"""+''.join(cards)+"""</main>
<footer><span>Select a green Rust line for its recorded hover. The editor menu includes completions and navigation.</span>
<span>LLVM 22.1.4 · Offline research · API proposed</span></footer>
<script>
const all=(s,p=document)=>[...p.querySelectorAll(s)],one=(s,p=document)=>p.querySelector(s);
const book=one('#book'),cards=all('article');
function tab(name){document.body.dataset.tab=name;all('[data-choice]').forEach(x=>x.classList.toggle('chosen',x.dataset.choice===name))}
function focusLine(a,line){if(!line)return;const box=one('.rust pre',a);box.scrollTop+=line.getBoundingClientRect().top-box.getBoundingClientRect().top-box.clientHeight*.31}
function inspect(a,i,jump){
 one('select',a).selectedIndex=i;
 all('.detail',a).forEach((el,n)=>el.hidden=n!==i);
 all('.probe',a).forEach(el=>el.classList.toggle('active',+el.dataset.probe===i));
 if(jump)focusLine(a,one('.active',a))
}
function choose(n){
 const i=(n+cards.length)%cards.length;book.selectedIndex=i;
 cards.forEach((v,j)=>v.hidden=j!==i);tab('rust');
 const a=cards[i];inspect(a,one('select',a).selectedIndex,false);
 focusLine(a,one('.active',a)||one('[data-n="'+a.dataset.focus+'"]',a))
}
book.onchange=()=>choose(book.selectedIndex);
one('#next').onclick=()=>choose(book.selectedIndex+1);one('#prev').onclick=()=>choose(book.selectedIndex-1);
all('[data-choice]').forEach(b=>b.onclick=()=>tab(b.dataset.choice));
cards.forEach(a=>{
 const menu=one('select',a);
 menu.onchange=()=>inspect(a,menu.selectedIndex,true);
 all('.probe',a).forEach(p=>{
   p.onclick=()=>{inspect(a,+p.dataset.probe,false);tab('inspect')};
   p.onkeydown=e=>{if(e.key==='Enter'||e.key===' '){e.preventDefault();p.click()}}
 });
 all('.top',a).forEach(b=>b.onclick=()=>b.closest('section').querySelector('pre').scrollTo(0,0))
});
choose(0);
</script></body></html>"""
out.write_text(html)

from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED
with ZipFile('review.zip','w') as archive:
    member=ZipInfo('index.html',date_time=(2026,1,1,0,0,0))
    member.external_attr=0o644 << 16
    archive.writestr(member,out.read_bytes(),compress_type=ZIP_DEFLATED)
with ZipFile('review.zip') as archive:
    assert archive.namelist()==['index.html'] and archive.read('index.html')==out.read_bytes()
