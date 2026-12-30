"""How much of the solver's time goes to reading, and how much of what it reads repeats (D124)?

usage: reading.py Z3 DIRECTORY...

Each directory holds the questions of one check, written by a build that `parts.py` changed. The questions of each
part of the check go to one solver again: with and without `(check-sat)`, and with every term that is used once
written where it is used."""
from collections import Counter, defaultdict
from pathlib import Path
import re
import resource
import subprocess
import sys

NAME = re.compile(r"\bn\d+\b")
DEFINED = re.compile(r"(\(define-fun (n\d+) \(\) (?:Bool|\(_ BitVec \d+\)|\(Array .*?\)\)) )(.*)\)$")


def solve(z3, questions):
    before = resource.getrusage(resource.RUSAGE_CHILDREN)
    out = subprocess.run([z3, "-in", "-smt2"], input="".join(questions).encode(), capture_output=True).stdout
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    return after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime, out


def terms(question):
    """Each line with names replaced by what they stand for, so that the numbering does not count."""
    known, out = {}, []
    for line in question.splitlines():
        m = re.match(r"\((?:define-fun|declare-const|declare-fun) (\w+) (.*)", line)
        body = NAME.sub(lambda k: known.get(k[0], k[0]), m[2] if m else line)
        term = f"#{hash(body)}" if m and "declare" not in line else f"V{m[1] if m else body}"
        if m:
            known[m[1]] = term
        out.append((term, len(line) + 1))
    return out


def short(question):
    lines = question.splitlines()
    uses = Counter(n for line in lines for n in NAME.findall(line.split(" () ")[-1] if "define-fun" in line else line))
    put, out = {}, []
    for line in lines:
        m = DEFINED.match(line)
        body = NAME.sub(lambda k: put.get(k[0], k[0]), m[3] if m else line)
        if m and uses[m[2]] == 1:
            put[m[2]] = body
        else:
            out.append(m[1] + body + ")" if m else body)
    return "\n".join(out) + "\n"


def main(z3, *directories):
    print("check, questions, MB | CPU s to answer, to read | repeated from the question before | short text: MB, answer, read")
    for d in map(Path, directories):
        parts = defaultdict(list)
        for f in sorted(d.iterdir()):
            parts[f.name.split("-")[1]].append(f.read_text())
        total = again = 0
        for questions in parts.values():
            before = set()
            for q in questions:
                now = terms(q)
                total += sum(n for _, n in now)
                again += sum(n for t, n in now if t in before)
                before = {t for t, _ in now}
        row = []
        for form in (str, short):
            sent = [[form(q) for q in p] for p in parts.values()]
            answer = sum(solve(z3, p)[0] for p in sent)
            read = sum(solve(z3, [q.replace("(check-sat)\n", "") for q in p])[0] for p in sent)
            row.append((sum(len(q) for p in sent for q in p) / 1e6, answer, read))
        (a, b, c), (x, y, z) = row
        print(f"{d.name}, {sum(map(len, parts.values()))}, {a:.1f} | {b:.1f}, {c:.1f} | {again / total:.0%} | {x:.1f}, {y:.1f}, {z:.1f}", flush=True)


main(*sys.argv[1:])
