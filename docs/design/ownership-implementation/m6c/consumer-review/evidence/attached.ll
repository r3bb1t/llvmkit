define i64 @"track"(i64 %p0, i64 %p1) {
  %t0 = add i64 %p0, %p1
  %t1 = mul i64 %t0, 2
  ret i64 %t1
}
declare i64 @"other"(i64 %p0, i64 %p1)
