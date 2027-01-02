//! Attacks on a contract by an agent that has seen only the task and the header (SPEC section 7, check 5).
//!
//! The tool confirms the facts of an attack. Whether the result is wrong for
//! the task is the challenger's claim, and another agent has to settle it.
use crate::calls::flow_of;
use crate::check::{check_block, Level, Opts};
use crate::contract::*;
use crate::interp::{self, Input};
use crate::json::{s, J};
use crate::mutate::{input_json, result_json};
use crate::solve::Solver;
use crate::syntax::*;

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
fn number(v: &str, w: u8) -> Result<u64, String> {
    let n = match v.strip_prefix("0x") {
        Some(h) => u64::from_str_radix(h, 16),
        None => v.parse(),
    };
    n.ok().filter(|n| *n <= crate::term::mask(w)).ok_or(format!("`{v}` is not a u{w}"))
}
type Args<'a> = Vec<(&'a str, &'a str)>;
fn pairs<'a>(args: &[&'a str], known: &[&str]) -> Result<Args<'a>, String> {
    let mut out: Args = vec![];
    for a in args {
        let kv = a.split_once('=').ok_or(format!("`{a}` is not NAME=VALUE"))?;
        if out.iter().any(|g| g.0 == kv.0) {
            return Err(format!("`{}` is given twice", kv.0));
        }
        if !known.contains(&kv.0) {
            return Err(format!("`{}` is not a name that fits here; use {}", kv.0, known.join(", ")));
        }
        out.push(kv);
    }
    Ok(out)
}

/// Input values from `NAME=VALUE`. A `&mut` region that is not given is zeros.
pub fn read_input(b: &Block, args: &[&str]) -> Result<Input, String> {
    let given = pairs(args, &b.ins.iter().map(|x| x.name.as_str()).collect::<Vec<_>>())?;
    let get = |n: &str| given.iter().find(|g| g.0 == n).map(|g| g.1);
    let mut ints = vec![];
    for x in &b.ins {
        if let Some(w) = x.ty.number() {
            let v = get(&x.name).ok_or(format!("give a value for `{}`", x.name))?;
            ints.push((x.name.clone(), number(v, w)?));
        }
    }
    if !pointers_fit(b, &regions(b), &ints) {
        return Err("a `ptr` input is the index of an element of its region, or 0xffffffffffffffff for null".into());
    }
    let mut mem = vec![];
    for r in &regions(b) {
        let n = match &r.len {
            Len::Num(n) => *n,
            Len::Name(l) => ints.iter().find(|x| x.0 == *l).unwrap().1,
        };
        let n = n.checked_mul(r.elem as u64).filter(|n| *n <= 1 << 26);
        let n = n.ok_or(format!("`{}` is too large to run here", r.name))? as usize;
        let m = match get(&r.name) {
            Some(v) => bytes(v).ok_or(format!("`{v}` is not 0x hex bytes or text:"))?,
            None if r.mutable => vec![0; n],
            None if n == 0 => vec![],
            None => return Err(format!("give bytes for `{}`", r.name)),
        };
        if m.len() != n {
            return Err(format!("`{}` has {} bytes but needs {n}", r.name, m.len()));
        }
        mem.push(m);
    }
    Ok(Input { ints, mem })
}

pub enum Attack<'a> {
    /// The task allows this input, but `need` refuses it.
    Refused,
    /// The contract accepts this result.
    Result(Vec<&'a str>),
    /// This program is accepted, and gives a wrong result on this input.
    Code(&'a str),
}

/// `all` is the file that `b` belongs to.
/// The confirmed facts, or why the attack fails. The outer error is bad usage.
pub fn confirm(b: &Block, all: &[Block], input: &[&str], a: &Attack, sv: &mut Solver) -> Result<Result<J, String>, String> {
    resolve(b).map_err(|d| format!("the block has a broken header: {}", d.msg))?;
    let i = read_input(b, input)?;
    let rs = regions(b);
    if !interp::cheap(&i) {
        return Err("use regions of at most 2048 bytes in total".into());
    }
    let allowed = interp::allowed(b, &rs, &i).is_some();
    let claim = |kind: &str, more: Vec<(&'static str, J)>| {
        let kv = [("kind", s(kind))].into_iter().chain(input_json(&rs, &i)).chain(more);
        J::Obj(kv.map(|(k, v)| (k.to_string(), v)).collect())
    };
    if let Attack::Refused = a {
        return Ok(match allowed {
            true => Err("this input satisfies every `need` line; give a wrong result with --result or --code".into()),
            false => Ok(claim("refused-input", vec![])),
        });
    }
    if !allowed {
        return Ok(Err("this input does not satisfy every `need` line, so the contract promises nothing for it".into()));
    }
    match a {
        Attack::Refused => unreachable!(),
        Attack::Result(args) => {
            let outs = b.outs.iter().map(|o| o.name.as_str());
            let names: Vec<&str> = outs.chain(rs.iter().filter(|r| r.mutable).map(|r| r.name.as_str())).collect();
            let given = pairs(args, &names)?;
            let get = |n: &str| given.iter().find(|g| g.0 == n).map(|g| g.1).ok_or(format!("give the final `{n}`"));
            let mut outs = vec![];
            for o in &b.outs {
                outs.push((o.name.clone(), number(get(&o.name)?, o.reg.1)?));
            }
            let all: Vec<_> = i.ints.iter().chain(&outs).cloned().collect();
            if !pointers_fit(b, &rs, &all) {
                return Ok(Err("no code can give this result: a `ptr` is the index of an element of its region, or 0xffffffffffffffff for null".into()));
            }
            let mut mem = i.mem.clone();
            for (r, m) in rs.iter().zip(&mut mem).filter(|x| x.0.mutable && !x.1.is_empty()) {
                let v = bytes(get(&r.name)?).filter(|v| v.len() == m.len());
                *m = v.ok_or(format!("the final `{}` needs {} bytes, as 0x hex or text:", r.name, m.len()))?;
            }
            let ints = |n: &str| i.ints.iter().chain(&outs).find(|x| x.0 == n).map(|x| x.1);
            let w = World { b, regions: &rs, ints: &ints, reg: &|_| None, now: &mem, entry: &i.mem, seqs: &Default::default() };
            Ok(match b.give.iter().find(|c| w.truth(&c.e) != Ok(true)) {
                Some(c) => Err(format!("the contract refuses this result: `give {}` is false or cannot be tried on it", print_expr(&c.e))),
                None => Ok(claim("accepted-result", vec![("result", result_json(&rs, &outs, &mem))])),
            })
        }
        Attack::Code(text) => {
            let code = parse(text).map_err(|d| format!("the attack does not parse, line {}: {}", d.line, d.msg))?;
            let [c] = &code[..] else { return Err("the attack must be one block".into()) };
            if print_contract(c) != print_contract(b) {
                return Err("the attack must keep the header exactly".into());
            }
            let r = check_block(c, all, &Opts::default(), sv);
            if r.level != Level::Proven {
                let m = r.problems.first().map_or(String::new(), |p| format!(": {} at line {}, {}", p.d.code, p.d.line, p.d.msg));
                return Ok(Err(format!("Tenon does not accept this code{m}")));
            }
            let f = flow_of(c, all).ok().unwrap();
            Ok(match interp::run(c, &f, &i) {
                Some(Ok(d)) => {
                    let result = result_json(&rs, &d.outs, &d.mem);
                    Ok(claim("accepted-code", vec![("result", result), ("code", s(*text))]))
                }
                _ => Err("the code did not finish on this input within the step limit".into()),
            })
        }
    }
}
