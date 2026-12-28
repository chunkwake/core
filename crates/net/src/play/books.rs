//! Книги: `edit_book` от клиента (`ServerGamePacketListenerImpl.handleEditBook`
//! → `updateBookContents`/`signBook`) с проверками Paper (размер книги и не
//! чаще раза в секунду), `PlayerEditBookEvent` и открытие подписанной книги
//! (`WrittenBookItem.use` → `ServerPlayer.openItemGui`).

use super::*;
use chunkwake_protocol::components::{self, Book};
use chunkwake_protocol::play::EditBook;

pub(super) const WRITABLE_BOOK: &str = "minecraft:writable_book";
pub(super) const WRITTEN_BOOK: &str = "minecraft:written_book";

/// Paper `item-validation.book-size`: `page-max` 2560 байт и `total-multiplier` 0.98.
const PAGE_MAX: i64 = 2560;
const TOTAL_MULTIPLIER: f64 = 0.98;

/// Проверка размера книги из `handleEditBook` (Paper): суммарные байты UTF-8
/// против бюджета, который растёт с длиной каждой страницы.
pub(super) fn book_size_ok(pages: &[String]) -> bool {
    let multiplier = TOTAL_MULTIPLIER.clamp(0.3, 1.0);
    let mut total: i64 = 0;
    let mut allowed: i64 = PAGE_MAX;
    for page in pages {
        let bytes = page.len() as i64;
        total += bytes;
        // `String.length()` — в UTF-16.
        let length = page.encode_utf16().count();
        let multibytes = if bytes as usize != length {
            page.encode_utf16().filter(|&c| c > 127).count() as i64
        } else {
            0
        };
        allowed = (allowed as f64
            + PAGE_MAX as f64 * (length as f64 / 255.0).clamp(0.1, 1.0) * multiplier)
            as i64;
        if multibytes > 1 {
            allowed -= multibytes;
        }
    }
    total <= allowed
}

/// Слот пакета (`Inventory`: 0–8 хотбар, 40 вторая рука) → слот окна игрока.
pub(super) fn book_window_slot(slot: i32) -> Option<usize> {
    match slot {
        0..=8 => Some(36 + slot as usize),
        40 => Some(survival::OFFHAND),
        _ => None,
    }
}

/// Текстовый компонент `Component.literal(page)` в JSON.
fn literal(page: &str) -> String {
    serde_json::Value::String(page.to_owned()).to_string()
}

/// Простой текст компонента (для `separator`): строка, `text` или `extra`.
fn plain_text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(items) => items.iter().map(plain_text).collect(),
        serde_json::Value::Object(map) => map
            .get("text")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// Источник NBT для `NbtContents` (`{"nbt": "...", "entity": "..."}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum NbtSource {
    /// Селектор или имя сущности.
    Entity(String),
    /// Координаты блока: `x y z`, где компонента может быть `~[offset]`
    /// (отсчёт от игрока, как `Coordinates.getBlockPos`).
    Block(String),
    /// Командное хранилище `namespace:path`.
    Storage(String),
}

/// Запрос `NbtContents` к компоненту страницы.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct NbtQuery {
    pub path: String,
    pub source: NbtSource,
    /// `interpret`: строка пути сама является JSON-компонентом.
    pub interpret: bool,
    /// `separator` для нескольких значений (по умолчанию `", "`).
    pub separator: Option<String>,
}

/// `Coordinates.getBlockPos`: `x y z`, где координата — число, `~` или
/// `~offset`; относительные считаются от позиции источника (ног игрока).
fn block_coords(text: &str, origin: [f64; 3]) -> Option<[i32; 3]> {
    let mut it = text.split_whitespace();
    let mut out = [0; 3];
    for (i, slot) in out.iter_mut().enumerate() {
        let token = it.next()?;
        let value = if let Some(relative) = token.strip_prefix('~') {
            let offset = if relative.is_empty() {
                0.0
            } else {
                relative.parse::<f64>().ok()?
            };
            origin[i] + offset
        } else {
            token.parse::<f64>().ok()?
        };
        *slot = value.floor() as i32;
    }
    if it.next().is_some() {
        return None;
    }
    Some(out)
}

/// `NbtContents.resolve`: значения одного пути (несколько совпадений — через
/// `separator`, по умолчанию `", "`); `interpret` разбирает каждую строку
/// как JSON-компонент и склеивает их в `extra`.
fn nbt_result(
    query: &NbtQuery,
    found: Vec<chunkwake_world::nbt::Tag>,
) -> Option<serde_json::Value> {
    use chunkwake_world::nbt::Tag;
    if found.is_empty() {
        return None;
    }
    if query.interpret {
        let parts: Vec<serde_json::Value> = found
            .iter()
            .filter_map(|tag| match tag {
                Tag::String(text) => serde_json::from_str(text).ok(),
                _ => None,
            })
            .collect();
        if parts.is_empty() {
            return None;
        }
        if let [single] = parts.as_slice() {
            return Some(single.clone());
        }
        let separator = query.separator.clone().unwrap_or_else(|| ", ".to_owned());
        let mut extra = Vec::with_capacity(parts.len() * 2);
        for (i, part) in parts.into_iter().enumerate() {
            if i > 0 {
                extra.push(serde_json::json!({ "text": separator }));
            }
            extra.push(part);
        }
        return Some(serde_json::json!({ "text": "", "extra": extra }));
    }
    let separator = query.separator.as_deref().unwrap_or(", ");
    Some(serde_json::Value::String(
        found
            .iter()
            .map(crate::play::commands::snbt::format_tag)
            .collect::<Vec<_>>()
            .join(separator),
    ))
}

/// Совпадения пути NBT: `[]` даёт все элементы списка.
fn nbt_matches(
    root: &chunkwake_world::nbt::Tag,
    steps: &[crate::play::commands::snbt::Step],
) -> Vec<chunkwake_world::nbt::Tag> {
    use chunkwake_world::nbt::Tag;
    let Some(found) = crate::play::commands::snbt::get_path(root, steps) else {
        return Vec::new();
    };
    if steps
        .last()
        .is_some_and(|step| *step == crate::play::commands::snbt::Step::All)
    {
        match found {
            Tag::List(items) => items,
            other => vec![other],
        }
    } else {
        vec![found]
    }
}

/// `ComponentUtils.resolve`: заменить `selector`, `score` и `nbt` на готовый
/// текст/компонент, включая `extra` и аргументы `translate` (`with`).
#[cfg(test)]
pub(super) fn resolve_page(
    json: &str,
    selector: &dyn Fn(&str, Option<&serde_json::Value>) -> serde_json::Value,
    score: &dyn Fn(&str, &str) -> Option<String>,
    nbt: &dyn Fn(&NbtQuery) -> Option<serde_json::Value>,
) -> String {
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(json) else {
        return json.to_owned();
    };
    resolve_component(&mut value, selector, score, nbt);
    value.to_string()
}

fn resolve_component(
    value: &mut serde_json::Value,
    selector: &dyn Fn(&str, Option<&serde_json::Value>) -> serde_json::Value,
    score: &dyn Fn(&str, &str) -> Option<String>,
    nbt: &dyn Fn(&NbtQuery) -> Option<serde_json::Value>,
) {
    match value {
        serde_json::Value::Object(map) => {
            if let Some(serde_json::Value::String(sel)) = map.get("selector") {
                let sel = sel.clone();
                map.remove("selector");
                let separator = map.remove("separator");
                let found = selector(&sel, separator.as_ref());
                graft(map, found);
            } else if let Some(serde_json::Value::Object(contents)) = map.get("score") {
                let name = contents
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                let objective = contents
                    .get("objective")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                let text = if name.is_empty() || objective.is_empty() {
                    String::new()
                } else {
                    score(name, objective).unwrap_or_default()
                };
                map.remove("score");
                map.insert("text".into(), serde_json::Value::String(text));
            } else if let Some(serde_json::Value::String(path)) = map.get("nbt") {
                let path = path.clone();
                let source = match (map.get("entity"), map.get("block"), map.get("storage")) {
                    (Some(serde_json::Value::String(entity)), _, _) => {
                        Some(NbtSource::Entity(entity.clone()))
                    }
                    (_, Some(serde_json::Value::String(block)), _) => {
                        Some(NbtSource::Block(block.clone()))
                    }
                    (_, _, Some(serde_json::Value::String(storage))) => {
                        Some(NbtSource::Storage(storage.clone()))
                    }
                    _ => None,
                };
                if let Some(source) = source {
                    let interpret = map
                        .get("interpret")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false);
                    let separator = map.get("separator").map(plain_text);
                    let query = NbtQuery {
                        path,
                        source,
                        interpret,
                        separator,
                    };
                    let resolved = nbt(&query);
                    for key in [
                        "nbt",
                        "entity",
                        "block",
                        "storage",
                        "interpret",
                        "separator",
                    ] {
                        map.remove(key);
                    }
                    match resolved {
                        // `interpret`: содержимое — готовый компонент.
                        Some(serde_json::Value::Object(contents)) => {
                            for (key, value) in contents {
                                map.insert(key, value);
                            }
                        }
                        Some(other) => {
                            map.insert("text".into(), other);
                        }
                        None => {
                            map.insert("text".into(), serde_json::Value::String(String::new()));
                        }
                    }
                }
            }
            for key in ["extra", "with"] {
                if let Some(child) = map.get_mut(key) {
                    resolve_component(child, selector, score, nbt);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                resolve_component(item, selector, score, nbt);
            }
        }
        _ => {}
    }
}

/// `Component.resolve`: содержимое заменено готовым компонентом, свой стиль
/// остаётся поверх, а свои `extra` идут после чужих.
fn graft(map: &mut serde_json::Map<String, serde_json::Value>, found: serde_json::Value) {
    let serde_json::Value::Object(found) = found else {
        map.insert("text".into(), found);
        return;
    };
    let own = map.remove("extra");
    for (key, value) in found {
        map.entry(key).or_insert(value);
    }
    if let Some(serde_json::Value::Array(own)) = own {
        match map
            .get_mut("extra")
            .and_then(serde_json::Value::as_array_mut)
        {
            Some(extra) => extra.extend(own),
            None => {
                map.insert("extra".into(), serde_json::Value::Array(own));
            }
        }
    }
}

/// `ComponentUtils.resolve` для источника команды или страницы книги.
/// `viewer` — кто увидит текст: его счёт подставляется вместо `*`.
pub(super) fn resolve_for(
    ctx: &crate::play::commands::Context<'_>,
    source: &crate::play::commands::dispatch::Source,
    origin: Option<[f64; 3]>,
    viewer: Option<&str>,
    value: &mut serde_json::Value,
) {
    let selector = |sel: &str, separator: Option<&serde_json::Value>| {
        let found = ctx.select_any(source, sel, true).unwrap_or_default();
        crate::play::commands::selected_names(ctx.plan, &found, separator)
    };
    // `ScoreContents.resolve`: селектор — первая цель, иначе имя как есть;
    // нет цели или счёта — пустой компонент.
    let score = |holder: &str, objective: &str| {
        let holder = match holder {
            "*" => viewer.unwrap_or(holder).to_owned(),
            _ if holder.starts_with('@') => ctx
                .select_any(source, holder, true)
                .ok()
                .and_then(|list| list.into_iter().next())
                .map_or_else(|| holder.to_owned(), |target| ctx.plan.holder_of(&target)),
            _ => holder.to_owned(),
        };
        ctx.plan
            .score(&holder, objective)
            .map(|value| value.to_string())
    };
    // `NbtContents.resolve`: данные сущностей/блока по NBT-пути; каждое
    // совпадение — отдельное значение, склеенное `separator`. `interpret`
    // разбирает строку как JSON-компонент, иначе — SNBT-текст.
    let nbt = |query: &NbtQuery| -> Option<serde_json::Value> {
        use chunkwake_world::nbt::Tag;
        let roots: Vec<Tag> = match &query.source {
            NbtSource::Entity(entity) => ctx
                .select_any(source, entity, true)
                .unwrap_or_default()
                .into_iter()
                .map(|target| Tag::Compound(ctx.plan.entity_nbt(&target)))
                .collect(),
            NbtSource::Block(pos) => {
                let at = block_coords(pos, origin?)?;
                vec![Tag::Compound(ctx.plan.block_nbt(at)?)]
            }
            NbtSource::Storage(storage) => {
                let id = crate::play::command_storage::storage_id(storage)?;
                vec![Tag::Compound(
                    crate::play::command_storage::command_storage_get(ctx.plan, &id),
                )]
            }
        };
        let steps = crate::play::commands::snbt::parse_path(&query.path)?;
        let found: Vec<Tag> = roots
            .iter()
            .flat_map(|root| nbt_matches(root, &steps))
            .collect();
        nbt_result(query, found)
    };
    resolve_component(value, &selector, &score, &nbt);
}

#[own_unit]
impl PlayPlan {
    /// `handleEditBook`: `Some(слот окна)`, если слот надо переслать клиенту.
    /// Слишком большая книга или правка чаще раза в секунду — кик, как в Paper.
    pub(super) async fn edit_book(
        &self,
        uuid: Uuid,
        author: &str,
        inv: &mut Inventory,
        e: EditBook,
        last_book_tick: &mut u64,
    ) -> Option<usize> {
        if !book_size_ok(&e.pages) {
            tracing::warn!(
                "{author} tried to send a book too large. Pages: {}",
                e.pages.len()
            );
            self.kick(uuid, &literal("Book too large!"), "ILLEGAL_ACTION");
            return None;
        }
        let now = self.server_ticks.load(Ordering::Relaxed);
        if *last_book_tick + 20 > now {
            self.kick(uuid, &literal("Book edited too quickly!"), "ILLEGAL_ACTION");
            return None;
        }
        *last_book_tick = now;
        let slot = book_window_slot(e.slot)?;
        let old = inv.slots[slot]?;
        let extra = components::get(old.extra);
        // `has(WRITABLE_BOOK_CONTENT)`: у черновика он из прототипа.
        let writable = self.item_id(WRITABLE_BOOK) == Some(old.item)
            || extra.book.as_ref().is_some_and(|b| !b.written);
        if !writable {
            return None;
        }
        let pages: Vec<components::Filterable> =
            e.pages.iter().map(|p| (p.clone(), None)).collect();
        let signing = e.title.is_some();
        let mut new_extra = (*extra).clone();
        // Сырой патч держал прежнюю книгу: новая пишется разобранной.
        new_extra.raw = None;
        // Если книга не разобрана (неизвестный компонент стоял раньше неё),
        // старый `written_book_content` лежит в хвосте — иначе получилась бы
        // вторая книга. В этом редком случае хвост отбрасываем.
        if new_extra.book.is_none() {
            new_extra.raw_tail = None;
        }
        let book = match e.title {
            // `signBook`: `transmuteCopy(WRITTEN_BOOK)` с подписью игрока.
            Some(title) => Book {
                written: true,
                pages: pages.iter().map(|(p, _)| (literal(p), None)).collect(),
                title: (title, None),
                author: author.to_owned(),
                generation: 0,
                resolved: true,
            },
            None => Book::writable(pages),
        };
        new_extra.book_pages = Some(book.page_count());
        new_extra.book = Some(book);
        let mut new = old;
        if signing {
            new.item = self.item_id(WRITTEN_BOOK)?;
        }
        new.extra = components::intern(new_extra);
        // `CraftEventFactory.handleEditBookEvent`: слот — только хотбар, иначе -1.
        let event_slot = if (0..=8).contains(&e.slot) {
            e.slot
        } else {
            -1
        };
        let reply = self
            .plugin_event(Event::EditBook, uuid, || {
                format!(
                    "{event_slot} {}\n{}\n{}",
                    u8::from(signing),
                    crate::stack_nbt::to_line(old, self.item_name(old.item)),
                    crate::stack_nbt::to_line(new, self.item_name(new.item)),
                )
            })
            .await;
        match reply.as_deref().map(str::trim) {
            // Отмена: книга прежняя, клиенту — настоящий слот.
            Some("c") => return Some(slot),
            // `s|w <стопка>`: плагин сменил мету или подпись.
            Some(r) if r.len() > 2 => {
                let (flag, line) = r.split_at(1);
                if let Some(meta) = crate::stack_nbt::from_line(line.trim(), |n| self.item_id(n)) {
                    let item = if flag == "s" {
                        self.item_id(WRITTEN_BOOK)
                    } else {
                        Some(old.item)
                    };
                    if let Some(item) = item {
                        new = Stack {
                            item,
                            count: old.count,
                            damage: meta.damage,
                            extra: meta.extra,
                        };
                    }
                }
            }
            _ => {}
        }
        inv.slots[slot] = Some(new);
        Some(slot)
    }

    /// `ServerPlayer.openItemGui`: у подписанной книги разрешить страницы
    /// (`resolveForItem`: селекторы и счёт) и открыть её клиенту.
    /// `Some(новая стопка)`, если книга изменилась и слот надо переслать.
    pub(super) fn open_written_book(
        &self,
        uuid: Uuid,
        name: &str,
        stack: Stack,
    ) -> (bool, Option<Stack>) {
        let extra = components::get(stack.extra);
        let Some(book) = extra.book.as_ref().filter(|b| b.written) else {
            // Без `written_book_content` ваниль книгу не открывает.
            return (false, None);
        };
        if book.resolved {
            return (true, None);
        }
        let source = crate::play::commands::dispatch::Source::player(uuid, name, 0);
        let ctx = crate::play::commands::Context::new(self);
        let origin = self.hub.players.lock().unwrap().get(&uuid).map(|p| p.pos);
        let resolve = |page: &str| match serde_json::from_str(page) {
            Ok(mut value) => {
                resolve_for(&ctx, &source, origin, Some(name), &mut value);
                value.to_string()
            }
            Err(_) => page.to_owned(),
        };
        let mut e = (*extra).clone();
        if let Some(book) = e.book.as_mut() {
            for (page, filtered) in &mut book.pages {
                *page = resolve(page);
                if let Some(filtered) = filtered {
                    *filtered = resolve(filtered);
                }
            }
            book.resolved = true;
        }
        e.raw = None;
        (
            true,
            Some(Stack {
                extra: components::intern(e),
                ..stack
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_book_size_limit() {
        // Сто полных страниц ASCII по 1024 символа укладываются в бюджет.
        let full: Vec<String> = (0..100).map(|_| "a".repeat(1024)).collect();
        assert!(book_size_ok(&full));
        // Сто страниц по 1024 двухбайтовых символа — нет.
        let wide: Vec<String> = (0..100).map(|_| "ж".repeat(1024)).collect();
        assert!(!book_size_ok(&wide));
        assert!(book_size_ok(&[]));
    }

    #[test]
    fn book_slots_match_inventory() {
        assert_eq!(book_window_slot(0), Some(36));
        assert_eq!(book_window_slot(8), Some(44));
        assert_eq!(book_window_slot(40), Some(survival::OFFHAND));
        assert_eq!(book_window_slot(9), None);
    }

    #[test]
    fn page_resolves_selectors_and_scores() {
        let json = r#"{"text":"","extra":[{"selector":"@p","separator":" | "},{"score":{"name":"@a","objective":"kills"}},{"text":"!"}]}"#;
        let selector = |sel: &str, separator: Option<&serde_json::Value>| match sel {
            "@p" => {
                let separator = separator.and_then(|s| s.as_str()).unwrap_or(", ");
                let names = ["Steve", "Alex"].join(separator);
                serde_json::json!({ "text": names })
            }
            _ => serde_json::json!({"text": ""}),
        };
        let score = |name: &str, objective: &str| match (name, objective) {
            ("@a", "kills") => Some("7".to_owned()),
            _ => None,
        };
        let value: serde_json::Value =
            serde_json::from_str(&resolve_page(json, &selector, &score, &|_| None)).unwrap();
        assert_eq!(value["extra"][0]["text"], "Steve | Alex");
        assert_eq!(value["extra"][1]["text"], "7");
        assert_eq!(value["extra"][2]["text"], "!");
        assert!(value["extra"][0].get("selector").is_none());
        assert!(value["extra"][1].get("score").is_none());
    }

    #[test]
    fn page_resolves_translate_arguments() {
        let json = r#"{"translate":"chat.type.text","with":[{"selector":"@p"},{"score":{"name":"Steve","objective":"deaths"}}]}"#;
        let selector =
            |_: &str, _: Option<&serde_json::Value>| serde_json::json!({"text": "Steve"});
        let score = |name: &str, objective: &str| {
            (name == "Steve" && objective == "deaths").then(|| "0".to_owned())
        };
        let value: serde_json::Value =
            serde_json::from_str(&resolve_page(json, &selector, &score, &|_| None)).unwrap();
        assert_eq!(value["with"][0]["text"], "Steve");
        assert_eq!(value["with"][1]["text"], "0");
    }

    #[test]
    fn page_missing_score_and_plain_text_stay_usable() {
        let json = r#"{"score":{"name":"@p","objective":"missing"}}"#;
        let selector =
            |_: &str, _: Option<&serde_json::Value>| serde_json::json!({"text": "Steve"});
        let score = |_: &str, _: &str| None;
        let value: serde_json::Value =
            serde_json::from_str(&resolve_page(json, &selector, &score, &|_| None)).unwrap();
        assert_eq!(value["text"], "");
        // Не компонент и битый JSON не трогаются.
        assert_eq!(
            resolve_page("plain text", &selector, &score, &|_| None),
            "plain text"
        );
        assert_eq!(resolve_page("{oops", &selector, &score, &|_| None), "{oops");
    }

    #[test]
    fn page_resolves_nbt_entity_and_interpreted_component() {
        // `{"nbt":"SelectedItem.id","entity":"@p"}` — строка выводится SNBT.
        let json = r#"{"text":"","extra":[{"nbt":"SelectedItem.id","entity":"@p"},{"nbt":"Display","entity":"@p","interpret":true}]}"#;
        let nbt = |query: &NbtQuery| match (query.path.as_str(), &query.source, query.interpret) {
            ("SelectedItem.id", NbtSource::Entity(sel), false) if sel == "@p" => {
                Some(serde_json::Value::String("\"minecraft:stone\"".into()))
            }
            ("Display", NbtSource::Entity(sel), true) if sel == "@p" => {
                Some(serde_json::json!({"text": "Hi", "color": "gold"}))
            }
            _ => None,
        };
        let selector =
            |_: &str, _: Option<&serde_json::Value>| serde_json::json!({"text": "Steve"});
        let score = |_: &str, _: &str| None;
        let value: serde_json::Value =
            serde_json::from_str(&resolve_page(json, &selector, &score, &nbt)).unwrap();
        assert_eq!(value["extra"][0]["text"], "\"minecraft:stone\"");
        assert_eq!(value["extra"][1]["text"], "Hi");
        assert_eq!(value["extra"][1]["color"], "gold");
        assert!(value["extra"][0].get("nbt").is_none());
        assert!(value["extra"][1].get("interpret").is_none());
    }

    #[test]
    fn page_nbt_missing_value_is_empty_text() {
        let json = r#"{"nbt":"Absent","entity":"@p"}"#;
        let nbt = |_: &NbtQuery| None;
        let selector = |_: &str, _: Option<&serde_json::Value>| serde_json::json!({"text": ""});
        let score = |_: &str, _: &str| None;
        let value: serde_json::Value =
            serde_json::from_str(&resolve_page(json, &selector, &score, &nbt)).unwrap();
        assert_eq!(value["text"], "");
    }

    #[test]
    fn page_nbt_storage_source_is_read() {
        let json = r#"{"nbt":"Value","storage":"demo:test"}"#;
        let nbt = |query: &NbtQuery| match &query.source {
            NbtSource::Storage(id) if id == "demo:test" => {
                Some(serde_json::Value::String("42".into()))
            }
            _ => None,
        };
        let selector = |_: &str, _: Option<&serde_json::Value>| serde_json::json!({"text": ""});
        let score = |_: &str, _: &str| None;
        let value: serde_json::Value =
            serde_json::from_str(&resolve_page(json, &selector, &score, &nbt)).unwrap();
        assert_eq!(value["text"], "42");
        assert!(value.get("storage").is_none());
    }

    #[test]
    fn block_coordinates_accept_relative_offsets() {
        let origin = [10.7, 64.0, -3.2];
        assert_eq!(block_coords("~ ~1 ~-2", origin), Some([10, 65, -6]));
        assert_eq!(block_coords("100 49 0", origin), Some([100, 49, 0]));
        assert_eq!(
            block_coords("~0.5 ~ ~", [10.0, 64.0, 0.0]),
            Some([10, 64, 0])
        );
        assert_eq!(block_coords("1 2", origin), None);
        assert_eq!(block_coords("a b c", origin), None);
    }

    #[test]
    fn nbt_multiple_values_join_with_separator() {
        use chunkwake_world::nbt::{Compound, Tag};
        let mut root = Compound::new();
        root.insert(
            "List".into(),
            Tag::List(vec![Tag::Int(1), Tag::Int(2), Tag::Int(3)]),
        );
        let steps = crate::play::commands::snbt::parse_path("List[]").unwrap();
        let found = nbt_matches(&Tag::Compound(root), &steps);
        let query = NbtQuery {
            path: "List[]".into(),
            source: NbtSource::Block("~ ~ ~".into()),
            interpret: false,
            separator: None,
        };
        assert_eq!(
            nbt_result(&query, found.clone()),
            Some(serde_json::Value::String("1, 2, 3".into()))
        );
        let custom = NbtQuery {
            separator: Some(" | ".into()),
            path: query.path.clone(),
            source: query.source.clone(),
            interpret: query.interpret,
        };
        assert_eq!(
            nbt_result(&custom, found),
            Some(serde_json::Value::String("1 | 2 | 3".into()))
        );
        // Одиночный путь — одно значение без склейки.
        let steps = crate::play::commands::snbt::parse_path("List[0]").unwrap();
        let mut root = Compound::new();
        root.insert("List".into(), Tag::List(vec![Tag::Int(7)]));
        assert_eq!(
            nbt_result(&query, nbt_matches(&Tag::Compound(root), &steps)),
            Some(serde_json::Value::String("7".into()))
        );
        // `interpret`: несколько компонентов склеиваются через `extra`.
        let interpreted = NbtQuery {
            interpret: true,
            path: query.path.clone(),
            source: query.source.clone(),
            separator: None,
        };
        let found = vec![
            Tag::String("{\"text\":\"a\"}".into()),
            Tag::String("{\"text\":\"b\"}".into()),
        ];
        let value = nbt_result(&interpreted, found).unwrap();
        assert_eq!(value["extra"][0]["text"], "a");
        assert_eq!(value["extra"][1]["text"], ", ");
        assert_eq!(value["extra"][2]["text"], "b");
    }
}
