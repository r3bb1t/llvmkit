// Disposable overlay only. A/B choices for the actual UseList.
// Read policy once per worker. No environment access after initialization.
pub(crate) fn experiment() -> u32 {
    static POLICY: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *POLICY.get_or_init(|| std::env::var("LK_ABLATION").ok().and_then(|s|s.parse().ok()).expect("harness mode"))
}
#[derive(Debug)]
enum Run<T, const MASK:u32> {
    Empty,
    One(T),
    Many(Vec<T>),
}
impl<T,const M:u32> Default for Run<T,M>{
    fn default()->Self{
        if experiment() & M !=0 { Self::Empty } else {Self::Many(Vec::new())}
    }
}
impl<T,const M:u32> core::ops::Deref for Run<T,M>{
    type Target=[T];
    fn deref(&self)->&[T]{
        match self { Self::Empty=>&[],Self::One(t)=>core::slice::from_ref(t),Self::Many(v)=>v }
    }
}
impl<T,const M:u32> core::ops::DerefMut for Run<T,M>{
    fn deref_mut(&mut self)->&mut [T]{
        match self {Self::Empty=>&mut [],Self::One(t)=>core::slice::from_mut(t),Self::Many(v)=>v}
    }
}
impl<T:Copy,const M:u32> Run<T,M>{
    fn push(&mut self,x:T){
        match self { Self::Empty=>*self=Self::One(x),Self::One(first)=>*self=Self::Many(vec![*first,x]),Self::Many(v)=>v.push(x)}
    }
    fn pop(&mut self)->Option<T>{
        match self {Self::Empty=>None,Self::One(t)=>{let x=*t;*self=Self::Empty;Some(x)}, Self::Many(v)=>v.pop()}
    }
    fn retain(&mut self,f:impl Fn(&T)->bool){
        match self {Self::Empty=>(),Self::One(t)=>if !f(t){*self=Self::Empty},Self::Many(v)=>v.retain(f)}
    }
}
impl Run<usize,2>{
    fn insert(&mut self,i:usize,x:usize){
        match self { Self::One(a) if i==0=>*self=Self::Many(vec![x,*a]),Self::Many(v)=>v.insert(i,x),_=>self.push(x)}
    }
}
