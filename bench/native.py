"""Run machine code on this CPU against a task's reference model.

Each region sits against an unmapped page, once with its end there and once
with its start, so an access one byte too far crashes instead of going unseen.
The code runs in a child process with a time limit.

usage: python3 native.py (a child of `run_cases`, not for direct use)
"""
import ctypes
import mmap
import pickle
import subprocess
import sys

PAGE = 4096
# Saves the callee-saved registers, loads the six argument registers from [rdi],
# fills others with junk, calls rsi and restores. Source: trampoline.asm.
TRAMPOLINE = bytes.fromhex("535541544155415641574883ec08488934244989fb498b3b498b7308498b5310498b4b184d8b43204d8b4b2848b83c3c3c3c3c3c3c3c49ba6b6b6b6b6b6b6b6b4f8d1c124a8d5c10014a8d6c5003ff1424fc4883c408415f415e415d415c5d5bc3")
LIMIT_S = 20


def run_cases(task, target, cases, show=False):
    """`target` is ("bytes", code) or ("so", path, symbol).

    Returns None, or a dict about the first case that crashes or differs from the
    model. With `show`, returns what the first case really does, without judging it.
    """
    job = pickle.dumps((task.id, target, cases, show))
    try:
        r = subprocess.run([sys.executable, __file__], input=job, capture_output=True, timeout=LIMIT_S)
    except subprocess.TimeoutExpired as e:
        at = (e.stdout or b"").count(b".")
        return {"kind": "timeout", "case": cases[(at - 1) // 2]}
    marks, _, tail = r.stdout.partition(b"\n")
    at = marks.count(b".")
    if r.returncode < 0:
        kind = {11: "out of bounds or bad memory access", 7: "bad memory access", 4: "illegal instruction", 6: "abort or panic"}
        return {"kind": kind.get(-r.returncode, f"signal {-r.returncode}"), "case": cases[(at - 1) // 2]}
    if r.returncode:
        raise RuntimeError(r.stderr.decode()[-2000:])
    return pickle.loads(tail)


def child():
    from tasks import TASKS

    task_id, target, cases, show = pickle.loads(sys.stdin.buffer.read())
    task = TASKS[task_id]
    libc = ctypes.CDLL(None, use_errno=True)

    def executable(code):
        m = mmap.mmap(-1, (len(code) // PAGE + 1) * PAGE, prot=mmap.PROT_READ | mmap.PROT_WRITE)
        m.write(code)
        at = ctypes.addressof(ctypes.c_char.from_buffer(m))
        assert libc.mprotect(ctypes.c_void_p(at), len(m), mmap.PROT_READ | mmap.PROT_EXEC) == 0
        return m, at

    keep, tramp = executable(TRAMPOLINE)
    call = ctypes.CFUNCTYPE(ctypes.c_uint64, ctypes.c_void_p, ctypes.c_uint64)(tramp)
    if target[0] == "bytes":
        keep2, entry = executable(target[1])
    else:
        lib = ctypes.CDLL(target[1])
        entry = ctypes.cast(getattr(lib, target[2]), ctypes.c_void_p).value

    # One arena per region: guard page, room, guard page.
    most = {p.name: max(len(c[p.name]) for c in cases) for p in task.params if p.elem}
    arena = {}
    for name, size in most.items():
        room = (size // PAGE + 1) * PAGE
        m = mmap.mmap(-1, room + 2 * PAGE, prot=mmap.PROT_READ | mmap.PROT_WRITE)
        at = ctypes.addressof(ctypes.c_char.from_buffer(m))
        for guard in (at, at + PAGE + room):
            assert libc.mprotect(ctypes.c_void_p(guard), PAGE, 0) == 0
        arena[name] = (m, at + PAGE, room)

    out = sys.stdout.buffer
    for c in cases:
        want_ret, want = task.model(c)
        for at_end in (True, False):
            out.write(b".")
            out.flush()
            regs = (ctypes.c_uint64 * 6)(*[0x5A5A5A5A5A5A5A5A] * 6)
            where = {}
            for i, p in enumerate(task.params):
                if p.elem:
                    data = c[p.name]
                    _, base, room = arena[p.name]
                    ctypes.memset(base, 0xA5, room)
                    where[p.name] = off = room - len(data) if at_end else 0
                    ctypes.memmove(base + off, data, len(data))
                    regs[i] = base + off
                elif p.bits == 64:
                    regs[i] = c[p.name]
                else:  # junk above a narrow number, as the ABI allows
                    regs[i] = 0x5A5A5A5A5A5A5A5A >> p.bits << p.bits | c[p.name]
            ret = call(regs, entry)
            if task.points:  # an address as the model has it: an element's index, or MAX for null
                p = next(p for p in task.params if p.name == task.points)
                first = arena[p.name][1] + where[p.name]
                ret = 2**64 - 1 if ret == 0 else (ret - first) // p.elem if (ret - first) % p.elem == 0 else f"address {ret - first} bytes from {p.name}"
            if show:
                after = {n: ctypes.string_at(arena[n][1] + where[n], len(c[n])) for n in want}
                out.write(b"\n" + pickle.dumps({"kind": "result", "return": ret if task.ret else None, "after": after}))
                out.flush()
                return
            problem = None
            if task.ret and ret != want_ret:
                problem = {"what": "return value", "got": ret, "want": want_ret}
            for p in task.params:
                if not p.elem or problem or p.name == task.ghost:
                    continue
                _, base, room = arena[p.name]
                off, n = where[p.name], len(c[p.name])
                all_ = ctypes.string_at(base, room)
                got, right = all_[off : off + n], want.get(p.name, c[p.name])
                if got != right:
                    problem = {"what": f"{p.name} afterwards", "got": got, "want": right}
                elif all_[:off].strip(b"\xa5") or all_[off + n :].strip(b"\xa5"):
                    problem = {"what": f"memory outside {p.name}", "got": "changed", "want": "unchanged"}
            if problem:
                out.write(b"\n" + pickle.dumps({"kind": "wrong", "case": c, **problem}))
                out.flush()
                return
    out.write(b"\n" + pickle.dumps(None))


if __name__ == "__main__":
    child()
