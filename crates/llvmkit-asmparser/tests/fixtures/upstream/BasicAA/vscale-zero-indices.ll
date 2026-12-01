; CHECK-LABEL: gep_alloca_const_offset_4
; CHECK-DAG:  MustAlias:    <vscale x 4 x i32>* %alloc, <vscale x 4 x i32>* %gep1
; CHECK-DAG:  MustAlias:    <vscale x 4 x i32>* %alloc, i32* %gep2
; CHECK-DAG:  MustAlias:    <vscale x 4 x i32>* %gep1, i32* %gep2
define void @gep_alloca_const_offset_4() {
  %alloc = alloca <vscale x 4 x i32>
  %gep1 = getelementptr <vscale x 4 x i32>, ptr %alloc, i64 0
  %gep2 = getelementptr <vscale x 4 x i32>, ptr %alloc, i64 0, i64 0
  load <vscale x 4 x i32>, ptr %alloc
  load <vscale x 4 x i32>, ptr %gep1
  load i32, ptr %gep2
  ret void
}
