@total = internal global i32 0, align 4
@irrelevant = internal global i32 0, align 4

declare void @external()

define void @receive(ptr %input, ptr %callback) {
entry:
  %number = load i32, ptr %input, align 4
  call void @update(i32 %number)
  call void @external()
  call void %callback()
  ret void

dead:
  store i32 1, ptr @irrelevant, align 4
  ret void
}

define internal void @update(i32 %number) {
entry:
  call void @store_total(i32 %number)
  ret void
}

define internal void @store_total(i32 %number) {
entry:
  store i32 %number, ptr @total, align 4
  ret void
}
