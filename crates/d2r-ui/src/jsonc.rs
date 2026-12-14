//! ui: reader for the installed UI layout JSON (`data/global/ui/layouts/*.json`).
//!
//! SOURCE (the installed files): the layouts are JSON with `//` and `/* */` comments, trailing
//! commas, tabs, and repeated keys inside one object, e.g. a slider value text
//! `"style": "$StyleSettingsNumeric", "style": { "alignment": { "h": "right" } }`.
//! HYPOTHESIS: a repeated key refines the earlier value: two
//! objects merge field by field (the later field wins), a `$Profile` reference followed by an
//! object means "the profile value, then these fields". [`parse`] keeps that as
//! `{"$base": "$Name", ...fields}`; [`Profile::resolve`] expands it.
use serde_json::{Map, Value};

pub const BASE_KEY: &str = "$base";

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> P<'a> {
    fn ws(&mut self) {
        loop {
            while self.i < self.b.len() && (self.b[self.i] as char).is_ascii_whitespace() {
                self.i += 1;
            }
            if self.b[self.i..].starts_with(b"//") {
                while self.i < self.b.len() && self.b[self.i] != b'\n' {
                    self.i += 1;
                }
            } else if self.b[self.i..].starts_with(b"/*") {
                self.i += 2;
                while self.i + 1 < self.b.len() && !self.b[self.i..].starts_with(b"*/") {
                    self.i += 1;
                }
                self.i = (self.i + 2).min(self.b.len());
            } else {
                return;
            }
        }
    }
    fn err<T>(&self, what: &str) -> Result<T, String> {
        let line = self.b[..self.i.min(self.b.len())].iter().filter(|&&c| c == b'\n').count() + 1;
        Err(format!("layout json: {what} at line {line}"))
    }
    fn value(&mut self) -> Result<Value, String> {
        self.ws();
        match self.b.get(self.i) {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Value::String(self.string()?)),
            Some(b't') if self.b[self.i..].starts_with(b"true") => {
                self.i += 4;
                Ok(Value::Bool(true))
            }
            Some(b'f') if self.b[self.i..].starts_with(b"false") => {
                self.i += 5;
                Ok(Value::Bool(false))
            }
            Some(b'n') if self.b[self.i..].starts_with(b"null") => {
                self.i += 4;
                Ok(Value::Null)
            }
            Some(c) if c.is_ascii_digit() || *c == b'-' || *c == b'+' || *c == b'.' => self.number(),
            _ => self.err("unexpected character"),
        }
    }
    fn number(&mut self) -> Result<Value, String> {
        let s = self.i;
        while self.i < self.b.len() && matches!(self.b[self.i], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') {
            self.i += 1;
        }
        let t = std::str::from_utf8(&self.b[s..self.i]).unwrap_or("").trim_start_matches('+');
        if let Ok(v) = t.parse::<i64>() {
            return Ok(Value::from(v));
        }
        let t = if t.starts_with('.') { format!("0{t}") } else if t.starts_with("-.") { format!("-0{}", &t[1..]) } else { t.to_string() };
        match t.trim_end_matches('.').parse::<f64>() {
            Ok(v) => Ok(serde_json::Number::from_f64(v).map(Value::Number).unwrap_or(Value::Null)),
            Err(_) => self.err("bad number"),
        }
    }
    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut out = Vec::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).or_else(|_| self.err("utf-8")),
                b'\\' => {
                    let e = *self.b.get(self.i).unwrap_or(&b'\\');
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'u' => {
                            let h = std::str::from_utf8(&self.b[self.i..(self.i + 4).min(self.b.len())]).unwrap_or("0");
                            let ch = u32::from_str_radix(h, 16).ok().and_then(char::from_u32).unwrap_or('?');
                            self.i += 4;
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        other => out.push(other), // `\\`, `\"`, `\/`
                    }
                }
                _ => out.push(c),
            }
        }
        self.err("unterminated string")
    }
    fn array(&mut self) -> Result<Value, String> {
        self.i += 1;
        let mut v = Vec::new();
        loop {
            self.ws();
            match self.b.get(self.i) {
                Some(b']') => {
                    self.i += 1;
                    return Ok(Value::Array(v));
                }
                Some(b',') => self.i += 1,
                None => return self.err("unterminated array"),
                _ => v.push(self.value()?),
            }
        }
    }
    fn object(&mut self) -> Result<Value, String> {
        self.i += 1;
        let mut m = Map::new();
        loop {
            self.ws();
            match self.b.get(self.i) {
                Some(b'}') => {
                    self.i += 1;
                    return Ok(Value::Object(m));
                }
                Some(b',') => self.i += 1,
                Some(b'"') => {
                    let k = self.string()?;
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') {
                        return self.err("expected ':'");
                    }
                    self.i += 1;
                    let v = self.value()?;
                    match m.remove(&k) {
                        Some(old) => {
                            m.insert(k, refine(old, v));
                        }
                        None => {
                            m.insert(k, v);
                        }
                    }
                }
                None => return self.err("unterminated object"),
                _ => return self.err("expected key"),
            }
        }
    }
}

/// A repeated key: see the module note (HYPOTHESIS).
pub fn refine(old: Value, new: Value) -> Value {
    match (old, new) {
        (Value::Object(mut a), Value::Object(b)) => {
            for (k, v) in b {
                let merged = match a.remove(&k) {
                    Some(o) => refine(o, v),
                    None => v,
                };
                a.insert(k, merged);
            }
            Value::Object(a)
        }
        (Value::String(s), Value::Object(mut b)) if s.starts_with('$') => {
            b.insert(BASE_KEY.into(), Value::String(s));
            Value::Object(b)
        }
        (_, n) => n,
    }
}

pub fn parse(text: &str) -> Result<Value, String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut p = P { b: text.as_bytes(), i: 0 };
    let v = p.value()?;
    Ok(v)
}

/// `_profilehd.json`: the named values (`"$Name"` references) of the HD layouts.
#[derive(Clone, Debug, Default)]
pub struct Profile {
    pub vars: Map<String, Value>,
}

impl Profile {
    pub fn from_value(v: Value) -> Self {
        match v {
            Value::Object(vars) => Profile { vars },
            _ => Profile::default(),
        }
    }
    /// Expands `"$Name"` strings and `$base` objects recursively (depth-limited against cycles).
    pub fn resolve(&self, v: &Value) -> Value {
        self.resolve_depth(v, 0)
    }
    fn resolve_depth(&self, v: &Value, depth: u32) -> Value {
        if depth > 24 {
            return v.clone();
        }
        match v {
            Value::String(s) if s.starts_with('$') => match self.vars.get(&s[1..]) {
                Some(x) => self.resolve_depth(x, depth + 1),
                None => v.clone(),
            },
            Value::Array(a) => Value::Array(a.iter().map(|x| self.resolve_depth(x, depth + 1)).collect()),
            Value::Object(m) => {
                let mut out = match m.get(BASE_KEY) {
                    Some(b) => match self.resolve_depth(b, depth + 1) {
                        Value::Object(o) => o,
                        _ => Map::new(),
                    },
                    None => Map::new(),
                };
                for (k, x) in m {
                    if k == BASE_KEY {
                        continue;
                    }
                    let r = self.resolve_depth(x, depth + 1);
                    let merged = match out.remove(k) {
                        Some(o) => refine(o, r),
                        None => r,
                    };
                    out.insert(k.clone(), merged);
                }
                Value::Object(out)
            }
            _ => v.clone(),
        }
    }
}

/// Finds the first widget named `name` (depth first) in a layout tree.
pub fn find<'a>(node: &'a Value, name: &str) -> Option<&'a Value> {
    if node.get("name").and_then(Value::as_str) == Some(name) {
        return Some(node);
    }
    node.get("children")?.as_array()?.iter().find_map(|c| find(c, name))
}

/// The resolved `fields` of the widget `name`.
pub fn fields(layout: &Value, profile: &Profile, name: &str) -> Option<Value> {
    find(layout, name).and_then(|w| w.get("fields")).map(|f| profile.resolve(f))
}

/// Layout rect `{x, y, width, height}` (missing members 0).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub fn num(v: Option<&Value>) -> Option<f32> {
    v.and_then(Value::as_f64).map(|x| x as f32)
}

/// The scale of a layout rectangle, separate from its anchored position and local dimensions.
pub(crate) fn rect_scale(rect: Option<&Value>) -> f32 {
    num(rect.and_then(|rect| rect.get("scale")))
        .filter(|scale| scale.is_finite() && *scale > 0.)
        .unwrap_or(1.)
}

pub fn rect_of(v: Option<&Value>) -> LRect {
    let g = |k: &str| num(v.and_then(|r| r.get(k))).unwrap_or(0.);
    LRect { x: g("x"), y: g("y"), w: g("width"), h: g("height") }
}

pub fn xy_of(v: Option<&Value>) -> [f32; 2] {
    match v {
        Some(Value::Array(a)) => [num(a.first()).unwrap_or(0.), num(a.get(1)).unwrap_or(0.)],
        Some(o) => [num(o.get("x")).unwrap_or(0.), num(o.get("y")).unwrap_or(0.)],
        None => [0., 0.],
    }
}

/// `{r,g,b,a}` 0-255 or `[r,g,b,a]` 0-1 -> linear-free straight RGBA 0-1 (as written).
pub fn color_of(v: Option<&Value>) -> Option<[f32; 4]> {
    match v? {
        Value::Array(a) if a.len() >= 3 => Some([
            num(a.first())?,
            num(a.get(1))?,
            num(a.get(2))?,
            num(a.get(3)).unwrap_or(1.),
        ]),
        Value::Object(o) if o.contains_key("r") => Some([
            num(o.get("r"))? / 255.,
            num(o.get("g"))? / 255.,
            num(o.get("b"))? / 255.,
            num(o.get("a")).unwrap_or(255.) / 255.,
        ]),
        Value::Object(o) if o.contains_key("a") => Some([1., 1., 1., num(o.get("a"))?]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_trailing_commas_and_repeated_keys() {
        let t = r#"{
            // comment
            "a": 1, /* block */ "b": [1, 2, ],
            "style": "$S", "style": { "alignment": { "h": "right" } },
            "o": { "x": 1, "y": 2 }, "o": { "y": 3 },
            "path": "PauseMenu\\Divider",
        }"#;
        let v = parse(t).unwrap();
        assert_eq!(v["a"], 1);
        assert_eq!(v["b"].as_array().unwrap().len(), 2);
        assert_eq!(v["style"][BASE_KEY], "$S");
        assert_eq!(v["o"]["x"], 1);
        assert_eq!(v["o"]["y"], 3);
        assert_eq!(v["path"], "PauseMenu\\Divider");
        let prof = Profile::from_value(parse(r#"{"S": {"pointSize": "$M", "alignment": {"v": "center"}}, "M": 26}"#).unwrap());
        let r = prof.resolve(&v["style"]);
        assert_eq!(r["pointSize"], 26);
        assert_eq!(r["alignment"]["h"], "right");
        assert_eq!(r["alignment"]["v"], "center");
    }

    #[test]
    fn colours() {
        let c = color_of(Some(&parse(r#"{ "r": 255, "g": 0, "b": 51, "a": 255 }"#).unwrap())).unwrap();
        assert!((c[2] - 0.2).abs() < 1e-6 && c[3] == 1.);
        let c = color_of(Some(&parse("[0.0, 0.0, 0.0, 0.5]").unwrap())).unwrap();
        assert_eq!(c, [0., 0., 0., 0.5]);
    }
}
