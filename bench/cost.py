#!/usr/bin/env python3
"""Where the tokens of scored runs went, and why submissions were refused.

usage: cost.py SCORES.jsonl

Reading the reference was measured with the references of the first two pilots, so the split is
wrong for later ones: agents that only read the pages (READ), minus
agents that only ran `echo` (BASE). The other parts are estimated from the length of
the text at CHARS characters for a token, the ratio measured on Tenon's reference.
"Rest" is what remains: thinking, and the session's text around each call.
"""
import json
import math
import re
import statistics
import sys
from collections import Counter, defaultdict

BASE = {"claude-opus-5-6": 36591, "claude-haiku-5-5": 37824}
READ = {("claude-opus-5-6", "tenon"): 48049, ("claude-opus-5-6", "zero"): 56848, ("claude-haiku-5-5", "tenon"): 49287, ("claude-haiku-5-5", "zero"): 57995}
CHARS = 2.35
T95 = [12.71, 4.30, 3.18, 2.78, 2.57, 2.45, 2.36, 2.31, 2.26, 2.23, 2.20, 2.18, 2.16, 2.14, 2.13]  # for 2 to 16 tasks


def split(lang, source):
    """Characters of contract, proof and code."""
    if lang != "tenon":
        return {"code": len(source)}
    out = Counter()
    for line in source.splitlines(keepends=True):
        word = line.split()[0] if line.split() else ""
        kind = "proof" if word in ("inv", "dec") else "contract" if re.match(r"  (in|out|clobber|stack|def|need|give|loose) |block ", line) else "code"
        out[kind] += len(line)
    return out


def reasons(lang, t):
    if t["tool_ok"] and t["examples_ok"]:
        return []
    if t["tool_ok"]:
        return ["wrong example"]
    line = t["output"].split("\n")[0]
    if not line.startswith("{"):
        return ["harness: " + line[:60]]
    j = json.loads(line)
    if lang == "zero":
        return [j.get("code", "?")]
    return sorted({e["code"] for e in j.get("errors", []) + [e for b in j["blocks"] for e in b.get("errors", [])]})


def main():
    rows = [json.loads(x) for x in open(sys.argv[1])]
    groups, why, only = defaultdict(list), defaultdict(Counter), defaultdict(Counter)
    for r in rows:
        model, lang = r["model"], r["lang"]
        part = Counter(read=READ[model, lang] - BASE[model] if (model, lang) in READ else 0)
        for i, t in enumerate(r["tries"]):
            for k, n in split(lang, t["source"]).items():
                part[k if i == 0 else "again"] += n / CHARS
            part["answers"] += len(t["output"]) / CHARS
            if codes := reasons(lang, t):
                why[lang].update(codes)
                only[lang][" + ".join(codes)] += 1
        total = r["tokens_all"] - BASE[model]
        part["rest"] = total - sum(part.values())
        part["total"] = total
        groups[model, lang].append(part)
    names = ["read", "contract", "proof", "code", "again", "answers", "rest", "total"]
    print("Mean tokens a task added, per run")
    print(f"{'model':18} {'lang':6} runs " + " ".join(f"{n:>8}" for n in names))
    for (model, lang), ps in sorted(groups.items()):
        print(f"{model:18} {lang:6} {len(ps):4} " + " ".join(f"{statistics.mean(p[n] for p in ps):8.0f}" for n in names))
    print("\nTenon's tokens divided by Zero's, per task. The range is 95 % over tasks (t), so it is wide with few tasks")
    for model in BASE:
        for what, skip in (("all", 0), ("without reading", 1)):
            cell = defaultdict(list)
            for r in rows:
                if (model, r["lang"]) in READ and r["model"] == model:
                    cell[r["task"], r["lang"]].append(r["tokens_all"] - (READ[model, r["lang"]] if skip else BASE[model]))
            tasks = sorted({t for t, _ in cell if cell.get((t, "tenon")) and cell.get((t, "zero"))})
            logs = [math.log(statistics.mean(cell[t, "tenon"]) / statistics.mean(cell[t, "zero"])) for t in tasks]
            if len(logs) < 2:
                continue
            mid, half = statistics.mean(logs), T95[min(len(logs), 16) - 2] * statistics.stdev(logs) / len(logs) ** 0.5
            print(f"{model:18} {what:16} {math.exp(mid):.2f} ({math.exp(mid - half):.2f} to {math.exp(mid + half):.2f})  " + " ".join(f"{t}={math.exp(x):.2f}" for t, x in zip(tasks, logs)))
    print("\nRefused submissions, by the set of codes in the answer")
    for lang, c in sorted(only.items()):
        for codes, n in c.most_common():
            print(f"{lang:6} {n:3} {codes}")


if __name__ == "__main__":
    main()
