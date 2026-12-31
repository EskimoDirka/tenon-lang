//! What the runner does when the system has no process to give.
use std::io::Error;
use tenon::native::patient;

/// Fail `n` times with `code`, then give 7. Returns the answer and how often it was asked.
fn after(n: usize, code: i32) -> (Result<i32, Option<i32>>, usize) {
    let mut asked = 0;
    let x = patient(|| {
        asked += 1;
        if asked > n { Ok(7) } else { Err(Error::from_raw_os_error(code)) }
    });
    (x.map_err(|e| e.raw_os_error()), asked)
}

#[test]
fn a_short_lack_is_waited_out() {
    assert_eq!(after(0, libc::EAGAIN), (Ok(7), 1));
    assert_eq!(after(2, libc::EAGAIN), (Ok(7), 3));
    assert_eq!(after(2, libc::ENOMEM), (Ok(7), 3));
}

#[test]
fn a_lasting_lack_and_other_errors_are_reported() {
    assert_eq!(after(1000, libc::EAGAIN), (Err(Some(libc::EAGAIN)), 51));
    assert_eq!(after(1, libc::ENOSYS), (Err(Some(libc::ENOSYS)), 1));
}
