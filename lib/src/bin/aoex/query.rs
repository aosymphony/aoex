//! `aoex --query <expression> <family> …` — A QUERY ON EVERY FAMILY'S JSON
//! (gap A13): the dispatcher asks the family for JSON (`AO_OUTPUT=json`),
//! reads what it prints (one JSON value, or JSON lines: then their list) and
//! prints what the expression selects, as JSON on one line.
//!
//! The expression language is a subset of JMESPath (the one `az --query`
//! and `aws --query` take):
//!
//! * `name`, `"quoted name"`, `a.b.c`, `@` (the current value);
//! * `[0]`, `[-1]`; `[*]` (list projection), `[]` (flatten), `*` (object
//!   values), `[?cond]` (filter) — the rest of the expression applies to
//!   each element, nulls dropped;
//! * conditions: `==`, `!=`, `<`, `<=`, `>`, `>=`, `&&`, `||`, `!`, `( )`;
//!   literals `'text'`, `` `json` ``, numbers;
//! * `[a, b]` and `{x: a, y: b}` (multi-select), `|` (pipe: ends a projection);
//! * functions `length`, `keys`, `values`, `sort`, `join`, `contains`,
//!   `starts_with`, `max`, `min`, `sum`, `to_string`.

use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    Quoted(String),
    Raw(String),
    Lit(Value),
    Num(i64),
    Dot,
    Star,
    At,
    LBracket,
    RBracket,
    Filter,
    Flatten,
    LBrace,
    RBrace,
    LParen,
    RParen,
    Comma,
    Colon,
    Pipe,
    Or,
    And,
    Not,
    Cmp(&'static str),
    Eof,
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < c.len() {
        let ch = c[i];
        let next = c.get(i + 1).copied();
        match ch {
            ' ' | '\t' | '\n' => i += 1,
            '.' => {
                out.push(Tok::Dot);
                i += 1
            }
            '*' => {
                out.push(Tok::Star);
                i += 1
            }
            '@' => {
                out.push(Tok::At);
                i += 1
            }
            '[' if next == Some('?') => {
                out.push(Tok::Filter);
                i += 2
            }
            '[' if next == Some(']') => {
                out.push(Tok::Flatten);
                i += 2
            }
            '[' => {
                out.push(Tok::LBracket);
                i += 1
            }
            ']' => {
                out.push(Tok::RBracket);
                i += 1
            }
            '{' => {
                out.push(Tok::LBrace);
                i += 1
            }
            '}' => {
                out.push(Tok::RBrace);
                i += 1
            }
            '(' => {
                out.push(Tok::LParen);
                i += 1
            }
            ')' => {
                out.push(Tok::RParen);
                i += 1
            }
            ',' => {
                out.push(Tok::Comma);
                i += 1
            }
            ':' => {
                out.push(Tok::Colon);
                i += 1
            }
            '|' if next == Some('|') => {
                out.push(Tok::Or);
                i += 2
            }
            '|' => {
                out.push(Tok::Pipe);
                i += 1
            }
            '&' if next == Some('&') => {
                out.push(Tok::And);
                i += 2
            }
            '!' if next == Some('=') => {
                out.push(Tok::Cmp("!="));
                i += 2
            }
            '!' => {
                out.push(Tok::Not);
                i += 1
            }
            '=' if next == Some('=') => {
                out.push(Tok::Cmp("=="));
                i += 2
            }
            '<' | '>' => {
                let eq = next == Some('=');
                out.push(Tok::Cmp(match (ch, eq) {
                    ('<', true) => "<=",
                    ('<', false) => "<",
                    ('>', true) => ">=",
                    _ => ">",
                }));
                i += if eq { 2 } else { 1 };
            }
            '\'' | '"' | '`' => {
                let q = ch;
                let mut t = String::new();
                i += 1;
                loop {
                    match c.get(i) {
                        None => return Err(format!("an unclosed {q}")),
                        Some('\\') if c.get(i + 1) == Some(&q) => {
                            t.push(q);
                            i += 2;
                        }
                        Some(x) if *x == q => {
                            i += 1;
                            break;
                        }
                        Some(x) => {
                            t.push(*x);
                            i += 1;
                        }
                    }
                }
                out.push(match q {
                    '\'' => Tok::Raw(t),
                    '"' => Tok::Quoted(t),
                    _ => Tok::Lit(serde_json::from_str(&t).map_err(|e| format!("the literal `{t}`: {e}"))?),
                });
            }
            '-' | '0'..='9' => {
                let st = i;
                i += 1;
                while i < c.len() && c[i].is_ascii_digit() {
                    i += 1;
                }
                let t: String = c[st..i].iter().collect();
                out.push(Tok::Num(t.parse().map_err(|_| format!("`{t}` is no number"))?));
            }
            x if x.is_ascii_alphabetic() || x == '_' => {
                let st = i;
                while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '_' || c[i] == '-') {
                    i += 1;
                }
                out.push(Tok::Ident(c[st..i].iter().collect()));
            }
            x => return Err(format!("`{x}` is not understood")),
        }
    }
    out.push(Tok::Eof);
    Ok(out)
}

/// THE PARSED EXPRESSION
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Current,
    Field(String),
    Index(i64),
    Lit(Value),
    Sub(Box<Node>, Box<Node>),
    Project(Box<Node>, Box<Node>),
    Flatten(Box<Node>, Box<Node>),
    Values(Box<Node>, Box<Node>),
    Filter(Box<Node>, Box<Node>, Box<Node>),
    Pipe(Box<Node>, Box<Node>),
    List(Vec<Node>),
    Hash(Vec<(String, Node)>),
    Cmp(&'static str, Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
    And(Box<Node>, Box<Node>),
    Not(Box<Node>),
    Func(String, Vec<Node>),
}

struct P {
    t: Vec<Tok>,
    i: usize,
}

fn bp(t: &Tok) -> u8 {
    match t {
        Tok::Pipe => 1,
        Tok::Or => 2,
        Tok::And => 3,
        Tok::Cmp(_) => 5,
        Tok::Flatten => 9,
        Tok::Star => 20,
        Tok::Filter => 21,
        Tok::Dot => 40,
        Tok::Not => 45,
        Tok::LBracket | Tok::LParen => 55,
        _ => 0,
    }
}

impl P {
    fn peek(&self) -> &Tok {
        &self.t[self.i]
    }
    fn next(&mut self) -> Tok {
        let t = self.t[self.i].clone();
        if self.i + 1 < self.t.len() {
            self.i += 1;
        }
        t
    }
    fn want(&mut self, t: Tok) -> Result<(), String> {
        let got = self.next();
        if got == t {
            Ok(())
        } else {
            Err(format!("expected {t:?}, found {got:?}"))
        }
    }

    fn expr(&mut self, rbp: u8) -> Result<Node, String> {
        let mut left = self.nud()?;
        while rbp < bp(self.peek()) {
            left = self.led(left)?;
        }
        Ok(left)
    }

    fn nud(&mut self) -> Result<Node, String> {
        match self.next() {
            Tok::Ident(n) if *self.peek() == Tok::LParen => {
                self.next();
                let mut args = Vec::new();
                if *self.peek() != Tok::RParen {
                    loop {
                        args.push(self.expr(0)?);
                        if *self.peek() == Tok::Comma {
                            self.next();
                        } else {
                            break;
                        }
                    }
                }
                self.want(Tok::RParen)?;
                Ok(Node::Func(n, args))
            }
            Tok::Ident(n) | Tok::Quoted(n) => Ok(Node::Field(n)),
            Tok::Raw(s) => Ok(Node::Lit(Value::String(s))),
            Tok::Lit(v) => Ok(Node::Lit(v)),
            Tok::Num(n) => Ok(Node::Lit(Value::from(n))),
            Tok::At => Ok(Node::Current),
            Tok::Star => {
                let r = self.projection_rhs(bp(&Tok::Star))?;
                Ok(Node::Values(Box::new(Node::Current), Box::new(r)))
            }
            Tok::Flatten => {
                let r = self.projection_rhs(bp(&Tok::Flatten))?;
                Ok(Node::Flatten(Box::new(Node::Current), Box::new(r)))
            }
            Tok::Filter => self.filter(Node::Current),
            Tok::LBracket => self.bracket(Node::Current, true),
            Tok::LBrace => self.hash(),
            Tok::Not => Ok(Node::Not(Box::new(self.expr(bp(&Tok::Not))?))),
            Tok::LParen => {
                let e = self.expr(0)?;
                self.want(Tok::RParen)?;
                Ok(e)
            }
            t => Err(format!("unexpected {t:?}")),
        }
    }

    fn led(&mut self, left: Node) -> Result<Node, String> {
        match self.next() {
            Tok::Dot => match self.peek().clone() {
                Tok::Star => {
                    self.next();
                    let r = self.projection_rhs(bp(&Tok::Star))?;
                    Ok(Node::Values(Box::new(left), Box::new(r)))
                }
                Tok::LBracket => {
                    self.next();
                    let l = self.list()?;
                    Ok(Node::Sub(Box::new(left), Box::new(l)))
                }
                Tok::LBrace => {
                    self.next();
                    let h = self.hash()?;
                    Ok(Node::Sub(Box::new(left), Box::new(h)))
                }
                _ => {
                    let r = self.expr(bp(&Tok::Dot))?;
                    Ok(Node::Sub(Box::new(left), Box::new(r)))
                }
            },
            Tok::LBracket => self.bracket(left, false),
            Tok::Flatten => {
                let r = self.projection_rhs(bp(&Tok::Flatten))?;
                Ok(Node::Flatten(Box::new(left), Box::new(r)))
            }
            Tok::Filter => self.filter(left),
            Tok::Pipe => Ok(Node::Pipe(Box::new(left), Box::new(self.expr(bp(&Tok::Pipe))?))),
            Tok::Or => Ok(Node::Or(Box::new(left), Box::new(self.expr(bp(&Tok::Or))?))),
            Tok::And => Ok(Node::And(Box::new(left), Box::new(self.expr(bp(&Tok::And))?))),
            Tok::Cmp(op) => Ok(Node::Cmp(op, Box::new(left), Box::new(self.expr(bp(&Tok::Cmp(op)))?))),
            t => Err(format!("unexpected {t:?}")),
        }
    }

    /// after `[`: an index, `*]`, or (at the start) a multi-select list
    fn bracket(&mut self, left: Node, start: bool) -> Result<Node, String> {
        match self.peek().clone() {
            Tok::Num(n) => {
                self.next();
                self.want(Tok::RBracket)?;
                Ok(if left == Node::Current { Node::Index(n) } else { Node::Sub(Box::new(left), Box::new(Node::Index(n))) })
            }
            Tok::Star => {
                self.next();
                self.want(Tok::RBracket)?;
                let r = self.projection_rhs(bp(&Tok::Star))?;
                Ok(Node::Project(Box::new(left), Box::new(r)))
            }
            _ if start => self.list(),
            t => Err(format!("unexpected {t:?} after ["))
        }
    }

    fn list(&mut self) -> Result<Node, String> {
        let mut v = Vec::new();
        loop {
            v.push(self.expr(0)?);
            match self.next() {
                Tok::Comma => {}
                Tok::RBracket => break,
                t => return Err(format!("expected , or ] in a multi-select list, found {t:?}")),
            }
        }
        Ok(Node::List(v))
    }

    fn hash(&mut self) -> Result<Node, String> {
        let mut v = Vec::new();
        loop {
            let k = match self.next() {
                Tok::Ident(k) | Tok::Quoted(k) => k,
                t => return Err(format!("expected a key in a multi-select hash, found {t:?}")),
            };
            self.want(Tok::Colon)?;
            v.push((k, self.expr(0)?));
            match self.next() {
                Tok::Comma => {}
                Tok::RBrace => break,
                t => return Err(format!("expected , or }} in a multi-select hash, found {t:?}")),
            }
        }
        Ok(Node::Hash(v))
    }

    fn filter(&mut self, left: Node) -> Result<Node, String> {
        let cond = self.expr(0)?;
        self.want(Tok::RBracket)?;
        let r = self.projection_rhs(bp(&Tok::Filter))?;
        Ok(Node::Filter(Box::new(left), Box::new(cond), Box::new(r)))
    }

    fn projection_rhs(&mut self, rbp: u8) -> Result<Node, String> {
        match self.peek() {
            t if bp(t) < 10 => Ok(Node::Current),
            Tok::LBracket | Tok::Filter | Tok::Flatten => self.expr(rbp),
            Tok::Dot => {
                self.next();
                match self.peek().clone() {
                    Tok::LBracket => {
                        self.next();
                        self.list()
                    }
                    Tok::LBrace => {
                        self.next();
                        self.hash()
                    }
                    _ => self.expr(rbp),
                }
            }
            t => Err(format!("unexpected {t:?} after a projection")),
        }
    }
}

/// PARSE an expression
pub fn parse(s: &str) -> Result<Node, String> {
    let mut p = P { t: lex(s)?, i: 0 };
    let n = p.expr(0)?;
    match p.peek() {
        Tok::Eof => Ok(n),
        t => Err(format!("unexpected {t:?} at the end")),
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null | Value::Bool(false) => false,
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => true,
    }
}

fn project(items: Vec<Value>, r: &Node) -> Result<Value, String> {
    let mut out = Vec::new();
    for e in items {
        let v = eval(r, &e)?;
        if !v.is_null() {
            out.push(v);
        }
    }
    Ok(Value::Array(out))
}

/// EVALUATE an expression on a value
pub fn eval(n: &Node, v: &Value) -> Result<Value, String> {
    Ok(match n {
        Node::Current => v.clone(),
        Node::Field(k) => v.get(k).cloned().unwrap_or(Value::Null),
        Node::Index(i) => match v.as_array() {
            Some(a) => {
                let i = if *i < 0 { a.len() as i64 + i } else { *i };
                if i < 0 { Value::Null } else { a.get(i as usize).cloned().unwrap_or(Value::Null) }
            }
            None => Value::Null,
        },
        Node::Lit(x) => x.clone(),
        Node::Sub(l, r) => {
            let x = eval(l, v)?;
            if x.is_null() {
                Value::Null
            } else {
                eval(r, &x)?
            }
        }
        Node::Project(l, r) => match eval(l, v)? {
            Value::Array(a) => project(a, r)?,
            _ => Value::Null,
        },
        Node::Flatten(l, r) => match eval(l, v)? {
            Value::Array(a) => {
                let mut flat = Vec::new();
                for e in a {
                    match e {
                        Value::Array(inner) => flat.extend(inner),
                        x => flat.push(x),
                    }
                }
                project(flat, r)?
            }
            _ => Value::Null,
        },
        Node::Values(l, r) => match eval(l, v)? {
            Value::Object(o) => project(o.into_iter().map(|(_, x)| x).collect(), r)?,
            _ => Value::Null,
        },
        Node::Filter(l, c, r) => match eval(l, v)? {
            Value::Array(a) => {
                let mut keep = Vec::new();
                for e in a {
                    if truthy(&eval(c, &e)?) {
                        keep.push(e);
                    }
                }
                project(keep, r)?
            }
            _ => Value::Null,
        },
        Node::Pipe(l, r) => eval(r, &eval(l, v)?)?,
        Node::List(items) => {
            if v.is_null() {
                Value::Null
            } else {
                Value::Array(items.iter().map(|i| eval(i, v)).collect::<Result<_, _>>()?)
            }
        }
        Node::Hash(items) => {
            if v.is_null() {
                Value::Null
            } else {
                let mut m = Map::new();
                for (k, i) in items {
                    m.insert(k.clone(), eval(i, v)?);
                }
                Value::Object(m)
            }
        }
        Node::Cmp(op, l, r) => {
            let (a, b) = (eval(l, v)?, eval(r, v)?);
            match *op {
                "==" => Value::Bool(a == b),
                "!=" => Value::Bool(a != b),
                _ => match (a.as_f64(), b.as_f64()) {
                    (Some(x), Some(y)) => Value::Bool(match *op {
                        "<" => x < y,
                        "<=" => x <= y,
                        ">" => x > y,
                        _ => x >= y,
                    }),
                    _ => match (a.as_str(), b.as_str()) {
                        (Some(x), Some(y)) => Value::Bool(match *op {
                            "<" => x < y,
                            "<=" => x <= y,
                            ">" => x > y,
                            _ => x >= y,
                        }),
                        _ => Value::Null,
                    },
                },
            }
        }
        Node::Or(l, r) => {
            let a = eval(l, v)?;
            if truthy(&a) {
                a
            } else {
                eval(r, v)?
            }
        }
        Node::And(l, r) => {
            let a = eval(l, v)?;
            if !truthy(&a) {
                a
            } else {
                eval(r, v)?
            }
        }
        Node::Not(x) => Value::Bool(!truthy(&eval(x, v)?)),
        Node::Func(name, args) => {
            let a: Vec<Value> = args.iter().map(|x| eval(x, v)).collect::<Result<_, _>>()?;
            func(name, &a)?
        }
    })
}

fn func(name: &str, a: &[Value]) -> Result<Value, String> {
    let one = || a.first().cloned().ok_or_else(|| format!("{name}() takes an argument"));
    Ok(match name {
        "length" => match one()? {
            Value::String(s) => Value::from(s.chars().count()),
            Value::Array(x) => Value::from(x.len()),
            Value::Object(o) => Value::from(o.len()),
            _ => Value::Null,
        },
        "keys" => match one()? {
            Value::Object(o) => Value::Array(o.keys().map(|k| Value::String(k.clone())).collect()),
            _ => Value::Null,
        },
        "values" => match one()? {
            Value::Object(o) => Value::Array(o.values().cloned().collect()),
            _ => Value::Null,
        },
        "sort" => match one()? {
            Value::Array(mut x) => {
                x.sort_by(|p, q| match (p.as_f64(), q.as_f64()) {
                    (Some(m), Some(n)) => m.partial_cmp(&n).unwrap_or(std::cmp::Ordering::Equal),
                    _ => p.as_str().unwrap_or("").cmp(q.as_str().unwrap_or("")),
                });
                Value::Array(x)
            }
            _ => Value::Null,
        },
        "join" => match (a.first().and_then(|s| s.as_str()), a.get(1).and_then(|x| x.as_array())) {
            (Some(sep), Some(x)) => Value::String(x.iter().map(|e| e.as_str().map(str::to_string).unwrap_or_else(|| e.to_string())).collect::<Vec<_>>().join(sep)),
            _ => return Err("join(separator, list)".into()),
        },
        "contains" => match (a.first(), a.get(1)) {
            (Some(Value::Array(x)), Some(s)) => Value::Bool(x.contains(s)),
            (Some(Value::String(x)), Some(Value::String(s))) => Value::Bool(x.contains(s.as_str())),
            _ => Value::Bool(false),
        },
        "starts_with" => match (a.first().and_then(|s| s.as_str()), a.get(1).and_then(|s| s.as_str())) {
            (Some(x), Some(p)) => Value::Bool(x.starts_with(p)),
            _ => Value::Bool(false),
        },
        "max" | "min" | "sum" => match one()? {
            Value::Array(x) => {
                let n: Vec<f64> = x.iter().filter_map(|e| e.as_f64()).collect();
                let r = match name {
                    "max" => n.iter().cloned().fold(None, |m: Option<f64>, e| Some(m.map_or(e, |m| m.max(e)))),
                    "min" => n.iter().cloned().fold(None, |m: Option<f64>, e| Some(m.map_or(e, |m| m.min(e)))),
                    _ => Some(n.iter().sum()),
                };
                match r {
                    Some(f) if f.fract() == 0.0 && f.abs() < 9e15 => Value::from(f as i64),
                    Some(f) => Value::from(f),
                    None => Value::Null,
                }
            }
            _ => Value::Null,
        },
        "to_string" => match one()? {
            Value::String(s) => Value::String(s),
            x => Value::String(x.to_string()),
        },
        other => return Err(format!("the function {other}() is not known (length, keys, values, sort, join, contains, starts_with, max, min, sum, to_string)")),
    })
}

/// THE FAMILY'S OUTPUT AS ONE VALUE: one JSON document, or JSON lines (a list)
pub fn read_output(text: &str) -> Result<Value, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(Value::Null);
    }
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Ok(v);
    }
    t.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<Value>(l).map_err(|_| "the output is no JSON (neither one document nor JSON lines)".to_string()))
        .collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn q(e: &str, v: &Value) -> Value {
        eval(&parse(e).unwrap_or_else(|m| panic!("{e}: {m}")), v).unwrap()
    }

    fn data() -> Value {
        json!({"jobs": [
            {"id": 1, "state": "done", "size": 10, "tags": ["a", "b"]},
            {"id": 2, "state": "running", "size": 30, "tags": ["c"]},
            {"id": 3, "state": "done", "size": 5, "tags": []}
        ], "node": {"name": "ao01", "cpu": 96}})
    }

    #[test]
    fn paths_and_indexes() {
        assert_eq!(q("node.name", &data()), json!("ao01"));
        assert_eq!(q("jobs[0].id", &data()), json!(1));
        assert_eq!(q("jobs[-1].id", &data()), json!(3));
        assert_eq!(q("nosuch.x", &data()), Value::Null);
        assert_eq!(q("\"node\".cpu", &data()), json!(96));
    }

    #[test]
    fn projections_and_filters() {
        assert_eq!(q("jobs[*].id", &data()), json!([1, 2, 3]));
        assert_eq!(q("jobs[?state=='done'].id", &data()), json!([1, 3]));
        assert_eq!(q("jobs[?size > `8`].id", &data()), json!([1, 2]));
        assert_eq!(q("jobs[?state=='done' && size < `8`].id", &data()), json!([3]));
        assert_eq!(q("jobs[*].tags[]", &data()), json!(["a", "b", "c"]));
        assert_eq!(q("node.*", &data()), json!([96, "ao01"]), "an object projection in key order");
        assert_eq!(q("jobs[?state=='done'] | [0].id", &data()), json!(1), "a pipe ends the projection");
        assert_eq!(q("jobs[?!tags].id", &data()), json!([3]));
    }

    #[test]
    fn multi_select_and_functions() {
        assert_eq!(q("jobs[*].[id, state]", &data())[1], json!([2, "running"]));
        assert_eq!(q("jobs[*].{n: id, s: state}", &data())[0], json!({"n": 1, "s": "done"}));
        assert_eq!(q("length(jobs)", &data()), json!(3));
        assert_eq!(q("sum(jobs[*].size)", &data()), json!(45));
        assert_eq!(q("max(jobs[*].size)", &data()), json!(30));
        assert_eq!(q("sort(keys(node))", &data()), json!(["cpu", "name"]));
        assert_eq!(q("join(',', jobs[*].state)", &data()), json!("done,running,done"));
        assert_eq!(q("jobs[?contains(tags, 'c')].id", &data()), json!([2]));
        assert_eq!(q("jobs[?starts_with(state, 'run')].id", &data()), json!([2]));
        assert_eq!(q("length(@)", &json!([1, 2])), json!(2));
    }

    #[test]
    fn errors_are_said() {
        assert!(parse("jobs[").is_err());
        assert!(parse("jobs[?x=='a'").is_err());
        assert!(parse("'open").is_err());
        assert!(eval(&parse("nosuchfn(@)").unwrap(), &json!(1)).is_err());
    }

    #[test]
    fn json_lines_are_a_list() {
        assert_eq!(read_output("{\"a\":1}\n{\"a\":2}\n").unwrap(), json!([{"a": 1}, {"a": 2}]));
        assert_eq!(read_output("[1,2]").unwrap(), json!([1, 2]));
        assert!(read_output("plain text").is_err());
        assert_eq!(read_output("").unwrap(), Value::Null);
    }
}
