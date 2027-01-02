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
    base: str | None = None  # the task whose solution the agent gets as the code to change, or "broken" for bench/broken/ID.tn
    points: str | None = None  # the region that the result leads into; its value here is an element's index, or MAX for null
    lib: dict = field(default_factory=dict)  # Tenon only: {file: blocks} that stand behind the agent's code
    calls: dict = field(default_factory=dict)  # Tenon only: {block or "own": how many calls of it the code needs}
    shared: str = ""  # Tenon only: the file in bench/shared with a block that stands behind the agent's code, and what both speak of
    gives: list = field(default_factory=list)  # Tenon only: lines that the contract must have
    ghost: str = ""  # Tenon only: the last parameter, which only the proof needs. A ghost where the language has them, else memory, and its contents afterwards are the agent's choice
    uses: list = field(default_factory=list)  # Tenon only: instructions that the code must have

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


# ---- what fresh agents had not tried by the end of milestone 5. Tenon only


def split_time(c):
    s = c["secs"]
    return None, {"out": words(s // 3600, s % 3600 // 60, s % 60)}


task(
    id="split_time",
    group="new",
    text="secs is a number of seconds. Store the full hours in out[0], the minutes that are left (0 to 59) in out[1] and the seconds that are left (0 to 59) in out[2].",
    params=[region("out", 3, 8, mut=True), num("secs")],
    ret=None,
    model=split_time,
    gen=lambda r: {"out": r.randbytes(24), "secs": r.choice([r.randrange(200), r.randrange(100000), r.randrange(2**64)])},
    edges=[{"out": b"." * 24, "secs": s} for s in (0, 59, 60, 3599, 3600, 3661, 86399, MAX)],
    examples=[{"out": bytes(24), "secs": 7384}, {"out": bytes(24), "secs": 59}],
)


def any_byte(c):
    return int(c["v"] in c["buf"]), {}


task(
    id="any_byte",
    group="new",
    text="Return 1 if at least one of the n bytes of buf is equal to v, else 0. n may be 0.",
    params=[region("buf", "n"), num("n"), num("v", 8)],
    ret="r",
    model=any_byte,
    gen=lambda r: (lambda b: {"buf": b, "n": len(b), "v": r.choice([r.randrange(256), b[r.randrange(len(b))] if b else 0])})(bytes(r.randrange(r.choice([4, 256])) for _ in range(length(r)))),
    edges=[{"buf": b, "n": len(b), "v": v} for b, v in ((b"", 0), (b"a", 97), (b"a", 98), (b"xa", 97), (b"ax", 97), (b"b" * 300, 97), (b"b" * 299 + b"a", 97))],
    examples=[{"buf": b"tenon", "n": 5, "v": 111}, {"buf": b"tenon", "n": 5, "v": 97}],
)


def mul128(c):
    a, b = (int.from_bytes(c[k], "little") for k in "ab")
    return None, {"d": (a * b).to_bytes(32, "little")}


task(
    id="mul128",
    group="new",
    text="a and b are 128-bit unsigned numbers, lowest word first. Store their 256-bit product in d, lowest word first.",
    params=[region("d", 4, 8, mut=True), region("a", 2, 8), region("b", 2, 8)],
    ret=None,
    model=mul128,
    gen=lambda r: {"d": r.randbytes(32), "a": words(*(r.choice([0, 1, MAX, r.randrange(2**64)]) for _ in "ab")), "b": words(*(r.choice([0, 1, MAX, r.randrange(2**64)]) for _ in "ab"))},
    edges=[{"d": b"." * 32, "a": words(*a), "b": words(*b)} for a, b in (((0, 0), (0, 0)), ((MAX, MAX), (MAX, MAX)), ((0, 1), (0, 1)), ((MAX, 0), (MAX, 0)), ((1, MAX), (MAX, 1)))],
    examples=[{"d": bytes(32), "a": words(3, 0), "b": words(5, 1)}],
)


def join(c):
    n, m, cap = c["n"], c["m"], c["cap"]
    if n + m > cap:
        return MAX, {"dst": c["dst"]}
    return n + m, {"dst": c["a"] + c["b"] + c["dst"][n + m :]}


def gen_join(r):
    a, b = r.randbytes(r.randrange(20)), r.randbytes(r.randrange(20))
    cap = max(0, len(a) + len(b) + r.choice([0, -1, 1, r.randrange(-9, 30)]))
    return {"dst": r.randbytes(cap), "cap": cap, "a": a, "n": len(a), "b": b, "m": len(b)}


task(
    id="join",
    group="new",
    text="Store the n bytes of a and behind them the m bytes of b in dst, and return n + m. The bytes of dst behind them stay as they are. "
    "If n + m is more than cap, change nothing and return 0xffffffffffffffff. n and m may be 0. Write a block of your own that copies "
    "bytes, and call it twice from the given block; submissions without two such calls are refused.",
    params=[region("dst", "cap", mut=True), num("cap"), region("a", "n"), num("n"), region("b", "m"), num("m")],
    ret="r",
    model=join,
    gen=gen_join,
    edges=[{"dst": b"." * cap, "cap": cap, "a": b"a" * n, "n": n, "b": b"b" * m, "m": m} for cap, n, m in ((0, 0, 0), (5, 0, 0), (5, 5, 0), (5, 0, 5), (5, 3, 2), (5, 3, 3), (4, 5, 0), (300, 100, 199))],
    examples=[{"dst": b"......", "cap": 6, "a": b"ab", "n": 2, "b": b"cde", "m": 3}, {"dst": b"....", "cap": 4, "a": b"ab", "n": 2, "b": b"cde", "m": 3}],
    calls={"own": 2},
)


def arena(used, cap, n):
    at = used + 15 & ~15
    return at if used <= cap and n > 0 and at <= cap and n <= cap - at else None


def two_pieces(c):
    used, cap, n, heap = unwords(c["used"])[0], c["cap"], c["n"], c["heap"]
    p = arena(used, cap, n)
    if p is None:
        return 0, {"used": c["used"], "heap": heap}
    q = arena(p + n, cap, n)
    if q is None:
        return 0, {"used": words(p + n), "heap": heap}
    heap = bytearray(heap)
    heap[p : p + n], heap[q : q + n] = b"\1" * n, b"\2" * n
    return 1, {"used": words(q + n), "heap": bytes(heap)}


def gen_pieces(r):
    n = r.choice([0, 1, 15, 16, 17, r.randrange(60)])
    cap = max(0, 2 * n + r.randrange(-20, 60))
    return {"used": words(r.choice([0, 0, r.randrange(20), cap, cap + 1, MAX])), "heap": r.randbytes(cap), "cap": cap, "n": n}


task(
    id="two_pieces",
    group="new",
    text="heap is an arena: used[0] says how many of its bytes are taken. Take two pieces of n bytes with arena_alloc. If both are there, "
    "store 1 in every byte of the first piece and 2 in every byte of the second, and return 1. If one of them is not there, return 0 "
    "and leave heap unchanged; if it is the second, the first stays taken. used[0] may hold any number.",
    params=[region("used", 1, 8, mut=True), region("heap", "cap", mut=True), num("cap"), num("n")],
    ret="r",
    model=two_pieces,
    gen=gen_pieces,
    edges=[{"used": words(u), "heap": b"." * cap, "cap": cap, "n": n} for u, cap, n in ((0, 0, 0), (0, 32, 16), (0, 31, 16), (0, 20, 4), (0, 19, 4), (5, 64, 1), (MAX, 40, 4), (33, 32, 1), (0, 300, 140))],
    examples=[{"used": words(1), "heap": b"." * 40, "cap": 40, "n": 3}, {"used": words(0), "heap": b"." * 18, "cap": 18, "n": 3}],
    lib={"programs/alloc.tn": ["arena_alloc"]},
    calls={"arena_alloc": 2},
)


def new_cell(c):
    used, cells = unwords(c["used"])[0], c["cells"]
    return (used, {"used": words(used + 1)}) if used < cells else (MAX, {"used": c["used"]})


task(
    id="new_cell",
    group="new",
    text="Write a small allocator. heap has cells elements of 8 bytes, and used[0] says how many of them are taken; they are taken in order. "
    "Take the next one: add 1 to used[0] and return a pointer to that element. If all are taken, or used[0] is larger than cells, "
    "change nothing and return a null pointer. (The examples show a pointer as the index of its element, and null as 0xffffffffffffffff.)",
    params=[region("used", 1, 8, mut=True), region("heap", "cells", 8), num("cells")],
    ret="p",
    points="heap",
    model=new_cell,
    gen=lambda r: (lambda n: {"used": words(r.choice([0, n, max(0, n - 1), n + 1, r.randrange(n + 1), MAX])), "heap": r.randbytes(8 * n), "cells": n})(r.randrange(20)),
    edges=[{"used": words(u), "heap": b"." * 8 * n, "cells": n} for u, n in ((0, 0), (0, 1), (1, 1), (2, 1), (MAX, 3), (7, 8))],
    examples=[{"used": words(1), "heap": bytes(16), "cells": 2}, {"used": words(2), "heap": bytes(16), "cells": 2}],
)


def gen_pool(r):
    n = r.randrange(1, 6)
    link = [r.choice([MAX, n, r.randrange(n)]) for _ in range(n)]
    head = r.choice([r.randrange(n), r.randrange(n), n, MAX])
    cells = 8 * n + r.randrange(4)
    return {"head": words(head), "link": words(*link), "n": n, "heap": r.randbytes(8 * cells), "cells": cells, "v": r.randrange(2**64)}


def pool_case(head, link):
    n = len(link)
    return {"head": words(head), "link": words(*link), "n": n, "heap": words(*range(100, 100 + 8 * n)), "cells": 8 * n, "v": 7}


def use_block(c):
    h, n = unwords(c["head"])[0], c["n"]
    if h >= n or unwords(c["link"])[h] == MAX:
        return MAX, {"head": c["head"], "link": c["link"], "heap": c["heap"]}
    at = 64 * h
    old = int.from_bytes(c["heap"][at : at + 8], "little")
    return old, {"head": c["head"], "link": c["link"], "heap": c["heap"][:at] + words(c["v"]) + c["heap"][at + 8 :]}


POOL = dict(
    group="new",
    params=[region("head", 1, 8, mut=True), region("link", "n", 8, mut=True), num("n"), region("heap", "cells", 8, mut=True), num("cells"), num("v")],
    gen=gen_pool,
    edges=[pool_case(0, [1, 2]), pool_case(1, [MAX, 2]), pool_case(0, [MAX, 2]), pool_case(2, [1, 2]), pool_case(MAX, [1]), pool_case(0, [1])],
    examples=[pool_case(1, [2, 0]), pool_case(0, [MAX])],
    needs=["n <= cells", "8 * n <= cells"],
    lib={"programs/alloc.tn": ["pool_alloc", "pool_free"]},
    calls={"pool_alloc": 1, "pool_free": 1},
)


task(
    id="use_block",
    text="heap is a pool of n blocks of 8 elements each, with head and link as its bookkeeping. Take a block with pool_alloc. If there is none, "
    "return 0xffffffffffffffff. Else read the first element of the block, store v in it, give the block back with pool_free, and "
    "return the element as it was before. head and link are then as before, and so is every other element of heap.",
    ret="r",
    model=use_block,
    **POOL,
)


task(
    id="repair_block",
    text="Change code that exists. The code below is refused. It should take a block from the pool heap with pool_alloc, read its first element, "
    "store v in it, give the block back with pool_free, and return the element as it was before; without a free block, it should "
    "return 0xffffffffffffffff. head, link and every other element of heap end as they were. Find out what is wrong and mend it, "
    "header lines included. Your block is called repair_block.",
    ret="r",
    model=use_block,
    base="broken",
    **POOL,
)

NEW = ["split_time", "any_byte", "mul128", "join", "two_pieces", "new_cell", "use_block", "repair_block"]


# ---- code with vector instructions (DECISIONS D111). Tenon only. Each task comes in two widths.


def all_same(c):
    return int(c["buf"] == bytes([c["v"]]) * len(c["buf"])), {}


def gen_same(size):
    def gen(r):
        v = r.randrange(256)
        b = bytearray([v] * size)
        for _ in range(r.choice([0, 0, 1, 1, 2, size])):
            b[r.randrange(size)] = r.choice([v ^ 128, v ^ 1, r.randrange(256)])
        return {"buf": bytes(b), "v": v}

    return gen


def find_either(c):
    return next((i for i, x in enumerate(c["buf"]) if x in (c["v"], c["w"])), c["n"]), {}


def gen_either(least):
    def gen(r):
        n = least + r.choice([0, 1, least - 1, least, least + 1, r.randrange(300)])
        v, w = r.randrange(256), r.randrange(256)
        b = bytearray(r.choice([x for x in (0, 1, 127, 128, 255, v ^ 1, w ^ 128) if x not in (v, w)]) for _ in range(n))
        for _ in range(r.choice([0, 1, 1, 2])):
            b[r.randrange(n)] = r.choice([v, w])
        return {"buf": bytes(b), "n": n, "v": v, "w": w}

    return gen


def either_edges(least):
    out = []
    for n in (least, least + 1, 2 * least - 1, 2 * least, 2 * least + 1, 300):
        blank = b"." * n
        out += [blank] + [blank[:i] + c + blank[i + 1 :] for i in (0, least - 1, n - 1) for c in (b"v", b"w")]
    return [{"buf": b, "n": len(b), "v": 118, "w": 119} for b in out]


ANY_CPU = "Work with the 16-byte xmm registers (`helper help vectors`), not byte by byte. The code must run on every x86-64 CPU."
AVX2 = "Work with the 32-byte ymm registers (`helper help avx2`), not byte by byte. The code only has to run on CPUs with AVX2."

for size, how, uses in ((16, ANY_CPU, ["movdqu"]), (32, AVX2, ["vmovdqu"])):
    task(
        id=f"all_same_{size}",
        group="vectors",
        text=f"Return 1 if all {4 * size} bytes of buf are equal to v, else 0. {how}",
        params=[region("buf", 4 * size), num("v", 8)],
        ret="r",
        model=all_same,
        gen=gen_same(4 * size),
        edges=[{"buf": b"v" * i + x + b"v" * (4 * size - 1 - i), "v": 118} for i in (0, size - 1, size, 2 * size, 3 * size, 4 * size - 1) for x in (b"v", b"w", b"\xf6")],
        examples=[{"buf": b"a" * 4 * size, "v": 97}, {"buf": b"a" * (4 * size - 1) + b"b", "v": 97}],
        uses=uses,
    )
    task(
        id=f"find_either_{size}",
        group="vectors",
        text=f"Return the index of the first of the n bytes of buf that is equal to v or to w, or n if there is none. n is at least {size}. {how}",
        params=[region("buf", "n"), num("n"), num("v", 8), num("w", 8)],
        ret="r",
        model=find_either,
        gen=gen_either(size),
        edges=either_edges(size),
        examples=[{"buf": b"." * size + b"x.y", "n": size + 3, "v": 121, "w": 120}, {"buf": b"." * size, "n": size, "v": 121, "w": 120}],
        needs=[f"n >= {size}"],
        uses=uses,
    )
    task(
        id=f"swap_{size}",
        group="vectors",
        text=f"a and b hold n bytes each. Swap their contents: a gets what b held and b gets what a held. n is a multiple of {size} and may be 0. {how}",
        params=[region("a", "n", mut=True), region("b", "n", mut=True), num("n")],
        ret=None,
        model=lambda c: (None, {"a": c["b"], "b": c["a"]}),
        gen=(lambda size: lambda r: (lambda n: {"a": r.randbytes(n), "b": r.randbytes(n), "n": n})(size * r.randrange(12)))(size),
        edges=[{"a": bytes(range(n)), "b": bytes(range(100, 100 + n)), "n": n} for n in (0, size, 2 * size, 3 * size)],
        examples=[{"a": b"a" * size, "b": b"b" * size, "n": size}, {"a": b"", "b": b"", "n": 0}],
        needs=[f"n % {size} == 0"],
        uses=uses,
    )



def words32(b):
    return [int.from_bytes(b[i : i + 4], "little") for i in range(0, len(b), 4)]


def bytes32(w):
    return b"".join((x % 2**32).to_bytes(4, "little") for x in w)


def mixed(c):
    k, out = words32(c["k"]), []
    for i, x in enumerate(words32(c["d"])):
        x ^= k[i % 8]
        out.append((x << 13 | x >> 19) % 2**32 + k[i % 8])
    return None, {"d": bytes32(out)}


WORDS = "Work with the 32-byte ymm registers (`helper help avx2`), not one number at a time. The code only has to run on CPUs with AVX2."
task(
    id="mix_words",
    group="words",
    text="Replace each of the n numbers of d: xor it with a number of k, rotate the result left by 13 bits, and add the same number of k, "
    "all with 32 bits. Number i of d goes with number i % 8 of k. n is a multiple of 8 and may be 0. " + WORDS,
    params=[region("d", "n", 4, mut=True), num("n"), region("k", 8, 4)],
    ret=None,
    model=mixed,
    gen=lambda r: (lambda n: {"d": r.randbytes(4 * n), "n": n, "k": r.randbytes(32)})(8 * r.randrange(9)),
    edges=[{"d": x * n, "n": n, "k": y * 8} for n in (0, 8, 16, 24) for x in (b"\xff" * 4, b"\x01\x00\x00\x80") for y in (b"\0" * 4, b"\xff" * 4)],
    examples=[{"d": bytes32(range(8)), "n": 8, "k": bytes32([1] * 8)}, {"d": b"", "n": 0, "k": bytes32(range(8))}],
    needs=["n % 8 == 0"],
    uses=["vmovdqu"],
)
task(
    id="reverse_words",
    group="words",
    text="Turn the order of the 16 numbers of d round: the last one comes first. " + WORDS,
    params=[region("d", 16, 4, mut=True)],
    ret=None,
    model=lambda c: (None, {"d": bytes32(words32(c["d"])[::-1])}),
    gen=lambda r: {"d": r.randbytes(64)},
    edges=[{"d": bytes(range(64))}],
    examples=[{"d": bytes32(range(16))}],
    uses=["vmovdqu"],
)
task(
    id="look_up",
    group="words",
    text="Replace each of the n bytes of d by a byte of table: the one whose index is the lower four bits of the byte of d. The caller "
    "guarantees that the two halves of table are the same. n is a multiple of 32 and may be 0. " + WORDS.replace("number", "byte"),
    params=[region("d", "n", mut=True), num("n"), region("table", 32)],
    ret=None,
    model=lambda c: (None, {"d": bytes(c["table"][x & 15] for x in c["d"])}),
    gen=lambda r: (lambda n: {"d": r.randbytes(n), "n": n, "table": r.randbytes(16) * 2})(32 * r.randrange(8)),
    edges=[{"d": bytes(range(256))[-n:] if n else b"", "n": n, "table": bytes(range(200, 216)) * 2} for n in (0, 32, 64, 256)],
    examples=[{"d": bytes(range(32)), "n": 32, "table": b"0123456789abcdef" * 2}, {"d": b"", "n": 0, "table": b"0123456789abcdef" * 2}],
    needs=["n % 32 == 0", "forall i in 0..16: table[i] == table[i + 16]"],
    uses=["vmovdqu"],
)

# ---- a new block beside one that speaks of the same things (D160)


def rol32(x, n):
    return (x << n | x >> 32 - n) % 2**32


def mixed_by(v, k):
    return (rol32(v ^ k, 7) + k) % 2**32


def days_in(y, m):
    return 29 if m == 2 and y % 4 == 0 and (y % 100 != 0 or y % 400 == 0) else 28 if m == 2 else 30 if m in (4, 6, 9, 11) else 31


def gen_date(r):
    y = r.choice([r.randrange(1800, 2500), r.randrange(20) * 100, r.randrange(2**64)])
    return {"y": y, "m": r.choice([2, r.randrange(14)]), "d": r.choice([r.randrange(28, 32), r.randrange(33), r.randrange(2**64)])}


def days_left(c):
    y, m, d = c["y"], c["m"], c["d"]
    return days_in(y, m) - d if 1 <= m <= 12 and 1 <= d <= days_in(y, m) else MAX


def hex_end(c):
    return next((i for i, x in enumerate(c["s"]) if x not in b"0123456789abcdefABCDEF"), c["n"])


def gen_hex_end(r):
    n = length(r)
    s = bytearray(r.choice(b"0123456789abcdefABCDEF") for _ in range(n))
    if n and r.random() < 0.8:
        s[r.randrange(n)] = r.choice(b"/:@G`g\x00\xb0\xff")
    return {"s": bytes(s), "n": n}


task(
    id="mix_list",
    group="shared",
    text="Replace each of the n numbers v of d by the mix of v and k: xor v with k, rotate the result left by 7 bits, and add k, all "
    "with 32 bits. Only the lower 32 bits of k count. n may be 0.",
    params=[region("d", "n", 4, mut=True), num("n"), num("k")],
    ret=None,
    model=lambda c: (None, {"d": bytes32(mixed_by(v, c["k"] % 2**32) for v in words32(c["d"]))}),
    gen=lambda r: (lambda n: {"d": r.randbytes(4 * n), "n": n, "k": r.choice([r.randrange(2**32), r.randrange(2**64)])})(r.randrange(20)),
    edges=[{"d": x * n, "n": n, "k": k} for n in (0, 1, 3) for x in (b"\xff" * 4, b"\x01\x00\x00\x80") for k in (0, 2**32 - 1, MAX, 2**32)],
    examples=[{"d": bytes32([1, 2]), "n": 2, "k": 3}, {"d": b"", "n": 0, "k": 1}],
    shared="mix.tn",
)
task(
    id="hex_end",
    group="shared",
    text="Return the index of the first of the n characters of s that is not a hexadecimal digit (0 to 9, a to f, A to F), or n if "
    "all are. n may be 0.",
    params=[region("s", "n"), num("n")],
    ret="r",
    model=lambda c: (hex_end(c), {}),
    gen=gen_hex_end,
    edges=[{"s": bytes([x]), "n": 1} for x in range(256)] + [{"s": b"", "n": 0}],
    examples=[{"s": b"1fG0", "n": 4}, {"s": b"", "n": 0}],
    shared="hex.tn",
)
task(
    id="days_left",
    group="shared",
    text="y, m and d are a year, a month and a day of the Gregorian calendar, whose leap years are those that 4 divides, without "
    "those that 100 divides, but with those that 400 divides. Return how many days of the month come after this day. If m is not 1 to 12, "
    "or the month has no day d, return 0xffffffffffffffff. All three can be any 64-bit numbers.",
    params=[num("y"), num("m"), num("d")],
    ret="r",
    model=lambda c: (days_left(c), {}),
    gen=gen_date,
    edges=[{"y": y, "m": m, "d": d} for y in (1900, 2000, 2023, 2024) for m in range(14) for d in (0, 1, 28, 29, 30, 31, 32)],
    examples=[{"y": 2024, "m": 2, "d": 27}, {"y": 2023, "m": 2, "d": 29}],
    shared="dates.tn",
)

# ---- the CPU's SHA-256 instructions (D160)

SHA = "Work with the CPU's instructions for SHA-256 (`helper help sha`). The code only has to run on CPUs that have them."


def ror32(x, n):
    return rol32(x, 32 - n)


def two_rounds(c):
    f, e, b, a, h, g, d, cc = words32(c["s"])
    for kw in words32(c["kw"])[:2]:
        t1 = h + (ror32(e, 6) ^ ror32(e, 11) ^ ror32(e, 25)) + (e & f ^ ~e & g) + kw
        t2 = (ror32(a, 2) ^ ror32(a, 13) ^ ror32(a, 22)) + (a & b ^ a & cc ^ b & cc)
        a, b, cc, d, e, f, g, h = (t1 + t2) % 2**32, a, b, cc, (d + t1) % 2**32, e, f, g
    return None, {"s": bytes32([f, e, b, a, h, g, d, cc])}


def next_words(c):
    w = words32(c["w"])
    for t in range(16, 20):
        x, y = w[t - 15], w[t - 2]
        w.append((w[t - 16] + (ror32(x, 7) ^ ror32(x, 18) ^ x >> 3) + w[t - 7] + (ror32(y, 17) ^ ror32(y, 19) ^ y >> 10)) % 2**32)
    return None, {"d": bytes32(w[16:])}


task(
    id="sha_rounds",
    group="sha",
    text="Do two rounds of SHA-256 (FIPS 180-4, 6.2.2, step 3). s holds the working variables in the order f, e, b, a, h, g, d, c, before "
    "and after. kw[0] is the sum of the round constant and the message word for the first round, kw[1] that for the second; kw[2] and "
    "kw[3] do not count. " + SHA,
    params=[region("s", 8, 4, mut=True), region("kw", 4, 4)],
    ret=None,
    model=two_rounds,
    gen=lambda r: {"s": r.randbytes(32), "kw": r.randbytes(16)},
    edges=[{"s": x * 32, "kw": y * 16} for x in (b"\0", b"\xff") for y in (b"\0", b"\xff")],
    examples=[{"s": bytes32([0x9B05688C, 0x510E527F, 0xBB67AE85, 0x6A09E667, 0x5BE0CD19, 0x1F83D9AB, 0xA54FF53A, 0x3C6EF372]), "kw": bytes32([0xA3EC9318, 0x71374491, 0, 0])}],
    uses=["sha256rnds2"],
)
task(
    id="sha_words",
    group="sha",
    text="w holds the 16 words W[0] to W[15] of a block of SHA-256 (FIPS 180-4, 6.2.2, step 1). Store the next four words of the "
    "message schedule, W[16] to W[19], in d. " + SHA,
    params=[region("w", 16, 4), region("d", 4, 4, mut=True)],
    ret=None,
    model=next_words,
    gen=lambda r: {"w": r.randbytes(64), "d": r.randbytes(16)},
    edges=[{"w": b"\xff" * 64, "d": bytes(16)}, {"w": b"\0" * 64, "d": b"\xff" * 16}],
    examples=[{"w": bytes32(range(16)), "d": bytes(16)}],
    uses=["sha256msg1", "sha256msg2"],
)
task(
    id="big_endian",
    group="sha",
    text="Reverse the order of the four bytes in each of the n numbers of d. n is a multiple of 4 and may be 0. Work with 16 bytes at a "
    "time and `pshufb` (`helper help sha`). The code only has to run on CPUs that have the instructions for SHA-256.",
    params=[region("d", "n", 4, mut=True), num("n")],
    ret=None,
    model=lambda c: (None, {"d": bytes32(int.from_bytes(x.to_bytes(4, "little"), "big") for x in words32(c["d"]))}),
    gen=lambda r: (lambda n: {"d": r.randbytes(4 * n), "n": n})(4 * r.randrange(9)),
    edges=[{"d": bytes(range(4 * n)), "n": n} for n in (0, 4, 8, 16)],
    examples=[{"d": bytes(range(16)), "n": 4}, {"d": b"", "n": 0}],
    needs=["n % 4 == 0"],
    uses=["pshufb"],
)

SHA256 = ["sha_rounds", "sha_words", "big_endian"]
SHARED = ["mix_list", "hex_end", "days_left"]
WIDTH16 = ["all_same_16", "find_either_16", "swap_16"]
WIDTH32 = ["all_same_32", "find_either_32", "swap_32"]
WORD_TASKS = ["mix_words", "reverse_words", "look_up"]

# ---- a list whose ranks only the proof needs (D170)


def is_list(head):
    """The seven lines of SPEC.md section 18."""
    return [
        f"{head} == MAX || {head} < n",
        f"{head} != MAX => rank[{head}] != 0",
        f"forall i in 0..n: rank[i] != 0 => {head} != MAX && rank[i] <= rank[{head}]",
        "forall i in 0..n: rank[i] != 0 && next[i] != MAX => next[i] < n && rank[next[i]] < rank[i]",
        "forall i in 0..n: rank[i] != 0 && next[i] != MAX => next[i] < n && rank[next[i]] != 0",
        "forall i in 0..n: forall j in 0..n: rank[i] != 0 && rank[j] != 0 && rank[j] < rank[i] => next[i] != MAX && rank[j] <= rank[next[i]]",
        "forall i in 0..n: forall j in 0..n: rank[i] != 0 && rank[j] == rank[i] => i == j",
    ]


def made_list(r, n, size):
    """next, rank and the nodes in order, for a list of `size` of the n nodes. Links outside the list are junk."""
    order = r.sample(range(n), n)
    nxt, rank = [r.choice([MAX, r.randrange(n), r.randrange(2**64)]) for _ in range(n)], [0] * n
    top = size + r.randrange(5)
    for i in range(size):
        nxt[order[i]] = order[i + 1] if i + 1 < size else MAX
        rank[order[i]] = top + 1 - i
    return {"next": words(*nxt), "rank": words(*rank), "n": n, "head": order[0] if size else MAX}, order


def gen_take(r):
    n = r.randrange(1, 12)
    return made_list(r, n, r.randrange(n + 1))[0]


def gen_put(r):
    n = r.randrange(1, 12)
    size = r.randrange(n)
    c, order = made_list(r, n, size)
    return c | {"a": r.choice([MAX] + order[:size]), "x": r.choice(order[size:])}


def gen_cut(r):
    n = r.randrange(1, 12)
    size = r.randrange(1, n + 1)
    c, order = made_list(r, n, size)
    return c | {"a": r.choice(order[:size])}


def put(c):
    nxt, a, x = unwords(c["next"]), c["a"], c["x"]
    if a == MAX:
        nxt[x] = c["head"]
        return x, {"next": words(*nxt)}
    nxt[x], nxt[a] = nxt[a], x
    return c["head"], {"next": words(*nxt)}


def cut(c):
    nxt, a = unwords(c["next"]), c["a"]
    b = nxt[a]
    if b != MAX:
        nxt[a] = nxt[b]
    return b, {"next": words(*nxt)}


LIST = (
    "A linked list stands in the array next, whose links are indices of nodes: head is the first node, next[i] the node after node i, and "
    "MAX (2^64 - 1) ends the list. head is MAX if the list is empty. The `need` lines say so with a rank for each node, 0 for a node outside "
    "the list (`helper help 18`). "
)
RANKS = " next must have no other change. What the ranks are afterwards is up to you, as long as the given `give` lines hold."
two = {"next": words(1, MAX, 7), "rank": words(2, 1, 0), "n": 3, "head": 0}
none = {"next": words(5, 5, 5), "rank": words(0, 0, 0), "n": 3, "head": MAX}
for name, text, model, gen, more, needs, examples in (
    (
        "list_take",
        "Take the first node out of the list and return the node that is the first one then, or MAX if there is none. If the list is empty, it stays as it is.",
        lambda c: (unwords(c["next"])[c["head"]] if c["head"] != MAX else MAX, {}),
        gen_take,
        [],
        [],
        [two, none],
    ),
    (
        "list_put",
        "Put node x, which is outside the list, into the list after its node a, or in front of all others if a is MAX. Return the node that is the first one then.",
        put,
        gen_put,
        ["a", "x"],
        ["a == MAX || a < n", "a != MAX => rank[a] != 0", "x < n", "rank[x] == 0", "forall i in 0..n: rank[i] < MAX"],
        [two | {"a": 0, "x": 2}, none | {"a": MAX, "x": 1}],
    ),
    (
        "list_cut",
        "a is a node of the list. Take the node after it out of the list and return that node, or MAX if a is the last one. Then the list stays as it is.",
        cut,
        gen_cut,
        ["a"],
        ["a < n", "rank[a] != 0"],
        [two | {"a": 0}, two | {"a": 1}],
    ),
):
    task(
        id=name,
        group="lists",
        text=LIST + text + RANKS,
        params=[region("next", "n", 8, mut=name != "list_take"), num("n"), num("head"), *map(num, more), region("rank", "n", 8, mut=True)],
        ret="r",
        model=model,
        gen=gen,
        edges=[],
        examples=examples,
        needs=is_list("head") + needs,
        gives=is_list("head" if name == "list_cut" else "r"),
        ghost="rank",
    )
