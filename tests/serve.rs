//! `tenon serve`: remembered answers change how long a check takes, never what it says.
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tenon::serve::{answered, question};
use tenon::solve::Verdict;

const RIGHT: &str = include_str!("../programs/parse_u64.tn");

/// A directory for a server of its own, which ends with the test.
struct Run(PathBuf);
impl Run {
    fn new(name: &str) -> Run {
        let d = std::env::temp_dir().join(format!("tenon-serve-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let r = Run(d);
        r.open_to(0o700);
        r
    }
    fn open_to(&self, mode: u32) {
        std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    fn tenon(&self, args: &[&str]) -> String {
        let o = Command::new(env!("CARGO_BIN_EXE_tenon")).args(args).env("TENON_RUN", &self.0).output().unwrap();
        String::from_utf8(o.stdout).unwrap()
    }
    /// The report without what a server may change, whether one was used, and the
    /// numbers of questions and of remembered ones.
    fn check(&self, text: &str) -> (String, bool, u64, u64) {
        // Not in the directory of the server, so that both can be looked at alone.
        let f = self.0.with_extension("tn");
        std::fs::write(&f, text).unwrap();
        let out = self.tenon(&["check", f.to_str().unwrap(), "--stats"]);
        let _ = std::fs::remove_file(&f);
        let num = |n: &str| out.split(&format!("\"{n}\":")).nth(1).unwrap().split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap();
        let report = out.split(",\"stats\":").next().unwrap().replace("\"tenon-serve\",", "");
        (report, out.contains("\"tenon-serve\""), num("queries"), num("remembered"))
    }
    /// Where the server listens. It must have been started once.
    fn place(&self) -> PathBuf {
        self.tenon(&["serve"]);
        let at = std::fs::read_dir(&self.0).unwrap().next().unwrap().unwrap().path();
        self.tenon(&["serve", "--stop"]);
        at
    }
}
impl Drop for Run {
    fn drop(&mut self) {
        self.open_to(0o700);
        self.tenon(&["serve", "--stop"]);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wrong() -> [String; 3] {
    let change = |from: &str, to: &str| {
        assert!(RIGHT.contains(from));
        RIGHT.replacen(from, to, 1)
    };
    [change("  jb @next", "  jbe @next"), change("  cmp rcx, r9\n  ja @done", "  cmp rcx, r9\n  jae @done"), change("  cmp r8, 9", "  cmp r8, 10")]
}

#[test]
fn reports_are_the_same_with_a_server() {
    let r = Run::new("same");
    let all: Vec<String> = [RIGHT.to_string()].into_iter().chain(wrong()).collect();
    let alone: Vec<_> = all.iter().map(|t| r.check(t)).collect();
    assert!(alone[0].0.starts_with("{\"v\":1,\"ok\":true"), "{}", alone[0].0);
    assert!(alone.iter().all(|a| !a.1 && a.3 == 0));
    assert!(alone[1..].iter().all(|a| a.0.starts_with("{\"v\":1,\"ok\":false")));
    assert!(r.tenon(&["serve"]).contains("\"started\":true"));
    assert!(r.tenon(&["serve"]).contains("\"started\":false"));
    for again in [false, true] {
        for (t, a) in all.iter().zip(&alone) {
            let (report, served, queries, remembered) = r.check(t);
            assert!(served && report == a.0, "{report}\n{}", a.0);
            // A failed claim ends other parts, so the number of questions varies a little.
            assert!(if again { remembered * 10 >= queries * 9 } else { remembered < queries }, "{remembered} of {queries}");
        }
    }
    assert!(r.tenon(&["serve", "--stop"]).contains("\"stopped\":true"));
    assert!(r.tenon(&["serve", "--stop"]).contains("\"stopped\":false"));
    assert!(!r.check(RIGHT).1);
}

/// What `build` writes rests on nothing that was remembered.
#[test]
fn build_never_asks_the_server() {
    let r = Run::new("build");
    r.tenon(&["serve"]);
    let f = r.0.with_extension("tn");
    std::fs::write(&f, RIGHT).unwrap();
    let out = r.0.with_extension("out");
    let report = r.tenon(&["build", f.to_str().unwrap(), out.to_str().unwrap()]);
    assert!(report.contains("\"ok\":true") && report.contains("bitwuzla") && !report.contains("tenon-serve"), "{report}");
    for x in [f, out.with_extension("out.s"), out.with_extension("out.h")] {
        let _ = std::fs::remove_file(x);
    }
}

fn frame(part: &[u8]) -> Vec<u8> {
    [&(part.len() as u64).to_le_bytes(), part].concat()
}
/// A server that gives `say` to every question. Counts the questions.
fn fake(at: &Path, say: Vec<u8>) -> Arc<AtomicUsize> {
    let _ = std::fs::remove_file(at);
    let (door, n) = (UnixListener::bind(at).unwrap(), Arc::new(AtomicUsize::new(0)));
    let count = n.clone();
    std::thread::spawn(move || {
        for mut c in door.incoming().flatten() {
            let (say, count) = (say.clone(), count.clone());
            std::thread::spawn(move || loop {
                for _ in 0..2 {
                    let mut len = [0; 8];
                    if c.read_exact(&mut len).is_err() {
                        return;
                    }
                    std::io::copy(&mut (&mut c).take(u64::from_le_bytes(len)), &mut std::io::sink()).unwrap();
                }
                count.fetch_add(1, Ordering::Relaxed);
                if c.write_all(&say).is_err() || say.is_empty() {
                    return;
                }
            });
        }
    });
    n
}

/// Answers of one build of Tenon are never given to another.
#[test]
fn every_build_has_its_own_server() {
    let r = Run::new("builds");
    r.tenon(&["serve"]);
    let other = r.0.with_extension("exe");
    let mut text = std::fs::read(env!("CARGO_BIN_EXE_tenon")).unwrap();
    text.push(0);
    std::fs::write(&other, text).unwrap();
    std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o700)).unwrap();
    let ask = |how: &[&str]| String::from_utf8(Command::new(&other).args(how).env("TENON_RUN", &r.0).output().unwrap().stdout).unwrap();
    assert!(ask(&["serve", "--stop"]).contains("\"stopped\":false"));
    assert!(ask(&["serve"]).contains("\"started\":true"));
    assert!(ask(&["serve", "--stop"]).contains("\"stopped\":true"));
    let _ = std::fs::remove_file(other);
}

/// Without a clear answer, the check asks a solver of its own.
#[test]
fn a_broken_server_is_left_alone() {
    let r = Run::new("broken");
    let at = r.place();
    let [bad, ..] = wrong();
    let alone = [r.check(RIGHT), r.check(&bad)].map(|x| x.0);
    for say in [vec![], frame(b""), frame(b"x\0"), frame(b"p\0more"), frame(b"r\0short"), u64::MAX.to_le_bytes().to_vec()] {
        let n = fake(&at, say.clone());
        for (t, a) in [RIGHT, &bad].iter().zip(&alone) {
            let got = r.check(t);
            assert!(got.1 && got.0 == *a, "{say:?}: {}", got.0);
        }
        assert!(n.load(Ordering::Relaxed) > 0);
    }
}

/// Anybody can put a server into a directory that is open to all. So it is not used:
/// this one calls everything proved.
#[test]
fn a_server_in_an_open_directory_is_not_asked() {
    let r = Run::new("open");
    let at = r.place();
    let n = fake(&at, frame(b"p\0"));
    let [bad, ..] = wrong();
    r.open_to(0o777);
    let got = r.check(&bad);
    assert!(!got.1 && got.0.starts_with("{\"v\":1,\"ok\":false"), "{}", got.0);
    assert_eq!(n.load(Ordering::Relaxed), 0);
    // The same directory, closed: this shows that the test would notice.
    r.open_to(0o700);
    assert!(r.check(&bad).1 && n.load(Ordering::Relaxed) > 0);
}

#[test]
fn answers_are_read_exactly() {
    let read = |m: &[u8], n: usize| answered(&mut &frame(m)[..], n);
    let two = [&b"r\x01"[..], &7u64.to_le_bytes(), &u64::MAX.to_le_bytes()].concat();
    assert_eq!(read(b"p\0", 0).unwrap(), (Verdict::Proved, false));
    assert_eq!(read(&two, 2).unwrap(), (Verdict::Refuted(vec![7, u64::MAX]), true));
    assert_eq!(read(b"u\0why", 0).unwrap(), (Verdict::Unknown("why".into()), false));
    assert!(read(&two, 1).is_err() && read(&two, 3).is_err() && read(b"p", 0).is_err() && read(b"P\0", 0).is_err());
    assert!(answered(&mut &frame(b"u\0why")[..10], 0).is_err());
    // The text and the values asked for cannot run into each other.
    assert_ne!(question("ab", &["c".into()]), question("a", &["bc".into()]));
}
