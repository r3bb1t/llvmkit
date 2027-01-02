// Standalone observer. LLVM 22.1.4 only.
#include "llvm/Analysis/DemandedBits.h"
#include "llvm/Analysis/MemorySSA.h"
#include "llvm/Analysis/ValueTracking.h"
#include "llvm/AsmParser/Parser.h"
#include "llvm/IR/Dominators.h"
#include "llvm/IR/Verifier.h"
#include "llvm/Passes/PassBuilder.h"
#include "llvm/Support/KnownBits.h"
#include "llvm/Support/SourceMgr.h"
#include <fstream>
#include <iostream>
#include <sstream>
#include <ctime>
using namespace llvm;
using namespace std;
struct Tick{uint64_t w,c;};
uint64_t ns(int id){timespec t;clock_gettime(id,&t);return t.tv_sec*1000000000ull+t.tv_nsec;}
Tick tick(){return {ns(CLOCK_MONOTONIC),ns(CLOCK_THREAD_CPUTIME_ID)};}
template<class T> void sink(T v){asm volatile(""::"r"(v):"memory");}
uint64_t work(Module& m,FunctionAnalysisManager& fam,const string &task,int reps){
 uint64_t sum=0;
 for(auto& f:m){
 if(task=="warm"||task=="keep"||task=="expire"||task=="hotmem"||task=="expmem"){
 bool memory=task=="hotmem"||task=="expmem",pres=task=="keep",evict=task=="expire"||task=="expmem";
 for(int r=0;r<reps;r++){
 if(memory)sink(&fam.getResult<MemorySSAAnalysis>(f));
 else sink(&fam.getResult<DominatorTreeAnalysis>(f));
 if(pres)fam.invalidate(f,PreservedAnalyses::all());
 if(evict)fam.invalidate(f,PreservedAnalyses::none());sum++;}
 continue;}
 for(int r=0;r<reps;r++){
 if(task=="alias"){
 auto &aa=fam.getResult<AAManager>(f);SmallVector<Value*,8> locs;SmallPtrSet<Value*,8> seen;
 for(auto &b:f)for(auto &i:b){
 Value* p=nullptr;if(auto s=dyn_cast<StoreInst>(&i))p=s->getPointerOperand();
 if(auto l=dyn_cast<LoadInst>(&i))p=l->getPointerOperand();
 if(p&&seen.insert(p).second)locs.push_back(p);}
 for(size_t j=0;j<locs.size();j++)for(size_t k=0;k<j;k++)
 sum+=aa.alias(MemoryLocation(locs[j],LocationSize::precise(8)),MemoryLocation(locs[k],LocationSize::precise(8)))==AliasResult::NoAlias;
 }
 else if(task=="dom"){DominatorTree d(f);sink(&d);sum++;}
 else if(task=="tree"){DominatorTree d(f);for(auto& a:f)for(auto& b:f)sum+=d.dominates(&a,&b);}
 else if(task=="warm"||task=="cold"||task=="expire"||task=="keep"){
 sink(&fam.getResult<DominatorTreeAnalysis>(f));sum++;
 if(task=="keep")fam.invalidate(f,PreservedAnalyses::all());
 if(task=="expire")fam.invalidate(f,PreservedAnalyses::none());
 }
 else if(task=="mssa"||task=="expmem"||task=="hotmem"){
 sink(&fam.getResult<MemorySSAAnalysis>(f));sum++;
 if(task=="expmem")fam.invalidate(f,PreservedAnalyses::none());
 }
 else if(task=="users"){for(auto *u:f.getArg(0)->users()){sink(u->getValueID());sum++;}}
 else if(task=="reach"){SmallPtrSet<BasicBlock*,32> seen;SmallVector<BasicBlock*,16> todo;
 if(!f.empty())todo.push_back(&f.getEntryBlock());
 while(!todo.empty()){auto b=todo.pop_back_val();if(seen.insert(b).second)for(auto x:successors(b))todo.push_back(x);}
 sum+=seen.size();}
 else {
 auto *dem=task=="demand"?&fam.getResult<DemandedBitsAnalysis>(f):nullptr;
 for(auto &b:f){
 if(task=="blocks"){sink(&b);sum++;continue;}
 if(task=="cfg"){for(auto x:successors(&b)){sink(x);sum++;}for(auto x:predecessors(&b)){sink(x);sum++;}continue;}
 const int mode=task=="scan"||task=="class"?1:task=="fixed"||task=="roles"?2:task=="resolve"?3:task=="phi"?4:task=="known"||task=="demand"?5:0;
 for(auto &i:b){
 switch(mode){
 case 1:sink(i.getOpcode());sum++;break;
 case 2:for(Use& u:i.operands()){sink(u.get());sum++;}break;
 case 3:sink(&i);sum++;break;
 case 4:if(auto *p=dyn_cast<PHINode>(&i))for(unsigned k=0;k<p->getNumIncomingValues();k++){sink(p->getIncomingBlock(k));sink(p->getIncomingValue(k));sum++;}break;
 case 5:if(i.getOpcode()==Instruction::And){auto bits=dem?dem->getDemandedBits(&i):computeKnownBits(&i,m.getDataLayout()).Zero;sum=((sum<<7)|(sum>>57))^bits.getZExtValue();}break;
 default:abort();
 }}}}
 }
 }
 return sum;
}
string program(const string& s){
 if(s=="module")return "no-op-module";
 if(s=="nest")return "module(function(no-op-function,no-op-function),no-op-module)";
 string x;
 if(s=="noop"||s=="typed"||s=="instrument")x="no-op-function";
 if(s=="long")x="no-op-function,no-op-function,no-op-function,no-op-function,no-op-function,no-op-function,no-op-function,no-op-function";
 if(s=="pipe"||s=="static")x="instsimplify,dce";
 if(s=="dompipe")x="require<domtree>,instsimplify,dce,require<domtree>";
 if(s=="simp")x="instsimplify";
 if(s=="dce")x=s;
 if(s=="vermem")x="verify<memoryssa>";
 return x.empty()?x:"function("+x+")";
}
int main(int argc,char**argv){
 string key;int n,repeat,z;
 while(cin>>key>>n>>repeat>>z){
 auto sep=key.find('_');auto task=key.substr(0,sep),shape=key.substr(sep+1);
 ifstream input(string(getenv("P"))+"/inputs/"+shape+to_string(n)+".ll");
 if(!input)return 20;
 string ir((istreambuf_iterator<char>(input)),{});
 Tick t[8];size_t count=0,bytes=0;uint64_t sum=0;
 t[0]=tick();
 {
 LLVMContext ctx;SMDiagnostic err;
 auto m=parseAssemblyString(ir,err,ctx);
 if(!m){err.print("bench",errs());return 2;}
 t[1]=tick();
 if(verifyModule(*m,&errs()))return 3;
 t[2]=tick();
 PassInstrumentationCallbacks pic;size_t events=0;
 if(task=="instrument")pic.registerBeforeNonSkippedPassCallback([&](StringRef s,Any a){if(s.contains("NoOpFunction"))events++;});
 PassBuilder pb(nullptr,PipelineTuningOptions(),std::nullopt,&pic);
 LoopAnalysisManager lam; FunctionAnalysisManager fam;CGSCCAnalysisManager cg;ModuleAnalysisManager mam;
 pb.registerModuleAnalyses(mam);pb.registerCGSCCAnalyses(cg);pb.registerFunctionAnalyses(fam);pb.registerLoopAnalyses(lam);
 pb.crossRegisterProxies(lam,fam,cg,mam);
 ModulePassManager pm;
 auto pipeline=program(task);
 if(!pipeline.empty())if(auto e=pb.parsePassPipeline(pm,pipeline)){errs()<<toString(std::move(e));return 4;}
 if(task=="warm"||task=="keep"||task=="hotmem")work(*m,fam,task,1);
 t[3]=tick();
 if(!pipeline.empty()){pm.run(*m,mam);sum=events;}else sum=work(*m,fam,task,repeat);
 t[4]=tick();
 if(verifyModule(*m,&errs()))return 5;
 t[5]=tick();
 for(auto &f:*m)for(auto &b:f)count+=b.size();
 string txt;raw_string_ostream os(txt);m->print(os,nullptr);bytes=txt.size();
 if(argc>1)ofstream(argv[1])<<txt;
 t[6]=tick();
 }
 t[7]=tick();
 cout<<count<<" "<<sum<<" "<<bytes;
 for(int i=1;i<8;i++)cout<<" "<<t[i].w-t[i-1].w<<" "<<t[i].c-t[i-1].c;
 cout<<endl;
 }
}
