use llvmkit_ir::{IrBuilder, IrError, IrStruct, Linkage, NoFolder, module_new};

#[derive(IrStruct)]
struct Point {
    x: i32,
    y: i32,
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

type NormalizePlacement = fn(WindowPlacement) -> WindowPlacement;

fn main() -> Result<(), IrError> {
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

    let ir = {
        let mut module = module_new!("window")?;
        let mut key = module.layout_token();
        let m = key.module();
        let f = key
            .globals()
            .add_typed_function_of::<NormalizePlacement, _>(
                "normalize_window_placement",
                Linkage::External,
            )?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        // Resolve the named schemas before the builder borrows the layout.
        let mut types = key.types();
        let point = types.get_or_insert_struct_of::<Point>()?;
        let rect = types.get_or_insert_struct_of::<Rect>()?;
        let window = types.get_or_insert_struct_of::<WindowPlacement>()?;

        let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
        let (placement,) = m.resolve(f)?.params();

        let normal_position = placement.normal_position(&b)?;
        let min = normal_position.min(&b)?;
        let max = normal_position.max(&b)?;
        let min_x = min.x(&b)?;
        let max_y = max.y(&b)?;

        let rebuilt_min = point.build(&b, min_x, max_y, "normal_position.min")?;
        let rebuilt_rect = rect.build(&b, rebuilt_min, max, "normal_position")?;
        let rebuilt = window.build(&b, placement.show_cmd(&b)?, rebuilt_rect, "placement")?;
        b.ret(rebuilt)?;

        format!("{module}")
    };

    print!("{ir}");
    Ok(())
}
