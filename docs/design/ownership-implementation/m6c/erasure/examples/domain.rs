//! Read-only, instruction-only test of the D7 boundary. This measures occurrence
//! counts so no analysis or mutation protocol is needed. See UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    Dyn, DynBrand, FunctionId, IrBuilder, IrError, IrResult, Linkage, Module, Verified,
};
use precision::{InstructionId, edges, instruction_id};

type Id = InstructionId<DynBrand>;
type Function = FunctionId<Dyn, DynBrand>;
type Graph = Module<DynBrand, Verified>;

mod read {
    use super::*;
    use std::collections::HashMap;
    use std::marker::PhantomData;

    #[derive(Debug)]
    pub enum Failure {
        Graph(IrError),
        OutsideFunction,
    }

    impl From<IrError> for Failure {
        fn from(value: IrError) -> Self {
            Self::Graph(value)
        }
    }

    // Construct from one admitted immutable graph. No caller-supplied data table.
    pub struct Query<'m> {
        module: &'m Graph,
        counts: HashMap<Id, usize>,
    }

    // No independent owner, lookup table or slot argument on the hot path.
    pub struct Row<'q>(&'q usize);

    impl Row<'_> {
        pub fn count(&self) -> usize {
            *self.0
        }
    }

    impl<'m> Query<'m> {
        pub fn new(module: &'m Graph, function: Function) -> IrResult<Self> {
            let f = module.resolve(function)?;
            let mut counts = HashMap::new();
            for block in f.basic_blocks()? {
                for node in block.instructions()? {
                    let count = edges(node.classify())?.count();
                    counts.insert(instruction_id(node), count);
                }
            }
            Ok(Self { module, counts })
        }

        pub fn row(&self, id: Id) -> Result<Row<'_>, Failure> {
            id.observe(self.module.as_view())?;
            // Complete function membership. A miss cannot mean "zero occurrences".
            self.counts
                .get(&id)
                .map(Row)
                .ok_or(Failure::OutsideFunction)
        }

        // Optional internal operation requiring two rows of precisely this query.
        pub fn bind<R>(&self, visit: impl for<'q> FnOnce(Bound<'q, 'm>) -> R) -> R {
            visit(Bound(self, PhantomData))
        }
    }

    type Unique<'q> = PhantomData<fn(&'q ()) -> &'q ()>;
    pub struct Bound<'q, 'm>(&'q Query<'m>, Unique<'q>);
    pub struct Local<'q>(Row<'q>, Unique<'q>);

    impl<'q> Bound<'q, '_> {
        pub fn admit(&self, id: Id) -> Result<Local<'q>, Failure> {
            Ok(Local(self.0.row(id)?, PhantomData))
        }

        pub fn sum(&self, a: &Local<'q>, b: &Local<'q>) -> usize {
            a.0.count() + b.0.count()
        }
    }
}

use read::{Failure, Query};
fn graph() -> IrResult<(Graph, Id, Id, Id)> {
    let mut module = Module::dynamic("test")?;
    let mut live = Vec::new();
    let mut stale = Vec::new();
    {
        let mut key = module.layout_token();
        let m = key.module();
        for name in ["first", "second"] {
            let id = key
                .globals()
                .add_typed_function::<i32, (i32,), _>(name, Linkage::External)?;
            let f = m.resolve(id)?;
            let (x,) = f.params();
            let entry = f.append_basic_block(&mut key, "entry")?;
            let b = IrBuilder::at_end(&mut key, entry)?;
            b.int_add(x, 1_i32, "retired")?;
            let (discard, cursor) = llvmkit_ir::iter::BlockCursor::at_start(b.into_insert_block())
                .step()
                .unwrap();
            stale.push(instruction_id(discard.as_view()));
            discard.erase_from_parent(&mut key)?;
            let b = IrBuilder::at_end(&mut key, cursor.into_block())?;
            let result = b.int_add(x, 2_i32, "live")?;
            let (block, _) = b.ret(result)?;
            live.push(instruction_id(block.instructions()?.next().unwrap()));
        }
    }
    Ok((module.verify()?, live[0], live[1], stale[0]))
}

fn main() -> Result<(), Failure> {
    let (a, here, sibling, dead) = graph()?;
    let (b, there, _, _) = graph()?;
    let q = Query::new(&a, a.function_dyn("first").unwrap())?;
    let other = Query::new(&b, b.function_dyn("first").unwrap())?;
    assert!(matches!(
        Query::new(&a, b.function_dyn("first").unwrap()),
        Err(IrError::ForeignValueId)
    ));
    assert!(matches!(
        q.row(there),
        Err(Failure::Graph(IrError::ForeignValueId))
    ));
    assert!(matches!(q.row(sibling), Err(Failure::OutsideFunction)));
    assert!(matches!(
        q.row(dead),
        Err(Failure::Graph(IrError::ErasedValueId))
    ));
    let row = q.row(here)?;
    assert_eq!(row.count(), 2);
    assert_eq!(row.count(), other.row(there)?.count());
    q.bind(|left| {
        other.bind(|right| {
            let x = left.admit(here)?;
            let y = right.admit(there)?;
            assert_eq!(left.sum(&x, &x), right.sum(&y, &y));
            Ok(())
        })
    })
}
