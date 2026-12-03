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
  ret void
}

define void @dispatch(ptr %callback) {
  call void %callback()
  ret void
}
