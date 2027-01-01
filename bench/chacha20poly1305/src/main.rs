//! Compares `programs/chacha20.tn` with the Rust crates `poly1305` and `chacha20poly1305`: the same results, and how fast.
//!
//! usage: aead-bench same ROUNDS | time      (built by run.py, which sets TENON_S to the output of `tenon build`)
use chacha20poly1305::{AeadInPlace, ChaCha20Poly1305, KeyInit};
use poly1305::Poly1305;
use std::arch::global_asm;
use std::hint::black_box;
use std::time::Instant;

global_asm!(include_str!(env!("TENON_S")), options(att_syntax));
extern "sysv64" {
    fn poly1305(tag: *mut [u8; 16], m: *const u8, len: u64, key: *const [u8; 32]);
    fn chacha20_poly1305_seal(data: *mut u8, size: u64, aad: *const u8, alen: u64, key: *const Key, work: *mut [u32; 16]);
    fn chacha20_poly1305_open(data: *mut u8, size: u64, aad: *const u8, alen: u64, key: *const Key, work: *mut [u32; 16]) -> u64;
    fn chacha20_poly1305_seal_avx2(data: *mut u8, size: u64, aad: *const u8, alen: u64, key: *const Key, work: *mut [u32; 64]);
    fn chacha20_poly1305_open_avx2(data: *mut u8, size: u64, aad: *const u8, alen: u64, key: *const Key, work: *mut [u32; 64]) -> u64;
}
/// 32 bytes of key and 12 of nonce.
#[repr(C, align(4))]
struct Key([u8; 44]);

/// Each works on a message with room for the tag after it, and says whether the tag was right.
type Work = fn(&mut [u8], &[u8], &Key) -> bool;

fn tenon_tag(d: &mut [u8], _: &[u8], key: &Key) -> bool {
    let (m, tag) = d.split_at_mut(d.len() - 16);
    unsafe { poly1305(tag.as_mut_ptr().cast(), m.as_ptr(), m.len() as u64, key.0.as_ptr().cast()) };
    true
}
fn rust_tag(d: &mut [u8], _: &[u8], key: &Key) -> bool {
    let (m, tag) = d.split_at_mut(d.len() - 16);
    tag.copy_from_slice(&Poly1305::new(key.0[..32].into()).compute_unpadded(m));
    true
}
fn tenon_seal(d: &mut [u8], aad: &[u8], key: &Key) -> bool {
    let mut work = [0; 16];
    unsafe { chacha20_poly1305_seal(d.as_mut_ptr(), d.len() as u64, aad.as_ptr(), aad.len() as u64, key, &mut work) };
    true
}
fn avx2_seal(d: &mut [u8], aad: &[u8], key: &Key) -> bool {
    let mut work = [0; 64];
    unsafe { chacha20_poly1305_seal_avx2(d.as_mut_ptr(), d.len() as u64, aad.as_ptr(), aad.len() as u64, key, &mut work) };
    true
}
fn rust_seal(d: &mut [u8], aad: &[u8], key: &Key) -> bool {
    let (m, tag) = d.split_at_mut(d.len() - 16);
    tag.copy_from_slice(&ChaCha20Poly1305::new(key.0[..32].into()).encrypt_in_place_detached(key.0[32..].into(), aad, m).unwrap());
    true
}
fn tenon_open(d: &mut [u8], aad: &[u8], key: &Key) -> bool {
    let mut work = [0; 16];
    unsafe { chacha20_poly1305_open(d.as_mut_ptr(), d.len() as u64, aad.as_ptr(), aad.len() as u64, key, &mut work) == 1 }
}
fn avx2_open(d: &mut [u8], aad: &[u8], key: &Key) -> bool {
    let mut work = [0; 64];
    unsafe { chacha20_poly1305_open_avx2(d.as_mut_ptr(), d.len() as u64, aad.as_ptr(), aad.len() as u64, key, &mut work) == 1 }
}
fn rust_open(d: &mut [u8], aad: &[u8], key: &Key) -> bool {
    let (m, tag) = d.split_at_mut(d.len() - 16);
    ChaCha20Poly1305::new(key.0[..32].into()).decrypt_in_place_detached(key.0[32..].into(), aad, m, (&*tag).into()).is_ok()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    assert!(is_x86_feature_detected!("avx2"));
    let mut seed = 1u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 32) as u32
    };
    let mut key = Key([0; 44]);
    if args[1] == "same" {
        let rounds: u32 = args[2].parse().unwrap();
        for _ in 0..rounds {
            // Runs of 0 and of 255 are where carries go far.
            let kind = next() % 4;
            let mut byte = || match kind {
                0 => 0xff,
                1 => (next() % 2 * 255) as u8,
                _ => next() as u8,
            };
            key.0.fill_with(&mut byte);
            let (n, a) = ((byte() as usize) * 5 + byte() as usize % 17, byte() as usize % 70);
            let m: Vec<u8> = (0..n + 16).map(|_| byte()).collect();
            let aad: Vec<u8> = (0..a).map(|_| byte()).collect();
            let both = |f: Work, g: Work, m: &[u8]| {
                let (mut x, mut y) = (m.to_vec(), m.to_vec());
                let (p, q) = (f(&mut x, &aad, &key), g(&mut y, &aad, &key));
                assert!(p == q && (!p || x == y), "{:?} {m:?} {aad:?}", key.0);
                x
            };
            both(tenon_tag, rust_tag, &m);
            let sealed = both(tenon_seal, rust_seal, &m);
            both(avx2_seal, rust_seal, &m);
            both(avx2_open, rust_open, &sealed);
            both(avx2_open, rust_open, &m);
            both(tenon_open, rust_open, &sealed);
            both(tenon_open, rust_open, &m);
        }
        println!("{rounds} random messages: the same results");
        return;
    }
    let all: [(&str, Work, Work, Work); 3] = [("tag", tenon_tag, tenon_tag, rust_tag), ("seal", tenon_seal, avx2_seal, rust_seal), ("open", tenon_open, avx2_open, rust_open)];
    println!("{:>5} {:>7} {:>11} {:>11} {:>11} {:>7} {:>7}", "what", "bytes", "Tenon ns", "AVX2 ns", "Rust ns", "ratio", "AVX2");
    for (name, tenon, avx2, rust) in all {
        for n in [16, 64, 256, 1024, 4096, 65536] {
            let mut m = vec![7; n + 16];
            rust_seal(&mut m, &[1; 13], &key);
            let (sealed, count) = (m.clone(), 10_000_000 / (n + 300));
            let mut best = [f64::MAX; 3];
            // Turn by turn, so that a slow moment hits all. The copy is the same work for all.
            for _ in 0..15 {
                for (k, f) in [tenon, avx2, rust].into_iter().enumerate() {
                    let t = Instant::now();
                    for _ in 0..count {
                        m.copy_from_slice(&sealed);
                        assert!(black_box(f)(black_box(&mut m), black_box(&[1; 13]), black_box(&key)));
                    }
                    best[k] = best[k].min(t.elapsed().as_nanos() as f64 / count as f64);
                }
            }
            println!("{name:>5} {n:>7} {:>11.1} {:>11.1} {:>11.1} {:>7.2} {:>7.2}", best[0], best[1], best[2], best[0] / best[2], best[1] / best[2]);
        }
    }
}
