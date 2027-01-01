//! Changes to a program file, one block at a time (SPEC section 9).
//!
//! TRUSTED for approvals. Every change happens under one lock per file: read
//! the file and its log, apply the rules, write the log, then swap in the new
//! file. A crash in between leaves a log that the file does not match, which
//! `check` refuses.
use crate::calls::callers;
use crate::json::{obj, s, J};
use crate::keys::{self, Identity};
use crate::log::{Act, Entry, State, BEFORE};
use crate::syntax::*;
use crate::Diag;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

pub struct Refusal {
    pub d: Diag,
    pub more: Vec<(&'static str, J)>,
}
impl From<Diag> for Refusal {
    fn from(d: Diag) -> Refusal {
        Refusal { d, more: vec![] }
    }
}
fn no<X>(code: &'static str, m: impl Into<String>) -> Result<X, Refusal> {
    Err(Diag::new(code, 1, m).into())
}
fn io<X>(r: std::io::Result<X>, what: &Path) -> Result<X, Refusal> {
    r.map_err(|e| Diag::new("E-FILE", 1, format!("{}: {e}", what.display())).into())
}

pub fn rev(b: &Block) -> String {
    crate::log::sha(&print_block(b))[..16].into()
}
pub fn crev(b: &Block) -> String {
    crate::log::sha(&print_header(b))[..16].into()
}
/// The answer to a change that was based on another version of `b`.
pub fn stale(b: &Block) -> Refusal {
    let d = Diag::new("E-STALE", 1, format!("`{}` changed since you read it; redo your change on this text", b.name));
    Refusal { d, more: vec![("rev", s(rev(b))), ("current", s(print_short(b)))] }
}
/// Who makes a change: a claimed name, or a key with a certificate.
#[derive(Clone, Copy)]
pub enum Who<'a> {
    Name(&'a str),
    Key(&'a Identity),
}

/// The log may only name issuers that `tenon.trust` names, in the same order.
/// Returns the one that the log must name next, if it lacks the current one.
fn new_issuer(file: &Path, log: &State) -> Result<Option<String>, Refusal> {
    let known = keys::issuers_for(file).or_else(|m| no("E-LOG", m))?;
    let mut rest = known.iter();
    let in_order = log.issuers.iter().all(|i| rest.any(|k| k == i));
    if log.lines > 0 && (!in_order || log.issuers.is_empty() != known.is_empty()) {
        return no("E-LOG", "the approval log and `tenon.trust` do not name the same issuer; one of them was replaced");
    }
    Ok(known.last().filter(|k| log.issuer.as_ref() != Some(*k)).cloned())
}
pub fn log_path(file: &Path) -> PathBuf {
    let mut p = file.as_os_str().to_owned();
    p.push(".log");
    p.into()
}

/// The program and its log as they were at one moment.
pub fn snapshot(file: &Path) -> Result<(String, Option<State>), Refusal> {
    let file = &io(keys::real_path(file), file)?;
    let log = log_path(file);
    match File::open(&log) {
        Ok(mut f) => {
            lock(&f, libc::LOCK_SH, &log)?;
            let mut t = String::new();
            io(f.read_to_string(&mut t), &log)?;
            let src = match std::fs::read_to_string(file) {
                // The first block of a new file can still wait for approval.
                Err(e) if e.kind() == ErrorKind::NotFound && !t.is_empty() => String::new(),
                r => io(r, file)?,
            };
            // A refused first change can leave an empty log behind.
            let log = if t.is_empty() { None } else { Some(State::read(&t)?) };
            if let Some(l) = &log {
                if new_issuer(file, l)?.is_some() {
                    return no("E-LOG", "`tenon.trust` names a new issuer; run `tenon key renew FILE`");
                }
            }
            Ok((src, log))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok((io(std::fs::read_to_string(file), file)?, None)),
        Err(e) => io(Err(e), &log),
    }
}
fn lock(f: &File, how: i32, name: &Path) -> Result<(), Refusal> {
    loop {
        if unsafe { libc::flock(f.as_raw_fd(), how) } == 0 {
            return Ok(());
        }
        let e = std::io::Error::last_os_error();
        if e.kind() != ErrorKind::Interrupted {
            return io(Err(e), name);
        }
    }
}

/// A file opened for change. The lock lasts until this is dropped.
struct Open {
    file: PathBuf,
    log_file: File,
    sets: Vec<Defs>,
    blocks: Vec<Block>,
    log: State,
    pending: String,
}
impl Open {
    fn new(file: &Path) -> Result<Open, Refusal> {
        // Follow links, so that swapping the file in does not replace the link.
        let file = io(keys::real_path(file), file)?;
        let at = log_path(&file);
        let mut log_file = io(OpenOptions::new().read(true).append(true).create(true).open(&at), &at)?;
        lock(&log_file, libc::LOCK_EX, &at)?;
        let mut t = String::new();
        io(log_file.read_to_string(&mut t), &at)?;
        let log = State::read(&t)?;
        let issuer = new_issuer(&file, &log)?;
        let Source { sets, blocks } = match std::fs::read_to_string(&file) {
            Ok(src) => {
                let b = read(&src, &[]).map_err(|d| Diag { msg: format!("in the file: {}", d.msg), ..d })?;
                if print_source(&b) != src {
                    return no("E-CANON", "the file was edited by hand and is not canonical; run `tenon fmt` on it first");
                }
                b
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Source::default(),
            Err(e) => return io(Err(e), &file),
        };
        let mut o = Open { file, log_file, sets, blocks, log, pending: String::new() };
        let fresh = o.log.lines == 0;
        if let Some(issuer) = issuer {
            o.note(Who::Name(BEFORE), "", Act::Trust { issuer })?;
        }
        // The first change to a file records the headers it already had.
        if fresh {
            for b in o.blocks.clone().iter().filter(|b| gives_up(b).is_none()) {
                o.note(Who::Name(BEFORE), "", Act::Add { id: b.name.clone(), header: print_header(b) })?;
            }
        }
        Ok(o)
    }
    fn note(&mut self, who: Who, why: &str, act: Act) -> Result<(), Refusal> {
        let (by, key) = match who {
            Who::Name(n) => (n, None),
            Who::Key(k) => (k.name.as_str(), Some(k)),
        };
        match self.log.append(&Entry { by: by.into(), why: why.into(), act }, key) {
            Ok(l) => {
                self.pending += &l;
                Ok(())
            }
            Err(m) => no("E-APPROVAL", m),
        }
    }
    fn find(&self, id: &str, base: &str) -> Result<usize, Refusal> {
        let Some(i) = self.blocks.iter().position(|b| b.name == id) else {
            return no("E-STALE", format!("there is no block `{id}`; use `--base new` to add it"));
        };
        let now = rev(&self.blocks[i]);
        if now != base {
            return Err(stale(&self.blocks[i]));
        }
        Ok(i)
    }
    fn save_log(&mut self) -> Result<(), Refusal> {
        let at = log_path(&self.file);
        io(self.log_file.write_all(self.pending.as_bytes()).and_then(|_| self.log_file.sync_all()), &at)?;
        self.pending.clear();
        Ok(())
    }
    fn save(&mut self) -> Result<(), Refusal> {
        self.save_log()?;
        swap_in(&self.file, &print_source(&Source { sets: self.sets.clone(), blocks: self.blocks.clone() }))
    }
}
/// Replace the whole file in one step.
fn swap_in(file: &Path, text: &str) -> Result<(), Refusal> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let tmp = file.with_file_name(format!(".{name}.tmp"));
    let write = || {
        let mut f = File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        if let Ok(m) = std::fs::metadata(file) {
            f.set_permissions(m.permissions())?;
        }
        f.sync_all()?;
        std::fs::rename(&tmp, file)
    };
    io(write(), file)
}

/// The lines that differ, if the two texts have the same number of lines.
pub fn respelled(from: &str, to: &str) -> J {
    if from.lines().count() != to.lines().count() {
        return J::Arr(vec![]);
    }
    let pairs = from.lines().zip(to.lines()).enumerate().filter(|(_, (a, b))| a != b);
    let line = |(n, (a, b)): (usize, (&str, &str))| obj(vec![("line", J::Num(n as u64 + 1)), ("from", s(a.trim())), ("to", s(b.trim()))]);
    J::Arr(pairs.map(line).collect())
}

/// Give a file its canonical spelling. The program stays the same, so the log
/// has nothing to record.
pub fn fmt(file: &Path) -> Result<Vec<(&'static str, J)>, Refusal> {
    let file = io(keys::real_path(file), file)?;
    let read = || -> Result<(String, String), Refusal> {
        let src = io(std::fs::read_to_string(&file), &file)?;
        let want = print_source(&crate::syntax::read(&src, &[])?);
        Ok((src, want))
    };
    let (mut src, mut want) = read()?;
    if want != src {
        // The lock that `edit` takes, also when there is no log yet. Then read again: the file may have changed.
        let at = log_path(&file);
        let log = io(OpenOptions::new().append(true).create(true).open(&at), &at)?;
        lock(&log, libc::LOCK_EX, &at)?;
        (src, want) = read()?;
        if print_source(&crate::syntax::read(&want, &[])?) != want {
            return no("E-INTERNAL", "the canonical text is not stable; nothing was written");
        }
        swap_in(&file, &want)?;
    }
    Ok(vec![("changed", J::Bool(want != src)), ("respelled", respelled(&src, &want))])
}

/// What a change did. `text` is the block to check, if there is one.
pub struct Done {
    pub kv: Vec<(&'static str, J)>,
    pub text: Option<String>,
    pub log: State,
    /// The file with the change in place, also when the change still waits for approval.
    pub all: Vec<Block>,
    pub sets: Vec<Defs>,
    /// The header differs from the one that callers were checked against.
    pub new_header: bool,
}
fn put(blocks: &mut Vec<Block>, new: Block) {
    match blocks.iter_mut().find(|b| b.name == new.name) {
        Some(b) => *b = new,
        None => blocks.push(new),
    }
}
/// A block that others call cannot go.
fn unused(id: &str, blocks: &[Block]) -> Result<(), Refusal> {
    let who: Vec<&str> = callers(id, blocks).into_iter().map(|b| b.name.as_str()).collect();
    if who.is_empty() {
        return Ok(());
    }
    no("E-CALL", format!("`{id}` is still called by {}", who.join(", ")))
}
/// `uses` lists the callee headers that the new text was written against: NAME=CREV, comma-separated.
fn check_uses(uses: &str, blocks: &[Block]) -> Result<(), Refusal> {
    for u in uses.split(',').filter(|u| !u.is_empty()) {
        let Some((n, c)) = u.split_once('=') else { return no("E-PARSE", format!("`{u}` is not NAME=CREV")) };
        let now = blocks.iter().find(|b| b.name == n);
        if now.map(crev).as_deref() != Some(c) {
            let d = Diag::new("E-STALE-DEP", 1, format!("the header of `{n}` is not the one you read; redo your change against this one"));
            let current = now.map_or(J::Null, |b| s(print_header(b)));
            return Err(Refusal { d, more: vec![("crev", now.map_or(J::Null, |b| s(crev(b)))), ("current", current)] });
        }
    }
    Ok(())
}

fn waiting(log: &State) -> Vec<(&'static str, J)> {
    let needs = match log.issuer {
        Some(_) => "approval by another agent; nothing has changed yet",
        None => "approval, which an unsigned log cannot give; see SPEC section 9. Nothing has changed",
    };
    vec![("applied", J::Bool(false)), ("proposal", J::Num(log.lines)), ("needs", s(needs))]
}

fn one_block(id: &str, text: &str, sets: &[Defs]) -> Result<Block, Refusal> {
    let mut v = read(text, sets)?;
    if v.blocks.len() != 1 || !v.sets.is_empty() || v.blocks[0].name != id {
        return no("E-PARSE", format!("the text must be the one block `{id}`; to rename, add the new block and remove the old one"));
    }
    let want = print_source(&v);
    if want != text {
        let d = Diag::new("E-CANON", 1, "not the canonical text; use the text in `canonical`");
        return Err(Refusal { d, more: vec![("canonical", s(want))] });
    }
    Ok(v.blocks.remove(0))
}

/// The same block with `use` lines in place of the definitions that the file has in its sets. A proposal holds them all,
/// so that whoever approves it sees what it means. If that does not give the very same block, it stays as it is.
fn with_sets(mut b: Block, sets: &[Defs]) -> Block {
    for s in sets {
        let mut short = b.clone();
        let own = short.defs.split_off(short.shared);
        short.defs.extend(own.into_iter().filter(|d| !s.defs.iter().any(|x| print_def(x) == print_def(d))));
        short.uses.push(s.name.clone());
        match read(&print_short(&short), sets) {
            Ok(mut f) if print_block(&f.blocks[0]) == print_block(&b) => b = f.blocks.remove(0),
            _ => {}
        }
    }
    b
}

/// Put a set of definitions in, or take it out if there is no text. No contract may change through that, so there is
/// nothing to approve. A block that wants another meaning asks for another name.
fn edit_set(mut o: Open, id: &str, base: &str, new: Option<Defs>) -> Result<Done, Refusal> {
    let at = o.sets.iter().position(|s| s.name == id);
    match at.map(|i| &o.sets[i]) {
        None if base != "new" => return no("E-STALE", format!("there is no `defs {id}`; use `--base new` to add it")),
        Some(s) if set_rev(s) != base => {
            let d = Diag::new("E-STALE", 1, format!("`{id}` changed since you read it; redo your change on this text"));
            return Err(Refusal { d, more: vec![("rev", self::s(set_rev(s))), ("current", self::s(print_set(s)))] });
        }
        _ => {}
    }
    let mut sets = o.sets.clone();
    match (at, new) {
        (Some(i), Some(n)) => sets[i] = n,
        (None, Some(n)) => sets.push(n),
        (Some(i), None) => drop(sets.remove(i)),
        (None, None) => {}
    }
    // The blocks of the file again, now with the new sets.
    let old: Vec<String> = o.blocks.iter().map(print_short).collect();
    let after = match old.is_empty() {
        true => vec![],
        false => read(&old.join("\n"), &sets).map_err(|d| Diag { line: 1, msg: format!("the blocks of the file do not fit it: {}", d.msg), ..d })?.blocks,
    };
    let other: Vec<&str> = o.blocks.iter().zip(&after).filter(|(a, b)| print_header(a) != print_header(b)).map(|(a, _)| a.name.as_str()).collect();
    if !other.is_empty() {
        return no("E-APPROVAL", format!("this changes the contract of {}; add the new meaning under a new name, and change one block after the other", other.join(", ")));
    }
    (o.sets, o.blocks) = (sets, after);
    o.save()?;
    Ok(Done { kv: vec![("applied", J::Bool(true))], text: None, log: o.log, all: o.blocks, sets: o.sets, new_header: false })
}
pub fn set_rev(s: &Defs) -> String {
    crate::log::sha(&print_set(s))[..16].into()
}

/// Replace a block, or add one when `base` is `new`.
pub fn edit(file: &Path, id: &str, base: &str, uses: &str, by: Who, why: &str, text: &str) -> Result<Done, Refusal> {
    let mut o = Open::new(file)?;
    // The canonical spelling is what gets stored. Reading that again checks that it is stable.
    let mut read_as = read(text, &o.sets)?;
    let (given, text) = (text, &print_source(&read_as)[..]);
    if read_as.blocks.is_empty() && read_as.sets.len() == 1 && read_as.sets[0].name == id {
        return edit_set(o, id, base, read_as.sets.pop());
    }
    let new = one_block(id, text, &o.sets)?;
    let respelled = (given != text).then_some(("respelled", J::Bool(true)));
    let at = match base {
        "new" if o.blocks.iter().any(|b| b.name == id) => {
            return no("E-STALE", format!("block `{id}` already exists; read it and use its `rev`"));
        }
        "new" => None,
        _ => Some(o.find(id, base)?),
    };
    check_uses(uses, &o.blocks)?;
    let header = print_header(&new);
    let new_header = at.is_none_or(|i| print_header(&o.blocks[i]) != header);
    if o.log.needs_approval(id, &header) {
        if why.trim().is_empty() {
            return no("E-APPROVAL", "this changes the header; keep it as it was, or give a reason with --why to propose the change");
        }
        let act = Act::Propose { id: id.into(), base: base.into(), header, text: print_block(&new) };
        o.note(by, why, act)?;
        o.save_log()?;
        let kv = waiting(&o.log).into_iter().chain(respelled).collect();
        put(&mut o.blocks, new);
        return Ok(Done { kv, text: Some(text.into()), log: o.log, all: o.blocks, sets: o.sets, new_header });
    }
    match o.log.header(id) {
        None => o.note(by, why, Act::Add { id: id.into(), header })?,
        Some(_) => o.note(by, why, Act::Edit { id: id.into(), rev: rev(&new) })?,
    }
    put(&mut o.blocks, new);
    o.save()?;
    let kv = [("applied", J::Bool(true))].into_iter().chain(respelled).collect();
    Ok(Done { kv, text: Some(text.into()), log: o.log, all: o.blocks, sets: o.sets, new_header })
}

/// The block's text with one of its repairs. Only the body can change.
pub fn repaired(b: &Block, sets: &[Defs], edits: &[(usize, String, String)]) -> Option<String> {
    let mut lines: Vec<String> = print_short(b).lines().map(String::from).collect();
    for (line, from, to) in edits {
        let l = lines.get_mut(line.checked_sub(1)?)?;
        if l.trim() != from {
            return None;
        }
        *l = l.replacen(from.as_str(), to, 1);
    }
    let text = lines.join("\n") + "\n";
    let new = one_block(&b.name, &text, sets).ok()?;
    (print_header(&new) == print_header(b)).then_some(text)
}

/// Propose to take a block out.
pub fn remove(file: &Path, id: &str, base: &str, by: Who, why: &str) -> Result<Done, Refusal> {
    let mut o = Open::new(file)?;
    if o.sets.iter().any(|s| s.name == id) {
        return edit_set(o, id, base, None);
    }
    // A block that is only in the log can go too.
    if o.blocks.iter().any(|b| b.name == id) || o.log.header(id).is_none() {
        o.find(id, base)?;
    }
    unused(id, &o.blocks)?;
    let act = Act::Propose { id: id.into(), base: base.into(), header: String::new(), text: String::new() };
    o.note(by, why, act)?;
    o.save_log()?;
    Ok(Done { kv: waiting(&o.log), text: None, log: o.log, all: o.blocks, sets: o.sets, new_header: false })
}

/// Approve or reject a proposal.
pub fn decide(file: &Path, n: u64, yes: bool, by: Who, why: &str) -> Result<Done, Refusal> {
    let mut o = Open::new(file)?;
    let Some(p) = o.log.proposals.get(&n).cloned() else { return no("E-APPROVAL", format!("no open proposal {n}")) };
    if !yes {
        o.note(by, why, Act::Reject { of: n })?;
        o.save_log()?;
        let kv = vec![("applied", J::Bool(false)), ("rejected", J::Num(n))];
        return Ok(Done { kv, text: None, log: o.log, all: o.blocks, sets: o.sets, new_header: false });
    }
    let at = match o.blocks.iter().position(|b| b.name == p.id) {
        None if p.base == "new" || p.text.is_empty() => None,
        _ => Some(o.find(&p.id, &p.base)?),
    };
    if p.text.is_empty() {
        unused(&p.id, &o.blocks)?;
    }
    let new_header = at.is_none_or(|i| print_header(&o.blocks[i]) != p.header);
    let new = if p.text.is_empty() { None } else { Some(with_sets(one_block(&p.id, &p.text, &[])?, &o.sets)) };
    if at.is_none() && o.sets.iter().any(|s| s.name == p.id) {
        return no("E-STALE", format!("`{0}` is a set of definitions by now: `defs {0}`; the block needs another name", p.id));
    }
    o.note(by, why, Act::Approve { of: n })?;
    let text = new.as_ref().map(print_short);
    match (at, new) {
        (Some(i), Some(b)) => o.blocks[i] = b,
        (None, Some(b)) => o.blocks.push(b),
        (Some(i), None) => {
            if o.blocks.len() == 1 {
                return no("E-APPROVAL", "this is the last block; delete the file instead");
            }
            o.blocks.remove(i);
        }
        (None, None) => {}
    }
    o.save()?;
    Ok(Done { kv: vec![("applied", J::Bool(true))], text, log: o.log, all: o.blocks, sets: o.sets, new_header })
}

/// Record a confirmed attack on the header that `b` had when it was confirmed.
pub fn challenge(file: &Path, b: &Block, claim: J, by: Who, why: &str) -> Result<u64, Refusal> {
    let mut o = Open::new(file)?;
    o.note(by, why, Act::Challenge { id: b.name.clone(), header: print_header(b), claim })?;
    o.save_log()?;
    Ok(o.log.lines)
}
pub fn dismiss(file: &Path, n: u64, by: Who, why: &str) -> Result<(), Refusal> {
    let mut o = Open::new(file)?;
    o.note(by, why, Act::Dismiss { of: n })?;
    o.save_log()
}

/// Let the log of a file name the current issuer of `tenon.trust`. Nothing else changes.
pub fn renew(file: &Path) -> Result<Vec<(&'static str, J)>, Refusal> {
    let mut o = Open::new(file)?;
    if o.log.lines == 0 {
        return no("E-LOG", "there is no `tenon.trust` for this file");
    }
    o.save_log()?;
    Ok(vec![("issuer", o.log.issuer.as_ref().map_or(J::Null, s))])
}

/// Reviews of the trusted code. The log works like that of a program, with the
/// fingerprint of all trusted files in place of a block: one agent proposes
/// it, and another approves it. `tools/check-trust.py` makes the fingerprint.
pub fn trusted(at: &Path, change: Option<(bool, &str, Who, &str)>) -> Result<Vec<(&'static str, J)>, Refusal> {
    let at = &io(keys::real_path(at), at)?;
    let mut f = io(OpenOptions::new().read(true).append(true).create(change.is_some()).open(at), at)?;
    lock(&f, libc::LOCK_EX, at)?;
    let mut t = String::new();
    io(f.read_to_string(&mut t), at)?;
    let mut log = State::read(&t)?;
    // An `add` line needs no second agent, so a program's log says nothing about a review.
    if log.of_program {
        return no("E-LOG", "this is the log of a program; a log of reviews holds only proposals and decisions");
    }
    let mut pending = String::new();
    let mut note = |log: &mut State, who: Who, why: &str, act: Act| {
        let (by, key) = match who {
            Who::Name(n) => (n, None),
            Who::Key(k) => (k.name.as_str(), Some(k)),
        };
        pending += &log.append(&Entry { by: by.into(), why: why.into(), act }, key).or_else(|m| no("E-APPROVAL", m))?;
        Ok::<(), Refusal>(())
    };
    match (new_issuer(at, &log)?, change) {
        (None, _) if log.issuer.is_none() => return no("E-LOG", "reviews need a `tenon.trust` in this folder or above"),
        (Some(issuer), Some(_)) => note(&mut log, Who::Name(BEFORE), "", Act::Trust { issuer })?,
        (Some(_), None) => return no("E-LOG", "`tenon.trust` names an issuer that this log does not"),
        _ => {}
    }
    match change {
        Some((false, print, who, why)) => {
            let [id, header, text] = [(); 3].map(|_| print.to_string());
            note(&mut log, who, why, Act::Propose { id, base: "new".into(), header, text })?;
        }
        Some((true, print, who, why)) => {
            let Some(of) = log.proposals.iter().find(|p| p.1.id == print).map(|p| *p.0) else {
                return no("E-APPROVAL", "nobody has proposed this fingerprint; the code may have changed since");
            };
            note(&mut log, who, why, Act::Approve { of })?;
        }
        None => {}
    }
    io(f.write_all(pending.as_bytes()).and_then(|_| f.sync_all()), at)?;
    let open = log.proposals.values().map(|p| obj(vec![("print", s(&p.id)), ("by", s(&p.by)), ("why", s(&p.why))]));
    let approved = log.reviewed.iter().map(|(n, p)| obj(vec![("print", s(p)), ("line", J::Num(*n))]));
    Ok(vec![("approved", J::Arr(approved.collect())), ("open", J::Arr(open.collect()))])
}

/// Everything that waits for a decision.
pub fn open_items(blocks: &[Block], log: &State) -> J {
    let props = log.proposals.iter().map(|(n, p)| {
        let b = blocks.iter().find(|b| b.name == p.id);
        let stale = match b {
            Some(b) => rev(b) != p.base,
            None => p.base != "new" && !p.text.is_empty(),
        };
        obj(vec![
            ("n", J::Num(*n)),
            ("id", s(&p.id)),
            ("by", s(&p.by)),
            ("why", s(&p.why)),
            ("stale", J::Bool(stale)),
            ("old_header", b.map_or(J::Null, |b| s(print_header(b)))),
            ("new_text", if p.text.is_empty() { J::Null } else { s(&p.text) }),
        ])
    });
    let ch = log.challenges.iter().map(|(n, c)| {
        obj(vec![
            ("n", J::Num(*n)),
            ("id", s(&c.id)),
            ("by", s(&c.by)),
            ("why", s(&c.why)),
            ("current", J::Bool(log.header(&c.id) == Some(&c.header))),
            ("claim", c.claim.clone()),
        ])
    });
    obj(vec![("proposals", J::Arr(props.collect())), ("challenges", J::Arr(ch.collect()))])
}
