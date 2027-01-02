//! Runs assembled code on this CPU, in a child process, with each region
//! placed against an unmapped page.
//!
//! TRUSTED when its results are used as evidence.
use crate::contract::{points_into, regions};
use crate::calls::Callees;
use crate::encode::{image, link};
use crate::interp::Input;
use crate::syntax::*;
use std::ptr::null_mut;

/// Register file handed to and from the machine. Index 4 (rsp) is unused.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Regs {
    pub r: [u64; 16],
    pub flags: u64,
    pub x: [u128; 16],
}

std::arch::global_asm!(
    // tenon_enter(regs: rdi, code: rsi)
    ".globl tenon_enter",
    "tenon_enter:",
    "push rbx; push rbp; push r12; push r13; push r14; push r15",
    "push rdi",
    "push rsi",
    "push qword ptr [rdi + 128]",
    "popfq",
    // `x` starts at byte 144, because it is aligned to 16.
    "movdqu xmm0, [rdi + 144]; movdqu xmm1, [rdi + 160]; movdqu xmm2, [rdi + 176]; movdqu xmm3, [rdi + 192]; movdqu xmm4, [rdi + 208]; movdqu xmm5, [rdi + 224]; movdqu xmm6, [rdi + 240]; movdqu xmm7, [rdi + 256]; movdqu xmm8, [rdi + 272]; movdqu xmm9, [rdi + 288]; movdqu xmm10, [rdi + 304]; movdqu xmm11, [rdi + 320]; movdqu xmm12, [rdi + 336]; movdqu xmm13, [rdi + 352]; movdqu xmm14, [rdi + 368]; movdqu xmm15, [rdi + 384]",
    "mov rax, [rdi]; mov rcx, [rdi + 8]; mov rdx, [rdi + 16]; mov rbx, [rdi + 24]",
    "mov rbp, [rdi + 40]; mov rsi, [rdi + 48]; mov r8, [rdi + 64]; mov r9, [rdi + 72]",
    "mov r10, [rdi + 80]; mov r11, [rdi + 88]; mov r12, [rdi + 96]; mov r13, [rdi + 104]",
    "mov r14, [rdi + 112]; mov r15, [rdi + 120]; mov rdi, [rdi + 56]",
    "call [rsp]",
    "pushfq",
    "push rdi",
    "mov rdi, [rsp + 24]",
    "movdqu [rdi + 144], xmm0; movdqu [rdi + 160], xmm1; movdqu [rdi + 176], xmm2; movdqu [rdi + 192], xmm3; movdqu [rdi + 208], xmm4; movdqu [rdi + 224], xmm5; movdqu [rdi + 240], xmm6; movdqu [rdi + 256], xmm7; movdqu [rdi + 272], xmm8; movdqu [rdi + 288], xmm9; movdqu [rdi + 304], xmm10; movdqu [rdi + 320], xmm11; movdqu [rdi + 336], xmm12; movdqu [rdi + 352], xmm13; movdqu [rdi + 368], xmm14; movdqu [rdi + 384], xmm15",
    "mov [rdi], rax; mov [rdi + 8], rcx; mov [rdi + 16], rdx; mov [rdi + 24], rbx",
    "mov [rdi + 40], rbp; mov [rdi + 48], rsi; mov [rdi + 64], r8; mov [rdi + 72], r9",
    "mov [rdi + 80], r10; mov [rdi + 88], r11; mov [rdi + 96], r12; mov [rdi + 104], r13",
    "mov [rdi + 112], r14; mov [rdi + 120], r15",
    "pop rax; mov [rdi + 56], rax",
    "pop rax; mov [rdi + 128], rax",
    "add rsp, 16",
    "pop r15; pop r14; pop r13; pop r12; pop rbp; pop rbx",
    "cld",
    "ret",
);
extern "C" {
    fn tenon_enter(regs: *mut Regs, code: *const u8);
}

const PAGE: usize = 4096;
const LIMIT_S: libc::time_t = 2;

/// A private mapping, unmapped on drop.
pub struct Map {
    p: *mut u8,
    len: usize,
}
impl Map {
    fn new(len: usize, prot: i32, kind: i32) -> Map {
        let p = unsafe { libc::mmap(null_mut(), len, prot, kind | libc::MAP_ANONYMOUS, -1, 0) };
        assert!(p != libc::MAP_FAILED, "mmap failed");
        Map { p: p as *mut u8, len }
    }
    pub fn ptr(&self) -> *mut u8 {
        self.p
    }
    /// Writable first, then executable, never both.
    pub fn code(bytes: &[u8]) -> Map {
        let m = Map::new(bytes.len().next_multiple_of(PAGE), libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE);
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), m.p, bytes.len());
            assert_eq!(libc::mprotect(m.p as _, m.len, libc::PROT_READ | libc::PROT_EXEC), 0);
        }
        m
    }
}
impl Drop for Map {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.p as _, self.len) };
    }
}

/// Region bytes between two unmapped pages, touching the one after (`end`) or before.
struct Guarded {
    map: Map,
    at: usize,
    len: usize,
}
impl Guarded {
    fn new(bytes: &[u8], end: bool) -> Guarded {
        let body = bytes.len().next_multiple_of(PAGE);
        let map = Map::new(body + 2 * PAGE, libc::PROT_NONE, libc::MAP_SHARED);
        let at = if end { PAGE + body - bytes.len() } else { PAGE };
        unsafe {
            if body > 0 {
                let ok = libc::mprotect(map.p.add(PAGE) as _, body, libc::PROT_READ | libc::PROT_WRITE);
                assert_eq!(ok, 0);
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), map.p.add(at), bytes.len());
        }
        Guarded { map, at, len: bytes.len() }
    }
    fn protect(&self) {
        if self.len > 0 {
            let n = self.len.next_multiple_of(PAGE);
            unsafe { assert_eq!(libc::mprotect(self.map.p.add(PAGE) as _, n, libc::PROT_READ), 0) };
        }
    }
    fn addr(&self) -> u64 {
        self.map.p as u64 + self.at as u64
    }
    fn bytes(&self) -> Vec<u8> {
        unsafe { std::slice::from_raw_parts(self.map.p.add(self.at), self.len).to_vec() }
    }
}

/// Call code in this process. Safe only for code that touches valid memory.
///
/// # Safety
/// `code` must be executable, end in `ret`, and touch only valid memory.
pub unsafe fn call(regs: &mut Regs, code: *const u8) {
    tenon_enter(regs, code)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Ret { before: Regs, after: Regs, mem: Vec<Vec<u8>> },
    /// Killed by this signal: 11 is a bad memory access, 27 is running too long.
    Signal(i32),
}

/// An output as contract lines see it. None if it should be a pointer and leads nowhere.
pub fn output(b: &Block, before: &Regs, after: &Regs, o: &Bind) -> Option<u64> {
    let v = after.r[o.reg.0 as usize];
    let rs = regions(b);
    let Some(k) = points_into(&rs, &o.ty) else { return Some(v & crate::term::mask(o.reg.1)) };
    let start = before.r[b.ins.iter().find(|x| x.name == rs[k].name)?.reg.0 as usize];
    let size = rs[k].elem as u64;
    match v.checked_sub(start) {
        _ if v == 0 => Some(u64::MAX),
        Some(off) if off % size == 0 => Some(off / size),
        _ => None,
    }
}

/// Ask the system again, for up to 5 s, while it is only short of processes or memory.
pub fn patient<X>(mut f: impl FnMut() -> std::io::Result<X>) -> std::io::Result<X> {
    for _ in 0..50 {
        match f() {
            Err(e) if matches!(e.raw_os_error(), Some(libc::EAGAIN | libc::ENOMEM)) => {}
            x => return x,
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    f()
}

pub fn run(b: &Block, callees: &Callees, input: &Input, end: bool) -> Outcome {
    assert!(b.ins.iter().all(|x| !crate::model::is_log(x.reg.0)), "this block needs a device");
    let code = Map::code(&image(&link(b, callees)));
    let rs = regions(b);
    let mem: Vec<Guarded> = input.mem.iter().map(|m| Guarded::new(m, end)).collect();
    let mut rng = crate::interp::Rng(7);
    let mut regs = Regs { r: [0; 16].map(|_: u64| rng.next()), flags: 0x202, x: [0; 16].map(|_: u64| (rng.next() as u128) << 64 | rng.next() as u128) };
    let (mut p, mut n) = (0, 0);
    for x in &b.ins {
        if x.reg.0 >= crate::model::GHOSTS {
            p += 1;
            continue;
        }
        let r = &mut regs.r[x.reg.0 as usize];
        match &x.ty {
            Ty::Int(w) => {
                *r = *r & !crate::term::mask(*w) | input.ints[n].1;
                n += 1;
            }
            Ty::Region { .. } => {
                *r = mem[p].addr();
                if !rs[p].mutable {
                    mem[p].protect();
                }
                p += 1;
            }
            Ty::Ptr(_) => {
                let k = points_into(&rs, &x.ty).expect("`resolve` finds the region");
                *r = match input.ints[n].1 {
                    u64::MAX => 0,
                    i => mem[k].addr() + i * rs[k].elem as u64,
                };
                n += 1;
            }
        }
    }
    regs.r[4] = 0;
    let shared = Map::new(PAGE, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED);
    let slot = shared.p as *mut Regs;
    unsafe {
        slot.write(regs);
        let pid = patient(|| match libc::fork() {
            -1 => Err(std::io::Error::last_os_error()),
            pid => Ok(pid),
        })
        .unwrap_or_else(|e| panic!("fork failed: {e}"));
        if pid == 0 {
            for s in [libc::SIGSEGV, libc::SIGBUS, libc::SIGPROF, libc::SIGILL] {
                libc::signal(s, libc::SIG_DFL);
            }
            let limit = libc::itimerval { it_interval: libc::timeval { tv_sec: 0, tv_usec: 0 }, it_value: libc::timeval { tv_sec: LIMIT_S, tv_usec: 0 } };
            // By processor time, so that a busy machine does not end a run.
            libc::setitimer(libc::ITIMER_PROF, &limit, null_mut());
            tenon_enter(slot, code.p);
            libc::_exit(0);
        }
        let mut st = 0;
        assert_eq!(libc::waitpid(pid, &mut st, 0), pid);
        if libc::WIFSIGNALED(st) {
            return Outcome::Signal(libc::WTERMSIG(st));
        }
        Outcome::Ret { before: regs, after: slot.read(), mem: mem.iter().map(|m| m.bytes()).collect() }
    }
}
