pub fn copy_line(dst: &mut [u8], src: &[u8]) -> u64 {
    let r = src.iter().rposition(|&b| b != b' ' && b != b'\t').map_or(0, |i| i + 1);
    dst[..r].copy_from_slice(&src[..r]);
    dst[r..].fill(0);
    r as u64
}
