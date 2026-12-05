; ModuleID = 'clone-loop'
source_filename = "clone-loop.c"

define i32 @main(i32 noundef %argc, ptr %argv) !dbg !6 {
entry:
  %choose_clone = trunc i32 %argc to i1
  br i1 %choose_clone, label %header.clone, label %header, !dbg !8

header:                                           ; preds = %entry, %body
  %counter = phi i32 [ %argc, %entry ], [ %next, %body ]
  br label %body, !dbg !8

body:                                             ; preds = %header
  %next = add i32 %counter, 1, !dbg !8
  #dbg_value(i32 %next, !7, !DIExpression(), !8)
  %again = icmp ult i32 %next, 4, !dbg !8
  br i1 %again, label %header, label %exit, !dbg !8

exit:                                             ; preds = %body.clone, %body
  %result = phi i32 [ %next, %body ], [ %next.clone, %body.clone ]
  ret i32 %result, !dbg !8

header.clone:                                     ; preds = %entry, %body.clone
  %counter.clone = phi i32 [ %argc, %entry ], [ %next.clone, %body.clone ]
  br label %body.clone, !dbg !8

body.clone:                                       ; preds = %header.clone
  %next.clone = add i32 %counter.clone, 1, !dbg !8
  #dbg_value(i32 %next.clone, !7, !DIExpression(), !8)
  %again.clone = icmp ult i32 %next.clone, 4, !dbg !8
  br i1 %again.clone, label %header.clone, label %exit, !dbg !8
}

!llvm.dbg.cu = !{!1}
!llvm.module.flags = !{!2}

!0 = !DIFile(filename: "clone-loop.c", directory: ".")
!1 = distinct !DICompileUnit(language: 2, file: !0, emissionKind: 1)
!2 = !{i32 2, !"Debug Info Version", i32 3}
!3 = !DIBasicType(name: "int", size: 32, encoding: 5)
!4 = !{!3, !3, null}
!5 = !DISubroutineType(types: !4)
!6 = distinct !DISubprogram(name: "main", scope: !0, file: !0, line: 1, type: !5, scopeLine: 1, spFlags: DISPFlagDefinition, unit: !1)
!7 = !DILocalVariable(name: "next", scope: !6, file: !0, line: 2, type: !3)
!8 = !DILocation(line: 2, scope: !6)
