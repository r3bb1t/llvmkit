define i32 @"packet"(ptr %p0, i64 %p1, i64 %p2, i64 %p3, i64 %p4, i64 %p5, i64 %p6, i64 %p7, i64 %p8, i64 %p9, i64 %p10, i64 %p11, i64 %p12, i64 %p13, i64 %p14, i64 %p15, i32 %p16) {
  %t0 = trunc i64 %p1 to i32
  %t1 = add i32 %p16, %t0
  %t2 = trunc i64 %p2 to i32
  %t3 = add i32 %t1, %t2
  %t4 = trunc i64 %p3 to i32
  %t5 = add i32 %t3, %t4
  %t6 = trunc i64 %p4 to i32
  %t7 = add i32 %t5, %t6
  %t8 = trunc i64 %p5 to i32
  %t9 = add i32 %t7, %t8
  %t10 = trunc i64 %p6 to i32
  %t11 = add i32 %t9, %t10
  %t12 = trunc i64 %p7 to i32
  %t13 = add i32 %t11, %t12
  %t14 = trunc i64 %p8 to i32
  %t15 = add i32 %t13, %t14
  %t16 = trunc i64 %p9 to i32
  %t17 = add i32 %t15, %t16
  %t18 = trunc i64 %p10 to i32
  %t19 = add i32 %t17, %t18
  %t20 = trunc i64 %p11 to i32
  %t21 = add i32 %t19, %t20
  %t22 = trunc i64 %p12 to i32
  %t23 = add i32 %t21, %t22
  %t24 = trunc i64 %p13 to i32
  %t25 = add i32 %t23, %t24
  %t26 = trunc i64 %p14 to i32
  %t27 = add i32 %t25, %t26
  %t28 = trunc i64 %p15 to i32
  %t29 = add i32 %t27, %t28
  ret i32 %t29
}
define i32 @"forward"(ptr %p0, i64 %p1, i64 %p2, i64 %p3, i64 %p4, i64 %p5, i64 %p6, i64 %p7, i64 %p8, i64 %p9, i64 %p10, i64 %p11, i64 %p12, i64 %p13, i64 %p14, i64 %p15, i32 %p16) {
  %t0 = call i32 @"packet"(ptr %p0, i64 %p1, i64 %p2, i64 %p3, i64 %p4, i64 %p5, i64 %p6, i64 %p7, i64 %p8, i64 %p9, i64 %p10, i64 %p11, i64 %p12, i64 %p13, i64 %p14, i64 %p15, i32 %p16)
  ret i32 %t0
}
define i32 @"tail"(ptr %p0, i32 %p1, i64 %p2) {
  %t0 = call i32 (i32, ...) %p0(i32 %p1, i64 %p2, ptr %p0) [ "review"(i32 %p1, i64 %p2) ]
  ret i32 %t0
}
define i32 @"runtime"(ptr %p0, i32 %p1, i64 %p2) {
  %t0 = call i32 %p0(i32 %p1, i64 %p2)
  ret i32 %t0
}
