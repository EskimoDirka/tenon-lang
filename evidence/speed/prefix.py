"""Instrument a temporary copy of D120 or D121 solve.rs for Z3 check."""
from pathlib import Path
import sys

path = Path(sys.argv[1])
source = path.read_text()


def change(old, new):
    global source
    assert source.count(old) == 1, old
    source = source.replace(old, new)


change('        let sent = p.to.write_all', r'''        PREFIX.with(|buf| {
            if let Some(buf) = buf.borrow_mut().as_mut() {
                buf.extend_from_slice(text.as_bytes());
                buf.extend_from_slice(b"(echo \"--\")\n");
            }
        });
        let sent = p.to.write_all''')
change('            let group = quick && small.is_some();', '''            let group = quick && small.is_some();
            let setup = Instant::now();''')
change('            return runs.concat().chunks(if group { 4 } else { 1 }).all(|chunk| {',
       '''            let setup = setup.elapsed().as_nanos();
            let n = runs.iter().map(Vec::len).sum::<usize>();
            return runs.concat().chunks(if group { 4 } else { 1 }).enumerate().all(|(i, chunk)| {
                let start = Instant::now();''')
change('&bytes) {\n                    return true;', '&bytes, n, i, setup, start) {\n                    return true;')
change('bytes: &[Formula]) -> bool {',
       'bytes: &[Formula], n: usize, i: usize, setup: u128, start: Instant) -> bool {')
change('        self.proved_by_all(&facts, &goal, &[])\n    }', '''        let select = start.elapsed().as_nanos();
        let bits = facts.iter().filter(|f| f.vector && !f.mem).count();
        PREFIX.with(|buf| *buf.borrow_mut() = Some(vec![]));
        let q = self.queries;
        let ok = self.proved_by_all(&facts, &goal, &[]);
        let data = PREFIX.with(|buf| buf.take().unwrap());
        let id = GROUP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        std::fs::write(std::path::PathBuf::from(std::env::var_os("DUMP").unwrap()).join(id.to_string()), data).unwrap();
        eprintln!("{id} {n} {i} {bits} {ok} {} {setup} {select}", self.queries - q);
        ok
    }''')
source += '''
thread_local! {
    static PREFIX: std::cell::RefCell<Option<Vec<u8>>> = const { std::cell::RefCell::new(None) };
}
static GROUP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
'''
path.write_text(source)
