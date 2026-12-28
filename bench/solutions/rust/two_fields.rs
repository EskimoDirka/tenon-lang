pub fn two_fields(a: &mut [u8; 255], b: &mut [u8; 255], msg: &[u8]) -> u64 {
    fn field(m: &[u8]) -> Option<(&[u8], &[u8])> {
        let (&n, rest) = m.split_first()?;
        (rest.len() >= n as usize).then(|| rest.split_at(n as usize))
    }
    let Some((x, rest)) = field(msg) else { return u64::MAX };
    let Some((y, [])) = field(rest) else { return u64::MAX };
    a[..x.len()].copy_from_slice(x);
    b[..y.len()].copy_from_slice(y);
    x.len() as u64 + 256 * y.len() as u64
}
