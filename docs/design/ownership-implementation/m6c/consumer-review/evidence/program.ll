define i32 @"sum"(i32 %p0, i32 %p1) {
  %t0 = add i32 %p0, %p1
  %t1 = mul i32 %t0, 2
  %t2 = add i32 %t0, %t1
  ret i32 %t2
}
define i32 @"wide"(i32 %p0) {
  %t0 = zext i32 %p0 to i64
  %t1 = zext i64 %t0 to i137
  %t2 = add i137 %t1, %t1
  %t3 = trunc i137 %t2 to i32
  ret i32 %t3
}
define i64 @"dyn_math"(i64 %p0, i64 %p1) {
  %t0 = zext i64 %p0 to i137
  %t1 = zext i64 %p1 to i137
  %t2 = add i137 %t0, %t0
  %t3 = add i137 %t2, %t1
  %t4 = add i137 %t3, %t3
  %t5 = add i137 %t4, %t1
  %t6 = add i137 %t5, %t5
  %t7 = add i137 %t6, %t1
  %t8 = trunc i137 %t7 to i64
  ret i64 %t8
}
define internal i32 @0() {
  ret i32 42
}
