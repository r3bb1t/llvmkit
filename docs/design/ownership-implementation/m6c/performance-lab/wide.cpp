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
        IRBuilder<> b(context);
        Type *ty=s=="fp"?b.getDoubleTy():static_cast<Type*>(b.getInt64Ty());
        auto *sig=FunctionType::get(ty,{ty,ty},false);
        auto create=[&](const char *name){
            auto *f=Function::Create(sig,Function::ExternalLinkage,name,m);
            b.SetInsertPoint(BasicBlock::Create(context,"entry",f));
            return f;
        };
        auto *f=create("f0");
        Value *x=f->getArg(0),*y=f->getArg(1),*v=y;
        Function *callee=nullptr;
        if(s=="call"){
            callee=create("helper");
            b.CreateRet(b.CreateAdd(callee->getArg(0),callee->getArg(1)));
            b.SetInsertPoint(&f->getEntryBlock());
        }
        auto *arr=s=="aggregate"?ArrayType::get(ty,256):nullptr;
        Constant *zero=arr?Constant::getNullValue(arr):nullptr;
        std::vector<Instruction*> killed;
        t[1]=tick();
        if(s=="fp"){
            for(U i=0;i<n;++i)v=b.CreateFAdd(x,v);
        }else if(s=="cmp"){
            for(U i=0;i<n;++i)v=b.CreateZExt(b.CreateICmpEQ(x,v),ty);
        }else if(s=="cast"){
            for(U i=0;i<n;++i)v=b.CreateZExt(b.CreateTrunc(v,b.getInt32Ty()),ty);
        }else if(s=="call"){
            for(U i=0;i<n;++i)v=b.CreateCall(callee,{x,v});
        }else if(s=="memory"){
            auto *p=b.CreateAlloca(ty);
            for(U i=0;i<n;++i){b.CreateStore(v,p);v=b.CreateLoad(ty,p);}
        }else if(s=="aggregate"){
            auto *p=b.CreateAlloca(arr);
            b.CreateStore(zero,p);
            for(U i=0;i<n;++i)b.CreateStore(b.CreateLoad(arr,p),p);
        }else if(s=="gep"){
            auto *inner=StructType::create(context,{b.getInt32Ty(),ty},"Inner");
            auto *outer=StructType::create(context,{ty,inner},"Outer");
            auto *p=b.CreateAlloca(outer);
            for(U i=0;i<n;++i){
                auto *z=b.CreateGEP(outer,p,{b.getInt32(0),b.getInt32(1)});
                auto *q=b.CreateGEP(inner,z,{b.getInt32(0),b.getInt32(1)});
                b.CreateStore(v,q);v=b.CreateLoad(ty,q);
            }
        }else if(s=="cfg"){
            for(U i=0;i<n;++i){
                auto *from=b.GetInsertBlock();
                auto *next=BasicBlock::Create(context,"",f);
                b.CreateBr(next);
                b.SetInsertPoint(next);
                auto *phi=b.CreatePHI(ty,1);
                phi->addIncoming(v,from);
                v=phi;
            }
        }else if(s=="switch"){
            auto *dest=BasicBlock::Create(context,"exit",f);
            auto *sw=b.CreateSwitch(x,dest);
            for(U i=0;i<n;++i)sw->addCase(b.getInt64(i),dest);
            b.SetInsertPoint(dest);
        }else if(s=="edit"){
            for(U i=0;i<n;++i){
                auto *dead=cast<Instruction>(b.CreateAdd(x,y));
                killed.push_back(dead);v=b.CreateAdd(v,dead);
            }
        }else std::exit(5);
        t[2]=tick();
        for(auto *i:killed)i->replaceAllUsesWith(x);
        for(auto *i:killed)i->eraseFromParent();
        b.CreateRet(v);
        t[3]=tick();
        uses=x->getNumUses();
        for(auto &fn:m)count+=fn.getInstructionCount();
        if(s=="edit"){
            U all=0;
            for(auto &bb:*f)for(auto &i:bb)all+=i.getOpcode()!=0;
            if(all!=n+1||uses!=n)std::exit(8);
        }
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
