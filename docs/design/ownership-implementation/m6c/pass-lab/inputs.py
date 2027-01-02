"""Paired textual inputs. File IO outside samples. All IR here is original."""
from pathlib import Path
import os,subprocess as sp,sys
D=Path(os.environ['P'])/'inputs'
D.mkdir(exist_ok=True)
def source(key,n,k=0):
    a=[f'define i64 @f{k}(i64 %x, i64 %y) {{','entry:']
    b=a.append
    last='%y'
    if key in ('clean','fan','prop'):
        b('%seed = add i64 2, 3')
        last='%seed'
    if key=='alloc':
        for i in range(n):b(f'%p{i} = alloca i64, align 8\nstore i64 %x, ptr %p{i}, align 8')
    if key=='mem':
        b('%p = alloca i64, align 8')
        b('%q = alloca i64, align 8')
    if key=='nest':
        b('br label %outer')
        b('outer:\n%i = phi i64 [0, %entry], [%ni, %back]\nbr label %inner')
        b('inner:\n%j = phi i64 [0, %outer], [%nj, %inner]')
    if key=='dense':
        b('switch i64 %x, label %bb0 ['+' '.join(f'i64 {i}, label %bb{i}' for i in range(n))+']')
        for i in range(n):
            b(f'bb{i}:\nswitch i64 %y, label %exit ['+' '.join(f'i64 {j}, label %bb{j}' for j in range(i+1,n))+']')
        b('exit:')
    for i in range(n):
        v=f'%v{i}'
        if key in ['chain','back']:
            b(f'br label %bb{i}\nbb{i}:')
        elif key=='diamond':
            b(f'%c{i} = icmp eq i64 %x, {i+1}\nbr i1 %c{i}, label %l{i}, label %r{i}')
            b(f'l{i}:\n%a{i} = add i64 {last}, %x\nbr label %z{i}')
            b(f'r{i}:\n%b{i} = xor i64 {last}, %x\nbr label %z{i}')
            b(f'z{i}:\n{v} = phi i64 [%a{i}, %l{i}], [%b{i}, %r{i}]')
        elif key=='mem':
            b(f'store i64 {last}, ptr %p, align 8\nstore i64 %x, ptr %q, align 8')
            b(f'%l{i} = load i64, ptr %p, align 8\n{v} = add i64 %l{i}, %x')
        elif key=='bits':
            b(f'{v} = and i64 %x, {i%127+1}')
        elif key=='constant':
            b(f'{v} = add i64 {i}, {i+1}')
        elif key=='clean':
            b(f'%dust{i} = sub i64 {last}, %x\n{v} = add i64 {last}, %x')
        elif key=='fan':
            b(f'{v} = add i64 %seed, %x')
        elif key=='prop':
            b(f'{v} = add i64 {last}, 1')
        elif key=='mixed':
            b(f'%tmp{i} = add i64 {last}, 0\n%dead{i} = mul i64 %tmp{i}, 7\n{v} = add i64 %tmp{i}, %x')
        elif key=='ident':
            b(f'{v} = add i64 %x, 0')
        elif key=='star':
            b(f'{v} = add i64 %x, %y')
        elif key not in ('dense','alloc'):
            b(f'{v} = add i64 {last}, %x')
        if key not in ('dense','chain','back','alloc'):last=v
    if key=='nest':
        b('%nj = add i64 %j, 1\n%test = icmp ult i64 %nj, 3\nbr i1 %test, label %inner, label %back')
        b('back:\n%ni = add i64 %i, 1\n%next = icmp ult i64 %ni, 3\nbr i1 %next, label %outer, label %exit\nexit:')
    if key=='back':b('%c = icmp eq i64 %x, 1111\nbr i1 %c, label %bb0, label %done\ndone:')
    if key in ['dead','star']:last='%y'
    b(f'ret i64 {last}\n}}\n')
    return '\n'.join(a)
def build():
    for key in 'clean prop fan alloc add dead star ident constant bits mem diamond chain dense mixed back nest many'.split():
        for n in [1,4,8,16,32,64,128,256,512,1024,2048,4096,8192,16384,65536]:
            if (key in ('many','clean','prop','fan','alloc','diamond','mem') and n>1024) or (key=='dense' and n>64):continue
            if key=='many':text=''.join(source('clean',3,k) for k in range(n))
            else:text=source(key,n)
            (D/f'{key}{n}.ll').write_text(text)
    sp.run(['rustc','--crate-type=lib','-Clink-dead-code','--edition=2024','-O','--emit=llvm-ir','front.rs','-o',D/'rust1.ll'],check=True)
if __name__=='__main__':build()
