//! Generated tests, mutation, approvals, block edits and challenges.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tenon::check::{check_logged, check_source, Checked, Level, Logged, Opts};
use tenon::json::{self, J};
use tenon::keys::{Identity, TRUST_FILE};
use tenon::log::{Act, Entry, State};
use tenon::solve::Solver;
use tenon::syntax::{parse, print_header};
use tenon::{edit, interp};

fn sample(n: &str) -> String {
    std::fs::read_to_string(format!("{}/samples/{n}.tn", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}

/// A private folder with one program file in it.
struct Dir(PathBuf, Option<Identity>);
impl Dir {
    fn new(name: &str, src: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("tenon-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let d = Dir(d, None);
        if !src.is_empty() {
            std::fs::write(d.file(), src).unwrap();
        }
        d
    }
    /// The same, with an issuer. `--as NAME` in `tenon` then becomes a key certified for that name.
    fn signed(name: &str, src: &str) -> Dir {
        let mut d = Dir::new(name, src);
        let issuer = Identity::new().unwrap();
        std::fs::write(d.0.join(TRUST_FILE), issuer.public() + "\n").unwrap();
        d.1 = Some(issuer);
        d
    }
    fn identity(&self, name: &str) -> Identity {
        let f = self.0.join(format!("{name}.key"));
        if !f.exists() {
            let mut k = Identity::new().unwrap();
            k.name = name.into();
            k.cert = self.1.as_ref().unwrap().certify(name, &k.public()).unwrap_or_default();
            k.save(&f, false).unwrap();
        }
        Identity::load(&f).unwrap()
    }
    fn file(&self) -> PathBuf {
        self.0.join("p.tn")
    }
    fn src(&self) -> String {
        std::fs::read_to_string(self.file()).unwrap()
    }
    fn log(&self) -> String {
        std::fs::read_to_string(edit::log_path(&self.file())).unwrap()
    }
    /// Run the real program. Returns its exit status and report.
    fn tenon(&self, args: &str, input: &str) -> (i32, J) {
        let mut a: Vec<String> = args.split(' ').map(String::from).collect();
        a.insert(1, self.file().display().to_string());
        if let (Some(i), Some(_)) = (a.iter().position(|x| x == "--as"), &self.1) {
            self.identity(&a[i + 1]);
            a[i] = "--id".into();
            a[i + 1] += ".key";
        }
        let mut c = Command::new(env!("CARGO_BIN_EXE_tenon"))
            .args(a)
            .current_dir(&self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = c.stdin.take().unwrap().write_all(input.as_bytes());
        let o = c.wait_with_output().unwrap();
        let t = String::from_utf8(o.stdout).unwrap();
        (o.status.code().unwrap(), json::parse(t.trim_end()).unwrap_or_else(|| panic!("not our JSON: {t}")))
    }
    fn rev(&self, id: &str) -> String {
        edit::rev(parse(&self.src()).unwrap().iter().find(|b| b.name == id).unwrap())
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn has(j: &J, t: &str) -> bool {
    j.to_string().contains(t)
}

// ---- generated tests and mutation ----

#[test]
fn seeds_replay() {
    let b = &parse(&sample("copy_into_strong")).unwrap()[0];
    let a = interp::generated(b, 7, 200);
    assert_eq!(a.len(), 200);
    assert_eq!(a, interp::generated(b, 7, 200));
    assert_ne!(a, interp::generated(b, 8, 200));
    let rs = tenon::contract::regions(b);
    assert!(a.iter().all(|i| interp::allowed(b, &rs, i).is_some()));
    assert!(a.iter().any(|i| i.mem.iter().any(|m| m.len() > 100)), "some are long");
}

/// Correct code whose proof is incomplete is tested, not proven.
#[test]
fn missing_proof_gives_l1_and_wrong_code_does_not() {
    let no_inv = sample("copy").replace("  inv forall i in 0..rcx: dst[i] == src[i]\n", "");
    let c = check(&no_inv);
    let r = &c.reports[0];
    assert!(!c.ok);
    assert_eq!((r.level, r.problems[0].d.code), (Level::Tested, "E-GIVE"), "{}", c.json);
    assert!(r.tests.as_ref().unwrap().passed > 100);

    // Copies every byte but the last one correctly.
    let wrong = no_inv.replace("  mov byte [rdi + rcx], al\n", "  mov byte [rdi], al\n");
    let c = check(&wrong);
    let r = &c.reports[0];
    assert_eq!((r.level, r.problems[0].d.code), (Level::Safe, "E-GIVE"), "{}", c.json);
    let failed = r.tests.as_ref().unwrap().failed.as_ref().unwrap();
    assert_eq!(failed.0, 7);
    // A wrong `inv` is a wrong hint. The code still keeps its contract.
    let c = check(&sample("copy").replace("  inv rcx < n\n", "  inv rcx < n\n  inv forall i in 0..rcx: dst[i] == 0\n"));
    let r = &c.reports[0];
    assert_eq!((r.level, r.problems[0].d.code), (Level::Tested, "E-INV"), "{}", c.json);
    assert!(r.tests.as_ref().unwrap().failed.is_none());
    // Wrong only for inputs that the small list does not reach.
    let rare = "block t\n  in rdi = x: u64\n  out rax = r: u64\n  clobber none\n  stack 0\n  give x < 100 => r == x\n  give x >= 100 => r == 0\n{\n  mov rax, rdi\n  ret\n}\n";
    let c = check(rare);
    assert_eq!(c.reports[0].level, Level::Safe, "{}", c.json);
    assert!(c.reports[0].tests.as_ref().unwrap().passed > 0);
}

#[test]
fn no_end_is_no_pass() {
    // Safe, but the loop never ends when x is 0.
    let t = "block t\n  in rdi = x: u64\n  clobber flags\n  stack 0\n  give 0 == 0\n{\nloop @l\n  inv 0 == 0\n  dec 0\n  test rdi, rdi\n  je @l\n  ret\n}\n";
    let c = check(t);
    assert_eq!(c.reports[0].level, Level::Safe, "{}", c.json);
    assert!(has(&c.json, "\"unfinished\":"));
}

/// Large counters hit the step limit. That costs neither the proof nor the mutation check.
#[test]
fn long_loops_can_still_be_proven() {
    let t = "block t\n  in rdi = n: u64\n  out rax = r: u64\n  clobber flags\n  stack 0\n  need n > 0\n  give r == n\n{\n  xor eax, eax\nloop @l\n  inv rax < n\n  dec n - rax\n  add rax, 1\n  cmp rax, rdi\n  jb @l\n  ret\n}\n";
    let c = check(t);
    assert!(c.ok, "{}", c.json);
    let r = &c.reports[0];
    assert!(r.tests.as_ref().unwrap().unfinished > 0);
    assert!(r.mutants.as_ref().unwrap().caught > 10);

    // Losing L2 must not claim tests that did not finish.
    let d = Dir::new("long", t);
    let (x, j) = d.tenon("challenge t --as eve --why zero-is-valid n=0", "");
    assert_eq!(x, 0, "{j}");
    let (x, j) = d.tenon("check", "");
    assert!(x == 1 && has(&j, "C-CHALLENGED") && has(&j, "\"level\":\"L0\""), "{j}");
}

/// Inputs that `need` almost rules out are too few to count as tests.
#[test]
fn too_few_inputs_are_not_l1() {
    let t = "block t\n  in rdi = x: u64\n  out rax = r: u64\n  clobber none\n  stack 0\n  need x == 0x12d687\n  give r <= x\n{\n  mov rax, rdi\n  ret\n}\n";
    let c = check(t);
    assert_eq!((c.reports[0].level, c.reports[0].contract), (Level::Safe, Some("unknown")), "{}", c.json);
}

/// Off by one at a number in the contract is noticed, though no small input is near it.
#[test]
fn mutation_reaches_the_numbers_in_the_contract() {
    let t = "block t\n  in rdi = x: u64\n  out rax = r: u64\n  clobber flags\n  stack 0\n  give x < 0x186a0 => r == 0\n  give x >= 0x186a0 => r == 1\n{\n  xor eax, eax\n  cmp rdi, 0x186a0\n  jb @end\n  mov eax, 1\n@end:\n  ret\n}\n";
    let c = check(t);
    assert!(c.ok, "{}", c.json);
    // The same: adding 0 or xor instead of mov on a register that is 0, and similar.
    let m = c.reports[0].mutants.clone().unwrap();
    assert!(m.same <= 5, "{m:?}");
}

#[test]
fn mutation_counts() {
    for n in ["copy", "find_byte", "copy_into_strong", "swap_words", "fill"] {
        let c = check(&sample(n));
        let m = c.reports[0].mutants.clone().unwrap();
        assert!(m.code > 10 && m.result > 10 && m.missed == 0 && m.loose == 0, "{n}: {m:?}");
        assert_eq!(m.caught + m.same, m.code + m.result);
        assert!(m.same <= 3, "{n}: {m:?}");
    }
}

// ---- freedom on purpose ----

fn loose_copy() -> String {
    let last = "  give forall i in n..cap: dst[i] == old dst[i]\n";
    let s = sample("copy_into_strong");
    assert!(s.contains(last));
    s.replace(last, "  loose dst[n..cap]\n")
}

#[test]
fn loose_is_strong_only_with_approval() {
    let src = loose_copy();
    let c = check(&src);
    let r = &c.reports[0];
    assert_eq!((c.ok, r.level, r.contract), (false, Level::Tested, Some("strong")), "{}", c.json);
    assert_eq!(r.problems[0].d.code, "E-APPROVAL");
    // The report shows what the freedom lets through.
    let m = r.mutants.as_ref().unwrap();
    assert!(m.loose > 0 && m.missed == 0 && m.example.is_some(), "{m:?}");

    let d = Dir::signed("loose", "");
    let (x, j) = d.tenon("edit copy_into --as ann --base new", &src);
    assert!(x == 1 && has(&j, "E-APPROVAL"), "{j}");
    let (x, j) = d.tenon("edit copy_into --as ann --base new --why tail-is-scratch", &src);
    assert!(x == 1 && has(&j, "\"applied\":false,\"proposal\":2"), "{j}");
    assert!(!d.file().exists());
    let (x, j) = d.tenon("review", "");
    assert!(x == 0 && has(&j, "\"why\":\"tail-is-scratch\"") && has(&j, "\"stale\":false"), "{j}");
    assert_eq!(d.tenon("check", "").0, 1, "nothing to accept yet");
    for who in ["ann", "-"] {
        let (x, j) = d.tenon(&format!("approve 2 --as {who} --why ok"), "");
        assert!(x == 1 && has(&j, "E-APPROVAL"), "{j}");
    }
    let (x, j) = d.tenon("approve 2 --as bob --why ok", "");
    assert_eq!(x, 0, "{j}");
    assert_eq!(d.src(), src);
    let (x, j) = d.tenon("check", "");
    assert!(x == 0 && has(&j, "\"level\":\"L2\"") && has(&j, "key-issuer") && has(&j, &d.1.as_ref().unwrap().public()), "{j}");
}

/// `reveal` gives something up as well, so a new block with it needs another agent too.
#[test]
fn reveal_needs_approval() {
    let spec = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/SPEC.md")).unwrap();
    let src = format!("block same_u64\n{}", spec.split("```tenon\nblock same_u64\n").nth(1).unwrap().split("```").next().unwrap());
    let d = Dir::signed("reveal", "");
    let (x, j) = d.tenon("edit same_u64 --as ann --base new --why a-tag-may-be-compared", &src);
    assert!(x == 1 && has(&j, "\"applied\":false,\"proposal\":2"), "{j}");
    // Nor may the log be written by hand as if it were an ordinary header.
    let header = tenon::syntax::print_header(&tenon::syntax::parse(&src).unwrap()[0]);
    let entry = Entry { by: "ann".into(), why: String::new(), act: Act::Add { id: "same_u64".into(), header } };
    let ann = d.identity("ann");
    assert!(State::read(&d.log()).unwrap().append(&entry, Some(&ann)).is_err());
    assert_eq!(d.tenon("approve 2 --as bob --why ok", "").0, 0);
    let (x, j) = d.tenon("check", "");
    assert!(x == 0 && has(&j, "\"level\":\"L2\""), "{j}");
}

// ---- edits and approvals ----

fn two() -> String {
    format!("{}\n{}", sample("copy"), sample("find_byte"))
}

#[test]
fn stale_edits_fail_and_return_the_text() {
    let d = Dir::new("stale", &two());
    let old = d.rev("copy");
    let v2 = sample("copy").replace("inv rcx < n", "inv n > rcx");
    let (x, j) = d.tenon(&format!("edit copy --as ann --base {old}"), &v2);
    assert!(x == 0 && has(&j, "\"applied\":true") && has(&j, "\"level\":\"L2\""), "{j}");
    let (x, j) = d.tenon(&format!("edit copy --as bob --base {old}"), &sample("copy"));
    assert!(x == 1 && has(&j, "E-STALE") && has(&j, &json::s(v2.clone()).to_string()) && has(&j, &d.rev("copy")), "{j}");
    // The other block did not change, so an edit to it still works.
    let (x, j) = d.tenon(&format!("edit find_byte --as bob --base {}", d.rev("find_byte")), &sample("find_byte"));
    assert_eq!(x, 0, "{j}");
    assert_eq!(d.src(), format!("{v2}\n{}", sample("find_byte")));
    for (args, text, code) in [
        ("edit copy --as ann --base new", sample("copy"), "E-STALE"),
        ("edit gone --as ann --base 0123", sample("copy").replace("block copy", "block gone"), "E-STALE"),
        ("edit copy --as ann --base new", sample("find_byte"), "E-PARSE"),
        ("edit copy --as ann --base new", two(), "E-PARSE"),
    ] {
        let before = d.src();
        let (x, j) = d.tenon(args, &text);
        assert!(x == 1 && has(&j, code), "{args}: {j}");
        assert_eq!(d.src(), before);
    }
    // A body that fails its checks is stored, and the report says so.
    let bad = v2.replace("jb @next", "jbe @next");
    let (x, j) = d.tenon(&format!("edit copy --as ann --base {}", d.rev("copy")), &bad);
    assert!(x == 1 && has(&j, "\"applied\":true") && has(&j, "E-INV"), "{j}");
}

#[test]
fn a_tested_repair_is_applied_by_number() {
    // The second block, so that lines of the file and of the block differ.
    let src = format!("{}\n{}", sample("fill"), sample("copy_over"));
    let d = Dir::new("repair", &src);
    let rev = |d: &Dir| {
        let j = d.tenon("read copy_over", "").1.to_string();
        j.split("\"rev\":\"").nth(1).unwrap()[..16].to_string()
    };
    let old = rev(&d);
    for n in ["0", "2", "x", "-1"] {
        assert_eq!(d.tenon(&format!("repair copy_over {n} --as ann --base {old}"), "").0, 2, "{n}");
    }
    let (code, j) = d.tenon("repair copy_over 1 --as ann --base 0000000000000000", "");
    assert!(code == 1 && has(&j, "E-STALE"), "{j}");
    assert_eq!(d.src(), src, "nothing has changed yet");

    let (code, j) = d.tenon(&format!("repair copy_over 1 --as ann --base {old}"), "");
    assert!(code == 0 && has(&j, "\"applied\":true") && has(&j, "\"level\":\"L2\""), "{j}");
    let want = src.replace("inv rcx <= n", "inv rcx < n").replace("jbe @next", "jb @next");
    assert_eq!(d.src(), want, "two lines of the body and nothing else");
    // The block passes now, so its report offers nothing.
    assert_eq!(d.tenon(&format!("repair copy_over 1 --as ann --base {}", rev(&d)), "").0, 2);
    assert_eq!(d.src(), want);
}
#[test]
fn a_repair_never_changes_a_header() {
    let b = &parse(&sample("copy_over")).unwrap()[0];
    let e = |l: usize, a: &str, b: &str| (l, a.to_string(), b.to_string());
    assert!(edit::repaired(b, &[], &[e(13, "inv rcx <= n", "inv rcx < n")]).is_some());
    let give = "give forall i in 0..n: dst[i] == src[i]";
    let at = sample("copy_over").lines().position(|l| l.trim() == give).unwrap() + 1;
    assert!(edit::repaired(b, &[], &[e(at, give, "give n == n")]).is_none(), "a contract line");
    assert!(edit::repaired(b, &[], &[e(12, "inv rcx <= n", "inv rcx < n")]).is_none(), "another line than named");
    assert!(edit::repaired(b, &[], &[e(0, "", "")]).is_none() && edit::repaired(b, &[], &[e(99, "", "")]).is_none());
}

#[test]
fn another_spelling_is_rewritten_not_refused() {
    let odd = sample("copy").replace("add rcx, 1", "add  rcx,0x1");
    let d = Dir::new("spelling", &odd);
    // `check` refuses it and says what to write; `edit` wants a canonical file.
    let (x, j) = d.tenon("check", "");
    assert!(x == 1 && has(&j, "E-CANON") && has(&j, "\"level\":\"L2\""), "{j}");
    let (x, j) = d.tenon("edit copy --as ann --base new", &odd);
    assert!(x == 1 && has(&j, "E-CANON"), "{j}");
    // `fmt` waits for whoever is changing the file, although there is no log yet.
    std::fs::write(d.file(), &odd).unwrap();
    let held = std::fs::OpenOptions::new().append(true).create(true).open(edit::log_path(&d.file())).unwrap();
    assert_eq!(unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&held), libc::LOCK_EX) }, 0);
    let busy = std::thread::scope(|t| {
        let run = t.spawn(|| edit::fmt(&d.file()).is_ok());
        std::thread::sleep(std::time::Duration::from_millis(300));
        let waits = d.src() == odd;
        drop(held);
        waits && run.join().unwrap()
    });
    assert!(busy, "fmt did not wait");
    std::fs::write(d.file(), &odd).unwrap();
    let (x, j) = d.tenon("fmt", "");
    assert!(x == 0 && has(&j, "\"changed\":true") && has(&j, "\"to\":\"add rcx, 1\""), "{j}");
    assert_eq!(d.src(), sample("copy"));
    let (x, j) = d.tenon("fmt", "");
    assert!(x == 0 && has(&j, "\"changed\":false"), "{j}");
    // An edit in another spelling stores the canonical one.
    let (x, j) = d.tenon(&format!("edit copy --as ann --base {}", d.rev("copy")), &odd);
    assert!(x == 0 && has(&j, "\"applied\":true") && has(&j, "\"respelled\":true"), "{j}");
    assert_eq!(d.src(), sample("copy"));
    // What does not parse is left alone.
    let bad = odd.replace("  ret\n", "  return\n");
    std::fs::write(d.file(), &bad).unwrap();
    let (x, _) = d.tenon("fmt", "");
    assert_eq!((x, d.src()), (1, bad));
}

#[test]
fn header_changes_need_another_agent() {
    let d = Dir::signed("header", &two());
    let weak = sample("copy").replace("0..n: dst", "1..n: dst").replace("  give forall", "  need n > 0\n  give forall");
    let base = d.rev("copy");
    // ann writes the body, so ann may not approve headers of this block.
    let (x, _) = d.tenon(&format!("edit copy --as ann --base {base}"), &sample("copy"));
    assert_eq!(x, 0);
    let before = d.src();
    let (x, j) = d.tenon(&format!("edit copy --as ann --base {base}"), &weak);
    assert!(x == 1 && has(&j, "E-APPROVAL"), "{j}");
    let (_, j) = d.tenon(&format!("edit copy --as cat --base {base} --why easier"), &weak);
    let J::Num(n) = j.get("proposal").unwrap() else { panic!("{j}") };
    assert_eq!(d.src(), before, "nothing changes before approval");
    let (_, j) = d.tenon("review", "");
    assert!(has(&j, "\"why\":\"easier\"") && has(&j, "\"stale\":false") && has(&j, "old_header"), "{j}");
    for who in ["ann", "cat"] {
        let (x, j) = d.tenon(&format!("approve {n} --as {who} --why fine"), "");
        assert!(x == 1 && has(&j, "E-APPROVAL"), "{who}: {j}");
    }
    assert_eq!(d.src(), before);
    let (x, _) = d.tenon(&format!("reject {n} --as bob --why weaker"), "");
    assert_eq!(x, 0);
    let (x, _) = d.tenon(&format!("approve {n} --as bob --why fine"), "");
    assert_eq!(x, 1, "a rejected proposal is closed");

    // A proposal that the block has moved past cannot be approved.
    let (_, j) = d.tenon(&format!("edit copy --as cat --base {base} --why again"), &weak);
    let J::Num(n) = j.get("proposal").unwrap() else { panic!("{j}") };
    let moved = sample("copy").replace("inv rcx < n", "inv n > rcx");
    d.tenon(&format!("edit copy --as ann --base {base}"), &moved);
    let (x, j) = d.tenon(&format!("approve {n} --as bob --why fine"), "");
    assert!(x == 1 && has(&j, "E-STALE"), "{j}");

    // Changing the file by hand is noticed.
    let kept = d.src();
    std::fs::write(d.file(), format!("{weak}\n{}", sample("find_byte"))).unwrap();
    let (x, j) = d.tenon("check", "");
    assert!(x == 1 && has(&j, "E-APPROVAL") && !has(&j, "\"id\":\"copy\",\"rev\":\"x"), "{j}");
    std::fs::write(d.file(), sample("copy")).unwrap();
    let (x, j) = d.tenon("check", "");
    assert!(x == 1 && has(&j, "block `find_byte` is in the approval log"), "{j}");
    std::fs::write(d.file(), format!("{kept}\n{}", sample("fill"))).unwrap();
    assert_eq!(d.tenon("check", "").0, 1, "a block added by hand");
    std::fs::write(d.file(), kept).unwrap();
    assert_eq!(d.tenon("check", "").0, 0);
}

/// Taking a block out and adding it again with an easier contract is a header change too.
#[test]
fn removing_does_not_reset_the_contract() {
    let d = Dir::signed("remove", &two());
    let (x, j) = d.tenon(&format!("remove copy --as ann --base {} --why unused", d.rev("copy")), "");
    assert!(x == 1 && has(&j, "\"applied\":false"), "{j}");
    let J::Num(n) = j.get("proposal").unwrap() else { panic!() };
    assert_eq!(d.tenon(&format!("approve {n} --as ann --why yes"), "").0, 1);
    let (x, j) = d.tenon(&format!("approve {n} --as bob --why yes"), "");
    assert_eq!(x, 0, "{j}");
    assert_eq!(d.src(), sample("find_byte"));
    let (x, j) = d.tenon("edit copy --as ann --base new", &sample("copy"));
    assert!(x == 1 && has(&j, "E-APPROVAL"), "{j}");
    let (x, j) = d.tenon("edit copy --as ann --base new --why back", &sample("copy"));
    assert!(x == 1 && has(&j, "\"proposal\":"), "{j}");
    assert_eq!(d.tenon("check", "").0, 0);
}

#[test]
fn changed_logs_are_refused() {
    let d = Dir::signed("log", &two());
    let base = d.rev("copy");
    let weak = sample("copy").replace("  give forall", "  need n > 0\n  give forall");
    d.tenon(&format!("edit copy --as cat --base {base} --why x"), &weak);
    d.tenon("approve 4 --as bob --why y", "");
    assert_eq!(d.tenon("check", "").0, 0);
    let good = d.log();
    let lines: Vec<&str> = good.lines().collect();
    assert_eq!(lines.len(), 5);
    let mut cases = vec![
        good.replacen("\"why\":\"x\"", "\"why\":\"z\"", 1),
        good.replacen("\"by\":\"bob\"", "\"by\":\"cat\"", 1),
        good.replacen("\"n\":2", "\"n\":3", 1),
        lines[1..].join("\n") + "\n",
        good.trim_end().to_string(),
        good.replacen(",\"why\"", ", \"why\"", 1),
        [lines[0], lines[1], lines[2], lines[4], ""].join("\n"),
        [lines[0], lines[2], lines[1], lines[3], lines[4], ""].join("\n"),
        good.clone() + "{}\n",
    ];
    // Lines with a right link and a real signature that break a rule.
    let st = State::read(&(lines[..4].join("\n") + "\n")).unwrap();
    let say = |who: &str, why: &str, act| {
        let e = Entry { by: who.into(), why: why.into(), act };
        st.clone().append(&e, Some(&d.identity(who)))
    };
    // cat approves cat's own proposal, or starts the header over.
    assert!(say("cat", "y", Act::Approve { of: 4 }).is_err());
    let header = print_header(&parse(&weak).unwrap()[0]);
    assert!(say("cat", "", Act::Add { id: "copy".into(), header }).is_err());
    let honest = say("bob", "y", Act::Approve { of: 4 }).unwrap();
    assert_eq!(format!("{}\n{honest}", lines[..4].join("\n")), good);
    cases.push(format!("{}\n{}", lines[..4].join("\n"), honest.replace("bob", "cat")));
    for bad in cases {
        std::fs::write(edit::log_path(&d.file()), &bad).unwrap();
        for cmd in ["check".to_string(), format!("edit copy --as eve --base {}", d.rev("copy"))] {
            let (x, j) = d.tenon(&cmd, &weak);
            assert!(x == 1 && has(&j, "E-LOG"), "{bad}\n{j}");
        }
    }
    // Leaving out the end is a valid but older log; the file no longer matches it.
    std::fs::write(edit::log_path(&d.file()), lines[..4].join("\n") + "\n").unwrap();
    assert!(has(&d.tenon("check", "").1, "E-APPROVAL"));
}

/// One agent, two names: every way we know to approve its own weaker contract.
/// One key has one name, and one name has one key for as long as the issuer stays.
#[test]
fn one_key_has_one_name() {
    let d = Dir::signed("names", &two());
    let weak = sample("copy").replace("  give forall", "  need n > 0\n  give forall");
    let base = d.rev("copy");
    // cat has signed one line. The proposal that is still open is number 6.
    let propose = |n: u64| {
        let (_, j) = d.tenon(&format!("edit copy --as mal --base {base} --why x"), &weak);
        assert!(has(&j, &format!("\"proposal\":{n}")), "{j}");
    };
    propose(4);
    assert_eq!(d.tenon("reject 4 --as cat --why no", "").0, 0);
    propose(6);
    let before = d.log();
    let issuer = d.1.as_ref().unwrap();
    // The issuer was careless twice: mal's key also got the name bob, and cat a second key.
    let mal = d.identity("mal");
    let mut twin = d.identity("mal");
    (twin.name, twin.cert) = ("bob".into(), issuer.certify("bob", &mal.public()).unwrap());
    let mut second = Identity::new().unwrap();
    (second.name, second.cert) = ("cat".into(), issuer.certify("cat", &second.public()).unwrap());
    for (k, line, act, want) in [
        (&twin, "approve 6 --id twin.key --why fine", Act::Approve { of: 6 }, "mal"),
        (&second, "reject 6 --id second.key --why hm", Act::Reject { of: 6 }, "another key"),
    ] {
        k.save(&d.0.join(line.split(' ').find(|x| x.ends_with(".key")).unwrap()), false).unwrap();
        let (x, j) = d.tenon(line, "");
        assert!(x == 1 && has(&j, want), "{j}");
        assert_eq!(d.log(), before);
        // Nor may somebody write the same line by hand.
        let ok = State::read(&before).unwrap();
        let entry = Entry { by: k.name.clone(), why: "fine".into(), act };
        assert!(ok.clone().append(&entry, Some(k)).is_err());
        let bob = d.identity("bob");
        let line = ok.clone().append(&Entry { by: "bob".into(), ..entry.clone() }, Some(&bob)).unwrap();
        let body = line.split(",\"key\"").next().unwrap().replace("\"by\":\"bob\"", &format!("\"by\":\"{}\"", k.name)) + "}";
        let forged = format!("{},\"key\":\"{}\",\"cert\":\"{}\",\"sig\":\"{}\"}}\n", body.strip_suffix('}').unwrap(), k.public(), k.cert, k.sign_line(&body));
        let e = State::read(&(before.clone() + &forged)).err().unwrap();
        assert!(e.msg.contains(want), "{}", e.msg);
    }
    assert_eq!(d.tenon("approve 6 --as bob --why fine", "").0, 0);
}

/// A key that others on the machine can read is no secret, and the issuer remembers its names.
#[test]
fn keys_are_private_and_names_are_kept() {
    use std::os::unix::fs::PermissionsExt;
    let d = Dir::new("private", "");
    let run = |a: &str| {
        let o = Command::new(env!("CARGO_BIN_EXE_tenon")).args(a.split(' ')).current_dir(&d.0).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8(o.stdout).unwrap())
    };
    for k in ["issuer", "a", "b"] {
        assert_eq!(run(&format!("key new {k}")).0, 0);
    }
    let public = |k: &str| Identity::load(&d.0.join(k)).unwrap().public();
    let (a, b) = (public("a"), public("b"));
    let first = run(&format!("key issue issuer ann {a}"));
    assert_eq!(first.0, 0, "{}", first.1);
    // The same again gives the same certificate. A second name or key does not.
    assert_eq!(run(&format!("key issue issuer ann {a}")), first);
    for bad in [format!("ann {b}"), format!("bob {a}")] {
        let (x, t) = run(&format!("key issue issuer {bad}"));
        assert!(x != 0 && !t.contains("\"cert\":\""), "{t}");
    }
    assert_eq!(run(&format!("key issue issuer bob {b}")).0, 0);
    for mode in [0o640, 0o604, 0o660] {
        std::fs::set_permissions(d.0.join("issuer"), std::fs::Permissions::from_mode(mode)).unwrap();
        let (x, t) = run(&format!("key issue issuer ann {a}"));
        assert!(x != 0 && !t.contains("\"cert\":\""), "{t}");
    }
}

#[test]
fn a_second_name_does_not_help() {
    let weak = sample("copy").replace("  give forall", "  need n > 0\n  give forall");
    let d = Dir::signed("sybil", &two());
    let base = d.rev("copy");
    let (_, j) = d.tenon(&format!("edit copy --as mal --base {base} --why x"), &weak);
    assert!(has(&j, "\"proposal\":4"), "{j}");
    let before = (d.src(), d.log());
    let approve = "approve 4 --as mal2 --why fine";

    // A new key without a certificate, one certified by itself, and one with bob's certificate.
    let bob = d.identity("bob");
    let selfmade = Identity::new().unwrap();
    for (name, cert) in [
        ("mal2", String::new()),
        ("mal2", selfmade.certify("mal2", &selfmade.public()).unwrap()),
        ("bob", bob.cert.clone()),
    ] {
        let mut k = Identity::new().unwrap();
        (k.name, k.cert) = (name.into(), cert);
        k.save(&d.0.join("mal2.key"), d.0.join("mal2.key").exists()).unwrap();
        let (x, j) = d.tenon(approve, "");
        assert!(x == 1 && has(&j, "E-APPROVAL") && has(&j, "certified"), "{j}");
    }
    // A bare name is not accepted where keys are required.
    let e = edit::decide(&d.file(), 4, true, edit::Who::Name("bob"), "fine").err().unwrap();
    assert_eq!(e.d.code, "E-APPROVAL");
    assert_eq!((d.src(), d.log()), before);

    // Writing the log by hand: right link and rule, but signed with the wrong key.
    let ok = State::read(&before.1).unwrap();
    let entry = Entry { by: "bob".into(), why: "fine".into(), act: Act::Approve { of: 4 } };
    let line = ok.clone().append(&entry, Some(&bob)).unwrap();
    let body = line.split(",\"key\"").next().unwrap().to_string() + "}";
    let mal = d.identity("mal");
    let seal = |key: &str, cert: &str, sig: &str| {
        format!("{},\"key\":\"{key}\",\"cert\":\"{cert}\",\"sig\":\"{sig}\"}}\n", body.strip_suffix('}').unwrap())
    };
    assert_eq!(seal(&bob.public(), &bob.cert, &bob.sign_line(&body)), line);
    for forged in [
        body.clone() + "\n",
        seal(&bob.public(), &bob.cert, &mal.sign_line(&body)),
        seal(&mal.public(), &mal.cert, &mal.sign_line(&body)),
        seal(&mal.public(), &bob.cert, &mal.sign_line(&body)),
        seal(&bob.public(), &bob.cert, &bob.sign_line("something else that bob signed")),
    ] {
        std::fs::write(edit::log_path(&d.file()), before.1.clone() + &forged).unwrap();
        let (x, j) = d.tenon("check", "");
        assert!(x == 1 && has(&j, "E-LOG") && has(&j, "did not sign"), "{forged}{j}");
    }
    std::fs::write(edit::log_path(&d.file()), &before.1).unwrap();

    // Anonymous lines only at the start.
    let mut lines: Vec<J> = before.1.lines().map(|l| json::parse(l).unwrap()).collect();
    let J::Obj(first) = lines.remove(1) else { panic!() };
    let last = before.1.trim_end().lines().last().unwrap();
    let kv = first.into_iter().map(|(k, v)| match k.as_str() {
        "n" => (k, J::Num(5)),
        "prev" => (k, json::s(tenon::log::sha(last))),
        "id" => (k, json::s("other")),
        _ => (k, v),
    });
    std::fs::write(edit::log_path(&d.file()), format!("{}{}\n", before.1, J::Obj(kv.collect()))).unwrap();
    let (x, j) = d.tenon("check", "");
    assert!(x == 1 && has(&j, "E-LOG") && has(&j, "anonymous"), "{j}");
    std::fs::write(edit::log_path(&d.file()), &before.1).unwrap();

    // Another issuer, or none, does not fit the log.
    std::fs::write(d.0.join(TRUST_FILE), selfmade.public() + "\n").unwrap();
    assert!(has(&d.tenon("check", "").1, "E-LOG"));
    std::fs::remove_file(d.0.join(TRUST_FILE)).unwrap();
    assert!(has(&d.tenon("check", "").1, "E-LOG"));
    std::fs::write(d.0.join(TRUST_FILE), "junk\n").unwrap();
    assert!(has(&d.tenon("check", "").1, "E-LOG"));

    // Without an issuer nobody can approve, whatever the name.
    let d = Dir::new("claims", &two());
    d.tenon(&format!("edit copy --as mal --base {base} --why x"), &weak);
    let (x, j) = d.tenon("approve 3 --as mal2 --why fine", "");
    assert!(x == 1 && has(&j, "unsigned"), "{j}");
    assert_eq!(d.src(), two());
    // Nor can a log that began without an issuer be taken over by one.
    std::fs::write(d.0.join(TRUST_FILE), selfmade.public() + "\n").unwrap();
    assert!(has(&d.tenon("check", "").1, "E-LOG"));
}

/// The issuer's key is lost: a new one takes over, and what was signed before still counts.
#[test]
fn a_lost_issuer_can_be_replaced() {
    let mut d = Dir::signed("lost", &two());
    let trust = d.0.join(TRUST_FILE);
    let weak = sample("copy").replace("  give forall", "  need n > 0\n  give forall");
    let base = d.rev("copy");
    d.tenon(&format!("edit copy --as cat --base {base} --why x"), &weak);
    let first = d.1.take().unwrap();
    let old_bob = d.0.join("bob.key");
    let mut k = Identity::new().unwrap();
    (k.name, k.cert) = ("bob".into(), first.certify("bob", &k.public()).unwrap());
    k.save(&old_bob, false).unwrap();
    let before = d.log();

    let second = Identity::new().unwrap();
    std::fs::write(&trust, format!("{}\n{}\n", first.public(), second.public())).unwrap();
    let (x, j) = d.tenon("check", "");
    assert!(x == 1 && has(&j, "key renew"), "{j}");
    let file = d.file();
    let renew = || {
        let o = Command::new(env!("CARGO_BIN_EXE_tenon")).args(["key", "renew"]).arg(&file).output().unwrap();
        o.status.code().unwrap()
    };
    assert_eq!((renew(), renew()), (0, 0));
    let after = d.log();
    assert!(after.starts_with(&before));
    assert_eq!(after.lines().count(), before.lines().count() + 1);
    // A certificate from the lost key no longer lets anyone write.
    let (x, j) = d.tenon("approve 4 --id bob.key --why y", "");
    assert!(x == 1 && has(&j, "certified"), "{j}");
    std::fs::remove_file(&old_bob).unwrap();
    d.1 = Some(second);
    // cat has a new key under the old name, so cat still cannot approve cat's own change.
    std::fs::remove_file(d.0.join("cat.key")).unwrap();
    let (x, j) = d.tenon("approve 4 --as cat --why y", "");
    assert!(x == 1 && has(&j, "another agent"), "{j}");
    assert_eq!(d.tenon("approve 4 --as bob --why y", "").0, 0);
    assert_eq!(d.tenon("check", "").0, 0);

    // The log may not name an issuer that `tenon.trust` leaves out, or in another order.
    let [a, b] = [first.public(), d.1.as_ref().unwrap().public()];
    let evil = Identity::new().unwrap().public();
    for bad in [b.clone(), a.clone(), format!("{b}\n{a}"), format!("{evil}\n{b}"), format!("{a}\n{b}\n{b}"), format!("{a}\n\n{b}")] {
        std::fs::write(&trust, bad.clone() + "\n").unwrap();
        let (x, j) = d.tenon("check", "");
        assert!(x == 1 && has(&j, "E-LOG"), "{bad}: {j}");
    }
    // Nor can the log move on to a third one from there.
    std::fs::write(&trust, format!("{b}\n{a}\n{evil}\n")).unwrap();
    assert_eq!(renew(), 1);
    std::fs::write(&trust, format!("{a}\n{b}\n{evil}\n")).unwrap();
    assert_eq!(renew(), 0);
    // An unsigned log cannot be taken over later on.
    let mut log = State::default();
    let add = |id: &str| Entry { by: "ann".into(), why: String::new(), act: Act::Add { id: id.into(), header: "h".into() } };
    log.append(&add("f"), None).unwrap();
    assert!(log.append(&Entry { by: "-".into(), why: String::new(), act: Act::Trust { issuer: a } }, None).is_err());
}

/// Reviews of trusted code: another agent approves exactly the fingerprint that was proposed.
#[test]
fn trusted_code_needs_another_agent() {
    let d = Dir::signed("trusted", "");
    let run = |args: &[&str]| {
        for n in ["ann", "bob"] {
            d.identity(n);
        }
        let o = Command::new(env!("CARGO_BIN_EXE_tenon")).args(["trusted", "trusted.log"]).args(args).current_dir(&d.0).output().unwrap();
        (o.status.code().unwrap(), json::parse(String::from_utf8(o.stdout).unwrap().trim_end()).unwrap())
    };
    let is_approved = |p: &str| run(&[]).1.get("approved").unwrap().to_string().contains(p);
    assert_eq!(run(&[]).0, 1, "no log yet");
    assert_eq!(run(&["propose", "aa11", "--id", "ann.key", "--why", "x"]).0, 0);
    assert!(!is_approved("aa11"));
    assert_eq!(run(&["approve", "aa11", "--id", "ann.key", "--why", "x"]).0, 1, "one's own change");
    assert_eq!(run(&["approve", "bb22", "--id", "bob.key", "--why", "x"]).0, 1, "never proposed");
    assert_eq!(run(&["approve", "aa11", "--id", "bob.key", "--why", "read it all"]).0, 0);
    assert!(is_approved("aa11"));
    // Who wrote one change may review the next.
    assert_eq!(run(&["propose", "bb22", "--id", "bob.key", "--why", "x"]).0, 0);
    assert_eq!(run(&["approve", "bb22", "--id", "ann.key", "--why", "x"]).0, 0);
    // A program's log needs no second agent for a new block, so it is no log of reviews.
    let (code, out) = d.tenon("edit copy --as ann --base new", &sample("copy"));
    assert_eq!(code, 0, "{out}");
    let name = format!("{}.log", d.file().file_name().unwrap().to_str().unwrap());
    let o = Command::new(env!("CARGO_BIN_EXE_tenon")).args(["trusted", &name]).current_dir(&d.0).output().unwrap();
    assert!(o.status.code() == Some(1) && String::from_utf8(o.stdout).unwrap().contains("log of a program"));
    let log = d.0.join("trusted.log");
    let good = std::fs::read_to_string(&log).unwrap();
    std::fs::write(&log, good.replace("aa11", "cc33")).unwrap();
    assert_eq!(run(&[]).0, 1, "changed log");
}

/// A new file reached through a linked folder has the same issuer as once it exists.
#[test]
fn linked_folders_have_one_issuer() {
    let mut real = Dir::signed("linked", "");
    std::fs::create_dir(real.0.join("programs")).unwrap();
    let link = std::env::temp_dir().join(format!("tenon-{}-alias", std::process::id()));
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(real.0.join("programs"), &link).unwrap();
    let d = Dir(link.clone(), real.1.take());
    let (_, first) = d.tenon("edit copy --as ann --base new --why x", &sample("copy"));
    let (_, then) = d.tenon("check", "");
    let log = d.log();
    std::fs::remove_file(&link).unwrap();
    assert!(!has(&first, "E-LOG") && !has(&then, "E-LOG"), "{first}{then}");
    assert!(log.contains("\"sig\""), "{log}");
}

/// The real programs folder names one valid issuer, so bare names cannot write there.
#[test]
fn programs_have_an_issuer() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let issuer = tenon::keys::issuers_for(&root.join("programs/new.tn")).unwrap();
    let file = std::fs::read_to_string(root.join("programs").join(TRUST_FILE)).unwrap();
    assert_eq!(issuer, file.lines().collect::<Vec<_>>());
    assert!(!issuer.is_empty());
    let d = Dir::new("programs", "");
    std::fs::write(d.0.join(TRUST_FILE), file).unwrap();
    let (x, j) = d.tenon("edit copy --as ann --base new --why x", &sample("copy"));
    assert!(x == 1 && has(&j, "E-APPROVAL") && !d.file().exists(), "{j}");
}

/// The commands that agents use to get a key.
#[test]
fn key_commands() {
    let d = Dir::new("keys", "");
    let run = |a: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_tenon")).arg("key").args(a).current_dir(&d.0).output().unwrap();
        (o.status.code().unwrap(), json::parse(String::from_utf8(o.stdout).unwrap().trim_end()).unwrap())
    };
    let get = |j: &J, k: &str| j.get(k).unwrap().str().unwrap().to_string();
    let issuer = get(&run(&["new", "issuer.key"]).1, "public");
    std::fs::write(d.0.join(TRUST_FILE), &issuer).unwrap();
    let public = get(&run(&["new", "ann.key"]).1, "public");
    assert_eq!(run(&["new", "ann.key"]).0, 2, "never overwrites a key");
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(d.0.join("ann.key")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let cert = get(&run(&["issue", "issuer.key", "ann", &public]).1, "cert");
    assert_eq!(run(&["accept", "ann.key", "bob", &cert, &issuer]).0, 2, "a certificate is for one name");
    assert_eq!(run(&["accept", "ann.key", "ann", &cert, &public]).0, 2, "and from one issuer");
    assert_eq!(run(&["accept", "ann.key", "ann", &cert, &issuer]).0, 0);
    assert_eq!(run(&["issue", "issuer.key", "a b", &public]).0, 2);
    assert_eq!(run(&["issue", "issuer.key", "ann", &"0".repeat(64)]).0, 2, "a weak key");
    let (x, j) = d.tenon("edit copy --id ann.key --base new", &sample("copy"));
    assert_eq!(x, 0, "{j}");
    let (x, j) = d.tenon("edit copy --as ann --base new", &sample("copy").replace("copy", "copy2"));
    assert!(x == 1 && has(&j, "E-"), "{j}");
    assert_eq!(d.tenon("check", "").0, 0);
}

/// Eight processes change eight blocks at once, and two more fight over each one.
#[test]
fn edits_at_the_same_time() {
    let tiny = |k: usize, v: usize| format!("block b{k}\n  out rax = r: u64\n  clobber none\n  stack 0\n  give r == {k}\n{{\n{}  mov eax, {k}\n  ret\n}}\n", format!("  mov eax, {v}\n").repeat(v));
    let all: Vec<String> = (0..8).map(|k| tiny(k, 0)).collect();
    let d = Dir::new("race", &all.join("\n"));
    let path = d.file();
    let wins: Vec<usize> = std::thread::scope(|s| {
        let path: &Path = &path;
        let hs: Vec<_> = (0..24)
            .map(|t| {
                s.spawn(move || {
                    let (k, me) = (t % 8, 1 + t / 8);
                    let mut won = 0;
                    // Everyone starts from the first version, then rereads after losing.
                    let mut base = edit::rev(&parse(&tiny(k, 0)).unwrap()[0]);
                    loop {
                        match edit::edit(path, &format!("b{k}"), &base, "", edit::Who::Name(&format!("agent{t}")), "", &tiny(k, me)) {
                            Ok(_) => won += 1,
                            Err(r) => {
                                assert_eq!(r.d.code, "E-STALE", "{}", r.d.msg);
                                let J::Str(now) = &r.more[0].1 else { panic!() };
                                base = now.clone();
                                continue;
                            }
                        }
                        return won;
                    }
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert_eq!(wins, vec![1; 24]);
    let (src, log) = edit::snapshot(&path).ok().unwrap();
    assert_eq!(parse(&src).unwrap().len(), 8);
    // Baseline of 8 headers, then every edit exactly once: no update was lost.
    assert_eq!(log.as_ref().unwrap().lines, 8 + 24);
    let c = check_logged(&src, Some(&Logged { log: &log.unwrap(), whole: true }), &Opts::default(), &mut Solver::new().unwrap());
    assert!(c.ok, "{}", c.json);
}

// ---- challenges ----

#[test]
fn challenges() {
    // Precise, and wrong for the task "copy src to dst": it fills with zeros.
    let zero = sample("copy").replace("dst[i] == src[i]", "dst[i] == 0").replace("movzx eax, byte [rsi + rcx]", "mov eax, 0");
    let c = check(&zero);
    assert!(c.ok, "every automatic check passes: {}", c.json);
    let d = Dir::signed("challenge", &zero);
    std::fs::write(d.0.join("attack.tn"), &zero).unwrap();
    std::fs::write(d.0.join("unsafe.tn"), zero.replace("jb @", "jbe @")).unwrap();
    std::fs::write(d.0.join("other.tn"), sample("copy")).unwrap();
    let args = "challenge copy --as eve --why must-copy n=1 src=0x07 dst=0x09";
    for (end, why) in [
        ("--result dst=0x07", "refuses this result"),
        ("--code unsafe.tn", "does not accept"),
        ("--code other.tn", "keep the header"),
        ("", "satisfies every"),
        ("--result dst=0x0000", "needs 1 bytes"),
        ("--result src=0x00", "use dst"),
    ] {
        let (x, j) = d.tenon(format!("{args} {end}").trim_end(), "");
        assert!(x > 0 && has(&j, why), "{end}: {j}");
    }
    assert!(!edit::log_path(&d.file()).exists());
    let (x, j) = d.tenon(&format!("{args} --code attack.tn"), "");
    assert!(x == 0 && has(&j, "\"kind\":\"accepted-code\"") && has(&j, "\"result\":{\"dst\":\"00\"}"), "{j}");
    let (x, j) = d.tenon(&format!("{args} --result dst=0x00"), "");
    assert!(x == 0 && has(&j, "\"challenge\":4"), "{j}");
    let (x, j) = d.tenon("check", "");
    assert!(x == 1 && has(&j, "C-CHALLENGED") && has(&j, "\"level\":\"L1\""), "{j}");

    // One is dismissed, by someone else. The other ends with a new header.
    assert_eq!(d.tenon("dismiss 3 --as eve --why no", "").0, 1);
    assert_eq!(d.tenon("dismiss 3 --as bob --why same-as-4", "").0, 0);
    assert_eq!(d.tenon("check", "").0, 1);
    let (_, j) = d.tenon(&format!("edit copy --as ann --base {} --why fix", d.rev("copy")), &sample("copy"));
    let J::Num(n) = j.get("proposal").unwrap() else { panic!("{j}") };
    assert_eq!(d.tenon(&format!("approve {n} --as eve --why right"), "").0, 0);
    assert_eq!(d.tenon("check", "").0, 0);

    // `need` that shuts out a valid input.
    let narrow = sample("copy").replace("  give forall", "  need n > 0\n  give forall");
    let d = Dir::new("refused", &narrow);
    let (x, j) = d.tenon("challenge copy --as eve --why empty-copies-are-valid n=0", "");
    assert!(x == 0 && has(&j, "\"kind\":\"refused-input\""), "{j}");
}

/// The challenger sees the header and nothing else.
#[test]
fn read_shows_the_header_alone() {
    let d = Dir::new("read", &two());
    let (_, j) = d.tenon("read copy --header", "");
    let head = print_header(&parse(&sample("copy")).unwrap()[0]);
    assert!(has(&j, &json::s(head).to_string()) && !has(&j, "movzx"), "{j}");
    let (_, j) = d.tenon("read", "");
    assert!(has(&j, "find_byte") && !has(&j, "text"), "{j}");
}

#[test]
fn json_reads_back() {
    for t in ["{\"a\":[1,null,true,\"x\\n\\\"\\\\\\u0001é\"],\"b\":{}}", "[]", "18446744073709551615"] {
        assert_eq!(json::parse(t).unwrap().to_string(), t);
    }
    for t in ["", "{", "[1 ]", "{\"a\":1,\"a\":2}", "01", "\"\\u0041\"", "[1,]", "[,1]", "1x", "18446744073709551616", "\"\n\""] {
        assert!(json::parse(t).is_none(), "{t}");
    }
}
