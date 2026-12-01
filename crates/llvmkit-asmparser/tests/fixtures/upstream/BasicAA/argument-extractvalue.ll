; Verify that extractvalue of a coerced ptr argument array are NoAlias a function local object
define void @test_extractvalue([2 x ptr] %Q.coerce) {
  ; CHECK-LABEL: Function: test_extractvalue:
  ; CHECK: NoAlias:    i8* %P, i8* %Q
  %P = alloca i8
  %Q = extractvalue [2 x ptr] %Q.coerce, 1
  store i8 0, ptr %P
  store i8 1, ptr %Q
  ret void
}
