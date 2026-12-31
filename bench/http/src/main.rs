//! Compares `programs/http.tn` with Rust's `httparse`: what they accept, and how fast.
//!
//! usage: http same ROUNDS | http time      (built by run.py, which sets HTTP_S to the output of `tenon build`)
use std::arch::global_asm;
use std::hint::black_box;
use std::time::Instant;

global_asm!(include_str!(env!("HTTP_S")), options(att_syntax));
extern "sysv64" {
    fn http_empty_lines(b: *const u8, n: u64) -> u64;
    fn http_request_line(b: *const u8, n: u64, at: u64, o: *mut [u64; 4]) -> u64;
    fn http_chunk_line(b: *const u8, n: u64, at: u64, o: *mut [u64; 4]) -> u64;
    fn http_chunk_size(b: *const u8, n: u64, i: u64, e: u64) -> u64;
    fn http_header_line(b: *const u8, n: u64, at: u64, o: *mut [u64; 5]) -> u64;
    fn http_headers(b: *const u8, n: u64, at: u64, minor: u64, o: *mut [u64; 4]) -> u64;
}

const MOST: usize = 64;
type Span = (usize, usize);
#[derive(Debug, PartialEq, Clone, Copy)]
enum Said {
    Done(usize),
    Partial,
    Wrong(usize),
}
struct Head {
    said: Said,
    method: Span,
    target: Span,
    minor: u64,
    headers: [(Span, Span); MOST],
    count: usize,
}
impl Head {
    fn new() -> Head {
        Head { said: Said::Partial, method: (0, 0), target: (0, 0), minor: 0, headers: [((0, 0), (0, 0)); MOST], count: 0 }
    }
}
/// The whole head, with one call for each line.
#[inline(never)]
fn tenon(b: &[u8], h: &mut Head) {
    let (mut l, mut o) = ([0u64; 4], [0u64; 5]);
    let (p, n) = (b.as_ptr(), b.len() as u64);
    h.count = 0;
    let start = unsafe { http_empty_lines(p, n) };
    let mut r = unsafe { http_request_line(p, n, start, &mut l) };
    h.method = (start as usize, l[0] as usize);
    h.target = (l[0] as usize + 1, l[1] as usize);
    h.minor = l[2];
    o[4] = l[3];
    while r == 0 {
        let at = o[4];
        r = unsafe { http_header_line(p, n, at, &mut o) };
        if r == 0 {
            if h.count == MOST {
                r = 2;
                break;
            }
            h.headers[h.count] = ((at as usize, o[0] as usize), (o[1] as usize, o[3] as usize));
            h.count += 1;
        }
    }
    h.said = match r {
        3 => Said::Done(o[4] as usize),
        1 => Said::Partial,
        _ => Said::Wrong(o[4] as usize),
    };
}

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }
}
const SHORT: &[u8] = b"GET / HTTP/1.0\r\nHost: example.com\r\nCookie: session=60; user_id=1\r\n\r\n";
const LONG: &[u8] = b"GET /wp-content/uploads/2010/03/hello-kitty-darth-vader-pink.jpg HTTP/1.1\r\n\
Host: www.kittyhell.com\r\n\
User-Agent: Mozilla/5.0 (Macintosh; U; Intel Mac OS X 10.6; ja-JP-mac; rv:1.9.2.3) Gecko/20100401 Firefox/3.6.3 Pathtraq/0.9\r\n\
Accept: text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8\r\n\
Accept-Language: ja,en-us;q=0.7,en;q=0.3\r\n\
Accept-Encoding: gzip,deflate\r\n\
Accept-Charset: Shift_JIS,utf-8;q=0.7,*;q=0.7\r\n\
Keep-Alive: 115\r\n\
Connection: keep-alive\r\n\
Cookie: wp_ozh_wsa_visits=2; wp_ozh_wsa_visit_lasttime=xxxxxxxxxx; __utma=xxxxxxxxx.xxxxxxxxxx.xxxxxxxxxx.xxxxxxxxxx.xxxxxxxxxx.x; __utmz=xxxxxxxxx.xxxxxxxxxx.x.x.utmccn=(referral)|utmcsr=reader.livedoor.com|utmcct=/reader/|utmcmd=referral|padding=under256\r\n\r\n";
const API: &[u8] = b"POST /v1/items/4711?expand=owner HTTP/1.1\r\nhost: api.example.com\r\naccept: application/json\r\ncontent-type: application/json\r\ncontent-length: 182\r\nx-request-id: 7d0c4f0a9b1e4a52\r\nauthorization: Bearer abcdefghijklmnopqrstuvwxyz0123456789\r\naccept-encoding: gzip, br\r\n\r\n";
const HARD: &[u8] = b"\r\n\r\nPUT * HTTP/1.1\r\nA:\r\nb!#$%&'*+-.^_`|~9: \t x \t y \t \r\nC:v\r\nEmpty:   \r\nSet: a=b;\xff\xc3\xa9\r\n\r\nrest";

/// Where the two may differ on purpose. Everything else is a mistake of one of them.
fn why(b: &[u8], end: usize) -> Option<&'static str> {
    let b = &b[..end.min(b.len())];
    if b.iter().enumerate().any(|(i, c)| *c == 10 && (i == 0 || b[i - 1] != 13)) {
        return Some("a line that ends in LF alone");
    }
    if (2..10u8).any(|d| b.windows(8).any(|w| w[..7] == *b"HTTP/1." && w[7] == 48 + d)) {
        return Some("HTTP/1.2 to HTTP/1.9");
    }
    let s = b.iter().position(|c| *c != 13 && *c != 10).unwrap_or(0);
    let target = b[s..].split(|c| *c == 32).nth(1);
    if target.is_some_and(|t| std::str::from_utf8(t).is_err()) {
        return Some("a target that is not UTF-8");
    }
    None
}

fn same(rounds: usize) {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    const SPECIAL: &[u8] = b"\r\n\r\n\r\n :\t \0\x7f\x80\xff\x1f!/HTP1.0A@[`{~\"(),;<=>?\\}";
    let mut n = [0usize; 4];
    let mut expected = std::collections::BTreeMap::new();
    let mut h = Head::new();
    for round in 0..rounds {
        let mut b = [SHORT, LONG, API, HARD][rng.next(4)].to_vec();
        for _ in 0..rng.next(4) {
            let at = rng.next(b.len());
            let c = if rng.next(4) == 0 { rng.next(256) as u8 } else { SPECIAL[rng.next(SPECIAL.len())] };
            match rng.next(5) {
                0 | 1 => b[at] = c,
                2 => b.insert(at, c),
                3 => drop(b.remove(at)),
                _ => {
                    let to = (at + rng.next(20)).min(b.len());
                    let piece = b[at..to].to_vec();
                    let put = rng.next(b.len());
                    b.splice(put..put, piece);
                }
            }
        }
        if rng.next(3) == 0 {
            b.truncate(rng.next(b.len() + 1));
        }
        // An allocation of just this size, so that a tool can see a read past the end.
        let b = b.into_boxed_slice();
        tenon(&b, &mut h);
        let mut space = [httparse::EMPTY_HEADER; MOST];
        let mut req = httparse::Request::new(&mut space);
        let other = req.parse(&b);
        let at = |s: &[u8]| (s.as_ptr() as usize - b.as_ptr() as usize, s.as_ptr() as usize - b.as_ptr() as usize + s.len());
        let agree = match (h.said, &other) {
            (Said::Done(end), Ok(httparse::Status::Complete(e))) => {
                let heads = req.headers.iter().zip(&h.headers);
                end == *e
                    && at(req.method.unwrap().as_bytes()) == h.method
                    && at(req.path.unwrap().as_bytes()) == h.target
                    && req.version == Some(h.minor as u8)
                    && req.headers.len() == h.count
                    // The place of an empty value says nothing.
                    && heads.into_iter().all(|(x, y)| at(x.name.as_bytes()) == y.0 && x.value == &b[y.1 .0..y.1 .1])
            }
            (Said::Partial, Ok(httparse::Status::Partial)) | (Said::Wrong(_), Err(_)) => true,
            _ => false,
        };
        n[match h.said { Said::Done(_) => 0, Said::Partial => 1, Said::Wrong(_) => 2 }] += 1;
        if !agree {
            n[3] += 1;
            let end = match (h.said, &other) { (Said::Wrong(e), _) => e + 1, (_, _) => b.len() };
            match why(&b, end) {
                Some(w) => *expected.entry(w).or_insert(0) += 1,
                None => {
                    println!("round {round}: {:?} but {other:?}\n{:?}", h.said, String::from_utf8_lossy(&b));
                    std::process::exit(1);
                }
            }
        }
    }
    println!("{rounds} inputs: {} complete, {} partial, {} refused; {} differ on purpose: {expected:?}", n[0], n[1], n[2], n[3]);
}

/// The line before each chunk of a body: its size, and where the chunk starts.
#[inline(never)]
fn chunk(b: &[u8]) -> (Said, u64) {
    let mut o = [0u64; 4];
    let (p, n) = (b.as_ptr(), b.len() as u64);
    match unsafe { http_chunk_line(p, n, 0, &mut o) } {
        0 => (Said::Done(o[3] as usize), unsafe { http_chunk_size(p, n, 0, o[0]) }),
        1 => (Said::Partial, 0),
        _ => (Said::Wrong(o[3] as usize), 0),
    }
}
fn same_chunks(rounds: usize) {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    const BYTES: &[u8] = b"0123456789abcdefABCDEF00000000gG/:@`\r\n\r\n\r\n;; \t\"=\0\x7f\xff";
    let mut n = [0usize; 3];
    let mut expected = std::collections::BTreeMap::new();
    for _ in 0..rounds {
        let mut b: Vec<u8> = (0..rng.next(19)).map(|_| BYTES[rng.next(30)]).collect();
        b.extend((0..rng.next(6)).map(|_| BYTES[rng.next(BYTES.len())]));
        b.extend(&b"\r\nxx"[..rng.next(5)]);
        let b = b.into_boxed_slice();
        let (said, size) = chunk(&b);
        let other = httparse::parse_chunk_size(&b);
        let agree = match (said, &other) {
            (Said::Done(end), Ok(httparse::Status::Complete((e, s)))) => (end, size) == (*e, *s),
            (Said::Partial, Ok(httparse::Status::Partial)) | (Said::Wrong(_), Err(_)) => true,
            _ => false,
        };
        n[match said { Said::Done(_) => 0, Said::Partial => 1, Said::Wrong(_) => 2 }] += 1;
        if !agree {
            let why = match said {
                Said::Wrong(0) => "no digit at all",
                Said::Wrong(e) if b[..e].contains(&b';') => "a control character in the extension",
                Said::Wrong(e) if b[e - 1] == b' ' || b[e - 1] == b'\t' => "blanks with no extension after them",
                _ => {
                    println!("{said:?} {size} but {other:?}\n{:?}", String::from_utf8_lossy(&b));
                    std::process::exit(1);
                }
            };
            *expected.entry(why).or_insert(0) += 1;
        }
    }
    println!("{rounds} chunk lines: {} complete, {} partial, {} refused; differ on purpose: {expected:?}", n[0], n[1], n[2]);
}

fn time() {
    let mut h = Head::new();
    println!("input, bytes, ns with Tenon, ns with httparse, Tenon / httparse (medians of 101 pairs)");
    for (name, b) in [("short", SHORT), ("api", API), ("long", LONG)] {
        let mut took: [Vec<f64>; 3] = Default::default();
        for round in 0..101 {
            for k in [round % 2, 1 - round % 2] {
                let t = Instant::now();
                for _ in 0..5_000 {
                    if k == 0 {
                        tenon(black_box(b), &mut h);
                        black_box(&h.headers);
                        assert!(h.said == Said::Done(b.len()));
                    } else {
                        let mut space = [std::mem::MaybeUninit::uninit(); MOST];
                        let mut req = httparse::Request::new(&mut []);
                        let r = httparse::ParserConfig::default().parse_request_with_uninit_headers(&mut req, black_box(b), &mut space);
                        assert!(r == Ok(httparse::Status::Complete(b.len())));
                        black_box(&req);
                    }
                }
                took[k].push(t.elapsed().as_nanos() as f64 / 5_000.0);
            }
            let ratio = took[0][round] / took[1][round];
            took[2].push(ratio);
        }
        let [a, b2, ratio] = took.map(|mut v| {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        });
        println!("{name}, {}, {a:.0}, {b2:.0}, {ratio:.2}", b.len());
    }
}

/// All header lines and how long the body is. `httparse` finds the lines, and a loop looks at the names and reads the length.
/// Only Tenon looks at the value of `Host`.
fn time_headers() {
    for (name, b, minor, want) in [("short", SHORT, 0, 0), ("api", API, 1, 1), ("long", LONG, 1, 0)] {
        let first = b.iter().position(|c| *c == 10).unwrap() + 1;
        let mut took: [Vec<f64>; 3] = Default::default();
        for round in 0..101 {
            for k in [round % 2, 1 - round % 2] {
                let t = Instant::now();
                for _ in 0..5_000 {
                    let b = black_box(b);
                    if k == 0 {
                        let mut o = [0u64; 4];
                        let r = unsafe { http_headers(b.as_ptr(), b.len() as u64, first as u64, minor, &mut o) };
                        assert!(r == want && o[0] as usize == b.len() - 1);
                        black_box(o);
                    } else {
                        let mut space = [httparse::EMPTY_HEADER; MOST];
                        let Ok(httparse::Status::Complete((_, all))) = httparse::parse_headers(&b[first..], &mut space) else { panic!() };
                        let (mut n, mut length) = ([0u64; 3], None);
                        for h in all {
                            if h.name.eq_ignore_ascii_case("host") {
                                n[0] += 1;
                            } else if h.name.eq_ignore_ascii_case("content-length") {
                                n[1] += 1;
                                length = std::str::from_utf8(h.value).ok().and_then(|v| v.parse::<u64>().ok());
                            } else if h.name.eq_ignore_ascii_case("transfer-encoding") {
                                n[2] += 1;
                            }
                        }
                        assert!(n[1] == want && length.is_some() == (want == 1));
                        black_box((n, length));
                    }
                }
                took[k].push(t.elapsed().as_nanos() as f64 / 5_000.0);
            }
            let ratio = took[0][round] / took[1][round];
            took[2].push(ratio);
        }
        let [a, c, ratio] = took.map(|mut v| {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        });
        println!("headers and body of {name}: {a:.0} ns with Tenon, {c:.0} ns with httparse and a loop, {ratio:.2}");
    }
}

fn time_chunks() {
    for b in [&b"5\r\n"[..], b"1f40\r\n", b"00000000003fffff\r\n", b"1f40;name=value\r\n"] {
        let mut ratio: Vec<f64> = (0..101)
            .map(|round| {
                let mut took = [0.0; 2];
                for k in [round % 2, 1 - round % 2] {
                    let t = Instant::now();
                    for _ in 0..20_000 {
                        if k == 0 {
                            assert!(chunk(black_box(b)).0 == Said::Done(b.len()));
                        } else {
                            assert!(matches!(httparse::parse_chunk_size(black_box(b)), Ok(httparse::Status::Complete(_))));
                        }
                    }
                    took[k] = t.elapsed().as_nanos() as f64 / 20_000.0;
                }
                took[0] / took[1]
            })
            .collect();
        ratio.sort_by(f64::total_cmp);
        println!("chunk line {:?}: {:.2} of httparse's time", String::from_utf8_lossy(b), ratio[50]);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("same") => {
            same(args[2].parse().unwrap());
            same_chunks(args[2].parse().unwrap());
        }
        _ => {
            time();
            time_headers();
            time_chunks();
        }
    }
}
