use std::process::exit;
use tenon::check::{check_source, Level};
use tenon::contract::regions;
use tenon::interp::{self, Input};
use tenon::json::{obj, s, J};
use tenon::native::{self, Outcome};
use tenon::solve::Solver;
use tenon::syntax::*;
use tenon::{encode, flow};

const USAGE: &str = "usage:
  tenon check FILE [--stats]        check every block, print one JSON report
  tenon run FILE BLOCK [NAME=VALUE] run a checked block on this CPU
  tenon list FILE BLOCK             show the exact bytes of each instruction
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
        ["check", file] => check(file, false),
        ["check", file, "--stats"] => check(file, true),
        ["run", file, block, ..] => run(file, block, &a[3..]),
        ["list", file, block] => list(file, block),
        _ => {
            eprintln!("{USAGE}");
            exit(2)
        }
    }
}

fn read(file: &str) -> String {
    std::fs::read_to_string(file).unwrap_or_else(|e| die(&format!("cannot read `{file}`: {e}")))
}
fn solver() -> Solver {
    Solver::new().unwrap_or_else(|e| die(&e))
}

fn check(file: &str, stats: bool) {
    let src = read(file);
    let mut sv = solver();
    let t = std::time::Instant::now();
    let c = check_source(&src, &mut sv);
    let mut j = c.json;
    if let (true, J::Obj(kv)) = (stats, &mut j) {
        let st = vec![
            ("queries", J::Num(sv.queries as u64)),
            ("solver_ms", J::Num(sv.time.as_millis() as u64)),
            ("total_ms", J::Num(t.elapsed().as_millis() as u64)),
        ];
        kv.push(("stats".into(), obj(st)));
    }
    println!("{j}");
    exit(!c.ok as i32)
}

/// Only checked code can be listed or run.
fn accepted(file: &str, block: &str) -> Block {
    let src = read(file);
    let c = check_source(&src, &mut solver());
    let Some(i) = c.blocks.iter().position(|b| b.name == block) else {
        if c.blocks.is_empty() {
            println!("{}", c.json);
            exit(1)
        }
        die(&format!("no block `{block}`"))
    };
    if c.reports[i].level == Level::None || print(&c.blocks) != src {
        println!("{}", c.json);
        exit(1)
    }
    c.blocks[i].clone()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn list(file: &str, block: &str) {
    let b = accepted(file, block);
    let mut at = 0;
    let mut out = vec![];
    for (it, bytes) in b.body.iter().zip(encode::assemble(&b)) {
        if bytes.is_empty() {
            continue;
        }
        let kv = vec![("at", J::Num(at)), ("bytes", s(hex(&bytes))), ("text", s(print_kind(&it.kind)))];
        out.push(obj(kv));
        at += bytes.len() as u64;
    }
    println!("{}", obj(vec![("v", J::Num(1)), ("id", s(b.name)), ("size", J::Num(at)), ("code", J::Arr(out))]));
}

fn bytes(v: &str) -> Option<Vec<u8>> {
    if let Some(t) = v.strip_prefix("text:") {
        return Some(t.as_bytes().to_vec());
    }
    let h = v.strip_prefix("0x")?;
    if h.len() % 2 != 0 || !h.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).ok()).collect()
}

fn run(file: &str, block: &str, args: &[&str]) {
    let b = accepted(file, block);
    let rs = regions(&b);
    let mut given: Vec<(&str, &str)> = vec![];
    for a in args {
        let kv = a.split_once('=').unwrap_or_else(|| die(&format!("`{a}` is not NAME=VALUE")));
        if !b.ins.iter().any(|x| x.name == kv.0) || given.iter().any(|g| g.0 == kv.0) {
            die(&format!("`{}` is not an input, or is given twice", kv.0));
        }
        given.push(kv);
    }
    let get = |n: &str| given.iter().find(|g| g.0 == n).map(|g| g.1);
    let mut ints = vec![];
    for x in &b.ins {
        if let Ty::Int(w) = x.ty {
            let v = get(&x.name).unwrap_or_else(|| die(&format!("give a value for `{}`", x.name)));
            let n = match v.strip_prefix("0x") {
                Some(h) => u64::from_str_radix(h, 16),
                None => v.parse(),
            };
            match n {
                Ok(n) if n <= tenon::term::mask(w) => ints.push((x.name.clone(), n)),
                _ => die(&format!("`{v}` is not a u{w}")),
            }
        }
    }
    let mut mem = vec![];
    for r in &rs {
        let n = match &r.len {
            Len::Num(n) => *n,
            Len::Name(l) => ints.iter().find(|x| x.0 == *l).unwrap().1,
        };
        let n = n.checked_mul(r.elem as u64).filter(|n| *n <= 1 << 26);
        let n = n.unwrap_or_else(|| die(&format!("`{}` is too large to run here", r.name))) as usize;
        let m = match get(&r.name) {
            Some(v) => bytes(v).unwrap_or_else(|| die(&format!("`{v}` is not 0x hex bytes or text:"))),
            None if r.mutable => vec![0; n],
            None => die(&format!("give bytes for `{}`", r.name)),
        };
        if m.len() != n {
            die(&format!("`{}` has {} bytes but needs {n}", r.name, m.len()));
        }
        mem.push(m);
    }
    let input = Input { ints, mem };
    if interp::allowed(&b, &rs, &input).is_none() {
        die("these inputs do not satisfy every `need` line");
    }
    let mut kv = vec![("v", J::Num(1)), ("id", s(b.name.clone()))];
    let ok = match native::run(&b, &input, true) {
        Outcome::Signal(n) => {
            kv.push(("signal", J::Num(n as u64)));
            false
        }
        Outcome::Ret { after, mem, .. } => {
            let outs = b.outs.iter().map(|o| {
                (o.name.clone(), J::Num(after.r[o.reg.0 as usize] & tenon::term::mask(o.reg.1)))
            });
            kv.push(("out", J::Obj(outs.collect())));
            let m = rs.iter().zip(&mem).filter(|x| x.0.mutable).map(|(r, m)| (r.name.clone(), s(hex(m))));
            kv.push(("mem", J::Obj(m.collect())));
            // Compare with the interpreter, which also evaluates the contract.
            let f = flow::analyze(&b).ok().unwrap();
            let modelled = if interp::cheap(&input) { interp::run(&b, &f, &input) } else { None };
            let same = match modelled {
                Some(Ok(d)) => {
                    let outs = d.outs.iter().zip(&b.outs);
                    d.mem == mem
                        && outs.into_iter().all(|(x, o)| x.1 == after.r[o.reg.0 as usize] & tenon::term::mask(o.reg.1))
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
