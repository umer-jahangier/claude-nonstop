//! A small JSON reader: the gateway's snapshot is all that's ever read.

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

impl Json {
    pub fn parse(text: &str) -> Option<Json> {
        let mut r = Reader { b: text.as_bytes(), at: 0, depth: 0 };
        let v = r.value()?;
        r.space();
        (r.at == r.b.len()).then_some(v)
    }
    pub fn get(&self, name: &str) -> &Json {
        match self {
            Json::Map(m) => m.iter().rev().find(|(k, _)| k == name).map_or(&Json::Null, |(_, v)| v),
            _ => &Json::Null,
        }
    }
    pub fn text(&self) -> Option<&str> {
        match self {
            Json::Text(s) => Some(s),
            _ => None,
        }
    }
    pub fn string(&self) -> String {
        self.text().unwrap_or("").to_string()
    }
    pub fn number(&self) -> Option<f64> {
        match self {
            Json::Number(n) => Some(*n),
            _ => None,
        }
    }
    pub fn is(&self) -> bool {
        matches!(self, Json::Bool(true))
    }
    pub fn list(&self) -> &[Json] {
        match self {
            Json::List(l) => l,
            _ => &[],
        }
    }
}

/// Text as a JSON string, for the few small bodies the notch sends.
pub fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 32 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    depth: usize,
}

impl Reader<'_> {
    fn space(&mut self) {
        while matches!(self.b.get(self.at), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.at += 1;
        }
    }
    fn eat(&mut self, c: u8) -> Option<()> {
        self.space();
        (self.b.get(self.at) == Some(&c)).then(|| self.at += 1)
    }
    fn word(&mut self, w: &str, v: Json) -> Option<Json> {
        self.b[self.at..].starts_with(w.as_bytes()).then(|| {
            self.at += w.len();
            v
        })
    }
    fn value(&mut self) -> Option<Json> {
        self.space();
        match *self.b.get(self.at)? {
            b'n' => self.word("null", Json::Null),
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'"' => self.string().map(Json::Text),
            c @ (b'[' | b'{') => {
                self.at += 1;
                self.depth += 1;
                if self.depth > 32 {
                    return None;
                }
                let v = if c == b'[' { self.items() } else { self.fields() };
                self.depth -= 1;
                v
            }
            _ => {
                let from = self.at;
                while matches!(self.b.get(self.at), Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')) {
                    self.at += 1;
                }
                std::str::from_utf8(&self.b[from..self.at]).ok()?.parse().ok().map(Json::Number)
            }
        }
    }
    fn items(&mut self) -> Option<Json> {
        let mut out = Vec::new();
        if self.eat(b']').is_some() {
            return Some(Json::List(out));
        }
        loop {
            out.push(self.value()?);
            if self.eat(b',').is_none() {
                return self.eat(b']').map(|_| Json::List(out));
            }
        }
    }
    fn fields(&mut self) -> Option<Json> {
        let mut out = Vec::new();
        if self.eat(b'}').is_some() {
            return Some(Json::Map(out));
        }
        loop {
            self.space();
            let k = self.string()?;
            self.eat(b':')?;
            out.push((k, self.value()?));
            if self.eat(b',').is_none() {
                return self.eat(b'}').map(|_| Json::Map(out));
            }
        }
    }
    fn hex(&mut self) -> Option<u32> {
        let v = u32::from_str_radix(std::str::from_utf8(self.b.get(self.at..self.at + 4)?).ok()?, 16).ok()?;
        self.at += 4;
        Some(v)
    }
    fn string(&mut self) -> Option<String> {
        if self.b.get(self.at) != Some(&b'"') {
            return None;
        }
        self.at += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let c = *self.b.get(self.at)?;
            self.at += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *self.b.get(self.at)?;
                    self.at += 1;
                    let ch = match e {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let mut v = self.hex()?;
                            if (0xD800..0xDC00).contains(&v) && self.b[self.at..].starts_with(b"\\u") {
                                self.at += 2;
                                let low = self.hex()?;
                                v = 0x10000 + ((v - 0xD800) << 10) + low.wrapping_sub(0xDC00) % 0x400;
                            }
                            char::from_u32(v).unwrap_or('\u{FFFD}')
                        }
                        other => other as char,
                    };
                    out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                }
                c => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_gateway_sends() {
        let j = Json::parse(r#" {"v":1,"name":"Caf\u00e9 \ud83d\ude42 \"x\"","list":[1,-2.5e1,null,true],"in":{"ok":false},"none":{} ,"e":[]} "#).unwrap();
        assert_eq!(j.get("name").text(), Some("Café 🙂 \"x\""));
        assert_eq!(j.get("list").list()[1].number(), Some(-25.0));
        assert!(j.get("list").list()[3].is());
        assert_eq!(j.get("in").get("ok"), &Json::Bool(false));
        assert_eq!(j.get("missing").get("deeper"), &Json::Null);
        assert_eq!(Json::parse(r#"{"a":1,"a":2}"#).unwrap().get("a").number(), Some(2.0), "the last one counts");
    }

    #[test]
    fn broken_text_is_refused_and_never_panics() {
        for t in ["", "{", "[1,", "{\"a\"", "\"\\u12", "nul", "[1]x", "{\"a\":}", &"[".repeat(1000)] {
            assert_eq!(Json::parse(t), None, "{t:.20}");
        }
    }

    #[test]
    fn quotes_text_for_a_body() {
        assert_eq!(quote("a\"b\\\n"), "\"a\\\"b\\\\\\u000a\"");
    }
}
