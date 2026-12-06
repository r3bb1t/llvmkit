@total = internal global i32 0, align 4
@mutex = internal global [40 x i8] zeroinitializer, align 8
@one = internal global i64 0, align 8
@two = internal global i64 0, align 8

declare i32 @pthread_create(ptr, ptr, ptr, ptr)
declare i32 @pthread_join(i64, ptr)
declare i32 @pthread_mutex_lock(ptr)
declare i32 @pthread_mutex_unlock(ptr)
declare void @opaque()

define i32 @main() {
  call i32 @pthread_create(ptr @one, ptr null, ptr @writer, ptr null)
  call i32 @pthread_create(ptr @two, ptr null, ptr @reader, ptr null)
  ret i32 0
}

define i32 @locked() {
  call i32 @pthread_create(ptr @one, ptr null, ptr @locked_writer, ptr null)
  call i32 @pthread_create(ptr @two, ptr null, ptr @locked_reader, ptr null)
  ret i32 0
}

define i32 @atomic() {
  call i32 @pthread_create(ptr @one, ptr null, ptr @atomic_writer, ptr null)
  call i32 @pthread_create(ptr @two, ptr null, ptr @atomic_reader, ptr null)
  ret i32 0
}

define i32 @mixed_atomic() {
  call i32 @pthread_create(ptr @one, ptr null, ptr @atomic_writer, ptr null)
  call i32 @pthread_create(ptr @two, ptr null, ptr @reader, ptr null)
  ret i32 0
}

define i32 @joined() {
  call i32 @pthread_create(ptr @one, ptr null, ptr @writer, ptr null)
  %thread = load i64, ptr @one, align 8
  call i32 @pthread_join(i64 %thread, ptr null)
  call i32 @pthread_create(ptr @two, ptr null, ptr @reader, ptr null)
  ret i32 0
}

define i32 @unresolved() {
  call i32 @pthread_create(ptr @one, ptr null, ptr @unknown_worker, ptr null)
  ret i32 0
}

define internal ptr @writer(ptr %argument) {
  call void @update()
  ret ptr null
}

define internal void @update() {
  store i32 1, ptr @total, align 4
  ret void
}

define internal ptr @reader(ptr %argument) {
  %value = load i32, ptr @total, align 4
  ret ptr null
}

define internal ptr @locked_writer(ptr %argument) {
  call i32 @pthread_mutex_lock(ptr @mutex)
  call void @update()
  call i32 @pthread_mutex_unlock(ptr @mutex)
  ret ptr null
}

define internal ptr @locked_reader(ptr %argument) {
  call i32 @pthread_mutex_lock(ptr @mutex)
  %value = load i32, ptr @total, align 4
  call i32 @pthread_mutex_unlock(ptr @mutex)
  ret ptr null
}

define internal ptr @atomic_writer(ptr %argument) {
  store atomic i32 1, ptr @total monotonic, align 4
  ret ptr null
}

define internal ptr @atomic_reader(ptr %argument) {
  %value = load atomic i32, ptr @total monotonic, align 4
  ret ptr null
}

define internal ptr @unknown_worker(ptr %argument) {
  %value = load i32, ptr %argument, align 4
  call void @opaque()
  ret ptr null
}
