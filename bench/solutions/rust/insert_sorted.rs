pub fn insert_sorted(a: &mut [u8], len: u64, v: u8) -> u64 {
    let len = len as usize;
    if len == a.len() {
        return u64::MAX;
    }
    let at = a[..len].partition_point(|&x| x <= v);
    a.copy_within(at..len, at + 1);
    a[at] = v;
    at as u64
}
