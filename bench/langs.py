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

import forms
from native import run_cases
from tasks import MAX, TASKS

HERE = Path(__file__).resolve().parent
ROOT = Path(__file__).resolve().parent.parent
TENON = ROOT / "target/release/tenon"
ZERO = Path(os.environ.get("ZERO_HOME", ROOT.parent / "vercel-labs/zerolang"))
NODE = os.environ.get("ZERO_NODE", "/opt/node24/bin/node")
TOOL_LIMIT_S = 120


def sh(args, cwd, limit=TOOL_LIMIT_S, stdin=None, path=""):
    env = {"PATH": path + "/usr/bin:/bin:" + str(Path.home() / ".cargo/bin"), "HOME": str(Path.home()), "LANG": "C.UTF-8", "ZERO_OUTPUT": "compact"}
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
    base_title = "The code to change"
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

    def base(self, task):
        """The code to change, for a task that has some."""
        if task.base == "broken":
            return (HERE / f"broken/{task.id}.tn").read_text()
        return next((HERE / "solutions" / self.name).glob(task.base + ".*")).read_text()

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
            if p.name == task.ghost and self.ghosts():
                reg = "ghost0"
            if p.elem:
                out.append(f"  in {reg} = {p.name}: &{'mut ' if p.mut else ''}[u{8 * p.elem}; {p.count}]")
            else:
                out.append(f"  in {reg if p.bits == 64 else LOW[reg]} = {p.name}: u{p.bits}")
        if task.ret:
            out.append(f"  out rax = {task.ret}: " + (f"ptr {task.points}" if task.points else "u64"))
        return out, [f"  need {n}" for n in task.needs]

    def ghosts(self):
        """Whether this version has ghost regions."""
        return "\n## 19. Ghost regions" in (ROOT / "SPEC.md").read_text()

    def start(self, task):
        a, b = self.interface(task)
        lib = [t.split("\n{")[0] + "\n{ .. }\n" for t in self.library(task)]
        if task.shared:
            lib = [s.rstrip("\n") + "\n" for s in self.sets(task)] + lib
            return "\n".join(a) + "\n\nThe file has these lines already. Use them if they help, but leave them out of what you submit:\n\n" + "\n".join(lib)
        if task.gives:
            b = b + [f"  give {g}" for g in task.gives] + ["  (your other `give` lines)"]
        more = "\nThese blocks stand behind yours in the file. Call them, but leave them out of what you submit:\n\n" + "\n".join(lib) if lib else ""
        return "\n".join(a + (["  (your clobber and stack lines)"] + b if b else [])) + "\n" + more

    def shared(self, task):
        """The file of blocks with equal `def` lines, in the form that this version has for it."""
        return (HERE / "shared" / ("" if "`defs " in self.reference() else "plain") / task.shared).read_text()

    def sets(self, task):
        """What stands above the agent's blocks: [the text] or []."""
        text = self.shared(task) if task.shared else ""
        return [text[: text.index("\nblock ")]] if text.startswith("defs ") else []

    def library(self, task):
        """The text of the blocks that the task offers."""
        texts = [(re.search(rf"^block {n}\n.*?^\}}\n", (ROOT / f).read_text(), re.S | re.M)[0]) for f, names in task.lib.items() for n in names]
        if task.shared:
            texts += re.findall(r"^block \w+\n.*?^\}\n", self.shared(task), re.S | re.M)
        return texts

    def reference(self):
        code, out = sh([TENON, "help"], ROOT)
        assert code == 0, out
        return out

    def help(self, topic):
        """`tenon help TOPIC`, but from the copy of SPEC.md without programs that copy memory (DECISIONS D16)."""
        code, spec = sh([sys.executable, ROOT / "tools/agent-reference.py"], ROOT)
        assert code == 0, spec
        # The names that `tenon help` knows too, in versions that have the section.
        names = {"vectors": "14", "pointers": "15"} | ({"avx2": "16"} if "\n## 16. " in spec else {}) | ({"sha": "17"} if "\n## 17. " in spec else {})
        topic = names.get(topic, topic)
        if section := re.search(rf"^## {re.escape(topic)}\. .*?(?=^## |\Z)", spec, re.S | re.M):
            return section[0].strip()
        lines = [x for x in spec.splitlines() if f"`{topic}`" in x]
        if re.match("[EC]-", topic) and lines:
            return "\n".join(lines)
        return "no such topic. Give an error code such as E-INV, or a section number: " + "; ".join(re.findall("^## (.*)", spec, re.M))

    def check(self, task, d):
        sets = self.sets(task)
        if sets:
            # `fmt` has to know the set; then it goes again.
            (d / self.file).write_text("\n".join(sets + [(d / self.file).read_text()]))
        sh([TENON, "fmt", self.file], d)
        if sets:
            (d / self.file).write_text((d / self.file).read_text().removeprefix(sets[0] + "\n"))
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
        if left := [g for g in task.gives if f"give {g}" not in {x.strip() for x in lines}]:
            return False, f"`{task.id}` must have the given line `give {left[0]}`"
        lib = self.library(task)
        names = [x.split("\n")[0][6:] for x in lib]
        if twice := [n for n in names if re.search(rf"^block {n}$", text, re.M)]:
            return False, f"leave out `{twice[0]}`; it stands behind your blocks already"
        body = text[block.end() :].split("\n}")[0]
        for name, most in task.calls.items():
            made = [x for x in re.findall(r"^  call (\w+)$", body, re.M) if x == name or name == "own" and x not in names]
            if len(made) < most:
                return False, f"`{task.id}` must call " + (f"`{name}`" if name != "own" else "a block of your own") + (" twice" if most == 2 else "")
        for name in task.uses:
            if not re.search(rf"^  {name} ", body, re.M):
                return False, f"`{task.id}` must use `{name}`"
        sets = self.sets(task)
        if lib or sets:
            (d / self.file).write_text("\n".join(sets + [text.rstrip("\n") + "\n"] + lib))
        code, out = sh([TENON, "check", self.file], d)
        return code == 0, self.own_lines(task, out)

    def own_lines(self, task, out):
        """Line numbers as the agent counts them, without the set above."""
        above = sum(s.count("\n") + 1 for s in self.sets(task))
        return re.sub(r'("line":|\bline )(\d+)', lambda m: m[1] + str(int(m[2]) - above if int(m[2]) > above else m[2]), out) if above else out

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
        if args[0] == "known" and args[1:] and args[1].isdigit():
            args = [args[0], str(int(args[1]) + sum(s.count("\n") + 1 for s in self.sets(task))), *args[2:]]
        code, out = sh([TENON, args[0], self.file, *args[1:]], d)
        return code, self.own_lines(task, out)


class TenonForm(Tenon):
    """Tenon in another form: turned into text here, checked by the same tool, answered in the form's own places."""

    title = ""  # how the reference introduces the form
    swaps = ()  # what the short reference says about syntax, in this form instead

    def reference(self):
        ref = super().reference()
        example = re.search(r"```tenon\n(.*?)```", ref, re.S)
        ref = ref.replace(example[0], self.title + "\n\n```json\n" + self.example(example[1]) + "```")
        for a, b in self.swaps:
            assert ref.count(a) == 1, a
            ref = ref.replace(a, b)
        return ref

    def convert(self, task, d):
        raise NotImplementedError

    def check(self, task, d):
        try:
            text, where = self.convert(task, d)
        except forms.Bad as e:
            return False, str(e)
        (d / Tenon.file).write_text(text)
        (d / "where.json").write_text(json.dumps(where))
        ok, out = LANGS["tenon"].check(task, d)
        return ok, self.placed(out, where)

    def placed(self, out, where):
        try:
            return json.dumps(forms.placed(json.loads(out), where), separators=(",", ":"), ensure_ascii=False)
        except ValueError:
            return out

    def build(self, task, d):
        return LANGS["tenon"].build(task, d) if (d / Tenon.file).exists() else None

    def helper(self, task, d, args):
        if args[0] == "help":
            note = "" if not args[1:] else "(This is about the text form. Contracts, instructions and rules are the same in yours.)\n\n"
            return 0, note + self.help(*args[1:2]) if args[1:] else self.reference()
        if not (d / Tenon.file).exists():
            return 1, "the last submission could not be read, so there is nothing to look at"
        where = json.loads((d / "where.json").read_text())
        if args[0] == "known":
            at = " ".join(args[1:])
            if at not in where:
                return 1, f"no place `{at}`; places look like `{where[-2]}`"
            args = ["known", str(where.index(at) + 1)]
        code, out = LANGS["tenon"].helper(task, d, args)
        return code, self.placed(out, where)

    HELP = (
        "`helper` runs `known PLACE`, `list BLOCK`, or `run BLOCK [--trace] NAME=VALUE...` on your last submission, and "
        "`help SECTION` or `help CODE` at any time. A PLACE is written as in the answers: "
    )
    ACCEPT = (
        "It is accepted when `tenon check` reports `ok` true and level L2 for every block, and the examples pass. "
        "The `headers-unlogged` note is expected. `tenon fmt` runs on every submission before the check."
    )


class TenonJson(TenonForm):
    file = "solution.json"
    title = "A block is a JSON object. A program with several blocks is a list of them."
    swaps = (
        ("## Header, in this order\n", "## Header\n\nEach line below is a field of the block: the keyword is the key, and the rest is the value, or a list of values.\n"),
        ("- One instruction or label per line, no comments. The last one is `ret` or `jmp`. One empty line between blocks.\n", "- `body` is a list of strings, one instruction or label each, no comments. The last one is `ret` or `jmp`.\n"),
        ("`loop @name` starts a loop, and only code in the loop jumps back to it. Then come `inv` lines (at least one) and one `dec`.", '`{"loop":"name","inv":[...],"dec":"...","body":[...]}` is a loop, and only code in its `body` jumps back to `@name`. It has at least one `inv` and one `dec`.'),
        ("tenon known FILE LINE                   what is known just before a line", "tenon known FILE PLACE                  what is known just before a place"),
        ("Write number facts as `need` and `inv` lines of their own", "Write number facts as `need` and `inv` strings of their own"),
    )
    note = (
        "Write the solution in Tenon, in JSON, whose short reference is above. Submit the whole program, starting with the given "
        "fields unchanged; add the other fields, the body, and more blocks if you want them. Do not add `need` to "
        "the given block. " + TenonForm.ACCEPT
    )
    helper_note = TenonForm.HELP + "`find_byte body[3].body[0]`, `find_byte body[3].inv[0]`."

    def example(self, text):
        return forms.to_json(text)

    def fields(self, task):
        a, needs = self.interface(task)
        h = {k: [x.strip().split(" ", 1)[1] for x in a[1:] if x.strip().startswith(k + " ")] for k in ("in", "out")}
        return {k: forms.one(v) for k, v in (h | {"need": [x.strip()[5:] for x in needs]}).items() if v}

    def start(self, task):
        return f'{{"block":"{task.id}",\n' + "\n".join(f' "{k}":{json.dumps(v)},' for k, v in self.fields(task).items()) + "\n"

    def convert(self, task, d):
        return forms.json_text((d / self.file).read_text())

    def base(self, task):
        return forms.to_json(LANGS["tenon"].base(task))


class TenonGraph(TenonJson):
    file = "operations.txt"
    title = (
        "The program is a stored graph, and you change it with operations, one JSON object per line. `header` sets the fields it "
        "names. `node` adds a node, or replaces it whole. `{\"drop\":\"name\"}` removes one. Everything else stays, so after a "
        "refusal send only what changes."
    )
    swaps = (
        ("## Header, in this order\n", "## Header\n\nEach line below is a field of `header`: the keyword is the key, and the rest is the value, or a list of values.\n"),
        ("- One instruction or label per line, no comments. The last one is `ret` or `jmp`. One empty line between blocks.\n", '- A node has `code`, a list of strings, one instruction each, without jumps. After it comes at most one conditional jump, a field such as `"jb":"target"`, and then `to`, the node that follows, unless `code` ends with `ret`. The block begins at `start`.\n- The tool puts the nodes in order. It writes `jmp` only where `to` cannot come next. For another block of the program, add `"block":"name"` to each of its operations.\n'),
        ("- `@name:` is a label, reached only by jumps **forward**. `loop @name` starts a loop, and only code in the loop jumps back to it. Then come `inv` lines (at least one) and one `dec`.", "- A node with `inv` (at least one) and `dec` is a loop head. Only the nodes of its loop go back to it, and nothing goes back to any other node."),
        ("| `jmp` `je` ", "| fields `je` "),
        ("tenon known FILE LINE                   what is known just before a line", "tenon known FILE PLACE                  what is known just before a place"),
        ("Write number facts as `need` and `inv` lines of their own", "Write number facts as `need` and `inv` strings of their own"),
    )
    note = (
        "Write the solution in Tenon, as operations on a stored graph; the short reference is above. The given header is stored "
        "already: do not change its `in`, `out` and `need`. Each submission is a list of operations, applied to what is stored; "
        "add the other header fields, the nodes, and more blocks if you want them. " + TenonForm.ACCEPT
    )
    helper_note = TenonForm.HELP + "`node next, code[0]`, `node next, inv[0]`. `helper stored` prints the stored graph."
    helpers = (*Tenon.helpers, "stored")
    base_title = "The code to change; it is what is stored now, already under the new name"

    def example(self, text):
        return forms.to_graph(text, "find_byte")

    def first(self, task):
        prog = forms.apply({}, self.base(task), task.id) if task.base else {}
        block = prog.setdefault(task.id, {"header": {}, "nodes": {}})
        block["header"] = {**self.fields(task), **{k: v for k, v in block["header"].items() if k not in ("in", "out", "need")}}
        return prog

    def start(self, task):
        return json.dumps({"header": self.fields(task)}, separators=(",", ":")) + "\n"

    def convert(self, task, d):
        prev = d.parent / str(int(d.name) - 1) / "graph.json" if d.name.isdigit() else None
        prog = json.loads(prev.read_text()) if prev and prev.exists() else self.first(task)
        old = json.dumps(prog)
        try:
            forms.apply(prog, (d / self.file).read_text(), task.id)
        except forms.Bad as e:
            (d / "graph.json").write_text(old)
            raise forms.Bad(f"{e}. None of the operations of this submission were applied.")
        (d / "graph.json").write_text(json.dumps(prog))
        try:
            return forms.graph_text(prog)
        except forms.Bad as e:
            raise forms.Bad(f"{e}. The operations are applied; send what is missing.")

    def helper(self, task, d, args):
        if args[0] != "stored":
            return super().helper(task, d, args)
        dump = lambda name, x: json.dumps(({} if name == task.id else {"block": name}) | x, separators=(",", ":"), ensure_ascii=False)
        prog = json.loads((d / "graph.json").read_text())
        return 0, "\n".join(dump(n, x) for n, b in prog.items() for x in [{"header": b["header"]}, *({"node": k} | v for k, v in b["nodes"].items())])

    def base(self, task):
        return forms.to_graph(LANGS["tenon"].base(task).replace(f"block {task.base}\n", f"block {task.id}\n"), task.id)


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


class ZeroProof(Zero):
    """Zero with its experimental prover: the agent also states the result and proves it (DECISIONS D46)."""

    file = "solution.zp"
    helpers = ("help",)
    helper_note = "`helper help TOPIC` prints Zero's own documents."
    DOCS = {**Zero.DOCS, "prove": "docs/experimental/prove.md", "prove-short": "skills/zerolang/references/prove.md"}
    SECONDS = 60  # for each question to the solvers; the most that Zero allows
    note = (
        "Write the solution as x86-64 machine code for Zero together with a proof that it is right; the short guide is above. "
        "Submit one file in the form shown there: `ensures`, `fold`, `inv` and `rank` lines, then `code:` and the hex lines. "
        "The `ensures` lines must state the whole task: every return value and every change to memory, so that a wrong routine cannot "
        "satisfy them. The solution is accepted when `zero --experimental=prove prove` says `PROVED`, and the examples pass. "
        "Arguments, return value and contract are given below."
    )

    def smt_only(self, task):
        """Zero's stable checker bounds regions of one length only. With two, memory safety is left to the solvers too."""
        lengths = {task.alias.get(p.count, (p.count, 1))[0] for p in task.params if p.elem and not isinstance(p.count, int)}
        return len(lengths) > 1

    def contract(self, task, code):
        c = super().contract(task, code)
        for p in c["abi"]["params"]:
            if f"{p['name']} <= 1" in task.needs:
                p["max"] = 1
        return c

    def requires(self, task):
        size = {p.name: f"{p.count * p.elem}_u64" if isinstance(p.count, int) else p.count if p.elem == 1 else f"({p.elem}_u64 * {p.count})" for p in task.params if p.elem}
        out = [f"{n} <= 4096_u64" for n in dict.fromkeys(p.count for p in task.params if p.elem and not isinstance(p.count, int))]
        out += [f"{p} <= {p} + {n}" for p, n in size.items()]
        ps = [p for p in task.params if p.elem]
        for i, a in enumerate(ps):
            for b in ps[i + 1 :]:
                if a.mut or b.mut:
                    out.append(f"({a.name} + {size[a.name]} <= {b.name}) || ({b.name} + {size[b.name]} <= {a.name})")
        return out

    def start(self, task):
        if not self.smt_only(task):
            return super().start(task)
        regs = "\n".join(f"{r if p.bits == 64 else LOW[r]} = {p.name}" + (f", points to {p.count} elements of {p.elem} bytes, {'read and write' if p.mut else 'read only'}" if p.elem else "") for p, r in zip(task.params, REGS))
        given = "\n".join("requires " + r for r in self.requires(task))
        return f"{regs}\nrax = return value `{task.ret}`\n\nThis task has two independent lengths, so the solvers check memory bounds (`--smt-only`). Given, do not repeat:\n\n{given}\n"

    def reference(self):
        return (HERE / "ZERO_PROOF.md").read_text()

    def parts(self, d):
        """The lines before `code:` as [(keyword, text)], and the hex text."""
        head, sep, code = re.split(r"^(code:)[ \t]*$", (d / self.file).read_text(), maxsplit=1, flags=re.M) if re.search(r"^code:[ \t]*$", (d / self.file).read_text(), re.M) else ("", "", "")
        items = []
        for line in head.splitlines():
            if not line.strip() or line.lstrip().startswith("#"):
                continue
            if line[0] in " \t" and items:
                items[-1][1] += " " + line.strip()
            else:
                word, _, rest = line.partition(" ")
                items.append([word, rest.strip()])
        return items, code

    def code(self, d):
        out = b""
        for line in self.parts(d)[1].splitlines():
            m = re.fullmatch(r"(?:(?:0x)?[0-9a-fA-F]+:)?((?:\s*[0-9a-fA-F]{2})*)\s*", re.split(r"[;#]", line)[0].strip())
            if not m:
                return None
            out += bytes.fromhex(m[1])
        return out or None

    def check(self, task, d):
        items, hexes = self.parts(d)
        code = self.code(d)
        if not code:
            return False, "no `code:` line with hex lines after it, or a hex line that cannot be read"
        exprs, folds, ensures, inv, rank = [], [], [], {}, {}

        def add(text):
            exprs.append(text)
            return len(exprs) - 1

        for word, rest in items:
            if word == "ensures":
                ensures.append(add(rest))
            elif word in ("inv", "rank") and (m := re.fullmatch(r"(?:0x)?([0-9a-fA-F]+):\s*(.+)", rest)):
                (inv if word == "inv" else rank).setdefault(int(m[1], 16), []).append(add(m[2]))
            elif word == "fold" and (m := re.fullmatch(r"(\w+)\((\w+), *(\w+)\): *(.+?); *(.+)", rest)):
                folds.append((m[1], m[2], m[3], add(m[4]), add(m[5])))
            else:
                return False, f"cannot read this line: `{word} {rest[:80]}`"
        if not ensures:
            return False, "there is no `ensures` line"
        if sorted(inv) != sorted(rank) or any(len(r) > 1 for r in rank.values()):
            return False, "every loop needs `inv` lines and one `rank` line with the same offset"
        smt = self.smt_only(task)
        given = [add(r) for r in self.requires(task)] if smt else []
        status, out = sh([NODE, HERE / "zero-exprs.ts", ZERO], d, stdin=json.dumps({"params": [p.name for p in task.params], "folds": [f[0] for f in folds], "exprs": exprs}))
        if status:
            raise RuntimeError(out)
        done = json.loads(out)
        for text, j in zip(exprs, done):
            if not j["ok"]:
                return False, json.dumps({"code": j["code"], "message": j["message"], "in": text[:200]})
        ast = [j["json"] for j in done]
        spec = {"schema": "zerolang-spec-v1", "requires": [ast[i] for i in given], "ensures": [ast[i] for i in ensures]}
        if folds:
            elem = {p.name: p.elem for p in task.params}
            spec["folds"] = [{"name": n, "elem": "u8" if elem.get(p) == 1 else "u64le", "ptr": p, "count": c, "init": ast[a], "step": ast[b]} for n, p, c, a, b in folds]
        hints = {
            "schema": "zerolang-proof-hints-v1",
            "target": "linux-x86_64",
            "invariants": [{"label": f"loop_{o:x}", "offset": hex(o), "expr": ast[e[0]] if len(e) == 1 else {"op": "and", "args": [ast[i] for i in e]}, "ranking": ast[rank[o][0]]} for o, e in sorted(inv.items())],
        }
        args = ["--contract", "contract.json"]
        if smt:
            args = ["--smt-only"]
            spec["params"] = [
                {"name": p.name, "kind": "ptr", "elem": "u8" if p.elem == 1 else "u64", "access": "readwrite" if p.mut else "read", **({"fixed_span": p.count * p.elem} if isinstance(p.count, int) else {"span_param": p.count})} if p.elem else {"name": p.name, "kind": "int", "sort": f"u{p.bits}"}
                for p in task.params
            ]
            spec["returns"] = [{"name": task.ret, "sort": "u64"}] if task.ret else []
            hints["reg_bindings"] = {p.name: r if p.bits == 64 else LOW[r] for p, r in zip(task.params, REGS)}
            hints["ret_bindings"] = {task.ret: "rax"} if task.ret else {}
        else:
            (d / "contract.json").write_text(json.dumps(self.contract(task, code)))
        (d / "code.hex").write_text(hexes)
        (d / "spec.json").write_text(json.dumps(spec))
        (d / "hints.json").write_text(json.dumps(hints))
        cmd = [NODE, ZERO / "src/cli.ts", "--experimental=prove", "prove", "--hex", "code.hex", "--spec", "spec.json", "--hints", "hints.json", *args, "--timeout-ms", self.SECONDS * 1000, "--no-cache"]
        status, out = sh(cmd, d, limit=600, path=f"{ROOT / 'tools'}:{os.environ.get('BITWUZLA_DIR', '')}:")
        (d / "receipt.json").write_text(out)
        try:
            j = json.loads(out)
        except ValueError:
            return False, out[:2000]
        return status == 0 and j.get("verdict") == "PROVED", json.dumps(self.short(j, task))

    def short(self, j, task):
        """Zero's receipt without digests, versions and what succeeded: an agent should not pay for those."""
        r = {k: j[k] for k in ("ok", "verdict", "code", "message", "offset", "verify_code") if j.get(k) is not None}
        bad = [{"name": v["name"], "status": v["status"]} for v in j.get("vcs") or [] if v["status"] != ("sat" if v["kind"] == "non_vacuity" else "unsat")]
        if bad:
            r["open"] = bad
        if c := j.get("counterexample"):
            r["counterexample"] = {a["name"]: a["value"] for a in c.get("assignments", []) if re.match(r"s[0l]", a["name"]) and len(a["value"]) < 40 and not a["name"].endswith("f") and int(a["value"].replace("#", "0"), 0)}
        return r

    def helper(self, task, d, args):
        return 0, self.help(*args[1:2]) if args[1:] else self.reference()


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


LANGS = {"tenon": Tenon(), "tenon-json": TenonJson(), "tenon-graph": TenonGraph(), "zero": Zero(), "zero-proof": ZeroProof(), "c": C(), "rust": Rust()}
for name, lang in LANGS.items():
    lang.name = name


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
        f"Given:\n\n```\n{L.start(task)}```\n" + (f"\n{L.base_title}:\n\n```\n{L.base(task)}```\n" if task.base else "")
    )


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
