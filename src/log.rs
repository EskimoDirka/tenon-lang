//! The approval log: who proposed, approved and challenged each header.
//!
//! TRUSTED for approvals. The log is a text file with one JSON object per
//! line, each naming the hash of the line before it. It is replayed from the
//! start on every read, so a line that breaks a rule is refused whether this
//! tool wrote it or not. Names are claims: nothing here proves who an agent is.
use crate::json::{self, obj, s, J};
use crate::Diag;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// Whoever wrote the headers that were there before the log began.
pub const BEFORE: &str = "-";

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// First header of a block. It weakens nothing, but may not be `loose`.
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
    last: String,
}

pub fn sha(t: &str) -> String {
    Sha256::digest(t.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}
pub fn valid_name(n: &str) -> bool {
    let ok = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    (1..=40).contains(&n.len()) && n.chars().all(ok) && n != BEFORE
}
fn is_loose(header: &str) -> bool {
    header.lines().any(|l| l.starts_with("  loose "))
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
            None => is_loose(header),
        }
    }
    fn judge(&self, by: &str, id: &str, other: &str) -> R<()> {
        if by == other || self.writers.get(id).is_some_and(|w| w.contains(by)) {
            return Err(format!("`{by}` wrote part of this block or raised this item; another agent must decide"));
        }
        Ok(())
    }

    /// Apply one entry, or say which rule it breaks.
    pub fn apply(&mut self, e: &Entry) -> R<()> {
        let n = self.lines + 1;
        if !valid_name(&e.by) && !(e.by == BEFORE && matches!(e.act, Act::Add { .. })) {
            return Err("an agent name is 1 to 40 letters, digits, `.`, `_` or `-`".into());
        }
        if e.why.trim().is_empty() && !matches!(e.act, Act::Add { .. } | Act::Edit { .. }) {
            return Err("a reason is required: --why TEXT".into());
        }
        match &e.act {
            Act::Add { id, header } => {
                if self.headers.contains_key(id) || is_loose(header) {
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
        Ok(())
    }

    /// Apply an entry and return its line for the file.
    pub fn append(&mut self, e: &Entry) -> R<String> {
        let prev = self.last.clone();
        self.apply(e)?;
        let line = write(e, self.lines, &prev).to_string();
        self.last = sha(&line);
        Ok(line + "\n")
    }

    pub fn read(text: &str) -> Result<State, Diag> {
        let mut st = State::default();
        for (i, l) in text.split_inclusive('\n').enumerate() {
            let bad = |m: String| Diag::new("E-LOG", i + 1, format!("the approval log was changed or damaged: {m}"));
            let l = l.strip_suffix('\n').ok_or_else(|| bad("unfinished line".into()))?;
            let e = json::parse(l).and_then(|j| entry(&j)).ok_or_else(|| bad("not a log entry".into()))?;
            // Rebuilding the line checks its number, its link to the line before and that nothing was added.
            if st.append(&e).map_err(bad)? != format!("{l}\n") {
                return Err(bad("this line does not follow from the one before".into()));
            }
        }
        Ok(st)
    }
}

fn write(e: &Entry, n: u64, prev: &str) -> J {
    let (kind, more) = match &e.act {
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
