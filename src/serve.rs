//! `tenon serve`: solver processes that keep running, and the answers they gave, in memory.
//!
//! TRUSTED for `check` and the edit commands, never for `build`. A client sends a question as
//! the whole text for the solver, and nothing it sends can become an answer.
use crate::solve::{Answers, Question, Solver, Verdict};
use sha2::{Digest, Sha256};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Without a question for this long, the server ends.
const IDLE: Duration = Duration::from_secs(4 * 3600);
/// Bytes of questions that are remembered. When it is full, it starts again from nothing.
const FULL: usize = 1 << 30;

fn no(m: &str) -> Error {
    Error::other(m)
}

/// Where the server of this very program listens for this user. Another build of Tenon has
/// another place, so its answers are never mixed with ours. `TENON_RUN` names another directory.
pub fn place() -> Result<PathBuf> {
    // SAFETY: `geteuid` has no conditions and cannot fail.
    let me = unsafe { libc::geteuid() };
    let dir = std::env::var_os("TENON_RUN").map_or_else(|| PathBuf::from(format!("/tmp/tenon-{me}")), PathBuf::from);
    match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    // Nobody else may put a server there.
    let d = std::fs::symlink_metadata(&dir)?;
    if !d.is_dir() || d.uid() != me || d.mode() & 0o077 != 0 {
        return Err(no("the directory for the server belongs to others or is open to them"));
    }
    let own = Sha256::digest(std::fs::read(std::env::current_exe()?)?);
    Ok(dir.join(own.iter().take(16).map(|b| format!("{b:02x}")).collect::<String>()))
}

fn put(to: &mut Vec<u8>, part: &[u8]) {
    to.extend((part.len() as u64).to_le_bytes());
    to.extend(part);
}
fn get(from: &mut impl Read) -> Result<Vec<u8>> {
    let mut n = [0; 8];
    from.read_exact(&mut n)?;
    let n = u64::from_le_bytes(n);
    if n > FULL as u64 {
        return Err(no("too long"));
    }
    let mut part = vec![];
    match from.take(n).read_to_end(&mut part)? as u64 == n {
        true => Ok(part),
        false => Err(no("cut off")),
    }
}
fn text(part: Vec<u8>) -> Result<String> {
    String::from_utf8(part).map_err(|_| no("not text"))
}

/// The question for the server: the text for the solver, then the values asked for, one a line.
pub fn question(q: &str, names: &[String]) -> Vec<u8> {
    let mut m = vec![];
    put(&mut m, q.as_bytes());
    put(&mut m, names.join("\n").as_bytes());
    m
}
fn asked(from: &mut impl Read) -> Result<Question> {
    let q = text(get(from)?)?;
    let names = text(get(from)?)?;
    Ok((q, names.lines().map(String::from).collect()))
}
fn answer(v: &Verdict, known: bool) -> Vec<u8> {
    let (kind, rest) = match v {
        Verdict::Proved => (b'p', vec![]),
        Verdict::Refuted(vals) => (b'r', vals.iter().flat_map(|v| v.to_le_bytes()).collect()),
        Verdict::Unknown(why) => (b'u', why.clone().into_bytes()),
    };
    let mut m = vec![];
    put(&mut m, &[&[kind, known as u8], &rest[..]].concat());
    m
}
/// The answer, and whether the server had it already. `n` values were asked for.
pub fn answered(from: &mut impl Read, n: usize) -> Result<(Verdict, bool)> {
    let m = get(from)?;
    let v = match m[..] {
        [b'p', _] => Verdict::Proved,
        [b'r', _, ref vals @ ..] if vals.len() == 8 * n => {
            Verdict::Refuted(vals.chunks(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect())
        }
        [b'u', _, ref why @ ..] => Verdict::Unknown(text(why.to_vec())?),
        _ => return Err(no("not an answer")),
    };
    Ok((v, m[1] != 0))
}

#[derive(Default)]
struct Memory {
    answers: Answers,
    size: usize,
}

/// One client, which is one solver of a check. It waits for each answer before it asks again.
fn client(mut c: UnixStream, mut sv: Solver, memory: &Mutex<Memory>, last: impl Fn()) -> Result<()> {
    loop {
        let q = asked(&mut c)?;
        if q.0.is_empty() {
            stop_serving();
        }
        last();
        let old = memory.lock().unwrap().answers.get(&q).cloned();
        let known = old.is_some();
        let v = old.unwrap_or_else(|| sv.ask(&q.0, &q.1));
        c.write_all(&answer(&v, known))?;
        // A solver that hung or stopped may do better next time.
        if !known && (!matches!(v, Verdict::Unknown(_)) || v == Verdict::out_of_steps()) {
            let mut m = memory.lock().unwrap();
            m.size += q.0.len();
            if m.size > FULL {
                *m = Memory { size: q.0.len(), ..Memory::default() };
            }
            m.answers.insert(q, v);
        }
    }
}

/// Stop taking questions, for good.
fn stop_serving() -> ! {
    if let Ok(at) = place() {
        let _ = std::fs::remove_file(at);
    }
    std::process::exit(0)
}

/// Start a server that outlives this process, unless one is running. True if it is new.
pub fn start() -> Result<bool> {
    let at = place()?;
    let runs = || UnixStream::connect(&at).is_ok();
    if runs() {
        return Ok(false);
    }
    let null = Stdio::null;
    let own = std::env::current_exe()?;
    let mut child = Command::new(own).args(["serve", "--stay"]).process_group(0).stdin(null()).stdout(null()).stderr(null()).spawn()?;
    let start = Instant::now();
    while !runs() {
        // Another one may have been faster.
        if child.try_wait()?.is_some() && !runs() || start.elapsed() > Duration::from_secs(10) {
            return Err(no("the server did not start"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(true)
}
/// End the server. False if none was running.
pub fn stop() -> Result<bool> {
    let Ok(mut c) = UnixStream::connect(place()?) else { return Ok(false) };
    c.write_all(&question("", &[]))?;
    // The line is cut when the server is gone.
    let _ = c.read(&mut [0]);
    Ok(true)
}

/// Serve until nobody has asked for a long time. `ready` is called once clients can connect.
pub fn serve(sv: Solver) -> Result<()> {
    let at = place()?;
    if UnixStream::connect(&at).is_ok() {
        return Err(no("already running"));
    }
    let _ = std::fs::remove_file(&at);
    let door = UnixListener::bind(&at)?;
    let start = Instant::now();
    let last = Arc::new(AtomicU64::new(0));
    let seen = last.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(60));
        if start.elapsed().as_secs() > seen.load(Ordering::Relaxed) + IDLE.as_secs() {
            stop_serving();
        }
    });
    let memory = Arc::new(Mutex::new(Memory::default()));
    for c in door.incoming() {
        let (c, sv, memory, last) = (c?, sv.fresh(), memory.clone(), last.clone());
        std::thread::spawn(move || client(c, sv, &memory, || last.store(start.elapsed().as_secs(), Ordering::Relaxed)));
    }
    Ok(())
}
