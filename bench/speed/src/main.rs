//! Times Tenon routines against Rust, one call at a time through the same C ABI.
//!
//! usage: speed CODE.txt   (lines `name hex`, made by run.py)
use std::arch::global_asm;
use std::collections::HashMap;
use std::hint::black_box;
use std::time::Instant;

type F = unsafe extern "sysv64" fn(u64, u64, u64, u64, u64) -> u64;
const ROUNDS: usize = 25;

mod plain {
    //! What an agent would normally write in Rust.
    use std::slice::{from_raw_parts as s, from_raw_parts_mut as m};
    pub unsafe extern "sysv64" fn copy(d: u64, a: u64, n: u64, _: u64, _: u64) -> u64 {
        m(d as *mut u8, n as usize).copy_from_slice(s(a as *const u8, n as usize));
        0
    }
    pub unsafe extern "sysv64" fn fill(d: u64, n: u64, v: u64, _: u64, _: u64) -> u64 {
        m(d as *mut u16, n as usize).fill(v as u16);
        0
    }
    pub unsafe extern "sysv64" fn find_byte(a: u64, n: u64, v: u64, _: u64, _: u64) -> u64 {
        s(a as *const u8, n as usize).iter().position(|b| *b == v as u8).map_or(n, |i| i as u64)
    }
    pub unsafe extern "sysv64" fn fill_bytes(d: u64, n: u64, v: u64, _: u64, _: u64) -> u64 {
        m(d as *mut u8, n as usize).fill(v as u8);
        0
    }
    pub unsafe extern "sysv64" fn difference(a: u64, b: u64, n: u64, _: u64, _: u64) -> u64 {
        let (a, b) = (s(a as *const u8, n as usize), s(b as *const u8, n as usize));
        a.iter().zip(b).position(|(x, y)| x != y).map_or(n, |i| i as u64)
    }
    pub unsafe extern "sysv64" fn equal(a: u64, b: u64, n: u64, _: u64, _: u64) -> u64 {
        if s(a as *const u8, n as usize) == s(b as *const u8, n as usize) { n } else { 0 }
    }
    pub unsafe extern "sysv64" fn find_crlf(a: u64, n: u64, _: u64, _: u64, _: u64) -> u64 {
        let b = s(a as *const u8, n as usize);
        b.windows(2).position(|w| w == b"\r\n").map_or(u64::MAX, |i| i as u64)
    }
    pub unsafe extern "sysv64" fn reverse(a: u64, n: u64, _: u64, _: u64, _: u64) -> u64 {
        m(a as *mut u8, n as usize).reverse();
        0
    }
    pub unsafe extern "sysv64" fn insert_byte(a: u64, cap: u64, len: u64, pos: u64, v: u64) -> u64 {
        let b = m(a as *mut u8, cap as usize);
        if len >= cap || pos > len {
            return u64::MAX;
        }
        b.copy_within(pos as usize..len as usize, pos as usize + 1);
        b[pos as usize] = v as u8;
        len + 1
    }
    pub unsafe extern "sysv64" fn add192(r: u64, a: u64, b: u64, _: u64, _: u64) -> u64 {
        let (r, a, b) = (&mut *(r as *mut [u64; 3]), &*(a as *const [u64; 3]), &*(b as *const [u64; 3]));
        let mut c = 0u128;
        for i in 0..3 {
            c += a[i] as u128 + b[i] as u128;
            r[i] = c as u64;
            c >>= 64;
        }
        c as u64
    }
}
unsafe extern "sysv64" fn memmem_crate(a: u64, n: u64, _: u64, _: u64, _: u64) -> u64 {
    memchr::memmem::find(std::slice::from_raw_parts(a as *const u8, n as usize), b"\r\n").map_or(u64::MAX, |i| i as u64)
}
/// The fastest common Rust library for finding a byte. It picks AVX2 at run time.
unsafe extern "sysv64" fn memchr_crate(a: u64, n: u64, v: u64, _: u64, _: u64) -> u64 {
    memchr::memchr(v as u8, std::slice::from_raw_parts(a as *const u8, n as usize)).map_or(n, |i| i as u64)
}

// Hand-written, NOT Tenon and NOT proven: what Tenon could run with a few vector instructions.
// Each copies the shape of the proven word version, with a scalar loop for the rest.
global_asm!(
    ".globl v_copy16", "v_copy16:",
    "xor ecx, ecx", "mov r8, rdx", "sub r8, 16", "jb 3f",
    "2:", "movdqu xmm0, [rsi + rcx]", "movdqu [rdi + rcx], xmm0", "add rcx, 16", "cmp rcx, r8", "jbe 2b",
    "3:", "cmp rcx, rdx", "jae 5f",
    "4:", "movzx eax, byte ptr [rsi + rcx]", "mov [rdi + rcx], al", "add rcx, 1", "cmp rcx, rdx", "jb 4b",
    "5:", "ret",
    // `rcx` counts the bytes. Needs the direction flag clear, as the C ABI promises.
    ".globl v_copyrep", "v_copyrep:", "mov rcx, rdx", "rep movsb", "ret",
    ".globl v_fillrep", "v_fillrep:", "mov rcx, rsi", "mov eax, edx", "rep stosb", "ret",
    ".globl v_copy32x2", "v_copy32x2:",
    "xor ecx, ecx", "mov r8, rdx", "sub r8, 64", "jb 3f",
    "2:", "vmovdqu ymm0, [rsi + rcx]", "vmovdqu ymm1, [rsi + rcx + 32]",
    "vmovdqu [rdi + rcx], ymm0", "vmovdqu [rdi + rcx + 32], ymm1", "add rcx, 64", "cmp rcx, r8", "jbe 2b", "vzeroupper",
    "3:", "mov r8, rdx", "sub r8, 8", "jb 6f", "cmp rcx, r8", "ja 6f",
    "7:", "mov rax, [rsi + rcx]", "mov [rdi + rcx], rax", "add rcx, 8", "cmp rcx, r8", "jbe 7b",
    "6:", "cmp rcx, rdx", "jae 5f",
    "4:", "movzx eax, byte ptr [rsi + rcx]", "mov [rdi + rcx], al", "add rcx, 1", "cmp rcx, rdx", "jb 4b",
    "5:", "ret",
    ".globl v_find16", "v_find16:",
    "xor eax, eax", "mov r8, rsi", "sub r8, 16", "jb 3f",
    "movzx ecx, dl", "mov r9, 0x0101010101010101", "imul rcx, r9", "movq xmm1, rcx", "punpcklqdq xmm1, xmm1",
    "2:", "movdqu xmm0, [rdi + rax]", "pcmpeqb xmm0, xmm1", "pmovmskb ecx, xmm0", "test ecx, ecx", "jne 6f",
    "add rax, 16", "cmp rax, r8", "jbe 2b",
    "3:", "cmp rax, rsi", "jae 5f",
    "4:", "cmp byte ptr [rdi + rax], dl", "je 5f", "add rax, 1", "cmp rax, rsi", "jb 4b",
    "5:", "ret",
    "6:", "bsf ecx, ecx", "add rax, rcx", "ret",
    ".globl v_find32", "v_find32:",
    "xor eax, eax", "mov r8, rsi", "sub r8, 32", "jb 3f",
    "movzx ecx, dl", "vmovd xmm1, ecx", "vpbroadcastb ymm1, xmm1",
    "2:", "vpcmpeqb ymm0, ymm1, [rdi + rax]", "vpmovmskb ecx, ymm0", "test ecx, ecx", "jne 6f",
    "add rax, 32", "cmp rax, r8", "jbe 2b", "vzeroupper",
    "3:", "cmp rax, rsi", "jae 5f",
    "4:", "cmp byte ptr [rdi + rax], dl", "je 5f", "add rax, 1", "cmp rax, rsi", "jb 4b",
    "5:", "ret",
    "6:", "tzcnt ecx, ecx", "add rax, rcx", "vzeroupper", "ret",
);
extern "sysv64" {
    fn v_copy16(a: u64, b: u64, c: u64, d: u64, e: u64) -> u64;
    fn v_copyrep(a: u64, b: u64, c: u64, d: u64, e: u64) -> u64;
    fn v_fillrep(a: u64, b: u64, c: u64, d: u64, e: u64) -> u64;
    fn v_copy32x2(a: u64, b: u64, c: u64, d: u64, e: u64) -> u64;
    fn v_find16(a: u64, b: u64, c: u64, d: u64, e: u64) -> u64;
    fn v_find32(a: u64, b: u64, c: u64, d: u64, e: u64) -> u64;
}

fn load(hex: &str) -> F {
    let code: Vec<u8> = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect();
    unsafe {
        let len = code.len().next_multiple_of(4096);
        let (rw, rx) = (libc::PROT_READ | libc::PROT_WRITE, libc::PROT_READ | libc::PROT_EXEC);
        let p = libc::mmap(std::ptr::null_mut(), len, rw, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0) as *mut u8;
        assert!(p as isize != -1);
        std::ptr::copy_nonoverlapping(code.as_ptr(), p, code.len());
        assert_eq!(libc::mprotect(p as _, len, rx), 0);
        std::mem::transmute(p)
    }
}

/// Nanoseconds per call, best of a few batches.
fn time(f: F, a: [u64; 5], calls: u32) -> f64 {
    let t = Instant::now();
    for _ in 0..calls {
        let [a, b, c, d, e] = black_box(a);
        black_box(unsafe { black_box(f)(a, b, c, d, e) });
    }
    t.elapsed().as_nanos() as f64 / calls as f64
}

fn main() {
    let text = std::fs::read_to_string(std::env::args().nth(1).expect("code file")).unwrap();
    let tn: HashMap<&str, F> = text.lines().map(|l| l.split_once(' ').unwrap()).map(|(n, h)| (n, load(h))).collect();
    let t = |n: &str| tn[n];
    // Buffers start on a 64-byte line, plus SKEW bytes, because that changes the times of wide copies.
    let skew = std::env::var("SKEW").map_or(0, |x| x.parse().expect("SKEW is a number up to 63"));
    let mut both = vec![0u8; (1 << 17) + 192];
    let at = both.as_ptr().align_offset(64) + skew;
    let (src, dst) = both[at..].split_at_mut((1 << 16) + 64);
    let src = &mut src[..1 << 16];
    let (s, d) = (src.as_mut_ptr() as u64, dst.as_mut_ptr() as u64);
    // Rust's `&[u16]` and `&[u64]` must be aligned, so these routines are left out otherwise.
    let typed = skew % 8 == 0;
    // SIZES names others, such as `200,500,700`.
    let sizes = std::env::var("SIZES").unwrap_or("8,32,100,1000,16384".into());
    let sizes: Vec<u64> = sizes.split(',').map(|x| x.parse().expect("SIZES is a list of numbers")).collect();
    assert!(sizes.iter().all(|n| (1..=1 << 15).contains(n)), "SIZES must be from 1 to 32768, or they do not fit the buffers");
    let mut copy: Vec<(&str, F)> = vec![
        ("rust", plain::copy), ("tenon bytes", t("copy")), ("tenon words", t("copy_words")),
        ("tenon 16/pass", t("copy_words2")), ("tenon 32/pass", t("copy_words4")), ("tenon library", t("lib_copy_bytes")),
        ("sse2 sketch", v_copy16), ("rep sketch", v_copyrep),
    ];
    let mut find: Vec<(&str, F)> = vec![
        ("rust", plain::find_byte), ("rust memchr", memchr_crate), ("tenon bytes", t("find_byte")),
        ("tenon words", t("find_byte_words")), ("tenon library", t("lib_find_byte")), ("sse2 sketch", v_find16),
    ];
    if is_x86_feature_detected!("avx2") {
        copy.push(("avx2 sketch", v_copy32x2));
        find.push(("avx2 sketch", v_find32));
        copy.push(("tenon library avx2", t("lib_copy_bytes_avx2")));
        find.push(("tenon library avx2", t("lib_find_byte_avx2")));
    }
    let mut jobs: Vec<(&str, u64, Vec<(&str, F)>, [u64; 5])> = vec![];
    for n in sizes {
        jobs.push(("copy", n, copy.clone(), [d, s, n, 0, 0]));
        jobs.push(("find_byte", n, find.clone(), [s, n, b'y' as u64, 0, 0]));
        if typed {
            jobs.push(("fill", n / 2, vec![("rust", plain::fill), ("tenon", t("fill"))], [d, n / 2, 7, 0, 0]));
        }
        let mut fill: Vec<(&str, F)> = vec![("rust", plain::fill_bytes), ("tenon library", t("lib_fill_bytes")), ("rep sketch", v_fillrep)];
        let mut differ: Vec<(&str, F)> = vec![("rust", plain::difference), ("rust ==", plain::equal), ("tenon library", t("lib_find_difference"))];
        if is_x86_feature_detected!("avx2") {
            fill.push(("tenon library avx2", t("lib_fill_bytes_avx2")));
            differ.push(("tenon library avx2", t("lib_find_difference_avx2")));
        }
        jobs.push(("fill_bytes", n, fill, [d, n, 7, 0, 0]));
        // Equal data, so every version reads all of it.
        jobs.push(("difference", n, differ, [s, s + (1 << 15), n, 0, 0]));
        jobs.push(("find_crlf", n, vec![("rust", plain::find_crlf), ("rust memmem", memmem_crate), ("tenon", t("find_crlf")), ("tenon library", t("lib_find_crlf"))], [s, n, 0, 0, 0]));
        jobs.push(("reverse", n, vec![("rust", plain::reverse), ("tenon", t("reverse")), ("tenon library", t("lib_reverse_bytes"))], [d, n, 0, 0, 0]));
        // Shifts n - 1 bytes by one place.
        jobs.push(("insert_byte", n, vec![("rust", plain::insert_byte), ("tenon", t("insert_byte")), ("tenon library", t("lib_insert_byte"))], [d, n, n - 1, 0, 9]));
    }
    if typed {
        jobs.push(("add192", 24, vec![("rust", plain::add192), ("tenon", t("add192"))], [d, s, s + 24, 0, 0]));
    }

    // ONLY names some of the routines, such as `copy,fill_bytes`.
    if let Ok(only) = std::env::var("ONLY") {
        jobs.retain(|j| only.split(',').any(|o| o == j.0));
    }
    // Same answers first: same result and same bytes for every version of a routine.
    for (name, n, fs, a) in &jobs {
        let mut want = None;
        for (who, f) in fs {
            unsafe {
                for (i, x) in std::slice::from_raw_parts_mut(s as *mut u8, 1 << 16).iter_mut().enumerate() {
                    *x = if *name == "copy" || *name == "add192" { (i * 7 % 251) as u8 } else { b'x' };
                }
                for (i, x) in std::slice::from_raw_parts_mut(d as *mut u8, 1 << 16).iter_mut().enumerate() {
                    *x = (i % 253) as u8;
                }
                // `ret` of a routine without a result is not compared.
                let r = f(a[0], a[1], a[2], a[3], a[4]);
                let r = if ["copy", "fill", "fill_bytes", "reverse"].contains(name) { 0 } else { r };
                let got = (r, std::slice::from_raw_parts(d as *const u8, 1 << 16).to_vec());
                match &want {
                    None => want = Some(got),
                    Some(w) => assert!(*w == got, "{who} differs on {name} {n}"),
                }
            }
        }
    }
    src.fill(b'x');
    for (name, n, fs, a) in &jobs {
        let calls = (40_000 / (n / 4 + 4)).max(20) as u32;
        let mut best = vec![f64::MAX; fs.len()];
        for round in 0..ROUNDS {
            for k in 0..fs.len() {
                let k = (k + round) % fs.len();
                best[k] = best[k].min(time(fs[k].1, *a, calls));
            }
        }
        for ((who, _), ns) in fs.iter().zip(&best) {
            println!("{name}\t{n}\t{who}\t{ns:.2}\t{:.2}", ns / best[0]);
        }
    }
}
