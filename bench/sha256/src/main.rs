//! Compares `programs/sha256.tn` with the Rust crate `sha2`: the same results, and how fast.
//!
//! usage: sha256-bench same ROUNDS | time      (built by run.py, which sets TENON_S to the output of `tenon build`)
use sha2::{Digest, Sha256};
use std::arch::global_asm;
use std::hint::black_box;
use std::mem::MaybeUninit;
use std::time::Instant;

global_asm!(include_str!(env!("TENON_S")), options(att_syntax));
extern "sysv64" {
    fn sha256(data: *const u8, n: u64, out: *mut [u8; 32], work: *mut [u32; 136]);
    fn sha256_sha(data: *const u8, n: u64, out: *mut [u8; 32], work: *mut [u32; 136]);
}
/// At a multiple of 16 bytes, as evidence/sha256/README.md advises.
#[repr(C, align(16))]
struct Work([u32; 136]);
fn tenon(m: &[u8]) -> [u8; 32] {
    // Both blocks write `work` before they read it, so nobody has to clear it first.
    let (mut out, mut work) = ([0; 32], MaybeUninit::<Work>::uninit());
    // Each version beside the crate with the same instructions. `main` asks the CPU.
    let hash = if cfg!(sha2_backend = "soft") { sha256 } else { sha256_sha };
    unsafe { hash(m.as_ptr(), m.len() as u64, &mut out, work.as_mut_ptr().cast()) };
    out
}
fn rust(m: &[u8]) -> [u8; 32] {
    Sha256::digest(m).into()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if cfg!(not(sha2_backend = "soft")) && !std::is_x86_feature_detected!("sha") {
        return println!("this CPU has no SHA instructions");
    }
    let mut seed = 1u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 32) as u32
    };
    if args[1] == "same" {
        let rounds: u32 = args[2].parse().unwrap();
        for _ in 0..rounds {
            // Mostly short ones, where the padding takes every form.
            let n = if next() % 8 == 0 { next() % 5000 } else { next() % 200 };
            let m: Vec<u8> = (0..n).map(|_| next() as u8).collect();
            assert_eq!(tenon(&m), rust(&m), "{m:?}");
        }
        println!("{rounds} random messages: the same results");
        return;
    }
    println!("{:>7} {:>11} {:>11} {:>7}", "bytes", "Tenon ns", "Rust ns", "ratio");
    for n in [0, 32, 64, 256, 1024, 4096, 65536] {
        let (m, count) = (vec![7; n], 3_000_000 / (n + 100));
        let mut best = [f64::MAX; 2];
        // Turn by turn, so that a slow moment hits both.
        for _ in 0..25 {
            for (k, f) in [tenon as fn(&[u8]) -> [u8; 32], rust].into_iter().enumerate() {
                let t = Instant::now();
                for _ in 0..count {
                    black_box(black_box(f)(black_box(&m)));
                }
                best[k] = best[k].min(t.elapsed().as_nanos() as f64 / count as f64);
            }
        }
        println!("{n:>7} {:>11.1} {:>11.1} {:>7.2}", best[0], best[1], best[0] / best[1]);
    }
}
