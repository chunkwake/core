//! Ванильные селекторы целей: `@s`, `@p`, `@n`, `@r`, `@a`, `@e` с аргументами.
//!
//! Разбор повторяет `EntitySelectorParser` и `EntitySelectorOptions`: те же
//! значения, отрицания (`!` стоит у значения, а не у ключа) и ошибки. Селектор
//! разбирается в фильтр и применяется к снимку целей; всё, чего в снимке нет
//! (NBT, команда, счёт, достижения, предикаты), отвечает [`Facts`].

use super::args::ArgError;
use chunkwake_world::nbt::{Compound, Tag};

/// Кого видит команда: игрок или сущность.
#[derive(Clone, Debug)]
pub struct Target {
    pub uuid: uuid::Uuid,
    /// Имя игрока, а у остальных — тип (`minecraft:cow`).
    pub name: String,
    pub entity_id: i32,
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// `None` — моб или предмет, а не игрок.
    pub game_mode: Option<u8>,
    /// Метки сущности (`Tags`).
    pub tags: Vec<String>,
    /// Готовое имя сущности с наведением; выборка заполняет его сама.
    pub label: Option<serde_json::Value>,
    /// Мир сущности, если это не мир команды: `@e` ищет по всем.
    pub away: Option<crate::play::Dimension>,
}

impl Target {
    /// Имя цели в сообщении (`Entity.getDisplayName`).
    pub fn shown(&self) -> serde_json::Value {
        if let Some(label) = &self.label {
            return label.clone();
        }
        if self.game_mode.is_some() || !self.name.contains(':') {
            return serde_json::json!({ "text": self.name });
        }
        super::selector_facts::kind_name(&self.name)
    }
}

/// Сведения о цели, которых нет в снимке. Спрашиваются только теми условиями,
/// которым нужны, и после дешёвых проверок.
pub trait Facts {
    /// `Entity.getPlainTextName`: бирка либо название вида.
    fn plain_name(&self, target: &Target) -> String {
        target.name.clone()
    }
    /// Ширина и высота рамки.
    fn size(&self, _target: &Target) -> (f64, f64) {
        (0.6, 1.8)
    }
    /// Цель в мире, где выполняется команда.
    fn same_world(&self, _target: &Target) -> bool {
        true
    }
    fn level(&self, _target: &Target) -> i32 {
        0
    }
    fn team(&self, _target: &Target) -> Option<String> {
        None
    }
    fn score(&self, _target: &Target, _objective: &str) -> Option<i32> {
        None
    }
    fn nbt(&self, _target: &Target) -> Compound {
        Compound::new()
    }
    /// Вид входит в тег `entity_type`.
    fn type_tag(&self, _kind: &str, _tag: &str) -> bool {
        false
    }
    /// Достижение (`None`) или его критерий; `None` в ответе — такого нет.
    fn advancement(&self, _target: &Target, _id: &str, _criterion: Option<&str>) -> Option<bool> {
        None
    }
    fn predicate(&self, _target: &Target, _id: &str) -> bool {
        false
    }
}

/// Без мира: только то, что есть в самом снимке.
pub struct NoFacts;

impl Facts for NoFacts {}

/// Вид селектора.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `@s` — тот, кто выполнил команду.
    Self_,
    /// `@p` — ближайший игрок.
    Nearest,
    /// `@n` — ближайшая сущность.
    NearestEntity,
    /// `@r` — случайный игрок.
    Random,
    /// `@a` — все игроки.
    AllPlayers,
    /// `@e` — все сущности.
    AllEntities,
    /// Имя игрока или UUID любой сущности.
    Named,
}

/// Порядок выдачи нескольких целей.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Arbitrary,
    Nearest,
    Furthest,
    Random,
}

/// Условие на достижение: целиком или по критериям.
#[derive(Clone, Debug, PartialEq)]
enum Progress {
    Done(bool),
    Criteria(Vec<(String, bool)>),
}

/// Условие, которое добавляет опция селектора. `bool` — «ожидается совпадение».
#[derive(Clone, Debug)]
enum Rule {
    Name(String, bool),
    GameMode(u8, bool),
    Team(String, bool),
    Type(String, bool),
    TypeTag(String, bool),
    Tag(String, bool),
    Nbt(Compound, bool),
    Scores(Vec<(String, (i32, i32))>),
    Advancements(Vec<(String, Progress)>),
    Predicate(String, bool),
}

impl Rule {
    /// Очередь проверки: снимок, потом замки, потом NBT и предикаты.
    fn cost(&self) -> u8 {
        match self {
            Rule::GameMode(..) | Rule::Type(..) | Rule::Tag(..) => 0,
            Rule::TypeTag(..) => 1,
            Rule::Name(..) | Rule::Team(..) | Rule::Scores(_) | Rule::Advancements(_) => 2,
            Rule::Nbt(..) => 3,
            Rule::Predicate(..) => 4,
        }
    }
}

/// `InvertableSetOptionState`: одно положительное значение либо сколько угодно
/// отрицательных.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Limitation {
    #[default]
    None,
    Single,
    Multiple,
}

impl Limitation {
    fn allows(self, negated: bool) -> bool {
        if negated {
            self != Limitation::Single
        } else {
            self == Limitation::None
        }
    }

    fn mark(&mut self, negated: bool) {
        *self = if negated {
            Limitation::Multiple
        } else {
            Limitation::Single
        };
    }
}

/// Какие опции уже встретились: от них зависит `isn't applicable here`.
#[derive(Default)]
struct Seen {
    name: Limitation,
    gamemode: Limitation,
    team: Limitation,
    kind: Limitation,
    kind_tags: Vec<String>,
    limit: bool,
    sort: bool,
    scores: bool,
    advancements: bool,
}

/// Разобранный селектор.
#[derive(Clone, Debug)]
pub struct Selector {
    pub kind: Kind,
    pub name: String,
    /// Только одна цель (`@p`, `@n`, `@r`, имя и явный `limit=1`).
    pub single: bool,
    /// В выборку могут попасть не-игроки (`includesEntities`).
    pub entities: bool,
    pub sort: Sort,
    pub limit: Option<usize>,
    /// `EntitySelectorParser.parseNameOrUUID`: токен оказался UUID.
    pub uuid: Option<uuid::Uuid>,
    /// `x`, `y`, `z`: меняют только названные координаты начала отсчёта.
    origin: [Option<f64>; 3],
    /// `dx`, `dy`, `dz`: рамка от начала отсчёта.
    volume: [Option<f64>; 3],
    distance: Option<(f64, f64)>,
    level: Option<(i32, i32)>,
    /// `x_rotation` — наклон, `y_rotation` — поворот.
    pitch: Option<(f32, f32)>,
    yaw: Option<(f32, f32)>,
    /// `type=player` и селекторы игроков.
    players_only: bool,
    rules: Vec<Rule>,
}

/// `UUID.fromString`: пять групп, ведущие нули необязательны.
fn lax_uuid(token: &str) -> Option<uuid::Uuid> {
    let mut value = 0u128;
    let mut groups = 0;
    for (group, bits) in token.split('-').zip([32, 16, 16, 16, 48, 0]) {
        if bits == 0 || group.is_empty() || group.starts_with('+') {
            return None;
        }
        let part = u64::from_str_radix(group, 16).ok()? & ((1u64 << bits) - 1);
        value = value << bits | u128::from(part);
        groups += 1;
    }
    (groups == 5).then(|| uuid::Uuid::from_u128(value))
}

/// `StringReader` над аргументами селектора.
struct Reader<'a> {
    text: &'a str,
    at: usize,
}

fn expected(symbol: char) -> ArgError {
    ArgError::with("parsing.expected", vec![symbol.to_string().into()])
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += self.peek().map_or(0, char::len_utf8);
        }
    }

    /// Съесть символ, если он следующий.
    fn eat(&mut self, symbol: char) -> bool {
        let hit = self.peek() == Some(symbol);
        if hit {
            self.at += symbol.len_utf8();
        }
        hit
    }

    fn expect(&mut self, symbol: char) -> Result<(), ArgError> {
        if self.eat(symbol) {
            Ok(())
        } else {
            Err(expected(symbol))
        }
    }

    fn take(&mut self, allowed: impl Fn(char) -> bool) -> &'a str {
        let rest = &self.text[self.at..];
        let end = rest.find(|c| !allowed(c)).unwrap_or(rest.len());
        self.at += end;
        &rest[..end]
    }

    /// `readUnquotedString`: пустая строка — законный ответ.
    fn unquoted(&mut self) -> &'a str {
        self.take(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+'))
    }

    /// `readString`: в кавычках с экранированием либо без них.
    fn string(&mut self) -> Result<String, ArgError> {
        let Some(quote @ ('"' | '\'')) = self.peek() else {
            return Ok(self.unquoted().to_owned());
        };
        self.at += 1;
        let mut out = String::new();
        let mut escaped = false;
        while let Some(c) = self.peek() {
            self.at += c.len_utf8();
            if escaped {
                if c != quote && c != '\\' {
                    return Err(ArgError::with(
                        "parsing.quote.escape",
                        vec![c.to_string().into()],
                    ));
                }
                out.push(c);
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == quote {
                return Ok(out);
            } else {
                out.push(c);
            }
        }
        Err(ArgError::new("parsing.quote.expected.end"))
    }

    /// `Identifier.read`: без пространства — `minecraft`.
    fn id(&mut self) -> Result<String, ArgError> {
        let raw = self.take(|c| {
            c.is_ascii_digit() || c.is_ascii_lowercase() || matches!(c, '_' | ':' | '/' | '.' | '-')
        });
        let (namespace, path) = raw.split_once(':').unwrap_or(("minecraft", raw));
        if path.contains(':') || namespace.contains('/') {
            return Err(ArgError::new("argument.id.invalid"));
        }
        let namespace = if namespace.is_empty() {
            "minecraft"
        } else {
            namespace
        };
        Ok(format!("{namespace}:{path}"))
    }

    fn boolean(&mut self) -> Result<bool, ArgError> {
        match self.string()?.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            "" => Err(ArgError::new("parsing.bool.expected")),
            other => Err(ArgError::with("parsing.bool.invalid", vec![other.into()])),
        }
    }

    fn double(&mut self) -> Result<f64, ArgError> {
        let raw = self.take(|c| c.is_ascii_digit() || matches!(c, '-' | '.'));
        if raw.is_empty() {
            return Err(ArgError::new("parsing.double.expected"));
        }
        raw.parse()
            .map_err(|_| ArgError::with("parsing.double.invalid", vec![raw.into()]))
    }

    /// `shouldInvertValue`.
    fn negated(&mut self) -> bool {
        self.skip_ws();
        let hit = self.eat('!');
        if hit {
            self.skip_ws();
        }
        hit
    }

    /// Компаунд SNBT целиком, со скобками и кавычками внутри.
    fn compound(&mut self) -> Result<Compound, ArgError> {
        let rest = &self.text[self.at..];
        if !rest.starts_with('{') {
            return Err(expected('{'));
        }
        let (mut depth, mut quote, mut escaped) = (0i32, None, false);
        for (i, c) in rest.char_indices() {
            if let Some(q) = quote {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
                continue;
            }
            match c {
                '"' | '\'' => quote = Some(c),
                '{' | '[' => depth += 1,
                '}' | ']' => {
                    depth -= 1;
                    if depth == 0 {
                        let raw = &rest[..=i];
                        self.at += raw.len();
                        return match super::snbt::parse_value(raw) {
                            Some(Tag::Compound(c)) => Ok(c),
                            _ => Err(ArgError::new("argument.nbt.expected.compound")),
                        };
                    }
                }
                _ => {}
            }
        }
        Err(expected('}'))
    }

    /// Число границы: точка входит в него, если это не начало `..`.
    fn bound<T: std::str::FromStr>(
        &mut self,
        invalid: &'static str,
    ) -> Result<Option<T>, ArgError> {
        let rest = &self.text[self.at..];
        let bytes = rest.as_bytes();
        let end = (0..bytes.len())
            .find(|&i| match bytes[i] {
                b'0'..=b'9' | b'-' => false,
                b'.' => bytes.get(i + 1) == Some(&b'.'),
                _ => true,
            })
            .unwrap_or(bytes.len());
        let raw = &rest[..end];
        if raw.is_empty() {
            return Ok(None);
        }
        self.at += end;
        raw.parse()
            .map(Some)
            .map_err(|_| ArgError::with(invalid, vec![raw.into()]))
    }

    /// `MinMaxBounds.fromReader`: `5`, `1..5`, `..5`, `5..`.
    fn range<T: std::str::FromStr + PartialOrd + Copy>(
        &mut self,
        invalid: &'static str,
    ) -> Result<(Option<T>, Option<T>), ArgError> {
        let empty = || ArgError::new("argument.range.empty");
        if self.peek().is_none() {
            return Err(empty());
        }
        let min = self.bound(invalid)?;
        let max = if self.text[self.at..].starts_with("..") {
            self.at += 2;
            self.bound(invalid)?
        } else {
            min
        };
        match (min, max) {
            (None, None) => Err(empty()),
            (Some(a), Some(b)) if a > b => Err(ArgError::new("argument.range.swapped")),
            pair => Ok(pair),
        }
    }

    fn ints(&mut self) -> Result<(Option<i32>, Option<i32>), ArgError> {
        self.range("parsing.int.invalid")
    }

    /// `{ключ=значение,…}`.
    fn map<T>(
        &mut self,
        mut entry: impl FnMut(&mut Self) -> Result<T, ArgError>,
    ) -> Result<Vec<T>, ArgError> {
        let mut out = Vec::new();
        self.expect('{')?;
        self.skip_ws();
        while self.peek().is_some_and(|c| c != '}') {
            self.skip_ws();
            out.push(entry(self)?);
            self.skip_ws();
            if !self.eat(',') {
                break;
            }
            self.skip_ws();
        }
        self.expect('}')?;
        Ok(out)
    }

    /// `=` с пробелами вокруг.
    fn equals(&mut self) -> Result<(), ArgError> {
        self.skip_ws();
        self.expect('=')?;
        self.skip_ws();
        Ok(())
    }
}

#[chunkwake_units::own_unit]
impl Selector {
    /// Разбор токена селектора, имени игрока или UUID.
    pub fn parse(token: &str) -> Result<Self, ArgError> {
        let Some(body) = token.strip_prefix('@') else {
            return Self::named(token);
        };
        let mut chars = body.chars();
        let (kind, players, sort) = match chars.next() {
            None => return Err(ArgError::new("argument.entity.selector.missing")),
            Some('p') => (Kind::Nearest, true, Sort::Nearest),
            Some('n') => (Kind::NearestEntity, false, Sort::Nearest),
            Some('r') => (Kind::Random, true, Sort::Random),
            Some('a') => (Kind::AllPlayers, true, Sort::Arbitrary),
            Some('e') => (Kind::AllEntities, false, Sort::Arbitrary),
            Some('s') => (Kind::Self_, false, Sort::Arbitrary),
            Some(other) => {
                return Err(ArgError::with(
                    "argument.entity.selector.unknown",
                    vec![format!("@{other}").into()],
                ));
            }
        };
        let mut selector = Self::blank(kind, sort);
        selector.entities = !players;
        selector.players_only = players;
        selector.single = matches!(kind, Kind::Nearest | Kind::NearestEntity | Kind::Random);
        let rest = chars.as_str();
        if rest.is_empty() {
            return Ok(selector);
        }
        let mut reader = Reader { text: rest, at: 0 };
        if !reader.eat('[') {
            return Err(ArgError::new("command.expected.separator"));
        }
        selector.options(&mut reader)?;
        if reader.peek().is_some() {
            return Err(ArgError::new("command.expected.separator"));
        }
        selector.rules.sort_by_key(Rule::cost);
        Ok(selector)
    }

    fn blank(kind: Kind, sort: Sort) -> Self {
        Self {
            kind,
            name: String::new(),
            single: false,
            entities: false,
            sort,
            limit: None,
            uuid: None,
            origin: [None; 3],
            volume: [None; 3],
            distance: None,
            level: None,
            pitch: None,
            yaw: None,
            players_only: false,
            rules: Vec::new(),
        }
    }

    /// `parseNameOrUUID`: имя длиннее 16 знаков игроку не принадлежит.
    fn named(token: &str) -> Result<Self, ArgError> {
        let mut selector = Self::blank(Kind::Named, Sort::Arbitrary);
        selector.uuid = lax_uuid(token);
        selector.entities = selector.uuid.is_some();
        selector.single = true;
        if selector.uuid.is_none() && (token.is_empty() || token.chars().count() > 16) {
            return Err(ArgError::new("argument.entity.invalid"));
        }
        token.clone_into(&mut selector.name);
        Ok(selector)
    }

    fn options(&mut self, r: &mut Reader<'_>) -> Result<(), ArgError> {
        let mut seen = Seen {
            // `limitToType(PLAYER)` у селекторов игроков ставит вид, а не
            // занимает опцию: `@a[type=player]` допустим.
            ..Seen::default()
        };
        r.skip_ws();
        while r.peek().is_some_and(|c| c != ']') {
            r.skip_ws();
            let key = r.string()?;
            self.applicable(&key, &seen)?;
            r.skip_ws();
            if !r.eat('=') {
                return Err(ArgError::with(
                    "argument.entity.options.valueless",
                    vec![key.into()],
                ));
            }
            r.skip_ws();
            self.option(&key, r, &mut seen)?;
            r.skip_ws();
            if r.eat(',') {
                r.skip_ws();
                continue;
            }
            if r.peek() != Some(']') {
                return Err(ArgError::new("argument.entity.options.unterminated"));
            }
        }
        if r.eat(']') {
            Ok(())
        } else {
            Err(ArgError::new("argument.entity.options.unterminated"))
        }
    }

    /// `EntitySelectorOptions.get`: неизвестная и неуместная опции различаются.
    fn applicable(&self, key: &str, seen: &Seen) -> Result<(), ArgError> {
        let own = self.kind == Kind::Self_;
        let fits = match key {
            "name" => seen.name != Limitation::Single,
            "distance" => self.distance.is_none(),
            "level" => self.level.is_none(),
            "x" => self.origin[0].is_none(),
            "y" => self.origin[1].is_none(),
            "z" => self.origin[2].is_none(),
            "dx" => self.volume[0].is_none(),
            "dy" => self.volume[1].is_none(),
            "dz" => self.volume[2].is_none(),
            "x_rotation" => self.pitch.is_none(),
            "y_rotation" => self.yaw.is_none(),
            "limit" => !own && !seen.limit,
            "sort" => !own && !seen.sort,
            "gamemode" => seen.gamemode != Limitation::Single,
            "team" => seen.team != Limitation::Single,
            "type" => seen.kind != Limitation::Single,
            "scores" => !seen.scores,
            "advancements" => !seen.advancements,
            "tag" | "nbt" | "predicate" => true,
            _ => {
                return Err(ArgError::with(
                    "argument.entity.options.unknown",
                    vec![key.into()],
                ));
            }
        };
        if fits { Ok(()) } else { Err(inapplicable(key)) }
    }

    fn option(&mut self, key: &str, r: &mut Reader<'_>, seen: &mut Seen) -> Result<(), ArgError> {
        match key {
            "name" => {
                let negated = r.negated();
                let name = r.string()?;
                claim(&mut seen.name, negated, key)?;
                self.rules.push(Rule::Name(name, !negated));
            }
            "distance" => {
                let (min, max) = r.range::<f64>("parsing.double.invalid")?;
                if min.is_some_and(|v| v < 0.0) || max.is_some_and(|v| v < 0.0) {
                    return Err(ArgError::new("argument.entity.options.distance.negative"));
                }
                self.distance = Some((min.unwrap_or(0.0), max.unwrap_or(f64::INFINITY)));
            }
            "level" => {
                let (min, max) = r.ints()?;
                if min.is_some_and(|v| v < 0) || max.is_some_and(|v| v < 0) {
                    return Err(ArgError::new("argument.entity.options.level.negative"));
                }
                self.level = Some((min.unwrap_or(0), max.unwrap_or(i32::MAX)));
                self.only_players();
            }
            "x" | "y" | "z" => self.origin[axis(key)] = Some(r.double()?),
            "dx" | "dy" | "dz" => self.volume[axis(&key[1..])] = Some(r.double()?),
            "x_rotation" => self.pitch = Some(degrees(r)?),
            "y_rotation" => self.yaw = Some(degrees(r)?),
            "limit" => {
                let raw = r.take(|c| c.is_ascii_digit() || matches!(c, '-' | '.'));
                if raw.is_empty() {
                    return Err(ArgError::new("parsing.int.expected"));
                }
                let limit: i32 = raw
                    .parse()
                    .map_err(|_| ArgError::with("parsing.int.invalid", vec![raw.into()]))?;
                if limit < 1 {
                    return Err(ArgError::new("argument.entity.options.limit.toosmall"));
                }
                self.limit = Some(limit as usize);
                self.single = limit == 1;
                seen.limit = true;
            }
            "sort" => {
                let name = r.unquoted();
                self.sort = match name {
                    "nearest" => Sort::Nearest,
                    "furthest" => Sort::Furthest,
                    "random" => Sort::Random,
                    "arbitrary" => Sort::Arbitrary,
                    _ => {
                        return Err(ArgError::with(
                            "argument.entity.options.sort.irreversible",
                            vec![name.into()],
                        ));
                    }
                };
                seen.sort = true;
            }
            "gamemode" => {
                let negated = r.negated();
                claim(&mut seen.gamemode, negated, key)?;
                let name = r.unquoted();
                let mode = ["survival", "creative", "adventure", "spectator"]
                    .iter()
                    .position(|known| *known == name)
                    .ok_or_else(|| {
                        ArgError::with("argument.entity.options.mode.invalid", vec![name.into()])
                    })?;
                self.only_players();
                self.rules.push(Rule::GameMode(mode as u8, !negated));
            }
            "team" => {
                let negated = r.negated();
                let name = r.unquoted().to_owned();
                claim(&mut seen.team, negated, key)?;
                self.rules.push(Rule::Team(name, !negated));
            }
            "type" => self.type_option(r, seen)?,
            "tag" => {
                let negated = r.negated();
                self.rules
                    .push(Rule::Tag(r.unquoted().to_owned(), !negated));
            }
            "nbt" => {
                let negated = r.negated();
                self.rules.push(Rule::Nbt(r.compound()?, !negated));
            }
            "scores" => {
                let scores = r.map(|r| {
                    let objective = r.unquoted().to_owned();
                    r.equals()?;
                    let (min, max) = r.ints()?;
                    Ok((
                        objective,
                        (min.unwrap_or(i32::MIN), max.unwrap_or(i32::MAX)),
                    ))
                })?;
                if !scores.is_empty() {
                    self.rules.push(Rule::Scores(scores));
                }
                seen.scores = true;
            }
            "advancements" => {
                let wanted = r.map(|r| {
                    let id = r.id()?;
                    r.equals()?;
                    let progress = if r.peek() == Some('{') {
                        Progress::Criteria(r.map(|r| {
                            let name = r.unquoted().to_owned();
                            r.equals()?;
                            Ok((name, r.boolean()?))
                        })?)
                    } else {
                        Progress::Done(r.boolean()?)
                    };
                    Ok((id, progress))
                })?;
                if !wanted.is_empty() {
                    self.rules.push(Rule::Advancements(wanted));
                    self.only_players();
                }
                seen.advancements = true;
            }
            _ => {
                let negated = r.negated();
                self.rules.push(Rule::Predicate(r.id()?, !negated));
            }
        }
        Ok(())
    }

    fn type_option(&mut self, r: &mut Reader<'_>, seen: &mut Seen) -> Result<(), ArgError> {
        let negated = r.negated();
        if r.eat('#') {
            if seen.kind == Limitation::Single {
                return Err(inapplicable("type"));
            }
            let tag = r.id()?;
            if seen.kind_tags.contains(&tag) {
                return Err(inapplicable("type"));
            }
            seen.kind = Limitation::Multiple;
            seen.kind_tags.push(tag.clone());
            self.rules.push(Rule::TypeTag(tag, !negated));
            return Ok(());
        }
        if !seen.kind.allows(negated) {
            return Err(inapplicable("type"));
        }
        let kind = r.id()?;
        if kind == "minecraft:player" && !negated {
            self.only_players();
        }
        seen.kind.mark(negated);
        self.rules.push(Rule::Type(kind, !negated));
        Ok(())
    }

    /// `setIncludesEntities(false)`.
    fn only_players(&mut self) {
        self.entities = false;
    }

    /// Виды из `type=`: неизвестный вид — ошибка разбора, но список видов есть
    /// только у сервера.
    pub fn check_types(&self, known: impl Fn(&str) -> bool) -> Result<(), ArgError> {
        for rule in &self.rules {
            if let Rule::Type(kind, _) = rule
                && !known(kind)
            {
                return Err(ArgError::with(
                    "argument.entity.options.type.invalid",
                    vec![kind.as_str().into()],
                ));
            }
        }
        Ok(())
    }

    /// Отбор и сортировка по снимку целей.
    ///
    /// `source` — кто выполнил команду (для `@s`), `at` — точка выполнения:
    /// от неё считаются расстояния, рамка и порядок.
    pub fn apply(
        &self,
        source: Option<&Target>,
        at: Option<[f64; 3]>,
        targets: &[Target],
        facts: &dyn Facts,
    ) -> Vec<Target> {
        let base = at.or_else(|| source.map(|s| s.pos)).unwrap_or([0.0; 3]);
        let origin: [f64; 3] = std::array::from_fn(|i| self.origin[i].unwrap_or(base[i]));
        if self.kind == Kind::Self_ {
            return source
                .filter(|t| self.matches(t, origin, facts))
                .cloned()
                .into_iter()
                .collect();
        }
        // Снимок перебирается без клонирования: клонируются только совпавшие.
        let mut out: Vec<&Target> = targets
            .iter()
            .filter(|t| match (self.kind, self.uuid) {
                (Kind::Named, Some(uuid)) => t.uuid == uuid,
                (Kind::Named, None) => {
                    t.game_mode.is_some() && t.name.eq_ignore_ascii_case(&self.name)
                }
                _ => self.matches(t, origin, facts),
            })
            .collect();
        let limit = self
            .limit
            .unwrap_or(if self.single { 1 } else { usize::MAX });
        match self.sort {
            Sort::Nearest => out.sort_by(|a, b| {
                squared(a.pos, origin)
                    .total_cmp(&squared(b.pos, origin))
                    .then(a.entity_id.cmp(&b.entity_id))
            }),
            Sort::Furthest => out.sort_by(|a, b| {
                squared(b.pos, origin)
                    .total_cmp(&squared(a.pos, origin))
                    .then(a.entity_id.cmp(&b.entity_id))
            }),
            Sort::Random => {
                use rand::seq::SliceRandom;
                out.shuffle(&mut rand::thread_rng());
            }
            Sort::Arbitrary => {}
        }
        out.truncate(limit);
        out.into_iter().cloned().collect()
    }

    /// `isWorldLimited`: условия на место отбирают только в мире команды.
    fn world_limited(&self) -> bool {
        self.distance.is_some()
            || self.origin.iter().any(Option::is_some)
            || self.volume.iter().any(Option::is_some)
    }

    /// Ищет ли селектор сущности во всех мирах сразу.
    pub fn spans_worlds(&self) -> bool {
        self.entities
            && !self.players_only
            && !matches!(self.kind, Kind::Self_ | Kind::Named)
            && !self.world_limited()
    }

    /// Подходит ли цель под условия селектора.
    fn matches(&self, target: &Target, origin: [f64; 3], facts: &dyn Facts) -> bool {
        if self.players_only && target.game_mode.is_none() {
            return false;
        }
        if let Some((min, max)) = self.distance {
            // Сравнение по квадрату: корень нужен только для ответа.
            let d = squared(target.pos, origin);
            if d < min * min || d > max * max {
                return false;
            }
        }
        let within = |range: Option<(f32, f32)>, angle: f32| {
            range.is_none_or(|(lo, hi)| {
                let angle = wrap_degrees(angle);
                if lo > hi {
                    angle >= lo || angle <= hi
                } else {
                    angle >= lo && angle <= hi
                }
            })
        };
        if !within(self.pitch, target.pitch) || !within(self.yaw, target.yaw) {
            return false;
        }
        if self.volume.iter().any(Option::is_some) {
            // `createAabb`: рамка от точки со сдвигом, единица добавляется
            // всегда; цель подходит, если задевает её своей рамкой.
            let (w, h) = facts.size(target);
            let half = [w / 2.0, 0.0, w / 2.0];
            let up = [w / 2.0, h, w / 2.0];
            for i in 0..3 {
                let d = self.volume[i].unwrap_or(0.0);
                let (lo, hi) = (origin[i] + d.min(0.0), origin[i] + d.max(0.0) + 1.0);
                if target.pos[i] - half[i] >= hi || target.pos[i] + up[i] <= lo {
                    return false;
                }
            }
        }
        if self.world_limited() && !facts.same_world(target) {
            return false;
        }
        if let Some((min, max)) = self.level
            && (target.game_mode.is_none() || !(min..=max).contains(&facts.level(target)))
        {
            return false;
        }
        self.rules.iter().all(|rule| passes(rule, target, facts))
    }

    /// Ожидается ровно одна цель: `@p`, `@n`, `@r`, имя, `limit=1`.
    pub fn expects_single(&self) -> bool {
        self.single
    }

    /// `EntityArgument.entity()` такой селектор не примет.
    pub fn many(&self) -> bool {
        !self.expects_single() && self.kind != Kind::Self_
    }

    /// Кому хватит одной цели.
    pub fn wants_one(&self) -> bool {
        self.single
    }

    /// Есть ли в селекторе условия или порядок, которые нельзя пропустить.
    pub fn is_plain(&self) -> bool {
        self.rules.is_empty()
            && !self.world_limited()
            && self.level.is_none()
            && self.pitch.is_none()
            && self.yaw.is_none()
    }

    /// Вид селектора (`@s` и `@p` нужны вызывающему без полного снимка).
    pub fn kind(&self) -> Kind {
        self.kind
    }
}

fn inapplicable(key: &str) -> ArgError {
    ArgError::with("argument.entity.options.inapplicable", vec![key.into()])
}

fn claim(state: &mut Limitation, negated: bool, key: &str) -> Result<(), ArgError> {
    if !state.allows(negated) {
        return Err(inapplicable(key));
    }
    state.mark(negated);
    Ok(())
}

fn axis(key: &str) -> usize {
    match key {
        "x" => 0,
        "y" => 1,
        _ => 2,
    }
}

/// `createRotationPredicate`: пропущенные границы — 0 и 359 градусов.
fn degrees(r: &mut Reader<'_>) -> Result<(f32, f32), ArgError> {
    let (min, max) = r.range::<f32>("parsing.float.invalid")?;
    Ok((
        wrap_degrees(min.unwrap_or(0.0)),
        wrap_degrees(max.unwrap_or(359.0)),
    ))
}

fn passes(rule: &Rule, target: &Target, facts: &dyn Facts) -> bool {
    let kind = || {
        if target.game_mode.is_some() {
            "minecraft:player"
        } else {
            target.name.as_str()
        }
    };
    match rule {
        Rule::Name(name, want) => (facts.plain_name(target) == *name) == *want,
        // Не игрок не проходит и отрицание.
        Rule::GameMode(mode, want) => target.game_mode.is_some_and(|m| (m == *mode) == *want),
        Rule::Team(name, want) => (facts.team(target).unwrap_or_default() == *name) == *want,
        Rule::Type(id, want) => (kind() == id) == *want,
        Rule::TypeTag(tag, want) => facts.type_tag(kind(), tag) == *want,
        Rule::Tag(tag, want) => {
            let hit = if tag.is_empty() {
                target.tags.is_empty()
            } else {
                target.tags.contains(tag)
            };
            hit == *want
        }
        Rule::Nbt(nbt, want) => {
            let held = Tag::Compound(facts.nbt(target));
            crate::snbt::compare_compound(nbt, &held) == *want
        }
        Rule::Scores(scores) => scores.iter().all(|(objective, (min, max))| {
            facts
                .score(target, objective)
                .is_some_and(|v| (*min..=*max).contains(&v))
        }),
        Rule::Advancements(wanted) => {
            target.game_mode.is_some()
                && wanted.iter().all(|(id, progress)| match progress {
                    Progress::Done(want) => facts.advancement(target, id, None) == Some(*want),
                    Progress::Criteria(list) => {
                        facts.advancement(target, id, None).is_some()
                            && list.iter().all(|(name, want)| {
                                facts.advancement(target, id, Some(name)) == Some(*want)
                            })
                    }
                })
        }
        Rule::Predicate(id, want) => facts.predicate(target, id) == *want,
    }
}

/// Квадрат расстояния: для отбора и сортировки корень не нужен.
fn squared(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dy, dz) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    dx * dx + dy * dy + dz * dz
}

/// `Mth.wrapDegrees`: угол в `[-180, 180)`.
fn wrap_degrees(deg: f32) -> f32 {
    let deg = deg % 360.0;
    if deg >= 180.0 {
        deg - 360.0
    } else if deg < -180.0 {
        deg + 360.0
    } else {
        deg
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(name: &str, pos: [f64; 3], game_mode: Option<u8>) -> Target {
        Target {
            uuid: uuid::Uuid::nil(),
            name: name.into(),
            entity_id: 1,
            pos,
            yaw: 0.0,
            pitch: 0.0,
            game_mode,
            tags: Vec::new(),
            label: None,
            away: None,
        }
    }

    fn world() -> Vec<Target> {
        let mut cow = target("minecraft:cow", [3.0, 0.0, 0.0], None);
        cow.tags = vec!["herd".into()];
        cow.yaw = 170.0;
        vec![
            target("Alice", [0.0, 0.0, 0.0], Some(0)),
            target("Bob", [10.0, 0.0, 0.0], Some(1)),
            target("Carol", [100.0, 0.0, 0.0], Some(0)),
            cow,
            target("minecraft:pig", [4.0, 0.0, 0.0], None),
        ]
    }

    /// Ответы мира для условий, которых нет в снимке.
    struct Known;

    impl Facts for Known {
        fn plain_name(&self, t: &Target) -> String {
            match t.name.as_str() {
                "minecraft:cow" => "Big Cow".into(),
                other => other.into(),
            }
        }
        fn level(&self, t: &Target) -> i32 {
            i32::from(t.name == "Bob") * 30
        }
        fn team(&self, t: &Target) -> Option<String> {
            (t.name == "Bob").then(|| "red".into())
        }
        fn score(&self, t: &Target, objective: &str) -> Option<i32> {
            match (t.name.as_str(), objective) {
                ("Alice", "a") => Some(3),
                ("Alice", "b") => Some(-2),
                ("Bob", "a") => Some(3),
                _ => None,
            }
        }
        fn nbt(&self, t: &Target) -> Compound {
            Compound::from([
                ("Kind".into(), Tag::String(t.name.clone())),
                ("OnGround".into(), Tag::Byte(1)),
            ])
        }
        fn type_tag(&self, kind: &str, tag: &str) -> bool {
            tag == "minecraft:farm" && matches!(kind, "minecraft:cow" | "minecraft:pig")
        }
        fn advancement(&self, t: &Target, id: &str, criterion: Option<&str>) -> Option<bool> {
            (id == "minecraft:story/root" && criterion.is_none_or(|c| c == "table"))
                .then(|| t.name == "Alice")
        }
        fn predicate(&self, t: &Target, id: &str) -> bool {
            id == "my:near" && t.pos[0] < 5.0
        }
    }

    fn names(query: &str) -> Vec<String> {
        let mut out: Vec<String> = Selector::parse(query)
            .unwrap_or_else(|e| panic!("{query}: {e:?}"))
            .apply(None, None, &world(), &Known)
            .into_iter()
            .map(|t| t.name.trim_start_matches("minecraft:").to_owned())
            .collect();
        out.sort();
        out
    }

    fn error(query: &str) -> &'static str {
        Selector::parse(query).expect_err(query).key
    }

    #[test]
    fn default_kinds() {
        assert_eq!(names("@a"), ["Alice", "Bob", "Carol"]);
        assert_eq!(names("@p"), ["Alice"]);
        assert_eq!(names("@n[x=3]"), ["cow"]);
        assert_eq!(names("@r").len(), 1);
        assert_eq!(names("bob"), ["Bob"]);
        assert_eq!(names("@e").len(), 5);
        assert_eq!(names("@p[limit=2]"), ["Alice", "Bob"]);
    }

    #[test]
    fn random_player_is_not_always_the_first() {
        assert!((0..200).any(|_| names("@r") != ["Alice"]));
    }

    #[test]
    fn at_self_without_source_or_with_failed_filter_is_empty() {
        let me = target("Alice", [0.0; 3], Some(0));
        let run = |query: &str, source: Option<&Target>| {
            Selector::parse(query)
                .unwrap()
                .apply(source, None, &world(), &Known)
                .len()
        };
        assert_eq!(run("@s", None), 0);
        assert_eq!(run("@s", Some(&me)), 1);
        assert_eq!(run("@s[tag=x]", Some(&me)), 0);
        assert_eq!(run("@s[type=player]", Some(&me)), 1);
    }

    #[test]
    fn negations_stand_at_the_value_and_add_up() {
        assert_eq!(names("@e[type=!player,type=!cow]"), ["pig"]);
        assert_eq!(names("@e[type=!cow,type=!pig]"), ["Alice", "Bob", "Carol"]);
        assert_eq!(names("@a[name=!Alice,name=!Bob]"), ["Carol"]);
        assert_eq!(names("@a[gamemode=!creative]"), ["Alice", "Carol"]);
        assert_eq!(names("@e[tag=!herd,type=!player]"), ["pig"]);
        assert_eq!(names("@e[tag=,type=!player]"), ["pig"]);
        assert_eq!(names("@e[tag=!]"), ["cow"]);
        assert_eq!(names("@a[team=!]"), ["Bob"]);
        assert_eq!(names("@a[team=]"), ["Alice", "Carol"]);
        assert_eq!(names("@a[team=!red]"), ["Alice", "Carol"]);
        assert_eq!(names("@e[type=!#farm]"), ["Alice", "Bob", "Carol"]);
        assert_eq!(names("@e[type=#farm,type=!cow]"), ["pig"]);
    }

    #[test]
    fn names_are_exact_and_may_be_quoted() {
        assert_eq!(names("@e[name=\"Big Cow\"]"), ["cow"]);
        assert_eq!(names("@e[ name = 'Big Cow' , limit = 1 ]"), ["cow"]);
        assert!(names("@a[name=alice]").is_empty(), "регистр важен");
        assert!(names("@a[name=A]").is_empty(), "шаблонов в ванили нет");
    }

    #[test]
    fn scores_levels_nbt_advancements_and_predicates() {
        assert_eq!(names("@a[scores={a=1..5,b=..0}]"), ["Alice"]);
        assert_eq!(names("@a[scores={a=3}]"), ["Alice", "Bob"]);
        assert!(
            names("@a[scores={c=0}]").is_empty(),
            "нет счёта — не подходит"
        );
        assert_eq!(names("@a[level=30..]"), ["Bob"]);
        assert_eq!(
            names("@e[nbt={Kind:\"minecraft:pig\",OnGround:1b}]"),
            ["pig"]
        );
        assert_eq!(names("@e[nbt=!{Kind:\"minecraft:pig\"}]").len(), 4);
        assert_eq!(names("@a[advancements={story/root=true}]"), ["Alice"]);
        assert_eq!(
            names("@a[advancements={story/root={table=false}}]"),
            ["Bob", "Carol"]
        );
        assert!(names("@a[advancements={story/none=false}]").is_empty());
        assert_eq!(names("@e[predicate=my:near]"), ["Alice", "cow", "pig"]);
        assert_eq!(names("@e[predicate=!my:near]"), ["Bob", "Carol"]);
    }

    #[test]
    fn distance_volume_and_partial_origin() {
        assert_eq!(names("@a[distance=10]"), ["Bob"]);
        assert_eq!(names("@a[distance=..10]"), ["Alice", "Bob"]);
        assert_eq!(names("@a[x=100,distance=..1]"), ["Carol"]);
        // Рамка 1×1×1 от точки задевает рамку цели шириной 0,6.
        assert_eq!(names("@e[x=3.2,y=0,z=0,dx=0]"), ["cow", "pig"]);
        assert_eq!(names("@e[x=5,dx=-1.5]"), ["pig"]);
        // Точка выполнения важнее позиции игрока.
        let near = Selector::parse("@a[distance=..1]").unwrap().apply(
            Some(&world()[0]),
            Some([10.0, 0.0, 0.0]),
            &world(),
            &Known,
        );
        assert_eq!(near.len(), 1);
        assert_eq!(near[0].name, "Bob");
    }

    #[test]
    fn rotations_wrap_around() {
        assert_eq!(names("@e[y_rotation=100..160]"), Vec::<String>::new());
        assert_eq!(names("@e[y_rotation=160..200]"), ["cow"]);
        assert_eq!(names("@e[y_rotation=-10..10]").len(), 4);
        assert_eq!(names("@e[x_rotation=0]").len(), 5);
    }

    #[test]
    fn sorting_and_limits() {
        let run = |query: &str| -> Vec<String> {
            Selector::parse(query)
                .unwrap()
                .apply(None, None, &world(), &Known)
                .into_iter()
                .map(|t| t.name)
                .collect()
        };
        assert_eq!(run("@a[sort=furthest,limit=1]"), ["Carol"]);
        assert_eq!(run("@a[sort=nearest]"), ["Alice", "Bob", "Carol"]);
        assert_eq!(run("@a[sort=furthest,limit=2]"), ["Carol", "Bob"]);
        assert_eq!(run("@a[limit=2]").len(), 2);
    }

    #[test]
    fn bad_selectors_use_vanilla_keys() {
        for (query, key) in [
            ("@", "argument.entity.selector.missing"),
            ("@q", "argument.entity.selector.unknown"),
            ("@a[limit=0]", "argument.entity.options.limit.toosmall"),
            (
                "@a[sort=sideways]",
                "argument.entity.options.sort.irreversible",
            ),
            ("@a[distance=x]", "argument.range.empty"),
            (
                "@a[distance=-1]",
                "argument.entity.options.distance.negative",
            ),
            ("@a[distance=5..1]", "argument.range.swapped"),
            ("@a[level=-1]", "argument.entity.options.level.negative"),
            ("@a[level=1.5]", "parsing.int.invalid"),
            ("@a[unknown=1]", "argument.entity.options.unknown"),
            ("@a[gamemode=hard]", "argument.entity.options.mode.invalid"),
            ("@a[limit]", "argument.entity.options.valueless"),
            ("@a[limit=1", "argument.entity.options.unterminated"),
            (
                "@a[limit=1,limit=2]",
                "argument.entity.options.inapplicable",
            ),
            ("@s[limit=1]", "argument.entity.options.inapplicable"),
            ("@s[sort=nearest]", "argument.entity.options.inapplicable"),
            (
                "@e[type=cow,type=pig]",
                "argument.entity.options.inapplicable",
            ),
            (
                "@e[type=!cow,type=pig]",
                "argument.entity.options.inapplicable",
            ),
            ("@a[name=A,name=!B]", "argument.entity.options.inapplicable"),
            ("abcdefghijklmnopq", "argument.entity.invalid"),
        ] {
            assert_eq!(error(query), key, "{query}");
        }
    }

    #[test]
    fn unknown_type_is_reported_with_its_full_name() {
        let s = Selector::parse("@e[type=!cow,type=!dog]").unwrap();
        let error = s.check_types(|k| k == "minecraft:cow").unwrap_err();
        assert_eq!(error.key, "argument.entity.options.type.invalid");
        assert_eq!(error.with, ["minecraft:dog"]);
        assert!(s.check_types(|_| true).is_ok());
    }

    #[test]
    fn entity_flag_follows_the_options() {
        let entities = |q: &str| Selector::parse(q).unwrap().entities;
        assert!(entities("@e"));
        assert!(entities("@n"));
        assert!(entities("@s"));
        assert!(!entities("@a"));
        assert!(!entities("Alice"));
        assert!(!entities("@e[type=player]"));
        assert!(entities("@e[type=!player]"));
        assert!(!entities("@e[gamemode=creative]"));
        assert!(entities("0-0-0-0-1"));
    }
}
