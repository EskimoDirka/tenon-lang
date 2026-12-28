pub fn insert_byte(buf: &mut [u8], len: u64, pos: u64, v: u8) -> u64 {
    if len >= buf.len() as u64 || pos > len {
        return u64::MAX;
    }
    buf.copy_within(pos as usize..len as usize, pos as usize + 1);
    buf[pos as usize] = v;
    len + 1
}
