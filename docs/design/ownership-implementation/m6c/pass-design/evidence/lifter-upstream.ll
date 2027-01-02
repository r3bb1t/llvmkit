; ModuleID = '/dev/shm/lk-speed/rewrite/before.ll'
source_filename = "/dev/shm/lk-speed/rewrite/before.ll"

define i32 @lifted() {
L1000:
  br label %L1008

L1008:                                            ; preds = %L100c, %L1000
  %r1 = phi i32 [ 5, %L1000 ], [ %next_i, %L100c ]
  %r0 = phi i32 [ 0, %L1000 ], [ %sum, %L100c ]
  %is_zero = icmp eq i32 %r1, 0
  br i1 %is_zero, label %L1020, label %L100c

L1020:                                            ; preds = %L1008
  ret i32 %r0

L100c:                                            ; preds = %L1008
  %sum = add i32 %r0, %r1
  %next_i = sub i32 %r1, 1
  br label %L1008
}
