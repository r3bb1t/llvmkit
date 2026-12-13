//! Mutation API coverage. Each test is ported from a specific
//! GoogleTest in `orig_cpp/.../llvm/unittests/IR/`. The IR shape is
//! reconstructed via the llvmkit IrBuilder because we do not yet ship a
//! `.ll` parser; assertions match what the upstream test asserts.
//!
//! Also covers llvmkit-specific placement and ownership preflight for
//! replacement and erasure, including registered debug edges.

use llvmkit_ir::metadata::{
    DebugMetadataOperand, DebugRecord, DebugVariableRecord, DebugVariableRecordKind, MetadataId,
};
use llvmkit_ir::{
    Dyn, IntValue, IrBuilder, IrError, Linkage, NoFolder, iter::BlockCursor, module_new,
};

/// Port of `unittests/IR/UseTest.cpp::TEST(UseTest, sort)`, whole.
/// Upstream:
/// ```text
/// define void @f(i32 %x) {
///   %v0 = add i32 %x, 0
///   %v2 = add i32 %x, 2
///   %v5 = add i32 %x, 5
///   %v1 = add i32 %x, 1
///   %v3 = add i32 %x, 3
///   %v7 = add i32 %x, 7
///   %v6 = add i32 %x, 6
///   %v4 = add i32 %x, 4
///   ret void
/// }
/// ```
/// It then `sortUseList`s `%x` by ascending user name and asserts
/// `X.users()` yields `v0 … v7`, re-sorts descending and asserts `v7 … v0`,
/// with `ASSERT_EQ(8u, I)` after each loop.
///
/// This used to be a *setup-only* port: its doc comment said "we don't ship
/// `sortUseList` (mutation primitive deferred)" and it asserted registration
/// order instead — an llvmkit-specific claim with no upstream counterpart,
/// and one that happened to be wrong, since upstream's use list is
/// newest-first. `Value::sort_use_list_by` closed the gap, so the port is
/// finished here rather than left approximated.
///
/// llvmkit builds the module with `IrBuilder` where upstream parses a string:
/// `llvmkit-ir` does not depend on the parser crate. The instruction sequence
/// is upstream's, in its order.
#[test]
fn use_test_sort() -> Result<(), IrError> {
    let mut module = module_new!("u")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(void_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;

    // Order matches the upstream string -- declaration order, not value index.
    for (addend, name) in [
        (0_i32, "v0"),
        (2, "v2"),
        (5, "v5"),
        (1, "v1"),
        (3, "v3"),
        (7, "v7"),
        (6, "v6"),
        (4, "v4"),
    ] {
        b.int_add(x, addend, name)?;
    }
    b.ret_void()?;

    let names = |value: llvmkit_ir::Value<'_, _>| -> Result<Vec<String>, IrError> {
        Ok(value
            .users()?
            .map(|user| user.name().expect("every add is named"))
            .collect())
    };

    // `X.sortUseList([](L, R) { return L.getUser()->getName() < ...; })`
    x.as_erased()
        .sort_use_list_by(&mut key, |left, right| left.name().cmp(&right.name()))
        .expect("sort admitted users");
    let ascending = names(x.as_erased())?;
    assert_eq!(ascending.len(), 8, "upstream's ASSERT_EQ(8u, I)");
    assert_eq!(ascending, ["v0", "v1", "v2", "v3", "v4", "v5", "v6", "v7"]);

    // The same list re-sorted the other way; upstream asserts `v(7 - I)`.
    x.as_erased()
        .sort_use_list_by(&mut key, |left, right| right.name().cmp(&left.name()))
        .expect("sort admitted users");
    let descending = names(x.as_erased())?;
    assert_eq!(descending.len(), 8, "upstream's ASSERT_EQ(8u, I)");
    assert_eq!(descending, ["v7", "v6", "v5", "v4", "v3", "v2", "v1", "v0"]);
    Ok(())
}

/// The use-list order a *fresh* module has, before anything sorts it.
///
/// llvmkit-specific: upstream has no unit test pinning this directly — it is
/// asserted implicitly by `AsmWriter::predictValueUseListOrder`'s
/// `GetsReversed` logic and by every `verify-uselistorder` fixture. It is
/// pinned here because it is a contract three separate things depend on
/// (`uselistorder` index vectors, the printer's shuffle, and RAUW's merge
/// order), and because llvmkit got it backwards until wave 12: `Value::addUse`
/// forwards to `Use::addToList`, which makes each new use the **head**.
#[test]
fn use_list_reads_newest_first() -> Result<(), IrError> {
    let mut module = module_new!("u")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(void_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;

    b.int_add(x, 0_i32, "first")?;
    b.int_add(x, 1_i32, "second")?;
    b.int_add(x, 2_i32, "third")?;
    b.ret_void()?;

    let order: Vec<String> = x
        .as_erased()
        .users()?
        .map(|user| user.name().expect("every add is named"))
        .collect();
    assert_eq!(order, ["third", "second", "first"]);
    Ok(())
}

/// Port of `unittests/IR/BasicBlockTest.cpp::TEST_F(InstrOrderInvalidationTest,
/// EraseNoInvalidation)`. Upstream constructs four `donothing` calls
/// (I1, I2, I3, Ret), erases I2, then asserts I1 still comes before
/// I3 in iteration order.
///
/// We substitute `add` instructions for `donothing` because we do not
/// ship intrinsics; the mutation invariant under test (erasing a
/// middle instruction leaves the surrounding ones in their original
/// relative order) is opcode-independent.
#[test]
fn erase_no_invalidation() -> Result<(), IrError> {
    let mut module = module_new!("e")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(void_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("foo", fn_ty, Linkage::External)?;
    let bb = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(bb)?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;

    let i1 = b.int_add(x, 0_i32, "i1")?;
    let i2 = b.int_add(x, 0_i32, "i2")?;
    let i3 = b.int_add(x, 0_i32, "i3")?;
    let bb = b.into_insert_block();

    // Pre-erase order before the terminator is emitted: I1, I2, I3.
    let pre: Vec<_> = bb.instructions()?.map(|i| i.to_erased()).collect();
    assert_eq!(pre.len(), 3);
    assert_eq!(pre[0], m.resolve(i1)?.as_erased());
    assert_eq!(pre[1], m.resolve(i2)?.as_erased());
    assert_eq!(pre[2], m.resolve(i3)?.as_erased());

    // Erase I2. Upstream: `I2->eraseFromParent(); I2 = nullptr;`
    let cursor = BlockCursor::at_start(bb);
    let (_, cursor) = cursor.step().expect("i1 instruction");
    let (i2_inst, cursor) = cursor.step().expect("i2 instruction");
    let bb = cursor.into_block();
    i2_inst.erase_from_parent(&mut key)?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(bb)?;
    let (bb, ret) = b.ret_void()?;

    // Post-erase: I1, I3, Ret. Upstream asserts via comesBefore +
    // iterator-equality; we assert the iteration order directly.
    let post: Vec<_> = bb.instructions()?.map(|i| i.to_erased()).collect();
    assert_eq!(post.len(), 3);
    assert_eq!(post[0], m.resolve(i1)?.as_erased());
    assert_eq!(post[1], m.resolve(i3)?.as_erased());
    assert_eq!(post[2], ret.to_erased());

    // Upstream's invariant `EXPECT_EQ(std::next(I1->getIterator()),
    // I3->getIterator())` -- I1's successor is now I3.
    Ok(())
}
/// Mirrors `SymbolTableListTraitsImpl.h::removeNodeFromList`: erasing a named
/// instruction removes its value name from the owning function symbol table so
/// the name can be reused by a later instruction.
#[test]
fn erase_releases_local_name_for_reuse() -> Result<(), IrError> {
    let mut module = module_new!("erase-name")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let arg: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;

    let _dead = b.int_add::<i32, _, _, _>(arg, 1_i32, "tmp")?;
    let block = b.into_insert_block();
    let (dead_inst, cursor) = BlockCursor::at_start(block)
        .step()
        .expect("dead instruction");
    dead_inst.erase_from_parent(&mut key)?;
    let block = cursor.into_block();
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(block)?;
    let live = b.int_add::<i32, _, _, _>(arg, 2_i32, "tmp")?;
    b.ret(live)?;

    assert_eq!(m.resolve(live)?.name().as_deref(), Some("tmp"));
    let text = format!("{m}");
    assert!(!text.contains("%tmp1"), "{text}");
    assert!(text.contains("%tmp = add i32 %0, 2\n"), "{text}");
    Ok(())
}

/// Mirrors `SymbolTableListTraitsImpl.h::transferNodesFromList`: inserting a
/// detached named instruction into a different function re-inserts the name into
/// the destination function symbol table and uniquifies conflicts there.
#[test]
fn detached_append_reinserts_and_uniques_against_destination() -> Result<(), IrError> {
    let mut module = module_new!("move-name")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let from = key
        .globals()
        .add_function_dyn("from", fn_ty, Linkage::External)?;
    let from_entry = m.resolve(from)?.append_basic_block(&mut key, "entry")?;
    let from_b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(from_entry)?;
    let _moved_value =
        from_b.int_add::<i32, _, _, _>(i32_ty.const_int(1_i32), i32_ty.const_int(2_i32), "tmp")?;
    let from_block = from_b.into_insert_block();
    let (moved_inst, cursor) = BlockCursor::at_start(from_block)
        .step()
        .expect("moved instruction");
    let from_block = cursor.into_block();
    let moved = moved_inst.detach_from_parent(&mut key)?;
    let from_b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(from_block)?;
    from_b.ret(i32_ty.const_zero())?;

    let to = key
        .globals()
        .add_function_dyn("to", fn_ty, Linkage::External)?;
    let to_entry = m.resolve(to)?.append_basic_block(&mut key, "entry")?;
    let to_b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(to_entry)?;
    let existing =
        to_b.int_add::<i32, _, _, _>(i32_ty.const_int(3_i32), i32_ty.const_int(4_i32), "tmp")?;
    let to_block = to_b.into_insert_block();
    let appended = moved.append_to(&mut key, &to_block)?;
    let appended_value: IntValue<'_, i32, _> = appended.try_into()?;
    let to_b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(to_block)?;
    to_b.ret(appended_value)?;

    assert_eq!(m.resolve(existing)?.name().as_deref(), Some("tmp"));
    assert_eq!(appended_value.name().as_deref(), Some("tmp1"));
    let text = format!("{m}");
    assert!(
        text.contains("define i32 @from() {\nentry:\n  ret i32 0\n}\n"),
        "{text}"
    );
    assert!(
        text.contains("%tmp = add i32 3, 4\n  %tmp1 = add i32 1, 2\n  ret i32 %tmp1\n"),
        "{text}"
    );
    Ok(())
}

/// Mirrors `Value.cpp::Value::setNameImpl`: a detached instruction has no
/// symbol table, so renaming it updates the carried `ValueData.name` without
/// re-registering that name in the old parent function.
#[test]
fn detached_set_name_updates_carried_name_without_old_parent_binding() -> Result<(), IrError> {
    let mut module = module_new!("detached-rename")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;

    let _original =
        b.int_add::<i32, _, _, _>(i32_ty.const_int(1_i32), i32_ty.const_int(2_i32), "tmp")?;
    let block = b.into_insert_block();
    let (detached_inst, cursor) = BlockCursor::at_start(block)
        .step()
        .expect("original instruction");
    let detached = detached_inst.detach_from_parent(&mut key)?;
    let block = cursor.into_block();
    detached.to_erased().set_name(&mut key, "renamed")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(block)?;
    let live =
        b.int_add::<i32, _, _, _>(i32_ty.const_int(3_i32), i32_ty.const_int(4_i32), "tmp")?;
    let block = b.into_insert_block();
    let inserted = detached.append_to(&mut key, &block)?;
    let inserted_value: IntValue<'_, i32, _> = inserted.try_into()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(block)?;
    let sum = b.int_add::<i32, _, _, _>(live, inserted_value, "sum")?;
    b.ret(sum)?;

    assert_eq!(m.resolve(live)?.name().as_deref(), Some("tmp"));
    assert_eq!(inserted_value.name().as_deref(), Some("renamed"));
    let text = format!("{m}");
    assert!(text.contains("%tmp = add i32 3, 4\n"), "{text}");
    assert!(text.contains("%renamed = add i32 1, 2\n"), "{text}");
    assert!(!text.contains("%tmp1"), "{text}");
    Ok(())
}

/// Side-invariant from `EraseNoInvalidation`: erasing an instruction
/// also deregisters it from each operand's reverse use-list. Upstream
/// does not assert this directly because LLVM's use-list removal is a
/// side effect of `~Use::~Use()` running during deletion; we surface
/// it via `Value::num_uses` which is the llvmkit equivalent of
/// `Value::user_iterator` distance.
#[test]
fn erase_deregisters_from_operand_use_lists() -> Result<(), IrError> {
    let mut module = module_new!("e")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(void_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("foo", fn_ty, Linkage::External)?;
    let bb = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(bb)?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;

    let i1 = b.int_add(x, 0_i32, "i1")?;
    let i2 = b.int_add(x, 0_i32, "i2")?;
    let i3 = b.int_add(x, 0_i32, "i3")?;
    let bb = b.into_insert_block();

    let erased_id = m.resolve(i2)?.as_erased().id();
    // Pre-erase: x has 3 users (one per add).
    assert_eq!(x.as_erased().num_uses()?, 3);

    let cursor = BlockCursor::at_start(bb);
    let (_, cursor) = cursor.step().expect("i1 instruction");
    let (i2_inst, cursor) = cursor.step().expect("i2 instruction");
    let bb = cursor.into_block();
    i2_inst.erase_from_parent(&mut key)?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(bb)?;
    let _ = b.ret_void()?;

    // Post-erase: x has 2 users (only the surviving adds).
    assert_eq!(x.as_erased().num_uses()?, 2);
    let users: Vec<_> = x.as_erased().users()?.map(|i| i.to_erased()).collect();
    assert!(users.contains(&m.resolve(i1)?.as_erased()));
    assert!(users.contains(&m.resolve(i3)?.as_erased()));
    assert!(m.try_view(i2).is_none());
    assert!(!users.iter().any(|user| user.id() == erased_id));
    Ok(())
}

/// Mirrors `llvm/test/Assembler/metadata-use-uselistorder.ll`'s stated rule
/// (uses inside metadata operands count toward use-list order):
/// uses wrapped in metadata must still participate in value use tracking, but
/// are distinct from ordinary instruction users.
#[test]
fn metadata_constant_operand_counts_as_structural_value_use() -> Result<(), IrError> {
    let mut owner = module_new!("md-use")?;
    let mut layout = owner.layout_token();
    let m = layout.module();
    let i64_ty = m.i64_type();
    let c = i64_ty.const_int(4_i64);
    assert_eq!(c.as_erased().num_uses()?, 0);

    let md = layout.metadata_constant(c)?;
    let tuple = layout.metadata_tuple([md])?;
    let idx = layout.get_or_insert_named_metadata("uses")?;
    layout.named_metadata_add_operand(idx, tuple)?;

    assert_eq!(c.as_erased().num_uses()?, 1);
    assert_eq!(c.as_erased().users()?.len(), 0);
    assert!(format!("{m}").contains("!0 = !{i64 4}"));
    Ok(())
}

/// Mirrors `lib/IR/Instruction.cpp::Instruction::moveBefore` and
/// `Instruction::moveAfter`: moving an instruction relative to itself is a
/// no-op and must not detach it from its parent block.
#[test]
fn self_anchored_instruction_moves_are_no_ops() -> Result<(), IrError> {
    let mut module = module_new!("self-move")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let a =
        builder.int_add::<i32, _, _, _>(i32_ty.const_int(1_i32), i32_ty.const_int(2_i32), "a")?;
    let b = builder.int_add::<i32, _, _, _>(a, i32_ty.const_int(3_i32), "b")?;

    let block = builder.into_insert_block();
    let cursor = BlockCursor::at_start(block);
    let (a_inst, cursor) = cursor.step().expect("a instruction");
    let a_anchor = a_inst.placed().expect("attached anchor");
    a_inst.move_before(&mut key, a_anchor)?;
    let (b_inst, cursor) = cursor.step().expect("b instruction");
    let b_anchor = b_inst.placed().expect("attached anchor");
    b_inst.move_after(&mut key, b_anchor)?;

    let block = cursor.into_block();
    let builder = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(block)?;
    builder.ret(b)?;
    let text = format!("{m}");
    assert!(text.contains("%a = add i32 1, 2"), "{text}");
    assert!(text.contains("%b = add i32 %a, 3"), "{text}");
    assert!(text.contains("ret i32 %b"), "{text}");
    Ok(())
}

/// Subset of `unittests/IR/BasicBlockDbgInfoTest.cpp::MarkerOperations`.
/// When the first instruction leaves a block, its debug record precedes the
/// records already at the next instruction. Also checks llvmkit's registered
/// value uses across that move.
#[test]
fn erasing_an_instruction_preserves_the_order_and_uses_of_its_debug_records() -> Result<(), IrError>
{
    let mut module = module_new!("dbg-use")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(void_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let source = b.int_add::<i32, _, _, _>(x, 1_i32, "source")?;
    let source_value = m.resolve(source)?.as_erased();
    assert_eq!(source_value.num_uses()?, 0);
    let _add =
        b.int_add::<i32, _, _, _>(i32_ty.const_int(1_i32), i32_ty.const_int(2_i32), "sum")?;
    let block = b.into_insert_block();
    let (inst, cursor) = BlockCursor::at_start(block)
        .step()
        .expect("source instruction");
    let (to_erase, cursor) = cursor.step().expect("sum instruction");
    let md = key.metadata_tuple(Vec::<MetadataId<_>>::new())?;
    let record = |name, value| {
        DebugRecord::Variable(DebugVariableRecord::new(
            DebugVariableRecordKind::Value,
            DebugMetadataOperand::Value(value),
            name,
            md,
            md,
        ))
    };
    let names = [
        key.metadata_string("first")?,
        key.metadata_string("second")?,
        key.metadata_string("third")?,
    ];
    let [first, second, third] = names.map(|name| record(name, source_value.id()));
    key.push_instruction_debug_record(to_erase.to_erased().id(), first.clone())?;

    assert_eq!(source_value.num_uses()?, 1);
    assert_eq!(source_value.users()?.len(), 0);
    let view = to_erase.as_view();
    let before = format!("{m}");
    // MarkerOperations keeps an end marker. With no trailing storage,
    // refusal must leave the original record and its reverse edge intact.
    assert!(matches!(
        to_erase.erase_from_parent(&mut key),
        Err(IrError::TrailingDebugRecords)
    ));
    assert_eq!(format!("{m}"), before);
    assert_eq!(source_value.num_uses()?, 1);
    assert_eq!(
        view.debug_records()?.collect::<Vec<_>>().as_slice(),
        core::slice::from_ref(&first)
    );

    let (_, cursor) = BlockCursor::at_start(cursor.into_block())
        .step()
        .expect("source instruction");
    let (to_detach, cursor) = cursor.step().expect("surviving sum");
    assert!(matches!(
        to_detach.detach_from_parent(&mut key),
        Err(IrError::TrailingDebugRecords)
    ));
    assert_eq!(format!("{m}"), before);

    let (source, cursor) = BlockCursor::at_start(cursor.into_block())
        .step()
        .expect("source instruction");
    let (to_erase, cursor) = cursor.step().expect("surviving sum");
    let block = cursor.into_block();
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(block)?;
    let (_, terminator) = b.ret_void()?;
    key.push_instruction_debug_record(terminator.to_erased().id(), second.clone())?;
    key.push_instruction_debug_record(terminator.to_erased().id(), third.clone())?;

    let dead = to_erase.to_erased();
    let dead_id = dead.id();
    to_erase.erase_from_parent(&mut key)?;
    assert_eq!(
        dead.sort_use_list_by(&mut key, |_, _| core::cmp::Ordering::Equal),
        Err(llvmkit_ir::UseListEditError::ErasedValue)
    );
    let stale = key.metadata_string("stale")?;
    assert!(matches!(
        key.push_instruction_debug_record(terminator.to_erased().id(), record(stale, dead_id)),
        Err(llvmkit_ir::IrError::ErasedValueId)
    ));
    assert_eq!(
        terminator.debug_records()?.collect::<Vec<_>>(),
        [first, second, third]
    );
    assert_eq!(source_value.num_uses()?, 3);
    inst.replace_all_uses_with(&mut key, x)?;
    assert_eq!(source_value.num_uses()?, 0);
    let expected = names.map(|name| record(name, x.as_erased().id()));
    assert_eq!(terminator.debug_records()?.collect::<Vec<_>>(), expected);

    let source_record = record(key.metadata_string("source-location")?, x.as_erased().id());
    key.push_instruction_debug_record(source.to_erased().id(), source_record.clone())?;
    let uses = x.as_erased().num_uses()?;
    let detached = source.detach_from_parent(&mut key)?;
    assert_eq!(detached.debug_records()?.count(), 0);
    assert_eq!(
        terminator.debug_records()?.collect::<Vec<_>>(),
        [source_record]
            .into_iter()
            .chain(expected)
            .collect::<Vec<_>>()
    );
    assert_eq!(x.as_erased().num_uses()?, uses);
    detached.drop_detached(&mut key)?;
    Ok(())
}

/// Mirrors `llvm/test/Assembler/metadata-use-uselistorder.ll`'s debug-records
/// note (a debug record still uses `ValueAsMetadata`, so its operand is a use):
/// debug-record `ValueAsMetadata` edges are outside the instruction operand
/// list, but `Value::replaceAllUsesWith` still rewrites them.
#[test]
fn debug_record_value_operand_is_rewritten_by_rauw() -> Result<(), IrError> {
    let mut module = module_new!("dbg-rauw")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(void_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;

    let source = b.int_add::<i32, _, _, _>(x, i32_ty.const_int(1_i32), "source")?;
    let _anchor =
        b.int_add::<i32, _, _, _>(i32_ty.const_int(2_i32), i32_ty.const_int(3_i32), "anchor")?;
    let block = b.into_insert_block();
    let cursor = BlockCursor::at_start(block);
    let (source_inst, cursor) = cursor.step().expect("source instruction");
    let (anchor_inst, cursor) = cursor.step().expect("anchor instruction");
    let md = key.metadata_tuple(Vec::<MetadataId<_>>::new())?;
    key.push_instruction_debug_record(
        anchor_inst.to_erased().id(),
        DebugRecord::Variable(DebugVariableRecord::new(
            DebugVariableRecordKind::Value,
            DebugMetadataOperand::Value(m.resolve(source)?.as_erased().id()),
            md,
            md,
            md,
        )),
    )?;

    let replacement = i32_ty.const_int(42_i32);
    assert_eq!(m.resolve(source)?.as_erased().num_uses()?, 1);
    assert_eq!(replacement.as_erased().num_uses()?, 0);

    source_inst.replace_all_uses_with(&mut key, replacement)?;

    assert_eq!(m.resolve(source)?.as_erased().num_uses()?, 0);
    assert_eq!(replacement.as_erased().num_uses()?, 1);
    let records: Vec<_> = anchor_inst.debug_records()?.collect();
    let DebugRecord::Variable(record) = &records[0] else {
        panic!("expected variable debug record");
    };
    assert_eq!(
        record.location(),
        DebugMetadataOperand::Value(replacement.as_erased().id())
    );
    let block = cursor.into_block();
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(block)?;
    let _ = b.ret_void()?;
    Ok(())
}

/// `BasicBlock::split_at` refuses a split point that lives in another block of
/// the same function, and refuses it before anything is appended: the module
/// prints exactly as it did before the call.
///
/// No upstream counterpart: `BasicBlock::splitBasicBlock`
/// (`lib/IR/BasicBlock.cpp`) takes the split point as an iterator into the
/// block's own instruction list, so a split point from another block has no
/// error path there — it asserts only that the block is terminated and that the
/// iterator is not `end()`. llvmkit takes an `InstructionView`, which can name
/// any instruction, so it returns `BlockError::SplitPointNotInBlock`, and a refused
/// call must not mutate. `split_at` used to append the new block
/// before looking for the split point, so this call returned the error and
/// left an empty `entry.split` block in the function.
#[test]
fn split_at_refuses_an_instruction_of_another_block_without_mutating() -> Result<(), IrError> {
    let mut module = module_new!("split-at-foreign-block")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let next = m.resolve(f)?.append_basic_block(&mut key, "next")?;

    // entry: br next    next: ret 0
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    b.br(next.id())?;
    let b2 = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(next)?;
    b2.ret(i32_ty.const_int(0_u32))?;
    let printed_before = format!("{m}");

    let mut blocks = m
        .resolve(f)?
        .basic_blocks()
        .expect("coherent function body");
    let entry = blocks.next().expect("entry was appended first");
    let next = blocks.next().expect("next was appended second");
    let foreign = next.terminator()?.expect("next is terminated by the ret");

    let result = entry.split_at(&mut key, &foreign, "entry.split");
    assert!(
        matches!(
            result,
            Err(IrError::Block(llvmkit_ir::BlockError::SplitPointNotInBlock))
        ),
        "split_at must refuse a split point outside the block"
    );
    assert_eq!(
        format!("{m}"),
        printed_before,
        "a refused split must not mutate the module"
    );
    Ok(())
}

/// `BasicBlock::splitBasicBlock` (`lib/IR/BasicBlock.cpp`) opens with
/// `assert(getTerminator() && "Can't use splitBasicBlock on degenerate BB!")`.
/// `split_at` is only callable on a `Terminated` handle, but that typestate is
/// not proof on its own: `FunctionValue::basic_blocks` hands out `Terminated`
/// views of every block. So the assert is also a runtime refusal, raised before
/// anything is appended or moved.
///
/// llvmkit-specific: upstream crashes here rather than returning, so there is
/// no upstream test to port; refusing is hardening, not a divergence.
#[test]
fn split_at_refuses_a_block_without_a_terminator_without_mutating() -> Result<(), IrError> {
    let mut module = module_new!("split-at-degenerate-block")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let _x = b.int_add::<i32, _, _, _>(i32_ty.const_int(1_u32), i32_ty.const_int(2_u32), "x")?;
    let printed_before = format!("{m}");

    let entry = m
        .resolve(f)?
        .basic_blocks()
        .expect("coherent function body")
        .next()
        .expect("entry was appended");
    let x = entry.instructions()?.next().expect("entry holds %x");

    let result = entry.split_at(&mut key, &x, "entry.split");
    assert!(
        matches!(
            result,
            Err(IrError::Block(llvmkit_ir::BlockError::DegenerateSplit {
                split: llvmkit_ir::BlockSplit::At
            }))
        ),
        "split_at must refuse a block without a terminator"
    );
    assert_eq!(
        format!("{m}"),
        printed_before,
        "a refused split must not mutate the module"
    );
    Ok(())
}

/// `BasicBlock::splitBasicBlockBefore` (`lib/IR/BasicBlock.cpp`) opens with
/// `assert(getTerminator() && "Can't use splitBasicBlockBefore on degenerate
/// BB!")`. As for `split_at`, the `Terminated` handle `basic_blocks` hands out
/// is no proof, so `split_before` refuses at run time before anything is
/// created, moved or retargeted.
///
/// llvmkit-specific: upstream crashes here rather than returning, so there is
/// no upstream test to port; refusing is hardening, not a divergence.
#[test]
fn split_before_refuses_a_block_without_a_terminator_without_mutating() -> Result<(), IrError> {
    let mut module = module_new!("split-before-degenerate-block")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let _x = b.int_add::<i32, _, _, _>(i32_ty.const_int(1_u32), i32_ty.const_int(2_u32), "x")?;
    let printed_before = format!("{m}");

    let entry = m
        .resolve(f)?
        .basic_blocks()
        .expect("coherent function body")
        .next()
        .expect("entry was appended");
    let x = entry.instructions()?.next().expect("entry holds %x");

    let result = entry.split_before(&mut key, &x, "entry.head");
    assert!(
        matches!(
            result,
            Err(IrError::Block(llvmkit_ir::BlockError::DegenerateSplit {
                split: llvmkit_ir::BlockSplit::Before
            }))
        ),
        "split_before must refuse a block without a terminator"
    );
    assert_eq!(
        format!("{m}"),
        printed_before,
        "a refused split must not mutate the module"
    );
    Ok(())
}

/// `Instruction::removeFromParent` (`lib/IR/Instruction.cpp`) takes the
/// instruction out of its block's list, and `Instruction::getParent` answers
/// null for it afterwards: the `Parent` pointer is cleared by the
/// `ilist` traits' `removeNodeFromList`. llvmkit's `detach_from_parent` must
/// leave the same state — a detached instruction names no block — and
/// re-inserting it must name the new one.
///
/// llvmkit-specific: no upstream unit test asserts the null parent
/// (`rg -n "removeFromParent" unittests/IR/*.cpp` reaches only
/// `BasicBlockTest.cpp`'s `RemoveNoInvalidation`, which asserts instruction
/// order). The attached reads on either side are the positive controls.
#[test]
fn detach_from_parent_leaves_the_instruction_in_no_block() -> Result<(), IrError> {
    let mut module = module_new!("detached-parent")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let _x = b.int_add::<i32, _, _, _>(i32_ty.const_int(1_u32), i32_ty.const_int(2_u32), "x")?;
    let block = b.into_insert_block();
    let block_id = block.id();
    let (instruction, cursor) = BlockCursor::at_start(block).step().expect("entry holds %x");
    let block = cursor.into_block();

    // Positive control: attached, it names the block it is in.
    assert_eq!(instruction.as_view().parent()?, Some(block_id.as_dyn()));

    let detached = instruction.detach_from_parent(&mut key)?;
    assert_eq!(
        detached.as_view().parent()?,
        None,
        "a detached instruction is in no block"
    );

    let reattached = detached.append_to(&mut key, &block)?;
    assert_eq!(
        reattached.as_view().parent()?,
        Some(block_id.as_dyn()),
        "re-inserting names the new block"
    );
    Ok(())
}

/// `IRBuilderBase::SetInsertPoint(Instruction *I)` (`IR/IRBuilder.h`) reads
/// `I->getParent()` and inserts into it. For an instruction in no block that
/// pointer is null and upstream dereferences it; llvmkit refuses with
/// [`IrError::InstructionHasNoParent`] before anything is created (D10).
///
/// llvmkit-specific: upstream has no test for the null case, because there is
/// no defined behaviour to test. The attached anchor is the positive control.
#[test]
fn position_before_refuses_an_anchor_in_no_block_without_mutating() -> Result<(), IrError> {
    let mut module = module_new!("position-before-detached")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty.as_type(), [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let _x = b.int_add(a, 1_i32, "x")?;
    let block = b.into_insert_block();
    let (anchor, cursor) = BlockCursor::at_start(block).step().expect("entry holds %x");
    let block = cursor.into_block();

    // Positive control: an anchor in a block positions the builder, and the
    // instruction it emits lands before that anchor. Its left operand is a
    // parameter, so this builder's default folder cannot turn the add into a
    // constant and leave no instruction behind to find.
    let positioned = IrBuilder::new_for::<Dyn>(&mut key)
        .position_before(anchor.placed().expect("attached anchor"))?;
    let _before = positioned.int_add(a, 2_i32, "before")?;
    assert_eq!(
        block
            .instructions()?
            .map(|instruction| instruction.name())
            .collect::<Vec<_>>(),
        vec![Some("before".to_string()), Some("x".to_string())],
        "the positive control's instruction lands before the anchor"
    );

    // The witness is minted while the anchor is still in its block, then the
    // anchor leaves it: the one case a `PlacedInstruction` cannot rule out,
    // because nothing freezes the layout between the mint and the call.
    let stale = anchor.placed().expect("attached anchor");
    let detached = anchor.detach_from_parent(&mut key)?;
    assert_eq!(
        detached.as_view().placed().map(|placed| placed.block()),
        None,
        "a detached instruction mints no witness"
    );
    let printed_before = format!("{m}");
    let refused = IrBuilder::new_for::<Dyn>(&mut key).position_before(stale);
    assert!(
        matches!(refused, Err(IrError::InstructionHasNoParent)),
        "a stale witness must be refused"
    );
    assert_eq!(
        format!("{m}"),
        printed_before,
        "a refused positioning must not mutate the module"
    );
    Ok(())
}

/// `Instruction::moveBefore` and `Instruction::insertBefore`
/// (`lib/IR/Instruction.cpp`) both read `InsertPos->getParent()` — null for an
/// anchor that is in no block. llvmkit refuses with
/// [`IrError::InstructionHasNoParent`], and the refusal happens before the
/// moved instruction leaves its own block, so a rejected move strands nothing.
///
/// llvmkit-specific, as above: the anchored moves in
/// `self_anchored_instruction_moves_are_no_ops` are the positive control for
/// the same entry points.
#[test]
fn a_move_or_insert_refuses_an_anchor_in_no_block_without_mutating() -> Result<(), IrError> {
    let mut module = module_new!("move-detached-anchor")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let _x = b.int_add::<i32, _, _, _>(i32_ty.const_int(1_u32), i32_ty.const_int(2_u32), "x")?;
    let _y = b.int_add::<i32, _, _, _>(i32_ty.const_int(3_u32), i32_ty.const_int(4_u32), "y")?;
    let block = b.into_insert_block();
    let (anchor, cursor) = BlockCursor::at_start(block).step().expect("entry holds %x");
    let (mover, cursor) = cursor.step().expect("entry holds %y");
    let block = cursor.into_block();
    // As in the positioning test: the witness is minted while the anchor is
    // in its block, and the anchor then leaves it.
    let stale = anchor.placed().expect("attached anchor");
    let detached_anchor = anchor.detach_from_parent(&mut key)?;
    let printed_before = format!("{m}");

    let refused = mover.move_before(&mut key, stale);
    assert!(
        matches!(refused, Err(IrError::InstructionHasNoParent)),
        "moving before a stale witness must be refused"
    );
    assert_eq!(
        format!("{m}"),
        printed_before,
        "a refused move must leave the mover in its block"
    );

    let (mover, cursor) = BlockCursor::at_start(block).step().expect("entry holds %y");
    let _ = cursor.into_block();
    assert!(
        detached_anchor.as_view().placed().is_none(),
        "a detached anchor mints no witness"
    );
    let refused = mover.move_after(&mut key, stale);
    assert!(
        matches!(refused, Err(IrError::InstructionHasNoParent)),
        "moving after a stale witness must be refused"
    );
    assert_eq!(format!("{m}"), printed_before, "still unmoved");
    Ok(())
}

/// `BasicBlock::placed_instructions` mints a witness per instruction without a
/// check, because the block is the one being walked rather than a field read.
///
/// **No upstream counterpart.** `BasicBlock::iterator`
/// (`include/llvm/IR/BasicBlock.h`) yields `Instruction &`, whose
/// `getParent()` upstream's callers dereference without asking, so there is no
/// upstream behaviour to port. The claim is llvmkit's own, in three parts:
/// every witness the walk yields names the walked block; the walk agrees with
/// [`BasicBlock::instructions`] element for element; and a witness taken
/// straight from the walk drives `position_before` with no `Option` in
/// between, which is what distinguishes this mint from
/// `InstructionView::placed`.
#[test]
fn placed_instructions_mint_a_witness_for_the_block_being_walked() -> Result<(), IrError> {
    let mut module = module_new!("placed-instructions")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty.as_type(), [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let _x = b.int_add(a, 1_i32, "x")?;
    let _y = b.int_add(a, 2_i32, "y")?;
    let block = b.into_insert_block();
    let block_id = block.id();

    assert_eq!(
        block.placed_instructions()?.len(),
        2,
        "the walk covers the whole block"
    );
    for placed in block.placed_instructions()? {
        assert_eq!(
            placed.block(),
            block_id.as_dyn(),
            "a witness from the walk names the walked block"
        );
    }
    assert_eq!(
        block
            .placed_instructions()?
            .map(|placed| placed.instruction())
            .collect::<Vec<_>>(),
        block.instructions()?.collect::<Vec<_>>(),
        "the witness walk and the view walk agree element for element"
    );

    // The mint needs no `ok_or`: `position_before` takes what the walk yields.
    let anchor = block
        .placed_instructions()?
        .next()
        .expect("entry holds two instructions");
    let positioned = IrBuilder::new_for::<Dyn>(&mut key).position_before(anchor)?;
    let _first = positioned.int_add(a, 3_i32, "first")?;
    assert_eq!(
        block
            .instructions()?
            .map(|instruction| instruction.name())
            .collect::<Vec<_>>(),
        vec![
            Some("first".to_string()),
            Some("x".to_string()),
            Some("y".to_string())
        ],
        "the emitted instruction lands before the anchor the walk yielded"
    );
    Ok(())
}

/// llvmkit-specific placement evidence around Instruction::moveBefore and
/// IRBuilderBase::SetInsertPoint. A moved instruction can still be an anchor
/// through a fresh observation in the destination block.
#[test]
fn placement_does_not_follow_an_anchor_to_another_block() -> Result<(), IrError> {
    let mut module = module_new!("moved-anchor")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ty = m.i32_type();
    let f = key.globals().add_function_dyn(
        "f",
        m.function_type_no_parameters(ty)?,
        Linkage::External,
    )?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let other = m.resolve(f)?.append_basic_block(&mut key, "other")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let _x = b.int_add::<i32, _, _, _>(ty.const_int(1_u32), ty.const_int(2_u32), "x")?;
    let _y = b.int_add::<i32, _, _, _>(ty.const_int(3_u32), ty.const_int(4_u32), "y")?;
    let (anchor, cursor) = BlockCursor::at_start(b.into_insert_block()).step().unwrap();
    let (mover, _) = cursor.step().unwrap();
    let stale = anchor.placed().expect("attached anchor");
    let anchor = anchor
        .detach_from_parent(&mut key)?
        .append_to(&mut key, &other)?;
    let before = format!("{m}");
    assert!(matches!(
        IrBuilder::new_for::<Dyn>(&mut key).position_before(stale),
        Err(IrError::Block(llvmkit_ir::BlockError::AnchorNotInBlock))
    ));
    assert!(matches!(
        mover.move_before(&mut key, stale),
        Err(IrError::Block(llvmkit_ir::BlockError::AnchorNotInBlock))
    ));
    assert_eq!(format!("{m}"), before);
    let _positioned = IrBuilder::new_for::<Dyn>(&mut key)
        .position_before(anchor.placed().expect("attached anchor"))?;
    Ok(())
}

/// llvmkit-specific ownership check before Value::doRAUW (llvm/lib/IR/Value.cpp).
/// A parameter from another function can have the same type and module.
#[test]
fn replacement_rejects_another_functions_argument_before_publication() -> Result<(), IrError> {
    let mut module = module_new!("foreign-replacement")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ty = m.i32_type();
    let fn_ty = m.function_type(ty, [ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let g = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let x = b.int_add::<i32, _, _, _>(ty.const_int(1_u32), ty.const_int(2_u32), "x")?;
    let _y = b.int_add::<i32, _, _, _>(m.resolve(x)?, ty.const_int(3_u32), "y")?;
    let (inst, _) = BlockCursor::at_start(b.into_insert_block()).step().unwrap();
    let foreign = m.resolve(g)?.param(0)?;
    let before = format!("{m}");
    assert!(matches!(
        inst.replace_all_uses_with(&mut key, foreign),
        Err(IrError::Block(llvmkit_ir::BlockError::BlockNotInFunction))
    ));
    assert_eq!(format!("{m}"), before);
    assert!(!foreign.as_erased().has_uses()?);
    assert!(m.resolve(x)?.as_erased().has_uses()?);
    Ok(())
}

/// llvmkit-specific. Two snapshots can name the same LLVM instruction list.
/// After Instruction::eraseFromParent, removeFromParent or reattachment,
/// a cursor must never hand out the old placement as an attached instruction.
#[test]
fn cursor_skips_erased_detached_and_relocated_instructions() -> Result<(), IrError> {
    let mut module = module_new!("cursor")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ty = m.i32_type();
    let f = key.globals().add_function_dyn(
        "f",
        m.function_type_no_parameters(ty)?,
        Linkage::External,
    )?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let other = m.resolve(f)?.append_basic_block(&mut key, "other")?;
    let id = entry.id();
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    for name in ["removed", "detached", "relocated", "kept"] {
        b.int_add::<i32, _, _, _>(ty.const_zero(), ty.const_zero(), name)?;
    }
    let snapshot = BlockCursor::at_start(b.into_insert_block());
    let live = IrBuilder::new_for::<Dyn>(&mut key).position_at_end_dyn(id)?;
    let (removed, cursor) = BlockCursor::at_start(live.into_insert_block())
        .step()
        .unwrap();
    let (detached, cursor) = cursor.step().unwrap();
    let (relocated, _) = cursor.step().unwrap();
    removed.erase_from_parent(&mut key)?;
    let detached = detached.detach_from_parent(&mut key)?;
    let _relocated = relocated
        .detach_from_parent(&mut key)?
        .append_to(&mut key, &other)?;
    let (kept, rest) = snapshot.step().expect("surviving instruction");
    assert_eq!(kept.name().as_deref(), Some("kept"));
    assert!(rest.step().is_none());
    detached.drop_detached(&mut key)?;
    Ok(())
}

/// llvmkit-specific. An instruction lifecycle handle can survive a second
/// cursor erasing or detaching it. LLVM Instruction::getParent then returns
/// null. The read cannot recreate attachment and mutation must be refused.
#[test]
fn retained_lifecycle_checks_current_placement() -> Result<(), IrError> {
    let mut module = module_new!("retained-lifecycle")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ty = m.i32_type();
    let f = key.globals().add_function_dyn(
        "f",
        m.function_type_no_parameters(ty)?,
        Linkage::External,
    )?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let id = entry.id();
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    for name in ["removed", "detached"] {
        b.int_add::<i32, _, _, _>(ty.const_zero(), ty.const_zero(), name)?;
    }
    let (a, cursor) = BlockCursor::at_start(b.into_insert_block()).step().unwrap();
    let (b, cursor) = cursor.step().unwrap();
    assert_eq!(a.parent()?, id.as_dyn());
    let (removed, cursor) = BlockCursor::at_start(cursor.into_block()).step().unwrap();
    let (detached, _) = cursor.step().unwrap();
    removed.erase_from_parent(&mut key)?;
    let detached = detached.detach_from_parent(&mut key)?;
    assert!(matches!(
        llvmkit_ir::InstructionView::try_from(a.to_erased()),
        Err(IrError::ErasedValueId)
    ));
    assert!(matches!(
        llvmkit_ir::IntValue::<i32, _>::try_from(a.to_erased()),
        Err(IrError::ErasedValueId)
    ));
    let _live = llvmkit_ir::IntValue::<i32, _>::try_from(b.to_erased())?;
    assert!(
        llvmkit_ir::InstructionView::try_from(b.to_erased())?
            .parent()?
            .is_none()
    );
    assert!(matches!(a.parent(), Err(IrError::ErasedValueId)));
    assert!(a.placed().is_none());
    assert!(matches!(b.parent(), Err(IrError::InstructionHasNoParent)));
    assert!(b.placed().is_none());
    assert!(matches!(
        a.erase_from_parent(&mut key),
        Err(IrError::ErasedValueId)
    ));
    assert!(matches!(
        b.erase_from_parent(&mut key),
        Err(IrError::InstructionHasNoParent)
    ));
    detached.drop_detached(&mut key)?;
    Ok(())
}

/// llvmkit-specific. IRBuilderBase::SetInsertPoint and Instruction::insertInto
/// require a valid position. Closing the block by ID also closes an older
/// construction handle, including a cursor taken before the return.
#[test]
fn stale_open_block_cannot_reissue_a_cursor_or_accept_an_append() -> Result<(), IrError> {
    let mut module = module_new!("closed-cursor")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ty = m.i32_type();
    let f = key.globals().add_function_dyn(
        "f",
        m.function_type_no_parameters(ty)?,
        Linkage::External,
    )?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let id = entry.id();
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    for name in ["x", "y"] {
        b.int_add::<i32, _, _, _>(ty.const_zero(), ty.const_zero(), name)?;
    }
    let (first, cursor) = BlockCursor::at_start(b.into_insert_block()).step().unwrap();
    let detached = first.detach_from_parent(&mut key)?;
    let tail = IrBuilder::new_for::<Dyn>(&mut key).position_at_end_dyn(id)?;
    let other = tail.into_insert_block();
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end_dyn(id)?
        .ret(ty.const_zero())?;
    let printed = format!("{m}");
    assert!(cursor.step().is_none());
    assert!(matches!(
        detached.append_to(&mut key, &other),
        Err(IrError::Builder(
            llvmkit_ir::BuilderError::PositionAfterTerminator
        ))
    ));
    assert!(BlockCursor::at_start(other).step().is_none());
    assert_eq!(format!("{m}"), printed);
    Ok(())
}

/// llvmkit-specific. LLVM Instruction::moveAfter and insertAfter consume
/// instruction positions. A retained terminator is never an insertion point
/// for another instruction after it.
#[test]
fn placement_after_a_terminator_does_not_unlink_the_source() -> Result<(), IrError> {
    let mut module = module_new!("after-terminator")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ty = m.i32_type();
    let f = key.globals().add_function_dyn(
        "f",
        m.function_type_no_parameters(ty)?,
        Linkage::External,
    )?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    for name in ["x", "y"] {
        b.int_add::<i32, _, _, _>(ty.const_zero(), ty.const_zero(), name)?;
    }
    let (a, cursor) = BlockCursor::at_start(b.into_insert_block()).step().unwrap();
    let (b, cursor) = cursor.step().unwrap();
    let detached = b.detach_from_parent(&mut key)?;
    let (_, ret) = IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(cursor.into_block())?
        .ret(ty.const_zero())?;
    let anchor = ret.placed().expect("attached return");
    let printed = format!("{m}");
    assert!(matches!(
        a.move_after(&mut key, anchor),
        Err(IrError::Builder(
            llvmkit_ir::BuilderError::PositionAfterTerminator
        ))
    ));
    assert!(matches!(
        detached.insert_after(&mut key, anchor),
        Err(IrError::Builder(
            llvmkit_ir::BuilderError::PositionAfterTerminator
        ))
    ));
    assert_eq!(format!("{m}"), printed);
    module.verify().map(|_| ())
}

/// llvmkit-specific. A BasicBlock::splice at the end must check the
/// live destination before draining the source or transferring names.
#[test]
fn splice_rechecks_the_destination_before_draining_the_source() -> Result<(), IrError> {
    let mut module = module_new!("closed-splice")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ty = m.i32_type();
    let f = key.globals().add_function_dyn(
        "f",
        m.function_type_no_parameters(ty)?,
        Linkage::External,
    )?;
    let dest = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let source = m.resolve(f)?.append_basic_block(&mut key, "other")?;
    let source_id = source.id();
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(source)?;
    b.int_add::<i32, _, _, _>(ty.const_zero(), ty.const_zero(), "x")?;
    let (first, cursor) = BlockCursor::at_start(b.into_insert_block()).step().unwrap();
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end_dyn(dest.id())?
        .ret(ty.const_zero())?;
    let printed = format!("{m}");
    assert!(matches!(
        cursor.into_block().splice_into(&mut key, dest),
        Err(IrError::Builder(
            llvmkit_ir::BuilderError::PositionAfterTerminator
        ))
    ));
    assert_eq!(first.parent()?, source_id.as_dyn());
    assert_eq!(format!("{m}"), printed);
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end_dyn(source_id)?
        .ret(ty.const_zero())?;
    module.verify().map(|_| ())
}
