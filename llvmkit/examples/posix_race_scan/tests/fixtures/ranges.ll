; llvmkit-specific overlap and launch evidence for the POSIX example.
@buffer = internal global [16 x i8] zeroinitializer, align 16
@one = internal global i64 0
@two = internal global i64 0
declare i32 @pthread_create(ptr, ptr, ptr, ptr)

define i32 @main() {
  call i32 @pthread_create(ptr @one, ptr null, ptr @writer, ptr null)
  call i32 @pthread_create(ptr @two, ptr null, ptr @reader, ptr null)
  ret i32 0
}

define i32 @twice() {
  call i32 @pthread_create(ptr @one, ptr null, ptr @writer, ptr null)
  call i32 @pthread_create(ptr @two, ptr null, ptr @writer, ptr null)
  ret i32 0
}

define internal ptr @writer(ptr %argument) {
  %middle = getelementptr inbounds i8, ptr @buffer, i64 4
  store i32 1, ptr %middle, align 4
  %old = atomicrmw add ptr @buffer, i32 1 monotonic
  %last = getelementptr inbounds i8, ptr @buffer, i64 12
  %pair = cmpxchg ptr %last, i32 0, i32 1 monotonic monotonic
  ret ptr null
}

define internal ptr @reader(ptr %argument) {
  %middle = getelementptr inbounds i8, ptr @buffer, i64 6
  %overlap = load i16, ptr %middle, align 2
  %next = getelementptr inbounds i8, ptr @buffer, i64 8
  %adjacent = load i32, ptr %next, align 4
  %first = load i8, ptr @buffer, align 1
  %last = getelementptr inbounds i8, ptr @buffer, i64 12
  %byte = load i8, ptr %last, align 1
  ret ptr null
}
