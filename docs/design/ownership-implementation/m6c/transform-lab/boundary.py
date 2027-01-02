"""A compiler-accepted counterexample is a failing design, not a successful proof."""
import os,subprocess as sp
from pathlib import Path
src=Path(os.environ['LLVM_SOURCE'])/'test/Transforms/InstCombine/2004-04-04-InstCombineReplaceAllUsesWith.ll'
for text in [src.read_text(),src.read_text().replace('%X, 1','%X, 0')]:
    for p in ['verify','instcombine,verify']:
        sp.run(['opt-22','-passes='+p,'-disable-output'],text=True,input=text,check=True)
    print('verified and combined:',next(v.strip().split(';')[0].strip() for v in text.splitlines() if ' = add ' in v))
# Both operands use invariant lifetimes. NLL can still pick exactly the same loan.
X=Path(os.environ['X'])
source="""#![forbid(unsafe_code)]
use std::marker::PhantomData;
struct Pick<'s>(u32,PhantomData<fn(&'s())->&'s()>);
struct Edit<'s>(&'s mut u32);
impl<'s>Edit<'s>{
    fn lhs(&self)->Pick<'s>{Pick(*self.0,PhantomData)}
    fn replace(self,x:Pick<'s>){*self.0=x.0}
}
fn loan<'s>(n:&'s mut u32)->Edit<'s>{Edit(n)}
fn main(){
   let (mut a,mut b)=(1,2);
   let first=loan(&mut a);
   let other=loan(&mut b);
   let from_first=first.lhs();
   other.replace(from_first);
   assert_eq!(b,1);
   println!("accepted a foreign replacement in the invariant-loan design")
}
"""
f=X/'loan.rs'
f.write_text(source)
sp.run(['rustc','--edition=2024',f,'-o',X/'loan'],check=True)
print(sp.check_output([X/'loan'],text=True).strip())
