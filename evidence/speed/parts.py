"""Instrument a temporary copy of src/solve.rs (D124): where does a whole check spend its time?

usage: parts.py COPY/src/solve.rs, then build that copy. Each check then prints one line to standard error: CPU time of
Tenon and of the solvers, time to simplify and to print questions, and to wait, in ms, summed over all threads. With
DUMP=DIRECTORY it also writes each question there, for `reading.py`."""
import sys
p=sys.argv[1]; s=open(p).read()
def ch(a,b):
    global s; assert s.count(a)==1,(a,s.count(a)); s=s.replace(a,b)
ch('''-> Verdict {
        let mut memo = HashMap::new();
        let [asserts, show] = [asserts, show].map(|v| v.iter().map(|t| without_stores''','''-> Verdict {
        let began = cpu(libc::CLOCK_THREAD_CPUTIME_ID);
        let mut memo = HashMap::new();
        let [asserts, show] = [asserts, show].map(|v| v.iter().map(|t| without_stores''')
ch('        let (mut text, names) = smt(&asserts, &show, steps);','''        let ready = cpu(libc::CLOCK_THREAD_CPUTIME_ID);
        let (mut text, names) = smt(&asserts, &show, steps);
        COUNT[0].fetch_add(ready - began, Ordering::Relaxed);
        COUNT[1].fetch_add(cpu(libc::CLOCK_THREAD_CPUTIME_ID) - ready, Ordering::Relaxed);
        COUNT[5].fetch_add(1, Ordering::Relaxed);
        unsafe { static ONCE: std::sync::Once = std::sync::Once::new(); ONCE.call_once(|| { libc::atexit(print_counts); }); }''')
ch('''        self.time += t.elapsed();
        if let Some(w)''','''        self.time += t.elapsed();
        COUNT[2].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        COUNT[3].fetch_add(1, Ordering::Relaxed);
        COUNT[4].fetch_add(key.0.len() as u64, Ordering::Relaxed);
        if let Some(d) = std::env::var_os("DUMP") {
            let id = COUNT[6].fetch_add(1, Ordering::Relaxed);
            let who = unsafe { libc::syscall(libc::SYS_gettid) };
            let v = match &v { Verdict::Proved => "proved", Verdict::Unknown(_) => "unknown", _ => "false" };
            std::fs::write(Path::new(&d).join(format!("{id:05}-{who}-{v}-{}.smt2", t.elapsed().as_micros())), &key.0).unwrap();
        }
        if let Some(w)''')
s+='''
static COUNT: [std::sync::atomic::AtomicU64; 7] = [const { std::sync::atomic::AtomicU64::new(0) }; 7];
fn cpu(clock: libc::clockid_t) -> u64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(clock, &mut t) };
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}
extern "C" fn print_counts() {
    let c = |i: usize| COUNT[i].load(Ordering::Relaxed);
    let own = cpu(libc::CLOCK_PROCESS_CPUTIME_ID);
    let mut u: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_CHILDREN, &mut u) };
    let z = (u.ru_utime.tv_sec + u.ru_stime.tv_sec) as u64 * 1000 + (u.ru_utime.tv_usec + u.ru_stime.tv_usec) as u64 / 1000;
    eprintln!("COUNTS own_ms={} solver_cpu_ms={z} simplify_ms={} print_ms={} wait_ms={} asked={} bytes={} built={}", own / 1_000_000, c(0) / 1_000_000, c(1) / 1_000_000, c(2) / 1_000_000, c(3), c(4), c(5));
}
'''
open(p,'w').write(s)
