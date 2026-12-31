//! `def` with parameters: a name for a condition that is said of several things.
use tenon::check::{check_source, Checked, Level};
use tenon::contract::resolve;
use tenon::solve::Solver;
use tenon::syntax::*;

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
fn codes(c: &Checked) -> Vec<&'static str> {
    c.reports.iter().flat_map(|r| r.problems.iter().map(|p| p.d.code)).collect()
}
fn block(head: &str, body: &str) -> String {
    let ind = |t: &str| t.split(" / ").map(|l| if l.starts_with("loop") || l.starts_with('@') { format!("{l}\n") } else { format!("  {l}\n") }).collect::<String>();
    format!("block t\n{}{{\n{}}}\n", ind(head), ind(body))
}
const SKIP: &str = "in rdi = b: &[u8; n] / in rsi = n: u64 / out rax = r: u64 / clobber flags / stack 0";
const SKIP_BODY: &str = "xor eax, eax / cmp rax, rsi / jae @done / loop @next / inv rax < n / inv forall k in 0..rax: BLANK(b[k]) / dec n - rax / \
     cmp byte [rdi + rax], 32 / je @on / cmp byte [rdi + rax], 9 / jne @done / @on: / add rax, 1 / cmp rax, rsi / jb @next / @done: / ret";

/// Every kind of line that may use one, and a use means what the text says that it stands for.
#[test]
fn a_use_means_its_text() {
    let named = |def: &str, give: &str| {
        let src = block(&format!("{SKIP} / {def} / give r <= n / give forall k in 0..r: blank(b[k]) / {give}"), &SKIP_BODY.replace("BLANK", "blank"));
        assert_eq!(print_block(&parse(&src).unwrap()[0]), src);
        check(&src)
    };
    let c = named("def blank(c) = c == 32 || c == 9", "give r < n => !blank(b[r])");
    assert!(c.ok && c.reports[0].level == Level::Proven, "{}", c.json);
    // Another meaning, and a use on the wrong thing, are refused. So is a contract that no longer fixes the result.
    let wrong = |def: &str, give: &str, code: &str| {
        let c = named(def, give);
        assert!(codes(&c).contains(&code), "{def} / {give}: {}", c.json);
    };
    wrong("def blank(c) = c == 32", "give r < n => !blank(b[r])", "E-INV");
    wrong("def blank(c) = c == 32 || c == 9 || c == 10", "give r < n => !blank(b[r])", "E-GIVE");
    wrong("def blank(c) = c == 32 || c == 9", "give r < n => blank(b[r])", "E-GIVE");
    wrong("def blank(c) = c == 32 || c == 9", "give r > 0 => blank(b[r - 1])", "C-WEAK");
    // Nor does a name hide that a line makes no sense.
    wrong("def blank(c) = c == 32 || c == 9", "give !blank(b[r])", "C-UNDEF");
    wrong("def blank(c) = c + 1 == 33 || c - 1 == 8", "give r < n => !blank(b[r])", "C-UNDEF");
}

/// An argument is read where it is used: an element of a region that changes, now or on entry.
#[test]
fn arguments_keep_their_moment() {
    let head = "in rdi = d: &mut [u64; 2] / clobber none / stack 0 / def big(x, y) = x > 9 && y != x / def was = big(d[0], 5)";
    let body = "mov qword [rdi], 7 / ret";
    let ok = |g: &str| check(&block(&format!("{head} / {g} / give d[0] == 7 / give d[1] == old d[1]"), body));
    for g in ["give !big(d[0], 3)", "give was => big(old d[0], 5)", "give big(old d[0], d[0]) => old d[0] > 9", "need big(d[0], d[1]) / give old d[0] > 9 && was"] {
        let c = ok(g);
        assert!(c.ok, "{g}: {}", c.json);
    }
    for g in ["give big(d[0], 3)", "give was => big(d[0], 5)", "give !big(old d[0], 3)"] {
        assert!(codes(&ok(g)).contains(&"E-GIVE"), "{g}");
    }
}

/// The meaning is the text with the arguments in brackets, whatever stands around it and however deep.
#[test]
fn written_out() {
    let head = "in rdi = b: &[u8; n] / in rsi = n: u64 / in rdx = m: u64 / clobber none / stack 0 / def half = n >> 1 / \
         def twice(x) = x * 2 / def at(i, c) = i < n && b[i] == c / def both(i, j) = at(twice(i), half) || at(j, i) / def same(x) = x / seq q[0] = 0, q[k + 1] = q[same(k)] ^ same(q[k]), k < n";
    let line = |g: &str| {
        let b = parse(&block(&format!("{head} / give {g}"), "ret")).unwrap().remove(0);
        resolve(&b).unwrap_or_else(|d| panic!("{g}: {}", d.msg));
        assert_eq!(print_expr(&b.give[0].e), g);
        plain(b.give[0].e.clone())
    };
    /// The same without the names.
    fn plain(e: Expr) -> Expr {
        let p = |e: Box<Expr>| Box::new(plain(*e));
        match e {
            Expr::Call { is, .. } => plain(*is),
            Expr::Bin(o, x, y) => Expr::Bin(o, p(x), p(y)),
            Expr::Implies(x, y) => Expr::Implies(p(x), p(y)),
            Expr::Not(x) => Expr::Not(p(x)),
            Expr::If(x, y, z) => Expr::If(p(x), p(y), p(z)),
            Expr::Elem { old, region, ix } => Expr::Elem { old, region, ix: p(ix) },
            Expr::Forall { some, var, lo, hi, body } => Expr::Forall { some, var, lo: p(lo), hi: p(hi), body: p(body) },
            e => e,
        }
    }
    for (named, text) in [
        ("twice(m + 1) == 8", "(m + 1) * 2 == 8"),
        ("m == 0 => twice(twice(m)) + 1 == 1", "m == 0 => m * 2 * 2 + 1 == 1"),
        ("!at(m, 3)", "!(m < n && b[m] == 3)"),
        ("forall k in 0..twice(3): at(k, m) => k < n", "forall k in 0..3 * 2: k < n && b[k] == m => k < n"),
        ("both(m, 1)", "m * 2 < n && b[m * 2] == half || 1 < n && b[1] == m"),
        // `j` and `i` are names of parameters elsewhere, and variables here.
        ("forall j in 0..n: forall i in 0..j: both(j, i)", "forall j in 0..n: forall i in 0..j: j * 2 < n && b[j * 2] == half || i < n && b[i] == j"),
        ("exists c in 0..n: at(c, b[c])", "exists c in 0..n: c < n && b[c] == b[c]"),
        ("forall k in 0..n: q[k] >= twice(q[twice(k) >> 1])", "forall k in 0..n: q[k] >= q[k * 2 >> 1] * 2"),
        ("(if at(0, 1) then twice(1) else 0) < 3", "(if 0 < n && b[0] == 1 then 1 * 2 else 0) < 3"),
    ] {
        assert_eq!(line(named), line(text), "{named}");
    }
}

#[test]
fn wrong_use_is_refused() {
    let say = |defs: &str, rest: &str| {
        let head = "in rdi = b: &[u8; n] / in rsi = n: u64 / in rdx = d: &mut [u64; 4] / out rax = r: u64 / clobber none / stack 0";
        match parse(&block(&format!("{head} / {defs} / {rest}"), "ret")).and_then(|b| resolve(&b[0])) {
            Err(d) => (d.code, d.line, d.msg),
            Ok(()) => ("", 0, String::new()),
        }
    };
    assert_eq!(say("def f(x) = x > 1", "give f(r)").0, "");
    for (defs, rest, line, msg) in [
        ("def f(x) = x > 1", "give f(r, n)", 9, "`f` takes 1 arguments, not 2"),
        ("def f(x, y) = x > y", "give f(r)", 9, "`f` takes 2 arguments, not 1"),
        ("def f(x) = x > 1", "give f", 9, "`f` needs its arguments: `f(x)`"),
        ("def f = n > 1", "give f(r)", 9, "`f` takes 0 arguments, not 1"),
        ("def f(x) = x > 1", "give g(r)", 9, "`g(..)`: no `def` above has this name"),
        ("def f(x) = g(x) / def g(x) = x > 1", "give f(r)", 8, "`g(..)`: no `def` above has this name"),
        ("def f(x) = f(x)", "give r == 1", 8, "`f(..)`: no `def` above has this name"),
        ("def f(x) = n > 1", "give f(r)", 8, "`f` does not use `x`"),
        ("def g(x) = x > 1 / def f(x, y) = g(y)", "give f(r, n)", 9, "`f` does not use `x`"),
        ("def f(x, x) = x > 1", "give f(r, r)", 8, "`x` is already a name"),
        ("def f(n) = n > 1", "give f(r)", 8, "`n` is already a name"),
        ("def f(r) = r > 1", "give f(r)", 8, "`r` is already a name"),
        ("def f(f) = f > 1", "give f(r)", 8, "`f` is already a name"),
        ("def f(q) = q > 1", "seq q[0] = 0, q[k + 1] = q[k], k < n / give f(r)", 8, "`q` is already a name"),
        ("def f(x) = x > 1 / def f(x) = x > 2", "give f(r)", 9, "`f` is defined twice"),
        ("def b(x) = x > 1", "give b(r)", 8, "`b` is defined twice"),
        ("def f(x) = d[x] > 1", "give f(1)", 8, "`d` can change, so a `def` with parameters cannot read it; hand the element over: `f(d[i])`"),
        ("def f(x) = d[0..2] > x", "give f(1)", 8, "`d` can change, so a `def` with parameters cannot read it; hand the element over: `f(d[i])`"),
        ("def g(x) = x > 1 / def f(x) = g(d[x])", "give f(1)", 9, "`d` can change, so a `def` with parameters cannot read it; hand the element over: `f(d[i])`"),
        ("def f(x) = x > r", "give f(1)", 8, "`r` is an output; it exists only in `give`"),
        ("def f(x) = x[0] > x", "give f(1)", 8, "`x` is not a region"),
        ("def f(x) = x > rax", "give f(1)", 8, "register `rax` may only be named in `inv` and `dec`"),
        ("def f(x) = (forall k in 0..x: b[k] == 0)", "give f(1)", 8, "`forall` and `exists` may only start a line, or follow `=>` or `forall ..:`"),
        ("def f(x) = x > 1", "give f(n > 1)", 9, ""),
        ("def f(x) = x > 1", "give f((n > 1))", 9, "`n > 1` must be a number"),
        ("def f(x) = x > 1", "give f(d[0..2])", 9, "`d[0..2]` must be a number"),
        ("def f(x) = x > 1", "give f(d)", 9, "`d` is a region; read an element with `d[i]`"),
        ("def f(x) = x > 1", "give f(r) == 1", 9, ""),
        ("def f(x) = x + 1", "give f(r)", 9, "this line must be true or false"),
        ("def f(x) = x > 1", "need f(r) / give r == 1", 9, "`r` is an output; it exists only in `give`"),
        ("def f(x) = x > 1", "need f(old d[0]) / give r == 1", 9, "`old` is only for `give`, `inv` and `dec`; here memory already means entry"),
        ("def f(x) = b[x] + 0", "give r == 1 / loose d[f(0)..2]", 10, "a `loose` range cannot read memory; name the value with `def` first"),
        ("def f(x) = x + 1", "seq q[0] = 0, q[k + 1] = q[f(k)], k < n / give r == 1", 9, "a step may only use the element before it, `q[k]`"),
        ("def f() = n > 1", "give f(r)", 8, ""),
        ("def f(x) = x > 1", "give f()", 9, ""),
        ("def f(2) = 2 > 1", "give f(2)", 8, ""),
        ("def f(x) = x > 1", "give old f(r)", 9, ""),
    ] {
        let (code, at, said) = say(defs, rest);
        assert!(code == "E-PARSE" && at == line && (msg.is_empty() || said == msg), "{defs} / {rest}: {code} {at} {said}");
    }
}

/// In a `live` line memory is what it holds at each access, and a value taken on entry stays out, by whatever name.
#[test]
fn a_live_line_takes_no_value_from_entry() {
    let say = |def: &str, rule: &str| {
        let src = block(&format!("in rdi = d: &mut [u64; 4] / clobber none / stack 0 / {def} / live d[i]: {rule} / give d[0] == old d[0]"), "ret");
        parse(&src).and_then(|b| resolve(&b[0])).map_err(|d| d.msg)
    };
    assert_eq!(say("def f(x) = x < 2", "f(i)"), Ok(()));
    let no = Err("`e` reads memory as it was on entry, but this line is about each moment; write the element out".to_string());
    assert_eq!(say("def e = d[3] / def f(x) = x < e", "f(i)"), no);
    assert_eq!(say("def e = d[3] / def f(x) = x < 2", "f(e)"), no);
}

/// Names that use names could make a short text endless.
/// Each `*` doubles the length here, so a few lines would keep the checker busy for minutes.
#[test]
fn a_wide_number_has_a_largest_length() {
    let src = |defs: &str, g: &str| block(&format!("in rdi = d: &mut [u64; 64] / in rsi = a: &[u64; 32] / clobber none / stack 0 / {defs}{g}"), "ret");
    let says = |defs: &str, g: &str| check(&src(defs, g)).json.to_string();
    let squares = |from: &str, n: usize| (1..=n).fold(format!("def w0 = {from} / "), |s, k| format!("{s}def w{k} = w{0} * w{0} / ", k - 1));
    // The product of two of the widest, and shorter ones up to the same length.
    let kept = "forall i in 0..64: d[i] == old d[i]";
    for (defs, g) in [
        ("def p = a[0..32] * a[0..32] / ".to_string(), "p == p"),
        (squares("a[0..2]", 5), "w5 == w5"),
        ("def s = a[0..31] * a[0..32] + a[0] / ".to_string(), "s == s"),
        ("def s = (if a[0] == 0 then a[0..2] else a[0..32]) * a[0..32] - a[0..32] * a[0..32] / ".to_string(), "s == s"),
    ] {
        assert!(resolve(&parse(&src(&defs, &format!("give {kept} / give {g}"))).unwrap()[0]).is_ok(), "{defs}");
    }
    for (defs, g, n) in [
        ("def p = a[0..32] * a[0..32] * 1 / ".to_string(), "p == 0", 65),
        ("def p = a[0..32] * a[0..32] + 1 / ".to_string(), "p == 0", 65),
        ("def p = 1 + a[0..32] * a[0..32] / ".to_string(), "p == 0", 65),
        (squares("a[0..2]", 6), "w6 == 0", 128),
        (squares("a[0..32]", 6), "w6 == 0", 128),
        ("def s = (if a[0] == 0 then a[0..2] else a[0..32]) * a[0..32] * a[0..2] / ".to_string(), "s == 0", 66),
        ("def s = (if a[0] == 0 then a[0..32] else a[0..2]) * a[0..32] * a[0..2] / ".to_string(), "s == 0", 66),
        (String::new(), "d[0..32] * a[0..32] * a[0] == 0", 65),
    ] {
        let j = says(&defs, &format!("give {g}"));
        assert!(j.contains("E-PARSE") && j.contains(&format!("a wide number of {n} elements; 64 is the most")), "{defs} {g}: {j}");
    }
}

#[test]
fn a_line_has_a_largest_size() {
    let defs = |n: usize| (1..=n).fold("def f0(x) = x ^ x".to_string(), |s, k| format!("{s} / def f{k}(x) = f{0}(x) ^ f{0}(x)", k - 1));
    let src = |n: usize, g: &str| block(&format!("in rdi = a: u64 / clobber none / stack 0 / {} / give {g}", defs(n)), "ret");
    assert!(check(&src(5, "f5(a) == 0")).ok);
    for n in [12, 60] {
        let c = check(&src(n, "a == a"));
        assert!(c.json.to_string().contains("this line has more than 4000 pieces"), "{}", c.json);
    }
    // The same with names that take nothing.
    let old = (1..=60).fold("def g0 = a ^ a".to_string(), |s, k| format!("{s} / def g{k} = g{0} ^ g{0}", k - 1));
    let c = check(&block(&format!("in rdi = a: u64 / clobber none / stack 0 / {old} / give g3 == 0"), "ret"));
    assert!(c.json.to_string().contains("this line has more than 4000 pieces"), "{}", c.json);
    // Many uses inside each other take no longer than their size says.
    let nest = |f: &str, n: usize, x: &str| format!("{}{x}{}", format!("{f}(").repeat(n), ")".repeat(n));
    let defs = format!("def same(x) = x / def g(x) = x{} / def h(x) = {}", " | 0".repeat(62), nest("g", 30, "x"));
    let one = format!("give {} == a", nest("same", 100, "h(a)"));
    let start = std::time::Instant::now();
    let b = parse(&block(&format!("in rdi = a: u64 / clobber none / stack 0 / {defs}{}", format!(" / {one}").repeat(10)), "ret")).unwrap();
    assert!(resolve(&b[0]).is_ok() && start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    // As deep as it gets, on a thread with the usual stack.
    let long = format!("def f0(x) = x{}", " + 0".repeat(190));
    let deep = block(&format!("in rdi = a: u64 / clobber none / stack 0 / {long} / give {}a{} == a", "f0(".repeat(10), ")".repeat(10)), "ret");
    let c = check(&deep);
    assert!(c.ok, "{}", c.json);
}
