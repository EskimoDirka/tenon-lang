pub fn add192(r: &mut [u64; 3], a: &[u64; 3], b: &[u64; 3]) -> u64 {
    let mut c = 0u128;
    for i in 0..3 {
        c += a[i] as u128 + b[i] as u128;
        r[i] = c as u64;
        c >>= 64;
    }
    c as u64
}
