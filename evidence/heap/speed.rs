//! How long `heap_alloc` and `heap_free` take, next to the same method in Rust and to `malloc`.
//!
//!     target/release/tenon build programs/heap.tn /tmp/heap && as /tmp/heap.s -o /tmp/heap.o
//!     rustc -O evidence/heap/speed.rs -o /tmp/speed -C link-arg=/tmp/heap.o && /tmp/speed
//!
//! Each round gives one of `live` blocks back and takes a new one of 1 to `max` bytes.
#![allow(suspicious_runtime_symbol_definitions)]
use std::hint::black_box;
use std::time::Instant;
extern "C" {
    fn heap_alloc(map: *mut u8, m: u64, heap: *const u8, cap: u64, n: u64) -> *mut u8;
    fn heap_free(map: *mut u8, m: u64, heap: *const u8, cap: u64, p: *const u8) -> u64;
}
#[inline(never)]
fn ra(map: &mut [u8], n: usize) -> Option<usize> {
    let k = (n.max(1) - 1) / 16 + 1;
    let mut left = k;
    for i in 0..map.len() {
        left = if map[i] == 0 { left - 1 } else { k };
        if left == 0 {
            let q = i + 1 - k;
            map[q] = 1;
            map[q + 1..=i].fill(2);
            return Some(q * 16);
        }
    }
    None
}
#[inline(never)]
fn rf(map: &mut [u8], p: usize) -> usize {
    if p % 16 != 0 {
        return 0;
    }
    let b = p / 16;
    if b >= map.len() || map[b] != 1 {
        return 0;
    }
    let mut e = b;
    loop {
        map[e] = 0;
        e += 1;
        if e >= map.len() || map[e] != 2 {
            break e - b;
        }
    }
}
fn main() {
    let m = 8192usize;
    for (live, max) in [(0usize, 16u64), (0, 100), (0, 1000), (10, 100), (100, 100), (1000, 100)] {
        let mut heap = vec![0u8; m * 16 + 16];
        let off = heap.as_ptr().align_offset(16);
        let h = heap[off..].as_mut_ptr();
        let cap = (m * 16) as u64;
        let mut best = [f64::MAX; 3];
        let steps = if live >= 1000 { 20000 } else { 100000 };
        for _ in 0..9 {
            for who in 0..3 {
                let mut map = vec![0u8; m];
                let mut s = 1u32;
                let mut r = || {
                    s = s.wrapping_mul(1103515245).wrapping_add(12345);
                    s >> 8
                };
                let mut al = |n: u64| -> *mut u8 {
                    unsafe {
                        match who {
                            0 => heap_alloc(map.as_mut_ptr(), m as u64, h, cap, n),
                            1 => ra(&mut map, n as usize).map_or(std::ptr::null_mut(), |q| h.add(q)),
                            _ => libc_malloc(n),
                        }
                    }
                };
                extern "C" {
                    #[link_name = "malloc"]
                    fn libc_malloc(n: u64) -> *mut u8;
                    #[link_name = "free"]
                    fn libc_free(p: *mut u8);
                }
                let mut v: Vec<*mut u8> = (0..live).map(|_| al(1 + r() as u64 % max)).collect();
                let mut tot = 0f64;
                let t = Instant::now();
                for _ in 0..steps {
                    let n = 1 + r() as u64 % max;
                    let i = if live > 0 { r() as usize % live } else { 0 };
                    unsafe {
                        let p = match who {
                            0 => heap_alloc(map.as_mut_ptr(), m as u64, h, cap, n),
                            1 => ra(&mut map, n as usize).map_or(std::ptr::null_mut(), |q| h.add(q)),
                            _ => libc_malloc(n),
                        };
                        black_box(p);
                        let old = if live > 0 { std::mem::replace(&mut v[i], p) } else { p };
                        match who {
                            0 => {
                                heap_free(map.as_mut_ptr(), m as u64, h, cap, old);
                            }
                            1 => {
                                black_box(rf(&mut map, old.offset_from(h) as usize));
                            }
                            _ => libc_free(old),
                        }
                    }
                }
                tot += t.elapsed().as_nanos() as f64 / steps as f64;
                if tot < best[who] {
                    best[who] = tot
                }
                if who == 2 {
                    for p in v {
                        unsafe { libc_free(p) }
                    }
                }
            }
        }
        println!(
            "live {live:5} max {max:5}: tenon {:.1} rust same {:.1} malloc {:.1} ns per pair",
            best[0], best[1], best[2]
        );
    }
}
