pub fn delete_range(buf: &mut [u8], len: u64, pos: u64, k: u64) -> u64 {
    if len > buf.len() as u64 || pos > len || k > len - pos {
        return u64::MAX;
    }
    let (len, pos, k) = (len as usize, pos as usize, k as usize);
    buf.copy_within(pos + k..len, pos);
    buf[len - k..len].fill(0);
    (len - k) as u64
}
