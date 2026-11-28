//! Parser for the Kaitai Struct expression language.
//!
//! Precedence (lowest to highest), as in Python:
//! `?:` < `or` < `and` < `not` < comparaisons < `|` < `^` < `&`
//! < `<<` `>>` < `+` `-` < `*` `/` `%` < unaires `-` `~` < `.` `[]` `()`.

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Int(i128),
    Float(f64),
    Bool(bool),
    Str(String),
    /// Identifier: field, `_io`, `_root`, `_parent`, `_`, `_index`...
    Name(String),
    /// `a::b::value`: `path` holds the types, then the enum name.
    EnumRef {
        path: Vec<String>,
        value: String,
    },
    Unary {
        op: UnOp,
        e: Box<Expr>,
    },
    Binary {
        op: BinOp,
        l: Box<Expr>,
        r: Box<Expr>,
    },
    Ternary {
        cond: Box<Expr>,
        then: Box<Expr>,
        else_: Box<Expr>,
    },
    Attr {
        e: Box<Expr>,
        name: String,
    },
    Call {
        e: Box<Expr>,
        name: String,
        args: Vec<Expr>,
    },
    Index {
        e: Box<Expr>,
        idx: Box<Expr>,
    },
    Array(Vec<Expr>),
    /// `e.as<type>`: `ty` is the type name as written (`u4`, `a::b`...).
    Cast {
        e: Box<Expr>,
        ty: String,
    },
    /// `sizeof<type>` (in bytes) or `bitsizeof<type>` (in bits).
    SizeOf {
        ty: String,
        bits: bool,
    },
    /// `f"abc={x}"`: literal text and interpolated expressions.
    FString(Vec<FPart>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum FPart {
    Lit(String),
    Expr(Expr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    BitNot,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Shl,
    Shr,
    BitAnd,
    BitOr,
    BitXor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinOp {
    pub fn is_comparison(self) -> bool {
        matches!(self, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub pos: usize,
    pub msg: String,
}

impl BinOp {
    fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Mod => "%",
            BinOp::Shl => "<<",
            BinOp::Shr => ">>",
            BinOp::BitAnd => "&",
            BinOp::BitOr => "|",
            BinOp::BitXor => "^",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "and",
            BinOp::Or => "or",
        }
    }
}

/// Kaitai syntax (sub-expressions other than atoms are parenthesized).
impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // An operand: parenthesized unless it is an atom.
        struct Op<'a>(&'a Expr);
        impl fmt::Display for Op<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self.0 {
                    Expr::Unary { .. } | Expr::Binary { .. } | Expr::Ternary { .. } => write!(f, "({})", self.0),
                    e => e.fmt(f),
                }
            }
        }
        let list = |f: &mut fmt::Formatter<'_>, items: &[Expr]| -> fmt::Result {
            for (i, it) in items.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                it.fmt(f)?;
            }
            Ok(())
        };
        match self {
            Expr::Int(v) => write!(f, "{v}"),
            Expr::Float(v) => write!(f, "{v:?}"),
            Expr::Bool(b) => write!(f, "{b}"),
            Expr::Str(s) => write!(f, "{s:?}"),
            Expr::Name(n) => f.write_str(n),
            Expr::EnumRef { path, value } => write!(f, "{}::{value}", path.join("::")),
            Expr::Unary { op, e } => {
                let op = match op {
                    UnOp::Neg => "-",
                    UnOp::BitNot => "~",
                    UnOp::Not => "not ",
                };
                write!(f, "{op}{}", Op(e))
            }
            Expr::Binary { op, l, r } => write!(f, "{} {} {}", Op(l), op.symbol(), Op(r)),
            Expr::Ternary { cond, then, else_ } => write!(f, "{} ? {} : {}", Op(cond), Op(then), Op(else_)),
            Expr::Attr { e, name } => write!(f, "{}.{name}", Op(e)),
            Expr::Call { e, name, args } => {
                write!(f, "{}.{name}(", Op(e))?;
                list(f, args)?;
                f.write_str(")")
            }
            Expr::Index { e, idx } => write!(f, "{}[{idx}]", Op(e)),
            Expr::Array(items) => {
                f.write_str("[")?;
                list(f, items)?;
                f.write_str("]")
            }
            Expr::Cast { e, ty } => write!(f, "{}.as<{ty}>", Op(e)),
            Expr::SizeOf { ty, bits } => write!(f, "{}<{ty}>", if *bits { "bitsizeof" } else { "sizeof" }),
            Expr::FString(parts) => {
                f.write_str("f\"")?;
                for p in parts {
                    match p {
                        FPart::Lit(s) => f.write_str(&s.replace('{', "{{").replace('}', "}}"))?,
                        FPart::Expr(e) => write!(f, "{{{e}}}")?,
                    }
                }
                f.write_str("\"")
            }
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (column {})", self.msg, self.pos + 1)
    }
}

impl std::error::Error for ParseError {}

type Result<T> = std::result::Result<T, ParseError>;

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    FStr(Vec<FPart>),
    Int(i128),
    Float(f64),
    Str(String),
    Ident(String),
    Op(&'static str),
    Eof,
}

const OPS: &[&str] = &[
    "::", "<<", ">>", "<=", ">=", "==", "!=", "<", ">", "+", "-", "*", "/", "%", "&", "|", "^", "~", "?", ":", "(",
    ")", "[", "]", ",", ".",
];

fn err<T>(pos: usize, msg: impl Into<String>) -> Result<T> {
    Err(ParseError { pos, msg: msg.into() })
}

fn lex(src: &str) -> Result<Vec<(usize, Tok)>> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i];
        let start = i;
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() {
            let (radix, skip) = match b.get(i + 1) {
                Some(b'x' | b'X') if c == b'0' => (16, 2),
                Some(b'b' | b'B') if c == b'0' => (2, 2),
                Some(b'o' | b'O') if c == b'0' => (8, 2),
                _ => (10, 0),
            };
            i += skip;
            let ds = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                if radix == 10 && (b[i] == b'e' || b[i] == b'E') {
                    break;
                }
                i += 1;
            }
            let mut is_float = false;
            if radix == 10 {
                if i < b.len() && b[i] == b'.' {
                    let next = b.get(i + 1).copied();
                    if next.is_some_and(|c| c.is_ascii_digit()) {
                        is_float = true;
                        i += 1;
                        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
                            i += 1;
                        }
                    } else if !next.is_some_and(|c| c.is_ascii_alphabetic() || c == b'_' || c == b'.') {
                        // `24000.` is a float; `1.to_s` is a method call.
                        is_float = true;
                        i += 1;
                    }
                }
                if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                    is_float = true;
                    i += 1;
                    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
                        i += 1;
                    }
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let text: String = src[ds..i].chars().filter(|&c| c != '_').collect();
            let tok = if is_float {
                Tok::Float(text.parse().or_else(|_| err(start, "invalid float"))?)
            } else {
                Tok::Int(i128::from_str_radix(&text, radix).or_else(|_| err(start, "invalid integer"))?)
            };
            out.push((start, tok));
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            // `f"text {expr} text"`: an interpolated string.
            if &src[start..i] == "f" && b.get(i) == Some(&b'"') {
                let (parts, end) = lex_fstring(src, i + 1)?;
                out.push((start, Tok::FStr(parts)));
                i = end;
                continue;
            }
            out.push((start, Tok::Ident(src[start..i].to_string())));
            continue;
        }
        if c == b'\'' {
            // Single-quoted string: no escapes.
            let end = src[i + 1..].find('\'').map(|e| i + 1 + e);
            let Some(end) = end else { return err(start, "unterminated string") };
            out.push((start, Tok::Str(src[i + 1..end].to_string())));
            i = end + 1;
            continue;
        }
        if c == b'"' {
            let mut s = String::new();
            let mut chars = src[i + 1..].char_indices();
            let mut closed = None;
            while let Some((j, ch)) = chars.next() {
                match ch {
                    '"' => {
                        closed = Some(i + 1 + j);
                        break;
                    }
                    '\\' => {
                        let at = i + 1 + j;
                        let hex = |n: usize, chars: &mut std::str::CharIndices| -> Result<u32> {
                            let digits: String = (0..n).filter_map(|_| chars.next().map(|(_, c)| c)).collect();
                            u32::from_str_radix(&digits, 16).or_else(|_| err(at, "invalid escape sequence"))
                        };
                        match chars.next().map(|(_, e)| e) {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some('r') => s.push('\r'),
                            Some('a') => s.push('\u{7}'),
                            Some('b') => s.push('\u{8}'),
                            Some('f') => s.push('\u{c}'),
                            Some('v') => s.push('\u{b}'),
                            Some('e') => s.push('\u{1b}'),
                            Some('\\') => s.push('\\'),
                            Some('"') => s.push('"'),
                            Some('\'') => s.push('\''),
                            Some('x') => s.push(char::from_u32(hex(2, &mut chars)?).unwrap_or('\u{fffd}')),
                            Some('u') => match char::from_u32(hex(4, &mut chars)?) {
                                Some(c) => s.push(c),
                                None => return err(at, "invalid \\u escape"),
                            },
                            // Octal: `\0`, `\12`, `\177`.
                            Some(d @ '0'..='7') => {
                                let mut v = d.to_digit(8).unwrap();
                                for _ in 0..2 {
                                    match chars.clone().next() {
                                        Some((_, c @ '0'..='7')) => {
                                            v = v * 8 + c.to_digit(8).unwrap();
                                            chars.next();
                                        }
                                        _ => break,
                                    }
                                }
                                s.push(char::from_u32(v).unwrap_or('\u{fffd}'));
                            }
                            _ => return err(at, "unsupported escape sequence"),
                        }
                    }
                    _ => s.push(ch),
                }
            }
            let Some(end) = closed else { return err(start, "unterminated string") };
            out.push((start, Tok::Str(s)));
            i = end + 1;
            continue;
        }
        match OPS.iter().find(|op| src[i..].starts_with(**op)) {
            Some(op) => {
                out.push((start, Tok::Op(op)));
                i += op.len();
            }
            None => return err(start, format!("unexpected character `{}`", c as char)),
        }
    }
    out.push((src.len(), Tok::Eof));
    Ok(out)
}

/// Lexes the body of an f-string starting after its opening quote; returns
/// its parts and the position after the closing quote.
fn lex_fstring(src: &str, start: usize) -> Result<(Vec<FPart>, usize)> {
    let mut parts = Vec::new();
    let mut lit = String::new();
    let mut chars = src[start..].char_indices().peekable();
    while let Some((j, c)) = chars.next() {
        let at = start + j;
        match c {
            '"' => {
                if !lit.is_empty() {
                    parts.push(FPart::Lit(lit));
                }
                return Ok((parts, at + 1));
            }
            '\\' => match chars.next().map(|(_, e)| e) {
                Some('n') => lit.push('\n'),
                Some('t') => lit.push('\t'),
                Some('r') => lit.push('\r'),
                Some('0') => lit.push('\0'),
                Some(e @ ('\\' | '"' | '\'' | '{' | '}')) => lit.push(e),
                _ => return err(at, "unsupported escape sequence in f-string"),
            },
            '{' if chars.peek().is_some_and(|(_, n)| *n == '{') => {
                chars.next();
                lit.push('{');
            }
            '}' if chars.peek().is_some_and(|(_, n)| *n == '}') => {
                chars.next();
                lit.push('}');
            }
            '{' => {
                // The expression runs to the matching `}` (outside strings).
                let mut depth = 1;
                let mut quote: Option<char> = None;
                let mut end = None;
                for (k, d) in chars.by_ref() {
                    match (quote, d) {
                        (Some(q), d) if d == q => quote = None,
                        (Some(_), _) => {}
                        (None, '\'' | '"') => quote = Some(d),
                        (None, '{') => depth += 1,
                        (None, '}') => {
                            depth -= 1;
                            if depth == 0 {
                                end = Some(start + k);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                let Some(end) = end else { return err(at, "unterminated `{` in f-string") };
                if !lit.is_empty() {
                    parts.push(FPart::Lit(std::mem::take(&mut lit)));
                }
                parts.push(FPart::Expr(parse(&src[at + 1..end])?));
            }
            c => lit.push(c),
        }
    }
    err(start, "unterminated f-string")
}

struct Parser {
    toks: Vec<(usize, Tok)>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.i].1
    }
    fn pos(&self) -> usize {
        self.toks[self.i].0
    }
    fn bump(&mut self) -> Tok {
        let t = self.toks[self.i].1.clone();
        if self.i + 1 < self.toks.len() {
            self.i += 1;
        }
        t
    }
    fn eat(&mut self, op: &str) -> bool {
        if matches!(self.peek(), Tok::Op(o) if *o == op) {
            self.bump();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, op: &str) -> Result<()> {
        if self.eat(op) {
            Ok(())
        } else {
            err(self.pos(), format!("expected `{op}`"))
        }
    }
    fn ident(&mut self) -> Result<String> {
        match self.bump() {
            Tok::Ident(s) => Ok(s),
            _ => err(self.toks[self.i.saturating_sub(1)].0, "expected an identifier"),
        }
    }

    fn expr(&mut self) -> Result<Expr> {
        let cond = self.binary(0)?;
        if self.eat("?") {
            let then = self.expr()?;
            self.expect(":")?;
            let else_ = self.expr()?;
            return Ok(Expr::Ternary { cond: Box::new(cond), then: Box::new(then), else_: Box::new(else_) });
        }
        Ok(cond)
    }

    fn infix(&self) -> Option<(BinOp, u8)> {
        Some(match self.peek() {
            Tok::Ident(s) if s == "or" => (BinOp::Or, 2),
            Tok::Ident(s) if s == "and" => (BinOp::And, 3),
            Tok::Op(o) => match *o {
                "==" => (BinOp::Eq, 5),
                "!=" => (BinOp::Ne, 5),
                "<" => (BinOp::Lt, 5),
                "<=" => (BinOp::Le, 5),
                ">" => (BinOp::Gt, 5),
                ">=" => (BinOp::Ge, 5),
                "|" => (BinOp::BitOr, 6),
                "^" => (BinOp::BitXor, 7),
                "&" => (BinOp::BitAnd, 8),
                "<<" => (BinOp::Shl, 9),
                ">>" => (BinOp::Shr, 9),
                "+" => (BinOp::Add, 10),
                "-" => (BinOp::Sub, 10),
                "*" => (BinOp::Mul, 11),
                "/" => (BinOp::Div, 11),
                "%" => (BinOp::Mod, 11),
                _ => return None,
            },
            _ => return None,
        })
    }

    fn binary(&mut self, min: u8) -> Result<Expr> {
        let mut lhs = self.prefix()?;
        while let Some((op, bp)) = self.infix() {
            if bp < min {
                break;
            }
            self.bump();
            let rhs = self.binary(bp + 1)?;
            lhs = Expr::Binary { op, l: Box::new(lhs), r: Box::new(rhs) };
        }
        Ok(lhs)
    }

    fn prefix(&mut self) -> Result<Expr> {
        let (op, bp) = match self.peek() {
            Tok::Ident(s) if s == "not" => (UnOp::Not, 4),
            Tok::Op("-") => (UnOp::Neg, 12),
            Tok::Op("~") => (UnOp::BitNot, 12),
            Tok::Op("+") => {
                // Unary plus is a no-op.
                self.bump();
                return self.binary(12);
            }
            _ => return self.postfix(),
        };
        self.bump();
        let e = self.binary(bp)?;
        Ok(Expr::Unary { op, e: Box::new(e) })
    }

    fn postfix(&mut self) -> Result<Expr> {
        let mut e = self.primary()?;
        loop {
            if self.eat(".") {
                let name = self.ident()?;
                if name == "as" && self.eat("<") {
                    let mut ty = self.type_name()?;
                    // `as<u2[]>`
                    if self.eat("[") {
                        self.expect("]")?;
                        ty.push_str("[]");
                    }
                    self.expect(">")?;
                    e = Expr::Cast { e: Box::new(e), ty };
                } else if self.eat("(") {
                    let args = self.list(")")?;
                    e = Expr::Call { e: Box::new(e), name, args };
                } else {
                    e = Expr::Attr { e: Box::new(e), name };
                }
            } else if self.eat("[") {
                let idx = self.expr()?;
                self.expect("]")?;
                e = Expr::Index { e: Box::new(e), idx: Box::new(idx) };
            } else {
                return Ok(e);
            }
        }
    }

    /// `name` or `a::b::name`.
    fn type_name(&mut self) -> Result<String> {
        let mut ty = self.ident()?;
        while self.eat("::") {
            ty.push_str("::");
            ty.push_str(&self.ident()?);
        }
        Ok(ty)
    }

    fn list(&mut self, close: &str) -> Result<Vec<Expr>> {
        let mut items = Vec::new();
        if self.eat(close) {
            return Ok(items);
        }
        loop {
            items.push(self.expr()?);
            if self.eat(close) {
                return Ok(items);
            }
            self.expect(",")?;
            // Trailing comma.
            if self.eat(close) {
                return Ok(items);
            }
        }
    }

    fn primary(&mut self) -> Result<Expr> {
        let pos = self.pos();
        match self.bump() {
            Tok::Int(v) => Ok(Expr::Int(v)),
            Tok::Float(v) => Ok(Expr::Float(v)),
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::FStr(parts) => Ok(Expr::FString(parts)),
            Tok::Ident(s) if s == "true" => Ok(Expr::Bool(true)),
            Tok::Ident(s) if s == "false" => Ok(Expr::Bool(false)),
            Tok::Ident(kw) if (kw == "sizeof" || kw == "bitsizeof") && matches!(self.peek(), Tok::Op("<")) => {
                self.bump();
                let ty = self.type_name()?;
                self.expect(">")?;
                Ok(Expr::SizeOf { ty, bits: kw == "bitsizeof" })
            }
            Tok::Ident(first) => {
                if !matches!(self.peek(), Tok::Op("::")) {
                    return Ok(Expr::Name(first));
                }
                let mut path = vec![first];
                while self.eat("::") {
                    path.push(self.ident()?);
                }
                let value = path.pop().expect("at least two segments");
                Ok(Expr::EnumRef { path, value })
            }
            Tok::Op("(") => {
                let e = self.expr()?;
                self.expect(")")?;
                Ok(e)
            }
            Tok::Op("[") => Ok(Expr::Array(self.list("]")?)),
            Tok::Eof => err(pos, "unexpected end of expression"),
            t => err(pos, format!("unexpected token {t:?}")),
        }
    }
}

/// Parses a Kaitai expression.
pub fn parse(src: &str) -> Result<Expr> {
    let mut p = Parser { toks: lex(src)?, i: 0 };
    let e = p.expr()?;
    if *p.peek() != Tok::Eof {
        return err(p.pos(), "unexpected trailing token");
    }
    Ok(e)
}

#[cfg(test)]
mod tests {
    /// Printing an expression gives back the same expression.
    #[test]
    fn display_round_trip() {
        for src in [
            "a + b * 2 - 1",
            "(a - 10) % 3",
            "x > 100 ? 1 : 2",
            "not (a == 0) and idx.last == 2",
            "-(-2)",
            "~a",
            "hdr.counts[1] + hdr.counts.size",
            "kind::number",
            "a::b::c",
            "[1, 2, 3]",
            "\"x\" + a.to_s + 'y'",
            "f\"a={a} b\"",
            "s.substring(1, 3).to_i(16)",
            "x.as<u4>",
            "sizeof<hdr>",
            "1.5 / 2",
        ] {
            let e = parse(src).unwrap_or_else(|e| panic!("{src}: {e}"));
            let printed = e.to_string();
            assert_eq!(parse(&printed).unwrap(), e, "{src} -> {printed}");
        }
    }

    use super::*;

    fn n(s: &str) -> Box<Expr> {
        Box::new(Expr::Name(s.into()))
    }
    fn i(v: i128) -> Box<Expr> {
        Box::new(Expr::Int(v))
    }

    #[test]
    fn precedence() {
        assert_eq!(
            parse("a + b * 2").unwrap(),
            Expr::Binary {
                op: BinOp::Add,
                l: n("a"),
                r: Box::new(Expr::Binary { op: BinOp::Mul, l: n("b"), r: i(2) })
            }
        );
        // `&` binds tighter than `==` (as in Python, unlike C).
        assert_eq!(
            parse("flags & 1 == 1").unwrap(),
            Expr::Binary {
                op: BinOp::Eq,
                l: Box::new(Expr::Binary { op: BinOp::BitAnd, l: n("flags"), r: i(1) }),
                r: i(1)
            }
        );
        assert_eq!(
            parse("not a and b").unwrap(),
            Expr::Binary { op: BinOp::And, l: Box::new(Expr::Unary { op: UnOp::Not, e: n("a") }), r: n("b") }
        );
        assert_eq!(
            parse("a - b - c").unwrap(),
            Expr::Binary {
                op: BinOp::Sub,
                l: Box::new(Expr::Binary { op: BinOp::Sub, l: n("a"), r: n("b") }),
                r: n("c")
            }
        );
    }

    #[test]
    fn literals() {
        assert_eq!(parse("0xff_ff").unwrap(), Expr::Int(0xffff));
        assert_eq!(parse("0b101").unwrap(), Expr::Int(5));
        assert_eq!(parse("1.5e2").unwrap(), Expr::Float(150.0));
        assert_eq!(parse("24000.").unwrap(), Expr::Float(24000.0));
        assert_eq!(parse("+1").unwrap(), Expr::Int(1));
        assert_eq!(parse("1.to_s").unwrap(), Expr::Attr { e: i(1), name: "to_s".into() });
        assert_eq!(parse("'a\\b'").unwrap(), Expr::Str("a\\b".into()));
        assert_eq!(parse("\"a\\nb\"").unwrap(), Expr::Str("a\nb".into()));
        assert_eq!(parse("\"\\u00a3\\x41\\101\\0\"").unwrap(), Expr::Str("\u{a3}AA\0".into()));
        assert_eq!(parse("[1, 2]").unwrap(), Expr::Array(vec![Expr::Int(1), Expr::Int(2)]));
    }

    #[test]
    fn postfix_and_enums() {
        assert_eq!(
            parse("hdr.entries[i].len").unwrap(),
            Expr::Attr {
                e: Box::new(Expr::Index {
                    e: Box::new(Expr::Attr { e: n("hdr"), name: "entries".into() }),
                    idx: n("i")
                }),
                name: "len".into()
            }
        );
        assert_eq!(
            parse("kind == chunk::kinds::ihdr").unwrap(),
            Expr::Binary {
                op: BinOp::Eq,
                l: n("kind"),
                r: Box::new(Expr::EnumRef { path: vec!["chunk".into(), "kinds".into()], value: "ihdr".into() })
            }
        );
        assert_eq!(
            parse("name.to_i(16)").unwrap(),
            Expr::Call { e: n("name"), name: "to_i".into(), args: vec![Expr::Int(16)] }
        );
    }

    #[test]
    fn casts() {
        assert_eq!(
            parse("data.as<slongs>.values.first.as<u4>").unwrap(),
            Expr::Cast {
                e: Box::new(Expr::Attr {
                    e: Box::new(Expr::Attr {
                        e: Box::new(Expr::Cast { e: n("data"), ty: "slongs".into() }),
                        name: "values".into()
                    }),
                    name: "first".into()
                }),
                ty: "u4".into()
            }
        );
        assert_eq!(parse("a.as<b::c>").unwrap(), Expr::Cast { e: n("a"), ty: "b::c".into() });
    }

    #[test]
    fn sizeof() {
        assert_eq!(
            parse("_io.size - sizeof<tail>").unwrap(),
            Expr::Binary {
                op: BinOp::Sub,
                l: Box::new(Expr::Attr { e: n("_io"), name: "size".into() }),
                r: Box::new(Expr::SizeOf { ty: "tail".into(), bits: false })
            }
        );
        assert_eq!(parse("bitsizeof<b3>").unwrap(), Expr::SizeOf { ty: "b3".into(), bits: true });
        // `sizeof` alone is still a plain name.
        assert_eq!(parse("sizeof + 1").unwrap(), Expr::Binary { op: BinOp::Add, l: n("sizeof"), r: i(1) });
    }

    #[test]
    fn fstrings() {
        assert_eq!(parse("f\"\"").unwrap(), Expr::FString(vec![]));
        assert_eq!(
            parse("f\"a={x + 1}{{\\n\"").unwrap(),
            Expr::FString(vec![
                FPart::Lit("a=".into()),
                FPart::Expr(Expr::Binary { op: BinOp::Add, l: n("x"), r: i(1) }),
                FPart::Lit("{\n".into()),
            ])
        );
        assert_eq!(parse("f\"{'}'}\"").unwrap(), Expr::FString(vec![FPart::Expr(Expr::Str("}".into()))]));
    }

    #[test]
    fn ternary() {
        assert_eq!(
            parse("a > 0 ? 1 : b ? 2 : 3").unwrap(),
            Expr::Ternary {
                cond: Box::new(Expr::Binary { op: BinOp::Gt, l: n("a"), r: i(0) }),
                then: i(1),
                else_: Box::new(Expr::Ternary { cond: n("b"), then: i(2), else_: i(3) })
            }
        );
    }

    #[test]
    fn errors() {
        assert!(parse("a +").is_err());
        assert!(parse("(a").is_err());
        assert!(parse("a b").is_err());
        assert!(parse("'abc").is_err());
    }
}
