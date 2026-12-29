"""Two other ways to write a Tenon program, for the format experiment (DECISIONS D47). Both become text for the same
checker, and every line of the text remembers where it came from, so that answers can speak in the agent's own form.

JSON:  the whole program as a tree, loops nested.
graph: operations on a stored program, one JSON object per line. Nodes are named, edges are fields, order is computed.
"""
import json
import re

HEAD = ("in", "out", "clobber", "stack", "def", "live", "need", "seq", "give", "loose", "secret", "reveal", "wipe")
JUMPS = ("je", "jne", "jb", "jae", "jbe", "ja", "jl", "jge", "jle", "jg")


class Bad(Exception):
    """Something the agent has to fix; the text goes to the agent."""


def lines_of(v, what):
    v = v if isinstance(v, list) else [v]
    if not all(isinstance(x, (str, int)) and "\n" not in str(x) for x in v):
        raise Bad(f"{what} must be a string or a list of strings")
    return [str(x) for x in v]


def header(b, at):
    out = []
    for k in HEAD:
        if k in b:
            v = lines_of(b[k], f"`{k}` of {at}")
            v = [", ".join(v)] if k == "clobber" else v
            out += [(f"  {k} {x}", f"{at}, {k}" + (f"[{i}]" if len(v) > 1 else "")) for i, x in enumerate(v)]
    return out


def only(d, allowed, at):
    if extra := sorted(set(d) - set(allowed)):
        raise Bad(f"{at} has unknown fields: {', '.join(extra)}")


def as_text(blocks):
    """[(name, header pairs, body pairs)] -> (text, [where of line 1, ...])"""
    pairs = []
    for i, (name, h, body) in enumerate(blocks):
        pairs += [("", "")] * bool(i) + [(f"block {name}", name), *h, ("{", name), *body, ("}", name)]
    return "".join(t + "\n" for t, _ in pairs), [w for _, w in pairs]


# ---- JSON


def json_body(items, at, out):
    if not isinstance(items, list):
        raise Bad(f"{at} must be a list")
    for i, x in enumerate(items):
        here = f"{at}[{i}]"
        if isinstance(x, str) and "\n" not in x:
            out.append((x if x.startswith("@") else "  " + x, here))
        elif isinstance(x, dict) and {"loop", "inv", "dec", "body"} <= set(x):
            only(x, ("loop", "inv", "dec", "body"), here)
            out.append((f"loop @{str(x['loop']).lstrip('@')}", here))
            inv = lines_of(x["inv"], f"`inv` of {here}")
            out += [(f"  inv {v}", f"{here}.inv" + (f"[{j}]" if len(inv) > 1 else "")) for j, v in enumerate(inv)]
            out += [(f"  dec {v}", f"{here}.dec") for v in lines_of(x["dec"], f"`dec` of {here}")]
            json_body(x["body"], here + ".body", out)
        else:
            raise Bad(f"{here} must be an instruction, a label, or an object with loop, inv, dec and body")
    return out


def json_text(source):
    try:
        prog = json.loads(source)
    except ValueError as e:
        raise Bad(f"not JSON: {e}")
    blocks = []
    for b in prog if isinstance(prog, list) else [prog]:
        if not isinstance(b, dict) or not isinstance(b.get("block"), str):
            raise Bad("every block is an object with a `block` name")
        only(b, ("block", *HEAD, "body"), b["block"])
        blocks.append((b["block"], header(b, b["block"]), json_body(b.get("body"), b["block"] + " body", [])))
    return as_text(blocks)


# ---- graph


def apply(prog, source, main):
    """Apply operations to a stored program {block: {"header": {}, "nodes": {}}}."""
    for i, line in enumerate(source.splitlines(), 1):
        if not line.strip():
            continue
        try:
            op = json.loads(line)
        except ValueError as e:
            raise Bad(f"operation on line {i} is not JSON: {e}")
        if not isinstance(op, dict):
            raise Bad(f"operation on line {i} must be an object")
        name = op.pop("block", main)
        b = prog.setdefault(name, {"header": {}, "nodes": {}})
        if "header" in op:
            only(op, ("header",), f"the operation on line {i}")
            if not isinstance(op["header"], dict):
                raise Bad(f"`header` on line {i} must be an object")
            only(op["header"], HEAD, f"the header on line {i}")
            b["header"].update(op["header"])
        elif "drop" in op:
            if b["nodes"].pop(op["drop"], None) is None:
                raise Bad(f"line {i}: there is no node `{op['drop']}` in `{name}`")
        elif isinstance(op.get("node"), str):
            only(op, ("node", "inv", "dec", "code", "to", *JUMPS), f"the node on line {i}")
            b["nodes"][op.pop("node")] = op
        else:
            raise Bad(f"operation on line {i} needs `header`, `node` or `drop`")
    return prog


def layout(name, nodes):
    """An order in which only loops are reached from below, and each loop stays in one piece."""
    if "start" not in nodes:
        raise Bad(f"`{name}` needs a node `start`, where it begins")
    edges = {}
    for n, d in nodes.items():
        cond = [d[j] for j in JUMPS if j in d]
        if len(cond) > 1:
            raise Bad(f"node `{n}` has more than one conditional jump; use one node for each")
        code = lines_of(d.get("code", []), f"`code` of node `{n}`")
        for x in code:
            if re.match(r"\s*(j[a-z]+|loop)\b|\s*@", x):
                raise Bad(f"node `{n}`: `{x}` belongs in a field of the node, not in `code`")
        ends = bool(code) and code[-1].strip() == "ret"
        if ends == ("to" in d) or ends and cond:
            raise Bad(f"node `{n}` must either end with `ret` or have `to`" + (", not both" if ends else ""))
        if ("inv" in d) != ("dec" in d):
            raise Bad(f"node `{n}`: a loop head needs both `inv` and `dec`")
        edges[n] = cond + ([d["to"]] if "to" in d else [])
        for t in edges[n]:
            if t not in nodes:
                raise Bad(f"node `{n}` goes to `{t}`, which does not exist")
    back, seen, active = [], set(), []

    def walk(n):
        seen.add(n)
        active.append(n)
        for t in edges[n]:
            if t in active:
                back.append((n, t))
            elif t not in seen:
                walk(t)
        active.pop()

    walk("start")
    if lost := sorted(set(nodes) - seen):
        raise Bad(f"nodes of `{name}` that nothing leads to: {', '.join(lost)}")
    loops = {}
    for n, head in back:
        if "inv" not in nodes[head]:
            raise Bad(f"node `{n}` goes back to `{head}`, which is no loop head: give it `inv` and `dec`")
        body, todo = loops.setdefault(head, {head}), [n]
        while todo:
            x = todo.pop()
            if x not in body:
                body.add(x)
                todo += [p for p in nodes if x in edges[p]]
    for n in nodes:
        if "inv" in nodes[n] and n not in loops:
            raise Bad(f"node `{n}` has `inv`, but nothing goes back to it")
    order, done = [], set()

    def place(n):
        done.add(n)
        # what is placed first ends up last: ways out of a loop, then jump targets, then `to`
        for t in sorted(edges[n], key=lambda t: -sum(n in b and t not in b for b in loops.values())):
            if t not in done:
                place(t)
        order.append(n)

    place("start")
    return order[::-1]


def graph_text(prog):
    blocks = []
    for name, b in prog.items():
        nodes = b["nodes"]
        order = layout(name, nodes)
        after = dict(zip(order, order[1:]))
        body, jumps = [], []
        for n in order:  # a `to` the next place satisfies needs no jump
            d = nodes[n]
            jumps += [d[j] for j in JUMPS if j in d] + ([d["to"]] if "to" in d and after.get(n) != d["to"] else [])
        for n in order:
            d, at = nodes[n], f"node {n}" if len(prog) == 1 else f"{name} node {n}"
            if "inv" in d:
                inv = lines_of(d["inv"], f"`inv` of {at}")
                body.append((f"loop @{n}", at))
                body += [(f"  inv {v}", f"{at}, inv" + (f"[{i}]" if len(inv) > 1 else "")) for i, v in enumerate(inv)]
                body += [(f"  dec {v}", f"{at}, dec") for v in lines_of(d["dec"], f"`dec` of {at}")]
            elif n in jumps:
                body.append((f"@{n}:", at))
            body += [(f"  {x}", f"{at}, code[{i}]") for i, x in enumerate(lines_of(d.get("code", []), at))]
            body += [(f"  {j} @{d[j]}", f"{at}, {j}") for j in JUMPS if j in d]
            if "to" in d and after.get(n) != d["to"]:
                body.append((f"  jmp @{d['to']}", f"{at}, to"))
        blocks.append((name, header(b["header"], "header" if len(prog) == 1 else f"{name} header"), body))
    return as_text(blocks)


# ---- answers, and the other direction for given code


def placed(x, where):
    """Replace line numbers in a tool's answer by places in the agent's own form."""
    if isinstance(x, list):
        return [placed(v, where) for v in x]
    if isinstance(x, dict):
        return {("at_" if k == "line" and "at" in x else "at") if k == "line" else k: where[v - 1] if k == "line" and isinstance(v, int) and 0 < v <= len(where) else placed(v, where) for k, v in x.items()}
    if isinstance(x, str):
        return re.sub(r"\bline (\d+)\b", lambda m: where[int(m[1]) - 1] if 0 < int(m[1]) <= len(where) else m[0], x)
    return x


def parse_text(text):
    """Canonical text -> [(name, {field: [..]}, [body lines])]"""
    out = []
    for part in text.strip().split("\n\n"):
        name, h, body = part.split("\n", 1)[0].split()[1], {}, part.split("\n{\n")[1].rsplit("\n}", 1)[0].split("\n")
        for line in part.split("\n{\n")[0].split("\n")[1:]:
            k, v = line.split(None, 1)
            h.setdefault(k, []).append(v)
        for k in ("clobber", "stack"):
            h[k] = h[k][0] if k == "clobber" else int(h[k][0])
        out.append((name, h, [x.strip() for x in body]))
    return out


def one(v):
    return v[0] if len(v) == 1 else v


def to_json(text):
    dump = lambda v: json.dumps(v, ensure_ascii=False)

    def body(lines, i, pad, stop):
        out = []
        while i < stop:
            if lines[i].startswith("loop "):
                name = lines[i][6:]
                end = max(k for k in range(i, stop) if re.fullmatch(rf"j[a-z]+ @{name}", lines[k])) + 1
                k, inv, dec = i + 1, [], None
                while lines[k].startswith(("inv ", "dec ")):
                    inv += [lines[k][4:]] if lines[k].startswith("inv") else []
                    dec = lines[k][4:] if lines[k].startswith("dec") else dec
                    k += 1
                out.append(f'{pad}{{"loop":{dump(name)},"inv":{dump(one(inv))},"dec":{dump(dec)},"body":[\n' + body(lines, k, pad + " ", end) + "]}")
                i = end
            else:
                out.append(pad + dump(lines[i]))
                i += 1
        return ",\n".join(out)

    blocks = []
    for name, h, lines in parse_text(text):
        fields = "".join(f' {dump(k)}:{dump(one(h[k]) if isinstance(h[k], list) else h[k])},\n' for k in HEAD if k in h)
        blocks.append(f'{{"block":{dump(name)},\n{fields} "body":[\n' + body(lines, 0, "  ", len(lines)) + "]}")
    return (blocks[0] if len(blocks) == 1 else "[" + ",\n".join(blocks) + "]") + "\n"


def to_graph(text, main):
    out = []
    dump = lambda v: json.dumps(v, ensure_ascii=False, separators=(",", ":"))
    for name, h, lines in parse_text(text):
        tag = {} if name == main else {"block": name}
        out.append(dump(tag | {"header": {k: one(v) if isinstance(v, list) else v for k, v in h.items()}}))
        nodes, cur, fresh = {}, "start", 0
        nodes[cur] = {"code": []}

        def ended(d):
            return "to" in d or d["code"][-1:] == ["ret"]

        for x in lines:
            d = nodes[cur]
            if m := re.fullmatch(r"@(\w+):|loop @(\w+)", x):
                new = m[1] or m[2]
                if not d["code"] and not ended(d) and not any(j in d for j in JUMPS) and "inv" not in d and cur != "start":
                    for e in nodes.values():
                        for k in ("to", *JUMPS):
                            if e.get(k) == cur:
                                e[k] = new
                    del nodes[cur]
                elif not ended(d):
                    d["to"] = new
                cur = new
                nodes[cur] = ({"inv": [], "dec": None} if m[2] else {}) | {"code": []}
            elif x.startswith("inv "):
                d["inv"].append(x[4:])
            elif x.startswith("dec "):
                d["dec"] = x[4:]
            elif m := re.fullmatch(r"(j[a-z]+) @(\w+)", x):
                if m[1] == "jmp":
                    d["to"] = m[2]
                else:
                    if any(j in d for j in JUMPS):
                        raise AssertionError(x)
                    d[m[1]] = m[2]
                    fresh += 1
                    d["to"] = cur = f"n{fresh}"
                    nodes[cur] = {"code": []}
            else:
                d["code"].append(x)
        for n, d in nodes.items():
            if "inv" in d:
                d["inv"] = one(d["inv"])
            if not d["code"]:
                del d["code"]
            out.append(dump(tag | {"node": n} | d))
    return "\n".join(out) + "\n"
