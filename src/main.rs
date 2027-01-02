use std::io::Read;
use std::path::Path;
use std::process::exit;
use std::sync::atomic::{AtomicBool, Ordering};
use tenon::challenge::{read_input, Attack};
use tenon::calls::{called, callers, flow_of};
use tenon::check::{check_part, in_parallel, Checked, Level, Logged, Opts, Scope};
use tenon::contract::regions;
use tenon::edit::{self, Refusal, Who};
use tenon::flow::Flow;
use tenon::interp;
use tenon::json::{obj, s, J};
use tenon::keys::Identity;
use tenon::log::State;
use tenon::native::{self, Outcome};
use tenon::solve::Solver;
use tenon::syntax::*;
use tenon::{cabi, decode, encode, help, known};

const USAGE: &str = "usage:
  tenon help [SECTION|vectors|CODE]          the short reference, a section of SPEC.md, or an error code
  tenon check FILE [BLOCK...] [--seed N] [--stats]   check every block, or only these; print one JSON report
  tenon serve [--stop]                       remember proofs in the background; later checks are faster
  tenon build FILE OUT                       prove every block with two solvers, then write OUT.s and OUT.h for C
  tenon fmt FILE                             give the file its canonical spelling
  tenon run FILE BLOCK [NAME=VALUE...]       run a checked block on this CPU
  tenon run FILE BLOCK --trace [NAME=VALUE...]   step through any block on the model, checked or not
  tenon known FILE LINE                      what the checker knows on arrival at this line
  tenon list FILE BLOCK                      show the exact bytes of each instruction
  tenon read FILE [BLOCK [--header]]         text and fingerprints, without checking
  tenon edit FILE BLOCK WHO --base REV|new [--uses NAME=CREV,...] [--why TEXT]   new text on standard input
  tenon repair FILE BLOCK N WHO --base REV   apply the N-th of the tested repairs in the block's report
  tenon remove FILE BLOCK WHO --base REV --why TEXT
  tenon review FILE                          open proposals and challenges
  tenon approve|reject|dismiss FILE N --id KEYFILE --why TEXT
  tenon challenge FILE BLOCK WHO --why TEXT NAME=VALUE... [--result NAME=VALUE... | --code FILE]
  tenon key new KEYFILE                      make a key; prints its public part
  tenon key issue ISSUERFILE NAME PUBLIC     certify that NAME has this key
  tenon key accept KEYFILE NAME CERT ISSUER  store the certificate
  tenon key renew FILE                       let the log of FILE name the new issuer in tenon.trust
  tenon trusted LOG [propose|approve PRINT --id KEYFILE --why TEXT]   reviews of Tenon's own trusted code
WHO is --id KEYFILE, or --as NAME where there is no tenon.trust
values: n=3 for integers, src=0x616263 or src=text:abc for region bytes;
a &mut region that is not given starts as zeros
exit status: 0 accepted, 1 rejected or failed, 2 bad usage";

fn die(m: &str) -> ! {
    println!("{}", obj(vec![("v", J::Num(1)), ("ok", J::Bool(false)), ("usage_error", s(m))]));
    exit(2)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(|x| x.as_str()).collect();
    match a[..] {
        ["check", file, ..] => check(file, &a[2..]),
        ["serve"] => serve(""),
        ["serve", how @ ("--stop" | "--stay")] => serve(how),
        ["build", file, out] => build(file, out),
        ["run", file, block, ..] if a[3..].contains(&"--trace") => {
            let values: Vec<&str> = a[3..].iter().copied().filter(|x| *x != "--trace").collect();
            trace(file, block, &values)
        }
        ["help"] => print!("{}", help::help("").unwrap()),
        ["help", topic] => match help::help(topic) {
            Some(t) => print!("{t}"),
            None => die(&help::topics()),
        },
        ["fmt", file] => match edit::fmt(Path::new(file)) {
            Ok(kv) => answer(true, kv),
            Err(r) => refuse(r),
        },
        ["known", file, line] => what_is_known(file, line),
        ["run", file, block, ..] => run(file, block, &a[3..]),
        ["list", file, block] => list(file, block),
        ["read", file] => show(file, None, false),
        ["read", file, block] => show(file, Some(block), false),
        ["read", file, block, "--header"] => show(file, Some(block), true),
        ["review", file] => review(file),
        ["edit", file, block, ..] => {
            let o = options(&a[3..], &["--as", "--id", "--base", "--uses", "--why"]);
            let key = o.key();
            let mut text = String::new();
            if std::io::stdin().read_to_string(&mut text).is_err() {
                die("the block text on standard input is not UTF-8");
            }
            finish(edit::edit(Path::new(file), block, o.need("--base"), o.get("--uses"), o.who(&key), o.get("--why"), &text))
        }
        ["repair", file, block, n, ..] => {
            let o = options(&a[4..], &["--as", "--id", "--base", "--why"]);
            let key = o.key();
            repair(file, block, n, o.need("--base"), o.who(&key), o.get("--why"))
        }
        ["remove", file, block, ..] => {
            let o = options(&a[3..], &["--as", "--id", "--base", "--why"]);
            let key = o.key();
            finish(edit::remove(Path::new(file), block, o.need("--base"), o.who(&key), o.need("--why")))
        }
        [what @ ("approve" | "reject" | "dismiss"), file, n, ..] => {
            let o = options(&a[3..], &["--as", "--id", "--why"]);
            let key = o.key();
            let n = n.parse().unwrap_or_else(|_| die(&format!("`{n}` is not an item number from `tenon review`")));
            let (file, by, why) = (Path::new(file), o.who(&key), o.need("--why"));
            if what == "dismiss" {
                match edit::dismiss(file, n, by, why) {
                    Ok(()) => answer(true, vec![("dismissed", J::Num(n))]),
                    Err(r) => refuse(r),
                }
            }
            finish(edit::decide(file, n, what == "approve", by, why))
        }
        ["key", "renew", file] => match edit::renew(Path::new(file)) {
            Ok(kv) => answer(true, kv),
            Err(r) => refuse(r),
        },
        ["key", ..] => key(&a[1..]),
        ["trusted", log] => match edit::trusted(Path::new(log), None) {
            Ok(kv) => answer(true, kv),
            Err(r) => refuse(r),
        },
        ["trusted", log, what @ ("propose" | "approve"), print, ..] => {
            let o = options(&a[4..], &["--id", "--why"]);
            let Some(key) = o.key() else { die("`--id` is required") };
            match edit::trusted(Path::new(log), Some((what == "approve", print, Who::Key(&key), o.need("--why")))) {
                Ok(kv) => answer(true, kv),
                Err(r) => refuse(r),
            }
        }
        ["challenge", file, block, ..] => challenge(file, block, &a[3..]),
        _ => {
            eprintln!("{USAGE}");
            exit(2)
        }
    }
}

/// `--name value` pairs, and the other arguments in order.
struct Options<'a> {
    pairs: Vec<(&'a str, &'a str)>,
    rest: Vec<&'a str>,
}
fn options<'a>(args: &[&'a str], known: &[&str]) -> Options<'a> {
    let mut o = Options { pairs: vec![], rest: vec![] };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if !a.starts_with("--") {
            o.rest.push(a);
            continue;
        }
        let v = it.next().unwrap_or_else(|| die(&format!("`{a}` needs a value")));
        if !known.contains(a) || o.pairs.iter().any(|p| p.0 == *a) {
            die(&format!("`{a}` does not belong here, or is given twice"));
        }
        o.pairs.push((a, v));
    }
    if !known.contains(&"--code") && !o.rest.is_empty() {
        die(&format!("unexpected `{}`", o.rest[0]));
    }
    o
}
impl<'a> Options<'a> {
    fn get(&self, n: &str) -> &'a str {
        self.pairs.iter().find(|p| p.0 == n).map_or("", |p| p.1)
    }
    fn need(&self, n: &str) -> &'a str {
        match self.get(n) {
            "" => die(&format!("`{n}` is required")),
            v => v,
        }
    }
}

impl Options<'_> {
    fn key(&self) -> Option<Identity> {
        match self.get("--id") {
            "" => None,
            f => Some(Identity::load(Path::new(f)).unwrap_or_else(|m| die(&m))),
        }
    }
    fn who<'k>(&'k self, key: &'k Option<Identity>) -> Who<'k> {
        match (key, self.get("--as")) {
            (Some(k), "") => Who::Key(k),
            (None, _) => Who::Name(self.need("--as")),
            _ => die("use --id or --as, not both"),
        }
    }
}

fn key(args: &[&str]) {
    let fail = |m: String| -> ! { die(&m) };
    match args {
        ["new", file] => {
            let k = Identity::new().unwrap_or_else(|e| fail(e.to_string()));
            k.save(Path::new(file), false).unwrap_or_else(|e| fail(format!("{file}: {e}")));
            answer(true, vec![("public", s(k.public()))])
        }
        ["issue", issuer, name, public] => {
            let k = Identity::load(Path::new(issuer)).unwrap_or_else(|m| fail(m));
            let cert = k.issue(Path::new(issuer), name, public).unwrap_or_else(|m| fail(m));
            answer(true, vec![("name", s(*name)), ("cert", s(cert)), ("issuer", s(k.public()))])
        }
        ["accept", file, name, cert, issuer] => {
            let mut k = Identity::load(Path::new(file)).unwrap_or_else(|m| fail(m));
            if !tenon::keys::cert_ok(issuer, name, &k.public(), cert) {
                fail("this certificate is not for this name and key, or not from this issuer".into());
            }
            (k.name, k.cert) = (name.to_string(), cert.to_string());
            k.save(Path::new(file), true).unwrap_or_else(|e| fail(format!("{file}: {e}")));
            answer(true, vec![("name", s(*name))])
        }
        _ => die("use: tenon key new KEYFILE | issue ISSUERFILE NAME PUBLIC | accept KEYFILE NAME CERT ISSUER | renew FILE"),
    }
}

fn answer(ok: bool, more: Vec<(&str, J)>) -> ! {
    println!("{}", obj([("v", J::Num(1)), ("ok", J::Bool(ok))].into_iter().chain(more).collect()));
    exit(!ok as i32)
}
fn refuse(r: Refusal) -> ! {
    let mut e = vec![("code", s(r.d.code)), ("line", J::Num(r.d.line as u64)), ("message", s(r.d.msg))];
    e.extend(r.more);
    answer(false, vec![("errors", J::Arr(vec![obj(e)]))])
}
fn load(file: &str) -> (String, Option<State>) {
    edit::snapshot(Path::new(file)).unwrap_or_else(|r| refuse(r))
}
fn parsed(src: &str) -> Vec<Block> {
    source(src).blocks
}
fn source(src: &str) -> Source {
    tenon::syntax::read(src, &[]).unwrap_or_else(|d| refuse(d.into()))
}
fn pick<'a>(blocks: &'a [Block], name: &str) -> &'a Block {
    blocks.iter().find(|b| b.name == name).unwrap_or_else(|| die(&format!("no block `{name}`")))
}

/// Print what a change did, with a check of the block it left behind.
fn finish(r: Result<edit::Done, Refusal>) -> ! {
    let d = r.unwrap_or_else(|r| refuse(r));
    let mut kv = d.kv;
    let applied = kv.contains(&("applied", J::Bool(true)));
    let waits = kv.iter().any(|x| x.0 == "proposal");
    let Some(text) = d.text else { answer(!waits, kv) };
    // Each block's own text, so that line numbers count from its first line.
    let mut texts = vec![text];
    let id = tenon::syntax::read(&texts[0], &d.sets).unwrap_or_else(|d| refuse(d.into())).blocks[0].name.clone();
    if d.new_header {
        // A caller was checked against the old header.
        texts.extend(callers(&id, &d.all).into_iter().map(print_short));
    }
    let served = AtomicBool::new(false);
    let done = in_parallel(texts.len(), |i| {
        let scope = Scope { only: None, rest: &d.all, sets: &d.sets };
        let logged = Logged { log: &d.log, whole: false };
        let mut sv = solver();
        let c = check_part(&texts[i], &scope, Some(&logged), &Opts::default(), &mut sv);
        served.fetch_or(sv.is_served(), Ordering::Relaxed);
        (c.ok, c.json.get("blocks").and_then(|b| b.first()).cloned().unwrap_or(J::Null))
    });
    let ok = done.iter().all(|x| x.0);
    let mut reports = done.into_iter().map(|x| x.1);
    kv.push(("block", reports.next().unwrap()));
    if texts.len() > 1 {
        kv.push(("callers", J::Arr(reports.collect())));
    }
    if served.into_inner() {
        kv.push(("assumed", J::Arr(vec![s("tenon-serve")])));
    }
    answer(applied && ok, kv)
}

/// Apply repair number `n` of a block's report. The report is made again, so
/// that nothing but a repair that Tenon has just tested can be applied.
fn repair(file: &str, block: &str, n: &str, base: &str, by: Who, why: &str) -> ! {
    let (src, log) = load(file);
    let Source { sets, blocks } = source(&src);
    let b = pick(&blocks, block);
    if edit::rev(b) != base {
        refuse(edit::stale(b));
    }
    let scope = Scope { only: None, rest: &blocks, sets: &sets };
    let log = log.unwrap_or_default();
    let logged = Logged { log: &log, whole: false };
    let c = check_part(&print_short(b), &scope, Some(&logged), &Opts::default(), &mut solver());
    let tested = c.reports.iter().flat_map(|r| &r.problems).map(|p| &p.repairs).find(|r| !r.is_empty());
    let count = tested.map_or(0, |r| r.len());
    let Some(edits) = tested.and_then(|r| r.get(n.parse::<usize>().ok()?.checked_sub(1)?)) else {
        die(&format!("there is no repair `{n}`; the report of `{block}` offers {count}, numbered from 1"))
    };
    let Some(text) = edit::repaired(b, &sets, edits) else { die("this repair does not fit the block; please report it") };
    // Storing it checks `base` again, now under the lock.
    finish(edit::edit(Path::new(file), block, base, "", by, why, &text))
}

fn show(file: &str, block: Option<&str>, header: bool) {
    let (src, log) = load(file);
    let Source { sets, blocks } = source(&src);
    let set = |d: &Defs| obj(vec![("id", s(&d.name)), ("rev", s(edit::set_rev(d))), ("text", s(print_set(d)))]);
    if let Some(n) = block {
        if let Some(d) = sets.iter().find(|d| d.name == n) {
            answer(true, vec![("sets", J::Arr(vec![set(d)]))]);
        }
        pick(&blocks, n);
    }
    let one = |b: &Block| {
        let mut kv = vec![("id", s(&b.name)), ("rev", s(edit::rev(b)))];
        let calls = called(b);
        let who: Vec<J> = callers(&b.name, &blocks).into_iter().map(|c| s(&c.name)).collect();
        if !calls.is_empty() {
            // For one block, everything that its text relies on.
            let full = |n: &&str| match blocks.iter().find(|c| c.name == **n) {
                Some(c) => obj(vec![("id", s(*n)), ("crev", s(edit::crev(c))), ("header", s(print_header(c)))]),
                None => obj(vec![("id", s(*n)), ("missing", J::Bool(true))]),
            };
            let list = if block.is_some() { calls.iter().map(full).collect() } else { calls.iter().map(|n| s(*n)).collect() };
            kv.push(("calls", J::Arr(list)));
        }
        if !who.is_empty() {
            kv.push(("called_by", J::Arr(who)));
        }
        if block.is_some() {
            kv.push(("text", s(if header { print_header(b) } else { print_short(b) })));
        }
        if !b.uses.is_empty() && !header {
            let used = sets.iter().filter(|d| b.uses.contains(&d.name));
            kv.push(("uses", J::Arr(if block.is_some() { used.map(&set).collect() } else { used.map(|d| s(&d.name)).collect() })));
        }
        obj(kv)
    };
    let list = blocks.iter().filter(|b| block.is_none_or(|n| n == b.name)).map(one).collect();
    let mut kv = vec![("blocks", J::Arr(list)), ("logged", J::Bool(log.is_some()))];
    if block.is_none() && !sets.is_empty() {
        kv.insert(0, ("sets", J::Arr(sets.iter().map(|d| obj(vec![("id", s(&d.name)), ("rev", s(edit::set_rev(d)))])).collect())));
    }
    answer(true, kv)
}

fn review(file: &str) {
    let (src, log) = load(file);
    let blocks = if src.is_empty() { vec![] } else { parsed(&src) };
    let J::Obj(kv) = edit::open_items(&blocks, &log.unwrap_or_default()) else { unreachable!() };
    answer(true, kv.iter().map(|(k, v)| (k.as_str(), v.clone())).collect())
}

fn challenge(file: &str, block: &str, args: &[&str]) {
    // Everything after --result is the final state.
    let (args, result) = match args.iter().position(|a| *a == "--result") {
        Some(i) => (&args[..i], Some(args[i + 1..].to_vec())),
        None => (args, None),
    };
    let o = options(args, &["--as", "--id", "--why", "--code"]);
    let key = o.key();
    let (by, why) = (o.who(&key), o.need("--why"));
    let code = o.get("--code");
    let text = if code.is_empty() { String::new() } else { read(code) };
    let attack = match (result, code) {
        (Some(_), c) if !c.is_empty() => die("use --result or --code, not both"),
        (Some(r), _) => Attack::Result(r),
        (None, "") => Attack::Refused,
        _ => Attack::Code(&text),
    };
    let blocks = parsed(&load(file).0);
    let b = pick(&blocks, block);
    // The claim goes into the log, so it must not rest on what a server remembers.
    match tenon::challenge::confirm(b, &blocks, &o.rest, &attack, &mut own_solver()) {
        Err(m) => die(&m),
        Ok(Err(m)) => answer(false, vec![("stands", J::Bool(false)), ("message", s(m))]),
        Ok(Ok(claim)) => match edit::challenge(Path::new(file), b, claim.clone(), by, why) {
            Ok(n) => answer(true, vec![("stands", J::Bool(true)), ("challenge", J::Num(n)), ("claim", claim)]),
            Err(r) => refuse(r),
        },
    }
}

fn read(file: &str) -> String {
    std::fs::read_to_string(file).unwrap_or_else(|e| die(&format!("cannot read `{file}`: {e}")))
}
fn own_solver() -> Solver {
    Solver::new().unwrap_or_else(|e| die(&e))
}
/// One that asks `tenon serve` first. Only for commands that say so in what they print.
fn solver() -> Solver {
    own_solver().served()
}

fn check_file(src: &str, log: &Option<State>, only: Option<&[&str]>, opts: &Opts, sv: &mut Solver) -> Checked {
    let logged = log.as_ref().map(|log| Logged { log, whole: true });
    check_part(src, &Scope { only, ..Default::default() }, logged.as_ref(), opts, sv)
}

fn serve(how: &str) -> ! {
    let own = own_solver();
    let done = match how {
        "" => tenon::serve::start(own.path()).map(|new| ("started", new)),
        "--stop" => tenon::serve::stop(own.path()).map(|was| ("stopped", was)),
        _ => tenon::serve::serve(own).map(|_| ("stopped", true)),
    };
    match done {
        Ok((what, b)) => answer(true, vec![(what, J::Bool(b))]),
        Err(e) => die(&format!("cannot serve: {e}")),
    }
}

fn check(file: &str, args: &[&str]) {
    let mut opts = Opts::default();
    let mut stats = false;
    let mut only: Vec<&str> = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match *a {
            "--stats" => stats = true,
            "--seed" => {
                let n = it.next().unwrap_or_else(|| die("`--seed` needs a value"));
                opts.seed = n.parse().unwrap_or_else(|_| die(&format!("`{n}` is not a seed")));
            }
            _ if a.starts_with("--") => die("check takes [BLOCK...] [--seed N] [--stats]"),
            _ => only.push(a),
        }
    }
    let (src, log) = load(file);
    let mut sv = solver();
    let t = std::time::Instant::now();
    if let (false, Ok(blocks)) = (only.is_empty(), parse(&src)) {
        for n in &only {
            pick(&blocks, n);
        }
    }
    let c = check_file(&src, &log, (!only.is_empty()).then_some(&only), &opts, &mut sv);
    let mut j = c.json;
    if let (true, J::Obj(kv)) = (stats, &mut j) {
        let st = vec![
            ("queries", J::Num(sv.queries as u64)),
            ("remembered", J::Num(sv.remembered as u64)),
            ("solver_ms", J::Num(sv.time.as_millis() as u64)),
            ("total_ms", J::Num(t.elapsed().as_millis() as u64)),
        ];
        kv.push(("stats".into(), obj(st)));
    }
    println!("{j}");
    exit(!c.ok as i32)
}

/// Only code that both solvers prove leaves Tenon.
fn build(file: &str, out: &str) {
    // A refused build must not leave the code of an earlier one for C to link.
    let names = [format!("{out}.s"), format!("{out}.h")];
    for name in &names {
        match std::fs::remove_file(name) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => die(&format!("cannot replace `{name}`: {e}")),
            _ => {}
        }
    }
    let (src, log) = load(file);
    let mut sv = Solver::both().unwrap_or_else(|e| die(&e));
    let c = check_file(&src, &log, None, &Opts::default(), &mut sv);
    let mut j = c.json;
    if c.ok {
        let all: Vec<&Block> = c.blocks.iter().collect();
        let parts = encode::place(&all);
        decode::confirm(&all, &parts).unwrap_or_else(|d| refuse(d.into()));
        let text = cabi::assembly(&c.blocks, &parts);
        for (name, text) in names.iter().zip([text, cabi::header(&c.blocks)]) {
            std::fs::write(name, text).unwrap_or_else(|e| die(&format!("cannot write `{name}`: {e}")));
        }
        let one = |b: &Block| match cabi::prototype(b) {
            Ok(p) => obj(vec![("id", s(&b.name)), ("c", s(p))]),
            Err(m) => obj(vec![("id", s(&b.name)), ("c", J::Null), ("why", s(m))]),
        };
        if let J::Obj(kv) = &mut j {
            kv.push(("exports".into(), J::Arr(c.blocks.iter().map(one).collect())));
        }
    }
    println!("{j}");
    exit(!c.ok as i32)
}

/// Only checked code can be listed or run. Checks the block and everything it calls.
fn accepted(file: &str, block: &str) -> (Block, Flow) {
    let (src, log) = load(file);
    let mut only = vec![block.to_string()];
    if let Ok(blocks) = parse(&src) {
        pick(&blocks, block);
        let mut k = 0;
        while k < only.len() {
            let more = blocks.iter().filter(|b| b.name == only[k]).flat_map(|b| called(b));
            let more: Vec<String> = more.map(String::from).filter(|n| !only.contains(n)).collect();
            only.extend(more);
            k += 1;
        }
    }
    let names: Vec<&str> = only.iter().map(|n| n.as_str()).collect();
    let c = check_file(&src, &log, Some(&names), &Opts::default(), &mut own_solver());
    let level = c.reports.iter().find(|r| r.id == block).map_or(Level::None, |r| r.level);
    if level == Level::None || !c.canonical {
        println!("{}", c.json);
        exit(1)
    }
    let b = pick(&c.blocks, block).clone();
    let f = flow_of(&b, &c.blocks).ok().unwrap();
    (b, f)
}

/// The bytes of a block and all it calls, read back by a decoder of our own.
fn linked(b: &Block, f: &Flow) -> Vec<encode::Placed> {
    let parts = encode::link(b, &f.callees);
    let all: Vec<&Block> = parts.iter().map(|p| if p.id == b.name { b } else { &f.callees[&p.id].b }).collect();
    decode::confirm(&all, &parts).unwrap_or_else(|d| refuse(d.into()));
    parts
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn list(file: &str, block: &str) {
    let (b, f) = accepted(file, block);
    let parts = linked(&b, &f);
    let mut at = 0;
    let mut out = vec![];
    for (it, bytes) in b.body.iter().zip(&parts[0].items) {
        if bytes.is_empty() {
            continue;
        }
        let kv = vec![("at", J::Num(at)), ("bytes", s(hex(bytes))), ("text", s(print_kind(&it.kind)))];
        out.push(obj(kv));
        at += bytes.len() as u64;
    }
    let mut kv = vec![("v", J::Num(1)), ("id", s(b.name)), ("size", J::Num(at)), ("code", J::Arr(out))];
    if parts.len() > 1 {
        // The bytes of `call` depend on where the called blocks are.
        let place = |p: &encode::Placed| obj(vec![("id", s(&p.id)), ("at", J::Num(p.at as u64))]);
        kv.push(("then", J::Arr(parts[1..].iter().map(place).collect())));
    }
    println!("{}", obj(kv));
}

fn run(file: &str, block: &str, args: &[&str]) {
    let (b, f) = accepted(file, block);
    let rs = regions(&b);
    let input = read_input(&b, args).unwrap_or_else(|m| die(&m));
    if interp::allowed(&b, &rs, &input).is_none() {
        die("these inputs do not satisfy every `need` line");
    }
    linked(&b, &f);
    if b.ins.iter().any(|x| tenon::model::is_log(x.reg.0)) {
        die("this block talks to a device, which no program may do under an operating system; `--trace` steps through it on the model");
    }
    if let Some((c, _)) = b.cpu.filter(|c| !c.0.here()) {
        die(&format!("this CPU does not have what the header asks for with `cpu {}`", c.word()));
    }
    let mut kv = vec![("v", J::Num(1)), ("id", s(b.name.clone()))];
    let ok = match native::run(&b, &f.callees, &input, true) {
        Outcome::Signal(n) => {
            kv.push(("signal", J::Num(n as u64)));
            false
        }
        Outcome::Ret { before, after, mem } => {
            let out = |o: &Bind| native::output(&b, &before, &after, o);
            let outs = b.outs.iter().map(|o| {
                (o.name.clone(), out(o).map_or(J::Null, J::Num))
            });
            kv.push(("out", J::Obj(outs.collect())));
            let m = rs.iter().zip(&mem).filter(|x| x.0.mutable && !x.0.ghost).map(|(r, m)| (r.name.clone(), s(hex(m))));
            kv.push(("mem", J::Obj(m.collect())));
            // Compare with the interpreter, which also evaluates the contract.
            let modelled = if interp::cheap(&input) { interp::run(&b, &f, &input) } else { None };
            let same = match modelled {
                Some(Ok(d)) => {
                    let outs = d.outs.iter().zip(&b.outs);
                    rs.iter().zip(d.mem.iter().zip(&mem)).all(|(r, (a, b))| r.ghost || a == b)
                        && outs.into_iter().all(|(x, o)| Some(x.1) == out(o))
                }
                // Too large to interpret: say nothing rather than guess.
                None => {
                    kv.push(("model_agrees", J::Null));
                    kv.insert(1, ("ok", J::Bool(true)));
                    println!("{}", obj(kv));
                    return;
                }
                Some(Err(_)) => false,
            };
            kv.push(("model_agrees", J::Bool(same)));
            same
        }
    };
    kv.insert(1, ("ok", J::Bool(ok)));
    println!("{}", obj(kv));
    exit(!ok as i32)
}

fn flow_or_refuse(b: &Block, all: &[Block]) -> Flow {
    if let Err(d) = tenon::contract::resolve(b) {
        refuse(d.into());
    }
    flow_of(b, all).unwrap_or_else(|mut d| refuse(d.remove(0).into()))
}

/// Uses the instruction model only, never the CPU, so the block need not be accepted.
fn trace(file: &str, block: &str, args: &[&str]) {
    let blocks = parsed(&load(file).0);
    let b = pick(&blocks, block);
    let f = flow_or_refuse(b, &blocks);
    let input = read_input(b, args).unwrap_or_else(|m| die(&m));
    if !interp::cheap(&input) {
        die("use regions of at most 2048 bytes in total");
    }
    if interp::allowed(b, &regions(b), &input).is_none() {
        die("these inputs do not satisfy every `need` line");
    }
    let (ok, kv) = known::trace(b, &f, &input);
    answer(ok, kv)
}

fn what_is_known(file: &str, line: &str) {
    let blocks = parsed(&load(file).0);
    let n: usize = line.parse().unwrap_or_else(|_| die(&format!("`{line}` is not a line number")));
    let Some(b) = blocks.iter().rfind(|b| b.line <= n) else { die("no block at this line") };
    let f = flow_or_refuse(b, &blocks);
    match known::at_line(b, &f, n) {
        Ok(kv) => answer(true, kv),
        Err(d) => refuse(d.into()),
    }
}
