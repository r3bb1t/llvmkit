; CHECK-LABEL: single_arg_phi
; CHECK: NoAlias: i32* %ptr, i32* %ptr.next
; CHECK: MustAlias: i32* %ptr, i32* %ptr.phi
; CHECK: MustAlias: i32* %ptr.next, i32* %ptr.next.phi
define void @single_arg_phi(ptr %ptr.base) {
entry:
  br label %loop

loop:
  %ptr = phi ptr [ %ptr.base, %entry ], [ %ptr.next, %split ]
  %ptr.next = getelementptr inbounds i32, ptr %ptr, i64 1
  load i32, ptr %ptr
  load i32, ptr %ptr.next
  br label %split

split:
  %ptr.phi = phi ptr [ %ptr, %loop ]
  %ptr.next.phi = phi ptr [ %ptr.next, %loop ]
  load i32, ptr %ptr.phi
  load i32, ptr %ptr.next.phi
  br label %loop
}
