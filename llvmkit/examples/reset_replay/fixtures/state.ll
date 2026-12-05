@total = internal global i32 10, align 4
@bias = internal global i32 2, align 4
@scale = internal constant i32 3, align 4
@exported = global i32 0, align 4
@small = internal global i8 0, align 1

define internal i32 @accumulate(i32 %input) {
entry:
  %previous = load i32, ptr @total, align 4
  %bias = load i32, ptr @bias, align 4
  %scale = load i32, ptr @scale, align 4
  %scaled = mul i32 %input, %scale
  %increment = add i32 %scaled, %bias
  %current = add i32 %previous, %increment
  store i32 %current, ptr @total, align 4
  store i8 1, ptr @small, align 1
  ret i32 %current
}

define i32 @step(i32 %input) {
entry:
  %result = call i32 @accumulate(i32 %input)
  ret i32 %result
}
