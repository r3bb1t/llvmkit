; ModuleID = '<string>'
source_filename = "clone_loop_region.c"

define i32 @main(i32 noundef %argc, ptr %argv) !dbg !0 {
entry:
  %select = trunc i32 %argc to i1
  br i1 %select, label %header.clone, label %header, !dbg !1

header:                                           ; preds = %entry, %body
  %counter = phi i32 [ %argc, %entry ], [ %next, %body ]
  br label %body, !dbg !1

body:                                             ; preds = %header
  %next = add i32 %counter, 1, !dbg !1
  #dbg_value(i32 %next, !2, !DIExpression(), !1)
  %again = icmp ult i32 %next, 4, !dbg !1
  br i1 %again, label %header, label %exit, !dbg !1

exit:                                             ; preds = %body.clone, %body
  %result = phi i32 [ %next, %body ], [ %next.clone, %body.clone ]
  ret i32 %result, !dbg !1

header.clone:                                     ; preds = %entry, %body.clone
  %counter.clone = phi i32 [ %argc, %entry ], [ %next.clone, %body.clone ]
  br label %body.clone, !dbg !1

body.clone:                                       ; preds = %header.clone
  %next.clone = add i32 %counter.clone, 1, !dbg !1
  #dbg_value(i32 %next.clone, !2, !DIExpression(), !1)
  %again.clone = icmp ult i32 %next.clone, 4, !dbg !1
  br i1 %again.clone, label %header.clone, label %exit, !dbg !1
}

!llvm.dbg.cu = !{!3}
!llvm.module.flags = !{!4}

!0 = distinct !DISubprogram(name: "main", scope: !5, file: !5, line: 1, type: !8, scopeLine: 1, spFlags: DISPFlagDefinition, unit: !3)
!1 = !DILocation(line: 2, column: 1, scope: !0)
!2 = !DILocalVariable(name: "next", scope: !0, file: !5, line: 2, type: !6)
!3 = distinct !DICompileUnit(language: DW_LANG_C, file: !5, producer: "demo", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug)
!4 = !{i32 2, !"Debug Info Version", i32 3}
!5 = !DIFile(filename: "clone_loop_region.c", directory: "/")
!6 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!7 = !{!6, !6, null}
!8 = !DISubroutineType(types: !7)
