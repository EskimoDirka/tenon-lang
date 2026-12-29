"""Does every planted bug in `evidence/*/sabotage.py` still match exactly one place in the code?

A planted bug that matches nothing tests nothing. This only looks for the text; running
the bugs takes minutes and is done by each `sabotage.py` itself."""
import runpy
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def main():
    bad = total = 0
    scripts = sorted(ROOT.glob("evidence/*/sabotage.py"))
    for script in scripts:
        bugs = runpy.run_path(str(script))["BUGS"]
        for file, old, new, *_, why in bugs:
            total += 1
            n = (ROOT / file).read_text().count(old)
            if n != 1 or old == new:
                bad += 1
                print(f"{script.relative_to(ROOT)}: \"{why}\" matches {n} places in {file}: {old!r}")
    print(f"{total} planted bugs in {len(scripts)} files, {bad} do not fit")
    # Fewer than there were when this was written means that a file is no longer read.
    sys.exit(bad > 0 or len(scripts) < 7 or total < 100)


main()
