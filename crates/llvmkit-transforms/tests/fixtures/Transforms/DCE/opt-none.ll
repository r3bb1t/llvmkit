define void @f(i32 %x) noinline optnone {
entry:
  %dead = add i32 %x, 1
  ret void
}
