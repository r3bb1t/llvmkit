// Standalone LLVM 22.1.4 comparison. Intentionally limited to the generated grammar.
#include "llvm/IR/Module.h"
#include "llvm/IR/Verifier.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/NoFolder.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/STLExtras.h"
#include <iostream>
#include <fstream>
#include <ctime>
using namespace llvm;
using namespace std;
struct Tick {uint64_t w,c;};
uint64_t ns(int id){timespec t;clock_gettime(id,&t);return t.tv_sec*1000000000ull+t.tv_nsec;}
__attribute__((noinline)) Tick tick(){return {ns(CLOCK_MONOTONIC),ns(CLOCK_THREAD_CPUTIME_ID)};}
struct Sweep{
 Function* f;
 DenseMap<Value*,uint8_t> facts;
 bool valid=false;
 void prime(){
    if(valid)return;
    facts.clear();
    facts[f->getArg(0)]=1;facts[f->getArg(1)]=2;
    for(auto &i:f->getEntryBlock())if(i.isBinaryOp())
        facts[&i]=facts.lookup(i.getOperand(0))|facts.lookup(i.getOperand(1));
    valid=true;
 }
 void run(bool use){
    auto &b=f->getEntryBlock();
    if(use)prime();
    for(auto &i:make_early_inc_range(b)){
       if(i.getOpcode()!=Instruction::Add)continue;
       auto *l=i.getOperand(0),*r=i.getOperand(1);
       Value *to=nullptr;
       if(auto *v=dyn_cast<ConstantInt>(r)){
           if(v->isZero() && (!use || (facts.lookup(l)&1)))to=l;
           else if(auto *a=dyn_cast<ConstantInt>(l))to=ConstantInt::get(f->getContext(),a->getValue()+v->getValue());
       }
       if(to){
          i.replaceAllUsesWith(to);
          if(use)facts.erase(&i);
          i.eraseFromParent();
       }
    }
    // Both branch arms go directly to the same block with the same PHI input.
    if(auto *term=dyn_cast<BranchInst>(b.getTerminator())){
       auto *exit=term->getSuccessor(0);
       auto &p=cast<PHINode>(exit->front());
       p.replaceAllUsesWith(p.getIncomingValue(0));
       exit->getTerminator()->moveBefore(term->getIterator());
       term->eraseFromParent();exit->eraseFromParent();
    }
    for(auto it=b.end();it!=b.begin();){
       auto &i=*--it;
       if(i.isBinaryOp() && i.use_empty()){
          if(use)facts.erase(&i);
          it=i.eraseFromParent();
       }
    }
 }
};
int main(int argc,char **argv){
 string key;size_t n,r,q;
 while(cin>>key>>n>>r>>q){
 string s=key.substr(key.find('_')+1);
 bool flow=s=="flow";
 size_t count=0,bytes=0,digest=0;
 Tick t[8]; t[0]=tick();
 {
 LLVMContext cx;Module m("lab",cx);
 auto *ty=Type::getInt64Ty(cx);
 auto *sig=FunctionType::get(ty,{ty,ty},false);
 auto *echo=(s=="calls"||s=="mixed")?Function::Create(FunctionType::get(ty,{ty},false),Function::ExternalLinkage,"echo",m):nullptr;
 int bodies=(s=="many"||s=="mixed"||s=="join")?n:1;
 for(int k=0;k<bodies;k++){
    auto *f=Function::Create(sig,Function::ExternalLinkage,"f"+to_string(k),m);
    auto *x=f->getArg(0),*y=f->getArg(1);x->setName("x");y->setName("y");
    IRBuilder<NoFolder> b(BasicBlock::Create(cx,"entry",f));
    auto kind=s=="mixed"?array<string,4>{"many","join","calls","chain"}[k%4]:s;
    auto length=s=="mixed"?4:n;
    Value *v=x;
    if(kind=="many"){
       v=b.CreateAdd(b.getInt64(2),b.getInt64(3),"seed");
       for(int j=0;j<3;j++){
          b.CreateSub(v,x,"dust"+to_string(j));
          v=b.CreateAdd(v,j?y:x,"v"+to_string(j));
       }
    }else if(kind=="join"){
       auto *head=b.CreateAdd(x,b.getInt64(0));
       auto *step=b.CreateAdd(head,y);
       b.CreateSub(head,x);
       auto *entry=b.GetInsertBlock();
       auto *join=BasicBlock::Create(cx,"join",f);
       b.CreateCondBr(b.getTrue(),join,join);
       b.SetInsertPoint(join);
       auto *p=b.CreatePHI(ty,2);p->addIncoming(step,entry);p->addIncoming(step,entry);v=p;
    }else if(kind=="fan"){
       auto *a=b.CreateAdd(x,b.getInt64(0));
       v=y;
       for(size_t j=0;j<length;j++)v=b.CreateAdd(a,v);
    }else for(size_t j=0;j<length;j++){
       if(kind=="calls"){
         auto *i=b.CreateCall(echo,{b.CreateAdd(v,b.getInt64(0))});
         i->setMetadata(LLVMContext::MD_annotation,MDNode::get(cx,MDString::get(cx,"step")));
         v=i;
       }else if(kind=="cold")v=b.CreateAdd(v,y);
       else{
          auto *a=b.CreateAdd(v,b.getInt64(0));
          b.CreateSub(a,x);
          v=b.CreateAdd(a,y);
       }
    }
    b.CreateRet(v);
 }
 t[1]=tick();
 if(verifyModule(m,&errs()))return 1;
 t[2]=tick();
 if(argc>1){string before;raw_string_ostream os(before);m.print(os,nullptr);ofstream(string(argv[1])+".before")<<before;}
 vector<Sweep> work;
 for(auto &f:m)if(!f.isDeclaration()){work.emplace_back();work.back().f=&f;}
 t[3]=tick();
 for(size_t round=0;round<r;round++)for(auto &fn:work)fn.run(flow);
 t[4]=tick();
 if(verifyModule(m,&errs()))return 2;
 for(auto &fn:work){
    auto &f=*fn.f;
    if(flow){
       for(auto &i:f.getEntryBlock())if(i.isBinaryOp()&&fn.facts.lookup(&i)!=3)return 3;
       digest+=fn.facts.size();
    }
 }
 t[5]=tick();
 for(auto &f:m)for(auto &b:f)count+=b.size();
 string txt;raw_string_ostream os(txt);m.print(os,nullptr);bytes=txt.size();
 if(argc>1)ofstream(argv[1])<<txt;
 t[6]=tick();
 }
 t[7]=tick();
 cout<<count<<" "<<digest<<" "<<bytes;
 for(int i=1;i<8;i++)cout<<" "<<t[i].w-t[i-1].w<<" "<<t[i].c-t[i-1].c;
 cout<<endl;
 }
}
