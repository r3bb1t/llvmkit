define i32 @"decl"(i32 %p0, i32 %p1) {
  %t0 = add i32 %p0, %p1
  ret i32 %t0
}
define internal i64 @0(i64 %p0) {
  %t0 = add i64 %p0, 18446744073709551615
  ret i64 %t0
}
