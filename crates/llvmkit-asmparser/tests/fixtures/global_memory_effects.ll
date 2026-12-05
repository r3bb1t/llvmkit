@counter = internal global i32 0
@untouched = internal global i32 0
@published = global i32 0

define internal void @increment() {
  %old = load i32, ptr @counter
  %new = add i32 %old, 1
  store i32 %new, ptr @counter
  ret void
}

define void @update() {
  call void @increment()
  %current = load i32, ptr @counter
  ret void
}

define i32 @read_untouched() {
  call void @increment()
  %value = load i32, ptr @untouched
  ret i32 %value
}

define void @dispatch(ptr %callback) {
  call void %callback()
  ret void
}
