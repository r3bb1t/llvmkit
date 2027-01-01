define i64 @"step"(i64 %p0, i64 %p1) {
  %t0 = add i64 %p0, %p1
  %t1 = mul i64 %t0, 2
  ret i64 %t1
}
define ptr @"edge"(ptr %p0) {
  br label %join
join:
  %t0 = phi ptr [ %p0, %0 ]
  ret ptr %t0
}
