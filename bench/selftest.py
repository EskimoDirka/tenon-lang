#!/usr/bin/env python3
"""Check the harness without any agent, so without spending tokens.

usage: selftest.py [LANG...]

1. Every reference solution is accepted and passes the hidden cases.
2. Known wrong versions are refused, or accepted and then caught by the hidden cases.
3. The hidden cases catch small random changes to right machine code.
"""
import random
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import forms
from langs import LANGS
from native import run_cases
from score import CASES, SEED, hidden
from tasks import TASKS

SOL = Path(__file__).resolve().parent / "solutions"

# (language, task, right text, wrong text, what stops it: tool, examples or hidden)
WRONG = [
    ("tenon", "insert_byte", "  ja @next\n", "  jae @next\n", "tool"),
    ("tenon", "insert_byte", "  give ok => buf[pos] == v\n", "", "tool"),
    ("tenon", "insert_byte", "  def ok = len < cap", "  need cap > 0\n  def ok = len < cap", "tool"),
    ("tenon", "two_fields", "  sub r11, 2\n", "  sub r11, 1\n", "tool"),
    ("tenon", "add192", "adc rcx, qword [rdx + 8]", "add rcx, qword [rdx + 8]", "tool"),
    ("zero", "insert_byte", "77 20 ", "73 20 ", "hidden"),
    ("zero", "insert_byte", "73 25 ", "72 25 ", "tool"),
    ("c", "insert_byte", "len >= cap", "len > cap", "tool"),
    ("c", "add192", "return ", "return 2 + ", "examples"),
    ("c", "insert_byte", "pos > len", "pos > cap", "hidden"),
    ("c", "two_fields", "x + y + 2 != n", "x + y + 2 > n", "hidden"),
    ("c", "two_fields", "n < 2 || ", "", "hidden"),
    ("c", "add192", "(s < a[i]) | (t < s)", "s < a[i]", "hidden"),
    ("tenon", "delete_range", "  mov byte [rdi + rcx], 0\n", "  mov byte [rdi + rcx], 1\n", "tool"),
    ("tenon", "insert_sorted", "  jbe @put\n", "  jb @put\n", "tool"),
    ("tenon", "copy_line", "  cmp r8, 9\n", "  cmp r8, 10\n", "tool"),
    ("tenon", "three_fields", "  lea rsi, [r9 + 3]\n", "  lea rsi, [r9 + 2]\n", "tool"),
    ("tenon", "split_time", "  give out[2] == secs % 60\n", "", "tool"),
    ("tenon", "any_byte", "  give r == 1 => exists i in 0..n: buf[i] == v\n", "", "tool"),
    ("tenon", "mul128", "  adc r11, 0\n", "", "tool"),
    ("tenon", "join", "  mov rdx, r8\n  mov rcx, r9\n  call put\n", "", "tool"),
    ("tenon", "two_pieces", "  mov r10, rax\n  call arena_alloc\n  test rax, rax\n  je @no\n", "  mov r10, rax\n  call arena_alloc\n", "tool"),
    ("tenon", "new_cell", "  lea rax, [rsi + rcx*8]\n", "  mov rax, rsi\n", "tool"),
    ("tenon", "use_block", "  live heap[i]: i >> 3 < n && link[i >> 3] == MAX\n", "", "tool"),
    ("tenon", "all_same_16", "  xor eax, 65535\n  jne @no\n  mov eax, 1\n", "  xor eax, 32767\n  jne @no\n  mov eax, 1\n", "tool"),
    ("tenon", "find_either_32", "  vpor ymm2, ymm2, ymm3\n", "  vpand ymm2, ymm2, ymm3\n", "tool"),
    ("tenon", "swap_32", "  vzeroupper\n", "", "tool"),
    ("tenon", "mix_list", "  rol eax, 7\n", "  rol eax, 8\n", "tool"),
    ("tenon", "hex_end", "  cmp ecx, 6\n", "  cmp ecx, 7\n", "tool"),
    ("tenon", "days_left", "  call is_leap\n", "  mov eax, 1\n", "tool"),
    ("tenon", "sha_rounds", "  movdqu xmmword [rdi], xmm2\n  movdqu xmmword [rdi + 16], xmm1\n", "  movdqu xmmword [rdi], xmm1\n  movdqu xmmword [rdi + 16], xmm2\n", "tool"),
    ("tenon", "sha_words", "  palignr xmm7, xmm5, 4\n", "  palignr xmm7, xmm5, 8\n", "tool"),
    ("tenon", "big_endian", "  mov rcx, 0xc0d0e0f08090a0b\n", "  mov rcx, 0xc0d0e0f0b0a0908\n", "tool"),
    ("tenon", "list_take", "  ghost rank[rdx] = 0\n", "", "tool"),
    ("tenon", "list_put", "  ghost rank[r8] = rank[rcx]\n", "  ghost rank[r8] = rank[rcx] + 1\n", "tool"),
    ("tenon", "list_cut", "  mov r9, qword [rdi + rax*8]\n", "  mov r9, rax\n", "tool"),
    ("zero", "insert_sorted", "76 09 ", "72 09 ", "examples"),
    ("zero-proof", "take_slot", "c6 04 07 01", "c6 04 07 02", "tool"),
    ("zero-proof", "take_slot", "rank 07: n - reg(rax:u64)", "rank 07: n", "tool"),
    ("c", "delete_range", "k > len - pos", "pos + k > len", "hidden"),
    ("c", "insert_sorted", "a[i - 1] > v", "a[i - 1] >= v", "examples"),
    ("c", "copy_line", ": 0;", ": dst[i];", "examples"),
    ("c", "three_fields", "if (at != n)", "if (at > n)", "hidden"),
    ("c", "parse_u16", "v <= 65535", "v <= 65536", "hidden"),
    ("c", "parse_u16", "> 57", "> 58", "hidden"),
    ("c", "utf8_decode", "c < least || ", "", "hidden"),
    ("c", "utf8_decode", " || (c >= 0xD800 && c <= 0xDFFF)", "", "hidden"),
    ("c", "utf8_decode", "    if (n < size)\n        return UINT64_MAX;\n", "", "hidden"),
    ("c", "cond_swap", "i < n", "i + 1 < n", "examples"),
    ("c", "reduce_once", "a[0] >= m[0]", "a[0] > m[0]", "hidden"),
    ("c", "reduce_once", " - (a[0] < m[0])", "", "examples"),
    ("c", "take_slot", "used[i] == 0", "(used[i] & 1) == 0", "hidden"),
    ("c", "ring_read", "at + 1 == cap", "at == cap", "tool"),
    ("c", "ring_read", "q[1] > cap", "q[1] >= cap", "hidden"),
    ("c", "ring_read", "q[1] -= t", "q[1] = 0", "hidden"),
    ("c", "split_rgb", "3 * i + 2", "3 * i + 1", "examples"),
    ("c", "find_header_end", "i + 1;", "i;", "examples"),
    ("c", "find_header_end", "buf[i - 1] == 13 && ", "", "hidden"),
    ("rust", "delete_range", "|| k > len - pos", "|| pos + k > len", "hidden"),
    ("rust", "insert_byte", "|| pos > len", "", "hidden"),
    ("rust", "add192", "c >>= 64", "c = 0", "examples"),
    ("rust", "two_fields", "pub fn", "pub unsafe fn", "tool"),
]


# Tenon's other forms have no solutions of their own: the text ones are converted
FORMS = {"tenon-json": lambda t, name: forms.to_json(t), "tenon-graph": forms.to_graph}
WRONG += [
    ("tenon-json", "two_fields", '"sub r11, 2"', '"sub r11, 1"', "tool"),
    ("tenon-json", "insert_byte", '"dec":', '"decs":', "tool"),
    ("tenon-json", "insert_byte", "]}", "]", "tool"),
    ("tenon-graph", "two_fields", '"sub r11, 2"', '"sub r11, 1"', "tool"),
    ("tenon-graph", "insert_byte", '{"node":"start"', '{"node":"begin"', "tool"),
    ("tenon-graph", "insert_byte", '"to":"', '"to":"no', "tool"),
    ("tenon-graph", "insert_byte", '"dec":', '"decs":', "tool"),
]


def source(lang, name):
    text = next((SOL / ("tenon" if lang in FORMS else lang)).glob(name + ".*")).read_text()
    given = LANGS["tenon"]
    for block in given.sets(TASKS[name]) + given.library(TASKS[name]):  # a submission is without these
        assert block in text
        text = text.replace(block, "").strip("\n") + "\n"
    return FORMS[lang](text, name) if lang in FORMS else text


def judge(lang, task, text):
    with tempfile.TemporaryDirectory() as t:
        d = Path(t)
        (d / LANGS[lang].file).write_text(text)
        r = LANGS[lang].judge(task, d)
        ok = bool(r["tool_ok"] and r["examples_ok"])
        return ok, r, hidden(lang, task, d) if r["tool_ok"] else "not run"


def right(lang, name):
    ok, r, bad = judge(lang, TASKS[name], source(lang, name))
    return ok and bad is None, f"right    {lang:6} {name}", (r, bad)


def wrong(case):
    lang, name, old, new, stopped = case
    text = source(lang, name)
    if old not in text:
        return False, f"wrong    {lang:6} {name}: `{old}` is not in the solution", None
    ok, r, bad = judge(lang, TASKS[name], text.replace(old, new, 1))
    by = "tool" if not r["tool_ok"] else "examples" if not ok else "hidden" if bad else "nothing"
    return by == stopped, f"wrong    {lang:6} {name}: {old.strip()!r} -> {new.strip()!r}: stopped by {by}", (r, bad)


def mutants(path, count=60):
    """Change one bit of the code and see whether the hidden cases notice."""
    task = TASKS[path.stem]
    with tempfile.TemporaryDirectory() as t:
        (Path(t) / LANGS["tenon"].file).write_text(path.read_text())
        _, code = LANGS["tenon"].build(task, Path(t))
    rng = random.Random(task.id)
    cases = task.cases(SEED, CASES)
    missed = []
    for _ in range(count):
        b = bytearray(code)
        i = rng.randrange(8 * len(b))
        b[i // 8] ^= 1 << i % 8
        if run_cases(task, ("bytes", bytes(b)), cases) is None:
            missed.append(i)
    return missed


def main():
    langs = sys.argv[1:] or list(LANGS)
    bad = 0
    with ThreadPoolExecutor(3) as pool:
        jobs = [pool.submit(right, lang, p.stem) for lang in langs for p in sorted((SOL / ("tenon" if lang in FORMS else lang)).iterdir())]
        jobs += [pool.submit(wrong, c) for c in WRONG if c[0] in langs]
        for j in jobs:
            ok, name, detail = j.result()
            print("ok  " if ok else "FAIL", name)
            if not ok:
                bad += 1
                print("    ", str(detail)[:1500])
        if "tenon" in langs:
            for path, m in zip(sorted((SOL / "tenon").iterdir()), pool.map(mutants, sorted((SOL / "tenon").iterdir()))):
                print(f"     one-bit changes to {path.stem}: {60 - len(m)} of 60 noticed; not noticed at bits {m}")
    print(f"{bad} failures")
    sys.exit(bad > 0)


if __name__ == "__main__":
    main()
