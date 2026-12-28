//! Текстовые компоненты (JSON Adventure → сетевой NBT) и дерево команд Brigadier.

use crate::Writer;
use crate::configuration::{modified_utf8, write_nbt_string_root};
use serde_json::Value;

const TAG_END: u8 = 0;
const TAG_BYTE: u8 = 1;
const TAG_INT: u8 = 3;
const TAG_LONG: u8 = 4;
const TAG_DOUBLE: u8 = 6;
const TAG_STRING: u8 = 8;
const TAG_LIST: u8 = 9;
const TAG_COMPOUND: u8 = 10;

/// `system_chat` с компонентом в JSON (как его отдаёт `GsonComponentSerializer`).
/// Неразборный JSON уходит как простой текст.
pub fn system_chat_json(id: i32, json: &str, overlay: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    match serde_json::from_str::<Value>(json) {
        Ok(v) => write_component(&mut w, &v),
        Err(_) => write_nbt_string_root(&mut w, json),
    }
    w.bool(overlay);
    w.buf
}

/// `ClientboundDisconnectPacket` в play: причина — JSON-компонент.
pub fn disconnect_json(id: i32, json: &str) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    match serde_json::from_str::<Value>(json) {
        Ok(v) => write_component(&mut w, &v),
        Err(_) => write_nbt_string_root(&mut w, json),
    }
    w.buf
}

/// Компонент как безымянный корень сетевого NBT.
pub fn write_component(w: &mut Writer, v: &Value) {
    match v {
        Value::String(s) => write_nbt_string_root(w, s),
        Value::Object(_) => {
            w.u8(TAG_COMPOUND);
            compound_body(w, v);
        }
        // Массив — первый элемент с остальными в `extra`.
        Value::Array(items) => {
            w.u8(TAG_COMPOUND);
            str_entry(w, "text", "");
            named(w, "extra", &Value::Array(items.clone()));
            w.u8(TAG_END);
        }
        other => write_nbt_string_root(w, &scalar_text(other)),
    }
}

/// Безымянный корень сетевого NBT → JSON (для текстовых компонентов от клиента).
/// Байт становится `bool` при 0/1 (флаги стиля), массивы — списками чисел.
pub fn read_component(r: &mut crate::Reader) -> crate::Result<Value> {
    let tag = r.u8()?;
    read_payload(r, tag, 0)
}

fn read_nbt_string(r: &mut crate::Reader) -> crate::Result<String> {
    let len = r.u16()? as usize;
    Ok(String::from_utf8_lossy(r.bytes(len)?).into_owned())
}

fn read_payload(r: &mut crate::Reader, tag: u8, depth: u32) -> crate::Result<Value> {
    if depth > 64 {
        return Err(crate::ProtocolError::BadLength(depth as i32));
    }
    Ok(match tag {
        1 => match r.u8()? as i8 {
            0 => Value::Bool(false),
            1 => Value::Bool(true),
            b => Value::from(b),
        },
        2 => Value::from(r.u16()? as i16),
        3 => Value::from(r.i32()?),
        4 => Value::from(r.i64()?),
        5 => Value::from(r.f32()? as f64),
        6 => Value::from(r.f64()?),
        7 => {
            let len = bounded_len(r, 1)?;
            Value::from(
                r.bytes(len)?
                    .iter()
                    .map(|&b| b as i8 as i64)
                    .collect::<Vec<_>>(),
            )
        }
        8 => Value::String(read_nbt_string(r)?),
        9 => {
            let inner = r.u8()?;
            let n = bounded_len(r, 1)?;
            let mut out = Vec::with_capacity(n);
            for _ in 0..n {
                out.push(match read_payload(r, inner, depth + 1)? {
                    // `ListTag.tryUnwrap`: элемент разнородного списка.
                    Value::Object(mut map) if map.len() == 1 && map.contains_key("") => {
                        map.remove("").unwrap_or_default()
                    }
                    item => item,
                });
            }
            Value::Array(out)
        }
        10 => {
            let mut map = serde_json::Map::new();
            let mut count = 0usize;
            loop {
                let t = r.u8()?;
                if t == TAG_END {
                    break;
                }
                count += 1;
                if count > MAX_COMPONENT_ITEMS {
                    return Err(crate::ProtocolError::BadLength(count as i32));
                }
                let k = read_nbt_string(r)?;
                map.insert(k, read_payload(r, t, depth + 1)?);
            }
            Value::Object(map)
        }
        11 => {
            let n = bounded_len(r, 4)?;
            let mut out = Vec::with_capacity(n);
            for _ in 0..n {
                out.push(Value::from(r.i32()?));
            }
            Value::Array(out)
        }
        12 => {
            let n = bounded_len(r, 8)?;
            let mut out = Vec::with_capacity(n);
            for _ in 0..n {
                out.push(Value::from(r.i64()?));
            }
            Value::Array(out)
        }
        t => return Err(crate::ProtocolError::BadLength(t as i32)),
    })
}

/// Больше этого числа элементов в одном NBT-списке или массиве текстового
/// компонента не бывает: даже огромная книга или описание укладываются в
/// сотни. Предел не даёт одному пакету раздуть `Vec<Value>` в сотни мегабайт.
const MAX_COMPONENT_ITEMS: usize = 1 << 16;

/// Длина массива или списка NBT из пакета.
///
/// Каждый элемент занимает хотя бы `width` байт, а весь массив обязан
/// поместиться в оставшееся тело. Без этого `i32::MAX` в длине заставлял
/// цикл крутиться до конца пакета и растить `Vec<Value>` на каждый байт.
fn bounded_len(r: &mut crate::Reader, width: usize) -> crate::Result<usize> {
    let n = r.i32()?;
    if n < 0
        || n as usize > MAX_COMPONENT_ITEMS
        || (n as usize).saturating_mul(width) > r.remaining().len()
    {
        return Err(crate::ProtocolError::BadLength(n));
    }
    Ok(n as usize)
}

fn scalar_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn tag_of(v: &Value) -> u8 {
    match v {
        Value::Bool(_) => TAG_BYTE,
        Value::Number(n) if n.is_i64() => {
            if i32::try_from(n.as_i64().unwrap_or(0)).is_ok() {
                TAG_INT
            } else {
                TAG_LONG
            }
        }
        Value::Number(_) => TAG_DOUBLE,
        Value::String(_) | Value::Null => TAG_STRING,
        Value::Array(_) => TAG_LIST,
        Value::Object(_) => TAG_COMPOUND,
    }
}

fn name(w: &mut Writer, s: &str) {
    let b = modified_utf8(s);
    w.u16(b.len() as u16);
    w.buf.extend_from_slice(&b);
}

fn str_entry(w: &mut Writer, key: &str, s: &str) {
    w.u8(TAG_STRING);
    name(w, key);
    name(w, s);
}

fn named(w: &mut Writer, key: &str, v: &Value) {
    w.u8(tag_of(v));
    name(w, key);
    payload(w, v);
}

fn compound_body(w: &mut Writer, v: &Value) {
    if let Value::Object(map) = v {
        for (k, x) in map {
            if !x.is_null() {
                named(w, k, x);
            }
        }
    }
    w.u8(TAG_END);
}

fn payload(w: &mut Writer, v: &Value) {
    match v {
        Value::Bool(b) => {
            w.u8(*b as u8);
        }
        Value::Number(n) => match tag_of(v) {
            TAG_INT => {
                w.i32(n.as_i64().unwrap_or(0) as i32);
            }
            TAG_LONG => {
                w.i64(n.as_i64().unwrap_or(0));
            }
            _ => {
                w.f64(n.as_f64().unwrap_or(0.0));
            }
        },
        Value::String(s) => name(w, s),
        Value::Null => name(w, ""),
        Value::Object(_) => compound_body(w, v),
        Value::Array(items) => list(w, items),
    }
}

/// Текст компонента для лога: `text` и `extra`; у `translate` — ключ и аргументы.
pub fn plain_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(plain_text).collect(),
        Value::Object(o) => {
            let mut out = match (o.get("text"), o.get("translate")) {
                (Some(t), _) => plain_text(t),
                (None, Some(Value::String(key))) => {
                    let args: Vec<String> = o
                        .get("with")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().map(plain_text).collect())
                        .unwrap_or_default();
                    if args.is_empty() {
                        key.clone()
                    } else {
                        format!("{key} {}", args.join(" "))
                    }
                }
                _ => String::new(),
            };
            if let Some(extra) = o.get("extra") {
                out += &plain_text(extra);
            }
            out
        }
        other => other.to_string(),
    }
}

/// Текст для консоли сервера: ключ `translate` подставляется в строку из `en_us`.
///
/// Клиенту по-прежнему уходит ключ. В логе оператор видит фразу.
/// Нет строки в словаре — ключ и аргументы через запятую, не слипшаяся строка.
pub fn console_line(v: &Value, lang: &std::collections::HashMap<String, String>) -> String {
    match v {
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| console_line(item, lang))
            .collect::<Vec<_>>()
            .join(""),
        Value::Object(object) => {
            let mut out = if let Some(Value::String(key)) = object.get("translate") {
                let args = object
                    .get("with")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .map(|item| console_line(item, lang))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if let Some(template) = lang.get(key) {
                    apply_format(template, &args)
                } else if let Some(text) = object.get("text") {
                    console_line(text, lang)
                } else if args.is_empty() {
                    key.clone()
                } else {
                    format!("{key}: {}", args.join(", "))
                }
            } else if let Some(text) = object.get("text") {
                console_line(text, lang)
            } else {
                String::new()
            };
            if let Some(extra) = object.get("extra") {
                out.push_str(&console_line(extra, lang));
            }
            out
        }
        other => other.to_string(),
    }
}

/// Подстановка `%s`, `%1$s` и `%%`, как в строках перевода Minecraft.
pub fn apply_format(template: &str, args: &[String]) -> String {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    let mut next = 0usize;
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        match chars.peek().copied() {
            Some('%') => {
                chars.next();
                out.push('%');
            }
            Some(digit) if digit.is_ascii_digit() => {
                let mut index = 0usize;
                while let Some(digit) = chars.peek().copied().filter(|ch| ch.is_ascii_digit()) {
                    chars.next();
                    index = index * 10 + (digit as usize - '0' as usize);
                }
                if chars.peek() == Some(&'$') {
                    chars.next();
                }
                if chars.peek() == Some(&'s') {
                    chars.next();
                }
                if let Some(arg) = index.checked_sub(1).and_then(|index| args.get(index)) {
                    out.push_str(arg);
                }
            }
            Some('s') => {
                chars.next();
                if let Some(arg) = args.get(next) {
                    out.push_str(arg);
                }
                next += 1;
            }
            _ => out.push('%'),
        }
    }
    out
}

/// Список NBT однороден: одинаковые скаляры — как есть, иначе каждый элемент —
/// compound, а не-compound завёрнут в `{"": …}` (`ListTag.wrapIfNeeded`).
fn list(w: &mut Writer, items: &[Value]) {
    let first = items.first().map(tag_of).unwrap_or(TAG_END);
    let same = items.iter().all(|x| tag_of(x) == first);
    if same && first != TAG_LIST {
        w.u8(first).i32(items.len() as i32);
        for x in items {
            payload(w, x);
        }
        return;
    }
    w.u8(TAG_COMPOUND).i32(items.len() as i32);
    for x in items {
        match x {
            Value::Object(_) => compound_body(w, x),
            other => {
                named(w, "", other);
                w.u8(TAG_END);
            }
        }
    }
}

const NODE_ROOT: u8 = 0;
const NODE_LITERAL: u8 = 1;
const NODE_ARGUMENT: u8 = 2;
const NODE_EXECUTABLE: u8 = 0x04;
/// У узла есть `redirect`: после детей идёт индекс узла, куда переходит разбор.
const NODE_REDIRECT: u8 = 0x08;
const NODE_CUSTOM_SUGGESTIONS: u8 = 0x10;
/// Для узла нужны права (`isRestricted`): клиент переспросит перед запуском
/// такой команды из текста или диалога.
const NODE_RESTRICTED: u8 = 0x20;

/// Все имена парсеров аргументов в реестре `command_argument_type`.
///
/// Порядок совпадает с ванильным реестром: так проще сверять с
/// `reports/registries.json` и не забыть ни одного типа.
pub const ARGUMENT_TYPES: &[&str] = &[
    "minecraft:angle",
    "minecraft:block_pos",
    "minecraft:block_predicate",
    "minecraft:block_state",
    "minecraft:bool",
    "minecraft:column_pos",
    "minecraft:component",
    "minecraft:context_float_provider",
    "minecraft:context_int_provider",
    "minecraft:dialog",
    "minecraft:dimension",
    "minecraft:double",
    "minecraft:entity",
    "minecraft:entity_anchor",
    "minecraft:feature",
    "minecraft:float",
    "minecraft:float_range",
    "minecraft:function",
    "minecraft:game_profile",
    "minecraft:gamemode",
    "minecraft:greedy_string",
    "minecraft:heightmap",
    "minecraft:hex_color",
    "minecraft:int_range",
    "minecraft:integer",
    "minecraft:item_predicate",
    "minecraft:item_slot",
    "minecraft:item_slots",
    "minecraft:item_stack",
    "minecraft:long",
    "minecraft:loot_modifier",
    "minecraft:loot_predicate",
    "minecraft:loot_table",
    "minecraft:message",
    "minecraft:nbt_compound_tag",
    "minecraft:nbt_path",
    "minecraft:nbt_tag",
    "minecraft:objective",
    "minecraft:objective_criteria",
    "minecraft:operation",
    "minecraft:particle",
    "minecraft:pattern",
    "minecraft:quoted_string",
    "minecraft:resource",
    "minecraft:resource_location",
    "minecraft:resource_or_tag",
    "minecraft:resource_selector",
    "minecraft:rotation",
    "minecraft:score_holder",
    "minecraft:scoreboard_slot",
    "minecraft:slot_source",
    "minecraft:style",
    "minecraft:swing_animation",
    "minecraft:swizzle",
    "minecraft:team",
    "minecraft:team_color",
    "minecraft:template_mirror",
    "minecraft:template_rotation",
    "minecraft:time",
    "minecraft:uuid",
    "minecraft:vec2",
    "minecraft:vec3",
    "minecraft:word",
];

/// Виды подсказок в реестре `command_suggestion_type`.
const SUGGESTION_TYPES: &[&str] = &[
    "minecraft:ask_server",
    "minecraft:available_sounds",
    "minecraft:literal",
    "minecraft:post_effects",
    "minecraft:summonable_entities",
];

/// Наборы контекста лута в реестре `context_key_set`, которые называет дерево.
const LOOT_CONTEXTS: &[&str] = &[
    "minecraft:chest",
    "minecraft:command_compute_default",
    "minecraft:command_compute_entity",
    "minecraft:command_compute_position",
    "minecraft:command_modifier",
    "minecraft:command_predicate",
    "minecraft:command_slot_source",
    "minecraft:fishing",
];

/// ID из реестров, которыми дерево команд описывает аргументы:
/// `command_argument_type`, `command_suggestion_type` и `context_key_set`.
///
/// Имена трёх реестров не пересекаются, поэтому таблица одна.
#[derive(Clone, Debug, Default)]
pub struct CommandParsers {
    ids: std::collections::HashMap<&'static str, i32>,
}

impl CommandParsers {
    /// Собирает таблицу из замыкания «реестр, имя → ID»; отсутствующий тип —
    /// ошибка.
    pub fn load<E>(
        mut lookup: impl FnMut(&'static str, &'static str) -> Result<i32, E>,
    ) -> Result<Self, E> {
        let mut ids = std::collections::HashMap::with_capacity(ARGUMENT_TYPES.len());
        for (registry, names) in [
            ("command_argument_type", ARGUMENT_TYPES),
            ("command_suggestion_type", SUGGESTION_TYPES),
            ("context_key_set", LOOT_CONTEXTS),
        ] {
            for name in names {
                ids.insert(*name, lookup(registry, name)?);
            }
        }
        Ok(Self { ids })
    }

    /// ID типа; 0 — таблица не заполнена (тесты, сервер без данных).
    pub fn id(&self, name: &str) -> i32 {
        self.ids.get(name).copied().unwrap_or(0)
    }

    /// Подставляет ID вручную: нужно тестам и минимальным сборкам.
    pub fn set(&mut self, name: &'static str, id: i32) {
        self.ids.insert(name, id);
    }
}

/// Откуда клиент берёт подсказки вместо обычных для типа аргумента.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suggestion {
    AskServer,
    AvailableSounds,
    PostEffects,
    SummonableEntities,
    /// Готовые варианты.
    Literal(&'static [&'static str]),
}

impl Suggestion {
    /// Имя вида в реестре `command_suggestion_type`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::AskServer => "minecraft:ask_server",
            Self::AvailableSounds => "minecraft:available_sounds",
            Self::PostEffects => "minecraft:post_effects",
            Self::SummonableEntities => "minecraft:summonable_entities",
            Self::Literal(_) => "minecraft:literal",
        }
    }
}

/// Узел дерева Brigadier. `exec` — команду можно выполнить на этом узле.
///
/// `redirect` — имя корневой команды, куда узел передаёт разбор (ванильные
/// алиасы `tell` → `msg` и цикл `execute`). Клиент по нему подсказывает
/// аргументы чужой ветки, а сервер — продолжает разбор.
#[derive(Clone, Debug)]
pub enum Node {
    Literal {
        name: String,
        exec: bool,
        restricted: bool,
        redirect: Option<String>,
        children: Vec<Node>,
    },
    Argument {
        name: String,
        exec: bool,
        restricted: bool,
        parser: Parser,
        suggestion: Option<Suggestion>,
        redirect: Option<String>,
        children: Vec<Node>,
    },
}

/// Строковый аргумент: как читать слово.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StringMode {
    /// `word`: одно слово без пробелов.
    Word,
    /// `quoted_string`: слово или строка в кавычках.
    Quotable,
    /// `greedy_string`: весь остаток строки.
    Greedy,
}

/// Парсер аргумента со своими свойствами.
///
/// Клиент по типу аргумента выбирает подсветку и подсказки: селекторы,
/// координаты, режимы игры, ключи реестров. `Raw` — тип, у которого свойств
/// нет (или он нам пока не нужен): пишется только ID.
#[derive(Clone, Debug)]
pub enum Parser {
    Bool,
    Double(f64, f64),
    Float(f32, f32),
    /// Целое с минимумом и максимумом.
    Integer(i32, i32),
    Long(i64, i64),
    String(StringMode),
    Angle,
    BlockPos,
    ColumnPos,
    BlockState,
    BlockPredicate,
    /// Координаты; `true` — целое число значит середину блока.
    Vec2(bool),
    Vec3(bool),
    Rotation,
    Anchor,
    /// `minecraft:time`: минимальное значение в тиках.
    Time(i32),
    Gamemode,
    /// `minecraft:game_profile`: имя игрока (в т.ч. офлайн).
    GameProfile,
    /// `minecraft:entity` / `minecraft:game_profile`: только игроки и/или одна цель.
    Entity {
        players_only: bool,
        single: bool,
    },
    /// `minecraft:score_holder`: `multiple` разрешает `*`.
    ScoreHolder {
        multiple: bool,
    },
    Component,
    Message,
    ItemStack,
    ItemPredicate,
    ItemSlot,
    ItemSlots,
    /// Ключ реестра (`minecraft:resource`), например `minecraft:mob_effect`.
    Resource(&'static str),
    ResourceOrTag(&'static str),
    ResourceLocation,
    ResourceSelector(&'static str),
    Objective,
    ObjectiveCriteria,
    Operation,
    Particle,
    ScoreboardSlot,
    Team,
    TeamColor,
    Heightmap,
    Dimension,
    Swizzle,
    TemplateMirror,
    TemplateRotation,
    Uuid,
    IntRange,
    FloatRange,
    Style,
    NbtCompoundTag,
    NbtTag,
    NbtPath,
    /// Аргумент со значением лута: тип и набор контекста (`context_key_set`).
    Loot(&'static str, &'static str),
    Feature,
    Function,
    Dialog,
    HexColor,
    /// Тип без свойств: пишется только ID.
    Raw(&'static str),
}

impl Parser {
    /// Имя типа в реестре `command_argument_type`.
    pub fn kind(&self) -> &'static str {
        match self {
            Parser::Bool => "minecraft:bool",
            Parser::Double(..) => "minecraft:double",
            Parser::Float(..) => "minecraft:float",
            Parser::Integer(..) => "minecraft:integer",
            Parser::Long(..) => "minecraft:long",
            Parser::String(StringMode::Word) => "minecraft:word",
            Parser::String(StringMode::Quotable) => "minecraft:quoted_string",
            Parser::String(StringMode::Greedy) => "minecraft:greedy_string",
            Parser::Angle => "minecraft:angle",
            Parser::BlockPos => "minecraft:block_pos",
            Parser::ColumnPos => "minecraft:column_pos",
            Parser::BlockState => "minecraft:block_state",
            Parser::BlockPredicate => "minecraft:block_predicate",
            Parser::Vec2(_) => "minecraft:vec2",
            Parser::Vec3(_) => "minecraft:vec3",
            Parser::Rotation => "minecraft:rotation",
            Parser::Anchor => "minecraft:entity_anchor",
            Parser::Time(_) => "minecraft:time",
            Parser::Gamemode => "minecraft:gamemode",
            Parser::GameProfile => "minecraft:game_profile",
            Parser::Entity { .. } => "minecraft:entity",
            Parser::ScoreHolder { .. } => "minecraft:score_holder",
            Parser::Component => "minecraft:component",
            Parser::Message => "minecraft:message",
            Parser::ItemStack => "minecraft:item_stack",
            Parser::ItemPredicate => "minecraft:item_predicate",
            Parser::ItemSlot => "minecraft:item_slot",
            Parser::ItemSlots => "minecraft:item_slots",
            Parser::Resource(_) => "minecraft:resource",
            Parser::ResourceOrTag(_) => "minecraft:resource_or_tag",
            Parser::ResourceLocation => "minecraft:resource_location",
            Parser::ResourceSelector(_) => "minecraft:resource_selector",
            Parser::Objective => "minecraft:objective",
            Parser::ObjectiveCriteria => "minecraft:objective_criteria",
            Parser::Operation => "minecraft:operation",
            Parser::Particle => "minecraft:particle",
            Parser::ScoreboardSlot => "minecraft:scoreboard_slot",
            Parser::Team => "minecraft:team",
            Parser::TeamColor => "minecraft:team_color",
            Parser::Heightmap => "minecraft:heightmap",
            Parser::Dimension => "minecraft:dimension",
            Parser::Swizzle => "minecraft:swizzle",
            Parser::TemplateMirror => "minecraft:template_mirror",
            Parser::TemplateRotation => "minecraft:template_rotation",
            Parser::Uuid => "minecraft:uuid",
            Parser::IntRange => "minecraft:int_range",
            Parser::FloatRange => "minecraft:float_range",
            Parser::Style => "minecraft:style",
            Parser::NbtCompoundTag => "minecraft:nbt_compound_tag",
            Parser::NbtTag => "minecraft:nbt_tag",
            Parser::NbtPath => "minecraft:nbt_path",
            Parser::Loot(name, _) => name,
            Parser::Feature => "minecraft:feature",
            Parser::Function => "minecraft:function",
            Parser::Dialog => "minecraft:dialog",
            Parser::HexColor => "minecraft:hex_color",
            Parser::Raw(name) => name,
        }
    }
}

impl Node {
    pub fn name(&self) -> &str {
        match self {
            Node::Literal { name, .. } | Node::Argument { name, .. } => name,
        }
    }

    pub fn literal(name: &str, exec: bool, children: Vec<Node>) -> Self {
        Node::Literal {
            name: name.into(),
            exec,
            restricted: false,
            redirect: None,
            children,
        }
    }
    pub fn argument(name: &str, exec: bool, parser: Parser, children: Vec<Node>) -> Self {
        Node::Argument {
            name: name.into(),
            exec,
            restricted: false,
            parser,
            suggestion: None,
            redirect: None,
            children,
        }
    }

    /// Тот же узел с требованием прав (`NODE_RESTRICTED`).
    pub fn restricted(mut self, value: bool) -> Self {
        match &mut self {
            Node::Literal { restricted, .. } | Node::Argument { restricted, .. } => {
                *restricted = value;
            }
        }
        self
    }

    /// Тот же аргумент с особым источником подсказок.
    pub fn suggests(mut self, value: Option<Suggestion>) -> Self {
        if let Node::Argument { suggestion, .. } = &mut self {
            *suggestion = value;
        }
        self
    }

    /// Тот же узел, передающий разбор другой корневой команде (ванильные
    /// алиасы и цикл `/execute`).
    pub fn redirect_to(mut self, target: &str) -> Self {
        match &mut self {
            Node::Literal { redirect, .. } | Node::Argument { redirect, .. } => {
                *redirect = Some(target.into());
            }
        }
        self
    }

    fn redirect(&self) -> Option<&str> {
        match self {
            Node::Literal { redirect, .. } | Node::Argument { redirect, .. } => redirect.as_deref(),
        }
    }

    fn children(&self) -> &[Node] {
        match self {
            Node::Literal { children, .. } | Node::Argument { children, .. } => children,
        }
    }
}

/// Пакет `commands`: корень с узлами `roots`. Узлы пишутся в порядке обхода в
/// ширину, дети ссылаются на индексы.
pub fn commands_tree(id: i32, roots: &[Node], parsers: CommandParsers) -> Vec<u8> {
    // Плоский список: индекс 0 — корень; у каждого узла — индексы детей.
    let mut flat: Vec<(Option<&Node>, Vec<i32>)> = vec![(None, Vec::new())];
    let mut queue: Vec<(usize, &Node)> = roots.iter().map(|n| (0, n)).collect();
    let mut i = 0;
    while i < queue.len() {
        let (parent, node) = queue[i];
        let index = flat.len();
        flat.push((Some(node), Vec::new()));
        flat[parent].1.push(index as i32);
        queue.extend(node.children().iter().map(|c| (index, c)));
        i += 1;
    }
    // Корни идут первыми и в порядке `roots`: индекс узла — позиция в очереди.
    let root_index = |name: &str| -> Option<i32> {
        roots
            .iter()
            .position(|n| n.name() == name)
            .map(|p| p as i32 + 1)
    };
    let mut w = Writer::new();
    w.var_int(id).var_int(flat.len() as i32);
    for (node, children) in &flat {
        let marks = |exec: bool, restricted: bool| {
            (if exec { NODE_EXECUTABLE } else { 0 })
                | (if restricted { NODE_RESTRICTED } else { 0 })
        };
        let redirect = node.and_then(|n| n.redirect());
        let flag = |base: u8| {
            let mut flags = base;
            if redirect.is_some() {
                flags |= NODE_REDIRECT;
            }
            flags
        };
        match node {
            None => {
                w.u8(NODE_ROOT);
            }
            Some(Node::Literal {
                exec, restricted, ..
            }) => {
                w.u8(flag(NODE_LITERAL | marks(*exec, *restricted)));
            }
            Some(Node::Argument {
                exec,
                restricted,
                suggestion,
                ..
            }) => {
                let custom = if suggestion.is_some() {
                    NODE_CUSTOM_SUGGESTIONS
                } else {
                    0
                };
                w.u8(flag(NODE_ARGUMENT | marks(*exec, *restricted) | custom));
            }
        }
        w.var_int(children.len() as i32);
        for &c in children {
            w.var_int(c);
        }
        // `redirect` идёт между детьми и именем: индекс узла, куда переходит
        // разбор. Неизвестная цель — ошибка сборки, а не молчаливое 0.
        if let Some(target) = redirect {
            let index = root_index(target)
                .unwrap_or_else(|| panic!("redirect на неизвестную команду {target}"));
            w.var_int(index);
        }
        match node {
            None => {}
            Some(Node::Literal { name, .. }) => {
                w.string(name);
            }
            Some(Node::Argument {
                name,
                parser,
                suggestion,
                ..
            }) => {
                w.string(name);
                write_parser(&mut w, parser, &parsers);
                if let Some(suggestion) = suggestion {
                    w.var_int(parsers.id(suggestion.kind()));
                    if let Suggestion::Literal(values) = suggestion {
                        w.var_int(values.len() as i32);
                        for value in *values {
                            w.string(value);
                        }
                    }
                }
            }
        }
    }
    w.var_int(0);
    w.buf
}

/// Границы числа (`MinMaxBounds.Bounds.createStreamCodec`): флаги 1 — есть
/// минимум, 2 — есть максимум, затем сами значения. Крайние значения типа
/// значат «без границы», как в `IntegerArgument` и остальных.
fn write_bounds<T: PartialEq>(
    w: &mut Writer,
    (min, max): (T, T),
    (least, greatest): (T, T),
    write: impl Fn(&mut Writer, T),
) {
    let (has_min, has_max) = (min != least, max != greatest);
    w.u8(u8::from(has_min) | u8::from(has_max) << 1);
    if has_min {
        write(w, min);
    }
    if has_max {
        write(w, max);
    }
}

/// Свойства парсера после его ID (`SerializableArgument.Type` в кодировке сети).
fn write_parser(w: &mut Writer, parser: &Parser, parsers: &CommandParsers) {
    w.var_int(parsers.id(parser.kind()));
    match parser {
        Parser::Bool => {}
        Parser::Double(min, max) => {
            write_bounds(w, (*min, *max), (f64::MIN, f64::MAX), |w, v| {
                w.f64(v);
            });
        }
        Parser::Float(min, max) => {
            write_bounds(w, (*min, *max), (f32::MIN, f32::MAX), |w, v| {
                w.f32(v);
            });
        }
        Parser::Long(min, max) => {
            write_bounds(w, (*min, *max), (i64::MIN, i64::MAX), |w, v| {
                w.i64(v);
            });
        }
        Parser::Integer(min, max) => {
            write_bounds(w, (*min, *max), (i32::MIN, i32::MAX), |w, v| {
                w.i32(v);
            });
        }
        Parser::Time(min) => {
            write_bounds(w, (*min, i32::MAX), (i32::MIN, i32::MAX), |w, v| {
                w.i32(v);
            });
        }
        Parser::Vec2(center) | Parser::Vec3(center) => {
            w.bool(*center);
        }
        Parser::Loot(_, context) => {
            w.var_int(parsers.id(context));
        }
        Parser::Entity {
            players_only,
            single,
        } => {
            // `EntityArgument.Info.serializeToNetwork`: один байт флагов,
            // бит 0 — одна цель, бит 1 — только игроки. Две строки здесь
            // сдвигали весь пакет, и клиент не мог его декодировать.
            let mut flags = 0u8;
            if *single {
                flags |= 1;
            }
            if *players_only {
                flags |= 2;
            }
            w.u8(flags);
        }
        Parser::ScoreHolder { multiple } => {
            w.u8(u8::from(*multiple));
        }
        Parser::Resource(registry)
        | Parser::ResourceOrTag(registry)
        | Parser::ResourceSelector(registry) => {
            w.string(registry);
        }
        Parser::Raw(_)
        | Parser::String(_)
        | Parser::Angle
        | Parser::BlockPos
        | Parser::ColumnPos
        | Parser::BlockState
        | Parser::BlockPredicate
        | Parser::Rotation
        | Parser::Anchor
        | Parser::Gamemode
        | Parser::GameProfile
        | Parser::Component
        | Parser::Message
        | Parser::ItemStack
        | Parser::ItemPredicate
        | Parser::ItemSlot
        | Parser::ItemSlots
        | Parser::ResourceLocation
        | Parser::Objective
        | Parser::ObjectiveCriteria
        | Parser::Operation
        | Parser::Particle
        | Parser::ScoreboardSlot
        | Parser::Team
        | Parser::TeamColor
        | Parser::Heightmap
        | Parser::Dimension
        | Parser::Swizzle
        | Parser::TemplateMirror
        | Parser::TemplateRotation
        | Parser::Uuid
        | Parser::IntRange
        | Parser::FloatRange
        | Parser::Style
        | Parser::NbtCompoundTag
        | Parser::NbtTag
        | Parser::NbtPath
        | Parser::Feature
        | Parser::Function
        | Parser::Dialog
        | Parser::HexColor => {}
    }
}

/// `ClientboundCommandSuggestionsPacket`: заменяемый участок и варианты без подсказок.
pub fn command_suggestions(id: i32, tx: i32, start: i32, len: i32, matches: &[&str]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(tx)
        .var_int(start)
        .var_int(len)
        .var_int(matches.len() as i32);
    for m in matches {
        w.string(m).bool(false);
    }
    w.buf
}

/// Команды плагинов: литерал → greedy-строка аргументов.
pub fn commands(id: i32, names: &[String], greedy_parser: i32) -> Vec<u8> {
    let roots: Vec<Node> = names
        .iter()
        .map(|n| {
            Node::literal(
                n,
                true,
                vec![Node::argument(
                    "args",
                    true,
                    Parser::String(StringMode::Greedy),
                    vec![],
                )],
            )
        })
        .collect();
    let mut parsers = CommandParsers::default();
    parsers.set("minecraft:greedy_string", greedy_parser);
    commands_tree(id, &roots, parsers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_chat_json_keeps_translate_as_compound() {
        for json in [
            r#"{"translate":"chat.type.advancement.task","with":[{"text":"qtless"},{"translate":"advancements.story.mine_stone.title"}]}"#,
            r#"{"translate":"commands.gamerule.set","with":[{"text":"keepInventory"},{"text":"true"}]}"#,
        ] {
            let bytes = system_chat_json(1, json, false);
            assert_eq!(bytes[1], TAG_COMPOUND, "{json}");
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains("translate"), "{text}");
            assert!(!text.contains('{'), "{text}");
        }
    }

    #[test]
    fn component_to_nbt() {
        let p = system_chat_json(
            7,
            r#"{"color":"gold","text":"Hi","bold":true,"extra":["a",{"text":"b"}]}"#,
            false,
        );
        let mut want = vec![7, TAG_COMPOUND];
        let s = |o: &mut Vec<u8>, t: &str| {
            o.extend((t.len() as u16).to_be_bytes());
            o.extend(t.as_bytes());
        };
        // serde_json сортирует ключи.
        want.push(TAG_BYTE);
        s(&mut want, "bold");
        want.push(1);
        want.push(TAG_STRING);
        s(&mut want, "color");
        s(&mut want, "gold");
        want.push(TAG_LIST);
        s(&mut want, "extra");
        want.push(TAG_COMPOUND);
        want.extend(2i32.to_be_bytes());
        // Строка рядом с compound завёрнута в `{"": …}`.
        want.push(TAG_STRING);
        s(&mut want, "");
        s(&mut want, "a");
        want.push(TAG_END);
        want.push(TAG_STRING);
        s(&mut want, "text");
        s(&mut want, "b");
        want.push(TAG_END);
        want.push(TAG_STRING);
        s(&mut want, "text");
        s(&mut want, "Hi");
        want.push(TAG_END);
        want.push(0); // overlay
        assert_eq!(p, want);
    }

    #[test]
    fn plain_string_component() {
        let p = system_chat_json(1, r#""hey""#, true);
        assert_eq!(p, [1, TAG_STRING, 0, 3, b'h', b'e', b'y', 1]);
    }

    /// Длина списка или массива не может превышать оставшееся тело: иначе
    /// клиент одним пакетом заставлял сервер аллоцировать миллионы `Value`.
    #[test]
    fn component_arrays_are_bounded() {
        let read = |bytes: &[u8]| read_component(&mut crate::Reader::new(bytes));
        // Список из двух байт — валиден.
        let ok = [TAG_LIST, TAG_BYTE, 0, 0, 0, 2, 5, 7];
        assert_eq!(read(&ok).unwrap(), serde_json::json!([5, 7]));
        // Отрицательная длина.
        assert!(read(&[TAG_LIST, TAG_BYTE, 0xff, 0xff, 0xff, 0xff]).is_err());
        // Длина больше оставшихся байт.
        assert!(read(&[TAG_LIST, TAG_BYTE, 0, 0, 0, 10, 1, 2]).is_err());
        // 11 — int array, 12 — long array.
        assert!(read(&[11, 0, 0, 0, 2, 0, 0, 0, 1]).is_err());
        assert!(read(&[12, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 1]).is_err());
    }

    #[test]
    fn command_tree() {
        let p = commands(0x10, &["hello".into()], 5);
        let mut want = vec![0x10, 3, NODE_ROOT, 1, 1];
        want.extend([NODE_LITERAL | NODE_EXECUTABLE, 1, 2, 5]);
        want.extend(b"hello");
        want.extend([NODE_ARGUMENT | NODE_EXECUTABLE, 0, 4]);
        want.extend(b"args");
        want.extend([5, 0]);
        assert_eq!(p, want);
    }

    #[test]
    fn command_tree_breadth_first() {
        let roots = [Node::literal(
            "give",
            false,
            vec![Node::argument(
                "item",
                true,
                Parser::ItemStack,
                vec![Node::argument(
                    "count",
                    true,
                    Parser::Integer(1, 64),
                    vec![],
                )],
            )],
        )];
        let mut parsers = CommandParsers::default();
        for (name, id) in [
            ("minecraft:integer", 3),
            ("minecraft:item_stack", 7),
            ("minecraft:resource", 8),
        ] {
            parsers.set(name, id);
        }
        let p = commands_tree(9, &roots, parsers);
        let want: Vec<u8> = [
            vec![9, 4],
            vec![NODE_ROOT, 1, 1],
            vec![NODE_LITERAL, 1, 2, 4],
            b"give".to_vec(),
            vec![NODE_ARGUMENT | NODE_EXECUTABLE, 1, 3, 4],
            b"item".to_vec(),
            vec![7],
            vec![NODE_ARGUMENT | NODE_EXECUTABLE, 0, 5],
            b"count".to_vec(),
            vec![3, 3, 0, 0, 0, 1, 0, 0, 0, 64],
            vec![0],
        ]
        .concat();
        assert_eq!(p, want);
    }

    /// Каждый ванильный тип аргумента есть в таблице: ID не подменяется нулём.
    #[test]
    fn all_argument_types_have_ids() {
        let parsers = CommandParsers::load(|_, name| {
            Ok::<_, ()>(
                ARGUMENT_TYPES
                    .iter()
                    .position(|n| *n == name)
                    .map_or(0, |i| i as i32 + 1),
            )
        })
        .unwrap();
        for (index, name) in ARGUMENT_TYPES.iter().enumerate() {
            assert_eq!(parsers.id(name), index as i32 + 1, "{name}");
        }
    }

    /// Селектор пишется по ванильному формату: `minecraft:entity` — один
    /// байт флагов. Раньше здесь были две строки («players», «multiple»),
    /// и клиент не мог декодировать весь пакет `commands`.
    #[test]
    fn entity_parser_writes_flag_byte() {
        let roots = [Node::literal(
            "kill",
            false,
            vec![Node::argument(
                "targets",
                true,
                Parser::Entity {
                    players_only: true,
                    single: true,
                },
                vec![],
            )],
        )];
        let mut parsers = CommandParsers::default();
        parsers.set("minecraft:entity", 20);
        let p = commands_tree(1, &roots, parsers);
        let want: Vec<u8> = [
            vec![1, 3],
            vec![NODE_ROOT, 1, 1],
            vec![NODE_LITERAL, 1, 2, 4],
            b"kill".to_vec(),
            vec![NODE_ARGUMENT | NODE_EXECUTABLE, 0, 7],
            b"targets".to_vec(),
            vec![20, 0b11],
            vec![0],
        ]
        .concat();
        assert_eq!(p, want);
    }

    /// Читает пакет так, как это делает клиент: любое расхождение в
    /// свойствах парсера сдвигает поток, и узлы перестают разбираться.
    mod decode {
        use super::*;

        /// Ожидаемые свойства парсера в формате сети.
        struct Reader<'a> {
            data: &'a [u8],
            at: usize,
        }

        impl<'a> Reader<'a> {
            fn new(data: &'a [u8]) -> Self {
                Self { data, at: 0 }
            }

            fn u8(&mut self) -> u8 {
                let v = self.data[self.at];
                self.at += 1;
                v
            }

            fn var_int(&mut self) -> i32 {
                let mut value = 0u32;
                for shift in 0..5 {
                    let byte = self.u8();
                    value |= u32::from(byte & 0x7f) << (7 * shift);
                    if byte & 0x80 == 0 {
                        break;
                    }
                }
                value as i32
            }

            fn string(&mut self) -> String {
                let len = self.var_int() as usize;
                let text = String::from_utf8(self.data[self.at..self.at + len].to_vec()).unwrap();
                self.at += len;
                text
            }

            fn f32(&mut self) -> f32 {
                let v = f32::from_be_bytes(self.data[self.at..self.at + 4].try_into().unwrap());
                self.at += 4;
                v
            }

            fn f64(&mut self) -> f64 {
                let v = f64::from_be_bytes(self.data[self.at..self.at + 8].try_into().unwrap());
                self.at += 8;
                v
            }

            fn i32(&mut self) -> i32 {
                let v = i32::from_be_bytes(self.data[self.at..self.at + 4].try_into().unwrap());
                self.at += 4;
                v
            }

            fn i64(&mut self) -> i64 {
                let v = i64::from_be_bytes(self.data[self.at..self.at + 8].try_into().unwrap());
                self.at += 8;
                v
            }
        }

        /// Свойства парсера по его имени — как их читает `ArgumentTypeInfo`.
        fn skip_properties(reader: &mut Reader<'_>, kind: &str, names: &[&str]) {
            let id = reader.var_int();
            let name = names
                .get(id as usize - 1)
                .copied()
                .unwrap_or_else(|| panic!("парсер #{id} вне таблицы"));
            assert_eq!(name, kind, "парсер #{id}");
            match kind {
                "brigadier:bool" => {}
                "brigadier:double" => {
                    let flags = reader.u8();
                    if flags & 1 != 0 {
                        reader.f64();
                    }
                    if flags & 2 != 0 {
                        reader.f64();
                    }
                }
                "brigadier:float" => {
                    let flags = reader.u8();
                    if flags & 1 != 0 {
                        reader.f32();
                    }
                    if flags & 2 != 0 {
                        reader.f32();
                    }
                }
                "brigadier:integer" => {
                    let flags = reader.u8();
                    if flags & 1 != 0 {
                        reader.i32();
                    }
                    if flags & 2 != 0 {
                        reader.i32();
                    }
                }
                "brigadier:long" => {
                    let flags = reader.u8();
                    if flags & 1 != 0 {
                        reader.i64();
                    }
                    if flags & 2 != 0 {
                        reader.i64();
                    }
                }
                "brigadier:string" => {
                    let _ = reader.var_int();
                }
                "minecraft:entity" => {
                    // Один байт: бит 0 — одна цель, бит 1 — только игроки.
                    let _ = reader.u8();
                }
                "minecraft:score_holder" => {
                    let _ = reader.u8();
                }
                "minecraft:time" => {
                    let _ = reader.i32();
                }
                "minecraft:resource"
                | "minecraft:resource_key"
                | "minecraft:resource_or_tag"
                | "minecraft:resource_or_tag_key"
                | "minecraft:resource_selector" => {
                    let _ = reader.string();
                }
                // У остальных типов свойств нет: только ID.
                _ => {}
            }
        }

        /// Полный разбор пакета `commands`; паникует на любом сдвиге.
        pub fn decode(data: &[u8], names: &[&str]) {
            let mut reader = Reader::new(data);
            let _packet_id = reader.var_int();
            let count = reader.var_int();
            assert!(count > 0, "пустой пакет");
            for _ in 0..count {
                let flags = reader.u8();
                let children = reader.var_int();
                for _ in 0..children {
                    let index = reader.var_int();
                    assert!(index < count, "ребёнок {index} вне пакета из {count} узлов");
                }
                // `redirect` читается до имени: индекс узла-цели.
                if flags & NODE_REDIRECT != 0 {
                    let index = reader.var_int();
                    assert!(
                        index < count,
                        "redirect {index} вне пакета из {count} узлов"
                    );
                }
                let node = flags & 0x03;
                if node == NODE_ROOT {
                    continue;
                }
                assert!(
                    node == NODE_LITERAL || node == NODE_ARGUMENT,
                    "неизвестный тип узла {node}"
                );
                let _name = reader.string();
                if node == NODE_ARGUMENT {
                    let kind = names
                        .get(reader.var_int() as usize - 1)
                        .copied()
                        .unwrap_or_else(|| panic!("парсер вне таблицы"));
                    // `skip_properties` перечитает ID; отдаём поток ему.
                    reader.at -= 1;
                    skip_properties(&mut reader, kind, names);
                    if flags & NODE_CUSTOM_SUGGESTIONS != 0 {
                        let _ = reader.string();
                    }
                }
            }
            assert_eq!(reader.var_int(), 0, "нет завершающего корня");
            assert_eq!(reader.at, data.len(), "лишние байты после пакета");
        }
    }

    /// Все парсеры, которые встречаются в нашем дереве, читаются клиентским
    /// разбором: это защита от сдвига свойств (как было с `entity`).
    #[test]
    fn every_parser_decodes_like_the_client() {
        let parsers = CommandParsers::load(|_, name| {
            Ok::<_, ()>(ARGUMENT_TYPES.iter().position(|n| *n == name).unwrap_or(0) as i32 + 1)
        })
        .unwrap();
        // По одному узлу на каждый тип парсера.
        let mut roots = Vec::new();
        for (index, name) in ARGUMENT_TYPES.iter().enumerate() {
            let parser = match *name {
                "brigadier:bool" => Parser::Bool,
                "brigadier:double" => Parser::Double(0.0, 1.0),
                "brigadier:float" => Parser::Float(0.0, 1.0),
                "brigadier:integer" => Parser::Integer(0, 10),
                "brigadier:long" => Parser::Long(0, 10),
                "brigadier:string" => Parser::String(StringMode::Greedy),
                "minecraft:entity" => Parser::Entity {
                    players_only: true,
                    single: false,
                },
                "minecraft:score_holder" => Parser::ScoreHolder { multiple: true },
                "minecraft:time" => Parser::Time(0),
                "minecraft:resource"
                | "minecraft:resource_key"
                | "minecraft:resource_or_tag"
                | "minecraft:resource_or_tag_key"
                | "minecraft:resource_selector" => Parser::Resource("minecraft:test"),
                other => Parser::Raw(Box::leak(other.to_string().into_boxed_str())),
            };
            roots.push(Node::literal(
                &format!("cmd{index}"),
                false,
                vec![Node::argument("arg", true, parser, vec![])],
            ));
        }
        let packet = commands_tree(0x42, &roots, parsers);
        decode::decode(&packet, ARGUMENT_TYPES);
    }

    #[test]
    fn console_line_uses_the_english_template() {
        let mut lang = std::collections::HashMap::new();
        lang.insert("particle.notFound".into(), "Unknown particle: %s".into());
        lang.insert(
            "commands.function.success.single.result".into(),
            "Function '%2$s' returned %1$s".into(),
        );
        let missing = serde_json::json!({
            "translate": "particle.notFound",
            "with": ["minecraft:nope"],
            "color": "red",
        });
        assert_eq!(
            console_line(&missing, &lang),
            "Unknown particle: minecraft:nope"
        );
        let indexed = serde_json::json!({
            "translate": "commands.function.success.single.result",
            "with": ["3", {"text": "foo"}],
        });
        assert_eq!(console_line(&indexed, &lang), "Function 'foo' returned 3");
        assert_eq!(apply_format("100%% done", &[]), "100% done");
        let bare = serde_json::json!({"translate": "missing.key", "with": ["a"]});
        assert_eq!(console_line(&bare, &lang), "missing.key: a");
    }
}
