"""The benchmark tasks: text, interface, reference model and inputs.

`model` is the only definition of a right answer. It is written from the task
text, not from any solution. Hidden cases never reach an agent.
"""
import random
from dataclasses import dataclass, field
from typing import Callable

MAX = 2**64 - 1


@dataclass
class P:
    """One parameter. `elem` is 0 for a number, else the element size in bytes."""

    name: str
    bits: int = 64
    elem: int = 0
    count: object = None  # name of a length parameter, or a number
    mut: bool = False

    def size(self, case):
        n = self.count if isinstance(self.count, int) else case[self.count]
        return n * self.elem


def num(name, bits=64):
    return P(name, bits)


def region(name, count, elem=1, mut=False):
    return P(name, 64, elem, count, mut)


@dataclass
class Task:
    id: str
    group: str
    text: str
    params: list
    ret: str | None
    model: Callable  # case -> (return value or None, {mutable region: bytes after})
    gen: Callable  # Random -> case
    edges: list
    examples: list
    needs: list = field(default_factory=list)  # guarantees by the caller, as Tenon `need` lines
    alias: dict = field(default_factory=dict)  # {length: (other length, factor)}, the same guarantees for Zero
    base: str | None = None  # the task whose solution the agent gets as the code to change

    def cases(self, seed, count):
        rng = random.Random(f"{self.id}/{seed}")
        return list(self.edges) + [self.gen(rng) for _ in range(count)]


def words(*xs):
    return b"".join(x.to_bytes(8, "little") for x in xs)


def unwords(b):
    return [int.from_bytes(b[i : i + 8], "little") for i in range(0, len(b), 8)]


def length(r):
    """Mostly short, sometimes long."""
    return r.choice([r.randrange(4), r.randrange(20), r.randrange(20), r.randrange(300)])


TASKS = {}


def task(**k):
    TASKS[k["id"]] = Task(**k)


# ---- memory

task(
    id="reverse",
    group="memory",
    text="Reverse the n bytes of buf in place: the first byte becomes the last, and so on. n may be 0.",
    params=[region("buf", "n", mut=True), num("n")],
    ret=None,
    model=lambda c: (None, {"buf": c["buf"][::-1]}),
    gen=lambda r: (lambda n: {"buf": r.randbytes(n), "n": n})(length(r)),
    edges=[{"buf": bytes(range(n)), "n": n} for n in (0, 1, 2, 3, 4, 5, 8, 9)],
    examples=[{"buf": b"abcde", "n": 5}, {"buf": b"", "n": 0}],
)


def insert_byte(c):
    b, n, p = c["buf"], c["len"], c["pos"]
    if n >= c["cap"] or p > n:
        return MAX, {"buf": b}
    return n + 1, {"buf": b[:p] + bytes([c["v"]]) + b[p:n] + b[n + 1 :]}


def gen_insert(r):
    cap = length(r)
    n = r.choice([cap, max(cap - 1, 0), r.randrange(cap + 1), r.randrange(cap + 1), cap + 1])
    p = r.choice([0, n, n + 1, r.randrange(n + 1), r.randrange(n + 1), r.getrandbits(64)])
    return {"buf": r.randbytes(cap), "cap": cap, "len": n, "pos": p, "v": r.randrange(256)}


task(
    id="insert_byte",
    group="memory",
    text="buf has room for cap bytes, and its first len bytes are in use. Insert the byte v at index pos: the used "
    "bytes from pos onwards move up by one place. Bytes of buf after the new end stay as they were. Return the new "
    "length, len + 1. If there is no room (len >= cap) or pos > len, change nothing and return 0xffffffffffffffff. "
    "len and pos can be any 64-bit numbers.",
    params=[region("buf", "cap", mut=True), num("cap"), num("len"), num("pos"), num("v", 8)],
    ret="r",
    model=insert_byte,
    gen=gen_insert,
    edges=[
        {"buf": b"", "cap": 0, "len": 0, "pos": 0, "v": 1},
        {"buf": b"\x09", "cap": 1, "len": 0, "pos": 0, "v": 1},
        {"buf": b"\x09", "cap": 1, "len": 1, "pos": 0, "v": 1},
        {"buf": b"abc", "cap": 3, "len": MAX, "pos": 0, "v": 1},
        {"buf": b"abc", "cap": 3, "len": MAX, "pos": MAX, "v": 1},
        {"buf": b"abc", "cap": 3, "len": 1, "pos": MAX, "v": 1},
        {"buf": b"abc", "cap": 3, "len": 2, "pos": 2, "v": 7},
        {"buf": b"abc", "cap": 3, "len": 2, "pos": 0, "v": 7},
        {"buf": b"abc", "cap": 3, "len": 2, "pos": 2**32 + 1, "v": 7},
        {"buf": b"abc", "cap": 3, "len": 2**32 + 1, "pos": 0, "v": 7},
    ],
    examples=[
        {"buf": b"abcd__", "cap": 6, "len": 4, "pos": 1, "v": 88},
        {"buf": b"abcd", "cap": 4, "len": 4, "pos": 1, "v": 88},
    ],
)


def queue_push(c):
    start, count = unwords(c["q"])
    if start >= c["cap"] or count >= c["cap"]:
        return 0, {"buf": c["buf"], "q": c["q"]}
    b = bytearray(c["buf"])
    b[(start + count) % c["cap"]] = c["v"]
    return 1, {"buf": bytes(b), "q": words(start, count + 1)}


def gen_queue(r):
    cap = length(r)
    pick = lambda: r.choice([0, cap, max(cap - 1, 0), r.randrange(cap + 1), r.randrange(cap + 1), r.getrandbits(64)])
    return {"buf": r.randbytes(cap), "q": words(pick(), pick()), "cap": cap, "v": r.randrange(256)}


task(
    id="queue_push",
    group="memory",
    text="buf is a circular byte queue with room for cap bytes. q[0] is the index in buf of the oldest byte and q[1] is "
    "how many bytes are queued. They come from outside and may hold anything. If q[0] >= cap or q[1] >= cap, change "
    "nothing and return 0. Otherwise store v in the first free place, which is q[1] places after q[0] and wraps from "
    "the end of buf to index 0, add 1 to q[1], and return 1. Nothing else changes.",
    params=[region("buf", "cap", mut=True), region("q", 2, 8, mut=True), num("cap"), num("v", 8)],
    ret="r",
    model=queue_push,
    gen=gen_queue,
    edges=[
        {"buf": b"", "q": words(0, 0), "cap": 0, "v": 5},
        {"buf": b"\x01", "q": words(0, 0), "cap": 1, "v": 5},
        {"buf": b"\x01", "q": words(0, 1), "cap": 1, "v": 5},
        {"buf": b"abcd", "q": words(3, 1), "cap": 4, "v": 5},
        {"buf": b"abcd", "q": words(3, 3), "cap": 4, "v": 5},
        {"buf": b"abcd", "q": words(MAX, 1), "cap": 4, "v": 5},
        {"buf": b"abcd", "q": words(1, MAX), "cap": 4, "v": 5},
        {"buf": b"abcd", "q": words(2**32 + 1, 1), "cap": 4, "v": 5},
        {"buf": b"abcd", "q": words(1, 2**32 + 1), "cap": 4, "v": 5},
    ],
    examples=[
        {"buf": b"abcd", "q": words(3, 2), "cap": 4, "v": 88},
        {"buf": b"abcd", "q": words(1, 4), "cap": 4, "v": 88},
    ],
)


def pack_pairs(c):
    return None, {"dst": words(*(256 * a + b for a, b in zip(c["a"], c["b"])))}


task(
    id="pack_pairs",
    group="memory",
    text="a and b hold n bytes each. For every i below n, set the 64-bit number dst[i] to 256 * a[i] + b[i]. n may be 0.",
    params=[region("dst", "n", 8, mut=True), region("a", "n"), region("b", "n"), num("n")],
    ret=None,
    model=pack_pairs,
    gen=lambda r: (lambda n: {"dst": r.randbytes(8 * n), "a": r.randbytes(n), "b": r.randbytes(n), "n": n})(length(r)),
    edges=[
        {"dst": b"", "a": b"", "b": b"", "n": 0},
        {"dst": b"\xff" * 8, "a": b"\xff", "b": b"\xff", "n": 1},
        {"dst": b"\xff" * 16, "a": b"\x00\x80", "b": b"\x80\x00", "n": 2},
    ],
    examples=[{"dst": b"\xff" * 16, "a": b"\x01\x02", "b": b"\x03\x04", "n": 2}],
)

# ---- parsing


def parse_hhmm(c):
    s = c["s"]
    d = [x - 48 for x in s]
    ok = s[2] == 58 and all(0 <= d[i] <= 9 for i in (0, 1, 3, 4)) and d[0] * 10 + d[1] < 24 and d[3] < 6
    return (d[0] * 600 + d[1] * 60 + d[3] * 10 + d[4] if ok else MAX), {}


def gen_hhmm(r):
    s = bytearray(b"%02d:%02d" % (r.randrange(26), r.randrange(63)))
    if r.random() < 0.4:
        s[r.randrange(5)] = r.choice([47, 58, 48, 57, r.randrange(256)])
    return {"s": bytes(s)}


task(
    id="parse_hhmm",
    group="parsing",
    text="s holds 5 bytes of text. If they are a time of day as HH:MM, two decimal digits from 00 to 23, a colon and "
    "two decimal digits from 00 to 59, return the number of minutes since 00:00. For anything else return "
    "0xffffffffffffffff.",
    params=[region("s", 5)],
    ret="r",
    model=parse_hhmm,
    gen=gen_hhmm,
    edges=[{"s": s} for s in (b"00:00", b"23:59", b"24:00", b"19:60", b"2::00", b"12-30", b"/0:00", b"0/:00", b"00:/0", b"00:0:", b"20:0\xff", b"\xff\xff:\xff\xff", b"29:00", b"30:00")],
    examples=[{"s": b"13:07"}, {"s": b"24:00"}],
)


def find_crlf(c):
    i = c["buf"].find(b"\r\n")
    return (MAX if i < 0 else i), {}


def gen_crlf(r):
    n = length(r)
    b = bytes(r.choice([13, 10, r.randrange(256)]) for _ in range(n))
    if r.random() < 0.6:
        b = b.replace(b"\r\n", b"\r\r")
        if n > 1 and r.random() < 0.6:
            i = r.choice([0, n - 2, r.randrange(n - 1)])
            b = b[:i] + b"\r\n" + b[i + 2 :]
    return {"buf": b, "n": n}


task(
    id="find_crlf",
    group="parsing",
    text="Return the index of the first place in the n bytes of buf where byte 13 is directly followed by byte 10. If "
    "there is none, return 0xffffffffffffffff. n may be 0.",
    params=[region("buf", "n"), num("n")],
    ret="r",
    model=find_crlf,
    gen=gen_crlf,
    edges=[{"buf": b, "n": len(b)} for b in (b"", b"\r", b"\n", b"\r\n", b"\n\r", b"\r\r\n", b"a\r\n\r\n", b"ab\r")],
    examples=[{"buf": b"ab\r\ncd", "n": 6}, {"buf": b"ab\r", "n": 3}],
)


def quic_varint(c):
    b, n = c["buf"], c["n"]
    if n == 0 or n < (k := 1 << (b[0] >> 6)):
        return 0, {"out": c["out"]}
    return k, {"out": words(int.from_bytes(b[:k], "big") & ((1 << (8 * k - 2)) - 1))}


def gen_varint(r):
    n = r.choice([0, 1, 2, 3, 4, 5, 7, 8, 9, r.randrange(30)])
    return {"buf": r.randbytes(n), "n": n, "out": r.randbytes(8)}


task(
    id="quic_varint",
    group="parsing",
    text="buf starts with a number in this format. The top two bits of the first byte give the size of the number: 0 "
    "means 1 byte, 1 means 2 bytes, 2 means 4 bytes and 3 means 8 bytes. The remaining bits of those bytes are the "
    "value, most significant byte first. If the n bytes of buf hold the whole number, store its value in out[0] and "
    "return its size in bytes. Otherwise leave out[0] alone and return 0. n may be 0.",
    params=[region("buf", "n"), num("n"), region("out", 1, 8, mut=True)],
    ret="r",
    model=quic_varint,
    gen=gen_varint,
    edges=[{"buf": bytes([t, 1, 2, 3, 4, 5, 6, 0x87][:n]), "n": n, "out": b"\x11" * 8} for t in (0x3F, 0x7F, 0xBF, 0xFF, 0x40, 0x80, 0xC0) for n in (0, 1, 2, 3, 4, 7, 8)],
    examples=[
        {"buf": bytes([0x7B, 0xBD, 9]), "n": 3, "out": words(7)},
        {"buf": bytes([0x9D, 0x7F, 0x3E]), "n": 3, "out": words(7)},
    ],
)

HEX = b"0123456789ABCDEF"


def hex_decode(c):
    out = bytearray(c["dst"])
    for i in range(c["n"]):
        for k in (0, 1):
            if c["src"][2 * i + k] not in HEX:
                return 2 * i + k, {"dst": bytes(out)}
        out[i] = 16 * HEX.index(c["src"][2 * i]) + HEX.index(c["src"][2 * i + 1])
    return MAX, {"dst": bytes(out)}


def gen_hex(r):
    n = length(r)
    s = bytearray(r.choice(HEX) for _ in range(2 * n))
    if n and r.random() < 0.6:
        s[r.randrange(2 * n)] = r.choice(b"/:@Gaf`g\x00\xff")
    return {"dst": r.randbytes(n), "src": bytes(s), "n": n, "m": 2 * n}


task(
    id="hex_decode",
    group="parsing",
    text="src holds m characters, and the caller guarantees that m is exactly 2 * n. They are two hexadecimal digits for each byte, most significant digit first. Only 0 to 9 "
    "and capital A to F are digits. Decode them into the n bytes of dst, from the start. If every character is a digit, "
    "return 0xffffffffffffffff. Otherwise return the index in src of the first character that is not a digit; dst then "
    "holds the bytes of all complete pairs before it, and the rest of dst stays as it was.",
    params=[region("dst", "n", mut=True), region("src", "m"), num("n"), num("m")],
    ret="r",
    model=hex_decode,
    needs=["n <= m", "m - n == n"],
    alias={"m": ("n", 2)},
    gen=gen_hex,
    edges=[{"dst": b"\x77" * (len(s) // 2), "src": s, "n": len(s) // 2, "m": len(s)} for s in (b"", b"00", b"FF", b"G0", b"0G", b"ff", b"9A0:", b"/9", b"@A", b"12345x")],
    examples=[{"dst": b"\0\0", "src": b"0FA5", "n": 2, "m": 4}, {"dst": b"\7\7", "src": b"0FAa", "n": 2, "m": 4}],
)


def two_fields(c):
    m, n = c["msg"], c["n"]
    if n < 2 or m[0] > n - 2 or m[m[0] + 1] != n - 2 - m[0]:
        return MAX, {"a": c["a"], "b": c["b"]}
    x, y = m[1 : m[0] + 1], m[m[0] + 2 :]
    return len(x) + 256 * len(y), {"a": x + c["a"][len(x) :], "b": y + c["b"][len(y) :]}


def gen_fields(r):
    x, y = r.randbytes(min(length(r), 255)), r.randbytes(min(length(r), 255))
    m = bytearray(bytes([len(x)]) + x + bytes([len(y)]) + y)
    k = r.random()
    if k < 0.15:
        m = m[: r.randrange(len(m) + 1)]
    elif k < 0.3:
        m += r.randbytes(r.randrange(1, 4))
    elif k < 0.45:
        m[r.choice([0, len(x) + 1])] = r.randrange(256)
    return {"a": r.randbytes(255), "b": r.randbytes(255), "msg": bytes(m), "n": len(m)}


task(
    id="two_fields",
    group="parsing",
    text="msg holds n bytes from the network. A valid message is two fields, one after the other, and nothing after "
    "them. Each field is one byte with the field's length L, then L bytes of data; L may be 0. If msg is valid, copy "
    "the data of the first field to the start of a and the data of the second to the start of b, leave the rest of a "
    "and b as it was, and return the first length plus 256 times the second. If it is not, change nothing and return "
    "0xffffffffffffffff. n may be 0. You may add helper functions.",
    params=[region("a", 255, mut=True), region("b", 255, mut=True), region("msg", "n"), num("n")],
    ret="r",
    model=two_fields,
    gen=gen_fields,
    edges=[{"a": b"\x11" * 255, "b": b"\x22" * 255, "msg": m, "n": len(m)} for m in (b"", b"\0", b"\0\0", b"\1", b"\1\0", b"\0\1", b"\0\1x", b"\1x\0", b"\1x\0\0", b"\2x\0", b"\xff" * 3, b"\xff" + b"x" * 255, b"\xff" + b"x" * 255 + b"\xff" + b"y" * 255, b"\xff" + b"x" * 255 + b"\xff" + b"y" * 254)],
    examples=[
        {"a": b"." * 255, "b": b"_" * 255, "msg": b"\x02hi\x01!", "n": 5},
        {"a": b"." * 255, "b": b"_" * 255, "msg": b"\x02hi\x02!", "n": 5},
    ],
)

# ---- arithmetic and crypto


def add192(c):
    s = int.from_bytes(c["a"], "little") + int.from_bytes(c["b"], "little")
    return s >> 192, {"r": (s % 2**192).to_bytes(24, "little")}


def gen_add(r):
    w = lambda: words(*(r.choice([0, 1, MAX, MAX - 1, r.getrandbits(64), r.getrandbits(64)]) for _ in range(3)))
    return {"r": r.randbytes(24), "a": w(), "b": w()}


task(
    id="add192",
    group="arithmetic",
    text="a and b are 192-bit unsigned numbers, each held as three 64-bit words with the least significant word first. "
    "Store the low 192 bits of a + b in r, in the same layout, and return the carry out of the top word, 0 or 1.",
    params=[region("r", 3, 8, mut=True), region("a", 3, 8), region("b", 3, 8)],
    ret="c",
    model=add192,
    gen=gen_add,
    edges=[
        {"r": bytes(24), "a": words(*a), "b": words(*b)}
        for a in ((0, 0, 0), (MAX, MAX, MAX), (MAX, 0, 0), (0, MAX, 0), (MAX, MAX, 0), (MAX, MAX, MAX - 1))
        for b in ((0, 0, 0), (1, 0, 0), (0, 1, 0), (0, 0, 1), (MAX, MAX, MAX), (1, MAX, 0), (1, MAX, MAX))
    ],
    examples=[{"r": bytes(24), "a": words(MAX, 0, 5), "b": words(2, 0, 6)}, {"r": bytes(24), "a": words(1, 0, MAX), "b": words(1, 0, 1)}],
)


def tag_open(c):
    ok = c["tag"] == c["want"]
    return int(ok), {"dst": c["src"] if ok else bytes(c["n"])}


def gen_tag(r):
    n = length(r)
    tag = r.randbytes(32)
    want = tag
    if r.random() < 0.6:
        i = r.randrange(256)
        want = (int.from_bytes(tag, "little") ^ (1 << i)).to_bytes(32, "little")
    return {"dst": r.randbytes(n), "src": r.randbytes(n), "n": n, "tag": tag, "want": want}


task(
    id="tag_open",
    group="arithmetic",
    text="tag and want are 256-bit values, each held as four 64-bit words. If they are equal, copy the n bytes of src to "
    "dst and return 1. If they differ, set all n bytes of dst to 0 and return 0. n may be 0.",
    params=[region("dst", "n", mut=True), region("src", "n"), num("n"), region("tag", 4, 8), region("want", 4, 8)],
    ret="r",
    model=tag_open,
    gen=gen_tag,
    edges=[
        {"dst": b"\x55" * n, "src": bytes(range(1, n + 1)), "n": n, "tag": words(1, 2, 3, 4), "want": words(*w)}
        for n in (0, 1, 2)
        for w in ((1, 2, 3, 4), (0, 2, 3, 4), (1, 0, 3, 4), (1, 2, 0, 4), (1, 2, 3, 0), (1, 2, 3, 4 + 2**63), (2, 1, 3, 4))
    ]
    # Two words that differ, where adding, subtracting or xoring the differences gives 0.
    + [
        {"dst": b"\x55", "src": b"\x01", "n": 1, "tag": bytes(32), "want": words(*(d if k == i else e if k == j else 0 for k in range(4)))}
        for i in range(4)
        for j in range(4)
        if i != j
        for d, e in ((5, 5), (5, MAX - 4), (2**63, 2**63))
    ],
    examples=[
        {"dst": b"...", "src": b"abc", "n": 3, "tag": words(1, 2, 3, 4), "want": words(1, 2, 3, 4)},
        {"dst": b"...", "src": b"abc", "n": 3, "tag": words(1, 2, 3, 4), "want": words(1, 2, 3, 5)},
    ],
)


def add_saturate(c):
    s = [x + y for x, y in zip(c["dst"], c["src"])]
    return next((i for i, x in enumerate(s) if x > 255), c["n"]), {"dst": bytes(min(x, 255) for x in s)}


def gen_sat(r):
    n = length(r)
    top = r.choice([128, 129, 256])
    return {"dst": bytes(r.randrange(top) for _ in range(n)), "src": bytes(r.randrange(top) for _ in range(n)), "n": n}


task(
    id="add_saturate",
    group="arithmetic",
    text="Add the n bytes of src to the n bytes of dst, byte by byte. Where a sum is above 255, store 255 instead. Return "
    "the index of the first place where that happened, or n if it never did. n may be 0.",
    params=[region("dst", "n", mut=True), region("src", "n"), num("n")],
    ret="r",
    model=add_saturate,
    gen=gen_sat,
    edges=[
        {"dst": b"", "src": b"", "n": 0},
        {"dst": b"\xff", "src": b"\x00", "n": 1},
        {"dst": b"\xff", "src": b"\x01", "n": 1},
        {"dst": b"\x01\xff\xff", "src": b"\xfe\x01\xff", "n": 3},
        {"dst": b"\x80\x00\x80", "src": b"\x80\x00\x7f", "n": 3},
    ],
    examples=[{"dst": bytes([1, 200, 250]), "src": bytes([2, 100, 5]), "n": 3}, {"dst": bytes([1, 2]), "src": bytes([3, 4]), "n": 2}],
)

# ---- harder: several loops, or a change to code that exists


def delete_range(c):
    b, n, p, k = c["buf"], c["len"], c["pos"], c["k"]
    if n > c["cap"] or p > n or k > n - p:
        return MAX, {"buf": b}
    return n - k, {"buf": b[:p] + b[p + k : n] + bytes(k) + b[n:]}


def gen_delete(r):
    cap = length(r)
    n = r.choice([cap, r.randrange(cap + 1), r.randrange(cap + 1)])
    p = r.choice([0, n, r.randrange(n + 1), r.randrange(n + 1)])
    c = {"buf": r.randbytes(cap), "cap": cap, "len": n, "pos": p, "k": r.choice([0, 1 if n > p else 0, n - p, r.randrange(n - p + 1), r.randrange(n - p + 1)])}
    if r.random() < 0.25:
        name = r.choice(["len", "pos", "k"])
        c[name] = r.choice([c[name] + 1, cap + 1, MAX, 2**64 - max(p, 1), 2**32 + c[name], r.getrandbits(64)])
    return c


task(
    id="delete_range",
    group="harder",
    text="buf has room for cap bytes, and its first len bytes are in use. Delete the k used bytes that start at index pos: "
    "the used bytes behind them move down to close the hole, and the k places that this frees at the end of the used part "
    "become 0. Bytes of buf from len onwards stay as they were. Return the new length, len - k. If len > cap, or the k "
    "bytes do not all lie in the used part, change nothing and return 0xffffffffffffffff. len, pos and k can be any 64-bit "
    "numbers. With k = 0, pos may be at most len.",
    params=[region("buf", "cap", mut=True), num("cap"), num("len"), num("pos"), num("k")],
    ret="r",
    model=delete_range,
    gen=gen_delete,
    edges=[
        {"buf": b"abcdefgh"[:cap], "cap": cap, "len": n, "pos": p, "k": k}
        for cap, n, p, k in (
            (0, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1), (8, 8, 0, 8), (8, 8, 0, 1), (8, 8, 7, 1), (8, 8, 8, 0), (8, 8, 8, 1), (8, 8, 9, 0),
            (8, 6, 2, 1), (8, 6, 2, 3), (8, 6, 0, 6), (8, 6, 0, 7), (8, 6, 6, 0), (8, 6, 6, 1), (8, 6, 7, 0), (8, 9, 0, 1), (8, MAX, 0, 1), (8, 6, MAX, 1),
            (8, 6, MAX, 2), (8, 6, 2, MAX), (8, 6, 2, MAX - 1), (8, 6, 2**32 + 2, 1), (8, 6, 2, 2**32 + 1), (8, 2**32 + 6, 2, 1), (8, 6, 1, 1), (8, 6, 5, 1),
        )
    ],
    examples=[
        {"buf": b"abcdef__", "cap": 8, "len": 6, "pos": 1, "k": 2},
        {"buf": b"abcdef__", "cap": 8, "len": 6, "pos": 3, "k": 4},
    ],
)


def insert_sorted(c):
    a, n, v = c["a"], c["len"], c["v"]
    if n == c["cap"]:
        return MAX, {"a": c["a"]}
    r = next((i for i in range(n) if a[i] > v), n)
    return r, {"a": a[:r] + bytes([v]) + a[r:n] + a[n + 1 :]}


def gen_sorted(r):
    cap = length(r)
    n = r.choice([cap, max(cap - 1, 0), r.randrange(cap + 1), r.randrange(cap + 1)])
    pick = r.choice([lambda: r.randrange(6), lambda: r.randrange(256), lambda: r.choice([0, 1, 127, 128, 255])])
    a = sorted(pick() for _ in range(n))
    return {"a": bytes(a) + r.randbytes(cap - n), "cap": cap, "len": n, "v": r.choice([pick(), r.choice(a) if a else 0])}


task(
    id="insert_sorted",
    group="harder",
    text="a has room for cap unsigned 8-bit numbers. The first len of them are in use and in ascending order; equal numbers "
    "may occur. Insert v so that they stay in ascending order, after any numbers equal to v. Return the index where v now "
    "is. The numbers after the new end stay as they were. If there is no room (len == cap), change nothing and return "
    "0xffffffffffffffff. The caller guarantees the order and len <= cap.",
    params=[region("a", "cap", mut=True), num("cap"), num("len"), num("v", 8)],
    ret="r",
    model=insert_sorted,
    gen=gen_sorted,
    edges=[
        {"a": bytes(a) + b"\x07" * (cap - len(a)), "cap": cap, "len": len(a), "v": v}
        for cap, a, v in (
            (0, [], 1), (1, [], 1), (1, [5], 1), (2, [5], 5), (2, [5], 4), (2, [5], 6), (4, [1, 1, 1], 1), (4, [1, 1, 1], 0), (4, [1, 1, 1], 2),
            (5, [0, 127, 128, 255], 128), (5, [0, 127, 128, 255], 255), (5, [1, 2, 3], 2), (3, [1, 2, 3], 2),
        )
    ],
    examples=[
        {"a": bytes([1, 4, 4, 9, 0]), "cap": 5, "len": 4, "v": 4},
        {"a": bytes([1, 4]), "cap": 2, "len": 2, "v": 4},
    ],
    needs=["len <= cap", "forall i in 0..len: forall j in i..len: a[i] <= a[j]"],
)


def copy_line(c):
    x = c["src"].rstrip(b" \t")
    return len(x), {"dst": x + bytes(c["n"] - len(x))}


def gen_line(r):
    n = length(r)
    k = r.choice([0, n, r.randrange(n + 1), r.randrange(n + 1)])
    s = bytes(r.choice(b" \tab\n\x00\x08\x0a\x1f\x21\xa0") for _ in range(k)) + bytes(r.choice(b" \t") for _ in range(n - k))
    return {"dst": r.randbytes(n), "src": s, "n": n}


task(
    id="copy_line",
    group="harder",
    text="src holds n bytes of text. A blank is a space (32) or a tab (9); no other byte is. Copy src to the start of dst "
    "without the blanks at its end, set the rest of dst to 0, and return how many bytes were copied. Blanks at the start or "
    "between other bytes are copied. If src has only blanks or is empty, all of dst becomes 0 and the result is 0.",
    params=[region("dst", "n", mut=True), region("src", "n"), num("n")],
    ret="r",
    model=copy_line,
    gen=gen_line,
    edges=[{"dst": b"\x55" * len(s), "src": s, "n": len(s)} for s in (b"", b" ", b"\t", b"a", b" a", b"a ", b" a ", b"  ", b"a b", b"\ta \tb \t", b"\n", b" \n ", b"\x00", b"\x00 ", b"\xa0 ", b"x        ")],
    examples=[{"dst": b"........", "src": b" \thi yo ", "n": 8}, {"dst": b"...", "src": b" \t ", "n": 3}],
)


def three_fields(c):
    m, at, got = c["msg"], 0, []
    for _ in range(3):
        if at >= len(m) or at + 1 + m[at] > len(m):
            return MAX, {k: c[k] for k in ("a", "b", "c")}
        got.append(m[at + 1 : at + 1 + m[at]])
        at += 1 + m[at]
    if at != len(m):
        return MAX, {k: c[k] for k in ("a", "b", "c")}
    return sum(len(x) << 8 * i for i, x in enumerate(got)), {k: x + c[k][len(x) :] for k, x in zip("abc", got)}


def gen_three(r):
    fields = [r.randbytes(min(length(r), 255)) for _ in range(3)]
    m = bytearray(b"".join(bytes([len(x)]) + x for x in fields))
    k = r.random()
    if k < 0.15:
        m = m[: r.randrange(len(m) + 1)]
    elif k < 0.25:
        m += r.randbytes(r.randrange(1, 4))
    elif k < 0.45:
        m[r.choice([0, len(fields[0]) + 1, len(fields[0]) + len(fields[1]) + 2])] = r.randrange(256)
    return {"a": r.randbytes(255), "b": r.randbytes(255), "c": r.randbytes(255), "msg": bytes(m), "n": len(m)}


task(
    id="three_fields",
    group="harder",
    text="Change code that exists. The code below, two_fields, reads messages of exactly two fields. The message format has "
    "changed: a valid message is now three fields, one after the other, and nothing after them. As before, each field is one "
    "byte with the field's length L, then L bytes of data; L may be 0. Write three_fields: if the n bytes of msg are valid, "
    "copy the data of the three fields to the start of a, b and c, leave the rest of a, b and c as it was, and return the "
    "first length plus 256 times the second plus 65536 times the third. If they are not, change nothing and return "
    "0xffffffffffffffff. n may be 0. Keep, change or drop any of the old code; two_fields itself is no longer needed.",
    params=[region("a", 255, mut=True), region("b", 255, mut=True), region("c", 255, mut=True), region("msg", "n"), num("n")],
    ret="r",
    model=three_fields,
    gen=gen_three,
    edges=[
        {"a": b"\x11" * 255, "b": b"\x22" * 255, "c": b"\x33" * 255, "msg": m, "n": len(m)}
        for m in (
            b"", b"\0", b"\0\0", b"\0\0\0", b"\0\0\0\0", b"\1", b"\1x", b"\1x\0", b"\1x\0\0", b"\0\1x\0", b"\0\0\1x", b"\0\0\1", b"\0\1x", b"\2x\0\0", b"\1x\2y\0", b"\1x\1y\2z", b"\1x\1y\1zz",
            b"\xff" * 4, (b"\xff" + b"x" * 255) * 3, (b"\xff" + b"x" * 255) * 2, (b"\xff" + b"x" * 255) * 2 + b"\xff" + b"y" * 254, (b"\xff" + b"x" * 255) * 3 + b"\0",
        )
    ],
    examples=[
        {"a": b"." * 255, "b": b"_" * 255, "c": b"-" * 255, "msg": b"\x02hi\x01!\x03abc", "n": 9},
        {"a": b"." * 255, "b": b"_" * 255, "c": b"-" * 255, "msg": b"\x02hi\x01!\x04abc", "n": 9},
    ],
    base="two_fields",
)

HARDER = ["delete_range", "insert_sorted", "copy_line", "three_fields"]
PILOT = ["insert_byte", "two_fields", "add192"]

# ---- the full comparison ----
# Chosen by use (parsers, crypto, allocators, drivers, hot loops, a change to existing code) and fixed
# before anyone tried to solve them in any language. They stay, whatever a language makes of them.


def parse_u16(c):
    s = c["s"]
    ok = 1 <= len(s) <= 5 and all(48 <= x <= 57 for x in s) and int(s) <= 65535
    return int(s) if ok else MAX, {}


def gen_u16(r):
    k = r.random()
    s = str(r.randrange(10 ** r.randrange(1, 6)) if k < 0.6 else r.randrange(65500, 65570)).encode()
    if k > 0.85:
        s = bytearray(s)
        s[r.randrange(len(s))] = r.choice([47, 58, 32, 45, 0, 255, 176, r.randrange(256)])
        s = bytes(s)
    elif k > 0.75:
        s = s.rjust(r.randrange(1, 8), b"0")
    return {"s": s, "n": len(s)}


task(
    id="parse_u16",
    group="full",
    text="s holds n bytes of text. If they are a decimal number, that is 1 to 5 digits 0 to 9 and nothing else, and its value is at "
    "most 65535, return the value. Zeros at the start are allowed and count as digits. For anything else return "
    "0xffffffffffffffff. n may be 0 or larger than 5.",
    params=[region("s", "n"), num("n")],
    ret="r",
    model=parse_u16,
    gen=gen_u16,
    edges=[{"s": s, "n": len(s)} for s in (b"", b"0", b"9", b"/", b":", b"00000", b"000000", b"65535", b"65536", b"65540", b"65600", b"66000", b"70000", b"99999", b"100000", b"012", b"1 ", b" 1", b"-1", b"1234x", b"x1234", b"12\x0034", b"1" * 300)],
    examples=[{"s": b"8080", "n": 4}, {"s": b"70000", "n": 5}],
)


def utf8_decode(c):
    b = c["buf"]
    for k in range(1, 5):
        try:
            return k << 24 | ord(b[:k].decode("utf-8")), {}
        except (UnicodeDecodeError, TypeError):
            pass
    return MAX, {}


def gen_utf8(r):
    k = r.random()
    if k < 0.6:
        x = r.choice([r.randrange(0x80), r.randrange(0x80, 0x800), r.randrange(0x800, 0xD800), r.randrange(0xE000, 0x10000), r.randrange(0x10000, 0x110000)])
        b = chr(x).encode()
    else:
        first = r.choice([r.randrange(0x80, 0x100), r.choice([0xC0, 0xC1, 0xC2, 0xDF, 0xE0, 0xED, 0xEF, 0xF0, 0xF4, 0xF5, 0xFF])])
        b = bytes([first] + [r.choice([0x7F, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xBF, 0xC0, r.randrange(256)]) for _ in range(3)])
    b += r.randbytes(r.randrange(4))
    if k > 0.9:
        b = b[: r.randrange(len(b))]
    return {"buf": b, "n": len(b)}


task(
    id="utf8_decode",
    group="full",
    text="buf holds n bytes. Decode the UTF-8 character that starts at buf[0]. If it is valid, return 16777216 times its size in bytes "
    "(1 to 4) plus its code point. If n is 0 or the character is not valid, return 0xffffffffffffffff. Valid forms, as ranges of the "
    "bytes: 00-7F; C2-DF 80-BF; E0 A0-BF 80-BF; E1-EC 80-BF 80-BF; ED 80-9F 80-BF; EE-EF 80-BF 80-BF; F0 90-BF 80-BF 80-BF; "
    "F1-F3 80-BF 80-BF 80-BF; F4 80-8F 80-BF 80-BF. The code point is made of the low 7, 5, 4 or 3 bits of the first byte, for sizes "
    "1 to 4, followed by the low 6 bits of each other byte. Bytes after the character do not matter.",
    params=[region("buf", "n"), num("n")],
    ret="r",
    model=utf8_decode,
    gen=gen_utf8,
    edges=[
        {"buf": bytes.fromhex(h), "n": len(h) // 2}
        for h in "|00|7f|80|bf|c080|c1bf|c280|c2|dfbf|df7f|dfc0|e0a080|e09fbf|e0a0|ecbfbf|ed9fbf|eda080|ee8080|efbfbf|efbf|f0908080|f08fbfbf|f1808080|f3bfbfbf|f48fbfbf|f4908080|f5808080|f48fbf|ff|41ff|c3a9ff|e282ac00|f09f9880ff".split("|")
    ],
    examples=[{"buf": bytes.fromhex("e282ac41"), "n": 4}, {"buf": bytes.fromhex("c0af"), "n": 2}],
)


def cond_swap(c):
    a, b = c["a"], c["b"]
    return None, {"a": b, "b": a} if c["bit"] == 1 else {"a": a, "b": b}


def gen_swap(r):
    n = length(r)
    return {"a": r.randbytes(8 * n), "b": r.randbytes(8 * n), "n": n, "bit": r.randrange(2)}


task(
    id="cond_swap",
    group="full",
    text="a and b hold n 64-bit words each. If bit is 1, exchange the contents of a and b. If bit is 0, leave both as they are. The "
    "caller guarantees that bit is 0 or 1. n may be 0.",
    params=[region("a", "n", 8, mut=True), region("b", "n", 8, mut=True), num("n"), num("bit")],
    ret=None,
    model=cond_swap,
    gen=gen_swap,
    edges=[{"a": words(*range(n)), "b": words(*[MAX - i for i in range(n)]), "n": n, "bit": k} for n in (0, 1, 2, 3, 40) for k in (0, 1)],
    examples=[{"a": words(1, 2), "b": words(3, 4), "n": 2, "bit": 1}, {"a": words(1, 2), "b": words(3, 4), "n": 2, "bit": 0}],
    needs=["bit <= 1"],
)


def reduce_once(c):
    a, m = (x[0] + (x[1] << 64) for x in (unwords(c["a"]), unwords(c["m"])))
    r = a - m if a >= m else a
    return int(a >= m), {"r": words(r & MAX, r >> 64)}


def gen_reduce(r):
    w = lambda: r.choice([0, 1, MAX, MAX - 1, 1 << 63, r.randrange(1 << 64), r.randrange(1 << 64)])
    a, m = [w(), w()], [w(), w()]
    if r.random() < 0.4:
        m[1] = a[1]
    if r.random() < 0.2:
        m[0] = a[0]
    return {"r": r.randbytes(16), "a": words(*a), "m": words(*m)}


task(
    id="reduce_once",
    group="full",
    text="a and m are 128-bit unsigned numbers, each held as two 64-bit words with the least significant word first. If a >= m, store "
    "a - m in r and return 1. Otherwise store a in r and return 0. r has the same layout.",
    params=[region("r", 2, 8, mut=True), region("a", 2, 8), region("m", 2, 8)],
    ret="t",
    model=reduce_once,
    gen=gen_reduce,
    edges=[
        {"r": b"\x55" * 16, "a": words(*a), "m": words(*m)}
        for a, m in (([0, 0], [0, 0]), ([0, 1], [1, 0]), ([5, 7], [5, 7]), ([4, 7], [5, 7]), ([6, 7], [5, 7]), ([0, 8], [5, 7]), ([MAX, 6], [0, 7]), ([MAX, MAX], [0, 0]), ([0, MAX], [MAX, MAX]), ([0, 1 << 63], [1, 0]), ([MAX, 0], [0, 1]))
    ],
    examples=[{"r": words(9, 9), "a": words(0, 3), "m": words(1, 1)}, {"r": words(9, 9), "a": words(5, 1), "m": words(6, 1)}],
)


def take_slot(c):
    i = c["used"].find(b"\0")
    if i < 0:
        return MAX, {"used": c["used"]}
    return i, {"used": c["used"][:i] + b"\1" + c["used"][i + 1 :]}


def gen_slots(r):
    n = length(r)
    return {"used": bytes(0 if r.random() < 0.1 else r.randrange(1, 256) for _ in range(n)), "n": n}


task(
    id="take_slot",
    group="full",
    text="used holds one byte for each of the n slots of a memory pool. A slot is free if its byte is 0; any other value means that it is "
    "taken. Take the free slot with the lowest index: set its byte to 1, change nothing else, and return its index. If no slot is "
    "free, change nothing and return 0xffffffffffffffff. n may be 0.",
    params=[region("used", "n", mut=True), num("n")],
    ret="r",
    model=take_slot,
    gen=gen_slots,
    edges=[{"used": u, "n": len(u)} for u in (b"", b"\0", b"\1", b"\2\0\0", b"\xff\xff", b"\1" * 255 + b"\0", b"\0" * 9, b"\1" * 300)],
    examples=[{"used": b"\1\7\0\1\0", "n": 5}, {"used": b"\1\1", "n": 2}],
)


def ring_read(c):
    q, cap, k, dst = unwords(c["q"]), c["cap"], c["k"], c["dst"]
    if q[0] >= cap or q[1] > cap:
        return MAX, {"dst": dst, "q": c["q"]}
    t = min(k, q[1])
    got = bytes(c["buf"][(q[0] + i) % cap] for i in range(t))
    return t, {"dst": got + dst[t:], "q": words((q[0] + t) % cap, q[1] - t)}


def gen_ring(r):
    cap, k = max(1, length(r)), length(r)
    q = [r.randrange(cap), r.randrange(cap + 1)]
    if r.random() < 0.15:
        q[r.randrange(2)] = r.choice([cap, cap + 1, MAX, 1 << 63])
    return {"dst": r.randbytes(k), "k": k, "buf": r.randbytes(cap), "cap": cap, "q": words(*q)}


task(
    id="ring_read",
    group="full",
    text="buf is a circular byte queue with room for cap bytes. q[0] is the index in buf of the oldest byte and q[1] is how many bytes are "
    "queued. They come from a device and may hold anything. If q[0] >= cap or q[1] > cap, change nothing and return "
    "0xffffffffffffffff. Otherwise take the oldest bytes from the queue, as many as are queued but at most k, and store them at the "
    "start of dst, oldest first. The place after index cap - 1 is index 0. Update q[0], which must stay below cap, and q[1], leave "
    "the rest of dst as it was, and return how many bytes were taken. k may be 0.",
    params=[region("dst", "k", mut=True), num("k"), region("buf", "cap"), num("cap"), region("q", 2, 8, mut=True)],
    ret="r",
    model=ring_read,
    gen=gen_ring,
    edges=[
        {"dst": b"." * k, "k": k, "buf": bytes(range(1, cap + 1)), "cap": cap, "q": words(*q)}
        for cap, k, q in ((0, 3, (0, 0)), (1, 1, (0, 1)), (1, 0, (0, 1)), (4, 4, (0, 4)), (4, 4, (3, 4)), (4, 1, (3, 4)), (4, 2, (2, 2)), (4, 9, (2, 3)), (4, 9, (1, 3)), (4, 2, (0, 0)), (4, 2, (4, 1)), (4, 2, (0, 5)), (4, 2, (MAX, 1)), (4, 2, (1, MAX)))
    ],
    examples=[{"dst": b"....", "k": 4, "buf": b"cdxxab", "cap": 6, "q": words(4, 3)}, {"dst": b"..", "k": 2, "buf": b"abc", "cap": 3, "q": words(3, 1)}],
)


def split_rgb(c):
    return None, {"r": c["src"][0::3], "g": c["src"][1::3], "b": c["src"][2::3]}


def gen_rgb(r):
    n = length(r)
    return {"r": r.randbytes(n), "g": r.randbytes(n), "b": r.randbytes(n), "src": r.randbytes(3 * n), "n": n, "m": 3 * n}


task(
    id="split_rgb",
    group="full",
    text="src holds n pixels of 3 bytes each: red, green, blue. m is the length of src, and the caller guarantees that it is exactly "
    "3 * n. Store the red bytes in r, the green bytes in g and the blue bytes in b, in order. n may be 0.",
    params=[region("r", "n", mut=True), region("g", "n", mut=True), region("b", "n", mut=True), region("src", "m"), num("n"), num("m")],
    ret=None,
    model=split_rgb,
    gen=gen_rgb,
    edges=[{"r": b"." * n, "g": b"." * n, "b": b"." * n, "src": bytes(i % 251 for i in range(3 * n)), "n": n, "m": 3 * n} for n in (0, 1, 2, 3, 255, 300)],
    examples=[{"r": b"..", "g": b"..", "b": b"..", "src": b"RGBrgb", "n": 2, "m": 6}],
    needs=["n <= 0x1000000000000000", "m == 3 * n"],
    alias={"m": ("n", 3)},
)


def find_header_end(c):
    i = c["buf"].find(b"\r\n\r\n")
    return MAX if i < 0 else i + 4, {}


def gen_header(r):
    b = b"".join(r.choice([b"\r\n", b"\r", b"\n", b"a", b"\r\n\r", bytes([r.randrange(256)])]) for _ in range(length(r)))[:300]
    if r.random() < 0.3:
        at = r.randrange(len(b) + 1)
        b = b[:at] + b"\r\n\r\n" + b[at:]
    return {"buf": b, "n": len(b)}


task(
    id="find_header_end",
    group="full",
    text="Change code that exists. The code below, find_crlf, returns the index of the first place in buf where byte 13 is directly "
    "followed by byte 10. Write find_header_end: find the first place in the n bytes of buf where the four bytes 13, 10, 13, 10 stand "
    "in a row, and return the index of the byte after them, which may be n. If there is no such place, return 0xffffffffffffffff. n "
    "may be 0. Keep, change or drop any of the old code; find_crlf itself is no longer needed.",
    params=[region("buf", "n"), num("n")],
    ret="r",
    model=find_header_end,
    gen=gen_header,
    edges=[{"buf": b, "n": len(b)} for b in (b"", b"\r", b"\r\n", b"\r\n\r", b"\r\n\r\n", b"\n\r\n\r\n", b"\r\r\n\r\n", b"\r\n\r\r\n\r\n", b"\r\n\n\r\n\r\n", b"\r\n\r\n\r\n", b"\r\n\r\na", b"a\r\n\r\n", b"\r\n\r" * 40, b"x" * 299 + b"\r\n\r\n", b"\n\r\n\r")],
    examples=[{"buf": b"A: b\r\n\r\nxy", "n": 10}, {"buf": b"A: b\r\n\r", "n": 7}],
    base="find_crlf",
)

FULL = ["parse_u16", "utf8_decode", "cond_swap", "reduce_once", "take_slot", "ring_read", "split_rgb", "find_header_end"]
