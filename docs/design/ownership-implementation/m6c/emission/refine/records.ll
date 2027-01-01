define i64 @update(i64 %x, i64 %y) {
entry:
  %v0 = alloca [4 x { { i32, i64 }, [4 x i64] }], align 1
  %v1 = and i64 %y, 3
  %v2 = getelementptr [4 x { { i32, i64 }, [4 x i64] }], ptr %v0, i32 0, i64 %v1
  %v3 = getelementptr { { i32, i64 }, [4 x i64] }, ptr %v2, i32 0, i32 0, i32 1
  store i64 %x, ptr %v3, align 1
  %v5 = load i64, ptr %v3, align 1
  %v6 = add i64 %v5, 4
  store i64 %v6, ptr %v3, align 1
  %v8 = getelementptr { { i32, i64 }, [4 x i64] }, ptr %v2, i32 0, i32 1
  %v9 = getelementptr [4 x i64], ptr %v8, i32 0, i64 %v1
  store i64 %v6, ptr %v9, align 1
  %v11 = load i64, ptr %v9, align 1
  ret i64 %v11
}
