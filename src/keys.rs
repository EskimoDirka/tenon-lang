//! Signed agent identities (SPEC section 9).
//!
//! TRUSTED for approvals, with the `ed25519-dalek` crate. An issuer, named by
//! its public key in `tenon.trust`, signs one certificate per agent: this name
//! has this key. The agent then signs every line it adds to an approval log.
use crate::json::{self, obj, s, J};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub const TRUST_FILE: &str = "tenon.trust";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
/// Lowercase hex of exactly `N` bytes, so that each value has one spelling.
fn unhex<const N: usize>(t: &str) -> Option<[u8; N]> {
    if t.len() != 2 * N || !t.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let mut out = [0; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&t[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

// The first line keeps a certificate from ever passing as a log line.
fn cert_text(issuer: &str, name: &str, key: &str) -> String {
    format!("tenon-cert-1\n{issuer}\n{name}\n{key}")
}
fn line_text(line: &str) -> String {
    format!("tenon-log-1\n{line}")
}
fn verify(key: &str, text: &str, sig: &str) -> bool {
    let check = || {
        let k = VerifyingKey::from_bytes(&unhex(key)?).ok()?;
        k.verify_strict(text.as_bytes(), &Signature::from_bytes(&unhex(sig)?)).ok()
    };
    check().is_some()
}
pub fn cert_ok(issuer: &str, name: &str, key: &str, cert: &str) -> bool {
    verify(issuer, &cert_text(issuer, name, key), cert)
}
pub fn line_ok(key: &str, line: &str, sig: &str) -> bool {
    verify(key, &line_text(line), sig)
}

/// A secret key, and the name an issuer has given it, if any.
pub struct Identity {
    key: SigningKey,
    pub name: String,
    pub cert: String,
}
impl Identity {
    pub fn new() -> std::io::Result<Identity> {
        let mut seed = [0; 32];
        std::fs::File::open("/dev/urandom")?.read_exact(&mut seed)?;
        Ok(Identity { key: SigningKey::from_bytes(&seed), name: String::new(), cert: String::new() })
    }
    pub fn public(&self) -> String {
        hex(self.key.verifying_key().as_bytes())
    }
    pub fn sign_line(&self, line: &str) -> String {
        hex(&self.key.sign(line_text(line).as_bytes()).to_bytes())
    }
    /// As issuer: this name has this key.
    pub fn certify(&self, name: &str, key: &str) -> Result<String, String> {
        if !crate::log::valid_name(name) {
            return Err("an agent name is 1 to 40 letters, digits, `.`, `_` or `-`".into());
        }
        if unhex(key).and_then(|k| VerifyingKey::from_bytes(&k).ok()).is_none_or(|k| k.is_weak()) {
            return Err(format!("`{key}` is not a public key from `tenon key new`"));
        }
        Ok(hex(&self.key.sign(cert_text(&self.public(), name, key).as_bytes()).to_bytes()))
    }
    /// `certify`, with a list beside the issuer's key file of every name and key so far. A name
    /// gets a second key, or a key a second name, only after someone edits that list by hand.
    pub fn issue(&self, file: &Path, name: &str, key: &str) -> Result<String, String> {
        let cert = self.certify(name, key)?;
        let list = PathBuf::from(format!("{}.issued", file.display()));
        let bad = |e: std::io::Error| format!("cannot use the list of issued names `{}`: {e}", list.display());
        let mut f = std::fs::OpenOptions::new().read(true).append(true).create(true).mode(0o600).open(&list).map_err(bad)?;
        f.lock().map_err(bad)?;
        let mut text = String::new();
        f.read_to_string(&mut text).map_err(bad)?;
        let line = format!("{name} {key}");
        for l in text.lines() {
            let (n, k) = l.split_once(' ').ok_or_else(|| format!("`{}` holds a line that is not a name and a key", list.display()))?;
            if l != line && (n == name || k == key) {
                return Err(format!("`{n}` already has the key {k}, says `{}`; one agent has one name and one key", list.display()));
            }
        }
        if !text.lines().any(|l| l == line) {
            f.write_all(format!("{line}\n").as_bytes()).map_err(bad)?;
        }
        Ok(cert)
    }
    fn json(&self) -> J {
        let seed = hex(&self.key.to_bytes());
        obj(vec![("secret", s(seed)), ("name", s(&self.name)), ("cert", s(&self.cert))])
    }
    pub fn load(file: &Path) -> Result<Identity, String> {
        let bad = |m: String| format!("cannot use the key file `{}`: {m}", file.display());
        let meta = std::fs::metadata(file).map_err(|e| bad(e.to_string()))?;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(bad("others on this machine may read it; if nobody has, run `chmod 600` on it, else ask for a new key".into()));
        }
        let t = std::fs::read_to_string(file).map_err(|e| bad(e.to_string()))?;
        let read = || {
            let j = json::parse(t.trim_end())?;
            let get = |k: &str| j.get(k)?.str().map(String::from);
            let key = SigningKey::from_bytes(&unhex(&get("secret")?)?);
            Some(Identity { key, name: get("name")?, cert: get("cert")? })
        };
        read().ok_or_else(|| bad("not made by `tenon key new`".into()))
    }
    /// Only the owner may read the file. Never overwrites one unless `replace`.
    pub fn save(&self, file: &Path, replace: bool) -> std::io::Result<()> {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).mode(0o600);
        if replace {
            o.truncate(true);
        } else {
            o.create_new(true);
        }
        o.open(file)?.write_all(format!("{}\n", self.json()).as_bytes())
    }
}

/// The program's place with all links followed. A new file goes by its folder, so
/// that its issuer and log are the same before and after it exists.
pub fn real_path(program: &Path) -> std::io::Result<PathBuf> {
    if let Ok(p) = std::fs::canonicalize(program) {
        return Ok(p);
    }
    let full = std::path::absolute(program)?;
    match (full.parent(), full.file_name()) {
        (Some(d), Some(n)) => Ok(std::fs::canonicalize(d)?.join(n)),
        _ => Ok(full),
    }
}

/// The issuers for programs in this folder, from the nearest `tenon.trust` here or above.
/// The last line is the current one. Those before it have lost their keys: what they
/// certified still counts in the lines of a log that came before their successor.
pub fn issuers_for(program: &Path) -> Result<Vec<String>, String> {
    let full = real_path(program).map_err(|e| e.to_string())?;
    for d in full.ancestors().skip(1) {
        let f = d.join(TRUST_FILE);
        match std::fs::read_to_string(&f) {
            Ok(t) => {
                let keys: Vec<String> = t.strip_suffix('\n').unwrap_or(&t).split('\n').map(String::from).collect();
                let good = |k: &String| unhex(k).and_then(|b| VerifyingKey::from_bytes(&b).ok()).is_some_and(|k| !k.is_weak());
                let once = (1..keys.len()).all(|i| !keys[..i].contains(&keys[i]));
                return if once && keys.iter().all(good) {
                    Ok(keys)
                } else {
                    Err(format!("`{}` is not a list of public keys, one on each line", f.display()))
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", f.display())),
        }
    }
    Ok(vec![])
}
