// Standalone same algebra control. Compare rescans and maintained deltas on LLVM.
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/Verifier.h"
#include <iostream>
#include <ctime>
using namespace llvm;
using namespace std;
struct Tick{uint64_t w,c;};
uint64_t ns(int id){timespec t;clock_gettime(id,&t);return t.tv_sec*1000000000ull+t.tv_nsec;}
Tick tick(){return {ns(CLOCK_MONOTONIC),ns(CLOCK_THREAD_CPUTIME_ID)};}
int main(){
 int n,r,z;string key;
 while(cin>>key>>n>>r>>z){
 Tick t[8];size_t hash=0,runs=0;
 t[0]=tick();
 {
 LLVMContext c;Module m("uses",c);
 auto ty=Type::getInt64Ty(c);auto *sig=FunctionType::get(ty,{ty,ty},false);

 size_t pos=key=="carry"?0:key=="stop"?n/2:n-1;
 struct Entry{
    Argument *x,*y;vector<Instruction*> add;vector<uint8_t> facts;
    size_t solve(bool first,size_t at){
       size_t count=0;
       #ifdef MAINTAIN
       size_t start=first?0:at;
       #else
       size_t start=0;
       #endif
       uint8_t m=start?facts[start-1]:2;
       for(size_t k=start;k<add.size();k++){
         auto *op=add[k]->getOperand(1);
         m|=op==x?1:2;
         ++count;
         #ifdef MAINTAIN
         if(!first&&facts[k]==m) break;
         #endif
         facts[k]=m;
       }
       return count;
    }
 };
 vector<Entry> a;
 for(int k=0;k<8;k++){
   auto *f=Function::Create(sig,Function::ExternalLinkage,"f",m);
   IRBuilder<> b(BasicBlock::Create(c,"entry",f));auto x=f->getArg(0),y=f->getArg(1);
   Entry e{x,y,{},{}};
   Value *v=y;
   for(int i=0;i<n;i++){
     v=b.CreateAdd(v,key=="stop"&&i==0?x:y);
     e.add.push_back(cast<Instruction>(v));
   }
   b.CreateRet(v);a.push_back(move(e));
 }
 t[1]=tick();if(verifyModule(m,&errs()))return 1;
 t[2]=tick();
 for(auto &e:a){e.facts.resize(n);e.solve(true,pos);}
 t[3]=tick();
 for(int i=0;i<r;i++){
    auto& e=a[i%8];
    e.add[pos]->setOperand(1,((i/8)%2)?e.y:e.x);
    runs+=e.solve(false,pos);
    for(auto &f:a){auto v=f.facts.back();asm volatile(""::"r"(v):"memory");hash=((hash<<7)|(hash>>57))^v;}
 }
 t[4]=tick();
 if(verifyModule(m,&errs()))return 2;
 for(auto &e:a){
   auto old=e.facts;e.solve(true,pos);
   if(old!=e.facts) return 3;
   Value *previous=e.y; size_t xs=0,ys=1;
   for(auto *i:e.add){
     if(i->getOperand(0)!=previous)return 4;
     if(i->getOperand(1)==e.x)++xs;
     else if(i->getOperand(1)==e.y)++ys;
     else return 5;
     previous=i;
   }
   if(e.x->getNumUses()!=xs||e.y->getNumUses()!=ys)return 6;
 }
 t[5]=tick();t[6]=tick();
 }
 t[7]=tick();
 cout<<n*8<<" "<<hash<<" "<<runs;
 for(int i=1;i<8;i++)cout<<" "<<t[i].w-t[i-1].w<<" "<<t[i].c-t[i-1].c;
 cout<<endl;
 }
}
