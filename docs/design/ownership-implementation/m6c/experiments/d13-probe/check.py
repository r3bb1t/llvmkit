"""Run the isolated graph, adapter, and external caller checks."""
from pathlib import Path
import json
import os
import subprocess as sp
import sys

os.chdir(Path(__file__).resolve().parent)
tc = sys.argv[1] if len(sys.argv)>1 else "stable"
if not tc.replace(".", "").isalnum():
    sys.exit("expected a rustup toolchain name")
target=Path("target","probe-"+tc)
os.environ["CARGO_TARGET_DIR"]=str(target.resolve())
cargo=["cargo","+"+tc]
print(sp.check_output(["rustc","+"+tc,"-V"],text=True).strip(),flush=True)
rows=sp.check_output(cargo+["build","--workspace","--locked","--message-format=json"],text=True)
artifacts={record["target"]["name"]:Path(f) for record in map(json.loads,rows.splitlines())
    for f in record.get("filenames",[]) if f.endswith(".rlib")}
sp.run(cargo+["run","--locked","--quiet"],check=True)
work=target/"fixtures"
work.mkdir(parents=True,exist_ok=True)
rustc=["rustc","+"+tc,"--edition=2024","--crate-type=bin","-o",str(work/"fixture"),
       "--extern","graph="+str(artifacts["graph"]),
       "--extern","consumer="+str(artifacts["consumer"]),
       "--error-format=short","-A","warnings"]
for parent in {p.parent for p in artifacts.values()}:
    rustc+=["-L","dependency="+str(parent)]
head="""
#![forbid(unsafe_code)]
use consumer::*;
use graph::*;
use std::collections::VecDeque;
fn main()->Result<()> {
    make_guard!(key);
    let (mut f,mut entry)=Function::new(key)?;
    let a=f.arg();
    let b=entry.int_add(&mut f,a,a)?;
    let cond=entry.builder(&mut f).icmp_gt(a,0)?;
    let (mut left,mut right)=entry.cond_br_new(&mut f,cond)?;
    let changed=left.int_add(&mut f,a,b)?;
    let lc=Inputs{rax:changed,rbx:left.operand(b),flags:Flags{bit:left.operand(cond)}};
    let rc=Inputs{rax:a,rbx:b,flags:Flags{bit:cond}};
"""
pair='let mut l=Job::new(left.bind(lc.parts()),0,true);let mut r=Job::new(right.bind(rc.parts()),0,false);'
a='let (mut ir,mut lcpu)=l.builder(&mut f);'
b='let (mut ir2,mut rcpu)=r.builder(&mut f);'
fixed="""struct Item<'f,P>{b:BlockBuilder<'f,P>, cpu:Inputs<'f,P>}
enum Either<A,B>{A(A),B(B)}
impl<'f,P> Item<'f,P> {
    fn build(mut self,f:&mut Function<'f>)->Result<()> {
        self.cpu.rax=self.b.int_add(f,self.cpu.rax,self.cpu.rbx)?;
        let c=self.cpu;
        self.b.with_builder(f,|w|w.int_add(c.rax,c.rbx))?;
        self.b.ret(f,c.rax)
    }
}
let rc=Inputs{rax:right.operand(a),rbx:right.operand(b),flags:Flags{bit:right.operand(cond)}};
let li=Item{b:left,cpu:lc};let ri=Item{b:right,cpu:rc};
for item in VecDeque::from([Either::A(li),Either::B(ri)]) {
 match item{Either::A(l)=>l.build(&mut f)?,Either::B(r)=>r.build(&mut f)?}
}
assert_eq!(f.checks(),0);f.finish()?;"""
recursive="""trait Run<'f> {
    fn step(self:Box<Self>, f:&mut Function<'f>, n:usize)->Result<()>;
}
struct Item<'f,P>{ block:BlockBuilder<'f,P>, v:Value<'f,i64,P> }
impl<'f,P:'static> Run<'f> for Item<'f,P>{
 fn step(self:Box<Self>, f:&mut Function<'f>, n:usize)->Result<()> {
    let Item{mut block,v}=*self;
    if n==0 {return block.ret(f,v);}
    let condition=block.builder(f).icmp_gt(v,0)?;
    let (l,r)=block.cond_br_new(f,condition)?;
    r.ret(f,v)?;
    let next:Box<dyn Run<'f>+'_>=Box::new(Item{v:l.operand(v),block:l});
    next.step(f,n-1)
 }
}
let task:Box<dyn Run<'_>+'_>=Box::new(Item{block:left,v:changed});
task.step(&mut f,1)?;"""
cases={
"fixed full in downstream":(1,fixed),
"fixed crossed in downstream":(0,fixed.replace("b:left,cpu:lc","b:left,cpu:rc")),
"erase by boxing recursively":(0,recursive),
"same queue different P":(0,"let _=VecDeque::from([(left,lc),(right,rc)]);"),
"ID + block wrong pairs storable":(1,"let mut work=(right,changed.id()); assert!(matches!(work.0.builder(&mut f).available(work.1), Err(Error::Unavailable)));assert_eq!(f.checks(),1);"),
"ID + correct recover needs check":(1,"let mut work=(left,changed.id());let mut ir=work.0.builder(&mut f);let good=ir.available(work.1)?; ir.int_add(good,good)?;assert_eq!(f.checks(),1);"),
"ID use without check":(0,"let mut work=(right,changed.id());work.0.int_add(&mut f,work.1,a)?;"),
"wrong before enqueue":(0,'let _=right.bind(lc.parts());'),
"correct before enqueue":(1,pair+a+'update(&mut ir,&mut lcpu)?;'+b+'update(&mut ir2,&mut rcpu)?;assert_eq!(f.checks(),0);'),
"sibling via value":(0,pair+a+'let v=lcpu.rax.get();'+b+'rcpu.rax.set(v);'),
"direct saved identity":(0,'let _=left.bind(changed.id());'),
"sibling via swap references":(0,pair+a+b+'std::mem::swap(&mut lcpu.rax,&mut rcpu.rax);'),
"sibling via closure":(0,pair+'let x=l.with_builder(&mut f, |_,cpu|cpu.rax.get());'+b+'rcpu.rax.set(x);'),
"return ID from closure":(1,pair+'let x=l.with_builder(&mut f, |_,cpu|cpu.rax.get().id()); assert!(f.observe(x).is_some());'),
"sibling via value id":(0,pair+'let x=l.with_builder(&mut f, |_,cpu|cpu.rax.get().id());'+b+'rcpu.rax.set(x);'),
"wrong function same shape":(0,pair+'make_guard!(other);let(f2,_)=Function::new(other)?;'+a+'lcpu.rax.set(f2.arg());'),
"wrong flag at update":(0,pair+a+'lcpu.flags.bit.set(lcpu.rax.get());'),
"wrong flag at declaration":(0,'let c=Inputs{rax:a,rbx:b,flags:Flags{bit:a}};'),
"right type wrong meaning":(1,pair+a+'lcpu.rax.set(lcpu.rbx.get());assert_eq!(l.builder(&mut f).1.rax.get().id(),b.id());'),
"wrong block at ret":(0,pair+a+'let prev=lcpu.rax.get();let (end,cpu)=r.terminator(&mut f);end.ret(prev)?;'),
"ret twice":(0,pair+'let (end,cpu)=r.terminator(&mut f);end.ret(cpu.rax)?;end.ret(cpu.rax)?;'),
"forge local proof":(0,"struct Fake; impl<'f> Capture<'f,Else<Entry>,Fake> for Value<'f,i64,Then<Entry>> {type Saved=Saved<'f,i64>;}"),
"split field and block":(0,pair+'std::mem::swap(&mut l.body.saved,&mut r.body.saved);'),
}
expected = {
    'fixed crossed in downstream':'E0308',
    'erase by boxing recursively':'recursion limit',
    'same queue different P':'E0308',
    'ID use without check':'E0308',
    'wrong before enqueue':'this definition is not available on the selected path',
    'sibling via value':'E0499',
    'direct saved identity':'E0277',
    'sibling via swap references':'E0499',
    'sibling via closure':'lifetime may not live long enough',
    'sibling via value id':'E0308',
    'wrong function same shape':'E0716',
    'wrong flag at update':'E0308',
    'wrong flag at declaration':'E0308',
    'wrong block at ret':'E0499',
    'ret twice':'E0382',
    'forge local proof':'E0277',
    'split field and block':'E0616',
}
failed=[]
for index,(name,(accept,body)) in enumerate(cases.items()):
    path=work/f"sample_{index:02}.rs"
    path.write_text(head+body+"\nOk(()) }\n")
    r=sp.run(rustc+[str(path)],text=True,capture_output=True,timeout=60)
    if r.returncode==0:
        sp.run([str(work/"fixture")],check=True)
    (work/(path.stem+".txt")).write_text(r.stderr)
    ok = r.returncode==0 if accept else r.returncode!=0 and expected[name] in r.stderr
    if not ok:
        failed.append(name)
        print(r.stderr[:1200])
    outcome="compiled and ran" if r.returncode==0 else "rejected ("+expected.get(name,"unexpected error")+")"
    print("PASS" if ok else "FAIL",name,"--",outcome,flush=True)
if failed:
    sys.exit(str(failed))
