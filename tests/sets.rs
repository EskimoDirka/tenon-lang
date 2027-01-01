//! `defs NAME` and `use NAME` (SPEC section 6): definitions that several blocks share.
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tenon::check::{check_source, Checked, Level};
use tenon::edit;
use tenon::json::{self, J};
use tenon::keys::{Identity, TRUST_FILE};
use tenon::solve::Solver;
use tenon::syntax::*;

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
const SETS: &str = "defs bits\n  def low(w) = w & 0xffffffff\n  def plus(v, w) = low(low(v) + low(w))\n  def twice(a) = plus(a, a)\n\ndefs limits\n  def most = 1000\n  def small(a) = a < most\n";
/// A block that doubles `a`. `lines` come after `stack`.
fn double(name: &str, input: &str, lines: &str, gives: &str) -> String {
    format!("block {name}\n  in edi = {input}: u32\n  out eax = r: u32\n  clobber flags\n  stack 0\n{lines}  give {gives}\n{{\n  mov eax, edi\n  add eax, edi\n  ret\n}}\n")
}
fn file(block: &str) -> String {
    format!("{SETS}\n{block}")
}
fn only(src: &str) -> Block {
    parse(src).unwrap_or_else(|d| panic!("{}: {}\n{src}", d.line, d.msg)).remove(0)
}

#[test]
fn a_block_means_the_same_with_its_own_lines() {
    let used = file(&double("t", "x", "  use bits\n", "r == twice(x)"));
    let own = double("t", "x", "  def low(w) = w & 0xffffffff\n  def plus(v, w) = low(low(v) + low(w))\n  def twice(a) = plus(a, a)\n", "r == twice(x)");
    let (a, b) = (check(&used), check(&own));
    assert!(a.ok && b.ok && a.reports[0].level == Level::Proven, "{}", a.json);
    assert_eq!((&a.reports[0].rev, &a.reports[0].crev), (&b.reports[0].rev, &b.reports[0].crev));
    assert_eq!(print_block(&a.blocks[0]), own);
    assert_eq!(print_source(&read(&used, &[]).unwrap()), used);
    // Only what it needs.
    let part = only(&file(&double("t", "x", "  use bits\n", "r == low(2 * x)")));
    assert_eq!(part.defs.len(), 1);
    assert!(print_header(&part).contains("  def low(w) = w & 0xffffffff\n  give r == low(2 * x)\n"));
    // Parameters and variables are no names of the set, and `low` is needed by what it is called for.
    for (lines, gives) in [
        ("  use odd\n  use more\n", "r == last(both(x))"),
        ("  use odd\n  use more\n  def own(w, i) = w + i\n", "r == last(both(x)) && own(r, 1) == r + 1"),
        ("  use odd\n  use more\n", "r == last(both(x))\n  give forall i in 0..9: i < 9"),
        ("  use odd\n  use more\n  seq i2[0] = 0, i2[w + 1] = w & 1, w < 9\n", "r == last(both(x))"),
    ] {
        let odd = format!("defs odd\n  def w = 5\n  def i = 6\n  def both(p) = 2 * p\n\ndefs more\n  def last(w) = w & 0xffffffff\n\n{}", double("t", "x", lines, gives));
        let b = only(&odd);
        assert_eq!(b.shared, 2, "{}", print_block(&b));
        assert!(check(&odd).ok, "{odd}");
    }
    // Two sets, and definitions of its own on top of them, also needed in a loop only.
    let both = only(&file(&double("t", "x", "  use bits\n  use limits\n  def fits = small(x)\n  need fits\n", "r == twice(x)")));
    assert_eq!(both.defs.iter().map(|d| d.0.as_str()).collect::<Vec<_>>(), ["low", "plus", "twice", "most", "small", "fits"]);
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/samples/copy.tn")).unwrap();
    let with = format!("defs same\n  def equal(p, q) = p == q\n\n{}", src.replace("  stack 0\n", "  stack 0\n  use same\n").replace("inv forall i in 0..rcx: dst[i] == src[i]", "inv forall i in 0..rcx: equal(dst[i], src[i])"));
    let c = check(&with);
    assert!(c.ok, "{}", c.json);
}
/// A parameter with the name of an input gets another one, in every part of the line. A rule for `live` can use a set too.
#[test]
fn every_part_of_a_line_is_looked_at() {
    let pick = |a: &str| format!("  def pick({a}) = if {a} == 0 then {a} else if {a} < 9 then {a} + 1 else {a}\n");
    let b = only(&format!("defs cases\n{}\n{}", pick("a"), double("t", "a", "  use cases\n", "r == r || pick(7) == a")));
    assert!(print_header(&b).contains(&pick("a2")), "{}", print_header(&b));
    for (one, code) in [(1, None), (2, Some("E-LIVE"))] {
        let c = check(&format!("defs s\n  def on(v) = v == {one}\n\nblock t\n  in rdi = b: &[u8; 8]\n  in rsi = m: u64\n  out al = r: u8\n  clobber none\n  stack 0\n  use s\n  live b[i]: on(m)\n  need m == 1\n  give r == b[3]\n{{\n  mov al, byte [rdi + 3]\n  ret\n}}\n"));
        assert_eq!((c.ok, code.is_none_or(|e| c.json.to_string().contains(e))), (code.is_none(), true), "{}", c.json);
    }
}
#[test]
fn wrong_lines_are_refused() {
    let t = |lines: &str, gives: &str| double("t", "x", lines, gives);
    for (src, line, says) in [
        (format!("defs bits\n\n{}", t("", "r == r")), 1, "at least one `def`"),
        (format!("defs bits\n  def low(w) = w & x\n\n{}", t("  use bits\n", "r == low(x)")), 2, "`x`"),
        (format!("defs bits\n  def low(w) = d[w]\n\n{}", t("  use bits\n", "r == low(x)")), 2, "`d`"),
        (format!("defs bits\n  def low(w) = w & rax\n\n{}", t("  use bits\n", "r == low(x)")), 2, "rax"),
        (format!("defs bits\n  def low(w) = high(w)\n  def high(w) = w >> 32\n\n{}", t("  use bits\n", "r == low(x)")), 2, "`high(..)`: no `def` above"),
        (format!("defs bits\n  def low(w) = 7\n\n{}", t("", "r == r")), 2, "does not use `w`"),
        (format!("defs bits\n  def low(w) = w\n  def low(w) = w + 0\n\n{}", t("", "r == r")), 3, "defined twice"),
        (format!("{SETS}\n{SETS}\n{}", t("", "r == r")), 10, "defined twice"),
        (format!("defs t\n  def low(w) = w\n\n{}", t("", "r == r")), 4, "defined twice"),
        (file(&t("  use bytes\n", "r == r")), 15, "no `defs bytes`"),
        (file(&t("  use bits\n  use bits\n", "r == low(r)")), 16, "second"),
        (file(&t("  use bits\n", "r == r")), 15, "no line here needs `bits`"),
        (file(&t("  use bits\n  use limits\n", "r == low(r)")), 16, "no line here needs `limits`"),
        (file(&t("", "r == low(2 * x)")), 15, "no `def` above"),
        (file(&t("  use bits\n  def low(w) = w\n", "r == low(r)")), 15, "`low` of `bits` is also defined"),
        (format!("{SETS}\n{}", double("t", "low", "  use bits\n", "r == twice(low)")), 15, "`low` of `bits` is also defined"),
        (format!("{SETS}\ndefs more\n  def low(w) = w\n\n{}", t("  use bits\n  use more\n", "r == low(r)")), 18, "also defined"),
        (format!("  def low(w) = w\n{}", t("", "r == r")), 1, "`block`"),
        (SETS.into(), 1, "no blocks"),
    ] {
        let c = check(&src);
        let e = &c.json.to_string();
        assert!(!c.ok && e.contains("E-PARSE") && e.contains(&format!("\"line\":{line},")) && e.contains(says), "{line} {says}: {e}\n{src}");
    }
    // A wrong number is in the meaning, not in the spelling.
    let c = check(&file(&t("  use bits\n", "r == plus(x, 1)")));
    assert!(!c.ok && c.reports[0].problems[0].d.code == "E-GIVE", "{}", c.json);
    // What is undefined inside a set is shown at the line that brings it in, or where it is used.
    let c = check(&format!("defs bits\n  def less(w) = w - 1\n\n{}", t("  use bits\n", "r >= x => less(r) >= 0")));
    assert!(!c.ok && c.json.to_string().contains("C-UNDEF"), "{}", c.json);
}
/// A block can have any names, whatever the variables of a set are called.
#[test]
fn names_inside_a_set_are_its_own() {
    let want = check(&file(&double("t", "x", "  use bits\n", "r == twice(x)")));
    assert!(want.ok);
    for name in ["a", "v", "w"] {
        let c = check(&file(&double("t", name, "  use bits\n", &format!("r == twice({name})"))));
        assert!(c.ok, "{}", c.json);
        let wrong = check(&file(&double("t", name, "  use bits\n", &format!("r == plus({name}, 1)"))));
        assert!(!wrong.ok && wrong.reports[0].problems[0].d.code == "E-GIVE", "{}", wrong.json);
    }
    let head = print_header(&only(&file(&double("t", "a", "  use bits\n  def a2 = a\n", "r == twice(a2)"))));
    assert!(head.contains("def twice(a3) = plus(a3, a3)\n"), "{head}");
}
#[test]
fn one_spelling() {
    let b = double("t", "x", "  use limits\n  use bits\n  need small(x)\n", "r == twice(x)");
    let (one, two) = SETS.split_once("\n\n").unwrap();
    let mixed = format!("{b}\n\n{one}\n{two}");
    let want = file(&b.replace("  use limits\n  use bits\n", "  use bits\n  use limits\n"));
    assert_eq!(print_source(&read(&mixed, &[]).unwrap()), want);
    let c = check(&mixed);
    assert!(!c.ok && !c.canonical && c.json.to_string().contains("E-CANON"), "{}", c.json);
    assert!(check(&want).ok);
}

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str, src: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("tenon-sets-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let issuer = Identity::new().unwrap();
        std::fs::write(d.join(TRUST_FILE), issuer.public() + "\n").unwrap();
        for n in ["ann", "bob"] {
            let mut k = Identity::new().unwrap();
            k.name = n.into();
            k.cert = issuer.certify(n, &k.public()).unwrap();
            k.save(&d.join(format!("{n}.key")), false).unwrap();
        }
        std::fs::write(d.join("p.tn"), src).unwrap();
        Dir(d)
    }
    fn src(&self) -> String {
        std::fs::read_to_string(self.0.join("p.tn")).unwrap()
    }
    fn tenon(&self, args: &str, input: &str) -> J {
        let mut a: Vec<&str> = args.split(' ').collect();
        a.insert(1, "p.tn");
        let mut c = Command::new(env!("CARGO_BIN_EXE_tenon")).args(a).current_dir(&self.0).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let t = String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap();
        json::parse(t.trim_end()).unwrap_or_else(|| panic!("not our JSON: {t}"))
    }
    fn says(&self, args: &str, input: &str, all: &[&str]) -> J {
        let j = self.tenon(args, input);
        all.iter().for_each(|t| assert!(j.to_string().contains(t), "{args}: no {t} in {j}"));
        j
    }
    fn rev(&self, id: &str) -> String {
        let s = read(&self.src(), &[]).unwrap();
        let set = s.sets.iter().find(|d| d.name == id).map(edit::set_rev);
        set.unwrap_or_else(|| edit::rev(s.blocks.iter().find(|b| b.name == id).unwrap()))
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_set_is_changed_without_a_change_to_any_contract() {
    let d = Dir::new("edit", &file(&double("t", "x", "  use bits\n", "r == twice(x)")));
    d.says("read t", "", &["\"uses\":[{\"id\":\"bits\"", "def low(w)", "  use bits\\n"]);
    d.says("read t --header", "", &["def low(w)"]);
    d.says("read bits", "", &["\"rev\"", "defs bits\\n"]);
    d.says("read", "", &["\"sets\":[{\"id\":\"bits\"", "\"uses\":[\"bits\"]"]);
    let bits = &SETS[..SETS.find("\ndefs").unwrap()];
    // More of them, and another spelling.
    let (t, old) = (d.rev("t"), d.rev("bits"));
    d.says(&format!("edit bits --base {old} --id ann.key"), &format!("{bits}  def  none(v) = v&0\n"), &["\"applied\":true"]);
    assert!(d.src().contains("  def none(v) = v & 0\n\ndefs limits") && d.rev("t") == t);
    d.says("check", "", &["\"ok\":true"]);
    d.says(&format!("edit bits --base {old} --id ann.key"), bits, &["E-STALE", "def none(v)"]);
    d.says("edit bits --base new --id ann.key", bits, &["E-STALE"]);
    // One that nothing needs may change, and go.
    d.says(&format!("edit bits --base {} --id ann.key", d.rev("bits")), &format!("{bits}  def none(v) = v & 1\n"), &["\"applied\":true"]);
    d.says(&format!("edit limits --base {} --id ann.key", d.rev("limits")), "defs limits\n  def most = 7\n", &["\"applied\":true"]);
    d.says(&format!("remove limits --base {} --id ann.key --why unused", d.rev("limits")), "", &["\"applied\":true"]);
    // Another meaning, or none.
    let before = d.src();
    let b = d.rev("bits");
    d.says(&format!("edit bits --base {b} --id ann.key --why x"), &bits.replace("0xffffffff", "0xfffffffe"), &["E-APPROVAL", "contract of t"]);
    d.says(&format!("edit bits --base {b} --id ann.key --why x"), &bits.replace("twice", "double"), &["E-PARSE", "the blocks of the file do not fit"]);
    d.says(&format!("edit bits --base {b} --id ann.key --why x"), "defs t\n  def most = 7\n", &["E-PARSE"]);
    d.says(&format!("remove bits --base {b} --id ann.key --why x"), "", &["E-PARSE", "no `defs bits`"]);
    d.says("edit t --base new --id ann.key", "defs t\n  def most = 7\n", &["defined twice"]);
    assert_eq!(d.src(), before);
    // By hand, past the command: the log knows the full contract.
    std::fs::write(d.0.join("p.tn"), before.replace("def twice(a) = plus(a, a)", "def twice(a) = plus(plus(a, a), 0)")).unwrap();
    d.says("check", "", &["\"ok\":false", "E-APPROVAL"]);
}
#[test]
fn a_block_is_changed_and_approved_with_the_sets_of_its_file() {
    let d = Dir::new("approve", &file(&double("t", "x", "  use bits\n", "r == twice(x)")));
    d.says("edit u --base new --id ann.key", &double("u", "x", "  use bits\n", "r == plus(x, x)"), &["\"applied\":true", "\"level\":\"L2\""]);
    // The body alone, and from its own lines to the set.
    let t = double("t", "x", "  use bits\n", "r == twice(x)").replace("  add eax, edi\n", "  add eax, eax\n");
    d.says(&format!("edit t --base {} --id ann.key", d.rev("t")), &t, &["\"applied\":true", "\"level\":\"L2\""]);
    let own = print_block(&only(&file(&t)));
    d.says(&format!("edit t --base {} --id ann.key", d.rev("t")), &own, &["\"applied\":true"]);
    assert!(d.src().contains(&own));
    d.says(&format!("edit t --base {} --id ann.key", d.rev("t")), &t, &["\"applied\":true"]);
    // Another contract waits for another agent, who approves what it means.
    let new = double("t", "x", "  use bits\n  use limits\n  need small(x)\n", "r == twice(x)");
    d.says(&format!("edit t --base {} --id ann.key --why smaller", d.rev("t")), &new, &["\"applied\":false", "\"proposal\":"]);
    let n = d.tenon("review", "").to_string();
    let n: u64 = n.split("\"n\":").nth(1).unwrap().split(',').next().unwrap().parse().unwrap();
    // Nothing in the file needs `small`, so it can change meanwhile. What was approved stays what it was.
    let old = "defs limits\n  def most = 1000\n  def small(a) = a < most\n";
    d.says(&format!("edit limits --base {} --id ann.key", d.rev("limits")), &old.replace("1000", "1001"), &["\"applied\":true"]);
    let (src, log) = (d.src(), std::fs::read(d.0.join("p.tn.log")).unwrap());
    d.says("review", "", &["def most = 1000\\n  def small(a) = a < most"]);
    d.says(&format!("approve {n} --id bob.key --why fine"), "", &["\"applied\":true", "\"level\":\"L2\""]);
    assert!(d.src().contains("  use bits\n  def most = 1000\n  def small(a) = a < most\n"), "{}", d.src());
    std::fs::write(d.0.join("p.tn"), src).unwrap();
    std::fs::write(d.0.join("p.tn.log"), log).unwrap();
    // Where it did not, the file gets the short form.
    d.says(&format!("edit limits --base {} --id ann.key", d.rev("limits")), old, &["\"applied\":true"]);
    d.says(&format!("approve {n} --id bob.key --why fine"), "", &["\"applied\":true", "\"level\":\"L2\""]);
    assert!(d.src().contains(&new));
    d.says("check", "", &["\"ok\":true"]);
    d.says("run t x=7", "", &["\"r\":14", "\"model_agrees\":true"]);
    d.says(&format!("edit limits --base {} --id ann.key", d.rev("limits")), &old.replace("1000", "1001"), &["E-APPROVAL"]);
    // Its own line stands before the shared one. With `use` the order would be another, and so the header.
    let first = double("t", "x", "  def fits = x < 900\n  def low(w) = w & 0xffffffff\n  need fits\n", "r == low(2 * x)");
    let j = d.says(&format!("edit t --base {} --id ann.key --why order", d.rev("t")), &first, &["\"applied\":false"]).to_string();
    let n: u64 = j.split("\"proposal\":").nth(1).unwrap().split(',').next().unwrap().parse().unwrap();
    d.says(&format!("approve {n} --id bob.key --why fine"), "", &["\"applied\":true", "\"level\":\"L2\""]);
    assert!(d.src().contains(&first));
    d.says("check", "", &["\"ok\":true"]);
}
/// The change is noticed in every block of the file, not only in the first.
#[test]
fn a_set_keeps_the_contracts_of_all_blocks() {
    let d = Dir::new("second", &file(&format!("{}\n{}", double("t", "x", "", "r == 2 * x & 0xffffffff"), double("u", "x", "  use bits\n", "r == twice(x)"))));
    let bits = SETS.split("\n\n").next().unwrap().replace("0xffffffff", "0xfffffffe") + "\n";
    d.says(&format!("edit bits --base {} --id ann.key", d.rev("bits")), &bits, &["E-APPROVAL", "contract of u"]);
}
/// The name of a proposed block is given to a set before the approval. The file stays one that can be read.
#[test]
fn an_approval_adds_no_second_thing_of_a_name() {
    let d = Dir::new("name", &file(&double("t", "x", "  use bits\n", "r == twice(x)")));
    let loose = double("more", "x", "", "r & 1 == 0").replace("{\n", "  loose r\n{\n");
    let j = d.says("edit more --base new --id ann.key --why loose", &loose, &["\"applied\":false"]).to_string();
    let n: u64 = j.split("\"proposal\":").nth(1).unwrap().split(',').next().unwrap().parse().unwrap();
    d.says("edit more --base new --id ann.key", "defs more\n  def one = 1\n", &["\"applied\":true"]);
    let (src, log) = (d.src(), std::fs::read(d.0.join("p.tn.log")).unwrap());
    d.says(&format!("approve {n} --id bob.key --why fine"), "", &["E-STALE", "`defs more`"]);
    assert_eq!((d.src(), std::fs::read(d.0.join("p.tn.log")).unwrap()), (src, log));
    d.says("check", "", &["\"ok\":true"]);
}
#[test]
fn repairs_and_callers_work_with_sets() {
    let copy = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/samples/copy_over.tn")).unwrap();
    let t = double("t", "x", "  use bits\n", "r == twice(x)");
    let d = Dir::new("repair", &format!("{}\n{}", file(&t), copy.replace("  stack 0\n", "  stack 0\n  use limits\n  need small(5)\n")));
    let j = d.says("check", "", &["\"repairs\""]);
    let line = d.src().lines().position(|l| l == "  inv rcx <= n").unwrap() + 1;
    assert!(j.to_string().contains(&format!("\"edits\":[{{\"line\":{line},")), "{j}");
    d.says(&format!("repair copy_over 1 --base {} --id ann.key", d.rev("copy_over")), "", &["\"applied\":true", "\"level\":\"L2\""]);
    d.says("edit u --base new --id ann.key", &double("u", "x", "  use bits\n", "r == plus(x, x)").replace("  add eax, edi\n", "").replace("  mov eax, edi\n", "  call t\n").replace("stack 0", "stack 8"), &["\"applied\":true", "\"level\":\"L2\""]);
    d.says("build out", "", &["\"ok\":true"]);
    assert!(std::fs::read_to_string(d.0.join("out.h")).unwrap().contains("def twice(a) = plus(a, a)"));
}
