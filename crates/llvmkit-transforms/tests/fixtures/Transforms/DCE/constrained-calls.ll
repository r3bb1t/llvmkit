declare float @llvm.experimental.constrained.fdiv.f32(float, float, metadata, metadata)

define void @constrained_calls(float %left, float %right) strictfp {
  %ignore = call float @llvm.experimental.constrained.fdiv.f32(float %left, float %right, metadata !"round.dynamic", metadata !"fpexcept.ignore") strictfp
  %maytrap = call float @llvm.experimental.constrained.fdiv.f32(float %left, float %right, metadata !"round.dynamic", metadata !"fpexcept.maytrap") strictfp
  %strict = call float @llvm.experimental.constrained.fdiv.f32(float %left, float %right, metadata !"round.dynamic", metadata !"fpexcept.strict") strictfp
  ret void
}
