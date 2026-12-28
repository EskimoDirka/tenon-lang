//! Minimal JSON writer. Key order is the order given, so output is repeatable.
#[derive(Clone, Debug, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    Num(u64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

pub fn s(x: impl Into<String>) -> J {
    J::Str(x.into())
}
pub fn obj(kv: Vec<(&str, J)>) -> J {
    J::Obj(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn esc(out: &mut String, x: &str) {
    out.push('"');
    for c in x.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 32 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

impl J {
    fn put(&self, out: &mut String) {
        match self {
            J::Null => out.push_str("null"),
            J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            J::Num(n) => out.push_str(&n.to_string()),
            J::Str(x) => esc(out, x),
            J::Arr(v) => {
                out.push('[');
                for (i, x) in v.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    x.put(out);
                }
                out.push(']');
            }
            J::Obj(v) => {
                out.push('{');
                for (i, (k, x)) in v.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    esc(out, k);
                    out.push(':');
                    x.put(out);
                }
                out.push('}');
            }
        }
    }
}

impl std::fmt::Display for J {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let mut o = String::new();
        self.put(&mut o);
        f.write_str(&o)
    }
}

/// Reads back what `Display` writes. Anything else, including other spacing, is an error.
pub fn parse(text: &str) -> Option<J> {
    let mut p = Reader { b: text.as_bytes(), at: 0 };
    let j = p.value(0)?;
    (p.at == p.b.len() && j.to_string() == text).then_some(j)
}
struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}
impl Reader<'_> {
    fn eat(&mut self, t: &str) -> bool {
        let y = self.b[self.at..].starts_with(t.as_bytes());
        self.at += if y { t.len() } else { 0 };
        y
    }
    fn string(&mut self) -> Option<String> {
        if !self.eat("\"") {
            return None;
        }
        let mut out = vec![];
        loop {
            let c = *self.b.get(self.at)?;
            self.at += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *self.b.get(self.at)?;
                    self.at += 1;
                    out.push(match e {
                        b'"' | b'\\' => e,
                        b'n' => b'\n',
                        b't' => b'\t',
                        b'u' => {
                            let h = std::str::from_utf8(self.b.get(self.at..self.at + 4)?).ok()?;
                            self.at += 4;
                            u8::from_str_radix(h, 16).ok().filter(|c| *c < 32)?
                        }
                        _ => return None,
                    });
                }
                c => out.push(c),
            }
        }
    }
    fn value(&mut self, depth: usize) -> Option<J> {
        if depth > 16 {
            return None;
        }
        for (t, j) in [("null", J::Null), ("true", J::Bool(true)), ("false", J::Bool(false))] {
            if self.eat(t) {
                return Some(j);
            }
        }
        if self.eat("[") {
            let mut v = vec![];
            while !self.eat("]") {
                if !v.is_empty() && !self.eat(",") {
                    return None;
                }
                v.push(self.value(depth + 1)?);
            }
            return Some(J::Arr(v));
        }
        if self.eat("{") {
            let mut v: Vec<(String, J)> = vec![];
            while !self.eat("}") {
                if !v.is_empty() && !self.eat(",") {
                    return None;
                }
                let k = self.string()?;
                if !self.eat(":") || v.iter().any(|x| x.0 == k) {
                    return None;
                }
                v.push((k, self.value(depth + 1)?));
            }
            return Some(J::Obj(v));
        }
        if self.b.get(self.at) == Some(&b'"') {
            return self.string().map(J::Str);
        }
        let n = self.b[self.at..].iter().take_while(|c| c.is_ascii_digit()).count();
        let t = std::str::from_utf8(&self.b[self.at..self.at + n]).ok()?;
        self.at += n;
        t.parse().ok().map(J::Num)
    }
}
impl J {
    pub fn get(&self, k: &str) -> Option<&J> {
        match self {
            J::Obj(v) => v.iter().find(|x| x.0 == k).map(|x| &x.1),
            _ => None,
        }
    }
    pub fn first(&self) -> Option<&J> {
        match self {
            J::Arr(v) => v.first(),
            _ => None,
        }
    }
    pub fn str(&self) -> Option<&str> {
        match self {
            J::Str(x) => Some(x),
            _ => None,
        }
    }
}
