//! Compares `programs/list.tn` with the same lists in Rust: the same results, and how fast.
//!
//! usage: list-bench same ROUNDS | time      (built by run.py, which sets TENON_S to the output of `tenon build`)
use std::arch::global_asm;
use std::hint::black_box;
use std::time::Instant;

global_asm!(include_str!(env!("TENON_S")), options(att_syntax));
extern "sysv64" {
    fn list_has(next: *const u64, rank: *const u64, n: u64, head: u64, key: *const u64, want: u64) -> u64;
    fn list_push(next: *mut u64, rank: *mut u64, n: u64, head: u64, x: u64);
    fn list_remove_after(next: *mut u64, rank: *mut u64, n: u64, head: u64, a: u64) -> u64;
    fn list_insert_after(next: *mut u64, rank: *mut u64, n: u64, head: u64, a: u64, x: u64);
}
const NONE: u64 = u64::MAX;

/// Safe Rust with the same arrays, without ranks.
#[inline(never)]
fn has(next: &[u64], head: u64, key: &[u64], want: u64) -> bool {
    let mut at = head;
    while at != NONE {
        if key[at as usize] == want {
            return true;
        }
        at = next[at as usize];
    }
    false
}
#[inline(never)]
fn push(next: &mut [u64], head: u64, x: u64) {
    next[x as usize] = head;
}
#[inline(never)]
fn remove_after(next: &mut [u64], a: u64) -> u64 {
    let b = next[a as usize];
    if b != NONE {
        next[a as usize] = next[b as usize];
    }
    b
}
#[inline(never)]
fn insert_after(next: &mut [u64], a: u64, x: u64) {
    next[x as usize] = next[a as usize];
    next[a as usize] = x;
}
/// The usual list of Rust: each node in a box of its own.
struct Node {
    key: u64,
    next: Option<Box<Node>>,
}
#[inline(never)]
fn has_boxed(mut at: &Option<Box<Node>>, want: u64) -> bool {
    while let Some(n) = at {
        if n.key == want {
            return true;
        }
        at = &n.next;
    }
    false
}

struct Random(u64);
impl Random {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 32) % n
    }
}
/// A list of `len` nodes at places in order or at random, the keys from 0 on.
fn list(len: usize, shuffled: bool, r: &mut Random) -> (Vec<u64>, Vec<u64>, Vec<u64>, u64) {
    let mut place: Vec<u64> = (0..len as u64).collect();
    if shuffled {
        for i in (1..len).rev() {
            place.swap(i, r.next(i as u64 + 1) as usize);
        }
    }
    let (mut next, mut rank, mut key) = (vec![NONE; len + 1], vec![0; len + 1], vec![0; len + 1]);
    for (i, p) in place.iter().enumerate() {
        next[*p as usize] = place.get(i + 1).copied().unwrap_or(NONE);
        rank[*p as usize] = (len - i) as u64;
        key[*p as usize] = i as u64;
    }
    (next, rank, key, place[0])
}

fn time(mut f: impl FnMut(), count: usize) -> f64 {
    let t = Instant::now();
    for _ in 0..count {
        f();
    }
    t.elapsed().as_nanos() as f64 / count as f64
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut r = Random(1);
    if args[1] == "same" {
        let rounds: u64 = args[2].parse().unwrap();
        let n = 40;
        let (mut next, mut rank, mut head) = (vec![NONE; n], vec![0u64; n], NONE);
        let (mut mine, key): (Vec<u64>, Vec<u64>) = (vec![], (0..n as u64).map(|i| i * 7 % 40).collect());
        for _ in 0..rounds {
            let (p, l) = ((&mut next).as_mut_ptr(), n as u64);
            let free = (0..n as u64).find(|i| !mine.contains(i));
            match (r.next(4), free, mine.len()) {
                (0, Some(x), _) => {
                    unsafe { list_push(p, rank.as_mut_ptr(), l, head, x) };
                    head = x;
                    mine.insert(0, x);
                }
                (1, Some(x), 1..) => {
                    let a = r.next(mine.len() as u64) as usize;
                    unsafe { list_insert_after(p, rank.as_mut_ptr(), l, head, mine[a], x) };
                    mine.insert(a + 1, x);
                }
                (2, _, 1..) => {
                    let a = r.next(mine.len() as u64) as usize;
                    let b = unsafe { list_remove_after(p, rank.as_mut_ptr(), l, head, mine[a]) };
                    assert_eq!(b, if a + 1 < mine.len() { mine.remove(a + 1) } else { NONE });
                }
                _ => {
                    let want = r.next(40);
                    let found = unsafe { list_has(next.as_ptr(), rank.as_ptr(), l, head, key.as_ptr(), want) };
                    assert_eq!(found == 1, mine.iter().any(|i| key[*i as usize] == want));
                }
            }
            let (mut at, mut seen) = (head, vec![]);
            while at != NONE {
                seen.push(at);
                at = next[at as usize];
            }
            assert_eq!(seen, mine);
        }
        println!("{rounds} random steps: the same lists");
        return;
    }
    println!("{:<34} {:>9} {:>9} {:>9} {:>7}", "what", "Tenon ns", "Rust ns", "boxed ns", "ratio");
    for (len, shuffled) in [(10, false), (1000, false), (1000, true), (100_000, false), (100_000, true)] {
        let (next, rank, key, head) = list(len, shuffled, &mut r);
        // Boxes made in the order of their places, as a program that ran for a while would have them.
        let mut boxes: Vec<Option<Box<Node>>> = (0..len).map(|p| Some(Box::new(Node { key: key[p], next: None }))).collect();
        let mut order = vec![head];
        while next[*order.last().unwrap() as usize] != NONE {
            order.push(next[*order.last().unwrap() as usize]);
        }
        let mut boxed = None;
        for p in order.iter().rev() {
            let mut b = boxes[*p as usize].take().unwrap();
            b.next = boxed;
            boxed = Some(b);
        }
        let (n, want) = (next.len() as u64, NONE);
        let count = 2_000_000 / len / if shuffled { 2 } else { 1 } + 1;
        let mut best = [f64::MAX; 3];
        for _ in 0..15 {
            best[0] = best[0].min(time(|| { black_box(unsafe { list_has(next.as_ptr(), rank.as_ptr(), n, black_box(head), key.as_ptr(), want) }); }, count));
            best[1] = best[1].min(time(|| { black_box(has(&next, black_box(head), &key, want)); }, count));
            best[2] = best[2].min(time(|| { black_box(has_boxed(black_box(&boxed), want)); }, count));
        }
        let name = format!("search {len}{}", if shuffled { ", places at random" } else { "" });
        println!("{name:<34} {:>9.1} {:>9.1} {:>9.1} {:>7.2}", best[0], best[1], best[2], best[0] / best[1]);
        while let Some(mut b) = boxed {
            boxed = b.next.take();
        }
    }
    for len in [10, 1000, 100_000] {
        let (mut next, mut rank, _, head) = list(len, false, &mut r);
        let (n, x) = (next.len() as u64, len as u64);
        let mut best = [f64::MAX; 4];
        for _ in 0..15 {
            best[0] = best[0].min(time(|| unsafe {
                // At the front, and away again.
                list_push(next.as_mut_ptr(), rank.as_mut_ptr(), n, black_box(head), x);
                rank[x as usize] = 0;
            }, 100_000));
            best[1] = best[1].min(time(|| push(&mut next, black_box(head), x), 100_000));
            let count = 3_000_000 / (len + 100);
            best[2] = best[2].min(time(|| unsafe {
                list_insert_after(next.as_mut_ptr(), rank.as_mut_ptr(), n, head, black_box(len as u64 / 2), x);
                list_remove_after(next.as_mut_ptr(), rank.as_mut_ptr(), n, head, black_box(len as u64 / 2));
            }, count));
            best[3] = best[3].min(time(|| {
                insert_after(&mut next, black_box(len as u64 / 2), x);
                black_box(remove_after(&mut next, black_box(len as u64 / 2)));
            }, 100_000));
        }
        println!("{:<34} {:>9.1} {:>9.1} {:>9} {:>7.2}", format!("add at the front of {len}"), best[0], best[1], "", best[0] / best[1]);
        println!("{:<34} {:>9.1} {:>9.1} {:>9} {:>7.2}", format!("insert and remove in {len}"), best[2], best[3], "", best[2] / best[3]);
    }
}
