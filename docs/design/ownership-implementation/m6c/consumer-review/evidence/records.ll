define i64 @"records"(i64 %p0, i64 %p1) {
  %t0 = alloca [256 x { { i32, i64 }, i32 }]
  %t1 = getelementptr [256 x { { i32, i64 }, i32 }], ptr %t0, i32 0, i64 %p0
  %t2 = getelementptr { { i32, i64 }, i32 }, ptr %t1, i32 0, i32 0
  %t3 = getelementptr { i32, i64 }, ptr %t2, i32 0, i32 1
  store i64 %p1, ptr %t3, align 1
  %t4 = load i64, ptr %t3, align 1
  %t5 = add i64 %t4, 4
  store i64 %t5, ptr %t3, align 1
  %t6 = load i64, ptr %t3, align 1
  %t7 = getelementptr { { i32, i64 }, i32 }, ptr %t1, i32 0, i32 0, i32 1
  %t8 = load i64, ptr %t7, align 1
  %t9 = add i64 %t5, %t6
  %t10 = add i64 %t9, %t8
  ret i64 %t10
}
define i32 @"increment"(ptr %p0) {
  %t0 = load i32, ptr %p0, align 1
  %t1 = add i32 %t0, 1
  store i32 %t1, ptr %p0, align 1
  ret i32 %t1
}
define ptr @"pick"(ptr %p0, ptr %p1) {
  store ptr %p1, ptr %p0, align 1
  %t0 = load ptr, ptr %p0, align 1
  ret ptr %t0
}
define i37 @"head"(ptr %p0) {
  %t0 = getelementptr { i37, ptr }, ptr %p0, i32 0, i32 1
  %t1 = load ptr, ptr %t0, align 1
  %t2 = getelementptr { i37, ptr }, ptr %t1, i32 0, i32 0
  %t3 = load i37, ptr %t2, align 1
  ret i37 %t3
}
define i64 @"space"(ptr addrspace(3) %p0) {
  %t0 = load i64, ptr addrspace(3) %p0, align 1
  ret i64 %t0
}
define i32 @"alias"(ptr %p0) {
  %t0 = load i32, ptr %p0, align 1
  %t1 = trunc i32 %t0 to i8
  store i8 %t1, ptr %p0, align 1
  %t2 = load i32, ptr %p0, align 1
  ret i32 %t2
}
define i64 @"dynamic"(ptr %p0) {
  %t0 = load i37, ptr %p0, align 1
  %t1 = zext i37 %t0 to i64
  ret i64 %t1
}
