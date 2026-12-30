//! Two different questions about the same PHI. Run only on completed modules.
#![forbid(unsafe_code)]
use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{Constant, Signedness, ValueTrackingQuery, compute_known_bits};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    for second in [None, Some(42), Some(43)] {
        let (other, pair) = match second {
            None => ("ret i32 0", String::new()),
            Some(n) => ("br label %join", format!(", [ {n}, %other ]")),
        };
        let text = format!(
            "define i32 @example(i1 %c) {{
entry:
  br i1 %c, label %left, label %other
left:
  br label %join
other:
  {other}
join:
  %res = phi i32 [ 42, %left ]{pair}
  ret i32 %res
}}"
        );
        let module = parse_dynamic(text)?.verify()?;
        let f = module
            .as_view()
            .functions()?
            .next()
            .ok_or("missing function")?;
        let blocks = f.basic_blocks()?;
        let join = blocks.last().ok_or("missing join")?;
        let result = join
            .instructions()?
            .next()
            .ok_or("missing phi")?
            .to_erased();
        let constant = Constant::try_from(result).is_ok();
        let layout = module.data_layout();
        let bits = compute_known_bits(result, &ValueTrackingQuery::new(&layout))?;
        let answer = bits
            .constant()
            .map(|n| n.to_string_radix(10, Signedness::Signed));
        println!("second input {second:?}, actual constant {constant}, inferred {answer:?}");
    }
    Ok(())
}
