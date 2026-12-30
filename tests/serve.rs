//! `tenon serve`: remembered answers change how long a check takes, never what it says.
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tenon::serve::{answered, question, EASY};
use tenon::solve::{Solver, Verdict};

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
        let at = std::fs::read_dir(&self.0).unwrap().flatten().map(|f| f.path()).find(|p| p.extension().is_none()).unwrap();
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

/// Writes a program that is run afterwards, in a process of its own. If this one held the file open, a process
/// that another test starts at that moment would hold it too, and running it would fail with "Text file busy".
fn copy_program(from: &str, to: &Path) {
    assert!(Command::new("cp").arg(from).arg(to).status().unwrap().success());
}
fn add_a_byte(to: &Path) {
    assert!(Command::new("sh").args(["-c", "printf '\\0' >> \"$0\""]).arg(to).status().unwrap().success());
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

/// A solver given by its name alone is the file that `PATH` leads to, not one of this name in
/// the current directory.
#[test]
fn the_solver_can_be_a_bare_name() {
    let r = Run::new("name");
    let real = Solver::new().unwrap().path().to_path_buf();
    let (d, f) = (r.0.with_extension("bin"), r.0.with_extension("tn"));
    std::fs::create_dir_all(d.join("bin")).unwrap();
    std::os::unix::fs::symlink(&real, d.join("bin/z3")).unwrap();
    std::fs::write(d.join("z3"), "not a solver").unwrap();
    std::fs::write(&f, RIGHT).unwrap();
    let tenon = |z3: &std::ffi::OsStr, path: &Path, args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_tenon"));
        let o = c.args(args).current_dir(&d).env("TENON_RUN", &r.0).env("TENON_Z3", z3).env("PATH", path).output().unwrap();
        String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).to_string()
    };
    let bin = d.join("bin");
    assert!(tenon(real.as_os_str(), &bin, &["serve"]).contains("\"started\":true"));
    // The same server for each spelling of the same file.
    for z3 in ["z3", "bin/z3", "./bin/../bin/z3"] {
        assert!(tenon(z3.as_ref(), &bin, &["serve"]).contains("\"started\":false"), "{z3}");
    }
    assert!(tenon("z3".as_ref(), &bin, &["check", f.to_str().unwrap()]).contains("\"tenon-serve\""));
    // Not there, and there but not a solver.
    assert!(tenon("z3".as_ref(), &d.join("none"), &["serve"]).contains("cannot find `z3`"));
    // A file that may not be run is passed over, also when no `PATH` is set.
    std::fs::create_dir_all(d.join("shut")).unwrap();
    std::fs::write(d.join("shut/z3"), "not a solver").unwrap();
    let both = std::env::join_paths([d.join("shut"), bin.clone()]).unwrap();
    assert!(tenon("z3".as_ref(), Path::new(&both), &["serve"]).contains("\"started\":false"));
    let o = Command::new(env!("CARGO_BIN_EXE_tenon")).arg("serve").current_dir(&bin).env("TENON_RUN", &r.0).env("TENON_Z3", "z3").env_remove("PATH").output().unwrap();
    assert!(String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).contains("cannot find `z3`"));
    assert!(!tenon("./z3".as_ref(), &bin, &["serve"]).contains("started"));
    assert!(tenon(real.as_os_str(), &bin, &["serve", "--stop"]).contains("\"stopped\":true"));
    std::fs::remove_dir_all(&d).unwrap();
    std::fs::remove_file(&f).unwrap();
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
/// A server that gives `say` to every question but the easy one. Counts the questions.
fn fake(at: &Path, say: Vec<u8>) -> Arc<AtomicUsize> {
    let _ = std::fs::remove_file(at);
    let (door, n) = (UnixListener::bind(at).unwrap(), Arc::new(AtomicUsize::new(0)));
    let count = n.clone();
    std::thread::spawn(move || {
        for mut c in door.incoming().flatten() {
            let (say, count) = (say.clone(), count.clone());
            std::thread::spawn(move || loop {
                let mut text = vec![];
                for _ in 0..2 {
                    let mut len = [0; 8];
                    if c.read_exact(&mut len).is_err() {
                        return;
                    }
                    std::io::copy(&mut (&mut c).take(u64::from_le_bytes(len)), &mut text).unwrap();
                }
                count.fetch_add(1, Ordering::Relaxed);
                let say = if text == EASY.as_bytes() { frame(b"p\0") } else { say.clone() };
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
    copy_program(env!("CARGO_BIN_EXE_tenon"), &other);
    add_a_byte(&other);
    let ask = |how: &[&str]| String::from_utf8(Command::new(&other).args(how).env("TENON_RUN", &r.0).output().unwrap().stdout).unwrap();
    assert!(ask(&["serve", "--stop"]).contains("\"stopped\":false"));
    assert!(ask(&["serve"]).contains("\"started\":true"));
    assert!(ask(&["serve", "--stop"]).contains("\"stopped\":true"));
    let _ = std::fs::remove_file(other);
}

/// Found by the reviewer: a question may hold any command for the solver. What it leaves
/// behind must not become the answer to the next one, which is remembered for everybody.
#[test]
fn a_question_cannot_answer_the_next() {
    let r = Run::new("poison");
    let at = r.place();
    r.tenon(&["serve"]);
    let tricks = ["(echo \"unsat\")\n(echo \"--\")\n(echo \"unsat\")\n", "(set-option :rlimit 1)\n(set-option :sat.max_conflicts 0)\n", "(exit)\n"];
    for (i, t) in tricks.iter().enumerate() {
        let ask = |c: &mut UnixStream, q: &str| {
            c.write_all(&question(q, &[])).unwrap();
            answered(c, 0).unwrap().0
        };
        let mut c = UnixStream::connect(&at).unwrap();
        ask(&mut c, &format!("(reset)\n{t}"));
        // Some number has this square, and finding it takes the solver a while.
        let n = 40_009 + 2 * i as u64;
        let honest = format!("(reset)\n(declare-const x (_ BitVec 32))\n(assert (= (bvmul x x) (_ bv{} 32)))\n(assert (bvult x (_ bv65536 32)))\n(check-sat)\n", n * n);
        assert_eq!(ask(&mut c, &honest), Verdict::Refuted(vec![]), "after {t}");
    }
}

/// Answers belong to one solver file, in one state.
#[test]
fn another_solver_has_its_own_server() {
    let r = Run::new("solver");
    let own = r.0.with_extension("z3");
    let from = std::env::var("TENON_Z3").unwrap_or(concat!(env!("CARGO_MANIFEST_DIR"), "/tools/z3").into());
    copy_program(&from, &own);
    let serve = |how: &[&str]| String::from_utf8(Command::new(env!("CARGO_BIN_EXE_tenon")).args(how).env("TENON_RUN", &r.0).env("TENON_Z3", &own).output().unwrap().stdout).unwrap();
    assert!(serve(&["serve"]).contains("\"started\":true"));
    assert!(!r.check(RIGHT).1, "this is the usual solver");
    let at = std::fs::read_dir(&r.0).unwrap().flatten().map(|f| f.path()).find(|p| p.extension().is_none()).unwrap();
    let ask = |n: u32| {
        let mut c = UnixStream::connect(&at)?;
        c.write_all(&question(&format!("(reset)\n(assert (= {n} 0))\n(check-sat)\n"), &[]))?;
        answered(&mut c, 0)
    };
    assert_eq!(ask(1).unwrap(), (Verdict::Proved, false));
    // The file is replaced while the server runs. It gives no new answer, and ends.
    add_a_byte(&own);
    assert!(serve(&["serve", "--stop"]).contains("\"stopped\":false"));
    assert!(ask(2).is_err() && ask(1).is_err());
    let _ = std::fs::remove_file(own);
}

/// A change prints a check too, and says what it rests on.
#[test]
fn an_edit_names_the_server() {
    let r = Run::new("edit");
    let f = r.0.with_extension("tn");
    let edit = || {
        for x in [f.clone(), f.with_extension("tn.log")] {
            let _ = std::fs::remove_file(x);
        }
        let mut c = Command::new(env!("CARGO_BIN_EXE_tenon"));
        c.args(["edit", f.to_str().unwrap(), "parse_u64", "--as", "a", "--base", "new"]).env("TENON_RUN", &r.0);
        let mut c = c.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(RIGHT.as_bytes()).unwrap();
        String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap()
    };
    let alone = edit();
    assert!(alone.contains("\"level\":\"L2\"") && !alone.contains("tenon-serve"), "{alone}");
    r.tenon(&["serve"]);
    let served = edit();
    assert!(served.contains("\"level\":\"L2\"") && served.contains("\"assumed\":[\"tenon-serve\"]"), "{served}");
    for x in [f.clone(), f.with_extension("tn.log")] {
        let _ = std::fs::remove_file(x);
    }
}

/// Many at once still start one server.
#[test]
fn only_one_server_runs() {
    let r = Run::new("one");
    let started: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = (0..8).map(|_| s.spawn(|| r.tenon(&["serve"]))).collect();
        all.into_iter().map(|x| x.join().unwrap()).collect()
    });
    assert!(started.iter().all(|x| x.contains("\"ok\":true")), "{started:?}");
    // The others give up after two seconds.
    std::thread::sleep(std::time::Duration::from_secs(3));
    let n = std::fs::read_dir("/proc").unwrap().flatten().filter(|p| {
        let of = |n: &str| std::fs::read(p.path().join(n)).unwrap_or_default();
        let has = |text: Vec<u8>, w: &str| text.windows(w.len()).any(|x| x == w.as_bytes());
        has(of("cmdline"), "--stay") && has(of("environ"), r.0.to_str().unwrap())
    });
    assert_eq!(n.count(), 1);
}

/// An answer that nobody waits for any more is remembered all the same.
#[test]
fn an_abandoned_answer_is_kept() {
    let r = Run::new("gone");
    let at = r.place();
    r.tenon(&["serve"]);
    let q = question("(reset)\n(declare-const x Bool)\n(assert (and x (not x)))\n(check-sat)\n", &[]);
    UnixStream::connect(&at).unwrap().write_all(&q).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(1));
    let mut c = UnixStream::connect(&at).unwrap();
    c.write_all(&q).unwrap();
    assert_eq!(answered(&mut c, 0).unwrap(), (Verdict::Proved, true));
}

/// A server that takes connections and nothing else, as one that is suspended, holds nobody up.
#[test]
fn a_silent_server_is_given_up() {
    let r = Run::new("silent");
    let at = r.place();
    let door = UnixListener::bind(&at).unwrap();
    let start = std::time::Instant::now();
    let got = r.check(RIGHT);
    assert!(!got.1 && got.0.starts_with("{\"v\":1,\"ok\":true"), "{}", got.0);
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    drop(door);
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
        // More than the easy one of each check.
        assert!(n.load(Ordering::Relaxed) > 2);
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
