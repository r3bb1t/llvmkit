"""Compile real external clients. Distinguish check-time from mono failures."""
import os,subprocess as sp,tempfile,pathlib,sys,json
from pathlib import Path
base="""use surface::*;
fn main()->Result<(),Error>{
    let mut m=Module::new()?;
    bind_module!(o=&mut m);
    let mut e=o.fresh::<fn(i64,i64)->i64>().entry();
    let (a,b)=e.params();
    BODY
    Ok(())
}
"""
mixed="""
let x=e.zext_to(a,137)?; let y=e.zext_to(b,137)?;
let p=e.match_width(x,y)?;
let x=e.zext_to(a,139)?; let y=e.zext_to(b,139)?;
let q=e.match_width(x,y)?;
p.with(|x,_| q.with(|y,_| {let _ = e.int_add(x,y);}));
"""
records="""#[derive(IrStruct)] struct A{a:i32,b:i64}
#[derive(IrStruct)] struct B{a:i32,b:i64}
let p=e.alloca::<A>();"""
tests={
"no_attached":("let mut local=e.local::<i64>().assign(a);e.assign(&local,b);","E0599"),
"wrong_assign":("e.ret(a);let f=o.fresh::<fn(i64,i32)->i64>();let (x,y)=f.params();let (mut s,r)=f.ssa_entry::<i64>(x);s.assign(&r,y);","E0308"),
"claim_twice":("e.ret(a);let f=o.fresh::<fn(i64)->i64>();let (x,)=f.params();let _s=f.ssa_entry::<i64>(x);f.entry();","E0382"),

"two_plans":("let x=Extension::from_i64(137)?; let y=Extension::from_i64(139)?;x.with(|w| y.with(|z|{let v=e.extend(a,w);let u=e.extend(b,z);e.int_add(v,u).bits()}));","E0521"),

"wrong_layout":("let x=Words::new(4).on32()?;e.buffer(&x);","E0308"),
"retain_mixed":(mixed.replace("e.int_add(x,y)","x.retain_with(y)"),"E0521"),
"swap_points":("let mut m=Module::new()?; bind_module!(other=&mut m);let mut next=other.fresh::<fn(i64)->i64>().entry();std::mem::swap(&mut *e, &mut *next);","E0716"),
"unbound_rhs":("trait T{} impl T for i64{} impl<P> T for IntValue<I<64>,P>{} fn n(_:impl T){} n(4);",""),
"negative_wide":("let v=e.zext_to(a,137)?;e.match_width(v,v)?.with(|x,_|e.int_add(x,x.signed64(-1)).bits());",""),

"tail_key":("let p=e.alloca::<i64>().opaque();let x=e.trunc::<i32>(a);e.variadic(p,x).arg(a.id());","E0277"),
"fixed_type":("let p=e.alloca::<i64>().opaque();e.variadic(p,a);","E0308"),
"bundle":("let p=e.alloca::<i64>().opaque();let x=e.trunc::<i32>(a);e.variadic(p,x).review_bundle((a,b.id()));","E0277"),
"extract_any":("let mut args=e.arguments();args.push(a);args.get(0);","E0599"),
"large_arg":("let p=e.alloca::<i64>().opaque().as_callee::<Routine<Run<i64,17>,i64>>();e.call(&p,([a;16],()));","E0308"),
"production_like_tuple":("fn typed<S:Signature>(){} typed::<fn(i64,i64,i64,i64)->i64>();","E0277"),
"unique_impl":("trait Right<W>{} impl Right<I<64>> for i64{} fn n(_:impl Right<I<64>>){ } n(4);",""),
"ambiguous":("trait Right<W>{} impl Right<I<64>> for i64{} impl Right<I<64>> for u64{} fn n(_:impl Right<I<64>>){ } n(4);","E0277"),
"associated_native":("trait Has{type V;} impl Has for I<64>{type V=i64;} fn n<W:Has>(_:IntValue<W,impl Sized>,_:W::V){} n(a,4);",""),

"uninit":("let v=e.local::<i64>();v.read();","E0599"),
"assign":("let mut v=e.local::<i32>().poison();v.assign(a);","E0308"),
"edge":("let d=e.destination::<i32>();e.br(d.with_args(a));","E0308"),
"branch_after":("let d=e.destination::<i64>();e.br(d.with_args(a));e.ret(a);","E0382"),

"opaque":("let p=e.alloca::<i64>().opaque(); e.load(p);","E0277"),
"bad_space":("let p=e.alloca::<Ptr<i32,16777216>>();","E0080"),
"bad_ref":("let p=e.alloca::<Ptr<I<0>>>();","LLVM integer width out of range"),
"field":(records+"e.field_gep(p,B::A);","E0271"),
"field_order":(records+"let _= A::A.then(A::B);","E0271"),
"field_index":(records+"let _=Field::<A,2>::new();","E0599"),
"store":("let p=e.alloca::<i32>();e.store(a,p);","E0271"),
"store_ptr":("let p=e.alloca::<Ptr<i32>>();let q=e.alloca::<i64>();e.store(q,p);","E0271"),
"space":("let p=e.alloca::<Ptr<i32,3>>();let q=e.alloca::<i32>();e.store(q,p);","E0271"),
"nominal":(records+"let q=e.alloca::<B>();let flag=e.int_add(true,false);e.select_pointer(flag,p,q);","E0308"),
"vector_record":(records+"let _=e.alloca::<Vector<A,4>>();","E0277"),
"vector_zero":("let _=e.alloca::<Vector<i32,0>>();","empty vector"),
"callee":("let p=e.alloca::<i32>();let t=p.opaque().as_callee::<fn(Ptr<i32>)->i32>();e.call(&t,(a,));","E0308"),
"vector_mix":("e.ret(a);let mut f=o.fresh::<fn(Vector<i32,4>,Scalable<i32,4>)->i32>().entry();let (u,v)=f.params();f.vector_add(u,v);","E0308"),
"ordinary":("let x=e.int_add(a,b); e.ret(x);",""),
"unsigned":("let x=e.int_add(a,7u64); e.ret(x);",""),
"natural":("let x=e.int_add(a,7); e.ret(x);","E0271"),
"wrong_typed":("e.int_add(a,7i32);","E0271"),
"narrow":("e.zext::<i32>(a);","zext must increase width"),
"equal":("e.trunc::<I<64>>(a);","trunc must decrease width"),
"zero":("e.trunc::<I<0>>(a);","LLVM integer width out of range"),
"maximum":("e.zext::<I<8388608>>(a);",""),
"large":("e.zext::<I<8388609>>(a);","LLVM integer width out of range"),
"pattern":("e.int_add(I::<37>::signed::<-1>(),I::<37>::unsigned::<7>());",""),
"negative_overflow":("e.int_add(I::<7>::signed::<-65>(),I::<7>::unsigned::<7>());","signed literal out of range"),
"literal_overflow":("e.int_add(I::<7>::unsigned::<128>(),I::<7>::unsigned::<7>());","unsigned literal out of range"),
"reuse":("e.ret(a); e.int_add(a,b);","E0382"),
"helper_ret":("fn bad<P>(x:&mut Emitter<'_,P>,v:IntValue<I<64>,P>){x.ret(v)}","E0599"),
"reposition":("fn bad<P>(x:&mut Emitter<'_,P>){x.position_at_end()}","E0599"),
"retarget":("e.ret(a); let mut next=o.fresh::<fn(i64)->i64>().entry(); next.int_add(a,a);","E0499"),
"root":("let mut m=Module::new()?; bind_module!(other=&mut m);let mut next=other.fresh::<fn(i64)->i64>().entry();next.int_add(a,a);","E0716"),
"mixed":(mixed,"E0521"),
"broad":("let x=e.zext_to(a,137)?;e.int_add(x,x);","E0277"),
"constwhere":("fn wider<const A:u32,const B:u32>() where [();(A<B) as usize]:Sized {}","generic parameters may not be used in const operations"),
}
def run(cases):
    r=sp.check_output(["cargo","build","--lib","--locked","--message-format=json"],text=True)
    lib=next(Path(v["filenames"][0]) for v in map(json.loads,r.splitlines()) if v.get("target",{}).get("name")=="surface" and v["reason"]=="compiler-artifact")
    bad=[]
    with tempfile.TemporaryDirectory() as d:
        for name,(body,expected) in cases.items():
            src=Path(d)/"user.rs"
            src.write_text(body if body.startswith("use surface") else base.replace("BODY",body))
            def build(mode):
                return sp.run(["rustc","--edition=2024","--crate-type=bin","--emit="+mode,"--out-dir",d,"-L","dependency="+str(lib.parent/"deps"),"--extern","surface="+str(lib),str(src)],capture_output=True,text=True)
            meta=build("metadata")
            link=build("link") if meta.returncode==0 else meta
            passed=expected in link.stderr and bool(link.returncode)==bool(expected)
            stage="type" if meta.returncode else "mono" if link.returncode else "accept"
            print((name+" "+stage+" "+next((s for s in link.stderr.splitlines() if s.startswith("error")),"")).strip())
            if not passed: bad.append((name,expected,link.stderr[:220]))
    assert not bad,bad
if __name__=="__main__":
    run(tests)
