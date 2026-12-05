; ModuleID = 'spill-invoke'
source_filename = "spill-invoke"

; Function Attrs: nounwind
define internal i32 @callee(i32 %input) #0 {
entry:
  %sum = add i32 %input, 2
  ret i32 %sum
}

define internal i32 @personality(...) {
entry:
  ret i32 0
}

define i32 @main(i32 %argc, ptr %argv) personality ptr @personality {
entry:
  %spill = alloca i32, align 4
  %take_call = trunc i32 %argc to i1
  br i1 %take_call, label %call, label %join

call:                                             ; preds = %entry
  %value = invoke i32 @callee(i32 %argc)
          to label %normal.edge unwind label %unwind

normal.edge:                                      ; preds = %call
  store i32 %value, ptr %spill, align 4
  %reload = load i32, ptr %spill, align 4
  br label %normal

normal:                                           ; preds = %normal.edge
  br label %join

unwind:                                           ; preds = %call
  %exception = landingpad { ptr, i32 }
          cleanup
  ret i32 99

join:                                             ; preds = %normal, %entry
  %result = phi i32 [ 7, %entry ], [ %reload, %normal ]
  ret i32 %result
}

attributes #0 = { nounwind }
