// Same f0 and f1 as edit.py. Conservative LLVM edit maintenance in the timed phase.
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/Verifier.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/Dominators.h"
#include "llvm/AsmParser/Parser.h"
#include "llvm/Support/SourceMgr.h"
#include <iostream>
#include <fstream>
#include <ctime>
using namespace llvm;
using namespace std;
struct Tick{uint64_t w,c;};
uint64_t ns(int id){timespec t;clock_gettime(id,&t);return t.tv_sec*1000000000ull+t.tv_nsec;}
Tick tick(){return {ns(CLOCK_MONOTONIC),ns(CLOCK_THREAD_CPUTIME_ID)};}
int main(int argc,char **argv){
 string q;int n,r,z;
 while(cin>>q>>n>>r>>z){
 size_t count=0,bytes=0;
 Tick t[8];t[0]=tick();
 {
 ifstream src(string(getenv("P"))+"/inputs/edit"+to_string(n)+".ll");string ir((istreambuf_iterator<char>(src)),{});
 LLVMContext ctx;SMDiagnostic err;
 auto m=parseAssemblyString(ir,err,ctx);if(!m)return 2;t[1]=tick();
 if(verifyModule(*m,&errs()))return 3;
 t[2]=tick();
 Function &f=*m->getFunction("f0"), &h=*m->getFunction("f1");
 DominatorTree a(f),b(h);
 t[3]=tick();
 BasicBlock& entry=f.getEntryBlock();auto eq=&entry.front();auto x=f.getArg(0);
 if(q=="one")eq->getNextNode()->setOperand(0,x);
 else if(q=="each"){
   for(auto *i=eq->getNextNode();i&&!i->isTerminator();i=i->getNextNode())i->setOperand(0,x);
 }
 else if(q=="rauw")eq->replaceAllUsesWith(x);
 else if(q=="split"){entry.splitBasicBlock(entry.getTerminator()->getIterator(),"entry.split");a.recalculate(f);}
 else if(q=="insert"){IRBuilder<>(entry.getTerminator()).CreateAdd(x,x,"extra");}
 else if(q=="meta"){entry.getTerminator()->setMetadata("trace",MDNode::getDistinct(ctx,{}));}
 else return 4;
 t[4]=tick();
 if(verifyModule(*m,&errs()))return 5;
 if(!a.verify()||!b.verify())return 6;
 t[5]=tick();
 string txt;raw_string_ostream os(txt);m->print(os,nullptr);bytes=txt.size();
 for(auto &fn:*m)for(auto &bb:fn)count+=bb.size();
 if(argc>1)ofstream(argv[1])<<txt;
 t[6]=tick();
 }
 t[7]=tick();
 cout<<count<<" 0 "<<bytes;
 for(int i=1;i<8;i++)cout<<" "<<t[i].w-t[i-1].w<<" "<<t[i].c-t[i-1].c;
 cout<<endl;
 }
}
