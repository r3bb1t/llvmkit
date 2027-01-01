use super::*;
use std::any::TypeId;
pub trait Signature: private::Closed + Sized + 'static {
    type Params<P>;
    type Canonical: 'static;
    type Return: Type;
    #[doc(hidden)]
    fn header(_: Key, name: &str) -> String;
    #[doc(hidden)]
    fn params<P>(_: Key, base: Source) -> Self::Params<P>;
    #[doc(hidden)]
    fn args<P>(_: Key, x: Self::Params<P>) -> String;
}
macro_rules! sig {
   ($($t:ident:$n:tt),*)=>{
    impl<R:Type,$($t:Type),*> private::Closed for fn($($t),*)->R {}
    impl<R:Type,$($t:Type),*> Signature for fn($($t),*)->R {
       type Params<P>=($(Local<$t,P>,)*);
       type Return=R;
       type Canonical=fn($($t::Key),*)->R::Key;
       fn header(_:Key,name:&str)->String{
          let types:Vec<String>=vec![$(format!("{} %p{}",ty::<$t>(),$n)),*];
          format!("{} @{name}({})",ty::<R>(),types.join(", "))
       }
       fn params<P>(_:Key,_base:Source)->Self::Params<P>{
          ($(wrap::<$t,P>(Source{atom:Atom::Param($n),.._base}),)*)
       }
       fn args<P>(_:Key,_x:Self::Params<P>)->String{
           let a:Vec<String>=vec![$(format!("{} {}",ty::<$t>(),raw::<$t,P>(_x.$n).atom)),*]; a.join(", ")
       }
    }
   }
}
sig!();
sig!(A:0);
sig!(A:0,B:1);
sig!(A:0,B:1,C:2);

pub struct Name<'a>(&'a str);
impl<'a> Name<'a> {
    pub const fn new(s: &'a str) -> Result<Self, Error> {
        if s.is_empty() {
            return Err(Error::InvalidName);
        }
        let mut rest = s.as_bytes();
        while let Some((head, tail)) = rest.split_first() {
            if *head == 0 {
                return Err(Error::InvalidName);
            }
            rest = tail;
        }
        if matches!(s.as_bytes(), [b'l', b'l', b'v', b'm', b'.', ..]) {
            return Err(Error::Reserved);
        }
        Ok(Self(s))
    }
}
fn label(name: &str) -> String {
    let mut result = String::from("\"");
    for b in name.bytes() {
        if b.is_ascii_graphic() && b != b'"' && b != b'\\' {
            result.push(char::from(b))
        } else {
            result += &format!("\\{b:02X}")
        }
    }
    result.push('"');
    result
}
pub struct Vacant<'m, R> {
    module: &'m mut Module,
    label: String,
    stamp: Inv<R>,
}
pub struct Declaration<S> {
    owner: u64,
    body: usize,
    stamp: Inv<S>,
}
impl<R> Bound<'_, R> {
    pub fn fresh<S: Signature>(&mut self) -> Function<'_, S, Point<'_, R>> {
        let label = self.module.unnamed.to_string();
        self.module.unnamed += 1;
        start(self.module, label)
    }
    pub fn vacant(&mut self, name: Name<'_>) -> Result<Vacant<'_, R>, Error> {
        let label = label(name.0);
        if self.module.bodies.iter().any(|b| b.label == label) {
            return Err(Error::Collision);
        }
        Ok(Vacant {
            module: self.module,
            label,
            stamp: PhantomData,
        })
    }
    pub fn add_function<S: Signature>(
        &mut self,
        name: &str,
    ) -> Result<Function<'_, S, Point<'_, R>>, Error> {
        Ok(self.vacant(Name::new(name)?)?.function())
    }
    pub fn declare<S: Signature>(&mut self, name: &str) -> Result<Declaration<S>, Error> {
        let place = self.vacant(Name::new(name)?)?;
        let body = insert::<S>(place.module, place.label, false);
        Ok(Declaration {
            owner: body.owner,
            body: body.body,
            stamp: PhantomData,
        })
    }
    pub fn lookup<S: Signature>(&self, name: &str) -> Result<Declaration<S>, Error> {
        let label = label(name);
        let b = self
            .module
            .bodies
            .iter()
            .find(|f| f.label == label)
            .ok_or(Error::Absent)?;
        if b.signature != TypeId::of::<S::Canonical>() {
            return Err(Error::Signature);
        }
        Ok(Declaration {
            owner: b.owner,
            body: b.body,
            stamp: PhantomData,
        })
    }
    pub fn define<S: Signature>(
        &mut self,
        d: &Declaration<S>,
    ) -> Result<Function<'_, S, Point<'_, R>>, Error> {
        if self.module.owner != d.owner {
            return Err(Error::Foreign);
        }
        let body = self.module.bodies.get_mut(d.body).ok_or(Error::Absent)?;
        if body.defined {
            return Err(Error::Defined);
        }
        body.defined = true;
        Ok(Function {
            body,
            stamp: PhantomData,
        })
    }
}
impl<'m, R> Vacant<'m, R> {
    pub fn function<S: Signature>(self) -> Function<'m, S, Point<'m, R>> {
        start(self.module, self.label)
    }
}
fn start<'a, S: Signature, R>(m: &'a mut Module, label: String) -> Function<'a, S, Point<'a, R>> {
    Function {
        body: insert::<S>(m, label, true),
        stamp: PhantomData,
    }
}
fn insert<S: Signature>(m: &mut Module, label: String, defined: bool) -> &mut Body {
    let header = S::header(Key(()), &label);
    let body = Body {
        owner: m.owner,
        body: m.bodies.len(),
        label,
        header,
        signature: TypeId::of::<S::Canonical>(),
        defined,
        done: false,
        lines: vec![],
        next: 0,
        admissions: 0,
    };
    m.bodies.push_mut(body)
}
