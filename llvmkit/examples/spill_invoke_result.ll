source_filename = "spill_invoke_result.ll"

define i32 @callee(i32 %input) nounwind {
entry:
  %result = add i32 %input, 2
  ret i32 %result
}

define i32 @personality(...) {
entry:
  ret i32 0
}

define i32 @main(i32 %argc, ptr %argv) personality ptr @personality {
entry:
  %take_call = trunc i32 %argc to i1
  br i1 %take_call, label %call, label %join
call:
  %value = invoke i32 @callee(i32 %argc) to label %join unwind label %unwind
join:
  %result = phi i32 [ %value, %call ], [ 7, %entry ]
  ret i32 %result
unwind:
  %exception = landingpad { ptr, i32 } cleanup
  ret i32 99
}
