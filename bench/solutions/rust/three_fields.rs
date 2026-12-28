pub fn three_fields(a: &mut [u8; 255], b: &mut [u8; 255], c: &mut [u8; 255], msg: &[u8]) -> u64 {
    fn field(m: &[u8]) -> Option<(&[u8], &[u8])> {
        let (&n, rest) = m.split_first()?;
        (rest.len() >= n as usize).then(|| rest.split_at(n as usize))
    }
    let Some((x, rest)) = field(msg) else { return u64::MAX };
    let Some((y, rest)) = field(rest) else { return u64::MAX };
    let Some((z, [])) = field(rest) else { return u64::MAX };
    a[..x.len()].copy_from_slice(x);
    b[..y.len()].copy_from_slice(y);
    c[..z.len()].copy_from_slice(z);
    x.len() as u64 + 256 * y.len() as u64 + 65536 * z.len() as u64
}
