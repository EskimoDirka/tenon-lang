pub fn find_crlf(buf: &[u8]) -> u64 {
    for i in 1..buf.len() {
        if buf[i - 1] == 13 && buf[i] == 10 {
            return i as u64 - 1;
        }
    }
    u64::MAX
}
