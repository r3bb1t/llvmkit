    define void @f(ptr %p) {
      %L1 = load i64, ptr %p
      %p.i8 = bitcast ptr %p to ptr
      %q = getelementptr i8,  ptr %p.i8, i32 1
      %L2 = load i8, ptr %q
      ret void
    }
