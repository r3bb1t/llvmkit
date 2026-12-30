define i64 @trace(i64 %v0) {
b0:
  %v1 = add i64 %v0, %v0
  %v2 = icmp sgt i64 %v0, 0
  br i1 %v2, label %b3, label %b4
b3:
  %v6 = add i64 %v0, %v1
  %v7 = add i64 %v6, %v1
  %v8 = icmp sgt i64 %v7, 0
  %v9 = add i64 %v7, %v1
  %v10 = icmp sgt i64 %v9, 0
  ret i64 %v9
b4:
  %v11 = add i64 %v6, %v1
  %v12 = icmp sgt i64 %v11, 0
  %v13 = add i64 %v11, %v1
  %v14 = icmp sgt i64 %v13, 0
  ret i64 %v13
}
