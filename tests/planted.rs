//! The planted bugs in `evidence/` test our tests. Each must still fit the code of today.
#[test]
fn planted_bugs_still_fit() {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/planted.py");
    let out = std::process::Command::new("python3").args(["-B", script]).output().expect("python3 is needed for this test");
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
