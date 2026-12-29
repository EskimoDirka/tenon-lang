//! Times the proven pool of `programs/alloc.tn` against the same code in Rust, and against a
//! second copy of its own bytes, which shows how much the place in memory alone changes.
//!
//!     mkdir -p /tmp/pool && target/release/tenon build programs/alloc.tn /tmp/pool/alloc
//!     (echo .text; sed 's/pool_alloc/copy_alloc/g; s/pool_free/copy_free/g' /tmp/pool/alloc.s | awk '/copy_alloc/{p=1} p') > /tmp/pool/copy.s
//!     cp evidence/speed/pool.rs /tmp/pool && rustc -O /tmp/pool/pool.rs -o /tmp/pool/pool && /tmp/pool/pool
use std::arch::global_asm;
use std::hint::black_box as bb;
use std::time::Instant;
global_asm!(include_str!("alloc.s"), ".text");
global_asm!(include_str!("copy.s"), ".text");
type A = unsafe extern "sysv64" fn(*mut u64, *mut u64, u64, *const u64, u64) -> u64;
type F = unsafe extern "sysv64" fn(*mut u64, *mut u64, u64, *const u64, u64, u64) -> u64;
extern "sysv64" {
    fn pool_init(h: *mut u64, l: *mut u64, n: u64);
    fn pool_alloc(h: *mut u64, l: *mut u64, n: u64, p: *const u64, c: u64) -> u64;
    fn pool_free(h: *mut u64, l: *mut u64, n: u64, p: *const u64, c: u64, x: u64) -> u64;
    fn copy_alloc(h: *mut u64, l: *mut u64, n: u64, p: *const u64, c: u64) -> u64;
    fn copy_free(h: *mut u64, l: *mut u64, n: u64, p: *const u64, c: u64, x: u64) -> u64;
}
#[inline(never)]
unsafe extern "sysv64" fn r_alloc(h: *mut u64, l: *mut u64, n: u64, p: *const u64, c: u64) -> u64 {
    let (h, l, heap) = (
        &mut *h,
        std::slice::from_raw_parts_mut(l, n as usize),
        std::slice::from_raw_parts(p, c as usize),
    );
    let b = *h as usize;
    if b >= l.len() || l[b] == u64::MAX {
        return 0;
    }
    *h = l[b];
    l[b] = u64::MAX;
    heap.as_ptr().wrapping_add(8 * b) as u64
}
#[inline(never)]
unsafe extern "sysv64" fn r_free(h: *mut u64, l: *mut u64, n: u64, p: *const u64, _c: u64, x: u64) -> u64 {
    let (h, l) = (&mut *h, std::slice::from_raw_parts_mut(l, n as usize));
    if x == 0 {
        return 0;
    }
    let o = x.wrapping_sub(p as u64);
    if o & 63 != 0 {
        return 0;
    }
    let b = (o >> 6) as usize;
    if b >= l.len() || l[b] != u64::MAX || *h == u64::MAX {
        return 0;
    }
    l[b] = *h;
    *h = b as u64;
    1
}
fn main() {
    unsafe {
        let n = 1024usize;
        let heap = vec![0u64; n * 8 + 8];
        let hp = heap.as_ptr().add(heap.as_ptr().align_offset(64));
        let c = (n * 8) as u64;
        let mut link = vec![0u64; n];
        let mut head = 0u64;
        let l = link.as_mut_ptr();
        let h = &mut head as *mut u64;
        let n = n as u64;
        let mut ord: Vec<usize> = (0..500).collect();
        let mut s = 1u32;
        for i in (1..500).rev() {
            s = s.wrapping_mul(1103515245).wrapping_add(12345);
            ord.swap(i, (s >> 8) as usize % (i + 1));
        }
        let v: [(&str, A, F); 3] = [("rust", r_alloc, r_free), ("tenon", pool_alloc, pool_free), ("copy", copy_alloc, copy_free)];
        let mut best = [[f64::MAX; 4]; 3];
        let mut got = [0u64; 500];
        for _ in 0..60 {
            for (i, (_, a, f)) in v.iter().enumerate() {
                let (a, f) = (bb(*a), bb(*f));
                pool_init(h, l, n);
                let t = Instant::now();
                for _ in 0..100000 {
                    let x = a(h, l, n, hp, c);
                    bb(f(h, l, n, hp, c, x));
                }
                best[i][0] = best[i][0].min(t.elapsed().as_nanos() as f64 / 1e5);
                let (mut ta, mut tf) = (0, 0);
                for _ in 0..40 {
                    let t = Instant::now();
                    for g in got.iter_mut() {
                        *g = a(h, l, n, hp, c);
                    }
                    ta += t.elapsed().as_nanos();
                    let t = Instant::now();
                    for o in &ord {
                        if f(h, l, n, hp, c, got[*o]) != 1 {
                            panic!()
                        }
                    }
                    tf += t.elapsed().as_nanos();
                }
                best[i][1] = best[i][1].min(ta as f64 / 2e4);
                best[i][2] = best[i][2].min(tf as f64 / 2e4);
            }
        }
        for (i, x) in v.iter().enumerate() {
            println!("{:6} pair {:.2}  alloc {:.2} free {:.2}", x.0, best[i][0], best[i][1], best[i][2])
        }
    }
}
