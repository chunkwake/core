//! SNBT: разбор, слияние, сравнение и печать. Пути — в [`crate::nbt_path`].

use chunkwake_world::nbt::{Compound, Tag};

struct P<'a> {
    s: &'a str,
    i: usize,
    /// Сколько уровней ещё можно открыть.
    limit: usize,
}

impl<'a> P<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            s,
            i: 0,
            limit: MAX_SNBT_DEPTH,
        }
    }

    fn eof(&self) -> bool {
        self.i >= self.s.len()
    }

    fn skip(&mut self) {
        while let Some(c) = self.peek() {
            if !c.is_whitespace() {
                break;
            }
            self.bump();
        }
    }

    fn peek(&self) -> Option<char> {
        self.s[self.i..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += c.len_utf8();
        Some(c)
    }

    fn eat(&mut self, want: char) -> Option<()> {
        self.skip();
        (self.bump() == Some(want)).then_some(())
    }

    fn eat_if(&mut self, want: char) -> bool {
        self.skip();
        if self.peek() == Some(want) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn quoted(&mut self) -> Option<String> {
        let q = self.bump()?;
        let mut out = String::new();
        while let Some(c) = self.bump() {
            if c == q {
                return Some(out);
            }
            if c == '\\' {
                match self.bump()? {
                    'b' => out.push('\u{8}'),
                    's' => out.push(' '),
                    't' => out.push('\t'),
                    'n' => out.push('\n'),
                    'f' => out.push('\u{c}'),
                    'r' => out.push('\r'),
                    'x' => out.push(self.code(2)?),
                    'u' => out.push(self.code(4)?),
                    'U' => out.push(self.code(8)?),
                    other => out.push(other),
                }
            } else {
                out.push(c);
            }
        }
        None
    }

    /// Знак из `digits` шестнадцатеричных цифр после `\x`, `\u` или `\U`.
    /// Пара суррогатов `\uD83D\uDE00` — один знак.
    fn code(&mut self, digits: usize) -> Option<char> {
        let first = self.hex(digits)?;
        if !(0xD800..0xDC00).contains(&first) {
            return char::from_u32(first);
        }
        if self.bump() != Some('\\') || self.bump() != Some('u') {
            return None;
        }
        let second = self.hex(4)?.checked_sub(0xDC00).filter(|v| *v < 0x400)?;
        char::from_u32(0x10000 + ((first - 0xD800) << 10) + second)
    }

    fn hex(&mut self, digits: usize) -> Option<u32> {
        let text = self.s.get(self.i..self.i + digits)?;
        self.i += digits;
        u32::from_str_radix(text, 16).ok()
    }

    fn value(&mut self) -> Option<Tag> {
        self.skip();
        match self.peek()? {
            '{' => self.compound(),
            '[' => self.list(),
            '"' | '\'' => Some(Tag::String(self.quoted()?)),
            _ => self.scalar(),
        }
    }

    fn compound(&mut self) -> Option<Tag> {
        // Стек не бесконечен: цепочка `{a:{a:{…}}}` из командной строки иначе
        // переполнит его раньше, чем закончится разбор.
        self.limit = self.limit.checked_sub(1)?;
        self.eat('{')?;
        let mut c = Compound::new();
        loop {
            self.skip();
            if self.eat_if('}') {
                break;
            }
            let key = self.key()?;
            self.eat(':')?;
            c.insert(key, self.value()?);
            self.skip();
            if self.eat_if(',') {
                continue;
            }
            self.eat('}')?;
            break;
        }
        self.limit += 1;
        Some(Tag::Compound(c))
    }

    fn key(&mut self) -> Option<String> {
        self.skip();
        if matches!(self.peek(), Some('"' | '\'')) {
            return self.quoted();
        }
        let start = self.i;
        while let Some(c) = self.peek() {
            if c == ':' || c == '}' || c.is_whitespace() {
                break;
            }
            self.bump();
        }
        let key = &self.s[start..self.i];
        (!key.is_empty()).then(|| key.to_owned())
    }

    fn list(&mut self) -> Option<Tag> {
        self.limit = self.limit.checked_sub(1)?;
        self.eat('[')?;
        self.skip();
        if let Some(kind) = self.peek().filter(|c| matches!(c, 'B' | 'I' | 'L')) {
            let save = self.i;
            self.bump();
            self.skip();
            if self.peek() == Some(';') {
                self.bump();
                self.limit += 1;
                return self.typed(kind);
            }
            self.i = save;
        }
        let mut items = Vec::new();
        loop {
            self.skip();
            if self.eat_if(']') {
                break;
            }
            items.push(self.value()?);
            self.skip();
            if self.eat_if(',') {
                continue;
            }
            self.eat(']')?;
            break;
        }
        self.limit += 1;
        Some(Tag::List(items))
    }

    fn typed(&mut self, kind: char) -> Option<Tag> {
        let mut nums = Vec::new();
        loop {
            self.skip();
            if self.eat_if(']') {
                break;
            }
            let token = self.raw_token()?;
            let n = number(&number_tag(&token)?)? as i64;
            nums.push(n);
            self.skip();
            if self.eat_if(',') {
                continue;
            }
            self.eat(']')?;
            break;
        }
        Some(match kind {
            'B' => Tag::ByteArray(nums.into_iter().map(|n| n as i8).collect()),
            'I' => Tag::IntArray(nums.into_iter().map(|n| n as i32).collect()),
            'L' => Tag::LongArray(nums),
            _ => return None,
        })
    }

    fn raw_token(&mut self) -> Option<String> {
        self.skip();
        let start = self.i;
        while let Some(c) = self.peek() {
            if matches!(c, ',' | ']' | '}' | '|') || c.is_whitespace() {
                break;
            }
            self.bump();
        }
        let token = &self.s[start..self.i];
        (!token.is_empty()).then(|| token.to_owned())
    }

    fn scalar(&mut self) -> Option<Tag> {
        if self.word("true") {
            return Some(Tag::Byte(1));
        }
        if self.word("false") {
            return Some(Tag::Byte(0));
        }
        let token = self.raw_token()?;
        Some(number_tag(&token).unwrap_or(Tag::String(token)))
    }

    fn word(&mut self, lit: &str) -> bool {
        self.skip();
        let rest = &self.s[self.i..];
        if let Some(tail) = rest.strip_prefix(lit) {
            let after = tail.chars().next();
            if after.is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_') {
                self.i += lit.len();
                return true;
            }
        }
        false
    }
}

fn number_tag(token: &str) -> Option<Tag> {
    let (body, suffix) = split_suffix(token);
    if let Ok(n) = body.parse::<i64>() {
        return Some(match suffix {
            b'b' | b'B' => Tag::Byte(n as i8),
            b's' | b'S' => Tag::Short(n as i16),
            b'l' | b'L' => Tag::Long(n),
            b'f' | b'F' => Tag::Float(n as f32),
            b'd' | b'D' => Tag::Double(n as f64),
            _ if (i32::MIN as i64..=i32::MAX as i64).contains(&n) => Tag::Int(n as i32),
            _ => Tag::Long(n),
        });
    }
    if let Ok(n) = body.parse::<f64>() {
        return Some(match suffix {
            b'f' | b'F' => Tag::Float(n as f32),
            _ => Tag::Double(n),
        });
    }
    None
}

fn split_suffix(token: &str) -> (&str, u8) {
    let Some(last) = token.as_bytes().last().copied() else {
        return (token, 0);
    };
    if token.len() > 1
        && matches!(
            last,
            b'b' | b'B' | b's' | b'S' | b'l' | b'L' | b'f' | b'F' | b'd' | b'D'
        )
        && token[..token.len() - 1]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || c == '-' || c == '+' || c == '.')
    {
        (&token[..token.len() - 1], last)
    } else {
        (token, 0)
    }
}

/// SNBT целиком. Хвост после значения — ошибка.
pub fn parse_value(text: &str) -> Option<Tag> {
    let mut p = P::new(text);
    let tag = p.value()?;
    p.skip();
    p.eof().then_some(tag)
}

/// Значение в начале строки и длина его записи: за ним может идти что угодно.
pub fn value_prefix(text: &str) -> Option<(Tag, usize)> {
    let mut p = P::new(text);
    let value = p.value()?;
    Some((value, p.i))
}

/// Как [`value_prefix`], но только compound.
pub fn compound_prefix(text: &str) -> Option<(Compound, usize)> {
    let mut p = P::new(text);
    let Tag::Compound(map) = p.compound()? else {
        return None;
    };
    Some((map, p.i))
}

/// Строка в кавычках в начале текста и длина её записи.
pub fn quoted_prefix(text: &str) -> Option<(String, usize)> {
    let mut p = P::new(text);
    let value = p.quoted()?;
    Some((value, p.i))
}

/// Предел вложенности compound/list в SNBT.
const MAX_SNBT_DEPTH: usize = 64;

/// Число любого числового тега.
pub fn number(tag: &Tag) -> Option<f64> {
    Some(match *tag {
        Tag::Byte(v) => v as f64,
        Tag::Short(v) => v as f64,
        Tag::Int(v) => v as f64,
        Tag::Long(v) => v as f64,
        Tag::Float(v) => v as f64,
        Tag::Double(v) => v,
        _ => return None,
    })
}

/// `NumericTag.longValue`: дробное округляется вниз.
pub fn as_long(tag: &Tag) -> Option<i64> {
    match *tag {
        Tag::Float(v) => Some(v.floor() as i64),
        Tag::Double(v) => Some(v.floor() as i64),
        _ => tag.as_i64(),
    }
}

/// `NbtUtils.compareNbt(expected, actual, true)`: компаунды сравниваются по
/// подмножеству, списки — по вхождению элементов, остальное — точно.
pub fn compare(expected: &Tag, actual: &Tag) -> bool {
    match (expected, actual) {
        (Tag::Compound(want), _) => compare_compound(want, actual),
        (Tag::List(want), Tag::List(have)) => {
            if want.is_empty() {
                return have.is_empty();
            }
            want.len() <= have.len() && want.iter().all(|v| have.iter().any(|h| compare(v, h)))
        }
        _ => expected == actual,
    }
}

/// [`compare`] для образца-компаунда.
pub fn compare_compound(expected: &Compound, actual: &Tag) -> bool {
    let Tag::Compound(have) = actual else {
        return false;
    };
    expected.len() <= have.len()
        && expected
            .iter()
            .all(|(k, v)| have.get(k).is_some_and(|h| compare(v, h)))
}

/// Число для `execute store`: тип — литерал `byte|short|int|long|float|double`.
pub fn numeric_tag(kind: &str, value: f64) -> Option<Tag> {
    Some(match kind {
        // `(byte)(double)` в Java идёт через int: 300 → 44, а не 127.
        "byte" => Tag::Byte(value as i32 as i8),
        "short" => Tag::Short(value as i32 as i16),
        "int" => Tag::Int(value as i32),
        "long" => Tag::Long(value as i64),
        "float" => Tag::Float(value as f32),
        "double" => Tag::Double(value),
        _ => return None,
    })
}

/// Накладывает compound: вложенные compound сливаются, остальное заменяется.
pub fn merge_compounds(dst: &mut Compound, src: &Compound) {
    for (key, value) in src {
        match (dst.get_mut(key), value) {
            (Some(Tag::Compound(into)), Tag::Compound(from)) => merge_compounds(into, from),
            _ => {
                dst.insert(key.clone(), value.clone());
            }
        }
    }
}

/// `Tag.toString` (`StringTagVisitor`): SNBT одной строкой.
pub fn format_tag(tag: &Tag) -> String {
    fn list<T>(open: &str, items: &[T], show: impl Fn(&T) -> String) -> String {
        let items: Vec<String> = items.iter().map(show).collect();
        format!("[{open}{}]", items.join(","))
    }
    match tag {
        Tag::Byte(v) => format!("{v}b"),
        Tag::Short(v) => format!("{v}s"),
        Tag::Int(v) => v.to_string(),
        Tag::Long(v) => format!("{v}L"),
        Tag::Float(v) => format!("{}f", java_float(*v)),
        Tag::Double(v) => format!("{}d", java_double(*v)),
        Tag::String(v) => quote(v),
        Tag::ByteArray(v) => list("B;", v, |n| format!("{n}B")),
        Tag::IntArray(v) => list("I;", v, i32::to_string),
        Tag::LongArray(v) => list("L;", v, |n| format!("{n}L")),
        Tag::List(v) => list("", v, format_tag),
        Tag::Compound(c) => {
            let items: Vec<String> = c
                .iter()
                .map(|(k, v)| format!("{}:{}", format_key(k), format_tag(v)))
                .collect();
            format!("{{{}}}", items.join(","))
        }
    }
}

/// Ключ без кавычек (`[A-Za-z0-9._+-]+`).
pub fn plain_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c))
}

/// `StringTagVisitor.handleKeyEscape`: ключ не должен читаться числом или логическим.
fn format_key(key: &str) -> String {
    let word = key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '.' || c == '_')
        && !key.eq_ignore_ascii_case("true")
        && !key.eq_ignore_ascii_case("false");
    if word && plain_key(key) {
        key.to_owned()
    } else {
        quote(key)
    }
}

/// `StringTag.quoteAndEscape`: кавычки — те, которых в тексте не было первыми.
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    let mut quote = None;
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' | '\'' => {
                let q = *quote.get_or_insert(if c == '"' { '\'' } else { '"' });
                if q == c {
                    out.push('\\');
                }
                out.push(c);
            }
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if c < ' ' => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    let q = quote.unwrap_or('"');
    format!("{q}{out}{q}")
}

/// `Double.toString`.
pub fn java_double(v: f64) -> String {
    java_number(v, format!("{v:?}"), format!("{v:E}"))
}

/// `Float.toString`.
pub fn java_float(v: f32) -> String {
    java_number(f64::from(v), format!("{v:?}"), format!("{v:E}"))
}

/// Java пишет степень вне `[10^-3; 10^7)` и дробную часть всегда.
fn java_number(v: f64, plain: String, exponent: String) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if v == 0.0 || (1e-3..1e7).contains(&v.abs()) {
        return if plain.contains('.') {
            plain
        } else {
            format!("{plain}.0")
        };
    }
    match exponent.split_once('E') {
        Some((digits, power)) if !digits.contains('.') => format!("{digits}.0E{power}"),
        _ => exponent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ключ с двоеточием без кавычек обратно не читается.
    #[test]
    fn namespaced_keys_are_quoted() {
        let text = r#"{"minecraft:oak_log":"axis",plain:1}"#;
        let tag = parse_value(text).unwrap();
        assert_eq!(parse_value(&format_tag(&tag)), Some(tag.clone()));
        assert!(format_tag(&tag).contains(r#""minecraft:oak_log":"axis""#));
        assert!(format_tag(&tag).contains("plain:1"));
    }

    /// Числа и строки печатаются как в Java.
    #[test]
    fn tags_print_like_java() {
        let shown = |tag: Tag| format_tag(&tag);
        assert_eq!(shown(Tag::Double(4.0)), "4.0d");
        assert_eq!(shown(Tag::Double(1.0e10)), "1.0E10d");
        assert_eq!(shown(Tag::Double(1.25e-5)), "1.25E-5d");
        assert_eq!(shown(Tag::Double(0.001)), "0.001d");
        assert_eq!(shown(Tag::Double(1234567.5)), "1234567.5d");
        assert_eq!(shown(Tag::Float(0.1)), "0.1f");
        assert_eq!(shown(Tag::String("it's".into())), "\"it's\"");
        assert_eq!(shown(Tag::String("a \"b\" 'c'".into())), r#"'a "b" \'c\''"#);
        assert_eq!(shown(Tag::String("a\nb".into())), r#""a\nb""#);
        assert_eq!(shown(Tag::ByteArray(vec![1, 2])), "[B;1B,2B]");
    }

    #[test]
    fn nested_snbt_is_capped() {
        let shallow = format!("{}1{}", "{a:".repeat(8), "}".repeat(8));
        assert!(parse_value(&shallow).is_some());
        let deep = format!(
            "{}1{}",
            "{a:".repeat(MAX_SNBT_DEPTH + 1),
            "}".repeat(MAX_SNBT_DEPTH + 1)
        );
        assert!(parse_value(&deep).is_none());
    }

    /// Скобки в строках вложенности не добавляют, а соседи её не копят.
    #[test]
    fn brackets_inside_strings_do_not_count() {
        let text = format!("[{}]", vec![r#"{a:"[[[{{{",b:[1]}"#; 200].join(","));
        assert!(parse_value(&text).is_some());
    }

    #[test]
    fn escapes_read_back() {
        let tag = Tag::String("a\t\u{1}\r\n \\ \u{8}".into());
        assert_eq!(parse_value(&format_tag(&tag)), Some(tag));
        assert_eq!(
            parse_value(r#""\x41\u0042\U00000043\s""#),
            Some(Tag::String("ABC ".into()))
        );
        assert_eq!(
            compound_prefix("{a:1} tail"),
            Some((Compound::from([("a".into(), Tag::Int(1))]), 5))
        );
    }
}
