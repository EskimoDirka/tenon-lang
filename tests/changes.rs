//! Generated tests, mutation, approvals, block edits and challenges.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tenon::check::{check_logged, check_source, Checked, Level, Logged, Opts};
use tenon::json::{self, J};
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
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str, src: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("tenon-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let d = Dir(d);
        if !src.is_empty() {
            std::fs::write(d.file(), src).unwrap();
        }
        d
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
        let mut a: Vec<&str> = args.split(' ').collect();
        let f = self.file();
        a.insert(1, f.to_str().unwrap());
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

    let d = Dir::new("loose", "");
    let (x, j) = d.tenon("edit copy_into --as ann --base new", &src);
    assert!(x == 1 && has(&j, "E-APPROVAL"), "{j}");
    let (x, j) = d.tenon("edit copy_into --as ann --base new --why tail-is-scratch", &src);
    assert!(x == 1 && has(&j, "\"applied\":false,\"proposal\":1"), "{j}");
    assert!(!d.file().exists());
    let (x, j) = d.tenon("review", "");
    assert!(x == 0 && has(&j, "\"why\":\"tail-is-scratch\"") && has(&j, "\"stale\":false"), "{j}");
    assert_eq!(d.tenon("check", "").0, 1, "nothing to accept yet");
    for who in ["ann", "-"] {
        let (x, j) = d.tenon(&format!("approve 1 --as {who} --why ok"), "");
        assert!(x == 1 && has(&j, "E-APPROVAL"), "{j}");
    }
    let (x, j) = d.tenon("approve 1 --as bob --why ok", "");
    assert_eq!(x, 0, "{j}");
    assert_eq!(d.src(), src);
    let (x, j) = d.tenon("check", "");
    assert!(x == 0 && has(&j, "\"level\":\"L2\"") && has(&j, "agent-names"), "{j}");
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
        ("edit copy --as ann --base new", v2.replace("rcx, 1", "rcx,1"), "E-CANON"),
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
fn header_changes_need_another_agent() {
    let d = Dir::new("header", &two());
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
    let d = Dir::new("remove", &two());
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
    let d = Dir::new("log", &two());
    let base = d.rev("copy");
    let weak = sample("copy").replace("  give forall", "  need n > 0\n  give forall");
    d.tenon(&format!("edit copy --as cat --base {base} --why x"), &weak);
    d.tenon("approve 3 --as bob --why y", "");
    assert_eq!(d.tenon("check", "").0, 0);
    let good = d.log();
    let lines: Vec<&str> = good.lines().collect();
    assert_eq!(lines.len(), 4);
    let mut cases = vec![
        good.replacen("\"why\":\"x\"", "\"why\":\"z\"", 1),
        good.replacen("\"by\":\"bob\"", "\"by\":\"cat\"", 1),
        good.replacen("\"n\":2", "\"n\":3", 1),
        good.trim_end().to_string(),
        good.replacen(",\"why\"", ", \"why\"", 1),
        [lines[0], lines[1], lines[3], ""].join("\n"),
        [lines[1], lines[0], lines[2], lines[3], ""].join("\n"),
        good.clone() + "{}\n",
    ];
    // A line with a right link that breaks a rule: cat approves cat's own proposal.
    let mut st = State::read(&(lines[..3].join("\n") + "\n")).unwrap();
    assert!(st.clone().append(&Entry { by: "cat".into(), why: "y".into(), act: Act::Approve { of: 3 } }).is_err());
    let head = |t: &str| print_header(&parse(t).unwrap()[0]);
    let reset = Act::Add { id: "copy".into(), header: head(&weak) };
    assert!(st.clone().append(&Entry { by: "cat".into(), why: "".into(), act: reset }).is_err());
    let honest = st.append(&Entry { by: "bob".into(), why: "y".into(), act: Act::Approve { of: 3 } }).unwrap();
    assert_eq!(format!("{}\n{honest}", lines[..3].join("\n")), good);
    cases.push(format!("{}\n{}", lines[..3].join("\n"), honest.replace("bob", "cat")));
    for bad in cases {
        std::fs::write(edit::log_path(&d.file()), &bad).unwrap();
        for cmd in ["check".to_string(), format!("edit copy --as eve --base {}", d.rev("copy"))] {
            let (x, j) = d.tenon(&cmd, &weak);
            assert!(x == 1 && has(&j, "E-LOG"), "{bad}\n{j}");
        }
    }
    // Leaving out the end is a valid but older log; the file no longer matches it.
    std::fs::write(edit::log_path(&d.file()), lines[..3].join("\n") + "\n").unwrap();
    assert!(has(&d.tenon("check", "").1, "E-APPROVAL"));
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
                        match edit::edit(path, &format!("b{k}"), &base, &format!("agent{t}"), "", &tiny(k, me)) {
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
    let d = Dir::new("challenge", &zero);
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
    assert!(x == 0 && has(&j, "\"challenge\":3"), "{j}");
    let (x, j) = d.tenon("check", "");
    assert!(x == 1 && has(&j, "C-CHALLENGED") && has(&j, "\"level\":\"L1\""), "{j}");

    // One is dismissed, by someone else. The other ends with a new header.
    assert_eq!(d.tenon("dismiss 2 --as eve --why no", "").0, 1);
    assert_eq!(d.tenon("dismiss 2 --as bob --why same-as-3", "").0, 0);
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
