define i32 @"lane"(<4 x i32> %p0, <4 x i32> %p1, i32 %p2) {
  %t0 = add <4 x i32> %p0, %p1
  %t1 = extractelement <4 x i32> %t0, i32 %p2
  ret i32 %t1
}
define <vscale x 8 x i1> @"scalable"(<vscale x 8 x i37> %p0, <vscale x 8 x i37> %p1) {
  %t0 = icmp eq <vscale x 8 x i37> %p0, %p1
  ret <vscale x 8 x i1> %t0
}
define float @"plus"(float %p0, float %p1) {
  %t0 = fadd float %p0, %p1
  ret float %t0
}
declare half @"half"(double %p0)
declare fp128 @"bfloat"(bfloat %p0)
declare ppc_fp128 @"ext"(x86_fp80 %p0)
