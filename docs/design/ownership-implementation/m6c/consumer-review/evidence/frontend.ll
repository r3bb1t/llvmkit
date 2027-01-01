define i64 @"adjust"(i64 %p0) {
  %t0 = add i64 %p0, 18446744073709551612
  ret i64 %t0
}
define i64 @"read"(ptr %p0) {
  %t0 = getelementptr { i32, i64 }, ptr %p0, i32 0, i32 1
  %t1 = getelementptr { i32, i64 }, ptr %p0, i32 0, i32 1
  %t2 = load i64, ptr %t0, align 1
  %t3 = load i64, ptr %t1, align 1
  %t4 = add i64 %t2, %t3
  ret i64 %t4
}
define i64 @"weighted"(i64 %p0, i64 %p1) {
  %t0 = zext i64 %p0 to i137
  %t1 = zext i64 %p1 to i137
  %t2 = add i137 %t0, %t1
  %t3 = add i137 %t2, %t1
  %t4 = trunc i137 %t3 to i64
  ret i64 %t4
}
