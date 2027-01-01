; ModuleID = 'current'

define i32 @rebuild(i32 %0, i32 %1) {
entry:
  %2 = add i32 %0, %1
  %3 = add i32 %1, %0
  %twice = add i32 %2, %3
  ret i32 %twice
}
