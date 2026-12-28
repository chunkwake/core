//! NBT цветным текстом: `NbtUtils.toPrettyComponent`.

use super::snbt;
use chunkwake_world::nbt::{Compound, Tag};
use serde_json::{Value, json};

/// Глубже ветка сворачивается в `<...>`.
const MAX_DEPTH: usize = 64;
/// Длиннее список обрывается на `<...>`.
const MAX_LIST: usize = 128;

/// `TextComponentTagVisitor`: пустой корень, части — в `extra`.
pub(crate) fn pretty(tag: &Tag) -> Value {
    show(tag, true)
}

/// То же без цветов (`PlainStyling`, поле `plain` компонента `nbt`).
pub(crate) fn plain(tag: &Tag) -> Value {
    show(tag, false)
}

fn show(tag: &Tag, colored: bool) -> Value {
    let mut out = Printer {
        parts: Vec::new(),
        colored,
    };
    out.tag(tag, 0);
    json!({"text": "", "extra": out.parts})
}

struct Printer {
    parts: Vec<Value>,
    colored: bool,
}

#[chunkwake_units::own_unit]
impl Printer {
    fn push(&mut self, text: &str) {
        self.parts.push(json!({"text": text}));
    }

    fn paint(&mut self, text: &str, color: &str) {
        self.parts.push(self.painted(text, color));
    }

    fn painted(&self, text: &str, color: &str) -> Value {
        if self.colored {
            json!({"text": text, "color": color})
        } else {
            json!({"text": text})
        }
    }

    /// Число и красная буква его типа.
    fn number(&mut self, text: &str, suffix: &str) {
        self.paint(text, "gold");
        if !suffix.is_empty() {
            self.paint(suffix, "red");
        }
    }

    fn tag(&mut self, tag: &Tag, depth: usize) {
        match tag {
            Tag::Byte(v) => self.number(&v.to_string(), "b"),
            Tag::Short(v) => self.number(&v.to_string(), "s"),
            Tag::Int(v) => self.number(&v.to_string(), ""),
            Tag::Long(v) => self.number(&v.to_string(), "L"),
            Tag::Float(v) => self.number(&snbt::java_float(*v), "f"),
            Tag::Double(v) => self.number(&snbt::java_double(*v), "d"),
            Tag::String(v) => {
                let quoted = snbt::quote(v);
                let (quote, inner) = unquoted(&quoted);
                self.push(quote);
                self.paint(inner, "green");
                self.push(quote);
            }
            Tag::ByteArray(v) => self.array("B", "b", v),
            Tag::IntArray(v) => self.array("I", "", v),
            Tag::LongArray(v) => self.array("L", "L", v),
            Tag::List(items) => self.list(items, depth),
            Tag::Compound(map) => self.compound(map, depth),
        }
    }

    fn array<T: ToString>(&mut self, prefix: &str, suffix: &str, items: &[T]) {
        self.push("[");
        self.paint(prefix, "red");
        self.push(";");
        for (i, item) in items.iter().take(MAX_LIST).enumerate() {
            self.push(" ");
            self.number(&item.to_string(), suffix);
            if i + 1 != items.len() {
                self.push(",");
            }
        }
        if items.len() > MAX_LIST {
            self.paint("<...>", "gray");
        }
        self.push("]");
    }

    fn list(&mut self, items: &[Tag], depth: usize) {
        self.push("[");
        if !items.is_empty() && depth >= MAX_DEPTH {
            self.paint("<...>", "gray");
        } else if items.len() >= 8 || items.iter().all(|tag| snbt::number(tag).is_some()) {
            for (i, item) in items.iter().enumerate() {
                if i != 0 {
                    self.push(",");
                    self.push(" ");
                }
                self.tag(item, depth + 1);
            }
        } else {
            for (i, item) in items.iter().enumerate() {
                self.push("");
                self.tag(item, depth + 1);
                if i + 1 != items.len() {
                    self.push(",");
                    self.push(" ");
                }
            }
        }
        self.push("]");
    }

    fn compound(&mut self, map: &Compound, depth: usize) {
        self.push("{");
        if !map.is_empty() && depth >= MAX_DEPTH {
            self.paint("<...>", "gray");
        } else {
            let mut entries: Vec<_> = map.iter().collect();
            // `CompoundTag` хранит ключи в `HashMap`, и порядок виден игроку.
            entries.sort_by_key(|(key, _)| bucket(key, map.len()));
            for (i, (key, value)) in entries.into_iter().enumerate() {
                self.push("");
                self.key(key);
                self.push(":");
                self.push(" ");
                self.tag(value, depth + 1);
                if i + 1 != map.len() {
                    self.push(",");
                    self.push(" ");
                }
            }
        }
        self.push("}");
    }

    fn key(&mut self, key: &str) {
        if snbt::plain_key(key) {
            return self.paint(key, "aqua");
        }
        let quoted = snbt::quote(key);
        let (quote, inner) = unquoted(&quoted);
        let inner = self.painted(inner, "aqua");
        self.parts
            .push(json!({"text": quote, "extra": [inner, {"text": quote}]}));
    }
}

/// Корзина ключа в `java.util.HashMap` из `len` записей.
fn bucket(key: &str, len: usize) -> u32 {
    let hash = key
        .encode_utf16()
        .fold(0_u32, |h, c| h.wrapping_mul(31).wrapping_add(c.into()));
    let mut size = 16;
    while len * 4 > size * 3 {
        size *= 2;
    }
    (hash ^ (hash >> 16)) & (size as u32 - 1)
}

/// Кавычка и то, что внутри.
fn unquoted(quoted: &str) -> (&str, &str) {
    (&quoted[..1], &quoted[1..quoted.len() - 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &Value) -> String {
        let mut out = value["text"].as_str().unwrap_or_default().to_owned();
        for part in value["extra"].as_array().into_iter().flatten() {
            out += &text(part);
        }
        out
    }

    fn shown(snbt: &str) -> String {
        text(&pretty(&snbt::parse_value(snbt).unwrap()))
    }

    #[test]
    fn lists_and_compounds_read_like_vanilla() {
        assert_eq!(shown("{a:1b,b:[1.5d,2.0d]}"), "{a: 1b, b: [1.5d, 2.0d]}");
        assert_eq!(shown("[I;1,2]"), "[I; 1, 2]");
        assert_eq!(shown("[B;1b,2b]"), "[B; 1b, 2b]");
        assert_eq!(shown("{'a b':\"it's\"}"), r#"{"a b": "it's"}"#);
        assert_eq!(shown("{}"), "{}");
        assert_eq!(shown("[]"), "[]");
    }

    #[test]
    fn colors_match_the_rich_style() {
        let value = pretty(&snbt::parse_value("{a:1b}").unwrap());
        assert_eq!(
            value["extra"],
            json!([
                {"text": "{"},
                {"text": ""},
                {"text": "a", "color": "aqua"},
                {"text": ":"},
                {"text": " "},
                {"text": "1", "color": "gold"},
                {"text": "b", "color": "red"},
                {"text": "}"},
            ])
        );
        assert!(!plain(&Tag::Byte(1)).to_string().contains("color"));
    }

    #[test]
    fn long_arrays_and_deep_trees_fold() {
        let long = text(&pretty(&Tag::IntArray(vec![0; 129])));
        assert!(long.ends_with(" 0,<...>]"), "{long}");
        let mut deep = Tag::Compound(Compound::from([("a".into(), Tag::Int(1))]));
        for _ in 0..MAX_DEPTH {
            deep = Tag::List(vec![deep]);
        }
        assert!(text(&pretty(&deep)).contains("{<...>}"));
    }
}
