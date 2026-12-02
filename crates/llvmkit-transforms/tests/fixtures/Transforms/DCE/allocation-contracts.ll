declare ptr @allocate() allockind("alloc")
declare void @release(ptr allocptr) willreturn allockind("free")

define void @allocation_contracts(ptr %keep, ptr %allocate_indirect, ptr %release_indirect) {
  %allocation = call ptr @allocate()
  %allocation_indirect = call ptr %allocate_indirect() allockind("alloc")
  call void @release(ptr null)
  call void @release(ptr undef)
  call void @release(ptr poison)
  call void %release_indirect(ptr allocptr null) willreturn allockind("free")
  call void @release(ptr %keep)
  ret void
}
