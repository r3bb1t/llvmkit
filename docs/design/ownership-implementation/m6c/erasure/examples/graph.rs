//! External consumer on the production graph. Rust-only contracts in UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    Capability, InstructionView, IntPredicate, IrBuilder, IrResult, Linkage, Module, ModuleBrand,
    ModuleView, OperandRole, Ptr,
};
use precision::{Identity, InstructionId, edges, global_address, global_direct, instruction_id};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

fn last_occurrences<K: Copy + Eq + Hash, I: DoubleEndedIterator<Item = K>>(ids: I) -> Vec<K> {
    let mut seen = HashSet::new();
    let mut result: Vec<_> = ids.rev().filter(|id| seen.insert(*id)).collect();
    result.reverse();
    result
}

// Exact replacement for the documented helper, including non-instructions.
fn dependencies<B: ModuleBrand, C: Capability>(
    user: InstructionView<'_, B, C>,
) -> IrResult<Vec<Identity<B>>> {
    Ok(last_occurrences(
        edges(user.classify())?.map(|edge| edge.resolved_key()),
    ))
}

// Actual scheduling needs only definitions. Never infer deadness from a projection.
fn candidates<B: ModuleBrand, C: Capability>(
    user: InstructionView<'_, B, C>,
) -> IrResult<Vec<InstructionId<B>>> {
    Ok(last_occurrences(
        edges(user.classify())?.filter_map(|edge| edge.definition()),
    ))
}

// A read-only backward slice crosses opcode and type boundaries. It keeps
// instruction identity and occurrence multiplicity in separate collections.
struct Slice<B: ModuleBrand> {
    definitions: HashSet<InstructionId<B>>,
    frequency: HashMap<Identity<B>, usize>,
}
fn slice<B: ModuleBrand>(owner: ModuleView<'_, B>, root: InstructionId<B>) -> IrResult<Slice<B>> {
    let mut definitions = HashSet::from([root]);
    let mut frequency = HashMap::new();
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        let node = id.observe(owner)?;
        for use_site in edges(node.classify())? {
            *frequency.entry(use_site.resolved_key()).or_default() += 1;
            if let Some(next) = use_site.definition()
                && definitions.insert(next)
            {
                pending.push(next);
            }
        }
    }
    Ok(Slice {
        definitions,
        frequency,
    })
}

fn main() -> IrResult<()> {
    let mut module = Module::dynamic("roles")?;
    let (queue, root, repeated, expected) = {
        let mut key = module.layout_token();
        let m = key.module();
        let global = key
            .globals()
            .add_global("g", m.i32_type().const_int(0_i32))?;
        let direct = global_direct(m.resolve(global)?)?;
        let ptr = global_address(m.resolve(global)?)?;
        let f = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("roles", Linkage::External)?;
        let function = m.resolve(f)?;
        let (a,) = function.params();
        let entry = function.append_basic_block(&mut key, "entry")?;
        let (head, (p,)) = IrBuilder::new_for::<i32>(&mut key)
            .append_block_typed::<(i32,), _, _>(function.as_function(), "head")?;
        let (exit, (out, _address, _direct)) = IrBuilder::new_for::<i32>(&mut key)
            .append_block_typed::<(i32, Ptr, Ptr), _, _>(function.as_function(), "exit")?;

        let b = IrBuilder::at_end(&mut key, entry)?;
        let x = b.int_add(a, 1_i32, "x")?;
        let (first, _) = b.br_call(head.call((x,)))?;

        let b = IrBuilder::at_end(&mut key, head)?;
        let sum = b.int_add(p, p, "sum")?;
        let left = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, sum, 0_i32, "left")?;
        let right = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, sum, 1_i32, "right")?;
        let test = b.select(left, right, left, "test")?;
        let (mid, _) = b.cond_br_call(
            test,
            exit.call((sum, ptr, direct)),
            exit.call((sum, ptr, direct)),
        )?;
        let (last, _) = IrBuilder::at_end(&mut key, exit)?.ret(out)?;

        let start = first.instructions()?.next().unwrap();
        let mut body = mid.instructions()?;
        let phi = body.next().unwrap();
        assert_eq!(candidates(phi)?, [instruction_id(start)]);
        let add = body.next().unwrap();
        let mut uses = edges(add.classify())?;
        let lhs = uses.next().unwrap();
        let rhs = uses.next().unwrap();
        assert_eq!(
            (lhs.role(), rhs.role()),
            (OperandRole::Left, OperandRole::Right)
        );
        assert_eq!(lhs.operand_key(), rhs.operand_key());
        assert_eq!(instruction_id(lhs.user()?), instruction_id(add));
        assert_eq!(
            lhs.instruction_users()?
                .map(instruction_id)
                .collect::<Vec<_>>(),
            [instruction_id(add); 2]
        );
        assert_eq!(candidates(add)?, [instruction_id(phi)]);
        assert!(candidates(start)?.is_empty());
        assert_eq!(dependencies(start)?.len(), 2);

        let l = body.next().unwrap();
        let r = body.next().unwrap();
        let select = body.next().unwrap();
        let queue = candidates(select)?;
        assert_eq!(queue, [instruction_id(r), instruction_id(l)]);
        let mut tail = last.instructions()?;
        let join = tail.next().unwrap();
        let refs = tail.next().unwrap();
        let direct_refs = tail.next().unwrap();
        for inst in [join, refs, direct_refs] {
            let incoming: Vec<_> = edges(inst.classify())?.collect();
            assert_eq!(incoming.len(), 2);
            for (index, edge) in incoming.iter().enumerate() {
                assert_eq!(
                    edge.role(),
                    OperandRole::PhiIncoming {
                        predecessor: mid.id().as_dyn(),
                        index
                    }
                );
            }
            assert_eq!(incoming[0].operand_key(), incoming[1].operand_key());
        }
        let reference = edges(refs.classify())?.next().unwrap();
        assert_eq!(reference.global_variable()?.unwrap().id(), global);
        let unwrapped = edges(direct_refs.classify())?.next().unwrap();
        assert_eq!(unwrapped.operand_key(), reference.resolved_key());
        assert_eq!(unwrapped.resolved_key(), reference.resolved_key());
        assert_ne!(reference.operand_key(), reference.resolved_key());
        assert_eq!(dependencies(refs)?, [reference.resolved_key()]);
        assert!(candidates(refs)?.is_empty());

        let repeated = edges(select.classify())?.next().unwrap().resolved_key();
        (
            queue,
            instruction_id(select),
            repeated,
            [select, l, r, add, phi, start].map(instruction_id),
        )
    };
    let verified = module.verify()?;
    let reached = slice(verified.as_view(), root)?;
    assert_eq!(reached.definitions, HashSet::from(expected));
    assert_eq!(reached.frequency.get(&repeated), Some(&2));
    let foreign = Module::dynamic("different")?.verify()?;
    for id in queue {
        assert!(matches!(
            id.observe(foreign.as_view()),
            Err(llvmkit_ir::IrError::ForeignValueId)
        ));
        let live = id.observe(verified.as_view())?;
        assert!(live.placed().is_some() && live.as_non_terminator().is_some());
    }
    print!("{verified}");
    Ok(())
}
