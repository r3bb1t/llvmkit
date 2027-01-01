define i64 @"first"(i64 %p0, i64 %p1) {
  %t0 = alloca i64, i64 4
  store i64 %p0, ptr %t0, align 1
  %t1 = load i64, ptr %t0, align 1
  %t2 = zext i64 %t1 to i137
  %t3 = zext i64 %p1 to i137
  %t4 = add i137 %t2, -1
  %t5 = add i137 %t4, %t3
  %t6 = add i137 %t5, %t3
  %t7 = add i137 %t6, %t3
  %t8 = trunc i137 %t7 to i64
  ret i64 %t8
}
define i64 @"second"(i64 %p0) {
  %t0 = alloca i64, i64 4
  store i64 %p0, ptr %t0, align 1
  %t1 = load i64, ptr %t0, align 1
  ret i64 %t1
}
