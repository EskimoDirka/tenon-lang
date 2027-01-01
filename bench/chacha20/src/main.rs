//! Compares `programs/chacha20.tn` with the Rust crate `chacha20` 0.9.1: the same bytes, and how fast.
//!
//! usage: chacha20-bench same ROUNDS | time      (built by run.py, which sets CHACHA_S to the output of `tenon build`)
use chacha20::cipher::{KeyIvInit, StreamCipher, StreamCipherSeek};
use chacha20::ChaCha20;
use std::arch::global_asm;
use std::hint::black_box;
use std::time::Instant;

global_asm!(include_str!(env!("CHACHA_S")), options(att_syntax));
extern "sysv64" {
    fn chacha20_xor(data: *mut u8, n: u64, key: *const [u8; 32], ctr: u32, nonce: *const [u8; 12], ks: *mut [u32; 16]);
    fn chacha20_xor_avx2(data: *mut u8, n: u64, key: *const [u8; 32], ctr: u32, nonce: *const [u8; 12], ks: *mut [u32; 64]);
}

#[repr(align(4))]
struct A<X>(X);
fn tenon(d: &mut [u8], key: &[u8; 32], ctr: u32, nonce: &[u8; 12]) {
    let mut ks = [0; 16];
    assert!(ctr as u64 + (d.len() as u64).div_ceil(64) <= 1 << 32);
    unsafe { chacha20_xor(d.as_mut_ptr(), d.len() as u64, &A(*key).0, ctr, &A(*nonce).0, &mut ks) }
}
fn tenon_avx2(d: &mut [u8], key: &[u8; 32], ctr: u32, nonce: &[u8; 12]) {
    let mut ks = [0; 64];
    assert!(is_x86_feature_detected!("avx2") && ctr as u64 + (d.len() as u64).div_ceil(64) <= 1 << 32);
    unsafe { chacha20_xor_avx2(d.as_mut_ptr(), d.len() as u64, &A(*key).0, ctr, &A(*nonce).0, &mut ks) }
}
fn rust(d: &mut [u8], key: &[u8; 32], ctr: u32, nonce: &[u8; 12]) {
    let mut c = ChaCha20::new(key.into(), nonce.into());
    c.seek(ctr as u64 * 64);
    c.apply_keystream(d);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut seed = 1u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 32) as u32
    };
    let mut key = [0; 32];
    let mut nonce = [0; 12];
    if args[1] == "same" {
        let rounds: u32 = args[2].parse().unwrap();
        for _ in 0..rounds {
            key.fill_with(|| next() as u8);
            nonce.fill_with(|| next() as u8);
            let mut a: Vec<u8> = (0..next() % 1500).map(|_| next() as u8).collect();
            let (mut b, mut c) = (a.clone(), a.clone());
            let ctr = next() >> (next() % 32) & 0xffff_ff00;
            tenon(&mut a, &key, ctr, &nonce);
            tenon_avx2(&mut c, &key, ctr, &nonce);
            rust(&mut b, &key, ctr, &nonce);
            assert!(a == b && c == b);
        }
        println!("{rounds} random messages: the same bytes");
        return;
    }
    println!("{:>7} {:>11} {:>11} {:>11} {:>7} {:>7}", "bytes", "Tenon ns", "AVX2 ns", "Rust ns", "ratio", "AVX2");
    for n in [16, 64, 256, 1024, 4096, 65536] {
        let mut d = vec![7; n];
        let count = 40_000_000 / (n + 300);
        let mut best = [f64::MAX; 3];
        // Turn by turn, so that a slow moment hits all.
        for _ in 0..15 {
            for (k, f) in [tenon as fn(&mut [u8], &[u8; 32], u32, &[u8; 12]), tenon_avx2, rust].into_iter().enumerate() {
                let t = Instant::now();
                for _ in 0..count / 10 {
                    f(black_box(&mut d), black_box(&key), 1, black_box(&nonce));
                }
                best[k] = best[k].min(t.elapsed().as_nanos() as f64 / (count / 10) as f64);
            }
        }
        println!("{n:>7} {:>11.1} {:>11.1} {:>11.1} {:>7.2} {:>7.2}", best[0], best[1], best[2], best[0] / best[2], best[1] / best[2]);
    }
}
