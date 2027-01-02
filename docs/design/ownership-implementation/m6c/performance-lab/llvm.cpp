// Standalone upstream reference process only. See UPSTREAM.md.
#include <llvm/IR/IRBuilder.h>
#include <llvm/IR/Verifier.h>
#include <llvm/IR/Module.h>
#include <llvm/Support/raw_ostream.h>
#include <ctime>
#include <fstream>
#include <iostream>
#include <memory>
#include <vector>
#include <string>
using namespace llvm;
using U=uint64_t;
struct Stamp { U wall,cpu; };
U ns(clockid_t id){timespec t; if(clock_gettime(id,&t))std::exit(2);return U(t.tv_sec)*1000000000+t.tv_nsec;}
Stamp tick(){return {ns(CLOCK_MONOTONIC),ns(CLOCK_THREAD_CPUTIME_ID)};}
struct Body { Function *f; BasicBlock *bb; Value *x,*y,*a,*v; };
void bench(std::string s,U n,U groups,U chunk,const char *path){
    Stamp t[8];U count=0,uses=0,bytes=0;
    t[0]=tick();
    {
        LLVMContext context;
        Module m("perf",context);
        auto *ty=Type::getInt64Ty(context);
        auto *sig=FunctionType::get(ty,{ty,ty},false);
        std::vector<Body> pending;
        for(U j=0;j<groups;++j){
            auto *f=Function::Create(sig,Function::ExternalLinkage,"f"+std::to_string(j),m);
            auto *bb=BasicBlock::Create(context,"entry",f);
            auto *x=f->getArg(0),*y=f->getArg(1);
            pending.push_back({f,bb,x,y,x,y});
        }
        t[1]=tick();
        for(U i=0;i<n;i+=chunk){
            U end=std::min(n,i+chunk);
            for(auto &p: pending){
                IRBuilder<> b(p.bb);
                if(s=="high"||s=="blocks"||s=="protected"||s=="dynamic"){
                    for(U k=i;k<end;++k)p.v=b.CreateAdd(p.x,p.v);
                }else if(s=="bounded"){
                    for(U k=i;k<end;++k){auto *z=b.CreateAdd(p.a,p.v);p.a=p.v;p.v=z;}
                }else if(s=="repeat"){
                    for(U k=i;k<end;++k)p.v=b.CreateAdd(p.v,p.v);
                }else if(s=="independent"){
                    for(U k=i;k<end;++k)p.v=b.CreateAdd(p.x,p.y);
                }else if(s=="literal"){
                    for(U k=i;k<end;++k)p.v=b.CreateAdd(p.v,b.getInt64(k+1));
                }else if(s=="fold"){
                    for(U k=i;k<end;++k)p.v=b.CreateAdd(b.getInt64(k+1),b.getInt64(7));
                }else if(s=="named"){
                    for(U k=i;k<end;++k)p.v=b.CreateAdd(p.x,p.v,"v");
                }else std::exit(3);
                if(s=="blocks"&&end<n){
                    p.bb=BasicBlock::Create(context,"b"+std::to_string(end),p.f);
                    b.CreateBr(p.bb);
                }
            }
        }
        t[2]=tick();
        for(auto &p:pending)IRBuilder<>(p.bb).CreateRet(p.v);
        t[3]=tick();
        for(auto &p:pending){uses+=p.x->getNumUses();count+=p.f->getInstructionCount();}
        t[4]=tick();
        if(verifyModule(m,&errs()))std::exit(4);
        t[5]=tick();
        std::string text;
        {raw_string_ostream out(text);m.print(out,nullptr);}
        bytes=text.size();
        t[6]=tick();
        if(path)std::ofstream(path)<<text;
    }
    t[7]=tick();
    std::cout<<count<<" "<<uses<<" "<<bytes;
    for(int i=1;i<8;i++)std::cout<<" "<<t[i].wall-t[i-1].wall<<" "<<t[i].cpu-t[i-1].cpu;
    std::cout<<std::endl;
}
int main(int argc,char **argv){
    if(argc>1&&std::string(argv[1])=="sizes"){
#define SZ(T) std::cout<<#T<<" "<<sizeof(T)<<" "<<alignof(T)<<"\n"
        SZ(Value);SZ(User);SZ(Use);SZ(Instruction);SZ(BinaryOperator);SZ(ReturnInst);
        SZ(PHINode);SZ(SwitchInst);SZ(CallInst);SZ(LoadInst);SZ(BasicBlock);SZ(Function);
        return 0;
    }
    std::string s; U n,g,c;
    while(std::cin>>s>>n>>g>>c)bench(s,n,g,c,argc>1?argv[1]:nullptr);
}
