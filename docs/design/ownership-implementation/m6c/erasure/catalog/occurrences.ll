; Paired reference fixture for structural.rs. See ../UPSTREAM.md.
declare void @sink(i32, i32)

define i32 @multiplicity(i1 %c, i32 %x, i32 %y) {
entry:
  br i1 %c, label %dispatch, label %join
dispatch:
  switch i32 %x, label %join [ i32 1, label %join
                               i32 2, label %join ]
join:
  %p = phi i32 [ %x, %entry ], [ %y, %dispatch ], [ %y, %dispatch ], [ %y, %dispatch ]
  call void @sink(i32 %x, i32 %y) [ "deopt"(i32 %y, i32 %x), "other"(i32 %x) ]
  ret i32 %p
}
