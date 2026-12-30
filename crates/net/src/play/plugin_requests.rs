//! Строковые запросы плагинов к миру.

use super::*;
use std::fmt::Write as _;

/// Запрос моста, который никто не понял: ошибка в обёртке, а не у плагина.
/// Молча вернуть пустоту — значит спрятать её.
pub(super) fn unknown_request(part: &str, line: &str) {
    let word: String = line.chars().take(60).collect();
    tracing::warn!("bridge: неизвестный запрос {part}: {word}");
}

/// `x y z yaw pitch` точки появления.
fn spawn_args(text: &str) -> Option<([f64; 3], (f32, f32))> {
    let number = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite());
    let all: Vec<f64> = text.split_whitespace().filter_map(number).collect();
    let [x, y, z, yaw, pitch] = all[..] else {
        return None;
    };
    Some(([x, y, z], (yaw as f32, pitch as f32)))
}

#[own_unit]
impl PlayPlan {
    /// Запрос плагина к миру: `get x y z` → имя блока, `set x y z имя` → `1`/`0`,
    /// `effects` → эффекты по порядку ID (строки), `isblock имя` → `1`/`0`,
    /// `blocks с` → имена блоков по порядку начиная с номера `с` (кусок до 7 КБ),
    /// `entity …` → немобовые сущности (формат — `play/entities.rs`).
    pub fn world_request(&self, line: &str) -> String {
        // `setprofile <uuid> <textures value> <signature>`: `Player.setPlayerProfile`
        // обновил текстуры — меняем запись таб-листа и пересоздаём её у клиентов.
        if let Some(rest) = line.strip_prefix("setprofile ") {
            return self.set_player_profile(rest);
        }
        // `config <uuid> …`: соединение в фазе configuration.
        if let Some(rest) = line.strip_prefix("config ") {
            return self.configuration_request(rest);
        }
        if let Some(rest) = line.strip_prefix("serverlinks ") {
            return self.server_links_request(rest);
        }
        // `sb …`: scoreboard плагинов (Bukkit `Scoreboard`/`Objective`/`Score`).
        // Счёт общий для измерений, префикс `@<мир>` для него не нужен.
        if let Some(rest) = line.strip_prefix("sb ") {
            return self.scoreboard_request(rest);
        }
        if let Some(rest) = line.strip_prefix("command ") {
            return self.plugin_command(rest);
        }
        if let Some(rest) = line.strip_prefix("teamapi ") {
            return self.team_api(rest);
        }
        // `player <uuid> …`: пакеты только одному игроку (звук, title, блок).
        if let Some(reply) = self.player_effect_request(line) {
            return reply;
        }
        // `createworld <json>`: занять динамический слот (`WorldCreator`);
        // старый формат `<имя> [сид]` тоже принимается.
        if let Some(rest) = line.strip_prefix("createworld ") {
            let Some(options) = parse_dynamic_world(rest) else {
                return String::new();
            };
            return self.create_world(&options).unwrap_or_default();
        }
        if let Some(key) = line.strip_prefix("unloadworld ") {
            return if self.unload_world(key.trim()) {
                "1"
            } else {
                "0"
            }
            .into();
        }
        // `generator <ключ> 1|0`: у динамического мира появился/снят
        // Java-`ChunkGenerator` (`WorldCreator.generator()`).
        if let Some(rest) = line.strip_prefix("generator ") {
            let mut parts = rest.split_whitespace();
            if let (Some(key), Some(on)) = (parts.next(), parts.next()) {
                let mut set = plugin_generator_set().lock().unwrap();
                if on == "1" {
                    set.insert(key.to_owned());
                } else {
                    set.remove(key);
                }
                return "1".into();
            }
            return String::new();
        }
        // `environment` / `worldtype`: `World.getEnvironment()` и
        // `World.getWorldType()` динамического мира.
        if line == "environment" {
            return self.active_dim().environment().bukkit_name().to_owned();
        }
        if line == "worldtype" {
            return self.active_dim().world_type().bukkit_name().to_owned();
        }
        // `dimid`: номер мира для числовых вызовов (`plugin_block`).
        if line == "dimid" {
            return self.active_dim().plugin_id().to_string();
        }
        // `stateid <блок[свойства]>` / `statespec <id>`: таблица состояний —
        // Java спрашивает каждое один раз и дальше работает с номерами.
        if let Some(spec) = line.strip_prefix("stateid ") {
            return self
                .parse_state(spec)
                .map_or(String::new(), |s| s.to_string());
        }
        if let Some(id) = line.strip_prefix("statespec ") {
            return id
                .parse::<u32>()
                .ok()
                .filter(|&s| (s as usize) < self.survival.block_names.len())
                .map_or(String::new(), |s| self.state_string(s));
        }
        // `mapview <id> [поле значение…]`: данные `MapView` для MapMeta.
        if line == "maprenders" {
            return self.take_map_renders();
        }
        if let Some(rest) = line.strip_prefix("mapview ") {
            let mut parts = rest.split(' ');
            let Some(id) = parts.next().and_then(|v| v.parse::<i32>().ok()) else {
                return String::new();
            };
            match parts.next() {
                None => {
                    return self.map_view_info(id).map_or_else(String::new, |m| {
                        format!(
                            "{} {} {} {} {} {} {}",
                            m.0, m.1, m.2, m.3, m.4 as u8, m.5 as u8, m.6 as u8
                        )
                    });
                }
                Some("scale") => {
                    let Some(scale) = parts.next().and_then(|v| v.parse::<i64>().ok()) else {
                        return String::new();
                    };
                    let scale = scale.clamp(0, crate::maps::MAX_SCALE as i64) as u8;
                    return (self.edit_map(id, |m| m.scale = scale) as u8).to_string();
                }
                Some("center") => {
                    let (Some(x), Some(z)) = (
                        parts.next().and_then(|v| v.parse::<i32>().ok()),
                        parts.next().and_then(|v| v.parse::<i32>().ok()),
                    ) else {
                        return String::new();
                    };
                    return (self.edit_map(id, |m| m.center = [x, z]) as u8).to_string();
                }
                Some("tracking") => {
                    let Some(value) = parts.next() else {
                        return String::new();
                    };
                    let value = value == "1";
                    return (self.edit_map(id, |m| m.tracking = value) as u8).to_string();
                }
                Some("unlimited") => {
                    let Some(value) = parts.next() else {
                        return String::new();
                    };
                    let value = value == "1";
                    return (self.edit_map(id, |m| m.unlimited = value) as u8).to_string();
                }
                Some("locked") => {
                    let Some(value) = parts.next() else {
                        return String::new();
                    };
                    let value = value == "1";
                    return (self.edit_map(id, |m| m.locked = value) as u8).to_string();
                }
                Some("world") => {
                    let Some(dimension) = parts.next() else {
                        return String::new();
                    };
                    return (self.edit_map(id, |m| m.dimension = dimension.to_owned()) as u8)
                        .to_string();
                }
                Some("rendered") => {
                    let on = parts.next() == Some("1");
                    return (self.edit_map(id, |m| m.set_rendered(on)) as u8).to_string();
                }
                Some("colors") => return self.map_colors(id),
                Some("cursors") => return self.map_cursors(id),
                Some(_) => return String::new(),
            }
        }
        // `@<ключ измерения> <запрос>`: запрос в мире плагина (`World` Nether/End),
        // а не в измерении текущей работы. Нет такого мира — пусто.
        if let Some(rest) = line.strip_prefix('@') {
            let (key, rest) = rest.split_once(' ').unwrap_or((rest, ""));
            return match Dimension::from_key(key).filter(|d| self.dims.contains_key(d)) {
                Some(dim) => with_dim(dim, || self.world_request(rest)),
                None => String::new(),
            };
        }
        // `worlds`: ключи загруженных измерений по строке (`Server.getWorlds`).
        if line == "worlds" {
            let mut dims: Vec<Dimension> = self
                .dims
                .iter()
                .filter(|(dim, state)| {
                    !matches!(dim, Dimension::Custom(_))
                        || state.enabled.load(std::sync::atomic::Ordering::Acquire)
                })
                .map(|(dim, _)| *dim)
                .collect();
            dims.sort();
            return dims.iter().map(|d| d.key()).collect::<Vec<_>>().join("\n");
        }
        // `save`: Bukkit `World.save()` - синхронно, до возврата из плагина.
        if line == "save" {
            return match self.save_now() {
                Some(Ok(n)) => n.to_string(),
                Some(Err(e)) => {
                    tracing::error!("world save: {e}");
                    String::new()
                }
                None => String::new(),
            };
        }
        // `access reload`: перечитать `whitelist.json`/`banned-*.json`
        // (Bukkit `OfflinePlayer.setWhitelisted`, `BanList`).
        if line == "access reload" {
            return u8::from(self.reload_access()).to_string();
        }
        // `occluding <block>`: `BlockType/Typed#isOccluding` (1/0): полный
        // непрозрачный куб по данным Rust (все 6 граней + не стекло/листва/лёд).
        if let Some(rest) = line.strip_prefix("occluding ") {
            let name = rest.trim();
            let idx = self
                .survival
                .block_names
                .iter()
                .position(|n| n.as_ref() == name)
                .or_else(|| {
                    self.survival
                        .block_names
                        .iter()
                        .position(|n| n.split('[').next() == Some(name))
                });
            let Some(state) = idx else {
                return "0".into();
            };
            let solid =
                chunkwake_world::state_flags(state as u32) & chunkwake_world::flags::SOLID != 0;
            let full = (0..6).all(|face| self.survival.placement.sturdy(state as u32, face));
            let base = name.strip_prefix("minecraft:").unwrap_or(name);
            let transparent = base.contains("glass")
                || base.ends_with("_leaves")
                || matches!(
                    base,
                    "water"
                        | "lava"
                        | "ice"
                        | "slime_block"
                        | "honey_block"
                        | "barrier"
                        | "light"
                        | "spawner"
                        | "trial_spawner"
                );
            return if solid && full && !transparent {
                "1"
            } else {
                "0"
            }
            .into();
        }
        // `loadchunk <x> <z> [generate]`: `World.getChunkAt`/`Chunk.load` -
        // загрузить колонку из региона даже без игроков рядом (1/0).
        if let Some(rest) = line.strip_prefix("loadchunk ") {
            let mut it = rest.split_whitespace();
            let parse = |v: Option<&str>| v.and_then(|v| v.parse::<i32>().ok());
            let (Some(x), Some(z)) = (parse(it.next()), parse(it.next())) else {
                return "0".into();
            };
            let generate = it.next() != Some("0");
            return u8::from(self.load_chunk(x, z, generate)).to_string();
        }
        // `blockentities <chunkX> <chunkZ>`: `Chunk.getTileEntities()` -
        // позиции block entity в загруженной колонке, по строке на запись.
        if let Some(rest) = line.strip_prefix("blockentities ") {
            let mut it = rest.split_whitespace();
            let parse = |v: Option<&str>| v.and_then(|v| v.parse::<i32>().ok());
            let (Some(x), Some(z)) = (parse(it.next()), parse(it.next())) else {
                return String::new();
            };
            let state = self.dim_state();
            let world = state.edited.read().unwrap();
            let Some((column, _)) = world.get(&(x, z)) else {
                return String::new();
            };
            let mut out = String::new();
            for ([bx, by, bz], be) in &column.block_entities {
                let _ = writeln!(out, "{bx} {by} {bz} {}", be.id);
            }
            return out;
        }
        // `chunksnapshot <chunkX> <chunkZ> <flags>`: сжатый снимок колонки,
        // hex-строка (big responses принимает `Bridge.worldBytes`).
        if let Some(rest) = line.strip_prefix("chunksnapshot ") {
            let mut it = rest.split_whitespace();
            let parse = |v: Option<&str>| v.and_then(|v| v.parse::<i32>().ok());
            let (Some(x), Some(z)) = (parse(it.next()), parse(it.next())) else {
                return String::new();
            };
            let flags = it
                .next()
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(0b1111);
            // `CraftChunk.getChunkSnapshot` сначала грузит чанк.
            self.ensure_chunk(x, z, true);
            let Some(bytes) = self.chunk_snapshot(x, z, flags) else {
                return String::new();
            };
            if bytes.len() > 1_500_000 {
                tracing::warn!(bytes = bytes.len(), "chunk snapshot is too large");
                return String::new();
            }
            const HEX: &[u8; 16] = b"0123456789abcdef";
            let mut hex = String::with_capacity(bytes.len() * 2);
            for &b in &bytes {
                hex.push(HEX[(b >> 4) as usize] as char);
                hex.push(HEX[(b & 15) as usize] as char);
            }
            return hex;
        }
        // `unloadchunk <x> <z> <save>`: `Chunk.unload()` — выгружает колонку,
        // если она не в наборе симуляции/forceload (1/0).
        if let Some(rest) = line.strip_prefix("unloadchunk ") {
            let mut it = rest.split_whitespace();
            let parse = |v: Option<&str>| v.and_then(|v| v.parse::<i32>().ok());
            let (Some(x), Some(z)) = (parse(it.next()), parse(it.next())) else {
                return "0".into();
            };
            let save = it.next() != Some("0");
            let key = (x, z);
            let state = self.dim_state();
            if state.simulated.lock().unwrap().contains(&key)
                || state.block_ticking.lock().unwrap().contains(&key)
                || self.sim().forced.lock().unwrap().contains(&key)
            {
                return "0".into();
            }
            if !state.edited.read().unwrap().contains_key(&key) {
                return "0".into();
            }
            if save {
                let _ = self.save_now();
            }
            state.edited.write().unwrap().remove(&key);
            state.chunk_frames.lock().unwrap().remove(&key);
            state.dirty.lock().unwrap().remove(&key);
            state.pois.lock().unwrap().remove(&key);
            state
                .poi_claims
                .lock()
                .unwrap()
                .retain(|p, _| (p[0] >> 4, p[2] >> 4) != key);
            self.mark_work();
            return "1".into();
        }
        // `chunkloaded <x> <z>`: `World.isChunkLoaded` (1/0).
        if let Some(rest) = line.strip_prefix("chunkloaded ") {
            let mut it = rest.split_whitespace();
            let parse = |v: Option<&str>| v.and_then(|v| v.parse::<i32>().ok());
            let (Some(x), Some(z)) = (parse(it.next()), parse(it.next())) else {
                return "0".into();
            };
            return if self.api_chunk_loaded((x, z)) {
                "1"
            } else {
                "0"
            }
            .into();
        }
        // `loadedchunks`: loaded chunk columns in the active dimension.
        if line == "loadedchunks" {
            let state = self.dim_state();
            let mut keys: Vec<(i32, i32)> = state.edited.read().unwrap().keys().copied().collect();
            keys.extend(state.unstored_chunks());
            keys.sort_unstable();
            let mut out = String::with_capacity(keys.len() * 8);
            for (x, z) in keys {
                let _ = writeln!(out, "{x} {z}");
            }
            out.pop();
            return out;
        }
        // `pvp` / `pvp 0|1`: серверный PvP (`server.properties` / gamerule pvp).
        if line == "pvp" {
            return if self.rule_flag("pvp") { "1" } else { "0" }.to_owned();
        }
        if let Some(value) = line.strip_prefix("pvp ") {
            let on = match value.trim() {
                "1" | "true" => Some(true),
                "0" | "false" => Some(false),
                _ => None,
            };
            if let Some(on) = on {
                self.set_rule("pvp", crate::play::commands::state::RuleValue::Bool(on));
            }
            return String::new();
        }
        // `difficulty` / `difficulty <0-3>`: сложность как `World#getDifficulty`.
        if line == "difficulty" {
            return self.difficulty().id().to_string();
        }
        if let Some(value) = line.strip_prefix("difficulty ") {
            if let Ok(level) = value.trim().parse::<u8>() {
                self.set_difficulty(level, true);
            }
            return String::new();
        }
        // `clearweather`: `World#isClearWeather` - нет дождя и грозы.
        if line == "clearweather" {
            let weather = self.weather();
            return if !weather.rain && !weather.thunder {
                "1"
            } else {
                "0"
            }
            .to_owned();
        }
        // `spawnpos` / `spawnpos x y z yaw pitch`: точка появления мира.
        if line == "spawnpos" {
            let dim = self.active_dim();
            let [x, y, z] = self.vars.world_spawn(dim.key()).unwrap_or(self.spawn);
            let (yaw, pitch) = self.vars.world_spawn_look(dim.key());
            return format!("{x} {y} {z} {yaw} {pitch}");
        }
        // `spawninit`: `ServerLevelData.isInitialized` — точка уже выбрана;
        // с аргументами — `setInitialSpawn`, без события смены точки.
        if let Some(rest) = line.strip_prefix("spawninit") {
            let key = self.active_dim().key();
            if self.vars.world_spawn(key).is_some() {
                return "1".to_owned();
            }
            if let Some((pos, look)) = spawn_args(rest) {
                self.vars.set_world_spawn(key, pos, look);
            }
            return "0".to_owned();
        }
        if let Some(rest) = line.strip_prefix("spawnpos ") {
            if let Some((pos, look)) = spawn_args(rest) {
                self.spawn_change_event();
                self.vars
                    .set_world_spawn(self.active_dim().key(), pos, look);
                self.broadcast_world_spawn();
            }
            return String::new();
        }
        // `blockflags <block>`: флаги состояния блока (SOLID = бит 1).
        if let Some(rest) = line.strip_prefix("blockflags ") {
            let name = rest.trim();
            let idx = self
                .survival
                .block_names
                .iter()
                .position(|n| n.as_ref() == name)
                .or_else(|| {
                    self.survival
                        .block_names
                        .iter()
                        .position(|n| n.split('[').next() == Some(name))
                });
            return idx
                .map(|state| chunkwake_world::state_flags(state as u32).to_string())
                .unwrap_or_default();
        }
        // Рецепты сервера (`Server.addRecipe`…): общие для измерений.
        if let Some(rest) = line.strip_prefix("recipe ") {
            return self.recipe_request(rest);
        }
        // `blockinfo <состояние>`: свойства для API (`Block.getCollisionShape`,
        // `rayTrace`, `isSolid`…): коробки коллизии, строка свойств, группа звуков.
        if let Some(rest) = line.strip_prefix("wq ") {
            return self.api_world_query(rest);
        }
        if let Some(rest) = line.strip_prefix("srv ") {
            return self.api_server_request(rest);
        }
        if let Some(rest) = line.strip_prefix("regiontree ") {
            return region_tree::grow(self, rest);
        }
        if let Some(rest) = line.strip_prefix("blk ") {
            return self.api_block_request(rest);
        }
        if let Some(rest) = line.strip_prefix("ent ") {
            return self.api_entity_request(rest);
        }
        if let Some(spec) = line.strip_prefix("blockinfo ") {
            return self.block_info(spec.trim());
        }
        // `biome <x> <y> <z>`: ключ биома (Bukkit `Block.getBiome`).
        if let Some(rest) = line.strip_prefix("biome ") {
            let f: Vec<&str> = rest.split(' ').collect();
            let n = |i: usize| f.get(i).and_then(|v| v.parse::<i32>().ok());
            return match (n(0), n(1), n(2)) {
                (Some(x), Some(y), Some(z)) => {
                    self.load_for_plugin(x >> 4, z >> 4);
                    self.biome_name_at([x, y, z]).unwrap_or_default()
                }
                _ => String::new(),
            };
        }
        // `itemstack <item arg>`: ItemFactory#createItemStack (строка как в /give).
        if let Some(rest) = line.strip_prefix("itemstack ") {
            let Some(parsed) =
                crate::play::commands::item::parse_item(rest.trim(), &self.survival.item_ids)
            else {
                return String::new();
            };
            let mut extra = parsed.extra;
            if let Some(potion) = parsed.potion.as_deref()
                && let Some(patched) = self.with_potion(extra, potion)
            {
                extra = patched;
            }
            let stack = Stack {
                item: parsed.id,
                count: 1,
                damage: parsed.damage.unwrap_or(0),
                extra,
            };
            return crate::stack_nbt::to_line(stack, self.item_name(parsed.id));
        }
        // `itemname <id>`: имя предмета по числовому id (мост для ItemStack).
        if let Some(rest) = line.strip_prefix("itemname ") {
            return rest
                .trim()
                .parse::<i32>()
                .ok()
                .map(|id| self.item_name(id).to_owned())
                .unwrap_or_default();
        }
        // `components`: таблица `name id` компонентов предметов (Java-мост).
        if line == "components" {
            use std::sync::atomic::Ordering;
            let table: [(&str, i32); 24] = [
                (
                    "minecraft:damage",
                    chunkwake_protocol::inventory::DAMAGE_COMPONENT.load(Ordering::Relaxed),
                ),
                (
                    "minecraft:enchantments",
                    chunkwake_protocol::components::ENCHANTMENTS_COMPONENT.load(Ordering::Relaxed),
                ),
                (
                    "minecraft:custom_name",
                    chunkwake_protocol::components::CUSTOM_NAME_COMPONENT.load(Ordering::Relaxed),
                ),
                (
                    "minecraft:lore",
                    chunkwake_protocol::components::LORE_COMPONENT.load(Ordering::Relaxed),
                ),
                (
                    "minecraft:stored_enchantments",
                    chunkwake_protocol::components::STORED_ENCHANTMENTS_COMPONENT
                        .load(Ordering::Relaxed),
                ),
                (
                    "minecraft:custom_data",
                    chunkwake_protocol::components::CUSTOM_DATA_COMPONENT.load(Ordering::Relaxed),
                ),
                (
                    "minecraft:charged_projectiles",
                    chunkwake_protocol::components::CHARGED_PROJECTILES_COMPONENT
                        .load(Ordering::Relaxed),
                ),
                (
                    "minecraft:repair_cost",
                    chunkwake_protocol::components::REPAIR_COST_COMPONENT.load(Ordering::Relaxed),
                ),
                (
                    "minecraft:trim",
                    chunkwake_protocol::components::TRIM_COMPONENT.load(Ordering::Relaxed),
                ),
                (
                    "minecraft:banner_patterns",
                    chunkwake_protocol::components::BANNER_PATTERNS_COMPONENT
                        .load(Ordering::Relaxed),
                ),
                (
                    "minecraft:map_id",
                    chunkwake_protocol::components::MAP_ID_COMPONENT.load(Ordering::Relaxed),
                ),
                (
                    "minecraft:map_post_processing",
                    chunkwake_protocol::components::MAP_POST_PROCESSING_COMPONENT
                        .load(Ordering::Relaxed),
                ),
                (
                    "minecraft:writable_book_content",
                    chunkwake_protocol::components::WRITABLE_BOOK_CONTENT_COMPONENT
                        .load(Ordering::Relaxed),
                ),
                (
                    "minecraft:written_book_content",
                    chunkwake_protocol::components::WRITTEN_BOOK_CONTENT_COMPONENT
                        .load(Ordering::Relaxed),
                ),
                (
                    "minecraft:container",
                    chunkwake_protocol::components::CONTAINER_COMPONENT.load(Ordering::Relaxed),
                ),
                (
                    "minecraft:dyed_color",
                    chunkwake_protocol::components::DYED_COLOR_COMPONENT.load(Ordering::Relaxed),
                ),
                (
                    "minecraft:item_name",
                    chunkwake_protocol::components::ITEM_NAME_COMPONENT.load(Ordering::Relaxed),
                ),
                (
                    "minecraft:item_model",
                    chunkwake_protocol::components::ITEM_MODEL_COMPONENT.load(Ordering::Relaxed),
                ),
                (
                    "minecraft:tooltip_style",
                    chunkwake_protocol::components::TOOLTIP_STYLE_COMPONENT.load(Ordering::Relaxed),
                ),
                (
                    "minecraft:tooltip_display",
                    chunkwake_protocol::components::TOOLTIP_DISPLAY_COMPONENT
                        .load(Ordering::Relaxed),
                ),
                (
                    "minecraft:enchantment_glint_override",
                    chunkwake_protocol::components::GLINT_OVERRIDE_COMPONENT
                        .load(Ordering::Relaxed),
                ),
                (
                    "minecraft:potion_contents",
                    chunkwake_protocol::components::POTION_CONTENTS_COMPONENT
                        .load(Ordering::Relaxed),
                ),
                (
                    "minecraft:fireworks",
                    chunkwake_protocol::components::FIREWORKS_COMPONENT.load(Ordering::Relaxed),
                ),
                (
                    "minecraft:instrument",
                    chunkwake_protocol::components::INSTRUMENT_COMPONENT.load(Ordering::Relaxed),
                ),
            ];
            return table
                .iter()
                .filter(|(_, id)| *id >= 0)
                .map(|(name, id)| format!("{name} {id}"))
                .collect::<Vec<_>>()
                .join("\n");
        }
        // `state x y z`: числовой id блока (NMS-мост для squaremap).
        if let Some(rest) = line.strip_prefix("state ") {
            let mut it = rest.split_whitespace();
            let parse = |v: Option<&str>| v.and_then(|v| v.parse::<i32>().ok());
            let (x, y, z) = (parse(it.next()), parse(it.next()), parse(it.next()));
            let (Some(x), Some(y), Some(z)) = (x, y, z) else {
                return "0".into();
            };
            return self.block([x, y, z]).unwrap_or(0).to_string();
        }
        // `nbtread <путь>` → корень gzip-NBT файла типизированным JSON (пусто —
        // файла нет); `nbtwrite <путь>\n<json>` → `1`/`0`. Данные Paper о мире
        // (`data/paper/metadata.dat`, `persistent_data_container.dat`).
        if let Some(path) = line.strip_prefix("nbtread ") {
            return match chunkwake_world::nbt::read_gzip_file(std::path::Path::new(path)) {
                Ok(Some(root)) => crate::stack_nbt::typed_compound(&root).to_string(),
                Ok(None) => String::new(),
                Err(e) => {
                    tracing::warn!("plugin nbtread {path}: {e}");
                    String::new()
                }
            };
        }
        if let Some(rest) = line.strip_prefix("nbtwrite ") {
            let Some((path, json)) = rest.split_once('\n') else {
                return "0".into();
            };
            let root = serde_json::from_str(json)
                .ok()
                .and_then(|v| crate::stack_nbt::untyped_compound(&v));
            let Some(root) = root else {
                return "0".into();
            };
            let path = std::path::Path::new(path);
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            return match chunkwake_world::nbt::write_gzip_file(path, &root) {
                Ok(()) => "1".into(),
                Err(e) => {
                    tracing::warn!("plugin nbtwrite {}: {e}", path.display());
                    "0".into()
                }
            };
        }
        // `pdc <uuid>` → `BukkitValues` игрока типизированным JSON;
        // `pdc <uuid> <json>` — заменить (уходит в `playerdata`).
        // `itemfromnbt <hex>` -> строка стека (`item count [json]`): формат
        // `CraftItemStack.deserializeBytes` (gzip-NBT `ItemStack.CODEC`).
        // `time` / `gametime` -> `World.getTime`/`getFullTime`;
        // `settime <ticks>` -> `World.setTime` (в пределах суток).
        if line == "time" {
            return self.day_time().rem_euclid(24_000).to_string();
        }
        if line == "gametime" {
            return self.game_time().to_string();
        }
        if let Some(rest) = line.strip_prefix("settime ") {
            let Ok(ticks) = rest.trim().parse::<i64>() else {
                return String::new();
            };
            // `CraftWorld.setTime`: вперёд до нужного времени суток.
            let now = self.day_time();
            let target = now + (ticks - now).rem_euclid(24_000);
            if let Some(to) = self.time_skip("CUSTOM", target) {
                self.set_day_time(to);
            }
            return "1".into();
        }
        // `fulltime` / `setfulltime <ticks>` -> `World.getFullTime` (часы мира).
        if line == "fulltime" {
            return self.day_time().to_string();
        }
        if let Some(rest) = line.strip_prefix("setfulltime ") {
            let Ok(ticks) = rest.trim().parse::<i64>() else {
                return String::new();
            };
            if let Some(to) = self.time_skip("CUSTOM", ticks) {
                self.set_day_time(to);
            }
            return "1".into();
        }
        // `forceload <blockX> <blockZ> add|remove` -> Bukkit chunk tickets.
        if let Some(rest) = line.strip_prefix("forceload ") {
            let mut parts = rest.split_whitespace();
            let (Some(x), Some(z), Some(action)) = (parts.next(), parts.next(), parts.next())
            else {
                return String::new();
            };
            let (Ok(x), Ok(z)) = (x.parse::<i32>(), z.parse::<i32>()) else {
                return String::new();
            };
            let add = action == "add";
            let held = self.force_load_here([x as f64, 0.0, z as f64], add);
            // `CraftWorld.addPluginChunkTicket` и `ServerLevel.setChunkForced`
            // догружают чанк сразу: он мог уйти, пока плагин ждал остальные.
            if add {
                self.load_chunk(x >> 4, z >> 4, true);
            }
            return held.to_string();
        }
        if let Some(rest) = line.strip_prefix("itemfromnbt ") {
            let line = crate::stack_nbt::unhex(rest.trim())
                .and_then(|bytes| chunkwake_world::nbt::read_root(&bytes).ok())
                .and_then(|root| crate::stack_nbt::from_nbt(&root, |n| self.item_id(n)))
                .map(|s| crate::stack_nbt::to_line(s, self.item_name(s.item)))
                .unwrap_or_default();
            return line;
        }
        // `itemnbt <item count [json]>` -> hex корневого NBT (для
        // `ItemStack.serializeAsBytes`).
        if let Some(rest) = line.strip_prefix("itemnbt ") {
            let Some(stack) = crate::stack_nbt::from_line(rest.trim(), |n| self.item_id(n)) else {
                return String::new();
            };
            let Some(tag) = crate::stack_nbt::to_nbt(stack, self.item_name(stack.item)) else {
                return String::new();
            };
            return crate::stack_nbt::hex(&chunkwake_world::nbt::write_root(&tag));
        }
        // `itembody <item count [json]>` -> hex `ItemStackTemplate` для
        // `ItemParticleOption` (`spawnParticle(..., ItemStack)`).
        if let Some(rest) = line.strip_prefix("itembody ") {
            let Some(stack) = crate::stack_nbt::from_line(rest.trim(), |n| self.item_id(n)) else {
                return String::new();
            };
            let mut w = Writer::new();
            inv::write_stack_template(&mut w, &stack);
            return crate::stack_nbt::hex(&w.buf);
        }
        if let Some(rest) = line.strip_prefix("pdc ") {
            let (id, json) = rest.split_once(' ').unwrap_or((rest, ""));
            let Ok(uuid) = Uuid::parse_str(id) else {
                return String::new();
            };
            if json.is_empty() {
                return self
                    .bukkit_values
                    .lock()
                    .unwrap()
                    .get(&uuid)
                    .map_or_else(String::new, |c| {
                        crate::stack_nbt::typed_compound(c).to_string()
                    });
            }
            let Some(c) = serde_json::from_str(json)
                .ok()
                .and_then(|v| crate::stack_nbt::untyped_compound(&v))
            else {
                return "0".into();
            };
            if let Some(save) = self.player_saves.lock().unwrap().get_mut(&uuid) {
                save.bukkit_values = (!c.is_empty()).then(|| c.clone());
            }
            self.bukkit_values.lock().unwrap().insert(uuid, c);
            return "1".into();
        }
        if let Some(rest) = line.strip_prefix("sign ") {
            return self.sign_request(rest);
        }
        if let Some(rest) = line.strip_prefix("container ") {
            return self.container_request(rest);
        }
        if let Some(rest) = line.strip_prefix("body ") {
            return self.body_request(rest);
        }
        // `top <uuid>`: слоты открытого станка, по строке на слот.
        if let Some(rest) = line.strip_prefix("top ") {
            let lines = |slots: &[Slot]| {
                let lines: Vec<String> = slots.iter().map(|s| self.slot_line(*s)).collect();
                lines.join("\n")
            };
            let (uuid, size) = rest.split_once(' ').unwrap_or((rest, ""));
            let Ok(uuid) = Uuid::parse_str(uuid) else {
                return String::new();
            };
            let top = self.open_tops.lock().unwrap().get(&uuid).cloned();
            // Без окна верх — сетка 2×2 самого игрока.
            return match top {
                Some(slots) => lines(&slots),
                None if size == "5" => {
                    let live = self.live.lock().unwrap();
                    live.get(&uuid)
                        .map_or_else(String::new, |l| lines(&l.slots[..5]))
                }
                None => String::new(),
            };
        }
        if let Some(rest) = line.strip_prefix("byuuid ") {
            let id = Uuid::parse_str(rest)
                .ok()
                .and_then(|u| self.entity_by_uuid(u));
            return id.map_or_else(String::new, |id| id.to_string());
        }
        if let Some(rest) = line.strip_prefix("visdefault ") {
            if let Some((id, on)) = rest.split_once(' ')
                && let Ok(id) = id.parse()
            {
                self.hub.visibility.set_default(id, on.trim() == "1");
            }
            return String::new();
        }
        if let Some(rest) = line.strip_prefix("merchant ") {
            return self.merchant_request(rest);
        }
        if let Some(rest) = line.strip_prefix("inv ") {
            return self.plugin_inv_request(rest);
        }
        if let Some(rest) = line
            .strip_prefix("mob ")
            .or_else(|| line.strip_prefix("entity "))
        {
            // Сущность могла уйти в другой мир: обёртка плагина этого не знает.
            let moved = rest
                .split(' ')
                .nth(1)
                .filter(|_| !rest.starts_with("list"))
                .and_then(|v| v.parse().ok())
                .and_then(|id| self.moved_dimension(id));
            let ask = || {
                if line.starts_with("mob ") {
                    self.mob_request(rest)
                } else {
                    self.entity_request(rest)
                }
            };
            return match moved {
                Some(dim) => with_dim(dim, ask),
                None => ask(),
            };
        }
        // `data entity <uuid> [json]`, `data block <x> <y> <z> [json]`:
        // NBT как у `/data get` и `/data merge`, типизированным JSON.
        if let Some(rest) = line
            .strip_prefix("data ")
            .filter(|r| r.starts_with("entity ") || r.starts_with("block "))
        {
            return self.plugin_data(rest);
        }
        if let Some(rest) = line.strip_prefix("fx ") {
            return self.world_effect_request(rest);
        }
        if let Some(rest) = line.strip_prefix("attr ") {
            return self.plugin_attribute(rest);
        }
        if let Some(rest) = line.strip_prefix("enchant ") {
            return self.plugin_enchant(rest);
        }
        if line == "tps" {
            return self.tick_meter_line();
        }
        // `tick` - число серверных тиков для `Server.getCurrentTick()`.
        if line == "tick" {
            return self.ticks.lock().unwrap().total().to_string();
        }
        // `mspt`: работа тика за 5 с, 10 с и 1 мин — по тройке avg min max
        // через пробел (Paper `/mspt`), `?` — замеров ещё нет.
        if line == "mspt" {
            let ticks = self.ticks.lock().unwrap();
            return [100, 200, 1200]
                .map(|n| match ticks.mspt_over(n) {
                    Some((avg, min, max)) => format!("{avg} {min} {max}"),
                    None => "? ? ?".into(),
                })
                .join(" ");
        }
        // `tag block|item имя`: состав ванильного тега через пробел (вложенные
        // уже раскрыты), `!` — такого тега нет. `Server.getTag` плагинов.
        if let Some(rest) = line.strip_prefix("tag ") {
            let tags = match rest.split_once(' ') {
                Some(("block", name)) => self.survival.block_tags.get(name),
                Some(("item", name)) => self.survival.item_tags.get(name),
                Some(("entity_types", name)) => self.survival.entity_type_tags.get(name),
                Some(("damage_type", name)) => self.survival.damage_tags.get(name),
                Some((registry, name)) => {
                    return self
                        .registry_tag(registry, name)
                        .map_or_else(|| "!".into(), |ids| ids.join(" "));
                }
                _ => None,
            };
            return tags.map_or_else(
                || "!".into(),
                |set| {
                    let mut ids: Vec<&str> = set.iter().map(|n| n.as_ref()).collect();
                    ids.sort_unstable();
                    ids.join(" ")
                },
            );
        }
        // `tags реестр с_какого`: имена тегов реестра по строке, порциями.
        if let Some(rest) = line.strip_prefix("tags ") {
            let (name, from) = rest.split_once(' ').unwrap_or((rest, "0"));
            let from: usize = from.parse().unwrap_or(0);
            let mut out = String::new();
            let tags = self
                .survival
                .registry_tags
                .iter()
                .find(|r| r.registry == name);
            for (tag, _) in tags.into_iter().flat_map(|r| &r.tags).skip(from) {
                if out.len() + tag.len() + 1 > 7000 {
                    break;
                }
                out.push_str(tag);
                out.push('\n');
            }
            return out;
        }
        if line == "seed" {
            return self.active_seed().to_string();
        }
        // `sealevel`: `World.getSeaLevel()` - уровень моря генератора
        // (в flat-мирах это minY+1, а не 63).
        if line == "sealevel" {
            return self.login.spawn.sea_level.to_string();
        }
        // `dropitem x y z разброс предмет`: `World.dropItem(Naturally)`.
        if let Some(rest) = line.strip_prefix("dropitem ") {
            // Без промежуточного `Vec`: плагины, ставящие предметы пачками,
            // зовут это на каждый предмет.
            let mut it = rest.splitn(5, ' ');
            let num = |v: Option<&str>| v.and_then(|v| v.parse::<f64>().ok());
            let (x, y, z) = (num(it.next()), num(it.next()), num(it.next()));
            let natural = it.next() == Some("1");
            let (Some(x), Some(y), Some(z)) = (x, y, z) else {
                return "0".into();
            };
            let Some(stack) = it
                .next()
                .and_then(|l| crate::stack_nbt::from_line(l, |n| self.item_id(n)))
            else {
                return "0".into();
            };
            let (at, vel) = if natural {
                // `dropItemNaturally`: сдвиг до ±0.25 и скорость выпавшего из блока.
                let r: [f64; 3] = rand::random();
                (
                    [
                        x + r[0] * 0.5 - 0.25,
                        y + r[1] * 0.5 - 0.25,
                        z + r[2] * 0.5 - 0.25,
                    ],
                    items::pop_velocity(rand::random(), rand::random()),
                )
            } else {
                // `new ItemEntity(level, x, y, z, stack)`.
                let r: [f64; 2] = rand::random();
                ([x, y, z], [r[0] * 0.2 - 0.1, 0.2, r[1] * 0.2 - 0.1])
            };
            let id = self.drop_item(at, vel, stack, items::BLOCK_DELAY);
            return format!("{id} {}", entity_uuid(id));
        }
        if let Some(name) = line.strip_prefix("defaultdata ") {
            return self
                .survival
                .block_defaults
                .get(name)
                .map_or(String::new(), |&s| self.state_string(s));
        }
        if let Some(name) = line.strip_prefix("isblock ") {
            return if self.survival.block_defaults.contains_key(name) {
                "1"
            } else {
                "0"
            }
            .into();
        }
        if let Some(from) = line.strip_prefix("blocks ") {
            let from: usize = from.trim().parse().unwrap_or(0);
            let mut names: Vec<&String> = self.survival.block_defaults.keys().collect();
            names.sort();
            let mut out = String::new();
            for n in names.into_iter().skip(from) {
                if out.len() + n.len() + 1 > 7000 {
                    break;
                }
                out.push_str(n);
                out.push('\n');
            }
            return out;
        }
        // `enchantinfo имя`: предметы `supported_items`, затем `exclusive_set` (через пробел).
        if let Some(name) = line.strip_prefix("enchantinfo ") {
            let Some(d) = self
                .survival
                .enchanting
                .defs
                .iter()
                .find(|d| d.name == name.trim())
            else {
                return String::new();
            };
            let join = |set: &HashSet<String>| {
                let mut v: Vec<&str> = set.iter().map(String::as_str).collect();
                v.sort_unstable();
                v.join(" ")
            };
            return format!("{}\n{}", join(&d.supported), join(&d.exclusive));
        }
        // `registry attribute 0`: ключи реестра по порядку ID с номера `from`,
        // по строке, кусками до 7000 байт (ответ влезает в буфер моста);
        // пусто — ключи кончились или реестра нет. `Registry` плагинов.
        if let Some(rest) = line.strip_prefix("registry ") {
            let (name, from) = rest.trim().split_once(' ').unwrap_or((rest.trim(), "0"));
            let from: usize = from.parse().unwrap_or(0);
            let mut out = String::new();
            for k in self
                .survival
                .registry_keys
                .get(name)
                .into_iter()
                .flatten()
                .skip(from)
            {
                if out.len() + k.len() + 1 > 7000 {
                    break;
                }
                out.push_str(k);
                out.push('\n');
            }
            return out;
        }
        // `potioneffects minecraft:strong_healing`: «эффект тики сила» через `;`.
        if let Some(name) = line.strip_prefix("potioneffects ") {
            return crate::potions::effects(name.trim())
                .iter()
                .map(|e| format!("{} {} {}", e.effect, e.duration, e.amplifier))
                .collect::<Vec<_>>()
                .join(";");
        }
        // `attrdefault minecraft:max_health`: умолчание атрибута, пусто — нет такого.
        if let Some(name) = line.strip_prefix("attrdefault ") {
            return crate::play::commands::attribute::default_value(name.trim())
                .map_or(String::new(), |v| v.to_string());
        }
        // `gamerules`: `имя bool|int умолчание текущее` по строке (`GameRule`,
        // `World.getGameRuleValue`).
        if line == "gamerules" {
            let defaults = crate::play::commands::state::defaults();
            return defaults
                .iter()
                .map(|(name, default)| {
                    let kind = match default {
                        crate::play::commands::state::RuleValue::Bool(_) => "bool",
                        crate::play::commands::state::RuleValue::Int(_) => "int",
                        crate::play::commands::state::RuleValue::Text(_) => "text",
                    };
                    let current = self.rule(name).unwrap_or_else(|| default.clone());
                    format!("{name} {kind} {} {}", default.render(), current.render())
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
        // `ruleget имя`: значение правила мира, пусто — такого нет.
        if let Some(name) = line.strip_prefix("ruleget ") {
            return self.rule(name).map_or_else(String::new, |v| v.render());
        }
        // `gamerule имя значение`: `1` — записано, пусто — нет правила или
        // значение не того типа (`World.setGameRule`).
        if let Some(rest) = line.strip_prefix("gamerule ") {
            let Some((name, value)) = rest.trim().split_once(' ') else {
                return String::new();
            };
            let parsed = self.rule(name).and_then(|cur| cur.parse_like(value));
            // `CraftEventFactory.handleGameRuleSet`: событие вправе отменить
            // или заменить значение.
            let parsed = parsed.and_then(|v| {
                let asked = self.gamerule_event(name, &v.render(), None)?;
                v.parse_like(&asked)
            });
            return match parsed.and_then(|v| self.set_rule(name, v)) {
                Some(_) => {
                    self.on_gamerule_changed(name);
                    "1".into()
                }
                None => String::new(),
            };
        }
        if line == "enchantments" {
            return self.survival.enchantments.join(
                "
",
            );
        }
        if line == "effects" {
            let mut all: Vec<(&i32, &String)> =
                self.survival.effects.iter().map(|(k, v)| (v, k)).collect();
            all.sort();
            return all
                .into_iter()
                .map(|(_, k)| k.as_str())
                .collect::<Vec<_>>()
                .join("\n");
        }
        let mut it = line.split_whitespace();
        let cmd = it.next();
        let mut n = || it.next().and_then(|s| s.parse::<i32>().ok());
        let (Some(x), Some(y), Some(z)) = (n(), n(), n()) else {
            return String::new();
        };
        match cmd {
            Some("get") => self
                .block([x, y, z])
                .map_or(String::new(), |s| self.state_name(s).to_owned()),
            Some("light") => {
                // `skylight blocklight`: плагинам нужны оба уровня (BlueMap
                // рисует освещение по ним). Нет чанка — как у ванили: 15 неба, 0 блока.
                self.flush_light();
                let (sky, block) = self.with_world(|w| {
                    (
                        w.sky_light_at([x, y, z]).unwrap_or(15),
                        w.block_light_at([x, y, z]).unwrap_or(0),
                    )
                });
                format!("{sky} {block}")
            }
            Some("data") => self
                .block([x, y, z])
                .map_or(String::new(), |s| self.state_string(s)),
            Some("set") => {
                let state = it.next().and_then(|spec| self.parse_state(spec));
                let physics = it.next() != Some("0");
                if state.is_some_and(|s| self.place_for_plugin([x, y, z], s, physics)) {
                    "1"
                } else {
                    "0"
                }
                .into()
            }
            _ => String::new(),
        }
    }

    /// `Block.getType`/`getBlockData`: id состояния в мире с номером `dim`
    /// ([`Dimension::plugin_id`]). Самый частый вызов плагинов — без строк.
    pub fn plugin_block(&self, dim: i32, p: [i32; 3]) -> Option<u32> {
        let dim = Dimension::from_plugin_id(dim)?;
        if self.dims.contains_key(&dim) {
            with_dim(dim, || self.load_for_plugin(p[0] >> 4, p[2] >> 4));
        }
        self.block_in(dim, p)
    }

    /// Чтение мира плагином поднимает чанк, как `ServerLevel.getChunk`:
    /// выгрузчик мог убрать столбец между двумя вызовами плагина, и вместо
    /// сохранённых блоков читался бы шаблон мира.
    pub(super) fn load_for_plugin(&self, x: i32, z: i32) {
        let held = HELD_WORLD.with(std::cell::Cell::get).is_some();
        if held || LoadedOnly::active() {
            return;
        }
        let present = self
            .dim_state()
            .edited
            .read()
            .unwrap()
            .contains_key(&(x, z));
        if !present {
            self.load_chunk(x, z, true);
            self.admit_arrived();
        }
    }

    /// `Block.setBlockData` по id состояния; `false` — мира нет или Y вне границ.
    pub fn plugin_set_block(&self, dim: i32, p: [i32; 3], state: u32, physics: bool) -> bool {
        let Some(dim) = Dimension::from_plugin_id(dim).filter(|d| self.dims.contains_key(d)) else {
            return false;
        };
        (state as usize) < self.survival.block_names.len()
            && with_dim(dim, || self.place_for_plugin(p, state, physics))
    }

    /// Физика на потоке плагинов — сразу, как в Paper: факел без стены падает
    /// до возврата из `setType`. С чужого потока её проведёт тик: события
    /// редстоуна ждали бы поток плагинов.
    pub(super) fn place_for_plugin(&self, p: [i32; 3], state: u32, physics: bool) -> bool {
        struct Restore(bool);
        impl Drop for Restore {
            fn drop(&mut self) {
                DEFER_LIGHT.set(self.0);
            }
        }
        let placed = {
            let _restore = Restore(DEFER_LIGHT.replace(true));
            self.set_block(p, state).is_some()
        };
        if !placed {
            return false;
        }
        if physics {
            if self.hooks().is_some_and(|h| h.on_plugin_thread()) {
                self.wake_near(p);
            } else {
                self.sim().deferred_updates.lock().unwrap().push(p);
            }
            self.mark_work();
        }
        true
    }
}
