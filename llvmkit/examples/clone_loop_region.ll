source_filename = "clone_loop_region.c"

define i32 @main(i32 noundef %argc, ptr %argv) !dbg !4 {
entry:
  %select = trunc i32 %argc to i1
  br label %header, !dbg !8
header:
  %counter = phi i32 [ %argc, %entry ], [ %next, %body ]
  br label %body, !dbg !8
body:
  %next = add i32 %counter, 1, !dbg !8
  #dbg_value(i32 %next, !7, !DIExpression(), !8)
  %again = icmp ult i32 %next, 4, !dbg !8
  br i1 %again, label %header, label %exit, !dbg !8
exit:
  %result = phi i32 [ %next, %body ]
  ret i32 %result, !dbg !8
}

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!6}
!0 = distinct !DICompileUnit(language: DW_LANG_C, file: !1, producer: "demo", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug)
!1 = !DIFile(filename: "clone_loop_region.c", directory: "/")
!2 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!3 = !DISubroutineType(types: !5)
!4 = distinct !DISubprogram(name: "main", scope: !1, file: !1, line: 1, type: !3, scopeLine: 1, spFlags: DISPFlagDefinition, unit: !0)
!5 = !{!2, !2, null}
!6 = !{i32 2, !"Debug Info Version", i32 3}
!7 = !DILocalVariable(name: "next", scope: !4, file: !1, line: 2, type: !2)
!8 = !DILocation(line: 2, column: 1, scope: !4)
