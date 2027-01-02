//! The approval log: who proposed, approved and challenged each header.
//!
//! TRUSTED for approvals. The log is a text file with one JSON object per
//! line, each naming the hash of the line before it. It is replayed from the
//! start on every read, so a line that breaks a rule is refused whether this
//! tool wrote it or not. A log has one of two kinds. In a signed log every line
//! carries a certificate and a signature. In an unsigned log names are claims,
//! so nobody can approve or dismiss anything there.
use crate::json::{self, obj, s, J};
use crate::keys::{self, Identity};
use crate::Diag;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// Whoever wrote the headers that were there before the log began.
pub const BEFORE: &str = "-";

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// First line of a signed log. Later in the log: a new issuer takes over, because the old key is lost.
    Trust { issuer: String },
    /// First header of a block. It weakens nothing, but may not hold `loose` or `reveal`.
    Add { id: String, header: String },
    /// New body under the same header.
    Edit { id: String, rev: String },
    /// New header, or removal when `text` is empty.
    Propose { id: String, base: String, header: String, text: String },
    Approve { of: u64 },
    Reject { of: u64 },
    Challenge { id: String, header: String, claim: J },
    Dismiss { of: u64 },
}
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub by: String,
    pub why: String,
    pub act: Act,
}
#[derive(Clone, Debug)]
pub struct Proposal {
    pub by: String,
    pub why: String,
    pub id: String,
    pub base: String,
    pub header: String,
    pub text: String,
}
#[derive(Clone, Debug)]
pub struct Challenge {
    pub by: String,
    pub why: String,
    pub id: String,
    pub header: String,
    pub claim: J,
}
#[derive(Clone, Default, Debug)]
pub struct State {
    /// Approved header per block; none once removed. Never forgets an id.
    headers: BTreeMap<String, Option<String>>,
    /// Everyone who has written the block. They may not judge it.
    writers: BTreeMap<String, BTreeSet<String>>,
    /// Open items by line number.
    pub proposals: BTreeMap<u64, Proposal>,
    pub challenges: BTreeMap<u64, Challenge>,
    pub lines: u64,
    /// Whose certificates count from here on. None in an unsigned log.
    pub issuer: Option<String>,
    /// Every issuer so far, the current one last. `tenon.trust` must name them all.
    pub issuers: Vec<String>,
    /// Fingerprints that `tenon trusted` may count: proposed by one agent and approved by
    /// another, with the line of the approval.
    pub reviewed: Vec<(u64, String)>,
    /// The log holds more than reviews: a line that only the log of a program can have.
    pub of_program: bool,
    last: String,
    /// The name that each key signed under. One agent has one name for good, whoever certifies it.
    names: BTreeMap<String, String>,
    /// The key of each name, since the current issuer took over.
    keys: BTreeMap<String, String>,
    /// An agent has acted, so the opening lines are over.
    begun: bool,
}

pub fn sha(t: &str) -> String {
    Sha256::digest(t.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}
pub fn valid_name(n: &str) -> bool {
    let ok = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    (1..=40).contains(&n.len()) && n.chars().all(ok) && n != BEFORE
}
/// The text form of `syntax::gives_up`.
fn gives_up(header: &str) -> bool {
    header.lines().any(|l| l.starts_with("trusted block ") || l.starts_with("  loose ") || l.starts_with("  reveal "))
}
type R<X> = Result<X, String>;

impl State {
    pub fn header(&self, id: &str) -> Option<&String> {
        self.headers.get(id)?.as_ref()
    }
    pub fn ids(&self) -> impl Iterator<Item = &String> {
        self.headers.iter().filter(|h| h.1.is_some()).map(|h| h.0)
    }
    pub fn open_challenges<'a>(&'a self, id: &'a str) -> impl Iterator<Item = (u64, &'a Challenge)> {
        self.challenges.iter().filter(move |c| c.1.id == id).map(|c| (*c.0, c.1))
    }
    /// Does putting this header on this block need another agent?
    pub fn needs_approval(&self, id: &str, header: &str) -> bool {
        match self.headers.get(id) {
            Some(Some(h)) => h != header,
            Some(None) => true,
            None => gives_up(header),
        }
    }
    fn judge(&self, by: &str, id: &str, other: &str) -> R<()> {
        if self.issuer.is_none() {
            return Err("this log is unsigned, so nobody can approve or dismiss anything in it; see SPEC section 9".into());
        }
        if by == other || self.writers.get(id).is_some_and(|w| w.contains(by)) {
            return Err(format!("`{by}` wrote part of this block or raised this item; another agent must decide"));
        }
        Ok(())
    }

    /// Apply one entry, or say which rule it breaks.
    pub fn apply(&mut self, e: &Entry) -> R<()> {
        let n = self.lines + 1;
        if !valid_name(&e.by) && !(e.by == BEFORE && matches!(e.act, Act::Add { .. } | Act::Trust { .. })) {
            return Err("an agent name is 1 to 40 letters, digits, `.`, `_` or `-`".into());
        }
        if e.why.trim().is_empty() && !matches!(e.act, Act::Add { .. } | Act::Edit { .. } | Act::Trust { .. }) {
            return Err("a reason is required: --why TEXT".into());
        }
        if e.by == BEFORE && self.begun && !matches!(e.act, Act::Trust { .. }) {
            return Err("only the opening lines may be anonymous".into());
        }
        self.of_program |= !matches!(e.act, Act::Trust { .. } | Act::Propose { .. } | Act::Approve { .. } | Act::Reject { .. });
        match &e.act {
            Act::Trust { issuer } => {
                if (self.lines > 0 && self.issuer.is_none()) || e.by != BEFORE {
                    return Err("the issuer is named on the first line or not at all".into());
                }
                if self.issuers.contains(issuer) {
                    return Err("this issuer has been named before".into());
                }
                self.issuer = Some(issuer.clone());
                self.issuers.push(issuer.clone());
                self.keys.clear();
            }
            Act::Add { id, header } => {
                if self.headers.contains_key(id) || gives_up(header) {
                    return Err(format!("this header of `{id}` needs approval"));
                }
                self.headers.insert(id.clone(), Some(header.clone()));
                self.writers.entry(id.clone()).or_default().insert(e.by.clone());
            }
            Act::Edit { id, .. } => {
                if self.header(id).is_none() {
                    return Err(format!("no block `{id}` in the log"));
                }
                self.writers.entry(id.clone()).or_default().insert(e.by.clone());
            }
            Act::Propose { id, base, header, text } => {
                let p = Proposal {
                    by: e.by.clone(),
                    why: e.why.clone(),
                    id: id.clone(),
                    base: base.clone(),
                    header: header.clone(),
                    text: text.clone(),
                };
                if text.is_empty() != header.is_empty() || !text.starts_with(header.as_str()) {
                    return Err("the proposed text does not start with the proposed header".into());
                }
                self.proposals.insert(n, p);
            }
            Act::Approve { of } | Act::Reject { of } => {
                let Some(p) = self.proposals.get(of).cloned() else { return Err(format!("no open proposal {of}")) };
                self.judge(&e.by, &p.id, &p.by)?;
                self.proposals.remove(of);
                if matches!(e.act, Act::Approve { .. }) {
                    if p.header == p.id && p.text == p.id {
                        self.reviewed.push((n, p.id.clone()));
                    }
                    self.headers.insert(p.id.clone(), (!p.text.is_empty()).then_some(p.header));
                    self.writers.entry(p.id).or_default().insert(p.by);
                }
            }
            Act::Challenge { id, header, claim } => {
                if self.header(id) != Some(header) {
                    return Err(format!("the challenge is about a header that `{id}` does not have"));
                }
                let c = Challenge {
                    by: e.by.clone(),
                    why: e.why.clone(),
                    id: id.clone(),
                    header: header.clone(),
                    claim: claim.clone(),
                };
                self.challenges.insert(n, c);
            }
            Act::Dismiss { of } => {
                let Some(c) = self.challenges.get(of) else { return Err(format!("no open challenge {of}")) };
                self.judge(&e.by, &c.id, &c.by)?;
                self.challenges.remove(of);
            }
        }
        self.lines = n;
        self.begun |= e.by != BEFORE;
        Ok(())
    }

    /// Apply an entry and return its line for the file.
    pub fn append(&mut self, e: &Entry, who: Option<&Identity>) -> R<String> {
        let sign = match (&self.issuer, who) {
            _ if e.by == BEFORE => None,
            (None, _) => None,
            (Some(_), None) => return Err("this log is signed; use --id KEYFILE instead of --as".into()),
            (Some(issuer), Some(w)) => {
                if w.name != e.by || !keys::cert_ok(issuer, &w.name, &w.public(), &w.cert) {
                    return Err("the issuer in `tenon.trust` has not certified this key; see `tenon key`".into());
                }
                Some(w)
            }
        };
        if let Some(w) = sign {
            self.met(&w.name, &w.public())?;
        }
        self.step(e, |body| sign.map(|w| [w.public(), w.cert.clone(), w.sign_line(body)]))
    }
    /// One key has one name, and under one issuer one name has one key.
    fn met(&mut self, name: &str, key: &str) -> R<()> {
        let other = self.names.get(key).filter(|n| *n != name);
        if let Some(n) = other {
            return Err(format!("the key of `{name}` has signed as `{n}` before; one agent has one name"));
        }
        if self.keys.get(name).is_some_and(|k| k != key) {
            return Err(format!("`{name}` has signed with another key before, certified by the same issuer"));
        }
        self.names.insert(key.into(), name.into());
        self.keys.insert(name.into(), key.into());
        Ok(())
    }
    fn step(&mut self, e: &Entry, seal: impl FnOnce(&str) -> Option<[String; 3]>) -> R<String> {
        let prev = self.last.clone();
        self.apply(e)?;
        let J::Obj(mut kv) = write(e, self.lines, &prev) else { unreachable!() };
        let body = J::Obj(kv.clone()).to_string();
        if let Some(v) = seal(&body) {
            kv.extend(SEAL.iter().zip(v).map(|(k, v)| (k.to_string(), s(v))));
        }
        let line = J::Obj(kv).to_string();
        self.last = sha(&line);
        Ok(line + "\n")
    }

    pub fn read(text: &str) -> Result<State, Diag> {
        let mut st = State::default();
        for (i, l) in text.split_inclusive('\n').enumerate() {
            let bad = |m: String| Diag::new("E-LOG", i + 1, format!("the approval log was changed or damaged: {m}"));
            let l = l.strip_suffix('\n').ok_or_else(|| bad("unfinished line".into()))?;
            let parsed = json::parse(l).and_then(|j| Some((entry(&j)?, j)));
            let (e, j) = parsed.ok_or_else(|| bad("not a log entry".into()))?;
            let seal = SEAL.map(|k| j.get(k).and_then(|v| v.str()).map(String::from));
            let seal = if let [Some(k), Some(c), Some(g)] = seal { Some([k, c, g]) } else { None };
            // In a signed log every line after the opening ones is certified and signed.
            let issuer = st.issuer.clone().filter(|_| e.by != BEFORE);
            let signer = seal.as_ref().filter(|_| issuer.is_some()).map(|x| x[0].clone());
            let mut good = true;
            let line = st.step(&e, |body| {
                let Some(issuer) = issuer else { return None };
                good = seal.as_ref().is_some_and(|[key, cert, sig]| {
                    keys::cert_ok(&issuer, &e.by, key, cert) && keys::line_ok(key, body, sig)
                });
                seal
            });
            // Rebuilding the line checks its number, its link to the line before and that nothing was added.
            if line.map_err(bad)? != format!("{l}\n") {
                return Err(bad("this line does not follow from the one before".into()));
            }
            if !good {
                return Err(bad(format!("`{}` did not sign this line with a certified key", e.by)));
            }
            if let Some(key) = signer {
                st.met(&e.by, &key).map_err(bad)?;
            }
        }
        Ok(st)
    }
}
/// Extra fields at the end of a signed line. The signature covers all fields before them.
const SEAL: [&str; 3] = ["key", "cert", "sig"];

fn write(e: &Entry, n: u64, prev: &str) -> J {
    let (kind, more) = match &e.act {
        Act::Trust { issuer } => ("trust", vec![("issuer", s(issuer))]),
        Act::Add { id, header } => ("add", vec![("id", s(id)), ("header", s(header))]),
        Act::Edit { id, rev } => ("edit", vec![("id", s(id)), ("rev", s(rev))]),
        Act::Propose { id, base, header, text } => {
            ("propose", vec![("id", s(id)), ("base", s(base)), ("header", s(header)), ("text", s(text))])
        }
        Act::Approve { of } => ("approve", vec![("of", J::Num(*of))]),
        Act::Reject { of } => ("reject", vec![("of", J::Num(*of))]),
        Act::Challenge { id, header, claim } => {
            ("challenge", vec![("id", s(id)), ("header", s(header)), ("claim", claim.clone())])
        }
        Act::Dismiss { of } => ("dismiss", vec![("of", J::Num(*of))]),
    };
    let mut kv = vec![("n", J::Num(n)), ("prev", s(prev)), ("do", s(kind)), ("by", s(&e.by)), ("why", s(&e.why))];
    kv.extend(more);
    obj(kv)
}

fn entry(j: &J) -> Option<Entry> {
    let t = |k: &str| j.get(k)?.str().map(String::from);
    let of = || if let Some(J::Num(n)) = j.get("of") { Some(*n) } else { None };
    let act = match j.get("do")?.str()? {
        "trust" => Act::Trust { issuer: t("issuer")? },
        "add" => Act::Add { id: t("id")?, header: t("header")? },
        "edit" => Act::Edit { id: t("id")?, rev: t("rev")? },
        "propose" => Act::Propose { id: t("id")?, base: t("base")?, header: t("header")?, text: t("text")? },
        "approve" => Act::Approve { of: of()? },
        "reject" => Act::Reject { of: of()? },
        "challenge" => Act::Challenge { id: t("id")?, header: t("header")?, claim: j.get("claim")?.clone() },
        "dismiss" => Act::Dismiss { of: of()? },
        _ => return None,
    };
    Some(Entry { by: t("by")?, why: t("why")?, act })
}
