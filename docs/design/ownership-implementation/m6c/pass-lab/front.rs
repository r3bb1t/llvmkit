#![forbid(unsafe_code)]
#![no_std]
#![crate_type="lib"]
pub fn mix(mut x:u64, y:u64)->u64 {
    for i in 0..(y&127) {
        x = x.rotate_left(11).wrapping_add(y^i).wrapping_mul(1234567);
    }
    x
}
pub fn filter(x:u64,y:u64)->u64{
    if x<y { x.count_ones() as u64 } else {x.wrapping_mul(y) ^ (x>>3)}
}
