"""Does Z3 answer a question in the same way after other questions as in a new process (D125)?

usage: afresh.py Z3 DIRECTORY...   with questions written by a build that `parts.py` changed

Takes up to 60 questions of each directory, each once in a process of its own and three times in one process for all,
in a new order each time. Compares the answers, the values of six variables and the number of solver steps."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import random
import re
import subprocess
import sys


def ask(z3, questions):
    text = ""
    for q in questions:
        names = re.findall(r"declare-const (n\d+) \(_ BitVec", q)[:6]
        text += q.replace("(check-sat)\n", "(get-info :rlimit)\n(check-sat)\n(get-info :rlimit)\n")
        text += "".join(f"(get-value ({n}))\n" for n in names) + '(echo "--")\n'
    out = subprocess.run([z3, "-in", "-smt2"], input=text.encode(), capture_output=True).stdout.decode()
    # Without an example, `get-value` names the line of the input, which differs.
    return [re.sub(r"line \d+ column \d+", "", a) for a in out.split("--\n")[:-1]]


def main(z3, *directories):
    random.seed(3)
    questions = []
    for d in map(Path, directories):
        # Those that took less than 0.3 s. The name ends in the verdict and the time.
        quick = [f for f in sorted(d.iterdir()) if int(re.search(r"-(\d+)\.smt2", f.name)[1]) < 300_000]
        false = [f for f in quick if "-false-" in f.name]
        picked = random.sample(quick, min(40, len(quick))) + random.sample(false, min(20, len(false)))
        questions += [f.read_text() for f in picked]
    with ThreadPoolExecutor(3) as pool:
        fresh = list(pool.map(lambda q: ask(z3, [q])[0], questions))
    print(len(questions), "questions,", sum("\nsat\n" in f for f in fresh), "with an example")
    for _ in range(3):
        order = random.sample(range(len(questions)), len(questions))
        print(sum(a != fresh[k] for k, a in zip(order, ask(z3, [questions[k] for k in order]))), "differ")


main(*sys.argv[1:])
