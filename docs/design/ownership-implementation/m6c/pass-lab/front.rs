#![forbid(unsafe_code)]
#![no_std]
#![crate_type="lib"]
pub fn mix(mut x:u64, y:u64)->u64 {
    let mut i=0u64;while i<(y&127) {
        x = (x ^ (x>>11)).wrapping_add(y^i).wrapping_mul(1234567); i=i.wrapping_add(1);
    }
    x
}
pub fn filter(x:u64,y:u64)->u64{
    if x<y { x.wrapping_mul(151) ^ (y>>7) } else {x.wrapping_mul(y) ^ (x>>3)}
}
