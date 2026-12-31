//! Содержимое контейнеров.

use super::*;

/// Контейнеры с `RandomizableContainerBlockEntity`: у них есть `LootTable`.
pub(super) fn is_randomizable_container(block: &str) -> bool {
    block.ends_with("chest")
        || block.ends_with("barrel")
        || block.ends_with("shulker_box")
        || matches!(block, "minecraft:dispenser" | "minecraft:dropper")
}

/// `minecraft:block_entity_data`: тип блок-сущности и NBT без `id`.
pub(super) fn block_entity_data_nbt(
    data: &chunkwake_protocol::components::BlockEntityData,
) -> Option<(String, Compound)> {
    let id = chunkwake_protocol::components::block_entity_type_name(data.kind)?.to_owned();
    Some((id, crate::stack_nbt::net_to_compound(&data.tag)?))
}

/// `BaseContainerBlockEntity.applyImplicitComponents`: имя, замок и добыча.
/// Возвращает содержимое `minecraft:container` для второго шага.
pub(super) fn apply_container_components(
    e: &chunkwake_protocol::components::Extra,
    block: &str,
    nbt: &mut Compound,
) -> Option<Vec<Slot>> {
    if block == "minecraft:lectern" {
        return None;
    }
    if let Some(name) = &e.custom_name {
        nbt.insert(
            "CustomName".into(),
            crate::stack_nbt::json_to_tag(&crate::stack_nbt::text_json(name)),
        );
    }
    if let Some(lock) = &e.lock
        && let Some(Tag::Compound(c)) = crate::play::commands::snbt::parse_value(lock)
    {
        nbt.insert("lock".into(), Tag::Compound(c));
    }
    if is_randomizable_container(block)
        && let Some(loot) = &e.container_loot
        && let Some(c) =
            crate::play::commands::snbt::parse_value(loot).and_then(|t| t.as_compound().cloned())
    {
        if let Some(table) = c.get("loot_table").and_then(Tag::as_str) {
            nbt.insert("LootTable".into(), Tag::String(table.to_owned()));
        }
        if let Some(seed) = c.get("seed").and_then(Tag::as_i64).filter(|&s| s != 0) {
            nbt.insert("LootTableSeed".into(), Tag::Long(seed));
        }
    }
    (!e.container.is_empty()).then(|| e.container.clone())
}

/// Ключ перевода названия контейнера по умолчанию (`getDefaultName`).
pub(super) fn container_name_key(block: &str) -> &'static str {
    match block {
        "minecraft:barrel" => "container.barrel",
        "minecraft:hopper" => "container.hopper",
        "minecraft:dispenser" => "container.dispenser",
        "minecraft:dropper" => "container.dropper",
        "minecraft:furnace" => "container.furnace",
        "minecraft:blast_furnace" => "container.blast_furnace",
        "minecraft:smoker" => "container.smoker",
        "minecraft:brewing_stand" => "container.brewing",
        "minecraft:crafter" => "container.crafter",
        n if n.ends_with("shulker_box") => "container.shulkerBox",
        _ => "container.chest",
    }
}

pub(super) fn container_entity(block: &str) -> Option<&'static str> {
    match block {
        "minecraft:chest" => Some("minecraft:chest"),
        "minecraft:copper_chest"
        | "minecraft:exposed_copper_chest"
        | "minecraft:weathered_copper_chest"
        | "minecraft:oxidized_copper_chest"
        | "minecraft:waxed_copper_chest"
        | "minecraft:waxed_exposed_copper_chest"
        | "minecraft:waxed_weathered_copper_chest"
        | "minecraft:waxed_oxidized_copper_chest" => Some("minecraft:chest"),
        "minecraft:trapped_chest" => Some("minecraft:trapped_chest"),
        "minecraft:barrel" => Some("minecraft:barrel"),
        "minecraft:brewing_stand" => Some("minecraft:brewing_stand"),
        "minecraft:hopper" => Some("minecraft:hopper"),
        "minecraft:dispenser" => Some("minecraft:dispenser"),
        "minecraft:dropper" => Some("minecraft:dropper"),
        n if n.ends_with("shulker_box") => Some("minecraft:shulker_box"),
        "minecraft:furnace" => Some("minecraft:furnace"),
        "minecraft:blast_furnace" => Some("minecraft:blast_furnace"),
        "minecraft:smoker" => Some("minecraft:smoker"),
        // Лектор — блок-сущность (`LecternBlockEntity`): в ней лежат книга и
        // страница, по ним считается сигнал компаратора.
        "minecraft:lectern" => Some("minecraft:lectern"),
        "minecraft:crafter" => Some("minecraft:crafter"),
        // `DecoratedPotBlockEntity`: один слот, NBT-ключ `item`.
        "minecraft:decorated_pot" => Some("minecraft:decorated_pot"),
        // `ChiseledBookShelfBlockEntity`: 6 слотов, `Items` + `last_interacted_slot`.
        "minecraft:chiseled_bookshelf" => Some("minecraft:chiseled_bookshelf"),
        // `ShelfBlockEntity`: 3 слота, у каждого дерева свой блок.
        n if n.ends_with("_shelf") => Some("minecraft:shelf"),
        _ => None,
    }
}

/// NBT блок-сущности, записанный популятором плагина (`PdcImpl.Nbt.encode`).
pub fn plugin_tile_nbt(json: &str) -> Option<Compound> {
    crate::stack_nbt::untyped_compound(&serde_json::from_str(json).ok()?)
}

/// Блок-сущность по умолчанию для блока, пришедшего из генератора или
/// популятора плагина: такой чанк не проходит через `LevelChunk.setBlockState`,
/// который в ванили сам создаёт блок-сущность по состоянию блока.
pub fn generated_block_entity(block: &str) -> Option<BlockEntity> {
    let id = if let Some(id) = container_entity(block) {
        id
    } else if let Some(id) = signs::sign_entity(block) {
        id
    } else {
        match block {
            "minecraft:ender_chest" => "minecraft:ender_chest",
            "minecraft:beacon" => "minecraft:beacon",
            "minecraft:beehive" | "minecraft:bee_nest" => "minecraft:beehive",
            "minecraft:bell" => "minecraft:bell",
            "minecraft:comparator" => "minecraft:comparator",
            "minecraft:conduit" => "minecraft:conduit",
            "minecraft:daylight_detector" => "minecraft:daylight_detector",
            "minecraft:enchanting_table" => "minecraft:enchanting_table",
            "minecraft:end_gateway" => "minecraft:end_gateway",
            "minecraft:end_portal" => "minecraft:end_portal",
            "minecraft:jukebox" => "minecraft:jukebox",
            "minecraft:spawner" => "minecraft:mob_spawner",
            "minecraft:sculk_catalyst" => "minecraft:sculk_catalyst",
            "minecraft:sculk_sensor" => "minecraft:sculk_sensor",
            "minecraft:calibrated_sculk_sensor" => "minecraft:calibrated_sculk_sensor",
            "minecraft:sculk_shrieker" => "minecraft:sculk_shrieker",
            "minecraft:creaking_heart" => "minecraft:creaking_heart",
            "minecraft:potent_sulfur" => "minecraft:potent_sulfur",
            "minecraft:trial_spawner" => "minecraft:trial_spawner",
            "minecraft:vault" => "minecraft:vault",
            "minecraft:command_block"
            | "minecraft:chain_command_block"
            | "minecraft:repeating_command_block" => "minecraft:command_block",
            "minecraft:campfire" | "minecraft:soul_campfire" => "minecraft:campfire",
            "minecraft:moving_piston" => "minecraft:piston",
            "minecraft:suspicious_sand" | "minecraft:suspicious_gravel" => {
                "minecraft:brushable_block"
            }
            n if n.ends_with("_banner") => "minecraft:banner",
            n if is_skull_block(n) => "minecraft:skull",
            n if n.ends_with("copper_golem_statue") => "minecraft:copper_golem_statue",
            n => {
                let be = block_editors::default_generated_entity(n)?;
                return Some(be);
            }
        }
    };
    let mut nbt = match id {
        "minecraft:sign" | "minecraft:hanging_sign" => signs::new_sign_nbt(),
        "minecraft:campfire" => {
            let mut nbt = Compound::new();
            nbt.insert("Items".into(), Tag::List(Vec::new()));
            nbt.insert("CookingTimes".into(), Tag::IntArray(vec![0; 4]));
            nbt.insert("CookingTotalTimes".into(), Tag::IntArray(vec![0; 4]));
            // `Paper.StopCooking` — ByteBuffer из четырёх байт.
            nbt.insert("Paper.StopCooking".into(), Tag::ByteArray(vec![0; 4]));
            nbt
        }
        "minecraft:command_block" => command_blocks::default_nbt(block),
        "minecraft:chiseled_bookshelf" => {
            let mut nbt = Compound::new();
            nbt.insert("Items".into(), Tag::List(Vec::new()));
            nbt.insert("last_interacted_slot".into(), Tag::Int(-1));
            nbt
        }
        "minecraft:shelf" => {
            let mut nbt = Compound::new();
            nbt.insert("Items".into(), Tag::List(Vec::new()));
            nbt.insert("align_items_to_bottom".into(), Tag::Byte(0));
            nbt
        }
        "minecraft:hopper" => {
            let mut nbt = Compound::new();
            nbt.insert("Items".into(), Tag::List(Vec::new()));
            nbt.insert("TransferCooldown".into(), Tag::Int(-1));
            nbt
        }
        "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker" => {
            let mut nbt = Compound::new();
            nbt.insert("Items".into(), Tag::List(Vec::new()));
            nbt.insert("cooking_time_spent".into(), Tag::Int(0));
            nbt.insert("cooking_total_time".into(), Tag::Int(0));
            nbt.insert("lit_time_remaining".into(), Tag::Int(0));
            nbt.insert("lit_total_time".into(), Tag::Int(0));
            nbt.insert("speed_multiplier".into(), Tag::Float(1.0));
            nbt.insert("RecipesUsed".into(), Tag::Compound(Compound::new()));
            nbt.insert("Paper.CookSpeedMultiplier".into(), Tag::Double(1.0));
            nbt
        }
        "minecraft:brewing_stand" => {
            let mut nbt = Compound::new();
            nbt.insert("Items".into(), Tag::List(Vec::new()));
            nbt.insert("BrewTime".into(), Tag::Int(0));
            nbt.insert("total_brew_time".into(), Tag::Int(400));
            nbt.insert("Fuel".into(), Tag::Int(0));
            nbt.insert("total_fuel".into(), Tag::Int(20));
            nbt.insert("speed_multiplier".into(), Tag::Float(1.0));
            nbt
        }
        "minecraft:beacon" => {
            let mut nbt = Compound::new();
            nbt.insert("Levels".into(), Tag::Int(0));
            nbt.insert("Paper.Range".into(), Tag::Double(-1.0));
            nbt
        }
        "minecraft:end_gateway" => {
            let mut nbt = Compound::new();
            nbt.insert("Age".into(), Tag::Long(0));
            nbt
        }
        "minecraft:potent_sulfur" => {
            let mut nbt = Compound::new();
            nbt.insert("countdown".into(), Tag::Int(-1));
            nbt
        }
        "minecraft:sculk_catalyst" => {
            let mut nbt = Compound::new();
            nbt.insert("cursors".into(), Tag::List(Vec::new()));
            nbt
        }
        "minecraft:sculk_sensor" | "minecraft:calibrated_sculk_sensor" => {
            let mut nbt = Compound::new();
            nbt.insert("last_vibration_frequency".into(), Tag::Int(0));
            nbt
        }
        "minecraft:sculk_shrieker" => {
            let mut nbt = Compound::new();
            nbt.insert("warning_level".into(), Tag::Int(0));
            nbt
        }
        "minecraft:beehive" => {
            let mut nbt = Compound::new();
            nbt.insert("bees".into(), Tag::List(Vec::new()));
            nbt.insert("Bukkit.MaxEntities".into(), Tag::Int(3));
            nbt
        }
        "minecraft:crafter" => {
            let mut nbt = Compound::new();
            nbt.insert("crafting_ticks_remaining".into(), Tag::Int(0));
            nbt.insert("disabled_slots".into(), Tag::IntArray(Vec::new()));
            nbt.insert("triggered".into(), Tag::Int(0));
            nbt
        }
        "minecraft:comparator" => {
            let mut nbt = Compound::new();
            nbt.insert("OutputSignal".into(), Tag::Int(0));
            nbt
        }
        "minecraft:mob_spawner" => generated_spawner_nbt(),
        _ => Compound::new(),
    };
    // Item-контейнеры в 26.3 всегда сохраняют `Items` (пустой список, если
    // пусто); исключения: лектерн (`Book`) и украшенный горшок (`item`).
    if container_entity(block)
        .is_some_and(|c| !matches!(c, "minecraft:lectern" | "minecraft:decorated_pot"))
        && !nbt.contains_key("Items")
    {
        nbt.insert("Items".into(), Tag::List(Vec::new()));
    }
    Some(BlockEntity { id: id.into(), nbt })
}

/// `BaseSpawner.save` по умолчанию: без `SpawnData` (его ставит структура
/// через `setEntityId`), с пустыми `SpawnPotentials` и штатными задержками.
pub(super) fn generated_spawner_nbt() -> Compound {
    let mut nbt = Compound::new();
    nbt.insert("SpawnPotentials".into(), Tag::List(Vec::new()));
    // `Paper.*` Paper пишет только при выходе значений за short (32767).
    nbt.insert("Delay".into(), Tag::Short(20));
    nbt.insert("MinSpawnDelay".into(), Tag::Short(200));
    nbt.insert("MaxSpawnDelay".into(), Tag::Short(800));
    nbt.insert("SpawnCount".into(), Tag::Short(4));
    nbt.insert("MaxNearbyEntities".into(), Tag::Short(6));
    nbt.insert("RequiredPlayerRange".into(), Tag::Short(16));
    nbt.insert("SpawnRange".into(), Tag::Short(4));
    nbt
}

/// `RotationSegment.convertToSegment(Direction)`: север 0, восток 4,
/// юг 8, запад 12 (порядок `DIRS`: низ, верх, север, юг, запад, восток).
pub(super) fn skull_rotation(facing: usize) -> i32 {
    [0, 0, 0, 8, 12, 4][facing.min(5)]
}

/// `SkullBlock` (включая настенные черепа): у блока есть
/// `SkullBlockEntity` с `note_block_sound` и `custom_name`.
pub(super) fn is_skull_block(block: &str) -> bool {
    matches!(
        block,
        "minecraft:player_head"
            | "minecraft:player_wall_head"
            | "minecraft:skeleton_skull"
            | "minecraft:skeleton_wall_skull"
            | "minecraft:wither_skeleton_skull"
            | "minecraft:wither_skeleton_wall_skull"
            | "minecraft:zombie_head"
            | "minecraft:zombie_wall_head"
            | "minecraft:creeper_head"
            | "minecraft:creeper_wall_head"
            | "minecraft:dragon_head"
            | "minecraft:dragon_wall_head"
            | "minecraft:piglin_head"
            | "minecraft:piglin_wall_head"
    )
}

pub(super) fn update_container_viewers(
    map: &mut FastMap<[i32; 3], Vec<Uuid>>,
    uuid: Uuid,
    positions: &[[i32; 3]],
    add: bool,
) -> Vec<([i32; 3], usize)> {
    let mut out = Vec::with_capacity(positions.len());
    for &pos in positions {
        let n = {
            let viewers = map.entry(pos).or_default();
            if add {
                if !viewers.contains(&uuid) {
                    viewers.push(uuid);
                }
            } else {
                viewers.retain(|id| *id != uuid);
            }
            viewers.len()
        };
        if n == 0 {
            map.remove(&pos);
        }
        out.push((pos, n));
    }
    out
}

/// Увеличивает ревизию всех частей контейнера (двойной сундук — две).
pub(super) fn bump_container_revisions(map: &mut FastMap<[i32; 3], u64>, positions: &[[i32; 3]]) {
    for &pos in positions {
        *map.entry(pos).or_default() += 1;
    }
}

/// Максимальная ревизия среди частей; `0` — контейнер ещё не меняли из API.
pub(super) fn container_revision_of(map: &FastMap<[i32; 3], u64>, positions: &[[i32; 3]]) -> u64 {
    positions
        .iter()
        .filter_map(|pos| map.get(pos))
        .copied()
        .max()
        .unwrap_or(0)
}

/// Слотов в контейнере: воронка 5, раздатчик и выбрасыватель 9, сундук и бочка 27.
pub(super) fn container_size(block: &str) -> usize {
    match block {
        "minecraft:hopper" => 5,
        "minecraft:brewing_stand" => 5,
        "minecraft:dispenser" | "minecraft:dropper" | "minecraft:crafter" => 9,
        "minecraft:decorated_pot" => 1,
        "minecraft:chiseled_bookshelf" => 6,
        n if n.ends_with("_shelf") => 3,
        _ => 27,
    }
}

/// `SelectableSlotContainer.getHitSlot`: `rows`×`columns`, грань должна
/// совпадать с `facing`; слот = колонка + ряд·columns.
pub(super) fn selectable_slot(
    face: &str,
    facing: &str,
    cursor: [f32; 3],
    rows: i32,
    columns: i32,
) -> Option<usize> {
    if face != facing {
        return None;
    }
    let (u, v) = match face {
        "north" => (1.0 - cursor[0], cursor[1]),
        "south" => (cursor[0], cursor[1]),
        "west" => (cursor[2], cursor[1]),
        "east" => (1.0 - cursor[2], cursor[1]),
        _ => return None,
    };
    let column = ((u * columns as f32).floor() as i32).clamp(0, columns - 1);
    let row = (((1.0 - v) * rows as f32).floor() as i32).clamp(0, rows - 1);
    Some((column + row * columns) as usize)
}

/// `ChiseledBookShelfBlock`: 2 ряда × 3 колонки.
pub(super) fn chiseled_shelf_slot(face: &str, facing: &str, cursor: [f32; 3]) -> Option<usize> {
    selectable_slot(face, facing, cursor, 2, 3)
}

/// `ShelfBlock`: 1 ряд × 3 колонки.
pub(super) fn shelf_slot(face: &str, facing: &str, cursor: [f32; 3]) -> Option<usize> {
    selectable_slot(face, facing, cursor, 1, 3)
}

#[own_unit]
impl PlayPlan {
    /// Сундук Края вошедшего игрока: общий с плагинами инвентарь.
    pub(super) fn open_ender(&self, uuid: Uuid, slots: &[Slot]) {
        let id = self.next_plugin_inv.fetch_add(1, Ordering::Relaxed);
        self.plugin_invs.lock().unwrap().insert(
            id,
            PluginInv {
                slots: slots.to_vec(),
                menu: self.survival.menu_rows[2],
                player: None,
            },
        );
        if let Some(old) = self.ender_invs.lock().unwrap().insert(uuid, id) {
            self.plugin_invs.lock().unwrap().remove(&old);
        }
    }

    /// Правки плагинов в сундуке Края; `true` — содержимое изменилось.
    pub(super) fn pull_ender(&self, uuid: Uuid, ender: &mut Vec<Slot>) -> bool {
        let Some(id) = self.ender_invs.lock().unwrap().get(&uuid).copied() else {
            return false;
        };
        let invs = self.plugin_invs.lock().unwrap();
        match invs.get(&id) {
            Some(p) if p.slots != *ender => {
                ender.clone_from(&p.slots);
                true
            }
            _ => false,
        }
    }

    /// Игрок сам переложил вещи в сундуке Края.
    pub(super) fn push_ender(&self, uuid: Uuid, ender: &[Slot]) {
        let Some(id) = self.ender_invs.lock().unwrap().get(&uuid).copied() else {
            return;
        };
        if let Some(p) = self.plugin_invs.lock().unwrap().get_mut(&id) {
            p.slots = ender.to_vec();
        }
        let pos = plugin_pos(id);
        for tx in self.controls.lock().unwrap().values() {
            let _ = tx.send(Control::ContainerChanged(pos));
        }
    }

    /// `BaseContainerBlockEntity.canOpen` / `LockCode.canUnlock`: смотреть
    /// только на предмет в главной руке (наблюдателя отсекает вызывающий код).
    pub(super) fn container_locked(&self, pos: [i32; 3], state: &PlayerState) -> bool {
        let Some(be) = self.block_entity(pos) else {
            return false;
        };
        let Some(lock) = be.nbt.get("lock").and_then(Tag::as_compound) else {
            return false;
        };
        let held = state.inv.held();
        let name = held.map_or("", |s| self.item_name(s.item));
        !self::lock::can_unlock(lock, held, name, &self.survival.item_tags)
    }

    /// [`Self::container_locked`] с `BlockLockCheckEvent` и уведомлением.
    pub(super) fn refused_by_lock(
        &self,
        uuid: Uuid,
        pos: [i32; 3],
        block: &str,
        state: &PlayerState,
    ) -> bool {
        if self.wants(Event::BlockLockCheck) {
            let reply =
                self.sync_player_event(Event::BlockLockCheck, uuid, || world_events::xyz(pos));
            match reply.as_deref() {
                // `Result.ALLOW`.
                Some("a") => return false,
                // `Result.DENY`: сообщение и звук из события.
                Some(r) if r.starts_with("d\n") => {
                    let mut lines = r.lines().skip(1);
                    if let Some(msg) = lines
                        .next()
                        .and_then(|m| serde_json::from_str::<serde_json::Value>(m).ok())
                    {
                        self.send_title(uuid, "actionbar", msg);
                    }
                    if let Some(sound) = lines.next().filter(|s| *s != "-") {
                        self.block_sound(None, sound, pos, 1.0, 1.0);
                    }
                    return true;
                }
                // Свой предмет-ключ.
                Some(r) if r.starts_with("k\n") => {
                    let key = crate::stack_nbt::from_line(&r[2..], |n| self.item_id(n));
                    let lock = self
                        .block_entity(pos)
                        .and_then(|be| be.nbt.get("lock").and_then(Tag::as_compound).cloned());
                    let refused = lock.is_some_and(|lock| {
                        let name = key.map_or("", |s| self.item_name(s.item));
                        !self::lock::can_unlock(&lock, key, name, &self.survival.item_tags)
                    });
                    if refused {
                        self.locked_container_notice(uuid, pos, block);
                    }
                    return refused;
                }
                _ => {}
            }
        }
        let refused = self.container_locked(pos, state);
        if refused {
            self.locked_container_notice(uuid, pos, block);
        }
        refused
    }

    /// `BaseContainerBlockEntity.sendChestLockedNotifications`: сообщение над
    /// хотбаром `container.isLocked` и звук `block.chest.locked` всем рядом.
    pub(super) fn locked_container_notice(&self, uuid: Uuid, pos: [i32; 3], block: &str) {
        let display = self
            .block_entity(pos)
            .and_then(|be| be.nbt.get("CustomName").cloned())
            .map(|tag| crate::stack_nbt::tag_to_json(&tag))
            .unwrap_or_else(|| serde_json::json!({"translate": container_name_key(block)}));
        self.send_title(
            uuid,
            "actionbar",
            serde_json::json!({
                "translate": "container.isLocked",
                "with": [display],
            }),
        );
        self.block_sound(None, "minecraft:block.chest.locked", pos, 1.0, 1.0);
    }

    /// `RandomizableContainerBlockEntity.unpackLootTable`: первое открытие
    /// контейнера с `LootTable` в NBT генерирует добычу и закрывает триггер.
    pub(super) fn unpack_container_loot(&self, uuid: Uuid, pos: [i32; 3]) {
        let Some(be) = self.block_entity(pos) else {
            return;
        };
        let Some(table) = be.nbt.get("LootTable").and_then(Tag::as_str) else {
            return;
        };
        let table = table.to_owned();
        if self.survival.loot.table(&table).is_none() {
            return;
        }
        let seed = be
            .nbt
            .get("LootTableSeed")
            .and_then(Tag::as_i64)
            .unwrap_or(0);
        let mut slots = self.container_slots(pos).unwrap_or_default();
        let loot = self.table_loot(&table, Some(pos), Some(&be.nbt), seed);
        self.fill_container_loot(
            &mut slots,
            &table,
            loot,
            &format!("B {} {} {}", pos[0], pos[1], pos[2]),
            uuid,
            seed,
        );
        if let Some(mut be) = self.block_entity(pos) {
            be.nbt.remove("LootTable");
            be.nbt.remove("LootTableSeed");
            self.set_block_entity(pos, Some(be));
        }
        self.save_container(pos, &slots);
        self.advancement_container_loot(uuid, &table);
    }

    /// `MinecartChest.unpackLootTable`: первое открытие вагонетки с
    /// `LootTable` в NBT генерирует добычу и снимает таблицу.
    pub(super) fn unpack_minecart_loot(&self, uuid: Uuid, cart: i32) {
        let Some((table, seed)) = self.minecart_loot(cart) else {
            return;
        };
        if self.survival.loot.table(&table).is_none() {
            self.clear_minecart_loot(cart);
            return;
        }
        let ctx = crate::loot::Ctx {
            prop: &|_| None,
            table: &table,
            block: "",
            tool: None,
            level: &|_| 0,
            entity: None,
            killed_by_player: false,
            smelt: &|_| None,
            tagged: &|_| false,
            location: &|_| false,
        };
        let drops = if seed != 0 {
            use rand::SeedableRng;
            let mut rng = rand::rngs::StdRng::seed_from_u64(seed as u64);
            self.roll_with_modifiers(&ctx, None, None, &mut rng)
        } else {
            self.roll_with_modifiers(&ctx, None, None, &mut rand::thread_rng())
        };
        let mut slots = self.minecart_slots(cart).unwrap_or_default();
        let mut loot = Vec::new();
        for drop in drops {
            for stack in self.drop_stacks(&drop, None) {
                loot.push(stack);
            }
        }
        self.fill_container_loot(
            &mut slots,
            &table,
            loot,
            &self.object_token(cart, "minecraft:chest_minecart"),
            uuid,
            seed,
        );
        self.clear_minecart_loot(cart);
        self.set_minecart_slots(cart, &slots);
        self.advancement_container_loot(uuid, &table);
    }

    /// Слоты контейнера в позиции (`/loot insert|replace`): сундук, бочка, воронка.
    pub(crate) fn container_slots(&self, pos: [i32; 3]) -> Option<Vec<Slot>> {
        let name = self.block(pos).map(|s| self.state_name(s))?;
        // Эндер-сундук хранит предметы в игроке, а не в блоке.
        if name == "minecraft:ender_chest" {
            return None;
        }
        // Печь хранит слоты в своей записи, а не в `Items`.
        if furnace_kind(name).is_some() {
            return self.with_furnace(pos, |e| e.f.slots.to_vec());
        }
        if !name.ends_with("chest")
            && !name.ends_with("barrel")
            && !name.ends_with("hopper")
            && !name.ends_with("dispenser")
            && !name.ends_with("dropper")
            && !name.ends_with("brewing_stand")
            && !name.ends_with("shulker_box")
            && !name.ends_with("_shelf")
            && !matches!(
                name,
                "minecraft:crafter" | "minecraft:decorated_pot" | "minecraft:chiseled_bookshelf"
            )
        {
            return None;
        }
        Some(self.container_items(pos))
    }

    /// Записывает слоты контейнера и рассылает `block_entity_data`.
    ///
    /// `None` — в позиции не контейнер. Возвращает `false`, если чанк не
    /// материализован, а запись некуда положить.
    pub(crate) fn set_container_slots(&self, pos: [i32; 3], slots: &[Slot]) -> Option<bool> {
        // Печь: слоты лежат в её записи, а сохранение — из неё же.
        if furnace_kind(self.state_name(self.block(pos)?)).is_some() {
            let at = |i: usize| slots.get(i).copied().flatten();
            // Новое сырьё начинает готовку заново (`setItem`).
            self.set_furnace_slots(pos, [at(0), at(1), at(2)], Uuid::nil());
            self.bump_container(&[pos]);
            return Some(true);
        }
        // У вазы и книжной полки свой вид записи и свои состояния блока.
        let name = self.state_name(self.block(pos)?);
        if matches!(
            name,
            "minecraft:decorated_pot" | "minecraft:chiseled_bookshelf"
        ) {
            self.save_container(pos, slots);
            return Some(true);
        }
        // Свежий сундук ещё не имеет блок-сущности: её создаёт первая запись.
        let (id, mut nbt) = match self.block_entity(pos) {
            Some(old) => (old.id, old.nbt),
            None => {
                let name = self.block(pos).map(|s| self.state_name(s))?;
                (container_entity(name)?.to_owned(), Compound::new())
            }
        };
        nbt.insert("Items".into(), Tag::List(self.items_nbt(slots)));
        self.set_block_entity(
            pos,
            Some(chunkwake_world::BlockEntity {
                id: id.clone(),
                nbt: nbt.clone(),
            }),
        );
        // `BlockEntity.setChanged`: компараторы и открытые окна.
        self.contents_changed(pos);
        self.bump_container(&self.container_positions(pos));
        self.show_block_entity(pos, &BlockEntity { id, nbt });
        Some(true)
    }

    /// `getUpdatePacket`: клиентам — то, что ваниль кладёт в `getUpdateTag`.
    pub(super) fn show_block_entity(&self, pos: [i32; 3], be: &BlockEntity) {
        if let Some(types) = chunkwake_world::BLOCK_ENTITY_TYPES.get()
            && let Some(&kind) = types.get(&be.id)
            && let Some(tag) = chunkwake_world::update_tag(be)
        {
            let bytes = chunkwake_world::nbt::write_network(&tag);
            self.hub.send(
                None,
                play::block_entity_data(self.ids.block_entity_data, pos, kind, &bytes),
            );
        }
    }

    /// Добавляет предмет в контейнер: свободный слот или докладывает к стопке.
    ///
    /// Возвращает `true`, если предмет целиком поместился.
    pub(crate) fn container_add(&self, pos: [i32; 3], stack: Stack) -> bool {
        let Some(mut slots) = self.container_slots(pos) else {
            return false;
        };
        if self
            .block(pos)
            .is_some_and(|s| self.state_name(s).ends_with("shulker_box"))
            && self.item_name(stack.item).ends_with("shulker_box")
        {
            return false;
        }
        let limit = self.max_stack(stack.item).max(1);
        // Сначала к существующим стопкам, потом в пустые слоты: как `Container.addItem`.
        let mut left = stack.count;
        for slot in slots.iter_mut().flatten() {
            if left == 0 {
                break;
            }
            if slot.item == stack.item && slot.damage == stack.damage && slot.extra == stack.extra {
                let room = limit - slot.count;
                let take = room.min(left);
                slot.count += take;
                left -= take;
            }
        }
        for slot in slots.iter_mut() {
            if left == 0 {
                break;
            }
            if slot.is_none() {
                let take = limit.min(left);
                *slot = Some(Stack {
                    count: take,
                    ..stack
                });
                left -= take;
            }
        }
        if left == stack.count {
            return false;
        }
        self.set_container_slots(pos, &slots);
        left == 0
    }

    pub(super) fn block_entity(&self, pos: [i32; 3]) -> Option<BlockEntity> {
        let key = (pos[0] >> 4, pos[2] >> 4);
        let world = self.dim_state().edited.read().unwrap();
        // Диск не читается: это вызывается и из тика.
        match world.get(&key) {
            Some(e) => e.0.block_entities.get(&pos).cloned(),
            None if !self.has_terrain() => self.template().block_entities.get(&pos).cloned(),
            None => None,
        }
    }

    /// Ставит или убирает блок-сущность; чанк сохранится и перекодируется.
    pub(super) fn set_block_entity(&self, pos: [i32; 3], be: Option<BlockEntity>) {
        let trial = be.as_ref().is_some_and(|be| trial_blocks::ticks(&be.id));
        let hive = be
            .as_ref()
            .is_some_and(|be| mobs::hives::is_hive_entity(&be.id));
        self.put_block_entity(pos, be);
        if hive {
            self.adopt_hive(pos);
        }
        if trial {
            self.trial_block_changed(pos);
        }
    }

    /// [`Self::set_block_entity`] без перечитывания автоматами: пишут они сами.
    pub(super) fn put_block_entity(&self, pos: [i32; 3], be: Option<BlockEntity>) {
        let key = (pos[0] >> 4, pos[2] >> 4);
        if self.has_terrain() && !self.dim_state().edited.read().unwrap().contains_key(&key) {
            return;
        }
        self.materialize_void(key.0, key.1);
        let template = self.template();
        let mut world = self.dim_state().edited.write().unwrap();
        // Чанк могли выгрузить после проверки: шаблон на его место не ставим.
        if self.has_terrain() && !world.contains_key(&key) {
            return;
        }
        let (column, rev) = world.entry(key).or_insert_with(|| (template.clone(), 0));
        match be {
            Some(be) => {
                column.block_entities.insert(pos, be);
            }
            None => {
                if column.block_entities.remove(&pos).is_none() {
                    return;
                }
            }
        }
        *rev += 1;
        self.dim_state().dirty.lock().unwrap().insert(key);
        self.dim_state().chunk_frames.lock().unwrap().remove(&key);
    }

    /// Слоты игрока, чей инвентарь показывает окно; `None` — окно обычное.
    pub(super) fn linked_player_items(&self, pos: [i32; 3]) -> Option<Vec<Slot>> {
        let id = plugin_of(pos)?;
        self.plugin_invs.lock().unwrap().get(&id)?.player?;
        Some(self.container_items(pos))
    }

    /// 27 слотов сундука из `Items` его блок-сущности.
    pub(super) fn container_items(&self, pos: [i32; 3]) -> Vec<Slot> {
        if let Some(id) = cart_of(pos) {
            return self.minecart_slots(id).unwrap_or_default();
        }
        if let Some(id) = boat_of(pos) {
            return self.boat_slots(id).unwrap_or_default();
        }
        if let Some(id) = plugin_of(pos) {
            let (slots, player) = match self.plugin_invs.lock().unwrap().get(&id) {
                Some(p) if p.player.is_none() => return p.slots.clone(),
                Some(p) => (p.slots.len(), p.player),
                None => return Vec::new(),
            };
            let live = self.live.lock().unwrap();
            let of = player.and_then(|u| live.get(&u));
            return (0..slots)
                .map(|i| of.and_then(|l| l.slots[player_window_slot(i)?]))
                .collect();
        }
        if self
            .block(pos)
            .is_some_and(|s| self.state_name(s) == "minecraft:decorated_pot")
        {
            // `DecoratedPotBlockEntity.TAG_ITEM = "item"`: один слот, а не
            // список `Items` с `Slot`.
            let item = self.block_entity(pos).and_then(|be| {
                be.nbt
                    .get("item")
                    .and_then(Tag::as_compound)
                    .and_then(|c| crate::stack_nbt::from_nbt(c, |n| self.item_id(n)))
            });
            return vec![item];
        }
        let size = self
            .block(pos)
            .map_or(27, |s| container_size(self.state_name(s)));
        let mut slots = vec![None; size];
        let Some(be) = self.block_entity(pos) else {
            return slots;
        };
        for t in be.nbt.get("Items").and_then(Tag::as_list).unwrap_or(&[]) {
            let Some(c) = t.as_compound() else { continue };
            let slot = c.get("Slot").and_then(Tag::as_i64).unwrap_or(-1);
            if let Some(dst) = slots.get_mut(slot.max(0) as usize).filter(|_| slot >= 0) {
                *dst = crate::stack_nbt::from_nbt(c, |n| self.item_id(n));
            }
        }
        slots
    }

    /// Сохраняет слоты сундука в его блок-сущность (`Items` как в ванилле).
    pub(super) fn save_container(&self, pos: [i32; 3], slots: &[Slot]) {
        let bookshelf = self
            .block(pos)
            .is_some_and(|s| self.state_name(s) == "minecraft:chiseled_bookshelf");
        let old_books = if bookshelf {
            self.container_items(pos)
        } else {
            Vec::new()
        };
        if let Some(id) = cart_of(pos) {
            self.set_minecart_slots(id, slots);
            return;
        }
        if let Some(id) = boat_of(pos) {
            self.set_boat_slots(id, slots);
            return;
        }
        if let Some(id) = plugin_of(pos) {
            let player = match self.plugin_invs.lock().unwrap().get_mut(&id) {
                Some(p) if p.player.is_none() => {
                    p.slots = slots.to_vec();
                    return;
                }
                Some(p) => p.player,
                None => return,
            };
            let old = self.container_items(pos);
            if let Some(uuid) = player {
                for (i, (new, old)) in slots.iter().zip(&old).enumerate() {
                    if new != old
                        && let Some(slot) = player_window_slot(i)
                    {
                        self.push_control(uuid, Control::Slot(slot, *new));
                    }
                }
            }
            return;
        }
        if self
            .block(pos)
            .is_some_and(|s| self.state_name(s) == "minecraft:decorated_pot")
        {
            // `DecoratedPotBlockEntity`: `item` (одиночный `ItemStack`), прочие
            // ключи (`sherds`) сохраняются.
            let mut nbt = self.block_entity(pos).map(|b| b.nbt).unwrap_or_default();
            match slots.first().copied().flatten() {
                Some(stack) => {
                    if let Some(tag) = crate::stack_nbt::to_nbt(stack, self.item_name(stack.item)) {
                        nbt.insert("item".into(), Tag::Compound(tag));
                    }
                }
                None => {
                    nbt.remove("item");
                }
            }
            self.set_block_entity(
                pos,
                Some(BlockEntity {
                    id: "minecraft:decorated_pot".into(),
                    nbt,
                }),
            );
            self.contents_changed(pos);
            return;
        }
        let id = self
            .block(pos)
            .and_then(|s| container_entity(self.state_name(s)))
            .unwrap_or("minecraft:chest");
        let items = self.items_nbt(slots);
        let mut nbt = self.block_entity(pos).map(|b| b.nbt).unwrap_or_default();
        nbt.insert("Items".into(), Tag::List(items));
        let be = BlockEntity { id: id.into(), nbt };
        // `ShelfBlockEntity.setChanged`: предметы на полке видны всем.
        if id == "minecraft:shelf" {
            self.show_block_entity(pos, &be);
        }
        self.set_block_entity(pos, Some(be));
        if id == "minecraft:brewing_stand" {
            self.update_brewing_bottles(pos, slots);
        }
        // Компараторы рядом читают заполненность.
        self.contents_changed(pos);
        if bookshelf {
            let changed =
                (0..slots.len()).find(|&i| old_books.get(i).copied().flatten() != slots[i]);
            let last = changed.map(|i| i as i64).unwrap_or_else(|| {
                self.block_entity(pos)
                    .and_then(|be| be.nbt.get("last_interacted_slot").and_then(Tag::as_i64))
                    .unwrap_or(-1)
            });
            self.refresh_chiseled_bookshelf(pos, last);
        }
    }

    /// `ChiseledBookShelfBlockEntity.updateState`: `last_interacted_slot` и
    /// `slot_0..5_occupied` по содержимому.
    pub(super) fn refresh_chiseled_bookshelf(&self, pos: [i32; 3], last: i64) {
        if let Some(mut be) = self.block_entity(pos) {
            be.id = "minecraft:chiseled_bookshelf".into();
            be.nbt.insert(
                "last_interacted_slot".into(),
                Tag::Int(last.clamp(-1, 5) as i32),
            );
            self.set_block_entity(pos, Some(be));
        }
        let slots = self.container_items(pos);
        let Some(state) = self.block(pos) else {
            return;
        };
        let mut next = state;
        for i in 0..6 {
            let value = if slots.get(i).is_some_and(|s| s.is_some()) {
                "true"
            } else {
                "false"
            };
            if let Some(updated) =
                self.survival
                    .placement
                    .with_prop(next, &format!("slot_{i}_occupied"), value)
            {
                next = updated;
            }
        }
        if next != state {
            self.set_block(pos, next);
        }
    }

    /// Позиции одного инвентаря: двойной сундук — обе половины, левая первой.
    pub(super) fn container_positions(&self, pos: [i32; 3]) -> Vec<[i32; 3]> {
        match self.chest_partner(pos) {
            Some((partner, clicked_right)) => {
                if clicked_right {
                    vec![pos, partner]
                } else {
                    vec![partner, pos]
                }
            }
            None => vec![pos],
        }
    }

    /// Живое содержимое контейнера для `Container.getInventory()`.
    pub(super) fn container_slots_for_block(&self, pos: [i32; 3]) -> Vec<Slot> {
        let name = self
            .block(pos)
            .map_or("minecraft:air", |state| self.state_name(state));
        if furnace_kind(name).is_some() {
            return self
                .with_furnace(pos, |entry| entry.f.slots.to_vec())
                .unwrap_or_else(|| vec![None; 3]);
        }
        if name == "minecraft:brewing_stand" {
            return self
                .brewing_stand(pos)
                .map_or_else(|| vec![None; 5], |stand| stand.slots.to_vec());
        }
        self.container_positions(pos)
            .iter()
            .flat_map(|&part| self.container_items(part))
            .collect()
    }

    /// Записать содержимое из `Container.getInventory()` в block entity/кэш.
    pub(super) fn set_container_slots_for_block(&self, pos: [i32; 3], slots: &[Slot]) -> bool {
        let name = self
            .block(pos)
            .map_or("minecraft:air", |state| self.state_name(state));
        if furnace_kind(name).is_some() {
            if slots.len() < 3 {
                return false;
            }
            self.set_furnace_slots(pos, [slots[0], slots[1], slots[2]], Uuid::nil());
            self.bump_container(&self.container_positions(pos));
            return true;
        }
        if name == "minecraft:brewing_stand" {
            if slots.len() < 5 {
                return false;
            }
            self.save_brewing_slots(
                pos,
                [slots[0], slots[1], slots[2], slots[3], slots[4]],
                Uuid::nil(),
            );
            self.bump_container(&self.container_positions(pos));
            return true;
        }
        let positions = self.container_positions(pos);
        let Some(per) = slots
            .len()
            .checked_div(positions.len())
            .filter(|&size| size > 0)
        else {
            return false;
        };
        for (i, &part) in positions.iter().enumerate() {
            self.save_container(part, &slots[i * per..(i + 1) * per]);
        }
        self.bump_container(&positions);
        true
    }

    /// Состояние печи/варилки/крафтера для `Container.getState()`.
    pub(super) fn container_state(&self, pos: [i32; 3]) -> String {
        let Some(name) = self.block(pos).map(|s| self.state_name(s).to_owned()) else {
            return String::new();
        };
        if furnace_kind(&name).is_some() {
            let Some((burn, cook, total, speed, used)) = self.with_furnace(pos, |e| {
                (
                    e.f.lit_remaining,
                    e.f.cook,
                    e.f.cook_total,
                    e.f.speed,
                    e.f.used.iter().map(|(&i, &n)| (i, n)).collect::<Vec<_>>(),
                )
            }) else {
                return String::new();
            };
            let mut out =
                format!("furnace\nburn {burn}\ncook {cook}\ncook_total {total}\nspeed {speed}");
            for (index, count) in used {
                if let Some(line) = self.cook_line(index, count) {
                    out.push('\n');
                    out.push_str(&line);
                }
            }
            return out;
        }
        if name == "minecraft:brewing_stand" {
            let stand = self.brewing_stand(pos).unwrap_or_default();
            return format!(
                "brewing\nbrew_time {}\nbrew_total {}\nfuel {}",
                stand.time, stand.total_time, stand.fuel
            );
        }
        if name == "minecraft:crafter" {
            let running = self.sim().crafters.lock().unwrap().get(&pos).copied();
            let ticks = running.unwrap_or_else(|| {
                self.block_entity(pos)
                    .and_then(|be| be.nbt.get("crafting_ticks_remaining").and_then(Tag::as_i64))
                    .unwrap_or(0) as i32
            });
            return format!(
                "crafter\ncrafting_ticks {ticks}\ntriggered {}\ndisabled {}",
                self.crafter_data(pos)[9],
                self.crafter_disabled(pos)
            );
        }
        if name == "minecraft:chiseled_bookshelf" {
            let last = self
                .block_entity(pos)
                .and_then(|be| be.nbt.get("last_interacted_slot").and_then(Tag::as_i64))
                .unwrap_or(-1);
            return format!("shelf\nlast_slot {last}");
        }
        if name == "minecraft:ender_chest" {
            let viewers = self
                .sim()
                .open_blocks
                .lock()
                .unwrap()
                .get(&pos)
                .map_or(0, Vec::len);
            let manual = self.sim().ender_open.lock().unwrap().contains(&pos);
            let blocked = self
                .block([pos[0], pos[1] + 1, pos[2]])
                .is_some_and(|state| {
                    chunkwake_world::state_flags(state) & chunkwake_world::flags::SOLID != 0
                });
            return format!(
                "ender\nopen {}\nblocked {}",
                u8::from(viewers > 0 || manual),
                u8::from(blocked)
            );
        }
        String::new()
    }

    /// Установка состояния печи/варилки/крафтера из Bukkit API.
    pub(super) fn set_container_state(&self, pos: [i32; 3], key: &str, value: &str) -> bool {
        let Some(name) = self.block(pos).map(|s| self.state_name(s).to_owned()) else {
            return false;
        };
        if furnace_kind(&name).is_some() {
            let number = value.trim().parse::<i32>().ok();
            let float = value.trim().parse::<f32>().ok();
            let recipe = if key == "recipe" {
                value.split_once(' ').and_then(|(id, count)| {
                    let index = self.cook_index(id)?;
                    Some((index, count.trim().parse::<u32>().ok()?))
                })
            } else {
                None
            };
            let Some(fur) = self.with_furnace(pos, |e| {
                match key {
                    "burn" => {
                        if let Some(v) = number {
                            e.f.lit_remaining = v.clamp(0, i16::MAX as i32);
                        }
                    }
                    "cook" => {
                        if let Some(v) = number {
                            e.f.cook = v.clamp(0, e.f.cook_total.max(0));
                        }
                    }
                    "cook_total" => {
                        if let Some(v) = number {
                            e.f.cook_total = v.max(0);
                        }
                    }
                    "speed" => {
                        if let Some(v) = float {
                            e.f.speed = v.max(0.0);
                        }
                    }
                    "recipe" => {
                        let (index, count) = recipe?;
                        if count == 0 {
                            e.f.used.remove(&index);
                        } else {
                            e.f.used.insert(index, count);
                        }
                    }
                    "recipes_clear" => e.f.used.clear(),
                    _ => return None,
                }
                Some(e.f.clone())
            }) else {
                return false;
            };
            let Some(fur) = fur else {
                return false;
            };
            self.save_furnace(pos, &fur);
            for tx in self.controls.lock().unwrap().values() {
                let _ = tx.send(Control::Furnace(pos, fur.data(), false));
            }
            return true;
        }
        if name == "minecraft:brewing_stand" {
            let Some(mut stand) = self.brewing_stand(pos) else {
                return false;
            };
            match key {
                "brew_time" => {
                    if let Ok(v) = value.trim().parse::<i32>() {
                        stand.time = v.max(0);
                    }
                }
                "brew_total" => {
                    if let Ok(v) = value.trim().parse::<i32>() {
                        stand.total_time = v.max(1);
                    }
                }
                "fuel" => {
                    if let Ok(v) = value.trim().parse::<i32>() {
                        stand.fuel = v.max(0);
                    }
                }
                _ => return false,
            }
            self.save_brewing(pos, &stand);
            for tx in self.controls.lock().unwrap().values() {
                let _ = tx.send(Control::Brewing(pos, stand.data(), false));
            }
            return true;
        }
        if name == "minecraft:crafter" {
            return match key {
                "crafting_ticks" => value
                    .trim()
                    .parse::<i32>()
                    .is_ok_and(|ticks| self.crafter_set_crafting_ticks(pos, ticks)),
                "triggered" => value.trim().parse::<i32>().is_ok_and(|on| {
                    self.crafter_set_triggered(pos, on != 0);
                    true
                }),
                "slot" => {
                    let mut parts = value.split_whitespace();
                    let slot = parts.next().and_then(|v| v.parse::<i32>().ok());
                    let disabled = parts.next().and_then(|v| v.parse::<i32>().ok());
                    if let (Some(slot), Some(disabled)) = (slot, disabled) {
                        self.crafter_set_slot_state(pos, slot, disabled == 0);
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            };
        }
        if name == "minecraft:chiseled_bookshelf" && key == "last_slot" {
            if let Ok(last) = value.trim().parse::<i64>() {
                self.refresh_chiseled_bookshelf(pos, last);
                return true;
            }
            return false;
        }
        if name == "minecraft:ender_chest" && key == "open" {
            let on = value.trim().parse::<i32>().is_ok_and(|v| v != 0);
            let mut open = self.sim().ender_open.lock().unwrap();
            let changed = if on {
                open.insert(pos)
            } else {
                open.remove(&pos)
            };
            drop(open);
            if changed {
                self.update_ender_lid(pos);
            }
            return true;
        }
        false
    }

    /// `container ...` - block state inventory (`Chest/Barrel/Furnace.getInventory`).
    pub(super) fn container_request(&self, line: &str) -> String {
        let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
        fn split_pos(text: &str) -> Option<([i32; 3], &str)> {
            let mut it = text.splitn(4, ' ');
            let x = it.next()?.trim().parse::<i32>().ok()?;
            let y = it.next()?.trim().parse::<i32>().ok()?;
            let z = it.next()?.trim().parse::<i32>().ok()?;
            Some(([x, y, z], it.next().unwrap_or("")))
        }
        match cmd {
            "slots" => {
                let mut it = rest.split_whitespace();
                let parse = |value: Option<&str>| value.and_then(|v| v.parse::<i32>().ok());
                let (Some(x), Some(y), Some(z)) =
                    (parse(it.next()), parse(it.next()), parse(it.next()))
                else {
                    return String::new();
                };
                let slots = self.container_slots_for_block([x, y, z]);
                let mut out = slots.len().to_string();
                for slot in slots {
                    out.push('\n');
                    out.push_str(&self.slot_line(slot));
                }
                out
            }
            "viewers" => {
                let Some((pos, _)) = split_pos(rest) else {
                    return String::new();
                };
                self.sim()
                    .open_blocks
                    .lock()
                    .unwrap()
                    .get(&pos)
                    .map(|viewers| {
                        viewers
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            }
            "state" => {
                let Some((pos, _)) = split_pos(rest) else {
                    return String::new();
                };
                self.container_state(pos)
            }
            "setstate" => {
                let Some((pos, tail)) = split_pos(rest) else {
                    return String::new();
                };
                let Some((key, value)) = tail.trim().split_once(' ') else {
                    return "0".into();
                };
                u8::from(self.set_container_state(pos, key, value)).to_string()
            }
            "shelfslot" => {
                let Some((_pos, tail)) = split_pos(rest) else {
                    return "-1".into();
                };
                let mut parts = tail.split_whitespace();
                let face = parts.next().unwrap_or("");
                let facing = parts.next().unwrap_or("");
                let cursor = [0, 1, 2].map(|_| {
                    parts
                        .next()
                        .and_then(|v| v.parse::<f32>().ok())
                        .unwrap_or(0.0)
                });
                chiseled_shelf_slot(face, facing, cursor)
                    .map_or_else(|| "-1".into(), |slot| slot.to_string())
            }
            "get" => {
                let Some((pos, tail)) = split_pos(rest) else {
                    return String::new();
                };
                let Some(index) = tail.trim().parse::<usize>().ok() else {
                    return String::new();
                };
                self.container_slots_for_block(pos)
                    .get(index)
                    .map_or_else(|| "-".to_owned(), |slot| self.slot_line(*slot))
            }
            "set" => {
                let Some((pos, tail)) = split_pos(rest) else {
                    return String::new();
                };
                let Some((index, data)) = tail.split_once(' ') else {
                    return String::new();
                };
                let Ok(index) = index.trim().parse::<usize>() else {
                    return String::new();
                };
                let mut slots = self.container_slots_for_block(pos);
                if index >= slots.len() {
                    return "0".into();
                }
                let slot = match data.trim() {
                    "-" => None,
                    data => match crate::stack_nbt::from_line(data, |name| self.item_id(name)) {
                        Some(stack) => Some(stack),
                        None => return "0".into(),
                    },
                };
                slots[index] = slot;
                if self.set_container_slots_for_block(pos, &slots) {
                    "1".into()
                } else {
                    "0".into()
                }
            }
            "setall" => {
                let Some((head, body)) = rest.split_once('\n') else {
                    return String::new();
                };
                let Some((pos, _)) = split_pos(head) else {
                    return String::new();
                };
                let mut slots = Vec::new();
                for data in body.lines() {
                    let slot = match data.trim() {
                        "-" => None,
                        data => {
                            match crate::stack_nbt::from_line(data, |name| self.item_id(name)) {
                                Some(stack) => Some(stack),
                                None => return "0".into(),
                            }
                        }
                    };
                    slots.push(slot);
                }
                if slots.len() != self.container_slots_for_block(pos).len() {
                    return "0".into();
                }
                if self.set_container_slots_for_block(pos, &slots) {
                    "1".into()
                } else {
                    "0".into()
                }
            }
            _ => String::new(),
        }
    }

    /// `Items` контейнера: непустые слоты с номерами.
    /// `DecoratedPotBlockEntity.wobble`: ваза качнулась; от вложенного ещё и пыль.
    pub(super) fn pot_wobble(&self, pos: [i32; 3], accepted: bool) {
        if let Some(&block) = self.survival.block_types.get("minecraft:decorated_pot") {
            let style = u8::from(!accepted);
            self.hub.send(
                None,
                play::block_event(self.ids.block_event, pos, 1, style, block),
            );
        }
        if accepted && let Some(dust) = self.particle_id("minecraft:dust_plume") {
            let at = [
                f64::from(pos[0]) + 0.5,
                f64::from(pos[1]) + 1.2,
                f64::from(pos[2]) + 0.5,
            ];
            self.hub.send(
                None,
                play::level_particles(self.ids.level_particles, dust, false, at, [0.0; 3], 0.0, 7),
            );
        }
    }

    pub(super) fn items_nbt(&self, slots: &[Slot]) -> Vec<Tag> {
        slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let s = (*s)?;
                let mut c = crate::stack_nbt::named_nbt(s, self.item_name(s.item), &|id| {
                    let n = self.item_name(id);
                    (n != "minecraft:air").then(|| n.to_owned())
                })?;
                c.insert("Slot".into(), Tag::Byte(i as i8));
                Some(Tag::Compound(c))
            })
            .collect()
    }
}
