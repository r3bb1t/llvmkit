use llvmkit_ir::{
    AddressSpace, Analyses, ArrLen, ArrayValue, BodyEditor, Capability, ConstantFolder, DynBrand,
    FieldSelector, FloatValue, FunctionView, IntValue, IrBuilder, IrError, IrField, IrResult,
    IrStruct, LayoutValue, Linkage, Module, ModuleBrand, NoFolder, PointerValue, PointerValueId,
    Ptr, Space, StructFieldAt, StructFields, StructSchema, address_space, inspect_then_patch,
    module_new, run_function_pass,
};

#[derive(IrStruct)]
struct Point {
    x: i32,
    y: i32,
}

/// One field of each kind a layout names: an unsigned integer, a Rust array
/// of a scalar, a pointer and a nested schema.
#[derive(IrStruct)]
struct Sample {
    a: u32,
    b: [f32; 4],
    c: Ptr,
    d: Point,
}

/// The spec's hand-written field kind: a distance, laid out as a `double`.
struct Meters;

impl IrField for Meters {
    type Layout = f64;
    type Value<'ctx, B: ModuleBrand + 'ctx, C: Capability> = FloatValue<'ctx, f64, B, C>;

    fn wrap<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        raw: LayoutValue<'ctx, f64, B, C>,
    ) -> Self::Value<'ctx, B, C> {
        raw
    }

    fn unwrap<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        value: Self::Value<'ctx, B, C>,
    ) -> LayoutValue<'ctx, f64, B, C> {
        value
    }
}

#[derive(IrStruct)]
struct Run {
    distance: Meters,
}

/// llvmkit-specific selector types for external Rust schema declarations.
#[test]
#[allow(non_snake_case)]
fn derived_field_selectors_preserve_declared_schema() {
    #[derive(IrStruct)]
    #[allow(dead_code)]
    struct Record {
        count: i32,
        offset: i64,
    }

    #[derive(IrStruct)]
    #[allow(dead_code)]
    struct CaseCollision {
        field: i32,
        FIELD: i64,
    }

    fn distance_field<S: StructSchema, const I: u32>(_: FieldSelector<S, I>)
    where
        S::Fields: StructFieldAt<I, Field = Meters>,
    {
    }

    const COUNT: FieldSelector<Record, 0> = RecordFields::COUNT;
    const OFFSET: FieldSelector<Record, 1> = RecordFields::OFFSET;
    const OFFSET_INDEX: u32 = OFFSET.index();
    assert_eq!(COUNT.index(), 0);
    assert_eq!(OFFSET_INDEX, 1);
    assert_eq!(size_of_val(&OFFSET), 0);
    distance_field(RunFields::DISTANCE);
    assert_eq!(CaseCollisionFields::field.index(), 0);
    assert_eq!(CaseCollisionFields::FIELD.index(), 1);
    assert_eq!(RawFields::TYPE.index(), 0);
}

#[derive(IrStruct)]
struct Rect {
    min: Point,
    max: Point,
}

#[derive(IrStruct)]
struct WindowPlacement {
    show_cmd: i32,
    normal_position: Rect,
}

/// llvmkit-specific derive facade over LLVM identified structs; closest upstream
/// coverage is `unittests/IR/TypeBuilderTest.cpp::TEST(TypeBuilder, NamedStruct)`
/// for named struct body reuse and `test/Bitcode/compatibility.ll` aggregate
/// `extractvalue` / `insertvalue` print forms.
#[test]
fn derive_builds_nested_named_structs_and_accessors() -> Result<(), IrError> {
    let rust_point = Point { x: 1, y: 2 };
    let rust_rect = Rect {
        min: Point {
            x: rust_point.x,
            y: rust_point.y,
        },
        max: Point { x: 3, y: 4 },
    };
    let rust_window = WindowPlacement {
        show_cmd: 1,
        normal_position: rust_rect,
    };
    let _ = rust_window.show_cmd
        + rust_window.normal_position.min.x
        + rust_window.normal_position.max.y;

    let mut module = module_new!("derived")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<WindowPlacement, (WindowPlacement,), _>(
            "normalize",
            Linkage::External,
        )?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let mut types = key.types();
    let point = types.get_or_insert_struct_of::<Point>()?;
    let rect_type = types.get_or_insert_struct_of::<Rect>()?;
    let window = types.get_or_insert_struct_of::<WindowPlacement>()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (placement,) = m.resolve(f)?.params();
    let rect = placement.normal_position(&b)?;
    let min = rect.min(&b)?;
    let max = rect.max(&b)?;
    let x = min.x(&b)?;
    let adjusted_min = point.build(&b, x, max.y(&b)?, "adjusted_min")?;
    let adjusted_rect = rect_type.build(&b, adjusted_min, max, "adjusted_rect")?;
    let rebuilt = window.build(&b, placement.show_cmd(&b)?, adjusted_rect, "rebuilt")?;
    b.ret(rebuilt)?;

    let text = format!("{m}");
    assert!(text.contains("%Point = type { i32, i32 }"), "got:\n{text}");
    assert!(
        text.contains("%Rect = type { %Point, %Point }"),
        "got:\n{text}"
    );
    assert!(
        text.contains("%WindowPlacement = type { i32, %Rect }"),
        "got:\n{text}"
    );
    assert!(
        text.contains("define %WindowPlacement @normalize(%WindowPlacement %0)"),
        "got:\n{text}"
    );
    assert!(
        text.contains("extractvalue %WindowPlacement %0, 1"),
        "got:\n{text}"
    );
    assert!(
        text.contains("extractvalue %Rect %normal_position, 0"),
        "got:\n{text}"
    );
    assert!(text.contains("extractvalue %Point %min, 0"), "got:\n{text}");
    assert!(
        text.contains("insertvalue %Point poison, i32 %x, 0"),
        "got:\n{text}"
    );
    assert!(
        text.contains("insertvalue %Rect poison, %Point %adjusted_min.y, 0"),
        "got:\n{text}"
    );
    assert!(
        text.contains("insertvalue %WindowPlacement poison, i32 %show_cmd, 0"),
        "got:\n{text}"
    );
    assert!(
        text.contains("ret %WindowPlacement %rebuilt.normal_position"),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific checked wrapper for derive-generated struct values; closest
/// upstream coverage is `unittests/IR/FunctionTest.cpp::TEST(FunctionTest, hasLazyArguments)`.
#[test]
fn derive_try_from_raw_ir_values() -> Result<(), IrError> {
    let mut module = module_new!("derived_try_from")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (WindowPlacement,), _>("read_raw", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let arg = m.resolve(f)?.as_function().param(0)?;
    let placement = WindowPlacementValue::try_from(arg)?;
    let normal_position = placement.normal_position(&b)?;
    let _: RectValue<'_, _> = normal_position;
    b.ret_void()?;
    Ok(())
}

/// llvmkit-specific flattened schema-parameter facade over LLVM function
/// arguments, with aggregate return coverage from `test/Bitcode/compatibility.ll`
/// `extractvalue` / `insertvalue` forms.
#[test]
fn derive_struct_fields_unpacks_top_level_fields() -> Result<(), IrError> {
    let mut module = module_new!("derived_fields")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<WindowPlacement, StructFields<WindowPlacement>, _>(
            "normalize_fields",
            Linkage::External,
        )?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let window = key.types().get_or_insert_struct_of::<WindowPlacement>()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (show_cmd, normal_position) = m.resolve(f)?.params();
    let _: IntValue<'_, i32, _> = show_cmd;
    let _: RectValue<'_, _> = normal_position;
    let rebuilt = window.build(&b, show_cmd, normal_position, "rebuilt")?;
    b.ret(rebuilt)?;
    let text = format!("{m}");
    assert!(
        text.contains("define %WindowPlacement @normalize_fields(i32 %0, %Rect %1)"),
        "got:\n{text}"
    );
    assert!(text.contains("ret %WindowPlacement"), "got:\n{text}");
    Ok(())
}

/// llvmkit-specific derive hygiene regression: Rust field names may collide
/// with generated helper parameter names without breaking the generated builder.
#[test]
fn derive_build_accepts_fields_named_like_helper_parameters() -> Result<(), IrError> {
    #[derive(IrStruct)]
    struct CollisionNames {
        module: i32,
        builder: i32,
        name: i32,
    }

    let rust_value = CollisionNames {
        module: 1,
        builder: 2,
        name: 3,
    };
    let _ = rust_value.module + rust_value.builder + rust_value.name;

    let mut module = module_new!("collision")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<CollisionNames, (), _>("collision", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let collision = key.types().get_or_insert_struct_of::<CollisionNames>()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let value = collision.build(&b, 1_i32, 2_i32, 3_i32, "collision")?;
    b.ret(value)?;
    let text = format!("{m}");
    assert!(
        text.contains("ret %CollisionNames %collision.name"),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific helper attributes; closest upstream coverage is the same
/// named struct reuse path as `TypeBuilder.NamedStruct`.
#[test]
fn derive_supports_name_override_and_packed() -> Result<(), IrError> {
    #[derive(IrStruct)]
    #[llvmkit(name = "Renamed", packed)]
    struct Pair {
        a: i32,
        b: i32,
    }

    let rust_pair = Pair { a: 1, b: 2 };
    let _ = rust_pair.a + rust_pair.b;

    let mut m_owner = module_new!("attrs")?;
    let mut m_key = m_owner.layout_token();
    let m = m_key.module();
    let _ = m_key.types().get_or_insert_struct_of::<Pair>()?;
    let text = format!("{m}");
    assert!(
        text.contains("%Renamed = type <{ i32, i32 }>"),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific (D6, D10), no upstream counterpart — a C++ `StructType`
/// is built from `Type *`s, never from a Rust declaration: a derived body is
/// minted from its fields' layouts alone. An unsigned field is the signless
/// integer of its width (LLVM integers carry no sign), a Rust array is an
/// LLVM array of its element's layout, `Ptr` is `ptr`, and a nested schema is
/// its own named type.
#[test]
fn a_derived_body_comes_from_its_field_layouts() -> Result<(), IrError> {
    let rust_sample = Sample {
        a: 1,
        b: [0.5; 4],
        c: Ptr::null(),
        d: Point { x: 1, y: 2 },
    };
    let Sample { a, b, c, d } = rust_sample;
    let _ = (a, b, c, d.x + d.y);

    let mut m_owner = module_new!("layouts")?;
    let mut m_key = m_owner.layout_token();
    let m = m_key.module();
    let _ = m_key.types().get_or_insert_struct_of::<Sample>()?;
    let text = format!("{m}");
    assert!(
        text.contains("%Sample = type { i32, [4 x float], ptr, %Point }"),
        "got:\n{text}"
    );
    assert!(text.contains("%Point = type { i32, i32 }"), "got:\n{text}");
    Ok(())
}

/// llvmkit-specific (D6, D10), no upstream counterpart: a field read checks
/// the element's type against the field's layout before it wraps the value,
/// so each layout must recognise its own type — an unsigned field reads back
/// the signless `i32`, an array field its typed `[4 x float]`, a `Ptr` field
/// an address-space-0 pointer and a nested schema its value.
/// `a_derived_body_comes_from_its_field_layouts` is the minting half.
#[test]
fn a_derived_field_of_each_layout_reads_its_value() -> Result<(), IrError> {
    let mut module = module_new!("layout_reads")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (Sample,), _>("read", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (sample,) = m.resolve(f)?.params();
    let a: IntValue<'_, i32, _> = sample.a(&b)?;
    let array: ArrayValue<'_, f32, ArrLen<4>, _> = sample.b(&b)?;
    let c: PointerValue<'_, Space<0>, _> = sample.c(&b)?;
    let d: PointValue<'_, _> = sample.d(&b)?;
    let _ = (a, array, c, d);
    b.ret_void()?;
    let text = format!("{m}");
    for (field, index) in [("a", 0), ("b", 1), ("c", 2), ("d", 3)] {
        assert!(
            text.contains(&format!("%{field} = extractvalue %Sample %0, {index}")),
            "got:\n{text}"
        );
    }
    Ok(())
}

/// The module `PointValue::build(m.as_view(), &b, x, 7_i32, "p")?` printed
/// before builds moved to the `StructOf` token — captured from that build, so
/// the token's build is compared with the output it replaces.
const TOKEN_BUILD_EXPECTED: &str = "; ModuleID = 'token_build'

%Point = type { i32, i32 }

define %Point @make(i32 %0) {
entry:
  %p.x = insertvalue %Point poison, i32 %0, 0
  %p.y = insertvalue %Point %p.x, i32 7, 1
  ret %Point %p.y
}
";

/// IRBuilderBase::CreateInsertValue with llvmkit's checked publication.
/// The unique brand, schema and trusted folder remove type uncertainty.
#[test]
fn a_build_reports_only_field_emission_errors() -> Result<(), IrError> {
    let mut module = module_new!("token_build")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<Point, (i32,), _>("make", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let point = key.types().get_or_insert_struct_of::<Point>()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (x,) = m.resolve(f)?.params();
    let result: Result<_, llvmkit_ir::FieldEmissionError> = point.build(&b, x, 7_i32, "p");
    let p = result?;
    b.ret(p)?;
    assert_eq!(format!("{m}"), TOKEN_BUILD_EXPECTED);
    Ok(())
}

/// A struct with one pointer field, in address space 0.
#[derive(IrStruct)]
struct Node {
    next: Ptr,
}

/// llvmkit-specific (D3, D10), no upstream counterpart: a `Ptr` field's build
/// argument is an address-space-0 pointer by type — here the `alloca_in::<0>`
/// result — so no build can store a `ptr addrspace(1)` in it.
/// `compile_fail/build_with_dyn_pointer.rs` is the refused half.
#[test]
fn a_pointer_field_takes_a_space_zero_pointer() -> Result<(), IrError> {
    let Node { next } = Node { next: Ptr::null() };
    let _ = next;

    let mut module = module_new!("pointer_build")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<Node, (), _>("make", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let node = key.types().get_or_insert_struct_of::<Node>()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let slot = m.resolve(b.alloca_in::<0, _, _>(m.i32_type(), "slot")?)?;
    let n = node.build(&b, slot, "n")?;
    b.ret(n)?;
    let text = format!("{m}");
    assert!(
        text.contains("%n.next = insertvalue %Node poison, ptr %slot, 0"),
        "got:\n{text}"
    );
    Ok(())
}

/// A schema named as a generated generic parameter's old spelling: `B`, `F`,
/// `R`, `Name` and `Field0`. Each is the user's own type, and a field of that
/// type must not be read as the derive's parameter.
#[derive(IrStruct)]
struct B {
    b: i32,
}
#[derive(IrStruct)]
struct F {
    f: i32,
}
#[derive(IrStruct)]
struct R {
    r: i32,
}
#[derive(IrStruct)]
struct Name {
    name: i32,
}
#[derive(IrStruct)]
struct Field0 {
    field: i32,
}

/// The review's own examples: `A { b: B }` and `Person { name: Name }`.
#[derive(IrStruct)]
struct A {
    b: B,
}
#[derive(IrStruct)]
struct Person {
    name: Name,
    first: Field0,
    folder: F,
    ret: R,
}

/// llvmkit-specific, no upstream counterpart (LLVM has no derive): a field's
/// type is the user's own whatever it is spelled, so a struct called `B`, `F`,
/// `R`, `Name` or `Field0` works as a field. The derive's generic parameters
/// shadowed each of them, and the user got an unrelated error about the derive.
#[test]
fn a_field_type_is_not_shadowed_by_the_derive() -> Result<(), IrError> {
    let _ = A { b: B { b: 1 } }.b.b;
    let Person {
        name,
        first,
        folder,
        ret,
    } = Person {
        name: Name { name: 1 },
        first: Field0 { field: 2 },
        folder: F { f: 3 },
        ret: R { r: 4 },
    };
    let _ = name.name + first.field + folder.f + ret.r;

    let mut module = module_new!("shadowed")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (A, Person), _>("take", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let outer = key.types().get_or_insert_struct_of::<A>()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (a, person) = m.resolve(f)?.params();
    let inner: BValue<'_, _> = a.b(&b)?;
    let _ = inner.b(&b)?;
    let name: NameValue<'_, _> = person.try_name(&b)?;
    let _ = name.name(&b)?;
    let rebuilt = outer.try_build(&b, inner, "again")?;
    let _ = rebuilt;
    b.ret_void()?;
    let text = format!("{m}");
    assert!(text.contains("%A = type { %B }"), "{text}");
    assert!(
        text.contains("%Person = type { %Name, %Field0, %F, %R }"),
        "{text}"
    );
    Ok(())
}

/// A field whose Rust spelling is a keyword, and a struct written raw.
#[derive(IrStruct)]
struct r#Raw {
    r#type: i32,
}

/// llvmkit-specific, no upstream counterpart: `r#` is Rust's, not the IR's. A
/// raw field names its instruction as `try_type` names its accessor, and a raw
/// struct its IR type. Both kept the prefix: `%"r#type"` and `%"r#Raw"`.
#[test]
fn a_raw_identifier_names_nothing_in_the_ir() -> Result<(), IrError> {
    let Raw { r#type } = Raw { r#type: 1 };
    let _ = r#type;

    let mut module = module_new!("raw_names")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (Raw,), _>("take", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let token = key.types().get_or_insert_struct_of::<Raw>()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (value,) = m.resolve(f)?.params();
    let _ = value.r#type(&b)?;
    let _ = value.try_type(&b)?;
    let _ = token.build(&b, 1_i32, "built")?;
    b.ret_void()?;
    let text = format!("{m}");
    assert!(text.contains("%Raw = type { i32 }"), "{text}");
    assert!(text.contains("%type = extractvalue %Raw %0, 0"), "{text}");
    assert!(
        text.contains("%built.type = insertvalue %Raw poison, i32 1, 0"),
        "{text}"
    );
    assert!(!text.contains("r#"), "{text}");
    Ok(())
}

/// llvmkit-specific (D3, D10), no upstream counterpart: spec §2 says
/// `PointerValue::try_from` is the one door out of `SpaceDyn`, so a `SpaceDyn`
/// pointer goes through it, and the `Space<0>` pointer it answers with goes to
/// `try_build`. `compile_fail/build_with_dyn_pointer.rs` and the `FieldArg`
/// diagnostic send a user here; the pointer in another space is the negative
/// half.
#[test]
fn a_narrowed_space_dyn_pointer_goes_through_try_build() -> Result<(), IrError> {
    let mut module = module_new!("narrowed_pointer")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<Node, (), _>("make", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let node = key.types().get_or_insert_struct_of::<Node>()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let slot = m.resolve(b.alloca(m.i32_type(), "slot")?)?;
    let narrowed = PointerValue::<Space<0>, _>::try_from(slot)?;
    let n = node.try_build(&b, narrowed, "n")?;

    let far = m
        .resolve(b.alloca_in::<1, _, _>(m.i32_type(), "far")?)?
        .as_dyn();
    assert_eq!(
        PointerValue::<Space<0>, _>::try_from(far).map(|_| ()),
        Err(IrError::AddressSpaceMismatch {
            expected: AddressSpace::DEFAULT,
            got: address_space::<1>(),
        })
    );

    b.ret(n)?;
    let text = format!("{m}");
    assert!(
        text.contains("%n.next = insertvalue %Node poison, ptr %slot, 0"),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific (D6), no upstream counterpart: a nested field's build
/// argument is the nested schema's own value — two `Point`s built on their
/// token become a `Rect`'s fields.
#[test]
fn a_nested_field_takes_a_derived_value() -> Result<(), IrError> {
    let mut module = module_new!("nested_build")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<Rect, (i32,), _>("make", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let point = key.types().get_or_insert_struct_of::<Point>()?;
    let rect = key.types().get_or_insert_struct_of::<Rect>()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (x,) = m.resolve(f)?.params();
    let lo = point.build(&b, x, 1_i32, "lo")?;
    let hi = point.build(&b, 2_i32, x, "hi")?;
    let r = rect.build(&b, lo, hi, "r")?;
    b.ret(r)?;
    let text = format!("{m}");
    for line in [
        "%r.min = insertvalue %Rect poison, %Point %lo.y, 0",
        "%r.max = insertvalue %Rect %r.min, %Point %hi.y, 1",
    ] {
        assert!(text.contains(line), "missing {line:?} in:\n{text}");
    }
    Ok(())
}

/// Review Focus 5 of the type-constructor validity plan (llvmkit-specific, D7;
/// LLVM's `Module` has no brand): a storable id outlives its module, and a
/// named brand is issued again once that module drops, so an id from the dead
/// module type-checks against its successor. `try_build` admits each argument
/// against the builder's module, so the stale id is refused with
/// `ForeignValueId` — never resolved in the new module. (`build` takes no ids
/// at all: `compile_fail/build_with_id.rs`.)
#[test]
fn a_stale_id_is_refused_by_try_build() -> Result<(), IrError> {
    struct Generation;
    impl ModuleBrand for Generation {}

    let stale = {
        let mut first = Module::branded::<Generation, _>("first")?;
        let f = first
            .layout_token()
            .globals()
            .add_typed_function::<(), (i32,), _>("f", Linkage::External)?;
        let (x,) = first.resolve(f)?.params();
        x.id()
        // `first` drops here, releasing the brand; the id survives it.
    };

    let mut second_module = Module::branded::<Generation, _>("second")?;
    let mut second_key = second_module.layout_token();
    let second = second_key.module();
    let f = second_key
        .globals()
        .add_typed_function::<Point, (), _>("make", Linkage::External)?;
    let entry = second
        .resolve(f)?
        .append_basic_block(&mut second_key, "entry")?;
    let point = second_key.types().get_or_insert_struct_of::<Point>()?;
    let b = IrBuilder::with_folder(&mut second_key, NoFolder).try_position_at_end(entry)?;
    assert_eq!(
        point.try_build(&b, stale, 7_i32, "p").map(|_| ()),
        Err(IrError::ForeignValueId)
    );
    // The same build with a live value of this module succeeds.
    let live = point.try_build(&b, 1_i32, 7_i32, "p")?;
    b.ret(live)?;
    Ok(())
}

/// IRBuilderBase::CreateExtractValue with llvmkit's checked publication.
/// The unique brand, schema and trusted folder remove type uncertainty.
#[test]
fn a_field_read_reports_only_field_emission_errors() -> Result<(), IrError> {
    let mut module = module_new!("infallible_read")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (Point,), _>("first", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (p,) = m.resolve(f)?.params();
    let result: Result<IntValue<'_, i32, _>, llvmkit_ir::FieldEmissionError> = p.x(&b);
    let x = result?;
    b.ret(x)?;
    let text = format!("{m}");
    assert!(
        text.contains("%x = extractvalue %Point %0, 0"),
        "got:\n{text}"
    );
    Ok(())
}

/// Mirrors `ConstantFolder::FoldExtractValue`, which hands a constant
/// aggregate to `ConstantFoldExtractValueInstruction` (`lib/IR/ConstantFold.cpp`)
/// and gets back its element: read through `ConstantFolder`, field `x` of a
/// constant `%Point { i32 1, i32 2 }` is the constant `i32 1`, and no
/// instruction is appended.
#[test]
fn a_constant_struct_field_read_folds() -> Result<(), IrError> {
    let mut module = module_new!("folded_read")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let point = key
        .types()
        .get_or_insert_struct_of::<Point>()?
        .struct_type()
        .const_struct(
            key.constants(),
            [i32_ty.const_int(1_i32), i32_ty.const_int(2_i32)],
        )?;
    let p = PointValue::try_from(point.as_constant())?;
    let f = key
        .globals()
        .add_typed_function::<i32, (), _>("one", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, ConstantFolder).position_at_end(entry)?;
    let x = p.x(&b)?;
    assert_eq!(x.as_erased(), i32_ty.const_int(1_i32).as_erased());
    assert_eq!(b.insert_block().instruction_count()?, 0);
    b.ret(x)?;
    Ok(())
}

/// Mirrors `ConstantFolder::FoldInsertValue`, which hands a constant aggregate
/// and a constant value to `ConstantFoldInsertValueInstruction`
/// (`lib/IR/ConstantFold.cpp`) and gets back the rebuilt aggregate: built
/// through `ConstantFolder` from literals, a `Point` is the constant
/// `%Point { i32 1, i32 2 }` — `poison` with each field replaced in turn — and
/// no instruction is appended. `a_constant_struct_field_read_folds` is the
/// read half.
#[test]
fn a_constant_struct_build_folds() -> Result<(), IrError> {
    let mut module = module_new!("folded_build")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let point = key.types().get_or_insert_struct_of::<Point>()?;
    let expected = point.struct_type().const_struct(
        key.constants(),
        [i32_ty.const_int(1_i32), i32_ty.const_int(2_i32)],
    )?;
    let f = key
        .globals()
        .add_typed_function::<Point, (), _>("one_two", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, ConstantFolder).position_at_end(entry)?;
    let p = point.build(&b, 1_i32, 2_i32, "p")?;
    assert_eq!(p.as_erased(), expected.as_erased());
    assert_eq!(b.insert_block().instruction_count()?, 0);
    b.ret(p)?;
    Ok(())
}

/// llvmkit-specific (D7), no upstream counterpart: a `Module::dynamic`
/// module's `DynBrand` names many live modules, so its derived reads keep the
/// checked `try_` form — the value is admitted at the builder's module and the
/// folder's result is checked. `field_read_on_dyn_brand.rs` is the
/// compile-fail half.
#[test]
fn a_dynamic_module_reads_with_try() -> Result<(), IrError> {
    let mut module = Module::dynamic("dynamic_read")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (Point,), _>("first", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).try_position_at_end(entry)?;
    let (p,) = m.resolve(f)?.params();
    let x: IntValue<'_, i32, _> = p.try_x(&b)?;
    b.ret(x)?;
    let text = format!("{m}");
    assert!(
        text.contains("%x = extractvalue %Point %0, 0"),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific position and schema typing (D1, D4, D6). LLVM's
/// `IRBuilderBase::CreateInsertValue` and `CreateExtractValue` in
/// `llvm/include/llvm/IR/IRBuilder.h` have no Rust position bounds.
#[test]
fn derived_fields_keep_their_types_before_a_terminator() -> Result<(), IrError> {
    let mut module = Module::dynamic("before")?;
    let mut layout = module.layout_token();
    let m = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<Point, (Point,), _>("identity", Linkage::External)?;
    let function = m.resolve(function)?;
    let (point,) = function.params();
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let (block, _) = IrBuilder::at_end(&mut layout, entry)?.ret(point)?;
    let anchor = block.placed_instructions()?.last().unwrap();
    let rect_type = layout.types().get_or_insert_struct_of::<Rect>()?;
    let builder = IrBuilder::<_, _, _, llvmkit_ir::Dyn>::with_folder(&mut layout, NoFolder)
        .position_before(anchor)?;
    let rect: RectValue<'_, _> = rect_type.try_build(&builder, point, point, "rect")?;
    let min: PointValue<'_, _> = rect.try_min(&builder)?;
    let _: IntValue<'_, i32, _> = min.try_x(&builder)?;
    let text = module.verify()?.to_string();
    assert!(
        text.contains(
            "  %rect.min = insertvalue %Rect poison, %Point %0, 0
  %rect.max = insertvalue %Rect %rect.min, %Point %0, 1
  %min = extractvalue %Rect %rect.max, 0
  %x = extractvalue %Point %min, 0
  ret %Point %0"
        ),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific (D6), no upstream counterpart: a field kind the user
/// writes names a layout, and llvmkit builds the field's type from that
/// layout — `Meters` is laid out as `f64`, so `%Run` is `{ double }` and the
/// derived getter hands back the layout's `FloatValue<f64>`.
#[test]
fn a_custom_field_kind_names_its_layout() -> Result<(), IrError> {
    let Run { distance: Meters } = Run { distance: Meters };

    let mut module = module_new!("custom_kind")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (Run,), _>("pace", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (run,) = m.resolve(f)?.params();
    let distance: FloatValue<'_, f64, _> = run.distance(&b)?;
    let _ = distance;
    b.ret_void()?;
    let text = format!("{m}");
    assert!(text.contains("%Run = type { double }"), "got:\n{text}");
    assert!(
        text.contains("%distance = extractvalue %Run %0, 0"),
        "got:\n{text}"
    );
    Ok(())
}

/// Review Focus 1 of the type-constructor validity plan (llvmkit-specific; the
/// rule is upstream's — `StructType::setBody` is never called twice on one
/// named struct): a module already holding `%Point` with another body, built
/// by hand, refuses the derived schema with `StructBodyMismatch` rather than
/// minting a second struct. The parsed form is
/// `llvmkit-asmparser/tests/parser_facade.rs::a_different_existing_body_is_refused`.
#[test]
fn a_hand_built_different_body_is_refused() -> Result<(), IrError> {
    let mut m_owner = module_new!("hand_built_point")?;
    let mut m_key = m_owner.layout_token();
    let m = m_key.module();
    let point = m_key.types().get_or_insert_named_struct("Point")?;
    m_key
        .types()
        .set_struct_body_dyn(point, [m.i64_type()], false)?;
    assert_eq!(
        m_key.types().get_or_insert_struct_of::<Point>(),
        Err(IrError::StructBodyMismatch {
            name: "Point".into(),
        })
    );
    Ok(())
}

/// llvmkit-specific (D10), no upstream counterpart: `StructType::setName`
/// renames anything, and LLVM has no schemas. A `StructOf` proves its struct is
/// `%Point`, so `TypeWriter::set_struct_name` refuses it, and through
/// `ConstantFolder` the rebuild of a `%Rect` constant from it neither reaches
/// `fold_field_insert`'s `unreachable!` nor leaves a second `%Point`.
#[test]
fn renaming_a_schema_struct_is_refused_with_constant_folder() -> Result<(), IrError> {
    let mut module = module_new!("rename_constant")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let point = key.types().get_or_insert_struct_of::<Point>()?;
    assert_eq!(
        key.types().set_struct_name(point.struct_type(), "Old"),
        Err(IrError::SchemaStructNameNotSettable {
            name: "Point".into(),
        })
    );
    let rect = key.types().get_or_insert_struct_of::<Rect>()?;
    let b = IrBuilder::with_folder(&mut key, ConstantFolder).position_at_end(entry)?;
    let p = point.build(&b, 1_i32, 2_i32, "p")?;
    let r = rect.build(&b, p, p, "r")?;
    let _ = r;
    b.ret_void()?;
    let text = format!("{m}");
    assert_eq!(text.matches("%Point = type").count(), 1, "got:\n{text}");
    assert!(module.verify().is_ok());
    Ok(())
}

/// llvmkit-specific (D10), no upstream counterpart: the `NoFolder` half of
/// `renaming_a_schema_struct_is_refused_with_constant_folder`, where a rename
/// the module allowed printed `insertvalue %Rect poison, %Old %p.y, 0` and only
/// `verify` caught it.
#[test]
fn renaming_a_schema_struct_is_refused_with_no_folder() -> Result<(), IrError> {
    let mut module = module_new!("rename_no_folder")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let point = key.types().get_or_insert_struct_of::<Point>()?;
    assert_eq!(
        key.types().set_struct_name(point.struct_type(), "Old"),
        Err(IrError::SchemaStructNameNotSettable {
            name: "Point".into(),
        })
    );
    let rect = key.types().get_or_insert_struct_of::<Rect>()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let p = point.build(&b, 1_i32, 2_i32, "p")?;
    let r = rect.build(&b, p, p, "r")?;
    let _ = r;
    b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("%r.min = insertvalue %Rect poison, %Point %p.y, 0"),
        "got:\n{text}"
    );
    assert!(module.verify().is_ok());
    Ok(())
}

/// llvmkit-specific (D10), no upstream counterpart: a `%Point` minted only as a
/// `Rect` field is held too, because the `Rect` token's build takes a value of
/// exactly that struct.
#[test]
fn a_nested_schema_struct_keeps_its_name() -> Result<(), IrError> {
    let mut m_owner = module_new!("rename_nested")?;
    let mut m_key = m_owner.layout_token();
    let m = m_key.module();
    let _ = m_key.types().get_or_insert_struct_of::<Rect>()?;
    let point = m.named_struct("Point").expect("the nested mint created it");
    assert_eq!(
        m_key.types().set_struct_name(point, "Old"),
        Err(IrError::SchemaStructNameNotSettable {
            name: "Point".into(),
        })
    );
    Ok(())
}

/// llvmkit-specific (D10), no upstream counterpart: an existing `%Rect` of the
/// right body is confirmed, not minted, and the confirmation holds both it and
/// the nested `%Point`.
#[test]
fn a_confirmed_struct_keeps_its_name_and_so_do_its_fields() -> Result<(), IrError> {
    let mut m_owner = module_new!("rename_confirmed")?;
    let mut m_key = m_owner.layout_token();
    let m = m_key.module();
    let i32_ty = m.i32_type();
    let point = m_key.types().get_or_insert_named_struct("Point")?;
    m_key
        .types()
        .set_struct_body_dyn(point, [i32_ty, i32_ty], false)?;
    let rect = m_key.types().get_or_insert_named_struct("Rect")?;
    m_key
        .types()
        .set_struct_body_dyn(rect, [point.as_type(), point.as_type()], false)?;
    let _ = m_key.types().get_or_insert_struct_of::<Rect>()?;
    for (held, name) in [(point, "Point"), (rect, "Rect")] {
        assert_eq!(
            m_key.types().set_struct_name(held, "Old"),
            Err(IrError::SchemaStructNameNotSettable { name: name.into() })
        );
    }
    Ok(())
}

/// llvmkit-specific (D10), no upstream counterpart: a `SchemaValue` needs no
/// mint. `PointValue::try_from` checks a hand-built `%Point` and proves the
/// value is one, so the check holds the struct as a mint would; a rename the
/// module allowed here gave `rect.build` an `%Old` for a `%Point` field.
#[test]
fn a_struct_a_schema_value_checked_keeps_its_name() -> Result<(), IrError> {
    let mut module = module_new!("rename_checked")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let hand = key.types().get_or_insert_named_struct("Point")?;
    key.types()
        .set_struct_body_dyn(hand, [i32_ty, i32_ty], false)?;
    let fn_ty = m.function_type(m.void_type(), [hand.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let p = PointValue::try_from(m.resolve(f)?.param(0)?)?;
    assert_eq!(
        key.types().set_struct_name(hand, "Old"),
        Err(IrError::SchemaStructNameNotSettable {
            name: "Point".into(),
        })
    );
    let rect = key.types().get_or_insert_struct_of::<Rect>()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let r = rect.build(&b, p, p, "r")?;
    let _ = r;
    b.ret_void()?;
    assert!(module.verify().is_ok());
    Ok(())
}

/// llvmkit-specific (D8, D10), no upstream counterpart: a read-only check holds
/// its struct, because its proof does not stay read-only. A `ReadOnly`
/// `PointValue` is a `FieldArg` at any capability, so `rect.build` on a mutable
/// builder takes it; and a typed function id carries no capability, so a check on
/// a verified module reaches a mutable view through `unverify`. Each route would
/// write an `%Old` into a `%Point` field if the rename went through.
#[test]
fn a_read_only_proof_reaches_a_build_so_its_check_holds() -> Result<(), IrError> {
    let mut module = module_new!("rename_read_only")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let hand = key.types().get_or_insert_named_struct("Point")?;
    key.types()
        .set_struct_body_dyn(hand, [i32_ty, i32_ty], false)?;
    let fn_ty = m.function_type(m.void_type(), [hand.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;

    let p = PointValue::try_from(m.as_view().resolve(f)?.param(0)?)?;
    assert_eq!(
        key.types().set_struct_name(hand, "Old"),
        Err(IrError::SchemaStructNameNotSettable {
            name: "Point".into(),
        })
    );
    let rect = key.types().get_or_insert_struct_of::<Rect>()?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let r = rect.build(&b, p, p, "r")?;
    let _ = r;
    b.ret_void()?;
    assert!(m.verify_borrowed().is_ok());

    let mut second_owner = module_new!("rename_verified")?;
    let mut second_layout = second_owner.layout_token();
    let second = second_layout.module();
    let i32_ty = second.i32_type();
    let hand = second_layout.types().get_or_insert_named_struct("Point")?;
    second_layout
        .types()
        .set_struct_body_dyn(hand, [i32_ty, i32_ty], false)?;
    let fn_ty = second.function_type(second.void_type(), [hand.as_type()])?;
    second_layout
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let g = second.function::<()>("g")?.expect("declared above");
    let verified = second_owner.verify()?;
    let typed = verified.resolve(g)?.with_typed_signature::<fn(Point)>()?;
    let mut second_owner = verified.unverify();
    let mut second_layout = second_owner.layout_token();
    let second = second_layout.module();
    let hand = second.named_struct("Point").expect("defined above");
    assert_eq!(
        second_layout.types().set_struct_name(hand, "Old"),
        Err(IrError::SchemaStructNameNotSettable {
            name: "Point".into(),
        })
    );
    let (point,) = second.resolve(typed)?.params();
    let _: PointValue<'_, _> = point;
    Ok(())
}

/// llvmkit-specific (D10), no upstream counterpart: a typed signature that
/// names a schema proves the function's return and parameter are `%Point`, by
/// the same check as `a_struct_a_schema_value_checked_keeps_its_name`, so it
/// holds the struct too.
#[test]
fn a_struct_a_typed_signature_checked_keeps_its_name() -> Result<(), IrError> {
    let mut m_owner = module_new!("rename_signature")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    let i32_ty = m.i32_type();
    let hand = m_layout.types().get_or_insert_named_struct("Point")?;
    m_layout
        .types()
        .set_struct_body_dyn(hand, [i32_ty, i32_ty], false)?;
    let fn_ty = m.function_type(hand.as_type(), [hand.as_type()])?;
    let f = m_layout
        .globals()
        .add_function_dyn("echo", fn_ty, Linkage::External)?;
    let _ = m.resolve(f)?.with_typed_signature::<fn(Point) -> Point>()?;
    assert_eq!(
        m_layout.types().set_struct_name(hand, "Old"),
        Err(IrError::SchemaStructNameNotSettable {
            name: "Point".into(),
        })
    );
    Ok(())
}

/// llvmkit-specific positive control, no upstream counterpart: only a struct a
/// schema holds is refused. `StructType::setName`'s behaviour stands for a
/// struct no schema touched and for one whose body a schema refused.
#[test]
fn a_struct_no_schema_holds_can_be_renamed() -> Result<(), IrError> {
    let mut m_owner = module_new!("rename_free")?;
    let mut m_key = m_owner.layout_token();
    let m = m_key.module();
    let free = m_key.types().get_or_insert_named_struct("Free")?;
    m_key.types().set_struct_name(free, "Renamed")?;
    assert_eq!(free.name(), Some("Renamed"));

    let point = m_key.types().get_or_insert_named_struct("Point")?;
    m_key
        .types()
        .set_struct_body_dyn(point, [m.i64_type()], false)?;
    assert!(m_key.types().get_or_insert_struct_of::<Point>().is_err());
    m_key.types().set_struct_name(point, "Old")?;
    assert_eq!(point.name(), Some("Old"));
    Ok(())
}

/// llvmkit-specific (D11). A previously typed struct can outlive Value::doRAUW
/// (llvm/lib/IR/Value.cpp). The schema must still admit the value before
/// holding the struct's name.
#[test]
fn a_retired_struct_cannot_hold_a_schema_name() -> Result<(), IrError> {
    use llvmkit_ir::{SchemaValue, StructValue};

    let mut module = module_new!("retired_schema")?;
    let mut key = module.layout_token();
    let i32_ty = key.module().i32_type();
    let hand = key.types().get_or_insert_named_struct("Point")?;
    key.types()
        .set_struct_body_dyn(hand, [i32_ty, i32_ty], false)?;
    let forward = key
        .constants()
        .forward_ref_value_placeholder(hand.as_type())?;
    let raw = StructValue::try_from(forward.as_value())?;
    forward.replace_all_uses_with(&mut key, hand.as_type().poison().as_erased())?;
    assert!(matches!(
        SchemaValue::<Point, _>::try_new(raw),
        Err(IrError::ErasedValueId)
    ));
    key.types().set_struct_name(hand, "Available")?;
    Ok(())
}

/// llvmkit-specific D23. A refusal to define %Rect in a function pass
/// must leave StructType::setName available on a matching raw %Point.
#[test]
fn rejected_pass_registration_leaves_nested_names_available() -> IrResult<()> {
    fn refuse(
        editor: &mut BodyEditor<'_, DynBrand>,
        callee: PointerValueId<Space<0>, DynBrand>,
    ) -> IrResult<()> {
        let block = editor
            .function()
            .entry_block()
            .expect("coherent function body")
            .expect("definition");
        let anchor = block.placed_instructions()?.last().expect("terminator");
        let builder = editor.builder_before(anchor)?;
        assert!(matches!(
            builder.typed_alloca::<Rect, _>("r"),
            Err(IrError::SchemaDefinitionRequiresLayout { name: "Rect" })
        ));
        assert!(matches!(
            builder.indirect_call::<fn() -> Rect, _, _, _>(callee, (), "v"),
            Err(IrError::SchemaDefinitionRequiresLayout { name: "Rect" })
        ));
        assert!(!editor.is_dirty());
        Ok(())
    }

    let mut module = Module::dynamic("nested-pass-schema")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let point = layout.types().get_or_insert_named_struct("Point")?;
    layout
        .types()
        .set_struct_body_dyn(point, [ir.i32_type(); 2], false)?;
    let id = layout
        .globals()
        .add_typed_function::<(), (Ptr,), _>("f", Linkage::External)?;
    let function = ir.resolve(id)?;
    let callee = function.params().0.id();
    let entry = function.append_basic_block(&mut layout, "entry")?;
    IrBuilder::at_end(&mut layout, entry)?.ret_void()?;
    let before = ir.to_string();
    let pass = inspect_then_patch(move |_: FunctionView<'_, DynBrand>| Some(callee), refuse);
    let mut output = run_function_pass(
        pass,
        module.verify()?,
        id.as_function(),
        &mut Analyses::new(),
    )?;
    assert_eq!(output.to_string(), before);
    let mut layout = output.layout_token();
    let point = layout.module().named_struct("Point").expect("raw type");
    layout.types().set_struct_name(point, "Available")?;
    assert_eq!(point.name(), Some("Available"));
    output.verify_borrowed()
}
