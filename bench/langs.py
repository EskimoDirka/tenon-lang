"""How each language states a task, judges a submission and turns it into machine code.

`judge` says only what an agent may see: the language's own tools, then the
examples from the task text. Hidden cases are scored later, by score.py.
"""
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path

from native import run_cases
from tasks import MAX, TASKS

HERE = Path(__file__).resolve().parent
ROOT = Path(__file__).resolve().parent.parent
TENON = ROOT / "target/release/tenon"
ZERO = Path(os.environ.get("ZERO_HOME", ROOT.parent / "vercel-labs/zerolang"))
NODE = os.environ.get("ZERO_NODE", "/opt/node24/bin/node")
TOOL_LIMIT_S = 120


def sh(args, cwd, limit=TOOL_LIMIT_S, stdin=None):
    env = {"PATH": "/usr/bin:/bin:" + str(Path.home() / ".cargo/bin"), "HOME": str(Path.home()), "LANG": "C.UTF-8", "ZERO_OUTPUT": "compact"}
    try:
        r = subprocess.run([str(a) for a in args], cwd=cwd, capture_output=True, text=True, errors="replace", timeout=limit, env=env, input=stdin)
    except subprocess.TimeoutExpired:
        return 124, f"stopped after {limit} seconds"
    return r.returncode, (r.stdout + r.stderr).strip()


def shown(v):
    return "0x" + v.hex() if isinstance(v, bytes) else v


def example_text(task, i, skip=()):
    c = task.examples[i]
    ret, after = task.model(c)
    given = ", ".join(f"{p.name} = {shown(c[p.name])}" for p in task.params if p.name not in skip)
    gives = ([f"returns {ret}"] if task.ret else []) + [f"{k} afterwards = {shown(v)}" for k, v in after.items()]
    return f"- {given}: {'; '.join(gives)}"


class Lang:
    helpers = ()  # subcommands of the language's own tool that inspect but do not judge

    def build(self, task, d):
        """Machine code of the submission in `d` for run_cases, or None."""
        raise NotImplementedError

    def check(self, task, d):
        """(accepted by the language's own tools, their output)"""
        raise NotImplementedError

    def examples(self, task, d):
        target = self.build(task, d)
        if target is None:
            return False, "could not build the submission"
        bad = run_cases(task, target, task.examples)
        if bad is None:
            return True, "all examples of the task pass"
        return False, "an example of the task fails: " + json.dumps(readable(bad))

    def judge(self, task, d):
        # C and Rust run the examples inside their own check, and say so with a third value:
        # a wrong result there is the examples' catch, not the language's.
        ok, out, *examples = self.check(task, d)
        r = {"tool_ok": ok, "examples_ok": None, "output": out}
        if examples == [False]:
            r["examples_ok"] = False
        elif ok:
            r["examples_ok"], text = self.examples(task, d)
            r["output"] = (out + "\n" + text).strip()
        return r


def readable(x):
    if isinstance(x, dict):
        return {k: readable(v) for k, v in x.items()}
    return shown(x)


# ---- Tenon

WRONG_RESULT = 3  # exit code of an examples program whose results are wrong; crashes give others

REGS = ["rdi", "rsi", "rdx", "rcx", "r8", "r9"]
LOW = {"rdi": "dil", "rsi": "sil", "rdx": "dl", "rcx": "cl", "r8": "r8b", "r9": "r9b"}


class Tenon(Lang):
    file = "solution.tn"
    helpers = ("help", "known", "list", "run")
    note = (
        "Write the solution in Tenon, whose short reference is above. Submit the whole program, starting with the given "
        "lines unchanged; add the other header lines, the body, and more blocks if you want them. Do not add `need` lines to "
        "the given block. It is accepted when `tenon check` reports `ok` true and level L2 for every block, and the examples pass. "
        "The `headers-unlogged` note is expected. `tenon fmt` runs on every submission before the check."
    )
    helper_note = (
        "`helper` runs `known LINE`, `list BLOCK`, or `run BLOCK [--trace] NAME=VALUE...` on your last submission, and "
        "`help SECTION` or `help CODE` at any time."
    )

    def interface(self, task):
        out = [f"block {task.id}"]
        for p, reg in zip(task.params, REGS):
            if p.elem:
                out.append(f"  in {reg} = {p.name}: &{'mut ' if p.mut else ''}[u{8 * p.elem}; {p.count}]")
            else:
                out.append(f"  in {reg if p.bits == 64 else LOW[reg]} = {p.name}: u{p.bits}")
        if task.ret:
            out.append(f"  out rax = {task.ret}: u64")
        return out, [f"  need {n}" for n in task.needs]

    def start(self, task):
        a, b = self.interface(task)
        return "\n".join(a + (["  (your clobber and stack lines)"] + b if b else [])) + "\n"

    def reference(self):
        code, out = sh([TENON, "help"], ROOT)
        assert code == 0, out
        return out

    def help(self, topic):
        """`tenon help TOPIC`, but from the copy of SPEC.md without programs that copy memory (DECISIONS D16)."""
        code, spec = sh([sys.executable, ROOT / "tools/agent-reference.py"], ROOT)
        assert code == 0, spec
        if section := re.search(rf"^## {re.escape(topic)}\. .*?(?=^## |\Z)", spec, re.S | re.M):
            return section[0].strip()
        lines = [x for x in spec.splitlines() if f"`{topic}`" in x]
        if re.match("[EC]-", topic) and lines:
            return "\n".join(lines)
        return "no such topic. Give an error code such as E-INV, or a section number: " + "; ".join(re.findall("^## (.*)", spec, re.M))

    def check(self, task, d):
        sh([TENON, "fmt", self.file], d)
        text = (d / self.file).read_text()
        block = re.search(rf"^block {task.id}\n(.*?)^\{{", text, re.S | re.M)
        if not block:
            return False, f"there is no `block {task.id}`"
        lines = block[1].splitlines()
        start, needs = self.interface(task)
        got = [x for x in lines if re.match(r"\s*(in|out) ", x)], [x for x in lines if re.match(r"\s*need ", x)]
        if sorted(x.strip() for x in got[0]) != sorted(x.strip() for x in start[1:]):
            return False, "the `in` and `out` lines must be the given ones"
        if [x.strip() for x in got[1]] != [x.strip() for x in needs]:
            return False, f"the `need` lines of `{task.id}` must be exactly the given ones ({len(needs)})"
        code, out = sh([TENON, "check", self.file], d)
        return code == 0, out

    def build(self, task, d):
        blocks, at = {}, {task.id: 0}
        todo = [task.id]
        while todo:
            name = todo.pop()
            code, out = sh([TENON, "list", self.file, name], d)
            if code:
                return None
            j = json.loads(out)
            blocks[name] = j["code"]
            for b in j.get("then", []) if name == task.id else []:
                at[b["id"]] = b["at"]
                todo.append(b["id"])
        image = b""
        for name in sorted(blocks, key=at.get):
            assert len(image) == at[name]
            for i in blocks[name]:
                raw = bytes.fromhex(i["bytes"])
                if i["text"].startswith("call "):  # listed relative to its own block; place it in this image
                    raw = raw[:1] + (at[i["text"][5:]] - len(image) - 5).to_bytes(4, "little", signed=True)
                image += raw
        return "bytes", image

    def helper(self, task, d, args):
        if args[0] == "help":
            return 0, self.help(*args[1:2]) if args[1:] else self.reference()
        return sh([TENON, args[0], self.file, *args[1:]], d)


# ---- Zero


class Zero(Lang):
    file = "solution.hex"
    helpers = ("help", "index", "slice", "search", "lint", "lint-offsets", "offset", "fmt")
    CALLER_SAVED = ["rax", "rcx", "rdx", "rsi", "rdi", "r8", "r9", "r10", "r11"]
    note = (
        "Write the solution as x86-64 machine code for Zero, whose short guide is above. Submit one "
        "routine as a `.hex` file: a line per instruction, `offset: bytes ; comment`. Arguments and return value are in the "
        "registers listed below. It is accepted when `zero verify-leaf --profile zerolang-func-v2 --contract contract.json` "
        "says `verified`, and the examples pass. The contract is given below; its code digest and size are filled in for you. "
        "It lets you overwrite any caller-saved register. Zero's catalog, projects and calls are not available in this task. "
        "`zero fmt` runs on every submission before the check."
    )
    helper_note = "`helper` runs these `zero` commands on your last submission, with FILE for its name: " + ", ".join(helpers[1:]) + ". `helper help TOPIC` works at any time."
    DOCS = {
        "guide": "skills/zerolang/SKILL.md",
        "targets": "skills/zerolang/references/targets.md",
        "errors": "skills/zerolang/references/errors.md",
        "proofs": "docs/content/docs/verifier/proof-core.mdx",
        "isa": "docs/content/docs/verifier/isa-and-decoders.mdx",
        "contracts": "docs/content/docs/catalog/contracts.mdx",
    }

    def contract(self, task, code):
        lengths = {}
        params = []
        by = {p.name: (p, r) for p, r in zip(task.params, REGS)}

        def span(p):
            if isinstance(p.count, int):
                return {"op": "const", "value": p.count * p.elem}
            name, factor = task.alias.get(p.count, (p.count, 1))
            lengths[name] = lengths[p.count] = True
            e = {"op": "param", "reg": by[name][1]}
            factor *= p.elem
            return e if factor == 1 else {"op": "mul", "a": e, "b": {"op": "const", "value": factor}}

        spans = {p.name: span(p) for p in task.params if p.elem}
        for p, reg in zip(task.params, REGS):
            if p.elem:
                places = ["scratch", "arena", "stack"] if p.mut else ["buf", "rodata", "scratch", "arena", "stack"]
                params.append({"reg": reg, "name": p.name, "kind": "ptr", "access": "readwrite" if p.mut else "read", "regions": places, "span_bytes": spans[p.name], "align": 1, "nullable": False})
            else:
                top = 255 if p.bits == 8 else "profile.max_copy_bytes" if p.name in lengths else "profile.max_u64"
                params.append({"reg": reg, "name": p.name, "kind": "int", "width": p.bits, "signed": False, "min": 0, "max": top})
        mut = [r for p, r in zip(task.params, REGS) if p.mut]
        ptr = [r for p, r in zip(task.params, REGS) if p.elem]
        pairs = [[a, b] for i, a in enumerate(ptr) for b in ptr[i + 1 :] if a in mut or b in mut]
        ret = [{"reg": "rax", "name": task.ret, "kind": "int", "width": 64, "signed": True, "min": -1, "max": "profile.max_tracked"}] if task.ret else []
        return {
            "schema": "zerolang-contract-v1",
            "id": "bench/" + task.id,
            "version": "0.0.0",
            "target": "linux-x86_64",
            "isa_profile": "zerolang-func-v2",
            "verification_mode": "self_verified",
            "code_sha256": "sha256:" + hashlib.sha256(code).hexdigest(),
            "code_bytes": len(code),
            "rodata": None,
            "allowed_entry_offsets": [0],
            "abi": {
                "params": params,
                "returns": ret,
                "clobbers": self.CALLER_SAVED + ["flags"],
                "preserves": ["rbx", "rbp", "rsp", "r12", "r13", "r14", "r15"],
                "stack_bytes": 48,
                "stack_align": 8,
            },
            "memory": {"side_effect_class": "mem_write" if mut else "pure", "disjoint_pairs": pairs, "writes_only_declared_params": True},
            "termination": {"kind": "bounded_loop", "max_iterations": {"op": "const", "value": 4096}},
        }

    def start(self, task):
        regs = "\n".join(f"{r if p.bits == 64 else LOW[r]} = {p.name}" for p, r in zip(task.params, REGS))
        regs += "\nrax = return value" if task.ret else ""
        return f"{regs}\n\ncontract.json:\n{json.dumps(self.contract(task, b''), separators=(',', ':'))}\n"

    def reference(self):
        """Ours, as short as Tenon's. Zero's own documents, which the pilots gave in full, are behind `help`."""
        return (HERE / "ZERO.md").read_text()

    def help(self, topic):
        if topic not in self.DOCS:
            return "the topics are: " + ", ".join(self.DOCS)
        return strip_figures((ZERO / self.DOCS[topic]).read_text())

    def code(self, d):
        out = b""
        for line in (d / self.file).read_text().splitlines():
            line = re.split(r"[;#]", line)[0].strip()
            m = re.fullmatch(r"(?:(?:0x)?[0-9a-fA-F]+:)?((?:\s*[0-9a-fA-F]{2})*)\s*", line)
            if not m:
                return None
            out += bytes.fromhex(m[1])
        return out or None

    def zero(self, d, *args):
        return sh([NODE, ZERO / "src/cli.ts", *args], d)

    def check(self, task, d):
        self.zero(d, "fmt", "--file", self.file)
        code = self.code(d) or b""  # if we cannot read it, Zero says why
        (d / "contract.json").write_text(json.dumps(self.contract(task, code)))
        status, out = self.zero(d, "verify-leaf", "--profile", "zerolang-func-v2", "--file", self.file, "--contract", "contract.json")
        if status == 0 and not code:
            raise RuntimeError("Zero accepted a file that the harness cannot read")
        return status == 0, out

    def build(self, task, d):
        code = self.code(d)
        return ("bytes", code) if code else None

    def helper(self, task, d, args):
        if args[0] == "help":
            return 0, self.help(*args[1:2]) if args[1:] else self.reference()
        return self.zero(d, *[self.file if a == "FILE" else a for a in args])


def strip_figures(text):
    """Drawings cost tokens and say nothing to a reader of text."""
    return re.sub(r"<Figure.*?</Figure>\n*", "", text, flags=re.S)


# ---- C


def c_type(p):
    return ("" if p.mut else "const ") + f"uint{8 * p.elem}_t *{p.name}" if p.elem else f"uint{p.bits}_t {p.name}"


def c_proto(task):
    return f"{'uint64_t' if task.ret else 'void'} {task.id}({', '.join(c_type(p) for p in task.params)})"


class C(Lang):
    file = "solution.c"
    note = (
        "Write the solution in C11. Submit the whole file. It is accepted when gcc compiles it, and the examples pass with "
        "AddressSanitizer and UndefinedBehaviorSanitizer on. Pointers do not overlap. A length that is 0 may come with any pointer."
    )
    WARN = ["-std=c11", "-Wall", "-Wextra"]

    def start(self, task):
        sizes = "\n".join(f"/* {p.name} points to {p.count} elements */" for p in task.params if p.elem)
        return f"#include <stddef.h>\n#include <stdint.h>\n\n{sizes}\n{c_proto(task)}\n"

    def reference(self):
        return ""

    def check(self, task, d):
        lines = ["#include <stdint.h>", "#include <stdio.h>", "#include <stdlib.h>", "#include <string.h>", c_proto(task) + ";", "static int bad;",
            "static void *copy(const char *s, size_t n) { void *p = malloc(n); if (n) memcpy(p, s, n); return p; }",
            "static void same(int e, const char *name, const void *got, const char *want, size_t n) {",
            '  if (n && memcmp(got, want, n)) { bad = 1; printf("example %d: %s afterwards is 0x", e, name);',
            '    for (size_t i = 0; i < n; i++) printf("%02x", ((const unsigned char *)got)[i]); puts(""); } }',
            "int main(void) {"]
        for i, c in enumerate(task.examples, 1):
            ret, after = task.model(c)
            lines.append("  {")
            for p in task.params:
                if p.elem:
                    lines.append(f"    uint{8 * p.elem}_t *{p.name} = copy({c_bytes(c[p.name])}, {len(c[p.name])});")
            args = ", ".join(p.name if p.elem else f"{c[p.name]}u" + ("ll" if p.bits == 64 else "") for p in task.params)
            if task.ret:
                lines.append(f"    unsigned long long got = {task.id}({args});")
                lines.append(f'    if (got != {ret}ull) {{ bad = 1; printf("example {i}: returned %llu, not {ret}\\n", got); }}')
            else:
                lines.append(f"    {task.id}({args});")
            for p in task.params:
                if p.elem:
                    lines.append(f'    same({i}, "{p.name}", {p.name}, {c_bytes(after.get(p.name, c[p.name]))}, {len(c[p.name])});')
                    lines.append(f"    free({p.name});")
            lines.append("  }")
        lines += [f"  return bad ? {WRONG_RESULT} : 0;", "}"]
        (d / "examples.c").write_text("\n".join(lines) + "\n")
        san = ["-g", "-O1", "-fsanitize=address,undefined", "-fno-sanitize-recover=all"]
        code, out = sh(["gcc", *self.WARN, *san, "-c", self.file, "-o", "solution.o"], d)
        if code:
            return False, out
        code, more = sh(["gcc", "-std=c11", *san, "examples.c", "solution.o", "-o", "examples"], d)
        if code:
            return False, (out + "\n" + more).strip()
        code, more = sh(["./examples"], d, 20)
        text = "\n".join(x for x in (out, more, "" if code else "compiled; sanitizers found nothing") if x)
        return (True, text, False) if code == WRONG_RESULT else (code == 0, text)

    def build(self, task, d):
        code, _ = sh(["gcc", "-std=c11", "-O2", "-shared", "-fPIC", self.file, "-o", "solution.so"], d)
        return None if code else ("so", str(d / "solution.so"), task.id)


def c_bytes(b):
    return '"' + "".join(f"\\{x:03o}" for x in b) + '"'


# ---- Rust


class Rust(Lang):
    file = "solution.rs"
    note = (
        "Write the solution in Rust, without `unsafe`. Submit the whole file. It is accepted when rustc compiles it with "
        "`-F unsafe_code`, and the examples pass in a debug build. Lengths come with the slices."
    )

    def lengths(self, task):
        return {p.count for p in task.params if p.elem} | {a for a, _ in task.alias.values()}

    def args(self, task):
        return [p for p in task.params if p.elem or p.name not in self.lengths(task)]

    def signature(self, task):
        def ty(p):
            if not p.elem:
                return f"u{p.bits}"
            inner = f"[u{8 * p.elem}; {p.count}]" if isinstance(p.count, int) else f"[u{8 * p.elem}]"
            return ("&mut " if p.mut else "&") + inner

        args = ", ".join(f"{p.name}: {ty(p)}" for p in self.args(task))
        return f"pub fn {task.id}({args}){' -> u64' if task.ret else ''}"

    def start(self, task):
        lens = [f"// {p.count} is {p.name}.len()" for p in task.params if p.elem and not isinstance(p.count, int)]
        seen = dict((x.split()[1], x) for x in reversed(lens))
        return "\n".join([*seen.values(), self.signature(task)]) + "\n"

    def reference(self):
        return ""

    def rlib(self, d, *flags):
        return sh(["rustc", "--edition", "2021", "--crate-type", "rlib", "--crate-name", "solution", "-F", "unsafe_code", *flags, self.file, "-o", "libsolution.rlib"], d)

    def check(self, task, d):
        code, out = self.rlib(d)
        if code:
            return False, out
        lines = ["fn main() {", "    let mut bad = false;"]
        for i, c in enumerate(task.examples, 1):
            ret, after = task.model(c)
            lines.append("    {")
            for p in task.params:
                if p.elem:
                    lines.append(f"        let mut {p.name} = {rust_values(p, c[p.name])};")
            args = ", ".join((("&mut " if p.mut else "&") + p.name) if p.elem else f"{c[p.name]}" for p in self.args(task))
            lines.append(f"        let got = solution::{task.id}({args});")
            if task.ret:
                lines.append(f'        if got != {ret} {{ bad = true; println!("example {i}: returned {{got}}, not {ret}"); }}')
            for k, v in after.items():
                p = next(p for p in task.params if p.name == k)
                lines.append(f'        if {k} != {rust_values(p, v)} {{ bad = true; println!("example {i}: {k} afterwards is {{{k}:?}}"); }}')
            lines.append("    }")
        lines += ["    std::process::exit(if bad { %d } else { 0 });" % WRONG_RESULT, "}"]
        (d / "examples.rs").write_text("#![allow(unused)]\n" + "\n".join(lines) + "\n")
        code, more = sh(["rustc", "--edition", "2021", "examples.rs", "--extern", "solution=libsolution.rlib", "-o", "examples"], d)
        if code:
            return False, (out + "\n" + more).strip()
        code, more = sh(["./examples"], d, 20)
        text = "\n".join(x for x in (out, more, "" if code else "compiled") if x)
        return (True, text, False) if code == WRONG_RESULT else (code == 0, text)

    def build(self, task, d):
        code, _ = self.rlib(d, "-O")
        if code:
            return None
        raw, make = [], []
        for p in task.params:
            raw.append(f"{p.name}: " + (f"*{'mut' if p.mut else 'const'} u{8 * p.elem}" if p.elem else f"u{p.bits}"))
        for p in self.args(task):
            if not p.elem:
                make.append(p.name)
                continue
            kind = "_mut" if p.mut else ""
            s = f"std::slice::from_raw_parts{kind}({p.name}, {p.count} as usize)"
            make.append(f"{s}.try_into().unwrap()" if isinstance(p.count, int) else s)
        (d / "wrap.rs").write_text(
            "#![allow(unused)]\n#[no_mangle]\npub unsafe extern \"C\" fn entry(" + ", ".join(raw) + ")" + (" -> u64" if task.ret else "")
            + f" {{\n    solution::{task.id}({', '.join(make)})\n}}\n"
        )
        code, out = sh(["rustc", "--edition", "2021", "-O", "--crate-type", "cdylib", "wrap.rs", "--extern", "solution=libsolution.rlib", "-o", "solution.so"], d)
        if code:
            raise RuntimeError(out)
        return "so", str(d / "solution.so"), "entry"


def rust_values(p, b):
    xs = [int.from_bytes(b[i : i + p.elem], "little") for i in range(0, len(b), p.elem)]
    body = "[" + ", ".join(map(str, xs)) + f"] as [u{8 * p.elem}; {len(xs)}]"
    return f"({body})" if isinstance(p.count, int) else f"({body}).to_vec()"


LANGS = {"tenon": Tenon(), "zero": Zero(), "c": C(), "rust": Rust()}


def prompt(lang, task):
    """(system prompt, user prompt)"""
    L = LANGS[lang]
    ref = L.reference()
    system = (ref + "\n\n---\n\n" if ref else "") + (
        "You are solving one small programming task. You work only through the tools `submit`, `run`"
        + (" and `helper`" if L.helpers else "")
        + ".\n\n"
        + L.note
        + "\n\nEvery `submit` counts as one attempt, and you have 8. A rejected submission returns the tools' output. "
        "Hidden tests decide whether an accepted submission is right, so accepted is not enough: it must do what the task says "
        "for every input the task allows. `run` executes your last submission on inputs you choose and shows what it does. "
        + (L.helper_note + " " if L.helpers else "")
        + "Stop as soon as a submission is accepted."
    )
    skip = LANGS["rust"].lengths(task) if lang == "rust" else ()
    examples = "\n".join(example_text(task, i, skip) for i in range(len(task.examples)))
    return system, (
        f"# Task: {task.id}\n\n{task.text}\n\nExamples (bytes lowest address first; words are little-endian):\n{examples}\n\n"
        f"Given:\n\n```\n{L.start(task)}```\n" + (f"\nThe code to change:\n\n```\n{base_code(lang, task)}```\n" if task.base else "")
    )


def base_code(lang, task):
    return next((HERE / "solutions" / lang).glob(task.base + ".*")).read_text()


def read_inputs(task, given):
    """Inputs for `run`, from JSON: numbers, or bytes as 0x hex. Lengths may be left out."""
    c = {}
    for p in task.params:
        if p.elem:
            v = given.get(p.name)
            if isinstance(v, str) and re.fullmatch(r"0x([0-9a-fA-F]{2})*", v):
                c[p.name] = bytes.fromhex(v[2:])
            elif v is None and p.mut:
                c[p.name] = None
            else:
                raise ValueError(f"`{p.name}` must be bytes, lowest address first, like 0x0a0b")
    for p in task.params:
        if not p.elem:
            v = given.get(p.name)
            if v is None:
                sizes = [len(c[q.name]) // q.elem for q in task.params if q.elem and q.count == p.name and c[q.name] is not None]
                if not sizes:
                    raise ValueError(f"`{p.name}` is missing")
                v = sizes[0]
            v = int(v, 0) if isinstance(v, str) else v
            if not isinstance(v, int) or not 0 <= v < 2**p.bits:
                raise ValueError(f"`{p.name}` must be a number below 2^{p.bits}")
            c[p.name] = v
    for p in task.params:
        if p.elem:
            if not isinstance(p.count, int) and c[p.count] > 65536:
                raise ValueError(f"`{p.count}` is at most 65536 here")
            if c[p.name] is None:
                c[p.name] = bytes(p.size(c))
            if len(c[p.name]) != p.size(c):
                raise ValueError(f"`{p.name}` must be {p.size(c)} bytes long, not {len(c[p.name])}")
    for a, (b, k) in task.alias.items():
        if c[a] != k * c[b]:
            raise ValueError(f"`{a}` must be {k} * `{b}`")
    return c


assert MAX and TASKS
