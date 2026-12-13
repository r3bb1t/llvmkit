//! Top-level globals + comdats round-trip / format tests.
//!
//! ## Upstream provenance
//!
//! Formatting tests cite `test/Bitcode/compatibility.ll` and
//! aggregate-constant tests cite `unittests/IR/ConstantsTest.cpp`.
//! Verifier negatives cite `lib/IR/Verifier.cpp`. Tests of llvmkit's
//! editor loans and module identities name the corresponding LLVM operation.

use llvmkit_ir::comdat::SelectionKind;
use llvmkit_ir::global_value::{DllStorageClass, ThreadLocalMode, Visibility};
use llvmkit_ir::{
    Align, ConstantExprFlags, ConstantExprOpcode, ConstantExprOptions, DataLayout, GepNoWrapFlags,
    IrBuilder, IrError, Linkage, MaybeAlign, Module, ModuleBrand, NoFolder, Type, UnnamedAddr,
    VerifierRule, VerifierSubject, constant_fold_constant, module_new,
};
use llvmkit_ir::{ArrayType, VectorType, lanes};

fn module_text<B: ModuleBrand, S>(m: &Module<B, S>) -> String {
    format!("{m}")
}

// ---------------------------------------------------------------------------
// Simple globals
// ---------------------------------------------------------------------------

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g1`:
/// `@g1 = global i32 0` -- a default-linkage `global` with i32 zero
/// initializer.
#[test]
fn simple_global_i32_zero() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals().add_global("g1", zero).expect("add");
    assert!(
        module_text(m).contains("@g1 = global i32 0\n"),
        "got:\n{}",
        module_text(m)
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g2`:
/// `@g2 = constant i32 0` -- a `constant` (immutable) global.
#[test]
fn simple_global_constant_i32_zero() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals().add_global_constant("g2", zero).expect("add");
    assert!(
        module_text(m).contains("@g2 = constant i32 0\n"),
        "got:\n{}",
        module_text(m)
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.external`:
/// `@g.external = external global i32` -- a declaration-only global
/// with explicit `external` keyword.
#[test]
fn external_declaration_global() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    key.globals()
        .add_external_global("g.external", i32_ty.as_type())
        .expect("add");
    assert!(
        module_text(m).contains("@g.external = external global i32\n"),
        "got:\n{}",
        module_text(m)
    );
}

// ---------------------------------------------------------------------------
// Linkage
// ---------------------------------------------------------------------------

fn linkage_text(linkage: Linkage) -> String {
    let mut module = Module::dynamic("m").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals()
        .global_builder("g", i32_ty.as_type())
        .linkage(linkage)
        .initializer(zero)
        .build()
        .expect("build");
    module_text(m)
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.private`.
#[test]
fn linkage_private() {
    assert!(
        linkage_text(Linkage::Private).contains("@g = private global i32 0\n"),
        "got:\n{}",
        linkage_text(Linkage::Private)
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.internal`.
#[test]
fn linkage_internal() {
    assert!(linkage_text(Linkage::Internal).contains("@g = internal global i32 0\n"));
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.available_externally`.
#[test]
fn linkage_available_externally() {
    assert!(
        linkage_text(Linkage::AvailableExternally)
            .contains("@g = available_externally global i32 0\n")
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.linkonce`.
#[test]
fn linkage_linkonce() {
    assert!(linkage_text(Linkage::LinkOnceAny).contains("@g = linkonce global i32 0\n"));
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.linkonce_odr`.
#[test]
fn linkage_linkonce_odr() {
    assert!(linkage_text(Linkage::LinkOnceOdr).contains("@g = linkonce_odr global i32 0\n"));
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.weak`.
#[test]
fn linkage_weak() {
    assert!(linkage_text(Linkage::WeakAny).contains("@g = weak global i32 0\n"));
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.weak_odr`.
#[test]
fn linkage_weak_odr() {
    assert!(linkage_text(Linkage::WeakOdr).contains("@g = weak_odr global i32 0\n"));
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.extern_weak`:
/// `@g.extern_weak = extern_weak global i32` -- declaration-only.
#[test]
fn linkage_extern_weak_declaration() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    key.globals()
        .global_builder("g.extern_weak", i32_ty.as_type())
        .linkage(Linkage::ExternalWeak)
        .build()
        .expect("build");
    assert!(
        module_text(m).contains("@g.extern_weak = extern_weak global i32\n"),
        "got:\n{}",
        module_text(m)
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.common`:
/// `@g.common = common global i32 0` -- common linkage requires a
/// zero initializer.
#[test]
fn linkage_common_zero_init() {
    assert!(
        linkage_text(Linkage::Common).contains("@g = common global i32 0\n"),
        "got:\n{}",
        linkage_text(Linkage::Common)
    );
}

// ---------------------------------------------------------------------------
// Visibility
// ---------------------------------------------------------------------------

fn visibility_text(vis: Visibility) -> String {
    let mut module = Module::dynamic("m").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals()
        .global_builder("g", i32_ty.as_type())
        .visibility(vis)
        .initializer(zero)
        .build()
        .expect("build");
    module_text(m)
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.hidden`.
#[test]
fn visibility_hidden() {
    assert!(
        visibility_text(Visibility::Hidden).contains("@g = hidden global i32 0\n"),
        "got:\n{}",
        visibility_text(Visibility::Hidden)
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.protected`.
#[test]
fn visibility_protected() {
    assert!(visibility_text(Visibility::Protected).contains("@g = protected global i32 0\n"));
}

// ---------------------------------------------------------------------------
// DLL storage class
// ---------------------------------------------------------------------------

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.dllexport`.
#[test]
fn dll_export() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals()
        .global_builder("g.dllexport", i32_ty.as_type())
        .dll_storage_class(DllStorageClass::DllExport)
        .initializer(zero)
        .build()
        .expect("build");
    assert!(
        module_text(m).contains("@g.dllexport = dllexport global i32 0\n"),
        "got:\n{}",
        module_text(m)
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.dllimport`:
/// `@g.dllimport = external dllimport global i32`.
#[test]
fn dll_import_declaration() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    key.globals()
        .global_builder("g.dllimport", i32_ty.as_type())
        .dll_storage_class(DllStorageClass::DllImport)
        .build()
        .expect("build");
    assert!(
        module_text(m).contains("@g.dllimport = external dllimport global i32\n"),
        "got:\n{}",
        module_text(m)
    );
}

// ---------------------------------------------------------------------------
// Thread-local
// ---------------------------------------------------------------------------

fn tls_text(mode: ThreadLocalMode) -> String {
    let mut module = Module::dynamic("m").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals()
        .global_builder("g", i32_ty.as_type())
        .thread_local_mode(mode)
        .initializer(zero)
        .build()
        .expect("build");
    module_text(m)
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.generaldynamic`:
/// `@g.generaldynamic = thread_local global i32 0`.
#[test]
fn tls_general_dynamic() {
    assert!(tls_text(ThreadLocalMode::GeneralDynamic).contains("@g = thread_local global i32 0\n"));
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.localdynamic`:
/// `@g.localdynamic = thread_local(localdynamic) global i32 0`.
#[test]
fn tls_local_dynamic() {
    assert!(
        tls_text(ThreadLocalMode::LocalDynamic)
            .contains("@g = thread_local(localdynamic) global i32 0\n")
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.initialexec`:
/// `@g.initialexec = thread_local(initialexec) global i32 0`.
#[test]
fn tls_initial_exec() {
    assert!(
        tls_text(ThreadLocalMode::InitialExec)
            .contains("@g = thread_local(initialexec) global i32 0\n")
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.localexec`:
/// `@g.localexec = thread_local(localexec) global i32 0`.
#[test]
fn tls_local_exec() {
    assert!(
        tls_text(ThreadLocalMode::LocalExec)
            .contains("@g = thread_local(localexec) global i32 0\n")
    );
}

// ---------------------------------------------------------------------------
// unnamed_addr
// ---------------------------------------------------------------------------

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.unnamed_addr`:
/// `@g.unnamed_addr = unnamed_addr global i32 0`.
#[test]
fn unnamed_addr_global() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals()
        .global_builder("g.unnamed_addr", i32_ty.as_type())
        .unnamed_addr(UnnamedAddr::Global)
        .initializer(zero)
        .build()
        .expect("build");
    assert!(
        module_text(m).contains("@g.unnamed_addr = unnamed_addr global i32 0\n"),
        "got:\n{}",
        module_text(m)
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.local_unnamed_addr`:
/// `@g.local_unnamed_addr = local_unnamed_addr global i32 0`.
#[test]
fn unnamed_addr_local() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals()
        .global_builder("g.local_unnamed_addr", i32_ty.as_type())
        .unnamed_addr(UnnamedAddr::Local)
        .initializer(zero)
        .build()
        .expect("build");
    assert!(
        module_text(m).contains("@g.local_unnamed_addr = local_unnamed_addr global i32 0\n"),
        "got:\n{}",
        module_text(m)
    );
}

// ---------------------------------------------------------------------------
// Address space
// ---------------------------------------------------------------------------

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.addrspace`:
/// `@g.addrspace = addrspace(1) global i32 0`.
#[test]
fn address_space_one() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals()
        .global_builder("g.addrspace", i32_ty.as_type())
        .address_space(llvmkit_ir::address_space::<1>())
        .initializer(zero)
        .build()
        .expect("build");
    assert!(
        module_text(m).contains("@g.addrspace = addrspace(1) global i32 0\n"),
        "got:\n{}",
        module_text(m)
    );
}

// ---------------------------------------------------------------------------
// externally_initialized
// ---------------------------------------------------------------------------

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.externally_initialized`:
/// `@g.externally_initialized = external externally_initialized global i32`.
#[test]
fn externally_initialized_declaration() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    key.globals()
        .global_builder("g.externally_initialized", i32_ty.as_type())
        .externally_initialized()
        .build()
        .expect("build");
    assert!(
        module_text(m)
            .contains("@g.externally_initialized = external externally_initialized global i32\n"),
        "got:\n{}",
        module_text(m)
    );
}

// ---------------------------------------------------------------------------
// section + partition + align
// ---------------------------------------------------------------------------

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.section`:
/// `@g.section = global i32 0, section "_DATA"`.
#[test]
fn section_attribute() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals()
        .global_builder("g.section", i32_ty.as_type())
        .section("_DATA")
        .initializer(zero)
        .build()
        .expect("build");
    assert!(
        module_text(m).contains("@g.section = global i32 0, section \"_DATA\"\n"),
        "got:\n{}",
        module_text(m)
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.partition`:
/// `@g.partition = global i32 0, partition "part"`.
#[test]
fn partition_attribute() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals()
        .global_builder("g.partition", i32_ty.as_type())
        .partition("part")
        .initializer(zero)
        .build()
        .expect("build");
    assert!(
        module_text(m).contains("@g.partition = global i32 0, partition \"part\"\n"),
        "got:\n{}",
        module_text(m)
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.align`:
/// `@g.align = global i32 0, align 4`.
#[test]
fn align_attribute() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals()
        .global_builder("g.align", i32_ty.as_type())
        .align(MaybeAlign::from(Align::new(4).expect("align")))
        .initializer(zero)
        .build()
        .expect("build");
    assert!(
        module_text(m).contains("@g.align = global i32 0, align 4\n"),
        "got:\n{}",
        module_text(m)
    );
}

// ---------------------------------------------------------------------------
// Comdat
// ---------------------------------------------------------------------------

/// Mirrors `test/Bitcode/compatibility.ll`'s `$comdat.any = comdat any` and
/// its `@comdat.any = global i32 0, comdat`.
///
/// The attachment is not decoration: `AssemblyWriter`'s constructor fills its
/// `Comdats` `SetVector` from `TheModule->global_objects()`, so a comdat that
/// no global object references never reaches `printModule`'s loop. This test
/// used to create the comdat alone — a shape upstream's `llvm-as | llvm-dis`
/// prints nothing for.
#[test]
fn comdat_any_emission() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let c = key
        .globals()
        .get_or_insert_comdat("comdat.any")
        .expect("comdat");
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals()
        .global_builder("comdat.any", i32_ty.as_type())
        .initializer(zero)
        .comdat(c)
        .build()
        .expect("build");
    assert!(
        module_text(m).contains("$comdat.any = comdat any\n"),
        "got:\n{}",
        module_text(m)
    );
}

/// `maybePrintComdat` (`lib/IR/AsmWriter.cpp`) returns after a bare
/// `comdat` when `GO.getName() == C->getName()`, and an unnamed object's
/// `getName()` is `""`: an unnamed global or function in a comdat named `""`
/// prints a bare `comdat`. llvmkit-specific, derived from that routine: the
/// unnamed objects upstream's tests print in a comdat (`@0` in
/// `test/DebugInfo/COFF/vftables.ll`, for one) are in comdats with other
/// names, `test/Assembler/unnamed-comdat.ll` is a parse rejection, and
/// `rg -n -a '\$"" = comdat|comdat\(\$""\)' llvm/test` finds no `""` comdat at
/// the vendored tag `llvmorg-22.1.4`. Positive controls: a named global in its
/// own-named comdat prints bare, and one in another comdat prints
/// `comdat($other)`.
#[test]
fn an_unnamed_object_in_an_empty_named_comdat_prints_a_bare_comdat() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let empty = key.globals().get_or_insert_comdat("").expect("comdat");
    let own = key.globals().get_or_insert_comdat("own").expect("comdat");
    let other = key.globals().get_or_insert_comdat("other").expect("comdat");
    let i32_ty = m.i32_type();
    for (name, comdat) in [("", empty), ("own", own), ("elsewhere", other)] {
        key.globals()
            .global_builder(name, i32_ty.as_type())
            .initializer(i32_ty.const_int(0i32))
            .comdat(comdat)
            .build()
            .expect("build");
    }
    let f = key
        .globals()
        .add_function_dyn(
            "",
            m.function_type_no_parameters(m.void_type())
                .expect("valid function type"),
            Linkage::External,
        )
        .expect("unnamed function");
    key.globals()
        .edit_function(f)
        .expect("live function")
        .set_comdat(empty)
        .expect("attach the comdat");

    let text = module_text(m);
    assert!(text.contains("@0 = global i32 0, comdat\n"), "got:\n{text}");
    assert!(text.contains("declare void @1() comdat\n"), "got:\n{text}");
    assert!(
        text.contains("@own = global i32 0, comdat\n"),
        "got:\n{text}"
    );
    assert!(
        text.contains("@elsewhere = global i32 0, comdat($other)\n"),
        "got:\n{text}"
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s five `$comdat.* = comdat <kind>`
/// directives together with the five `@comdat.* = global i32 0, comdat`
/// globals that reference them — for the reason
/// [`comdat_any_emission`] gives.
#[test]
fn comdat_all_selection_kinds() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    for (name, kind) in [
        ("comdat.any", SelectionKind::Any),
        ("comdat.exactmatch", SelectionKind::ExactMatch),
        ("comdat.largest", SelectionKind::Largest),
        ("comdat.noduplicates", SelectionKind::NoDeduplicate),
        ("comdat.samesize", SelectionKind::SameSize),
    ] {
        let c = key.globals().define_comdat(name, kind).expect("comdat");
        let zero = i32_ty.const_int(0i32);
        key.globals()
            .global_builder(name, i32_ty.as_type())
            .initializer(zero)
            .comdat(c)
            .build()
            .expect("build");
    }
    let text = module_text(m);
    assert!(text.contains("$comdat.any = comdat any\n"), "got:\n{text}");
    assert!(
        text.contains("$comdat.exactmatch = comdat exactmatch\n"),
        "got:\n{text}"
    );
    assert!(
        text.contains("$comdat.largest = comdat largest\n"),
        "got:\n{text}"
    );
    assert!(
        text.contains("$comdat.noduplicates = comdat nodeduplicate\n"),
        "got:\n{text}"
    );
    assert!(
        text.contains("$comdat.samesize = comdat samesize\n"),
        "got:\n{text}"
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@comdat.any`:
/// `@comdat.any = global i32 0, comdat` -- comdat name implicit
/// (matches the global's name).
#[test]
fn comdat_attached_implicit_name() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    let c = key
        .globals()
        .get_or_insert_comdat("comdat.any")
        .expect("comdat");
    key.globals()
        .global_builder("comdat.any", i32_ty.as_type())
        .initializer(zero)
        .comdat(c)
        .build()
        .expect("build");
    assert!(
        module_text(m).contains("@comdat.any = global i32 0, comdat\n"),
        "got:\n{}",
        module_text(m)
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.comdat1`:
/// `@g.comdat1 = global i32 0, section "SharedSection", comdat($comdat1)`
/// -- comdat name explicit (differs from the global's name).
#[test]
fn comdat_attached_explicit_name_with_section() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    let c = key
        .globals()
        .get_or_insert_comdat("comdat1")
        .expect("comdat");
    key.globals()
        .global_builder("g.comdat1", i32_ty.as_type())
        .initializer(zero)
        .section("SharedSection")
        .comdat(c)
        .build()
        .expect("build");
    assert!(
        module_text(m)
            .contains("@g.comdat1 = global i32 0, section \"SharedSection\", comdat($comdat1)\n"),
        "got:\n{}",
        module_text(m)
    );
}

// ---------------------------------------------------------------------------
// Aggregate constants in initializers (mirrors compatibility.ll's `;; Constants`
// section, `@const.true` through `@constant.vector.f64`)
// ---------------------------------------------------------------------------

/// Mirrors `unittests/IR/ConstantsTest.cpp::TEST(ConstantsTest, AsInstructionsTest)`
/// (struct-constant construction) and
/// `test/Bitcode/compatibility.ll`'s `@const.struct`:
/// `@const.struct = constant %const.struct.type { i32 -1, i8 undef, i64 poison }`.
#[test]
fn const_struct_initializer() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let i8_ty = m.i8_type();
    let i64_ty = m.i64_type();
    let st = m
        .struct_type([i32_ty.as_type(), i8_ty.as_type(), i64_ty.as_type()])
        .expect("valid struct elements");
    let neg_one = i32_ty.const_int(-1i32);
    let undef_i8 = i8_ty.as_type().undef();
    let poison_i64 = i64_ty.as_type().poison();
    let s = st
        .const_struct::<llvmkit_ir::Constant<'_, _>, _>(
            key.constants(),
            [neg_one.as_constant(), undef_i8.into(), poison_i64.into()],
        )
        .expect("struct");
    key.globals().add_global_constant("c", s).expect("add");
    let text = module_text(m);
    assert!(
        text.contains("@c = constant { i32, i8, i64 } { i32 -1, i8 undef, i64 poison }\n"),
        "got:\n{text}"
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@constant.array.i16` /
/// `@constant.array.i32` / `@constant.array.i64`: `[3 x i16]` /
/// `[3 x i32]` / `[3 x i64]` -- non-i8 array elements print element-wise.
#[test]
fn const_array_i32_initializer() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let arr = ArrayType::of(i32_ty, 3);
    let zero = i32_ty.const_int(0i32);
    let one = i32_ty.const_int(1i32);
    let a = arr
        .const_array::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
            key.constants(),
            [zero, one, zero],
        )
        .expect("array");
    key.globals()
        .add_global_constant("constant.array.i32", a)
        .expect("add");
    let text = module_text(m);
    assert!(
        text.contains("@constant.array.i32 = constant [3 x i32] [i32 0, i32 1, i32 0]\n"),
        "got:\n{text}"
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@constant.array.i8`:
/// `[3 x i8] c"\00\01\00"` -- i8 arrays print as c-strings via
/// `ConstantDataArray::isString` in `lib/IR/AsmWriter.cpp`.
#[test]
fn const_array_i8_prints_as_cstring() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let arr = ArrayType::of(i8_ty, 3);
    let zero = i8_ty.const_int(0i8);
    let one = i8_ty.const_int(1i8);
    let a = arr
        .const_array::<llvmkit_ir::ConstantIntValue<'_, i8, _>, _>(
            key.constants(),
            [zero, one, zero],
        )
        .expect("array");
    key.globals()
        .add_global_constant("constant.array.i8", a)
        .expect("add");
    let text = module_text(m);
    assert!(
        text.contains("@constant.array.i8 = constant [3 x i8] c\"\\00\\01\\00\"\n"),
        "got:\n{text}"
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@g.appending`:
/// `@g.appending = appending global [4 x i8] c"test"` -- appending
/// linkage with an i8-array initializer using the c-string form.
#[test]
fn appending_global_cstring() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let arr = ArrayType::of(i8_ty, 4);
    let bytes: [llvmkit_ir::ConstantIntValue<'_, i8, _>; 4] = [
        i8_ty.const_int(b't' as i8),
        i8_ty.const_int(b'e' as i8),
        i8_ty.const_int(b's' as i8),
        i8_ty.const_int(b't' as i8),
    ];
    let a = arr
        .const_array::<llvmkit_ir::ConstantIntValue<'_, i8, _>, _>(key.constants(), bytes)
        .expect("array");
    key.globals()
        .global_builder("g.appending", arr.as_type())
        .linkage(Linkage::Appending)
        .initializer(a)
        .build()
        .expect("build");
    let text = module_text(m);
    assert!(
        text.contains("@g.appending = appending global [4 x i8] c\"test\"\n"),
        "got:\n{text}"
    );
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@constant.vector.i32`: `<3 x i32>`
/// vector constant prints with angle-bracket syntax.
#[test]
fn const_vector_initializer() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let vec_ty = VectorType::of(i32_ty, lanes::<3>());
    let zero = i32_ty.const_int(0i32);
    let one = i32_ty.const_int(1i32);
    let v = vec_ty
        .const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
            key.constants(),
            [zero, one, zero],
        )
        .expect("vector");
    key.globals()
        .add_global_constant("constant.vector.i32", v)
        .expect("add");
    let text = module_text(m);
    assert!(
        text.contains("@constant.vector.i32 = constant <3 x i32> <i32 0, i32 1, i32 0>\n"),
        "got:\n{text}"
    );
}

/// Function values are pointer-typed constants when used as global initializers.
/// Mirrors `GlobalValue::getType` returning `PointerType`, while function
/// signature lives separately as `getValueType`.
#[test]
fn function_pointer_global_initializer_verifies() -> Result<(), IrError> {
    let mut module = module_new!("fnptr_init")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let callee_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let callee = key
        .globals()
        .add_function_dyn("callee", callee_ty, Linkage::External)?;
    let init = m.resolve(callee)?.as_global_constant_ptr();
    key.globals().add_global_constant("slot", init)?;
    m.verify_borrowed()?;
    let text = format!("{m}");
    assert!(
        text.contains("@slot = constant ptr @callee"),
        "output:\n{text}"
    );
    Ok(())
}

/// Function-address GEP constants keep a pointer-typed base operand when used
/// inside aggregates.
/// Mirrors `GlobalValue::getType` and `ConstantExpr::getGetElementPtr`.
#[test]
fn function_pointer_aggregate_initializer_prints_ptr_base() -> Result<(), IrError> {
    let mut module = module_new!("fnptr_agg")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let callee_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let callee = key
        .globals()
        .add_function_dyn("callee", callee_ty, Linkage::External)?;
    let arr_ty = ArrayType::of(ptr_ty, 1);
    let elem = key
        .globals()
        .as_aggregate_ptr(callee, llvmkit_ir::AddressSpace::DEFAULT)?;
    let init = arr_ty.const_array(key.constants(), [elem])?;
    key.globals().add_global_constant("table", init)?;
    let text = format!("{m}");
    assert!(
        text.contains(
            "@table = constant [1 x ptr] [ptr getelementptr inbounds (i8, ptr @callee, i64 0)]"
        ),
        "output:\n{text}"
    );
    Ok(())
}

/// Global variables are pointer-typed constants when used as initializers.
/// Mirrors `GlobalValue::getType` for globals.
#[test]
fn global_pointer_global_initializer_verifies() -> Result<(), IrError> {
    let mut module = module_new!("gptr_init")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let zero = i8_ty.const_int(0i8);
    let target = key.globals().add_global_constant("target", zero)?;
    let init = m.resolve(target)?.as_global_constant_ptr();
    key.globals().add_global_constant("slot", init)?;
    m.verify_borrowed()?;
    let text = format!("{m}");
    assert!(
        text.contains("@slot = constant ptr @target"),
        "output:\n{text}"
    );
    Ok(())
}

/// `ptr_offset` preserves the global's pointer address space in the printed
/// ConstantExpr operand and result type.
/// Mirrors `ConstantExpr::getGetElementPtr` deriving result type from pointer operand.
#[test]
fn ptr_offset_preserves_global_address_space() -> Result<(), IrError> {
    let mut module = module_new!("gptr_addrspace")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let zero = i8_ty.const_int(0i8);
    let target = key
        .globals()
        .global_builder("target", i8_ty.as_type())
        .address_space(llvmkit_ir::address_space::<1>())
        .initializer(zero)
        .build()?;
    let init = key.globals().ptr_offset(target, 4)?;
    key.globals().add_global_constant("slot", init)?;
    m.verify_borrowed()?;
    let text = format!("{m}");
    assert!(
        text.contains("@slot = constant ptr addrspace(1) getelementptr inbounds (i8, ptr addrspace(1) @target, i64 4)"),
        "output:\n{text}"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Symbol-difference ConstantExpr (the link-time `sub(ptrtoint, ptrtoint)` form)
// ---------------------------------------------------------------------------

/// Mirrors `test/Bitcode/compatibility.ll` constant-expression coverage for
/// `sub (i64 ptrtoint (ptr @a to i64), i64 ptrtoint (ptr @b to i64))`: the
/// two-symbol difference materialised by `GlobalVariable::delta_from`, used as
/// a global initializer so the linker computes the delta. Asserts the exact
/// const-expr serialization.
#[test]
fn symbol_delta_constexpr_initializer() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let zero8 = i8_ty.const_int(0i8);
    // Two real defined symbols: a "real" target and an "anchor".
    let real = key
        .globals()
        .add_global_constant("real", zero8)
        .expect("real");
    let anchor = key
        .globals()
        .add_global_constant("anchor", zero8)
        .expect("anchor");
    // @delta = constant i64 sub(ptrtoint(@real), ptrtoint(@anchor)).
    let delta = key.globals().try_delta_from(real, anchor).expect("delta");
    key.globals()
        .add_global_constant("delta", delta)
        .expect("delta");
    let text = module_text(m);
    assert!(
        text.contains(
            "@delta = constant i64 sub (i64 ptrtoint (ptr @real to i64), \
             i64 ptrtoint (ptr @anchor to i64))\n"
        ),
        "got:\n{text}"
    );
}

/// `GlobalVariable::delta_from_plus` materialises the symbol difference with a
/// constant addend, `add (i64 sub (i64 ptrtoint(@real), i64 ptrtoint(@anchor)),
/// i64 K)` — the encrypted-delta form. Asserts the exact const-expr.
#[test]
fn symbol_delta_plus_constexpr_initializer() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let zero8 = i8_ty.const_int(0i8);
    let real = key
        .globals()
        .add_global_constant("real", zero8)
        .expect("real");
    let anchor = key
        .globals()
        .add_global_constant("anchor", zero8)
        .expect("anchor");
    // @enc = constant i64 (sub(ptrtoint(@real), ptrtoint(@anchor)) + 12345).
    let enc = key
        .globals()
        .try_delta_from_plus(real, anchor, 12345)
        .expect("delta plus");
    key.globals().add_global_constant("enc", enc).expect("enc");
    let text = module_text(m);
    assert!(
        text.contains(
            "@enc = constant i64 add (i64 sub (i64 ptrtoint (ptr @real to i64), \
             i64 ptrtoint (ptr @anchor to i64)), i64 12345)\n"
        ),
        "got:\n{text}"
    );

    // A negative addend prints with a leading minus.
    let enc2 = key
        .globals()
        .try_delta_from_plus(real, anchor, -7)
        .expect("delta plus");
    key.globals()
        .add_global_constant("enc2", enc2)
        .expect("enc2");
    let text2 = module_text(m);
    assert!(text2.contains(", i64 -7)\n"), "got:\n{text2}");
}

// ---------------------------------------------------------------------------
// Verifier negatives
// ---------------------------------------------------------------------------

/// Mirrors `Verifier::visitGlobalVariable` -- the
/// "Global variable initializer type does not match global variable
/// type!" check. `add_global` now derives the global's type from its
/// initializer, so a creation-time mismatch is unrepresentable; the
/// surviving construction-time check lives on
/// [`GlobalEditor::set_initializer`], which a *replacement* initializer
/// must still match against the global's frozen type. This test exercises
/// that path.
#[test]
fn set_initializer_type_mismatch_rejected() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    // A global frozen at `i32`...
    let g = key
        .globals()
        .add_global_uninitialized("g", i32_ty)
        .expect("declare i32 global");
    // ...rejects an `i64` replacement initializer.
    let zero64 = i64_ty.const_int(0i64);
    let err = key
        .globals()
        .edit_global(g)
        .expect("global")
        .set_initializer(zero64)
        .expect_err("expected mismatch");
    // Both sides are integers, so this assertion used to hold against "type
    // mismatch: expected integer, got integer" — and would have held just as
    // well had the check compared the global against itself.
    assert_eq!(
        err,
        IrError::TypeIdentityMismatch {
            expected: i32_ty.as_type().rendered(),
            got: i64_ty.as_type().rendered(),
        },
        "got: {err:?}"
    );
}

/// Mirrors `Verifier::visitGlobalVariable` -- the `hasCommonLinkage`
/// arm: a common-linkage global with a non-zero initializer is
/// invalid.
#[test]
fn common_linkage_nonzero_initializer_rejected() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let one = i32_ty.const_int(1i32);
    key.globals()
        .global_builder("c", i32_ty.as_type())
        .linkage(Linkage::Common)
        .initializer(one)
        .build()
        .expect("build accepts at construction time");
    let err = m.verify_borrowed().expect_err("verifier rejects");
    assert!(
        matches!(
            err,
            IrError::VerifierFailure {
                rule: VerifierRule::CommonLinkageInvariantViolated,
                ..
            }
        ),
        "got: {err:?}"
    );
}

/// Mirrors `Verifier::visitGlobalVariable` -- the `hasCommonLinkage`
/// arm: a common-linkage `constant` is invalid.
#[test]
fn common_linkage_constant_rejected() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals()
        .global_builder("c", i32_ty.as_type())
        .linkage(Linkage::Common)
        .constant()
        .initializer(zero)
        .build()
        .expect("build");
    let err = m.verify_borrowed().expect_err("verifier rejects");
    assert!(
        matches!(
            err,
            IrError::VerifierFailure {
                rule: VerifierRule::CommonLinkageInvariantViolated,
                ..
            }
        ),
        "got: {err:?}"
    );
}

/// Mirrors `Verifier::visitGlobalVariable` -- the `hasCommonLinkage`
/// arm's `GV.getInitializer()->isNullValue()`, which is true of a
/// `ConstantTargetNone` (`Constant::isNullValue`'s last arm), so a
/// common-linkage global initialised with `target none` verifies.
/// Regression: the verifier's isNullValue copy had no `target none` arm and
/// rejected it. llvmkit-specific (D11).
#[test]
fn common_linkage_target_none_initializer_accepted() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let target = m
        .target_ext_type("spirv.foo", Vec::<Type<'_, _>>::new(), Vec::<u32>::new())
        .expect("valid target type")
        .as_type();
    let none = m.target_ext_none(target).expect("target none");
    key.globals()
        .global_builder("c", target)
        .linkage(Linkage::Common)
        .initializer(none)
        .build()
        .expect("build");
    m.verify_borrowed().expect("verifier accepts");
}

/// Mirrors `Verifier::visitGlobalVariable` -- the
/// "Globals cannot contain scalable types" check.
#[test]
fn scalable_vector_global_rejected() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let scalable = VectorType::scalable_of(i32_ty, lanes::<4>());
    key.globals()
        .global_builder("s", scalable.as_type())
        .build()
        .expect("build");
    let err = m.verify_borrowed().expect_err("verifier rejects");
    assert!(
        matches!(
            err,
            IrError::VerifierFailure {
                rule: VerifierRule::GlobalScalableType,
                ..
            }
        ),
        "got: {err:?}"
    );
}

// ---------------------------------------------------------------------------
// Module-level lookup / iteration
// ---------------------------------------------------------------------------

/// Mirrors `unittests/IR/ModuleTest.cpp::TEST(ModuleTest, GlobalList)`
/// (the `M->getNamedValue("GV")` round-trip and the
/// `M->global_size()` increment-after-insert pattern). Our equivalent
/// API is `Module::global(name)`.
#[test]
fn module_named_global_lookup_round_trip() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    let g = key.globals().add_global("foo", zero).expect("add");
    // The lookup returns the *same id* the declaration handed back — that is
    // the whole point of the `add_* -> Id` / `get_* -> Option<Id>` symmetry.
    let looked_up = m.global("foo").expect("found");
    assert_eq!(g, looked_up);
    assert_eq!(
        m.resolve(g).expect("live ID"),
        m.resolve(looked_up).expect("live ID")
    );
    assert!(m.global("missing").is_none());
}

/// Mirrors `unittests/IR/ModuleTest.cpp::TEST(ModuleTest, GlobalList)`
/// (the `Range.begin()` / `std::next(Range.begin())` walk that
/// asserts globals iterate in declaration order).
#[test]
fn module_iter_globals_preserves_order() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    key.globals().add_global("a", zero).expect("a");
    key.globals().add_global("b", zero).expect("b");
    key.globals().add_global("c", zero).expect("c");
    let names: Vec<String> = m
        .globals()
        .expect("coherent globals")
        .map(|g| g.name().unwrap_or_default())
        .collect();
    assert_eq!(names, vec!["a", "b", "c"]);
}

/// Mirrors `unittests/IR/ConstantsTest.cpp::TEST(ConstantsTest, ComdatUserTracking)`
/// -- the second `M.getOrInsertComdat("comdat")` call returns the
/// same `Comdat *` (the test then attaches it to a global without
/// observing duplicates).
#[test]
fn comdat_get_or_insert_is_idempotent() {
    let mut m = module_new!("m").expect("fresh module");
    let mut key = m.layout_token();
    let a = key.globals().get_or_insert_comdat("c1").expect("comdat");
    let b = key.globals().get_or_insert_comdat("c1").expect("comdat");
    // Identity is `(module, ComdatId)` and is compared through the handle's
    // own `PartialEq`. The raw index has no public accessor: it carries no
    // module tag and no brand, so publishing it would hand out a token weaker
    // than the handle and no public API accepts one.
    assert_eq!(a, b);
    let c = key.globals().get_or_insert_comdat("c2").expect("comdat");
    assert_ne!(a, c);
}

/// `llvmkit-specific`: ports the explicit Rust API split for global
/// alias/ifunc partition clearing. Closest upstream references are
/// `IR/GlobalAlias.h::GlobalAlias` and `IR/GlobalIFunc.h::GlobalIFunc`
/// partition accessors.
#[test]
fn alias_ifunc_partition_clear_apis() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_int(0i32);
    let target = key.globals().add_global("target", zero).expect("target");
    let alias = key
        .globals()
        .alias_builder(
            "alias",
            i32_ty.as_type(),
            m.resolve(target).expect("live ID"),
        )
        .partition("part")
        .build()
        .expect("alias");
    assert_eq!(
        m.resolve(alias).expect("live ID").partition().as_deref(),
        Some("part")
    );
    key.globals()
        .edit_alias(alias)
        .expect("alias")
        .clear_partition()
        .expect("clear");
    assert!(m.resolve(alias).expect("live ID").partition().is_none());

    let resolver = key
        .globals()
        .add_global("resolver", zero)
        .expect("resolver");
    let ifunc = key
        .globals()
        .ifunc_builder(
            "ifunc",
            i32_ty.as_type(),
            m.resolve(resolver).expect("live ID"),
        )
        .partition("part")
        .build()
        .expect("ifunc");
    assert_eq!(
        m.resolve(ifunc).expect("live ID").partition().as_deref(),
        Some("part")
    );
    key.globals()
        .edit_ifunc(ifunc)
        .expect("ifunc")
        .clear_partition()
        .expect("clear");
    assert!(m.resolve(ifunc).expect("live ID").partition().is_none());
}

/// `alias_builder(..).build()` refuses `extern_weak` and installs nothing. The
/// builder checks `GlobalAlias::isValidLinkage` (`IR/GlobalAlias.h`), whose
/// `isWeakLinkage` is `weak` / `weak_odr` only; llvmkit's
/// `global_alias::is_valid_alias_linkage` used to list `extern_weak`. Positive
/// controls: `weak_odr`, which `isWeakLinkage` takes, and
/// `available_externally`, the clause the alias predicate has over the ifunc
/// one, both build.
///
/// llvmkit-specific: upstream's `GlobalAlias::create` (`lib/IR/Globals.cpp`)
/// takes any linkage and leaves the check to `Verifier::visitGlobalAlias`,
/// which llvmkit does not port (`docs/divergences.md`, entry 141); the
/// builder's refusal is that check moved to construction.
#[test]
fn alias_builder_refuses_an_extern_weak_linkage() {
    let mut module = module_new!("m").expect("fresh module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let target = key
        .globals()
        .add_global("target", i32_ty.const_int(0i32))
        .expect("target");
    let error = key
        .globals()
        .alias_builder(
            "alias",
            i32_ty.as_type(),
            m.resolve(target).expect("live ID"),
        )
        .linkage(Linkage::ExternalWeak)
        .build()
        .expect_err("extern_weak is no valid alias linkage");
    assert!(
        matches!(
            error,
            IrError::InvalidOperation {
                message: "invalid linkage type for alias"
            }
        ),
        "got {error:?}"
    );
    assert!(
        m.alias("alias").is_none(),
        "a refused build must not install"
    );

    for (name, linkage) in [
        ("weak_odr_alias", Linkage::WeakOdr),
        ("available_externally_alias", Linkage::AvailableExternally),
    ] {
        let alias = key
            .globals()
            .alias_builder(name, i32_ty.as_type(), m.resolve(target).expect("live ID"))
            .linkage(linkage)
            .build()
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        assert_eq!(
            m.resolve(alias).expect("live ID").linkage(),
            linkage,
            "{name}"
        );
    }
}

/// `Value::stripPointerCastsAndAliases`'s `getelementptr` arm on llvmkit's
/// compact `getelementptr inbounds (i8, ptr @f, i64 N)` constant, both exits,
/// reached from `Verifier::visitGlobalIFunc`'s `GI.getResolverFunction()`. A
/// zero offset — `Globals::as_aggregate_ptr`, which interns the compact
/// form without folding it — is stepped through to the resolver function, so
/// the ifunc verifies; a non-zero offset — `constant_fold_constant`
/// canonicalising `getelementptr inbounds (i8, ptr @resolver, i64 4)` to the
/// compact form, a node other than the constant expression it folded — stops
/// the walk at the GEP, which is no `Function` ("IFunc must have a Function
/// resolver").
///
/// llvmkit-specific: upstream has no compact GEP constant, and a zero-index
/// GEP that is not `inrange` never reaches this walk there —
/// `ConstantFoldGetElementPtr`'s `IsNoOp` folds it to its base. The walk used
/// to stop at the compact form whatever its offset, because the port of
/// `Operator::getOpcode` answered no opcode for it. The `inrange`
/// constant-expression form is locked by
/// `parser_module_level.rs::an_ifunc_resolver_is_stripped_through_a_zero_index_getelementptr`.
#[test]
fn an_ifunc_resolver_is_stripped_through_a_compact_zero_offset_getelementptr() -> Result<(), IrError>
{
    let mut module = module_new!("m")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let resolver = key.globals().add_function_dyn(
        "resolver",
        m.function_type_no_parameters(ptr_ty)?,
        Linkage::Internal,
    )?;
    let entry = m.resolve(resolver)?.append_basic_block(&mut key, "entry")?;
    IrBuilder::with_folder(&mut key, NoFolder)
        .position_at_end(entry)?
        .ret(ptr_ty.const_null())?;
    let ifunc_ty = m.function_type_no_parameters(m.void_type())?;

    let pointer = key
        .globals()
        .as_aggregate_ptr(resolver, llvmkit_ir::AddressSpace::DEFAULT)?;
    key.globals()
        .ifunc_builder("zero", ifunc_ty, pointer)
        .build()?;
    // `AssemblyWriter::printIFunc` writes a `ConstantExpr` resolver without
    // its type: `writeOperand(Resolver, !isa<ConstantExpr>(Resolver))`.
    let text = module_text(m);
    assert!(
        text.contains("@zero = ifunc void (), getelementptr inbounds (i8, ptr @resolver, i64 0)"),
        "the zero-offset GEP must survive to the verifier, got:\n{text}"
    );
    m.verify_borrowed()?;

    let dl = DataLayout::parse("e-p:64:64:64")?;
    let gep = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [
            m.resolve(resolver)?.as_global_constant_ptr().as_erased(),
            m.i64_type().const_int(4_i64).as_constant().as_erased(),
        ],
        [],
        [],
        ConstantExprOptions::new()
            .source_ty(m.i8_type().as_type())
            .flags(ConstantExprFlags::gep(GepNoWrapFlags::IN_BOUNDS)),
    )?;
    let compact = constant_fold_constant(&mut key, gep, &dl, None)?;
    assert_ne!(compact, gep, "the fold must hand back the compact node");
    key.globals()
        .ifunc_builder("non_zero", ifunc_ty, compact)
        .build()?;
    let text = module_text(m);
    assert!(
        text.contains(
            "@non_zero = ifunc void (), getelementptr inbounds (i8, ptr @resolver, i64 4)"
        ),
        "got:\n{text}"
    );
    let error = m
        .verify_borrowed()
        .expect_err("a non-zero offset stops the walk at the GEP");
    let IrError::VerifierFailure {
        message, subject, ..
    } = error
    else {
        panic!("expected a verifier failure, got {error:?}");
    };
    assert_eq!(message, "IFunc must have a Function resolver");
    assert_eq!(
        subject,
        VerifierSubject::GlobalIfunc {
            name: "non_zero".to_owned()
        }
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// A constant handle from another module
// ---------------------------------------------------------------------------
//
// Two `Module::dynamic` modules share the `DynBrand` brand, so a constant handle
// from one type-checks as an argument to the other's alias and ifunc APIs.
// Those APIs keep only the handle's arena slot, which names a different value —
// or nothing — in the other module. Each must refuse with
// `IrError::ForeignValueId` before it reads its own arena at that slot.
//
// llvmkit-specific, no upstream counterpart: upstream's `GlobalAlias::create`,
// `GlobalIFunc::create`, `GlobalAlias::setAliasee` and `GlobalIFunc::setResolver`
// take a `Constant *`, whose identity is its address, so there is no slot to
// mistake for another module's.

/// `alias_builder(..).build()` refuses an aliasee from another module, even
/// where that module's slot names a value here. `b` holds a run of `i32`
/// constants so the foreign slot is in range and names one of them.
#[test]
fn alias_builder_rejects_an_aliasee_from_another_module() {
    let mut a_owner = Module::dynamic("alias-a").expect("create test module");
    let mut a_key = a_owner.layout_token();
    let a = a_key.module();
    let mut b_owner = Module::dynamic("alias-b").expect("create test module");
    let mut b_key = b_owner.layout_token();
    let b = b_key.module();
    let target = a_key
        .globals()
        .add_global("target", a.i32_type().const_int(0i32))
        .expect("target");
    let b_i32 = b.i32_type();
    for value in 1i32..9 {
        let _ = b_i32.const_int(value);
    }
    let error = b_key
        .globals()
        .alias_builder(
            "alias",
            b_i32.as_type(),
            a.resolve(target).expect("live ID"),
        )
        .build()
        .expect_err("an aliasee from another module must be refused");
    assert!(matches!(error, IrError::ForeignValueId), "got {error:?}");
    assert!(
        b.alias("alias").is_none(),
        "a refused build must not install"
    );
}

/// `ifunc_builder(..).build()` refuses a resolver from another module, here
/// one whose slot names nothing in `b`'s empty arena.
#[test]
fn ifunc_builder_rejects_a_resolver_from_another_module() {
    let mut a_owner = Module::dynamic("ifunc-a").expect("create test module");
    let mut a_key = a_owner.layout_token();
    let a = a_key.module();
    let mut b_owner = Module::dynamic("ifunc-b").expect("create test module");
    let mut b_key = b_owner.layout_token();
    let b = b_key.module();
    let resolver = a_key
        .globals()
        .add_global("resolver", a.i32_type().const_int(0i32))
        .expect("resolver");
    let error = b_key
        .globals()
        .ifunc_builder(
            "ifunc",
            b.i32_type().as_type(),
            a.resolve(resolver).expect("live ID"),
        )
        .build()
        .expect_err("a resolver from another module must be refused");
    assert!(matches!(error, IrError::ForeignValueId), "got {error:?}");
    assert!(
        b.ifunc("ifunc").is_none(),
        "a refused build must not install"
    );
}

/// `set_aliasee` refuses a constant from another module rather than storing
/// its slot as this alias's aliasee.
#[test]
fn set_aliasee_rejects_a_constant_from_another_module() {
    let mut a_owner = Module::dynamic("set-aliasee-a").expect("create test module");
    let mut a_key = a_owner.layout_token();
    let a = a_key.module();
    let mut b_owner = Module::dynamic("set-aliasee-b").expect("create test module");
    let mut b_key = b_owner.layout_token();
    let b = b_key.module();
    let foreign = a_key
        .globals()
        .add_global("foreign", a.i32_type().const_int(0i32))
        .expect("foreign");
    let b_i32 = b.i32_type();
    let own = b_key
        .globals()
        .add_global("own", b_i32.const_int(0i32))
        .expect("own");
    let alias = b_key
        .globals()
        .alias_builder("alias", b_i32.as_type(), b.resolve(own).expect("live ID"))
        .build()
        .expect("alias");
    let before = format!("{b}");
    let error = b_key
        .globals()
        .edit_alias(alias)
        .expect("alias")
        .set_aliasee(a.resolve(foreign).expect("live ID"))
        .expect_err("an aliasee from another module must be refused");
    assert!(matches!(error, IrError::ForeignValueId), "got {error:?}");
    assert_eq!(
        b.resolve(alias)
            .expect("live ID")
            .aliasee()
            .expect("coherent alias")
            .as_erased()
            .id(),
        b.resolve(own).expect("live ID").as_erased().id(),
        "a refused set_aliasee must leave the original aliasee in place"
    );
    assert_eq!(
        format!("{b}"),
        before,
        "a refused set_aliasee must not mutate"
    );
}

/// `set_resolver` refuses a constant from another module rather than storing
/// its slot as this ifunc's resolver.
#[test]
fn set_resolver_rejects_a_constant_from_another_module() {
    let mut a_owner = Module::dynamic("set-resolver-a").expect("create test module");
    let mut a_key = a_owner.layout_token();
    let a = a_key.module();
    let mut b_owner = Module::dynamic("set-resolver-b").expect("create test module");
    let mut b_key = b_owner.layout_token();
    let b = b_key.module();
    let foreign = a_key
        .globals()
        .add_global("foreign", a.i32_type().const_int(0i32))
        .expect("foreign");
    let b_i32 = b.i32_type();
    let own = b_key
        .globals()
        .add_global("own", b_i32.const_int(0i32))
        .expect("own");
    let ifunc = b_key
        .globals()
        .ifunc_builder("ifunc", b_i32.as_type(), b.resolve(own).expect("live ID"))
        .build()
        .expect("ifunc");
    let before = format!("{b}");
    let error = b_key
        .globals()
        .edit_ifunc(ifunc)
        .expect("ifunc")
        .set_resolver(a.resolve(foreign).expect("live ID"))
        .expect_err("a resolver from another module must be refused");
    assert!(matches!(error, IrError::ForeignValueId), "got {error:?}");
    assert_eq!(
        b.resolve(ifunc)
            .expect("live ID")
            .resolver()
            .expect("coherent ifunc")
            .as_erased()
            .id(),
        b.resolve(own).expect("live ID").as_erased().id(),
        "a refused set_resolver must leave the original resolver in place"
    );
    assert_eq!(
        format!("{b}"),
        before,
        "a refused set_resolver must not mutate"
    );
}

/// llvmkit-specific D7 hardening for Value::setMetadata. LLVM has no
/// separately supplied authority that can belong to a different module.
#[test]
fn metadata_cannot_authorize_a_foreign_global() -> Result<(), IrError> {
    use llvmkit_ir::MetadataAttachmentKind;

    let mut module = Module::dynamic("owner")?;
    let mut owner_key = module.layout_token();
    let owner = owner_key.module();
    let mut other = Module::dynamic("other")?;
    let global = owner_key.globals().add_global("target", 0i32)?;
    let alias = owner_key
        .globals()
        .alias_builder("alias", owner.i32_type(), owner.resolve(global)?)
        .build()?;
    let ifunc = owner_key
        .globals()
        .ifunc_builder("ifunc", owner.i32_type(), owner.resolve(global)?)
        .build()?;
    let node = other.layout_token().metadata_tuple([])?;
    let kind = MetadataAttachmentKind::Custom("example".to_owned());
    assert!(matches!(
        other
            .layout_token()
            .globals()
            .edit_global(global)
            .and_then(|mut edit| edit.set_metadata(kind.clone(), node)),
        Err(IrError::ForeignValueId)
    ));
    assert!(matches!(
        other
            .layout_token()
            .globals()
            .edit_alias(alias)
            .and_then(|mut edit| edit.set_metadata(kind.clone(), node)),
        Err(IrError::ForeignValueId)
    ));
    assert!(matches!(
        other
            .layout_token()
            .globals()
            .edit_ifunc(ifunc)
            .and_then(|mut edit| edit.set_metadata(kind, node)),
        Err(IrError::ForeignValueId)
    ));
    assert!(owner.resolve(global)?.metadata()?.is_empty());
    assert!(owner.resolve(alias)?.metadata()?.is_empty());
    assert!(owner.resolve(ifunc)?.metadata()?.is_empty());
    Ok(())
}

/// llvmkit-specific. GlobalAlias::setAliasee and GlobalIFunc::setResolver
/// assign a Use. Preflight failure preserves that Use, and retrying through
/// the same editor must transfer exactly one reverse edge.
#[test]
fn global_redirects_transfer_one_use_after_refusal() -> Result<(), IrError> {
    let mut module = module_new!("redirects")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let ptr = ir.ptr_type_in::<0>();
    let signature = ir.function_type_no_parameters(ptr)?;
    let old = key
        .globals()
        .add_function_dyn("old", signature, Linkage::Internal)?;
    let new = key
        .globals()
        .add_function_dyn("new", signature, Linkage::Internal)?;
    for id in [old, new] {
        let block = ir.resolve(id)?.append_basic_block(&mut key, "entry")?;
        IrBuilder::with_folder(&mut key, NoFolder)
            .position_at_end(block)?
            .ret(ptr.const_null())?;
    }

    let old = ir.resolve(old)?;
    let new = ir.resolve(new)?;
    let alias = key
        .globals()
        .alias_builder("alias", signature, old.as_global_constant_ptr())
        .build()?;
    let ifunc = key
        .globals()
        .ifunc_builder(
            "indirect",
            ir.function_type_no_parameters(ir.void_type())?,
            old.as_global_constant_ptr(),
        )
        .build()?;
    let wrong = ir.ptr_type_in::<1>().const_null();
    let mut redirect = key.globals().edit_alias(alias)?;
    assert!(matches!(
        redirect.set_aliasee(wrong),
        Err(IrError::TypeMismatch { .. })
    ));
    assert_eq!(old.as_erased().num_uses()?, 2);
    redirect.set_aliasee(new.as_global_constant_ptr())?;
    let mut redirect = key.globals().edit_ifunc(ifunc)?;
    assert!(matches!(
        redirect.set_resolver(wrong),
        Err(IrError::TypeMismatch { .. })
    ));
    assert_eq!(old.as_erased().num_uses()?, 1);
    assert_eq!(new.as_erased().num_uses()?, 1);
    redirect.set_resolver(new.as_global_constant_ptr())?;
    assert!(!wrong.as_erased().has_uses()?);
    assert!(!old.as_erased().has_uses()?);
    assert_eq!(new.as_erased().num_uses()?, 2);
    ir.verify_borrowed()
}
