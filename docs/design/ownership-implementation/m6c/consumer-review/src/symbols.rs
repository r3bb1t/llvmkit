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
    label: std::sync::Arc<str>,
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
        if self.module.bodies.iter().any(|b| b.label.as_ref() == label) {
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
        let (body, _) = insert::<S>(place.module, place.label, false);
        Ok(Declaration {
            label: body.label.clone(),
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
            .find(|f| f.label.as_ref() == label)
            .ok_or(Error::Absent)?;
        if b.signature != TypeId::of::<S::Canonical>() {
            return Err(Error::Signature);
        }
        Ok(Declaration {
            label: b.label.clone(),
            owner: b.owner,
            body: b.body,
            stamp: PhantomData,
        })
    }
    pub fn resume<S: Signature>(
        &mut self,
        d: &Declaration<S>,
    ) -> Result<Block<'_, S, Point<'_, R>>, Error> {
        if self.module.owner != d.owner {
            return Err(Error::Foreign);
        }
        let body = self.module.bodies.get_mut(d.body).ok_or(Error::Absent)?;
        if body.joined || self.module.attached.iter().any(|x| x.body == body.body) {
            return Err(Error::Unsupported);
        }
        if !body.defined || body.done {
            return Err(Error::Closed);
        }
        Ok(Block {
            emit: Emitter {
                body,
                stamp: PhantomData,
            },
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
            attached: &mut self.module.attached,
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
    let (body, attached) = insert::<S>(m, label, true);
    Function {
        body,
        attached,
        stamp: PhantomData,
    }
}
fn insert<S: Signature>(
    m: &mut Module,
    label: String,
    defined: bool,
) -> (&mut Body, &mut Vec<Attachment>) {
    let header = S::header(Key(()), &label);
    let body = Body {
        owner: m.owner,
        body: m.bodies.len(),
        label: label.into(),
        global: false,
        joined: false,
        header,
        signature: TypeId::of::<S::Canonical>(),
        defined,
        done: false,
        lines: vec![],
        next: 0,
        admissions: 0,
    };
    (m.bodies.push_mut(body), &mut m.attached)
}

pub struct Global {
    owner: u64,
    number: usize,
}
impl<R> Bound<'_, R> {
    pub fn fresh_global(&mut self, init: i32) -> Global {
        let number = self.module.unnamed;
        self.module.unnamed += 1;
        let label = number.to_string();
        let body = Body {
            owner: self.module.owner,
            body: self.module.bodies.len(),
            global: true,
            joined: false,
            header: format!("@{number} = internal global i32 {init}\n"),
            label: label.into(),
            signature: TypeId::of::<Global>(),
            defined: true,
            done: true,
            lines: Vec::new(),
            next: 0,
            admissions: 0,
        };
        self.module.bodies.push(body);
        Global {
            owner: self.module.owner,
            number,
        }
    }
}
enum Target<'a> {
    Named(&'a str),
    Indirect(Atom),
}
pub struct Callee<'a, S, P>(Target<'a>, Inv<(S, P)>);
impl<P> Emitter<'_, P> {
    pub fn bind_callee<'a, S: Signature>(
        &mut self,
        key: &'a Declaration<S>,
    ) -> Result<Callee<'a, S, P>, Error> {
        if self.body.owner != key.owner {
            return Err(Error::Foreign);
        }
        Ok(Callee(Target::Named(&key.label), PhantomData))
    }
    pub fn call<S: Signature>(
        &mut self,
        callee: &Callee<'_, S, P>,
        args: S::Params<P>,
    ) -> Local<S::Return, P> {
        let target = match callee.0 {
            Target::Named(s) => format!("@{s}"),
            Target::Indirect(atom) => atom.to_string(),
        };
        let op = format!(
            "call {} {target}({})",
            ty::<S::Return>(),
            S::args::<P>(Key(()), args)
        );
        wrap::<S::Return, P>(self.body.emit(op))
    }
    pub fn global(&mut self, g: &Global) -> Result<Pointer<I<32>, P>, Error> {
        if self.body.owner != g.owner {
            return Err(Error::Foreign);
        }
        Ok(wrap::<Ptr<i32>, P>(
            self.body.source(Atom::Global(g.number)),
        ))
    }
    pub fn null<T: Type>(&self) -> Pointer<T::Key, P> {
        wrap::<Ptr<T>, P>(self.body.source(Atom::Null))
    }
}
impl<P> Pointer<Opaque, P> {
    /// Explicit call-site interpretation. No claim about the target's ABI.
    pub fn as_callee<S: Signature>(self) -> Callee<'static, S, P> {
        Callee(Target::Indirect(self.0.atom), PhantomData)
    }
}

// One initialized variable, one straight-line point per function. Test the
// distinction between a Rust local and an exclusively attached binding.
pub(super) struct Attachment {
    body: usize,
    current: Source,
}
pub struct AssignedVar<K, P>(u64, usize, Inv<(K, P)>);
pub struct VariableId<K>(u64, usize, Inv<K>);
impl<K, P> AssignedVar<K, P> {
    pub fn id(&self) -> VariableId<K> {
        VariableId(self.0, self.1, PhantomData)
    }
}
pub struct WithSsa<'a, S, K, P> {
    block: Block<'a, S, P>,
    slot: &'a mut Source,
    schema: Inv<K>,
}
impl<'a, S: Signature, P> Function<'a, S, P> {
    pub fn ssa_entry<T: Type>(
        self,
        init: Local<T, P>,
    ) -> (WithSsa<'a, S, T::Key, P>, AssignedVar<T::Key, P>) {
        let key = AssignedVar(self.body.owner, self.body.body, PhantomData);
        let slot = self.attached.push_mut(Attachment {
            body: self.body.body,
            current: raw::<T, P>(init),
        });
        let block = Block {
            emit: Emitter {
                body: self.body,
                stamp: PhantomData,
            },
            stamp: PhantomData,
        };
        (
            WithSsa {
                block,
                slot: &mut slot.current,
                schema: PhantomData,
            },
            key,
        )
    }
}
impl<R> Bound<'_, R> {
    pub fn resume_ssa<S: Signature, K: Kind>(
        &mut self,
        d: &Declaration<S>,
        var: &VariableId<K>,
    ) -> Result<
        (
            WithSsa<'_, S, K, Point<'_, R>>,
            AssignedVar<K, Point<'_, R>>,
        ),
        Error,
    > {
        if self.module.owner != d.owner || d.owner != var.0 || d.body != var.1 {
            return Err(Error::Foreign);
        }
        let body = self.module.bodies.get_mut(d.body).ok_or(Error::Absent)?;
        if body.done {
            return Err(Error::Closed);
        }
        let slot = self
            .module
            .attached
            .iter_mut()
            .find(|x| x.body == d.body)
            .ok_or(Error::Absent)?;
        let block = Block {
            emit: Emitter {
                body,
                stamp: PhantomData,
            },
            stamp: PhantomData,
        };
        Ok((
            WithSsa {
                block,
                slot: &mut slot.current,
                schema: PhantomData,
            },
            AssignedVar(d.owner, d.body, PhantomData),
        ))
    }
}
impl<'a, S, K, P> Deref for WithSsa<'a, S, K, P> {
    type Target = Emitter<'a, P>;
    fn deref(&self) -> &Self::Target {
        &self.block
    }
}
impl<S, K, P> DerefMut for WithSsa<'_, S, K, P> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.block
    }
}
impl<S: Signature, K: Kind, P> WithSsa<'_, S, K, P> {
    pub fn assign(&mut self, _: &AssignedVar<K, P>, x: K::Value<P>) {
        *self.slot = K::raw(Key(()), x)
    }
    pub fn read(&self, _: &AssignedVar<K, P>) -> K::Value<P> {
        K::wrap(Key(()), *self.slot)
    }
    pub fn ret(self, x: Local<S::Return, P>) {
        self.block.ret(x)
    }
}
