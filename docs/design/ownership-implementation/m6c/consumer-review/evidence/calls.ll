@0 = internal global i32 40
define i32 @"increment"(ptr %p0) {
  %t0 = load i32, ptr %p0, align 1
  %t1 = add i32 %t0, 1
  store i32 %t1, ptr %p0, align 1
  ret i32 %t1
}
define i32 @"invoke_both"(ptr %p0) {
  %t0 = call i32 @"increment"(ptr @0)
  %t1 = call i32 %p0(ptr @0)
  %t2 = add i32 %t0, %t1
  ret i32 %t2
}
define ptr @"choose"(i1 %p0, ptr %p1) {
  %t0 = select i1 %p0, ptr %p1, ptr null
  ret ptr %t0
}
