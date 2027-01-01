#![forbid(unsafe_code)]
use emission::*;
fn main() {
    let mut s=Storage::default();
    make_guard!(key);
    let mut b=s.module().unwrap().add_function(Declaration(0),key).append_block();
    let (x,y,_)=b.params();
    let wide=b.zext::<Width<137>>(x);
    let float=b.sitofp::<f64>(x);
    let v=b.poison::<Vector<i64,Len<4>>>();
    let scalable=b.poison::<Vector<i64,ScalableLen<4>>>();
    let _=(y,wide,float,v,scalable);
    #[cfg(wrong_width)]
    b.int_add(x,2i32);
    #[cfg(native_for_wide)]
    b.int_add(wide,2i64);
    #[cfg(wrong_kind)]
    b.int_mul(float,float);
    #[cfg(wrong_predicate)]
    b.fcmp(IntPredicate::Eq,float,float);
    #[cfg(wrong_mask)]
    b.select(x,y,y);
    #[cfg(lanes)]
    b.int_add(v,scalable);
    #[cfg(shuffle)]
    b.shuffle_zero(v,v,ScalableLen::<4>);
    #[cfg(narrow)]
    b.zext::<i32>(x);
    #[cfg(zero)]
    b.poison::<Width<0>>();
    #[cfg(not_literal)]
    {
        struct Pretend;
        impl<'id> Operand<'id,i64> for Pretend {
            fn operand(self)->Int<'id>{42i64.operand()}
        }
        b.int_add(x,Pretend);
    }
    #[cfg(wrong_property)]
    b.int_add_with(x,y,AddOptions::default().exact());
    b.ret(x);
}
