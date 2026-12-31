//! Доступ обработчиков команд к миру.
//!
//! Команды не лезут в приватные поля сами: изменяющее действие почти всегда
//! принадлежит сессии игрока (инвентарь, режим игры, эффекты), поэтому здесь
//! собраны тонкие обёртки над уже существующими механизмами — [`Control`],
//! `set_block`, `spawn_mob`. Так команда из консоли и команда из чата ведут
//! себя одинаково: обе идут через тот же канал.

use super::selector::Target;
use crate::live::Control;
use crate::play::PlayPlan;
use chunkwake_units::own_unit;
use chunkwake_world::BlockEntity;
use chunkwake_world::nbt::{Compound, Tag};
use serde_json::json;
use std::collections::HashSet;

fn is_air_name(name: &str) -> bool {
    matches!(
        name,
        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
    )
}

fn boxes_overlap(a0: [i32; 3], a1: [i32; 3], b0: [i32; 3], b1: [i32; 3]) -> bool {
    a0[0] <= b1[0]
        && a1[0] >= b0[0]
        && a0[1] <= b1[1]
        && a1[1] >= b0[1]
        && a0[2] <= b1[2]
        && a1[2] >= b0[2]
}

/// `String.hashCode`: `31 * h + char` в `i32`.
fn java_string_hash(text: &str) -> i32 {
    let mut hash = 0i32;
    for byte in text.bytes() {
        hash = hash.wrapping_mul(31).wrapping_add(i32::from(byte));
    }
    hash
}

/// `ResourceLocation.hashCode`: `31 * namespace + path`.
fn identifier_hash(name: &str) -> i32 {
    let (namespace, path) = name.split_once(':').unwrap_or(("minecraft", name));
    java_string_hash(namespace)
        .wrapping_mul(31)
        .wrapping_add(java_string_hash(path))
}

/// Соль `RandomSequence`: семя сброса, по желанию сид мира и `hashCode` id.
fn sequence_salt(world: i64, name: &str, salt: i64, include_world: bool, include_id: bool) -> i64 {
    let mut mixed = salt;
    if include_world {
        mixed ^= world;
    }
    if include_id {
        mixed ^= i64::from(identifier_hash(name));
    }
    mixed
}
use std::sync::atomic::Ordering;
use uuid::Uuid;

#[own_unit]
impl PlayPlan {
    /// Координаты для телепорта командой (/tp).
    pub(crate) fn teleport_to(&self, uuid: Uuid, pos: [f64; 3], yaw: f32, pitch: f32) -> bool {
        self.command_teleport(uuid, pos, yaw, pitch)
    }

    /// `/locate biome`: ближайшая точка или `None` (плоский мир, нет такого биома).
    pub(crate) fn locate_biome(&self, name: &str, origin: [i32; 3]) -> Option<[i32; 3]> {
        self.locate_biome_fn()
            .and_then(|f| f(name, origin, &HashSet::new()))
    }

    /// То же для `#тега`: ближайший из его биомов и имя найденного.
    pub(crate) fn locate_biome_tag(
        &self,
        tag: &str,
        origin: [i32; 3],
    ) -> Option<(String, [i32; 3])> {
        let mut names: Vec<&str> = self
            .survival
            .biome_tags
            .get(tag.trim_start_matches('#'))?
            .iter()
            .map(|n| &**n)
            .collect();
        names.sort_unstable();
        let found = self.locate_biome(&names.join(","), origin)?;
        let name = names
            .iter()
            .find(|n| self.locate_biome(&format!("={n}"), found) == Some(found))?;
        Some(((*name).to_owned(), found))
    }

    /// `/locate structure`: ближайший старт или `None` (плоский мир, такой структуры нет).
    pub(crate) fn locate_structure(&self, name: &str, origin: [i32; 3]) -> Option<[i32; 3]> {
        self.locate_structure_excluding(name, origin, &HashSet::new())
    }

    /// `/locate structure`, пропуская уже отмеченные позиции (`skip_existing`).
    pub(crate) fn locate_structure_excluding(
        &self,
        name: &str,
        origin: [i32; 3],
        excluded: &HashSet<[i32; 3]>,
    ) -> Option<[i32; 3]> {
        let locate = self.locate_structure_fn()?;
        if !self.wants(crate::live::Event::StructuresLocate) {
            return locate(name, origin, excluded);
        }
        // `StructuresLocateEvent`: отмена, свой результат или другой список.
        let reply = self.sync_event(crate::live::Event::StructuresLocate, || {
            format!("{} {} {} {name}", origin[0], origin[1], origin[2])
        });
        match locate_reply(reply.as_deref().unwrap_or("")) {
            LocateReply::Keep => locate(name, origin, excluded),
            LocateReply::Cancel => None,
            LocateReply::Found(pos) => Some(pos),
            LocateReply::Search(names) => names
                .split(',')
                .filter_map(|n| locate(n, origin, excluded))
                .min_by_key(|p| {
                    let d = |i: usize| i64::from(p[i]) - i64::from(origin[i]);
                    d(0) * d(0) + d(2) * d(2)
                }),
        }
    }

    /// `StructureManager.getStructureAt` из генератора мира.
    pub(crate) fn structures_at_fn(&self) -> Option<crate::play::StructuresAtFn> {
        self.dim_state().structures_at_fn()
    }

    /// `getAllStructuresAt` по рамке всего старта (для `bounding_box: full`).
    pub(crate) fn structures_full_at_fn(&self) -> Option<crate::play::StructuresAtFn> {
        self.dim_state().structures_full_at_fn()
    }

    /// `StructureManager.getStructureAt` + `addReference`: старт структуры,
    /// в рамку куска которой попадает точка (`claimStructureAt` у карт).
    pub(crate) fn structure_start_at(&self, name: &str, pos: [i32; 3]) -> Option<[i32; 3]> {
        self.dim_state()
            .structure_start_at_fn()
            .and_then(|f| f(name, pos))
    }

    /// Все цели мира для селекторов: игроки, мобы, выпавшие предметы, стрелы.
    pub(crate) fn command_targets(&self) -> Vec<Target> {
        self.targets_with(false)
    }

    /// [`Self::command_targets`], а с `dead` — и лежащие тела: по UUID
    /// ваниль находит и их.
    fn targets_with(&self, dead: bool) -> Vec<Target> {
        // Точная ёмкость: иначе вектор растёт и копирует цели два-три раза.
        let players = self.hub.players.lock().unwrap().len();
        let mobs = self.sim().mobs.lock().unwrap().len();
        let dropped = self.sim().dropped.lock().unwrap().len();
        let mut out: Vec<Target> = Vec::with_capacity(players + mobs + dropped);
        out.extend(self.hub.players.lock().unwrap().values().map(|p| Target {
            uuid: p.entry.uuid,
            name: p.entry.name.clone(),
            entity_id: p.entity_id,
            pos: p.pos,
            yaw: p.yaw,
            pitch: p.pitch,
            game_mode: Some(0),
            tags: Vec::new(),
            label: None,
            away: None,
        }));
        // Режим игры берём из зеркала: в записи таб-листа его нет.
        {
            let live = self.live.lock().unwrap();
            for target in &mut out {
                if let Some(l) = live.get(&target.uuid) {
                    target.game_mode = Some(l.game_mode);
                }
            }
        }
        // Метки мобов хранятся вместе с ними и сохраняются в NBT.
        let mob_start = out.len();
        {
            let mobs = self.sim().mobs.lock().unwrap();
            for (entity_id, entry) in mobs.iter() {
                // `@e` берёт только живых (`Entity.isAlive`).
                if !dead && !entry.mob.alive() {
                    continue;
                }
                let mut target = entity_ref(*entity_id, entry.mob.pos, entry.mob.species.name());
                target.yaw = entry.mob.yaw;
                target.pitch = entry.mob.pitch;
                target.tags.clone_from(&entry.tags);
                out.push(target);
            }
        }
        let mob_end = out.len();
        {
            let dropped = self.sim().dropped.lock().unwrap();
            for (entity_id, item) in dropped.iter() {
                out.push(entity_ref(*entity_id, item.pos, "item"));
            }
        }
        // Снаряды и транспорт: тоже `@e` (`tp`, `data get`).
        {
            let arrows = self.sim().arrows.lock().unwrap();
            for (entity_id, arrow) in arrows.iter() {
                let (yaw, pitch) = arrow.facing();
                let mut target = entity_ref(*entity_id, arrow.pos, arrow.entity_name());
                target.yaw = yaw;
                target.pitch = pitch;
                out.push(target);
            }
        }
        {
            let fish = self.sim().fish.lock().unwrap();
            for (entity_id, b) in fish.iter() {
                out.push(entity_ref(*entity_id, b.pos, "minecraft:fishing_bobber"));
            }
        }
        {
            let villagers = self.sim().villagers.lock().unwrap();
            for (entity_id, v) in villagers.iter() {
                let mut target = entity_ref(*entity_id, v.pos, v.trader.entity_name());
                target.yaw = v.yaw;
                out.push(target);
            }
        }
        {
            let boats = self.sim().boats.lock().unwrap();
            for (entity_id, boat) in boats.iter() {
                let mut target = entity_ref(*entity_id, boat.pos, &boat.kind);
                target.yaw = boat.yaw;
                out.push(target);
            }
        }
        {
            let carts = self.sim().minecarts.lock().unwrap();
            for (entity_id, entry) in carts.iter() {
                let mut target = entity_ref(*entity_id, entry.cart.pos, entry.variant_name());
                target.yaw = entry.cart.yaw;
                out.push(target);
            }
        }
        {
            let tnt = self.sim().tnt.lock().unwrap();
            for (entity_id, primed) in tnt.iter() {
                out.push(entity_ref(*entity_id, primed.pos, "minecraft:tnt"));
            }
        }
        {
            let orbs = self.sim().orbs.lock().unwrap();
            for (entity_id, orb) in orbs.iter() {
                out.push(entity_ref(*entity_id, orb.pos, "minecraft:experience_orb"));
            }
        }
        {
            let clouds = self.sim().clouds.lock().unwrap();
            for (entity_id, cloud) in clouds.iter() {
                out.push(entity_ref(
                    *entity_id,
                    cloud.pos,
                    "minecraft:area_effect_cloud",
                ));
            }
        }
        {
            let eyes = self.sim().eyes.lock().unwrap();
            for (entity_id, eye) in eyes.iter() {
                out.push(entity_ref(*entity_id, eye.pos, "minecraft:eye_of_ender"));
            }
        }
        {
            // Молния живёт считаные тики, но `@e` и `/kill` её видят.
            let bolts = self.sim().lightning.lock().unwrap();
            for bolt in bolts.iter() {
                out.push(entity_ref(bolt.id, bolt.pos, "minecraft:lightning_bolt"));
            }
        }
        out.extend(self.fixture_targets());
        let tags = self.entity_tags.lock().unwrap();
        let (before, after) = out.split_at_mut(mob_end);
        for target in before[..mob_start].iter_mut().chain(after) {
            if let Some(held) = tags.get(&target.uuid) {
                target.tags.clone_from(held);
            }
        }
        out
    }

    /// Сущности остальных миров: `EntitySelector.findEntities` без условий на
    /// место обходит `getAllLevels`.
    pub(crate) fn targets_away(&self) -> Vec<Target> {
        let here = self.active_dim();
        let mut out = Vec::new();
        for &dim in self.dims.keys().filter(|&&d| d != here) {
            let _inside = crate::play::enter_dim(dim);
            out.extend(
                self.targets_with(false)
                    .into_iter()
                    .filter(|t| t.game_mode.is_none())
                    .map(|mut t| {
                        t.away = Some(dim);
                        t
                    }),
            );
        }
        out
    }

    /// Одна цель по UUID без сборки всего снимка мира.
    ///
    /// Полный снимок перебирает игроков, мобов и предметы: для `@s` и
    /// «цель по UUID» это лишняя работа на каждую команду.
    pub(crate) fn command_target(&self, uuid: Uuid) -> Option<Target> {
        let uuid = self.core_uuid(uuid);
        // `live` берётся раньше списка игроков, как в тике мобов.
        let mode = self.live.lock().unwrap().get(&uuid).map(|l| l.game_mode);
        if let Some(player) = self.hub.players.lock().unwrap().get(&uuid) {
            let game_mode = Some(mode.unwrap_or(0));
            let tags = self
                .entity_tags
                .lock()
                .unwrap()
                .get(&uuid)
                .cloned()
                .unwrap_or_default();
            return Some(Target {
                uuid,
                name: player.entry.name.clone(),
                entity_id: player.entity_id,
                pos: player.pos,
                yaw: player.yaw,
                pitch: player.pitch,
                game_mode,
                tags,
                label: None,
                away: None,
            });
        }
        let mob = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.iter()
                .find(|(id, entry)| entity_uuid(**id) == uuid || entry.mob.uuid == uuid.as_u128())
                .map(|(entity_id, entry)| {
                    (
                        *entity_id,
                        entry.mob.pos,
                        entry.mob.species.name(),
                        entry.mob.yaw,
                        entry.mob.pitch,
                        entry.tags.clone(),
                    )
                })
        };
        if let Some((entity_id, pos, name, yaw, pitch, tags)) = mob {
            let mut target = entity_ref(entity_id, pos, name);
            target.yaw = yaw;
            target.pitch = pitch;
            target.tags = tags;
            return Some(target);
        }
        let villager = {
            let villagers = self.sim().villagers.lock().unwrap();
            villagers.iter().find_map(|(&id, v)| {
                (v.uuid == uuid || entity_uuid(id) == uuid).then(|| {
                    let mut target = entity_ref(id, v.pos, v.trader.entity_name());
                    target.yaw = v.yaw;
                    target
                })
            })
        };
        let mut target = villager.or_else(|| self.command_target_vehicle(uuid))?;
        if let Some(tags) = self.entity_tags.lock().unwrap().get(&target.uuid) {
            target.tags.clone_from(tags);
        }
        Some(target)
    }

    /// Стойки, рамки, картины, дисплеи и падающие блоки.
    fn fixture_targets(&self) -> Vec<Target> {
        let sim = self.sim();
        let mut out = Vec::new();
        let mut add = |id: i32, pos: [f64; 3], yaw: f32, pitch: f32, name: &str| {
            let mut target = entity_ref(id, pos, name);
            (target.yaw, target.pitch) = (yaw, pitch);
            out.push(target);
        };
        for (&id, st) in sim.armor_stands.lock().unwrap().iter() {
            add(id, st.pos, st.yaw, 0.0, "minecraft:armor_stand");
        }
        for (&id, d) in sim.displays.lock().unwrap().iter() {
            add(id, d.pos, d.yaw, d.pitch, d.kind);
        }
        for (id, kind, pos, yaw, pitch) in self.plugin_props() {
            add(id, pos, yaw, pitch, kind);
        }
        for (id, pos) in self.plugin_knots() {
            add(id, pos, 0.0, 0.0, "minecraft:leash_knot");
        }
        for (&id, f) in sim.item_frames.lock().unwrap().iter() {
            let name = if f.glow {
                "minecraft:glow_item_frame"
            } else {
                "minecraft:item_frame"
            };
            let (yaw, pitch) = f.angles();
            add(id, f.center(), yaw, pitch, name);
        }
        for (&id, p) in sim.paintings.lock().unwrap().iter() {
            let (yaw, pitch) = p.angles();
            add(id, p.center(), yaw, pitch, "minecraft:painting");
        }
        for (&id, b) in sim.falling_blocks.lock().unwrap().iter() {
            add(id, b.pos, 0.0, 0.0, "minecraft:falling_block");
        }
        out
    }

    /// Виновник из селектора (`/damage … by`).
    pub(crate) fn blame_target(&self, target: &Target) -> crate::survival::Blame {
        let _there = self.enter(target);
        use crate::survival::{Blame, intern_name};
        if target.game_mode.is_some() {
            return Blame::by(target.uuid.as_u128());
        }
        match self.mob_uuid(target.entity_id) {
            Some(uuid) => Blame::by(uuid),
            None => Blame::NONE.via(target.entity_id, intern_name(&target.name)),
        }
    }

    /// NBT из `/summon`, который не разобрал сам вид: метки и хвост `/data`.
    pub(crate) fn keep_summoned_nbt(&self, target: &Target, nbt: &Compound) {
        if let Some(Tag::List(tags)) = nbt.get("Tags") {
            for tag in tags.iter().filter_map(Tag::as_str) {
                self.add_tag(target, tag);
            }
        }
        self.restore_extras(target.entity_id, nbt);
    }

    /// Лодка, вагонетка, снаряд и поплавок: селектор знает их по id сущности.
    fn command_target_vehicle(&self, uuid: Uuid) -> Option<Target> {
        // UUID выведен из id: прямой поиск вместо перебора всего мира.
        let id = uuid.as_u128().rotate_right(32) as u32 as i32;
        if entity_uuid(id) == uuid
            && let Some(e) = self.plugin_entity(id)
        {
            let kind = match e.kind.as_str() {
                "minecraft:tipped_arrow" => "minecraft:arrow",
                kind => kind,
            };
            let mut target = entity_ref(id, e.pos, kind);
            (target.yaw, target.pitch) = (e.yaw, e.pitch);
            return Some(target);
        }
        let boat = {
            let boats = self.sim().boats.lock().unwrap();
            boats.iter().find_map(|(&id, boat)| {
                (entity_uuid(id) == uuid || boat.uuid == uuid).then(|| {
                    let mut target = entity_ref(id, boat.pos, &boat.kind);
                    target.yaw = boat.yaw;
                    target
                })
            })
        };
        boat.or_else(|| {
            let carts = self.sim().minecarts.lock().unwrap();
            carts
                .iter()
                .find_map(|(&id, entry)| {
                    (entity_uuid(id) == uuid || entry.saved_uuid() == uuid).then(|| {
                        let mut target = entity_ref(id, entry.cart.pos, entry.variant_name());
                        target.yaw = entry.cart.yaw;
                        target
                    })
                })
                .or_else(|| {
                    let arrows = self.sim().arrows.lock().unwrap();
                    arrows.iter().find_map(|(&id, arrow)| {
                        (entity_uuid(id) == uuid).then(|| {
                            let (yaw, pitch) = arrow.facing();
                            let mut target = entity_ref(id, arrow.pos, arrow.entity_name());
                            target.yaw = yaw;
                            target.pitch = pitch;
                            target
                        })
                    })
                })
                .or_else(|| {
                    let fish = self.sim().fish.lock().unwrap();
                    fish.iter().find_map(|(&id, bobber)| {
                        (entity_uuid(id) == uuid || bobber.uuid == uuid)
                            .then(|| entity_ref(id, bobber.pos, "minecraft:fishing_bobber"))
                    })
                })
        })
    }

    /// UUID игрока по имени без сборки снимка мира.
    pub(crate) fn player_uuid_by_name(&self, name: &str) -> Option<Uuid> {
        self.hub
            .players
            .lock()
            .unwrap()
            .values()
            .find(|p| p.entry.name.eq_ignore_ascii_case(name))
            .map(|p| p.entry.uuid)
    }

    /// Игроки онлайн для `/list`.
    pub(crate) fn online_players(&self) -> Vec<Target> {
        self.command_targets()
            .into_iter()
            .filter(|t| t.game_mode.is_some())
            .collect()
    }

    /// Предел игроков из `max-players`.
    pub(crate) fn max_players(&self) -> usize {
        let own = self.listing.lock().unwrap().0;
        own.unwrap_or(self.login.max_players.max(0) as usize)
    }

    /// Зерно мира для `/seed`: у динамического мира — своё, у ванильных —
    /// общий сид уровня.
    pub(crate) fn seed(&self) -> i64 {
        self.active_seed()
    }

    pub(crate) fn game_time(&self) -> i64 {
        self.game_time.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Полное время часов верхнего мира (`World.setFullTime`).
    pub(crate) fn set_day_time(&self, ticks: i64) {
        let _ = self.modify_clock(super::super::clocks::OVERWORLD, |state| {
            state.set_total(ticks.max(0));
            Ok::<(), ()>(())
        });
    }

    /// Убирает и раскладывает предметы (`/give`), вместе с компонентами.
    pub(crate) fn give_item(
        &self,
        uuid: Uuid,
        item: i32,
        count: i32,
        extra: u32,
        damage: i32,
        shown: bool,
    ) -> bool {
        if !self.live.lock().unwrap().contains_key(&uuid) {
            return false;
        }
        self.push_control(
            uuid,
            Control::Give {
                item,
                count,
                extra,
                damage,
                max: self.max_stack(item),
                shown,
            },
        );
        true
    }

    /// `/clear` одному игроку, как `Inventory.clearOrCountMatchingItems`:
    /// считает по зеркалу подходящие предметы (сетка крафта 2×2 тоже, слот
    /// результата — нет) и снимает до `max` штук. `wanted` — предикат и его
    /// запись, `None` — любой предмет; `max < 0` — без предела, 0 — только счёт.
    pub(crate) fn clear_matching(
        &self,
        uuid: Uuid,
        wanted: Option<(&super::item_predicate::ItemTest, &str)>,
        max: i32,
    ) -> i32 {
        // Предел 0 только считает, как `clearOrCountMatchingItems`.
        let limit = if max <= 0 { i32::MAX } else { max };
        let slots: Vec<chunkwake_protocol::inventory::Stack> = self
            .live
            .lock()
            .unwrap()
            .get(&uuid)
            .map_or_else(Vec::new, |live| {
                live.slots[1..].iter().flatten().copied().collect()
            });
        let stacks: Vec<chunkwake_protocol::inventory::Stack> = slots
            .into_iter()
            .filter(|stack| wanted.is_none_or(|(test, _)| test.matches(self, stack)))
            .collect();
        let total: i64 = stacks.iter().map(|stack| i64::from(stack.count)).sum();
        let found = total.min(i64::from(limit)) as i32;
        if max == 0 || found == 0 {
            return found;
        }
        let control = match wanted {
            None if max < 0 => Control::Clear,
            _ => Control::ClearItem {
                wanted: wanted.map(|(_, text)| text.into()),
                stacks,
                max: limit,
            },
        };
        self.push_control(uuid, control);
        found
    }

    /// `/kill`: живую сущность убиваем через урон, остальные удаляем из мира.
    pub(crate) fn kill_target(&self, target: &Target) -> bool {
        let _there = self.enter(target);
        if target.game_mode.is_some() {
            return self.push_control(target.uuid, Control::Kill);
        }
        if self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .contains_key(&target.entity_id)
        {
            return self.hurt_villager(target.entity_id, f32::MAX, None);
        }
        // `EnderDragon.kill`: исчезает сразу, а бой засчитан.
        let dragon = {
            let mobs = self.sim().mobs.lock().unwrap();
            let e = mobs.get(&target.entity_id);
            e.filter(|e| e.mob.species == crate::mobs::Species::EnderDragon)
                .map(|e| (e.mob.uuid, e.mob.pos))
        };
        if let Some((uuid, pos)) = dragon {
            self.emit_vibration(pos, "minecraft:entity_die");
            let gone = self.remove_entity(target.entity_id);
            if self.active_dim() == crate::play::Dimension::End {
                self.dragon_killed(uuid);
            }
            return gone;
        }
        let killed = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            mobs.get_mut(&target.entity_id).map(|entry| {
                crate::mobs::hurt(
                    &mut entry.mob,
                    f32::MAX,
                    crate::mobs::Source::of("minecraft:generic_kill"),
                    0.0,
                )
                .and_then(|died| died.then_some(entry.mob.pos))
            })
        };
        // Уже мёртвое тело долёживает своё: второй `/kill` его не трогает.
        if let Some(killed) = killed {
            let Some(pos) = killed else {
                return true;
            };
            self.show_hurt(target.entity_id);
            self.emit_vibration(pos, "minecraft:entity_damage");
            self.emit_vibration(pos, "minecraft:entity_die");
            self.drop_death(target.entity_id);
            return true;
        }
        self.remove_entity(target.entity_id)
    }

    /// Накладывает эффект (`/effect give`). `particles` — `hideParticles` наоборот.
    pub(crate) fn give_effect(
        &self,
        uuid: Uuid,
        id: i32,
        amplifier: u8,
        duration: i32,
        particles: bool,
    ) -> bool {
        let effect = crate::survival::Effect {
            id,
            amplifier,
            duration,
            ambient: false,
            particles,
            // `MobEffectInstance(…, ambient, visible)`: значок вместе с частицами.
            show_icon: particles,
            age: 0,
        };
        if let Some(e) = self.mob_by_uuid(uuid) {
            let kind = self.effect_name(id).unwrap_or_default();
            let instant = crate::survival::instant_effect(kind, amplifier);
            return self.mob_potion_effect(e, effect, instant, 1.0, None, None);
        }
        self.push_control(
            uuid,
            Control::Effect {
                effect,
                force: false,
                command: true,
            },
        )
    }

    /// Номер моба или жителя по UUID.
    fn mob_by_uuid(&self, uuid: Uuid) -> Option<i32> {
        let mob = {
            let mobs = self.sim().mobs.lock().unwrap();
            let mut all = mobs.iter();
            all.find(|(_, e)| e.mob.uuid == uuid.as_u128())
                .map(|(&id, _)| id)
        };
        mob.or_else(|| self.villager_by_uuid(uuid.as_u128()))
    }

    /// Есть ли у цели эффект `id` (`None` — любой): снять можно только его.
    pub(crate) fn has_effect(&self, uuid: Uuid, id: Option<i32>) -> bool {
        let any =
            |list: &[crate::survival::Effect]| list.iter().any(|e| id.is_none_or(|id| id == e.id));
        if let Some(e) = self.mob_by_uuid(uuid) {
            if let Some(m) = self.sim().mobs.lock().unwrap().get(&e) {
                return any(&m.mob.effects);
            }
            let villagers = self.sim().villagers.lock().unwrap();
            return villagers.get(&e).is_some_and(|v| any(&v.effects));
        }
        let live = self.live.lock().unwrap();
        live.get(&uuid).is_some_and(|p| any(&p.effects))
    }

    /// Снимает эффекты (`/effect clear`).
    pub(crate) fn clear_effects(&self, uuid: Uuid, id: Option<i32>, command: bool) -> bool {
        if let Some(e) = self.mob_by_uuid(uuid) {
            let keep = |e: &crate::survival::Effect| id.is_some_and(|id| id != e.id);
            let mut cleared = false;
            let mut wipe = |list: &mut Vec<crate::survival::Effect>| {
                let before = list.len();
                list.retain(keep);
                cleared = list.len() < before;
            };
            if let Some(m) = self.sim().mobs.lock().unwrap().get_mut(&e) {
                wipe(&mut m.mob.effects);
            } else if let Some(v) = self.sim().villagers.lock().unwrap().get_mut(&e) {
                wipe(&mut v.effects);
            }
            return cleared;
        }
        self.push_control(uuid, Control::ClearEffect { id, command })
    }

    /// Опыт игрока по зеркалу: `(уровень, очки)`.
    pub(crate) fn xp_of(&self, uuid: Uuid) -> Option<(i32, i32)> {
        self.live
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|l| (l.xp.level, l.xp.points()))
    }

    /// Решение о входе (JSON причины отказа или `None`), как у Paper:
    /// `AsyncPlayerPreLoginEvent` вне потока плагинов, затем ванильная
    /// проверка (`PlayerList.canPlayerLogin`), которую плагины могут сменить в
    /// `PlayerConnectionValidateLoginEvent`/`PlayerLoginEvent`.
    ///
    /// Блокирует поток: вызывать из `spawn_blocking`.
    pub fn admission_denied(
        &self,
        name: &str,
        uuid: Uuid,
        addr: std::net::SocketAddr,
        properties: &[chunkwake_protocol::packets::ProfileProperty],
        full: bool,
    ) -> Option<String> {
        let head = format!("{name} {uuid} {} {}", addr.ip(), addr.port());
        // Свойства профиля строками `имя значение [подпись]`, каждая с `\n` впереди.
        let props: String = properties
            .iter()
            .map(|p| match &p.signature {
                Some(s) => format!("\n{} {} {s}", p.name, p.value),
                None => format!("\n{} {}", p.name, p.value),
            })
            .collect();
        if let Some(h) = self.hooks() {
            let arg = format!("{head}{props}");
            // Paper ждёт асинхронный обработчик без предела; клиент сам
            // отключится через 30 с.
            let reply = h
                .event_async(crate::live::Event::PreLogin, uuid, arg)
                .and_then(|rx| crate::play::block_on_reply(rx, std::time::Duration::from_secs(30)));
            if let Some(json) = reply.as_deref().and_then(|r| r.strip_prefix("k ")) {
                return Some(json.to_owned());
            }
        }
        let vanilla = self.vanilla_denial(name, uuid, addr, full);
        let reply = self.hooks().and_then(|h| {
            let arg = match &vanilla {
                Some((kind, json)) => format!("{head}\n{kind} {json}{props}"),
                None => format!("{head}\n{props}"),
            };
            h.event(crate::live::Event::Login, uuid, arg)
                .and_then(|rx| crate::play::block_on_reply(rx, super::super::PLUGIN_TIMEOUT))
        });
        let denied = match reply.as_deref() {
            Some("a") => None,
            Some(r) if r.starts_with("k ") => Some(r[2..].to_owned()),
            _ => vanilla.map(|(_, json)| json),
        };
        if denied.is_none() {
            // `/ban-ip <игрок>` банит адрес, с которого он пришёл, а не ник.
            // Пишем только после успешного допуска: иначе отказ по бану или
            // белому списку позволял бы перезаписать адрес чужого ника.
            self.vars.ensure_known_ip(name, addr.ip());
            self.vars.ensure_known_uuid(name, uuid);
        }
        denied
    }

    /// `PlayerList.isWhiteListedLogin` с `ProfileWhitelistVerifyEvent`.
    fn whitelist_denial(&self, name: &str, uuid: Uuid) -> Option<String> {
        use super::state::AccessList;
        let enabled = self.whitelist_enabled();
        let op = self.op_level(uuid) > 0;
        let listed = !enabled || op || self.vars.is_allowed(AccessList::Whitelist, name);
        let vanilla = (!listed).then(|| {
            serde_json::json!({"text": "You are not white-listed on this server!"}).to_string()
        });
        let kind = crate::live::Event::ProfileWhitelistVerify;
        let Some(reply) = self.hooks().filter(|h| h.listens(kind)).and_then(|h| {
            let arg = format!(
                "{name} {uuid} {} {} {}",
                u8::from(enabled),
                u8::from(listed),
                u8::from(op)
            );
            h.event(kind, uuid, arg)
                .and_then(|rx| crate::play::block_on_reply(rx, super::super::PLUGIN_TIMEOUT))
        }) else {
            return vanilla;
        };
        match reply.strip_prefix("d ") {
            Some(json) => Some(json.to_owned()),
            None if reply == "a" => None,
            None => vanilla,
        }
    }

    /// Ванильный отказ: бан IP, бан игрока, белый список (оператор проходит), нет мест.
    fn vanilla_denial(
        &self,
        name: &str,
        uuid: Uuid,
        addr: std::net::SocketAddr,
        full: bool,
    ) -> Option<(&'static str, String)> {
        use super::state::{AccessList, canonical_ip};
        // Вид отказа — `PlayerLoginEvent.Result`, как у `PlayerList.LoginResult` Paper.
        let text = |t: &str| serde_json::json!({ "text": t }).to_string();
        let ip = canonical_ip(addr.ip()).to_string();
        if self.vars.is_allowed(AccessList::BannedIps, &ip) {
            return Some((
                "KICK_BANNED",
                text("Your IP address is banned from this server!"),
            ));
        }
        if self.vars.is_allowed(AccessList::BannedPlayers, name) {
            return Some(("KICK_BANNED", text("You are banned from this server.")));
        }
        if let Some(json) = self.whitelist_denial(name, uuid) {
            return Some(("KICK_WHITELIST", json));
        }
        // `bypassesPlayerLimit` у операторов не храним: в полный сервер не пускаем никого.
        let own = self.listing.lock().unwrap().0;
        let online = self.hub.players.lock().unwrap().len();
        if own.map_or(full, |max| online >= max) {
            return Some(("KICK_FULL", text("The server is full!")));
        }
        None
    }

    /// Точка возрождения игрока (`/spawnpoint`); `None` — сброс на спавн мира.
    ///
    /// Пишется и в память сессии, и в сохранение, если игрок уже есть на диске.
    pub(crate) fn set_player_spawn(
        &self,
        uuid: Uuid,
        pos: Option<[i32; 3]>,
        angle: [f32; 2],
        dim: super::super::Dimension,
    ) {
        let mut pos = pos;
        let mut angle = angle;
        if let Some(at) = pos {
            let Some((at, yaw, _, _)) =
                self.set_spawn_event(uuid, "COMMAND", at, angle[0], true, false)
            else {
                return;
            };
            pos = Some(at);
            angle[0] = yaw;
        }
        self.spawn_points.lock().unwrap().insert(
            uuid,
            pos.map(|pos| super::super::SpawnPoint {
                dim,
                pos,
                angle,
                forced: true,
            }),
        );
        if let Some(save) = self.player_saves.lock().unwrap().get_mut(&uuid) {
            save.spawn = pos;
            save.spawn_forced = true;
            save.spawn_dimension =
                (dim != super::super::Dimension::Overworld).then(|| dim.key().to_owned());
            save.spawn_angle = angle;
        }
    }

    /// Режим игры по умолчанию для новых игроков (`/defaultgamemode`).
    pub(crate) fn set_default_game_mode(&self, mode: u8) {
        self.default_game_mode
            .store(mode.min(3), std::sync::atomic::Ordering::Relaxed);
    }

    /// Текущий режим игры по умолчанию (для новых игроков).
    #[allow(dead_code)]
    pub(crate) fn default_game_mode(&self) -> u8 {
        self.default_game_mode
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Сколько столбцов мира в памяти.
    pub(crate) fn loaded_columns(&self) -> usize {
        self.dim_state().edited.read().unwrap().len()
    }

    /// Просьба остановить сервер (`/stop`).
    pub(crate) fn request_shutdown(&self) {
        self.shutdown
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Запрошена ли остановка.
    pub fn shutdown_requested(&self) -> bool {
        self.shutdown.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Загрузка процесса, снятая сэмплером сервера.
    pub fn set_proc_stats(&self, stats: chunkwake_metrics::ProcStats) {
        *self.proc_stats.lock().unwrap() = stats;
    }

    /// Настройки сервера для команд: правила, мир, каталог `/reload`.
    ///
    /// `ServerVars` живут в файле мира, поэтому читаются здесь, а не в
    /// [`PlayPlan::build`]: build не знает ни каталога мира, ни
    /// `server.properties`. Вызывается до первого тика и до первого игрока.
    pub fn configure(&mut self, props: &super::PlanConfig<'_>, world_dir: &std::path::Path) {
        self.vars = super::state::ServerVars::load(world_dir);
        self.vars.reload_access(props.server_dir);
        self.level_name = props.level_name.to_owned();
        self.motd = props.motd.to_owned();
        self.seed = props.seed;
        self.version_name = props.version_name.to_owned();
        self.version_protocol = props.version_protocol;
        self.reload_dir = Some(props.server_dir.to_owned());
        self.debug_dir = world_dir.to_owned();
        self.world_dir = Some(world_dir.to_owned());
        self.load_scoreboard(world_dir);
        self.load_dragon_fight(world_dir);
        crate::play::with_dim(crate::play::Dimension::Overworld, || {
            self.load_clocks(world_dir)
        });
        self.load_raids(world_dir);
        self.whitelist_enabled
            .store(props.whitelist, std::sync::atomic::Ordering::Relaxed);
        self.allow_flight
            .store(props.allow_flight, std::sync::atomic::Ordering::Relaxed);
        let spigot = std::fs::read_to_string(props.server_dir.join("spigot.yml"));
        self.tnt_per_tick.store(
            crate::play::explosions::tnt_limit(&spigot.unwrap_or_default()),
            std::sync::atomic::Ordering::Relaxed,
        );
        self.vars.seed_pvp(props.pvp);
    }

    /// Читает `data/chunkwake_scoreboard.json`; битый файл — пустой счётчик.
    fn load_scoreboard(&self, world_dir: &std::path::Path) {
        let path = world_dir.join("data").join("chunkwake_scoreboard.json");
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            return;
        };
        if let Some(board) = crate::play::commands::scoreboard::Scoreboard::from_json(&value) {
            *self.scoreboard.lock().unwrap() = board;
        }
        *self.teams.lock().unwrap() =
            crate::play::commands::team::Board::from_json(value.get("teams"));
    }

    /// Пишет счётчик в `data/chunkwake_scoreboard.json`.
    pub fn save_scoreboard(&self) {
        let Some(dir) = self.world_dir.as_ref() else {
            return;
        };
        let value = self.scoreboard.lock().unwrap().to_json();
        let mut value = value;
        value["teams"] = self.teams.lock().unwrap().to_json();
        let path = dir.join("data").join("chunkwake_scoreboard.json");
        if let Some(parent) = path.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            tracing::error!("scoreboard dir: {e}");
            return;
        }
        match serde_json::to_vec(&value) {
            Ok(bytes) => {
                if let Err(e) = std::fs::write(&path, bytes) {
                    tracing::error!("write scoreboard: {e}");
                }
            }
            Err(e) => tracing::error!("encode scoreboard: {e}"),
        }
    }

    /// Учёт входящего пакета play-соединения.
    pub fn count_bytes_in(&self, bytes: u64) {
        self.net_stats.add_in(bytes);
    }

    /// Учёт исходящей пачки play-соединения.
    pub fn count_bytes_out(&self, bytes: u64, packets: u64) {
        self.net_stats.add_out(bytes, packets);
    }

    /// Пинг игрока по RTT `keep_alive`.
    pub fn set_ping(&self, uuid: Uuid, millis: f32) {
        self.pings.lock().unwrap().insert(uuid, millis);
    }

    /// Забыть пинга при выходе игрока.
    pub fn forget_ping(&self, uuid: Uuid) {
        self.pings.lock().unwrap().remove(&uuid);
    }

    /// Замер тика, снятый снаружи (лаборатория, тесты).
    pub fn record_tick_sample(&self, work_ms: f64, gap_ms: f64) {
        self.ticks.lock().unwrap().record(work_ms, gap_ms);
    }

    /// Подключает приёмник профиля по фазам тика (сервер: `Live`).
    ///
    /// Без приёмника замеры не собираются вовсе: лаборатория и тесты
    /// не должны платить за профилировщик.
    pub fn set_profile_sink(&self, sink: crate::play::ProfileSink) {
        *self.profile_sink.lock().unwrap() = Some(sink);
        self.set_profiling(true);
    }

    /// Включает и выключает сбор профиля по фазам: пока он выключен, тик не
    /// берёт замки профиля и не читает часы системы.
    pub(crate) fn set_profiling(&self, on: bool) {
        self.profiling
            .store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// `/tick rate`.
    pub(crate) fn set_tick_rate(&self, rate: f64) {
        self.ticks.lock().unwrap().set_rate(rate);
        self.send_tick_state();
    }

    /// `/tick freeze` и `unfreeze`.
    pub(crate) fn set_tick_frozen(&self, frozen: bool) {
        self.ticks.lock().unwrap().set_frozen(frozen);
        self.send_tick_state();
    }

    /// `/tick step`.
    pub(crate) fn request_steps(&self, ticks: u64) {
        self.ticks.lock().unwrap().request_steps(ticks);
        self.send_tick_steps();
    }

    /// `/tick sprint`; `true` — прервал прежний прогон.
    pub(crate) fn start_sprint(&self, ticks: u64) -> bool {
        let interrupted = self.ticks.lock().unwrap().start_sprint(ticks);
        self.send_tick_state();
        interrupted
    }

    /// `finishTickSprint`: итог прогона операторам; `None` — прогона не было.
    /// `source` — кто его прервал; без него отвечает сам сервер.
    pub(crate) fn finish_sprint(&self, source: Option<&super::dispatch::Source>) -> Option<()> {
        let (tps, ms) = self.ticks.lock().unwrap().finish_sprint()?;
        self.send_tick_state();
        let report = super::dispatch::translate(
            "commands.tick.sprint.report",
            vec![json!(tps), json!(format!("{ms:.2}"))],
        );
        let server = super::dispatch::Source::console();
        self.send_success(source.unwrap_or(&server), &report);
        Some(())
    }

    /// `CommandSourceStack.sendSuccess(…, true)` помимо итогового ответа
    /// команды: строка вызвавшему и операторам.
    pub(crate) fn send_success(
        &self,
        source: &super::dispatch::Source,
        message: &serde_json::Value,
    ) {
        match source.uuid {
            Some(uuid) => self.send_to(
                uuid,
                chunkwake_protocol::text::system_chat_json(
                    self.ids.system_chat,
                    &message.to_string(),
                    false,
                ),
            ),
            None => tracing::info!("{}", self.command_text(message)),
        }
        self.broadcast_admin_feedback(source, message);
    }

    /// `ClientboundTickingStatePacket`: клиент ведёт анимацию в темпе сервера.
    pub(in crate::play) fn tick_state_packet(&self) -> Vec<u8> {
        let ticks = self.ticks.lock().unwrap();
        chunkwake_protocol::play::ticking_state(
            self.ids.ticking_state,
            ticks.rate() as f32,
            ticks.frozen(),
        )
    }

    /// `ClientboundTickingStepPacket`.
    pub(in crate::play) fn tick_step_packet(&self) -> Vec<u8> {
        let steps = self.ticks.lock().unwrap().steps_pending();
        chunkwake_protocol::play::ticking_step(
            self.ids.ticking_step,
            i32::try_from(steps).unwrap_or(i32::MAX),
        )
    }

    pub(in crate::play) fn send_tick_state(&self) {
        self.hub.send(None, self.tick_state_packet());
    }

    pub(in crate::play) fn send_tick_steps(&self) {
        self.hub.send(None, self.tick_step_packet());
    }

    /// `/tick step stop`: отменить заказанные шаги; `false` — их не было.
    pub(crate) fn stop_steps(&self) -> bool {
        let had = self.ticks.lock().unwrap().stop_steps();
        if had {
            self.send_tick_steps();
        }
        had
    }

    pub(crate) fn tick_frozen(&self) -> bool {
        self.ticks.lock().unwrap().frozen()
    }

    /// Сколько замеров тика в окне `/tick query`.
    pub(crate) fn tick_samples(&self) -> usize {
        self.ticks
            .lock()
            .unwrap()
            .window(100)
            .map_or(0, |window| window.samples)
    }

    /// Чанки `/forceload` по порядку.
    pub(crate) fn forced_chunk_list(&self) -> Vec<(i32, i32)> {
        let mut chunks: Vec<_> = self.sim().forced.lock().unwrap().iter().copied().collect();
        chunks.sort_unstable();
        chunks
    }

    /// `/gamerule`: чтение всех имён и значений.
    pub(crate) fn gamerules(&self) -> Vec<(String, super::state::RuleValue)> {
        self.vars
            .rule_names()
            .into_iter()
            .filter_map(|n| self.rule(&n).map(|v| (n, v)))
            .collect()
    }

    /// Состояние блока по спецификации (`stone`, `oak_stairs[facing=east]`).
    pub(crate) fn parse_block_state(&self, spec: &str) -> Option<u32> {
        let (name, properties) = match spec.split_once('[') {
            Some((name, tail)) => (name, Some(tail.strip_suffix(']')?)),
            None => (spec, None),
        };
        let name = super::args::resource_name(name);
        let mut state = self.survival.placement.default_state(&name)?;
        for pair in properties.into_iter().flat_map(|p| p.split(',')) {
            let (key, value) = pair.split_once('=')?;
            state = self
                .survival
                .placement
                .with_prop(state, key.trim(), value.trim())?;
        }
        Some(state)
    }

    /// Внутри ли мира позиция (по высоте и границам).
    pub(crate) fn in_world(&self, [x, y, z]: [i32; 3]) -> bool {
        let height = self.template().height() as i32;
        y >= self.min_y()
            && y < self.min_y() + height
            && x.abs() < 30_000_000
            && z.abs() < 30_000_000
    }

    /// Ставит блок и будит редстоун; `None` — вне мира, `Some(false)` — не изменился.
    pub(crate) fn place_block(&self, pos: [i32; 3], state: u32) -> Option<bool> {
        let old = self.set_block(pos, state)?;
        // `LevelChunk.setBlockState`: другой блок уносит блок-сущность
        // старого (содержимое раздатчика не переходит к новому на том же месте).
        if self.state_name(old) != self.state_name(state) {
            if let Some(be) = crate::play::block_editors::default_entity_for_state(self, state) {
                self.set_block_entity(pos, Some(be));
            } else if self.block_entity(pos).is_some() {
                self.set_block_entity(pos, None);
            }
        }
        // `BaseFireBlock.onPlace`: огонь в пустой рамке портала зажигает его.
        // Через это проходит и `/setblock ... fire`, и обычная установка.
        if self.place_lights_portal(pos, state) {
            self.try_light_portal(pos, 0);
        }
        let mut touched = Vec::new();
        self.wake_into(&mut touched, pos, old);
        self.block_replaced(pos, old, state);
        if old != state {
            touched.extend(self.settle_block(pos));
        }
        self.redstone_update(&touched);
        Some(old != state)
    }

    /// [`Self::place_block`] для многих блоков: соседи узнают о них, когда
    /// записаны уже все, поэтому опора не важна по порядку.
    pub(crate) fn place_blocks(&self, list: &[([i32; 3], u32)]) {
        let olds = self.set_blocks(list);
        let changed: Vec<_> = list
            .iter()
            .zip(olds)
            .filter_map(|(&(pos, state), old)| old.map(|old| (pos, old, state)))
            .filter(|(_, old, state)| old != state)
            .collect();
        for &(pos, old, state) in &changed {
            if self.state_name(old) != self.state_name(state) {
                if let Some(be) = crate::play::block_editors::default_entity_for_state(self, state)
                {
                    self.set_block_entity(pos, Some(be));
                } else if self.block_entity(pos).is_some() {
                    self.set_block_entity(pos, None);
                }
            }
        }
        let mut touched = Vec::new();
        for &(pos, old, state) in &changed {
            if self.place_lights_portal(pos, state) {
                self.try_light_portal(pos, 0);
            }
            self.wake_into(&mut touched, pos, old);
            self.block_replaced(pos, old, state);
            if self.settles(state) {
                touched.extend(self.settle_block(pos));
            }
        }
        self.redstone_update(&touched);
    }

    /// Огонь ли это состояние (обычный или душ).
    pub(crate) fn place_lights_portal(&self, _pos: [i32; 3], state: u32) -> bool {
        matches!(
            self.state_name(state),
            "minecraft:fire" | "minecraft:soul_fire"
        )
    }

    /// Имя блока в позиции (`/execute if block`).
    pub fn block_name_at(&self, pos: [i32; 3]) -> Option<String> {
        self.block(pos)
            .map(|state| self.state_name(state).to_owned())
    }

    /// Состояние блока. `None` — вне мира или чанк шума ещё не в памяти.
    pub(crate) fn block_state_at(&self, pos: [i32; 3]) -> Option<u32> {
        self.block(pos)
    }

    /// Имя биома блока. Плоский мир читает шаблон. Чанка шума нет — `None`.
    pub(crate) fn biome_name_at(&self, pos: [i32; 3]) -> Option<String> {
        let ry = pos[1] - self.min_y();
        if ry < 0 || ry as usize >= self.template().height() {
            return None;
        }
        let id = with_column(self, pos[0], pos[2], |column| {
            let y = ry as usize;
            let section = column.sections.get(y / 16)?;
            Some(section.biome_at((pos[0] & 15) as usize, y % 16, (pos[2] & 15) as usize))
        })??;
        self.survival.biome_names.get(id as usize).cloned()
    }

    /// Чанк уже материализован, симулируется или стоит в `/forceload`.
    pub(crate) fn chunk_resident(&self, x: i32, z: i32) -> bool {
        let key = (x >> 4, z >> 4);
        self.dim_state().edited.read().unwrap().contains_key(&key)
            || self.sim().forced.lock().unwrap().contains(&key)
            || self.dim_state().simulated.lock().unwrap().contains(&key)
            || self
                .dim_state()
                .block_ticking
                .lock()
                .unwrap()
                .contains(&key)
    }

    /// Можно ли писать во все чанки коробки. В мире с рельефом нужен сам
    /// столбец: чанк под `/forceload` может ещё ждать чтения.
    pub(crate) fn box_writable(&self, min: [i32; 3], max: [i32; 3]) -> bool {
        if !self.dim_state().has_terrain() {
            return self.box_resident(min, max);
        }
        let world = self.dim_state().edited.read().unwrap();
        (min[0] >> 4..=max[0] >> 4)
            .all(|x| (min[2] >> 4..=max[2] >> 4).all(|z| world.contains_key(&(x, z))))
    }

    /// Тикают ли в чанке сущности (`FullChunkStatus.ENTITY_TICKING`).
    pub(crate) fn chunk_ticking(&self, x: i32, z: i32) -> bool {
        let key = (x >> 4, z >> 4);
        self.sim().forced.lock().unwrap().contains(&key)
            || self.dim_state().simulated.lock().unwrap().contains(&key)
    }

    /// `Entity.getEyeHeight` для `anchored eyes` и `facing entity … eyes`.
    pub(crate) fn eye_height(&self, target: &Target) -> f64 {
        let _there = self.enter(target);
        let id = target.entity_id;
        if target.game_mode.is_some() {
            let players = self.hub.players.lock().unwrap();
            let pose = players.get(&target.uuid).map_or(0, |player| player.pose);
            // Высота глаз — `float`: 1.62f.
            return f64::from(crate::play::poses::pose_size(pose).2 as f32);
        }
        if let Some(entry) = self.sim().mobs.lock().unwrap().get(&id) {
            return entry.mob.eye_height();
        }
        if let Some(villager) = self.sim().villagers.lock().unwrap().get(&id) {
            return villager.eye_height();
        }
        super::selector_facts::kind_eyes(&target.name)
    }

    /// Мировая Y карты высот на X/Z.
    pub(crate) fn height_over(&self, x: f64, z: f64, kind: &str) -> ColumnHeight {
        let bare = kind.strip_prefix("minecraft:").unwrap_or(kind);
        let ocean = bare == "ocean_floor";
        let mask = match bare {
            "world_surface" => 1u8,
            "motion_blocking" => 2,
            "motion_blocking_no_leaves" => 4,
            "ocean_floor" => 2,
            _ => return ColumnHeight::Unknown,
        };
        let (ix, iz) = (x.floor() as i32, z.floor() as i32);
        let Some(relative) = with_column(self, ix, iz, |column| {
            column_top(column, (ix & 15) as usize, (iz & 15) as usize, |state| {
                let bits = chunkwake_world::height_bits(state);
                bits & mask != 0 && (!ocean || !chunkwake_world::is_fluid_state(state))
            })
        }) else {
            return ColumnHeight::Missing;
        };
        ColumnHeight::Y(f64::from(self.min_y()) + f64::from(relative))
    }

    /// Стопки окна игрока. Нет игрока — пусто.
    pub(crate) fn player_windows(
        &self,
        uuid: Uuid,
        windows: &[usize],
    ) -> Vec<chunkwake_protocol::inventory::Slot> {
        let live = self.live.lock().unwrap();
        let Some(live) = live.get(&uuid) else {
            return Vec::new();
        };
        windows
            .iter()
            .filter_map(|&window| live.slots.get(window).copied())
            .collect()
    }

    /// Окно выбранной ячейки хотбара.
    pub(crate) fn held_window(&self, uuid: Uuid) -> Option<usize> {
        let live = self.live.lock().unwrap();
        let live = live.get(&uuid)?;
        Some(36 + live.selected.min(8))
    }

    /// Сколько живых мобов в мире (`/top` и тесты).
    pub fn mob_count(&self) -> usize {
        self.sim().mobs.lock().unwrap().len()
    }

    /// Точка появления мира для тестов и команд.
    pub fn spawn_point(&self) -> [f64; 3] {
        self.vars
            .world_spawn(self.active_dim().key())
            .unwrap_or(self.spawn)
    }

    /// Правила сервера: чтение из тестов и `/top`.
    pub fn server_vars(&self) -> &super::state::ServerVars {
        &self.vars
    }

    /// Название текущей сложности (`/difficulty` и тесты).
    pub fn difficulty_name(&self) -> &'static str {
        match self.difficulty() {
            crate::survival::Difficulty::Peaceful => "peaceful",
            crate::survival::Difficulty::Easy => "easy",
            crate::survival::Difficulty::Normal => "normal",
            crate::survival::Difficulty::Hard => "hard",
        }
    }

    /// Спавн моба командой (`/summon`).
    pub(crate) fn summon_mob(&self, species: crate::mobs::Species, pos: [f64; 3]) -> Option<i32> {
        self.spawn_mob(species, pos, 0.0, false, Some("COMMAND"))
    }

    /// `/summon <entity> <pos> <nbt>`: NBT применяется до рассылки спавна,
    /// случайной экипировки нет (`finalizeSpawn` в ванили не вызывается).
    pub(crate) fn summon_mob_nbt(
        &self,
        species: crate::mobs::Species,
        pos: [f64; 3],
        nbt: &Compound,
    ) -> Option<i32> {
        self.spawn_mob_nbt(species, pos, 0.0, nbt)
    }

    /// Убирает сущность из мира (`/kill` для предмета, снаряда или уже мёртвого моба).
    pub(crate) fn remove_entity(&self, entity_id: i32) -> bool {
        let boat = self.sim().boats.lock().unwrap().remove(&entity_id);
        let mob = self.sim().mobs.lock().unwrap().remove(&entity_id);
        if let Some(e) = &mob
            && e.mob.opened_chest_pos.is_some()
        {
            self.release_viewer(uuid::Uuid::from_u128(e.mob.uuid));
        }
        let remaining = mob
            .as_ref()
            .and_then(|e| self.removed_mob_passengers(entity_id, e));
        if let Some(boat_id) = mob.as_ref().and_then(|e| e.vehicle) {
            if let Some(e) = mob.as_ref() {
                self.unlink_rider(Uuid::from_u128(e.mob.uuid));
            }
            let ids = remaining
                .or_else(|| self.drop_boat_rider(boat_id, entity_id))
                .unwrap_or_default();
            self.hub.send_about(
                boat_id,
                chunkwake_protocol::play::set_passengers(self.ids.set_passengers, boat_id, &ids),
            );
        }
        let villager = self.sim().villagers.lock().unwrap().remove(&entity_id);
        if let Some(v) = &villager {
            // `Villager.die` -> `releaseAllPois`: HOME, JOB_SITE,
            // POTENTIAL_JOB_SITE, MEETING_POINT.
            for poi in [v.home, v.job_site, v.potential_job_site, v.meeting_point]
                .into_iter()
                .flatten()
            {
                self.release_poi(poi);
            }
        }
        let lightning = {
            let mut flashes = self.sim().lightning.lock().unwrap();
            let before = flashes.len();
            flashes.retain(|b| b.id != entity_id);
            before != flashes.len()
        };
        let mut removed = mob.is_some() | boat.is_some() | villager.is_some() | lightning;
        // Замки по одному: в цепочке `|` они жили бы до конца выражения.
        macro_rules! take {
            ($($kind:ident)*) => {
                $(removed |= self.sim().$kind.lock().unwrap().remove(&entity_id).is_some();)*
            };
        }
        self.free_knot(entity_id);
        // Клиентам обе ветки шлют исчезновение сами.
        let prop = self.remove_prop(entity_id).is_some();
        take!(
            dropped arrows minecarts tnt orbs clouds eyes knots
            armor_stands falling_blocks item_frames paintings displays fish
        );
        if let Some(b) = boat {
            self.remove_boat(entity_id, &b);
            self.mark_entity_changed(b.pos);
        }
        if removed {
            let packet =
                chunkwake_protocol::play::remove_entities(self.ids.remove_entities, &[entity_id]);
            self.hub.send_entity(
                None,
                packet,
                Some(crate::play::EntityEvent::Gone(entity_id)),
            );
        }
        removed | prop
    }

    /// `ops.json`: выдать или снять права (`/op`, `/deop`).
    ///
    /// Встроенные команды идут через [`PlayPlan::op_command`]: там же
    /// обновление дерева у клиента. Метод оставлен для плагинов.
    #[allow(dead_code)]
    pub(crate) fn set_op_level(&self, uuid: Uuid, grant: bool) -> bool {
        let before = self.op_level(uuid);
        self.set_op(uuid, grant);
        self.op_level(uuid) != before
    }

    /// Сколько чанков держит `/forceload`.
    pub fn forced_chunks(&self) -> usize {
        self.sim().forced.lock().unwrap().len()
    }

    /// Сколько чанков ещё ждут чтения с диска.
    pub fn pending_force_loads(&self) -> usize {
        self.sim().force_queue.lock().unwrap().len()
    }

    /// Чанк отмечен `/forceload`.
    pub(crate) fn chunk_forced(&self, chunk: (i32, i32)) -> bool {
        self.sim().forced.lock().unwrap().contains(&chunk)
    }

    /// Ставит или снимает `forceload` на чанк под точкой.
    ///
    /// Возвращает, сколько чанков сейчас в наборе (для моста плагинов).
    pub(crate) fn force_load_here(&self, pos: [f64; 3], add: bool) -> usize {
        let chunk = (pos[0].floor() as i32 >> 4, pos[2].floor() as i32 >> 4);
        self.force_load_chunks(&[chunk], add);
        self.forced_chunks()
    }

    /// Прямоугольник `/forceload`. Возвращает, сколько чанков изменилось.
    ///
    /// Новые чанки, которых ещё нет в памяти, встают в очередь: тик читает
    /// их с диска пачкой, а не команда.
    pub(crate) fn force_load_chunks(&self, chunks: &[(i32, i32)], add: bool) -> usize {
        let mut changed = Vec::new();
        {
            let mut forced = self.sim().forced.lock().unwrap();
            if add {
                for &chunk in chunks {
                    if forced.insert(chunk) {
                        changed.push(chunk);
                    }
                }
            } else {
                for &chunk in chunks {
                    if forced.remove(&chunk) {
                        changed.push(chunk);
                    }
                }
            }
        }
        let mut queue = self.sim().force_queue.lock().unwrap();
        if add {
            let edited = self.dim_state().edited.read().unwrap();
            for chunk in &changed {
                if !edited.contains_key(chunk) {
                    queue.push_back(*chunk);
                }
            }
        } else {
            queue.retain(|chunk| !changed.contains(chunk));
        }
        drop(queue);
        // Чанк под forceload — это работа и без игроков рядом: иначе тик
        // остался бы «простаивающим» и не пересчитал бы набор симуляции.
        self.mark_work();
        changed.len()
    }

    /// Снимает `/forceload` со всех чанков измерения. Возвращает, сколько снято.
    pub(crate) fn clear_force_loads(&self) -> usize {
        let n = {
            let mut forced = self.sim().forced.lock().unwrap();
            let n = forced.len();
            forced.clear();
            n
        };
        self.sim().force_queue.lock().unwrap().clear();
        self.mark_work();
        n
    }

    /// `MinecraftServer.setDifficulty` в Paper: меняется только текущий мир.
    /// Команда и плагин блокировку не замечают (`force`), клиент — замечает.
    pub(crate) fn set_difficulty(&self, level: u8, force: bool) {
        if !force && self.survival.difficulty_locked.load(Ordering::Relaxed) {
            return;
        }
        let level = level.min(3);
        self.difficulty_event(level);
        self.dim_state()
            .difficulty
            .store(level + 1, Ordering::Relaxed);
        self.send_difficulty(self.active_dim());
    }

    /// `MinecraftServer.setDifficultyLocked`: блокировка и рассылка клиентам.
    pub(crate) fn set_difficulty_locked(&self, locked: bool) {
        self.survival
            .difficulty_locked
            .store(locked, Ordering::Relaxed);
        for dim in self.dims.keys() {
            self.send_difficulty(*dim);
        }
    }

    /// `sendDifficultyUpdate`: сложность мира — тем, кто в нём.
    fn send_difficulty(&self, dim: crate::play::Dimension) {
        let level = crate::play::with_dim(dim, || self.difficulty().id());
        self.hub.send_in(
            dim,
            chunkwake_protocol::play::change_difficulty(
                self.ids.change_difficulty,
                level,
                self.survival.difficulty_locked.load(Ordering::Relaxed),
            ),
        );
    }

    /// Версия игры для `/version`.
    pub(crate) fn version(&self) -> (String, i32) {
        (self.version_name.clone(), self.version_protocol)
    }

    /// Команды плагинов для дерева и подсказок.
    pub(crate) fn plugin_commands(&self) -> Vec<crate::play::commands::PluginCommand> {
        self.plugin_commands.lock().unwrap().clone()
    }

    /// ID пакета `commands`.
    pub(crate) fn commands_id(&self) -> i32 {
        self.ids.commands
    }

    /// Таблица парсеров аргументов.
    pub(crate) fn parsers(&self) -> &chunkwake_protocol::text::CommandParsers {
        &self.parsers
    }

    /// Игроки по имени или селектору (`/op`, `/ban`).
    pub(crate) fn command_targets_named(&self, token: &str) -> Option<Vec<Target>> {
        if token.starts_with('@') {
            let selector = super::selector::Selector::parse(token).ok()?;
            let ctx = super::Context::new(self);
            let facts = super::selector_facts::WorldFacts { ctx: &ctx };
            let list = selector.apply(None, None, &self.command_targets(), &facts);
            return Some(list.into_iter().filter(|t| t.game_mode.is_some()).collect());
        }
        let players: Vec<Target> = self
            .command_targets()
            .into_iter()
            .filter(|t| t.game_mode.is_some() && t.name.eq_ignore_ascii_case(token))
            .collect();
        (!players.is_empty()).then_some(players)
    }

    /// Кик игрока (`/kick`, `/ban`).
    /// Отключает игрока с причиной (JSON-компонент), как
    /// `ServerGamePacketListenerImpl.disconnect`: сначала `PlayerKickEvent`
    /// (`cause` — `PlayerKickEvent.Cause`), плагин может отменить или сменить причину.
    pub(crate) fn kick(&self, uuid: Uuid, reason_json: &str, cause: &str) {
        let reason = match self.sync_player_event(crate::live::Event::Kick, uuid, || {
            format!("{cause}\n{reason_json}")
        }) {
            Some(r) if r.trim() == "c" => return,
            Some(r) if !r.trim().is_empty() => r.trim().to_owned(),
            _ => reason_json.to_owned(),
        };
        self.push_control(uuid, Control::Kick(reason));
    }

    /// Пересылка на другой сервер (`/transfer`).
    pub(crate) fn transfer(&self, uuid: Uuid, host: &str, port: u16) {
        self.push_control(uuid, Control::Transfer(host.to_owned(), port));
    }

    /// Просьба сохранить мир (`/save-all`).
    pub(crate) fn request_save(&self) {
        self.save_requested
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Была ли просьба сохранить мир; сбрасывает флаг.
    pub fn take_save_request(&self) -> bool {
        self.save_requested
            .swap(false, std::sync::atomic::Ordering::Relaxed)
    }

    /// Запоминает, сколько длился автосейв.
    pub fn set_autosave_ms(&self, millis: u32) {
        self.autosave_ms
            .store(millis, std::sync::atomic::Ordering::Relaxed);
    }

    /// Белый список включён или выключен (`/whitelist on|off`).
    pub(crate) fn set_whitelist_enabled(&self, on: bool) {
        self.notify_event(crate::live::Event::WhitelistToggle, Uuid::nil(), || {
            u8::from(on).to_string()
        });
        self.whitelist_enabled
            .store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Включён ли белый список.
    pub fn whitelist_enabled(&self) -> bool {
        self.whitelist_enabled
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Перечитать `ops.json` и правила (`/reload`).
    pub(crate) fn reload_configuration(&self) {
        let Some(dir) = self.reload_dir.as_ref() else {
            return;
        };
        match crate::ops::OpList::load(dir.join("ops.json")) {
            Ok(list) => self.set_ops(list),
            Err(e) => tracing::error!("reload ops.json: {e}"),
        }
        self.reload_access();
    }

    /// Перечитать `whitelist.json` и файлы банов (`/whitelist reload`,
    /// `/reload`). Белый список и баны в Rust общие для сервера, измерение
    /// запроса не важно.
    pub(crate) fn reload_access(&self) -> bool {
        let Some(dir) = self.reload_dir.as_ref() else {
            return false;
        };
        self.vars.reload_access(dir)
    }

    /// Перечитать белый список: он хранится вместе с правилами.
    pub(crate) fn reload_whitelist(&self) {
        self.reload_access();
    }

    /// NBT блок-сущности вместе с `id` и координатами. `None` — блок её не хранит.
    pub(crate) fn block_nbt(&self, pos: [i32; 3]) -> Option<Compound> {
        self.store_cooking(pos);
        let be = self
            .block_entity(pos)
            .or_else(|| self.ensure_container(pos))
            .or_else(|| self.default_block_entity(pos))?;
        let mut nbt = be.nbt.clone();
        if be.id == "minecraft:hopper" && nbt.contains_key("Items") {
            let cooldown = self.hopper_cooldown(pos);
            nbt.insert("TransferCooldown".into(), Tag::Int(cooldown));
        }
        nbt.insert("id".into(), Tag::String(be.id));
        nbt.insert("x".into(), Tag::Int(pos[0]));
        nbt.insert("y".into(), Tag::Int(pos[1]));
        nbt.insert("z".into(), Tag::Int(pos[2]));
        drop_versions(&mut nbt);
        // `saveWithFullMetadata` пишет компоненты всегда, даже пустые.
        nbt.entry("components".into())
            .or_insert_with(|| Tag::Compound(Compound::new()));
        Some(nbt)
    }

    /// NBT команды поверх блок-сущности блока; `false` — её у блока нет.
    pub(super) fn merge_block_nbt(&self, pos: [i32; 3], tag: &Compound) -> bool {
        let Some(mut nbt) = self.block_nbt(pos) else {
            return false;
        };
        super::snbt::merge_compounds(&mut nbt, tag);
        self.store_block_nbt(pos, nbt)
    }

    /// То же для всех блоков `state` области (`/fill … блок{nbt}`).
    pub(super) fn merge_region_nbt(
        &self,
        from: [i32; 3],
        to: [i32; 3],
        state: u32,
        tag: &Compound,
    ) {
        let (lo, hi) = (
            std::array::from_fn::<_, 3, _>(|i| from[i].min(to[i])),
            std::array::from_fn::<_, 3, _>(|i| from[i].max(to[i])),
        );
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    if self.block([x, y, z]) == Some(state) && !self.merge_block_nbt([x, y, z], tag)
                    {
                        return;
                    }
                }
            }
        }
    }

    /// Пишет NBT блок-сущности. Координаты и `id` в сохранённый compound не входят.
    pub(crate) fn store_block_nbt(&self, pos: [i32; 3], mut nbt: Compound) -> bool {
        let id = nbt
            .get("id")
            .and_then(Tag::as_str)
            .map(str::to_owned)
            .or_else(|| self.block_entity(pos).map(|be| be.id))
            .or_else(|| self.default_block_entity(pos).map(|be| be.id));
        let Some(id) = id else {
            return false;
        };
        if self.block_entity(pos).is_none() && self.default_block_entity(pos).is_none() {
            return false;
        }
        for key in ["id", "x", "y", "z"] {
            nbt.remove(key);
        }
        // Пустые компоненты есть только в выводе `/data`, клиенту они не идут.
        if matches!(nbt.get("components"), Some(Tag::Compound(c)) if c.is_empty()) {
            nbt.remove("components");
        }
        // Ваниль разбирает стопки при загрузке: имена становятся полными.
        if let Some(Tag::List(items)) = nbt.get_mut("Items") {
            for item in items {
                if let Tag::Compound(item) = item {
                    crate::stack_nbt::canonical(item);
                }
            }
        }
        for key in ["RecordItem", "Book", "item"] {
            if let Some(Tag::Compound(item)) = nbt.get_mut(key) {
                crate::stack_nbt::canonical(item);
            }
        }
        let be = BlockEntity { id, nbt };
        let tag = chunkwake_world::update_tag(&be);
        let id = be.id.clone();
        let hopper = (id == "minecraft:hopper").then(|| {
            let cooldown = be.nbt.get("TransferCooldown").and_then(Tag::as_i64);
            cooldown.unwrap_or(-1).max(1) as u64
        });
        let was_auto = self.command_block_auto(pos);
        self.set_block_entity(pos, Some(be));
        if was_auto == Some(false) && self.command_block_auto(pos) == Some(true) {
            self.command_block_enabled(pos);
        }
        // Механизмы, которые живут в памяти, перечитывают новые данные.
        if let Some(cooldown) = hopper {
            let now = self.server_ticks.load(std::sync::atomic::Ordering::Relaxed);
            let mut queue = self.sim().hopper_ticks.lock().unwrap();
            queue.schedule(pos, now + cooldown, true);
            drop(queue);
            self.mark_work();
        }
        if id.ends_with("furnace") || id == "minecraft:smoker" {
            self.reload_furnace(pos);
        }
        if id == "minecraft:campfire" {
            self.sim().campfires.lock().unwrap().remove(&pos);
            self.sim().pending_campfires.lock().unwrap().push(pos);
            self.mark_work();
        }
        if let Some(tag) = tag {
            self.sync_editor_entity(pos, &id, &tag);
        }
        self.contents_changed(pos);
        true
    }

    /// `Level.sendBlockUpdated`: клиенты получают блок заново.
    pub(super) fn resend_block(&self, pos: [i32; 3]) {
        if let Some(state) = self.block(pos) {
            let packet =
                chunkwake_protocol::play::block_update(self.ids.block_update, pos, state as i32);
            self.hub.send_dim_except(self.active_dim(), None, packet);
        }
    }

    /// Блок-сущность, с которой блок появляется в ванили; `None` — её нет.
    fn default_block_entity(&self, pos: [i32; 3]) -> Option<BlockEntity> {
        super::super::generated_block_entity(&self.block_name_at(pos)?)
    }

    /// Пустая блок-сущность, если блок её ещё не имеет.
    /// Улей не контейнер, но `/data` пишет в него список `bees`.
    fn ensure_container(&self, pos: [i32; 3]) -> Option<BlockEntity> {
        let name = self.block_name_at(pos)?;
        let id = super::super::container_entity(&name).or(match name.as_str() {
            "minecraft:beehive" => Some("minecraft:beehive"),
            "minecraft:bee_nest" => Some("minecraft:bee_nest"),
            "minecraft:command_block"
            | "minecraft:chain_command_block"
            | "minecraft:repeating_command_block" => Some("minecraft:command_block"),
            _ => None,
        })?;
        let be = BlockEntity {
            id: id.into(),
            nbt: if id == "minecraft:command_block" {
                super::super::command_blocks::default_nbt(&name)
            } else {
                Compound::new()
            },
        };
        self.set_block_entity(pos, Some(be.clone()));
        Some(be)
    }

    /// Снимок сущности: живые поля и ранее записанный `/data` хвост.
    pub(crate) fn entity_nbt(&self, target: &Target) -> Compound {
        let _there = self.enter(target);
        let mut base = self.entity_base(target);
        // Что моб хранит сам, свежее записанного хвоста.
        let id = target.entity_id;
        let live = target.game_mode.is_none()
            && (self.sim().mobs.lock().unwrap().contains_key(&id)
                || self.sim().falling_blocks.lock().unwrap().contains_key(&id));
        if let Some(extra) = self.entity_extra.lock().unwrap().get(&target.uuid) {
            for (key, value) in extra {
                if !is_live_key(key) && !(live && base.contains_key(key)) {
                    base.insert(key.clone(), value.clone());
                }
            }
        }
        if target.game_mode.is_none() {
            self.shared_of(target.entity_id).write(&mut base);
        }
        if target.tags.is_empty() {
            base.remove("Tags");
        } else {
            base.insert(
                "Tags".into(),
                Tag::List(target.tags.iter().cloned().map(Tag::String).collect()),
            );
        }
        // Версия нужна файлам мира, а в `ItemStack` её нет.
        drop_versions(&mut base);
        base
    }

    /// Записывает снимок: живые поля применяются к игроку или мобу, остальное хранится.
    pub(crate) fn store_entity_nbt(&self, target: &Target, mut nbt: Compound) -> bool {
        let _there = self.enter(target);
        self.apply_entity_fields(target, &nbt);
        // Что вид хранит сам, в хвост не идёт: иначе `data get` застыл бы на
        // записанном, хотя плагин уже сменил поле.
        let mut own = Compound::new();
        if target.game_mode.is_none() {
            let id = target.entity_id;
            let shared = super::super::shared::Shared::from_nbt(&nbt);
            if shared != self.shared_of(id) {
                self.edit_shared(id, |s| *s = shared);
            }
            own = self.fixture_nbt(id).unwrap_or_default();
        }
        let tags = match nbt.remove("Tags") {
            Some(Tag::List(items)) => items
                .into_iter()
                .filter_map(|tag| match tag {
                    Tag::String(name) => Some(name),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        self.edit_tags(target, |entry| *entry = tags);
        let extra = nbt
            .into_iter()
            .filter(|(key, _)| !is_live_key(key) && !own.contains_key(key))
            .collect();
        self.entity_extra.lock().unwrap().insert(target.uuid, extra);
        true
    }

    fn edit_tags<T>(&self, target: &Target, edit: impl FnOnce(&mut Vec<String>) -> T) -> T {
        if target.game_mode.is_none()
            && let Some(entry) = self.sim().mobs.lock().unwrap().get_mut(&target.entity_id)
        {
            return edit(&mut entry.tags);
        }
        edit(
            self.entity_tags
                .lock()
                .unwrap()
                .entry(target.uuid)
                .or_default(),
        )
    }

    /// Добавляет метку. `false` — она уже есть или меток больше 1024.
    pub(crate) fn add_tag(&self, target: &Target, name: &str) -> bool {
        let _there = self.enter(target);
        if name.is_empty() || name.len() > 1024 {
            return false;
        }
        self.edit_tags(target, |entry| {
            if entry.iter().any(|tag| tag == name) || entry.len() >= 1024 {
                return false;
            }
            entry.push(name.to_owned());
            true
        })
    }

    /// Снимает метку. `false` — такой не было.
    pub(crate) fn remove_tag(&self, target: &Target, name: &str) -> bool {
        let _there = self.enter(target);
        self.edit_tags(target, |entry| {
            let before = entry.len();
            entry.retain(|tag| tag != name);
            before != entry.len()
        })
    }

    /// Игрок или моб. Предмет, снаряд и опыт — нет.
    pub(crate) fn is_living(&self, target: &Target) -> bool {
        let _there = self.enter(target);
        target.game_mode.is_some()
            || self
                .sim()
                .mobs
                .lock()
                .unwrap()
                .contains_key(&target.entity_id)
    }

    /// Взмах руки (`/swing`).
    pub(crate) fn swing(&self, entity_id: i32, hand: i32, kind: i32, duration: i32) {
        self.broadcast_packet(chunkwake_protocol::play::swing_animation(
            self.ids.swing_animation,
            entity_id,
            hand,
            kind,
            duration,
        ));
    }

    /// Камера одного игрока (`/spectate`).
    pub(crate) fn set_camera(&self, uuid: Uuid, entity_id: i32) {
        if self.camera_vetoed(uuid, entity_id) {
            return;
        }
        self.send_to(
            uuid,
            chunkwake_protocol::play::set_camera(self.ids.set_camera, entity_id),
        );
    }

    /// Рассылает пассажиров транспорта (`/ride`).
    pub(crate) fn send_passengers(&self, vehicle: i32, passengers: &[i32]) {
        self.broadcast_packet(chunkwake_protocol::play::set_passengers(
            self.ids.set_passengers,
            vehicle,
            passengers,
        ));
    }

    /// Снимает всадника и возвращает id транспорта, если он был.
    pub(crate) fn unlink_rider(&self, rider: Uuid) -> Option<Uuid> {
        let mut links = self.links.lock().unwrap();
        let vehicle = links.get(&rider).and_then(|link| link.vehicle)?;
        if let Some(link) = links.get_mut(&rider) {
            link.vehicle = None;
        }
        if let Some(link) = links.get_mut(&vehicle) {
            link.passengers.retain(|id| *id != rider);
        }
        Some(vehicle)
    }

    /// Транспорт сущности, если `/ride` или `execute on` его уже записали.
    pub(crate) fn vehicle_of(&self, rider: Uuid) -> Option<Uuid> {
        self.links
            .lock()
            .unwrap()
            .get(&rider)
            .and_then(|link| link.vehicle)
    }

    /// Пассажиры транспорта.
    pub(crate) fn passengers_of(&self, vehicle: Uuid) -> Vec<Uuid> {
        self.links
            .lock()
            .unwrap()
            .get(&vehicle)
            .map(|link| link.passengers.clone())
            .unwrap_or_default()
    }

    /// Живые связи `execute on`.
    ///
    /// `vehicle` и `passengers` берутся из `/ride` и посадки в лодку или
    /// вагонетку. Остальные читаются с сущности: владелец, поводок, последний
    /// обидчик (100 тиков), цель, стрелок снаряда и водитель.
    pub(crate) fn relations(&self, uuid: Uuid, kind: &str) -> Vec<Uuid> {
        let raw = match kind {
            "vehicle" => self.linked_ids(uuid, true),
            "passengers" => self.linked_ids(uuid, false),
            "controller" => self.controller_of(uuid),
            "owner" => self.ownable(uuid, false),
            "origin" => self.ownable(uuid, true),
            "leasher" => self.leasher_of(uuid),
            "attacker" => self.attacker_of(uuid).into_iter().collect(),
            "target" => self.target_of(uuid).into_iter().collect(),
            _ => Vec::new(),
        };
        let mut out = Vec::new();
        for id in raw {
            let Some(id) = self.command_identity(id) else {
                continue;
            };
            if !out.contains(&id) {
                out.push(id);
            }
        }
        out
    }

    /// Ключи связей: селекторный UUID и сохранённый UUID лодки или вагонетки.
    fn link_subjects(&self, uuid: Uuid) -> Vec<Uuid> {
        let mut keys = vec![uuid];
        if let Some(id) = self.entity_id_of(uuid)
            && let Some(native) = self
                .boat_native_uuid(id)
                .or_else(|| self.cart_native_uuid(id))
                .or_else(|| self.mob_uuid(id).map(Uuid::from_u128))
            && native != uuid
        {
            keys.push(native);
        }
        keys
    }

    fn linked_ids(&self, uuid: Uuid, vehicle: bool) -> Vec<Uuid> {
        let keys = self.link_subjects(uuid);
        let links = self.links.lock().unwrap();
        let mut out = Vec::new();
        for key in keys {
            let Some(link) = links.get(&key) else {
                continue;
            };
            if vehicle {
                out.extend(link.vehicle);
            } else {
                out.extend(link.passengers.iter().copied());
            }
        }
        drop(links);
        // Наездники-мобы хранят скакуна у себя, без записи в связях.
        if let Some(id) = self.entity_id_of(uuid) {
            let mobs = self.sim().mobs.lock().unwrap();
            if vehicle {
                let mount = mobs.get(&id).and_then(|e| e.vehicle);
                out.extend(mount.map(entity_uuid));
            } else {
                let mut riders: Vec<(u8, i32)> = mobs
                    .iter()
                    .filter(|(_, e)| e.vehicle == Some(id))
                    .map(|(&rider, e)| (e.vehicle_seat, rider))
                    .collect();
                riders.sort_unstable();
                out.extend(riders.into_iter().map(|(_, rider)| entity_uuid(rider)));
            }
        }
        out
    }

    fn controller_of(&self, uuid: Uuid) -> Vec<Uuid> {
        let Some(id) = self.entity_id_of(uuid) else {
            return Vec::new();
        };
        if let Some(driver) = self.boat_driver(id).or_else(|| self.plain_cart_driver(id)) {
            return vec![driver];
        }
        let saddled = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .is_some_and(|e| e.mob.horse_saddle);
        if !saddled {
            return Vec::new();
        }
        self.linked_ids(uuid, false).into_iter().take(1).collect()
    }

    /// `owner` — владелец. `origin` — только стрелок снаряда, не приручённый моб.
    fn ownable(&self, uuid: Uuid, origin: bool) -> Vec<Uuid> {
        if !origin && let Some(owner) = self.mob_field(uuid, |m| m.owner) {
            return vec![Uuid::from_u128(owner)];
        }
        if let Some(owner) = self.projectile_owner(uuid) {
            return vec![owner];
        }
        Vec::new()
    }

    fn leasher_of(&self, uuid: Uuid) -> Vec<Uuid> {
        if let Some(id) = self.entity_id_of(uuid)
            && let Some(holder) = self.boat_leasher(id)
        {
            return vec![holder];
        }
        let Some(holder) = self.mob_field(uuid, |m| {
            m.leash.and_then(|l| match l.holder {
                crate::leash::LeashHolder::Entity(uuid) => Some(uuid),
                crate::leash::LeashHolder::Knot(_) => None,
            })
        }) else {
            return Vec::new();
        };
        vec![holder]
    }

    /// `lastHurtByMob` живёт 100 тиков.
    fn attacker_of(&self, uuid: Uuid) -> Option<Uuid> {
        // `LivingEntity.getLastAttacker`: игрок помнит обидчика те же 100 тиков.
        if let Some(l) = self.live.lock().unwrap().get(&uuid) {
            let now = self.game_time();
            return l
                .last_hurt_by
                .filter(|_| now - l.last_hurt_by_at <= 100)
                .map(Uuid::from_u128);
        }
        let who = self.mob_field(uuid, |m| {
            let (who, stamp) = m.last_hurt_by?;
            (m.tick_count.wrapping_sub(stamp) <= 100).then_some(who)
        })?;
        Some(Uuid::from_u128(who))
    }

    fn target_of(&self, uuid: Uuid) -> Option<Uuid> {
        if let Some(target) = self.mob_field(uuid, |m| m.target) {
            return Some(Uuid::from_u128(target));
        }
        let id = self.entity_id_of(uuid)?;
        self.sim()
            .arrows
            .lock()
            .unwrap()
            .get(&id)
            .and_then(|a| a.homing)
    }

    fn projectile_owner(&self, uuid: Uuid) -> Option<Uuid> {
        let id = self.entity_id_of(uuid)?;
        if let Some(owner) = self
            .sim()
            .arrows
            .lock()
            .unwrap()
            .get(&id)
            .and_then(|a| a.owner)
        {
            return Some(owner);
        }
        self.sim().fish.lock().unwrap().get(&id).map(|b| b.owner)
    }

    fn mob_field<T>(
        &self,
        uuid: Uuid,
        read: impl FnOnce(&crate::mobs::Mob) -> Option<T>,
    ) -> Option<T> {
        let id = self.entity_id_of(uuid)?;
        let mobs = self.sim().mobs.lock().unwrap();
        read(&mobs.get(&id)?.mob)
    }

    /// Сетевой id сущности по UUID игрока, селектора или сохранённому UUID моба.
    ///
    /// Нет такой сущности — `None`. Пакет вибрации тогда пишет 0.
    pub fn entity_network_id(&self, uuid: Uuid) -> Option<i32> {
        if let Some(id) = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|player| player.entity_id)
        {
            return Some(id);
        }
        if let Some(id) = self.entity_id_of(uuid) {
            return Some(id);
        }
        self.sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .find(|(_, entry)| entry.mob.uuid == uuid.as_u128())
            .map(|(id, _)| *id)
    }

    /// Сущность с таким UUID в любом мире, начиная с текущего.
    pub(crate) fn target_anywhere(&self, uuid: Uuid) -> Option<Target> {
        let here = self.active_dim();
        std::iter::once(here)
            .chain(self.dims.keys().copied().filter(|&d| d != here))
            .find_map(|dim| {
                crate::play::with_dim(dim, || {
                    let id = self.entity_by_uuid(uuid)?;
                    let list = self.targets_with(true);
                    list.into_iter().find(|t| t.entity_id == id).map(|mut t| {
                        t.away = (dim != here && t.game_mode.is_none()).then_some(dim);
                        t
                    })
                })
            })
    }

    /// `World.getEntity(UUID)`: номер сущности этого мира, кроме игроков.
    pub(crate) fn entity_by_uuid(&self, uuid: Uuid) -> Option<i32> {
        if self.hub.players.lock().unwrap().contains_key(&uuid) {
            return None;
        }
        self.registered_id(uuid)
            .or_else(|| self.entity_network_id(uuid))
            .or_else(|| self.command_target(uuid).map(|t| t.entity_id))
    }

    fn entity_id_of(&self, uuid: Uuid) -> Option<i32> {
        {
            let mobs = self.sim().mobs.lock().unwrap();
            if let Some((&id, _)) = mobs.iter().find(|(id, _)| entity_uuid(**id) == uuid) {
                return Some(id);
            }
        }
        {
            let boats = self.sim().boats.lock().unwrap();
            if let Some((&id, _)) = boats.iter().find(|(id, _)| entity_uuid(**id) == uuid) {
                return Some(id);
            }
        }
        {
            let carts = self.sim().minecarts.lock().unwrap();
            if let Some((&id, _)) = carts.iter().find(|(id, _)| entity_uuid(**id) == uuid) {
                return Some(id);
            }
        }
        {
            let arrows = self.sim().arrows.lock().unwrap();
            if let Some((&id, _)) = arrows.iter().find(|(id, _)| entity_uuid(**id) == uuid) {
                return Some(id);
            }
        }
        {
            let fish = self.sim().fish.lock().unwrap();
            if let Some((&id, _)) = fish.iter().find(|(id, _)| entity_uuid(**id) == uuid) {
                return Some(id);
            }
        }
        self.boat_id_by_native(uuid)
            .or_else(|| self.cart_id_by_native(uuid))
            .or_else(|| {
                // Стойки, рамки, дисплеи: UUID выведен из номера.
                let id = uuid.as_u128().rotate_right(32) as u32 as i32;
                (entity_uuid(id) == uuid && self.plugin_entity(id).is_some()).then_some(id)
            })
    }

    /// Селекторный UUID, который потом находит `command_target`.
    fn command_identity(&self, uuid: Uuid) -> Option<Uuid> {
        if self.hub.players.lock().unwrap().contains_key(&uuid) || self.mob_command_exists(uuid) {
            return Some(uuid);
        }
        if let Some(id) = self.mob_by_saved_uuid(uuid) {
            return Some(id);
        }
        if self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .values()
            .any(|v| v.uuid == uuid)
        {
            return Some(uuid);
        }
        let id = self.entity_id_of(uuid)?;
        let known = self.boat_native_uuid(id).is_some()
            || self.cart_native_uuid(id).is_some()
            || self.sim().arrows.lock().unwrap().contains_key(&id)
            || self.sim().fish.lock().unwrap().contains_key(&id)
            || self.plugin_entity(id).is_some();
        known.then(|| entity_uuid(id))
    }

    fn mob_command_exists(&self, uuid: Uuid) -> bool {
        self.sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .any(|(id, _)| entity_uuid(*id) == uuid)
    }

    fn mob_by_saved_uuid(&self, uuid: Uuid) -> Option<Uuid> {
        self.sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .find(|(_, e)| e.mob.uuid == uuid.as_u128())
            .map(|(id, _)| entity_uuid(*id))
    }

    /// Открывает trigger-счёт и рассылает ноль.
    pub(crate) fn enable_trigger(&self, holder: &str, objective: &str) -> Result<bool, bool> {
        let shown = self.score_holder_name(holder);
        let opened = {
            let mut board = self.scoreboard.lock().unwrap();
            if let Some(shown) = &shown {
                board.apply_auto_name(holder, objective, shown);
            }
            let opened = board.enable_trigger(holder, objective)?;
            opened.then(|| board.value_packet(self.ids.set_score, holder, objective, 0))
        };
        let changed = opened.is_some();
        if let Some(packet) = opened {
            self.send_score(objective, packet);
        }
        Ok(changed)
    }

    /// `/trigger`: закрывает счёт и рассылает новое значение.
    pub(crate) fn pull_trigger(
        &self,
        holder: &str,
        objective: &str,
        value: i32,
        add: bool,
    ) -> Result<i32, bool> {
        let shown = self.score_holder_name(holder);
        let (next, packet) = {
            let mut board = self.scoreboard.lock().unwrap();
            if let Some(shown) = &shown {
                board.apply_auto_name(holder, objective, shown);
            }
            let next = board.pull_trigger(holder, objective, value, add)?;
            let packet = board.value_packet(self.ids.set_score, holder, objective, next);
            (next, packet)
        };
        self.send_score(objective, packet);
        Ok(next)
    }

    /// Всадник `rider` сидит на `vehicle` (`execute on vehicle|passengers`).
    pub fn link_rider(&self, rider: Uuid, vehicle: Uuid) {
        let mut links = self.links.lock().unwrap();
        links.entry(rider).or_default().vehicle = Some(vehicle);
        let passengers = &mut links.entry(vehicle).or_default().passengers;
        if !passengers.contains(&rider) {
            passengers.push(rider);
        }
    }

    fn entity_base(&self, target: &Target) -> Compound {
        let mut root = Compound::new();
        if target.game_mode.is_some() {
            if let Some(nbt) = self.player_nbt(target.uuid) {
                return nbt;
            }
            insert_pose(&mut root, target.pos, target.yaw, target.pitch, 20.0);
            return root;
        }
        {
            let arrows = self.sim().arrows.lock().unwrap();
            if let Some(a) = arrows.get(&target.entity_id) {
                // `saveWithoutId`.
                let mut nbt = self.shot_nbt(target.entity_id, a);
                nbt.remove("id");
                return nbt;
            }
        }
        {
            let fish = self.sim().fish.lock().unwrap();
            if let Some(b) = fish.get(&target.entity_id) {
                let (yaw, pitch) = crate::arrows::rotation(b.vel);
                insert_pos_rot(&mut root, b.pos, yaw, pitch);
                root.insert("Biting".into(), Tag::Byte(i8::from(b.biting)));
                root.insert("TimeUntilLured".into(), Tag::Int(b.time_until_lured));
                root.insert("TimeUntilHooked".into(), Tag::Int(b.time_until_hooked));
                root.insert("Nibble".into(), Tag::Int(b.nibble));
                root.insert("OpenWater".into(), Tag::Byte(i8::from(b.open_water)));
                return root;
            }
        }
        if let Some(nbt) = self.villager_nbt_of(target.entity_id) {
            if let Some((pos, yaw)) = self.villager_at(target.entity_id) {
                insert_pos_rot(&mut root, pos, yaw, 0.0);
            }
            for (key, tag) in nbt {
                if key != "Pos" && key != "Rotation" {
                    root.insert(key, tag);
                }
            }
            return root;
        }
        {
            let boats = self.sim().boats.lock().unwrap();
            if let Some(b) = boats.get(&target.entity_id) {
                insert_pos_rot(&mut root, b.pos, b.yaw, 0.0);
                return root;
            }
        }
        {
            let carts = self.sim().minecarts.lock().unwrap();
            if let Some(e) = carts.get(&target.entity_id) {
                insert_pos_rot(&mut root, e.cart.pos, e.cart.yaw, 0.0);
                Self::write_minecart_command(e, &mut root);
                return root;
            }
        }
        {
            let tnt = self.sim().tnt.lock().unwrap();
            if let Some(t) = tnt.get(&target.entity_id) {
                insert_pos_rot(&mut root, t.pos, 0.0, 0.0);
                return root;
            }
        }
        {
            let orbs = self.sim().orbs.lock().unwrap();
            if let Some(o) = orbs.get(&target.entity_id) {
                insert_pos_rot(&mut root, o.pos, 0.0, 0.0);
                root.insert("Value".into(), Tag::Short(o.value as i16));
                return root;
            }
        }
        {
            let clouds = self.sim().clouds.lock().unwrap();
            if let Some(c) = clouds.get(&target.entity_id) {
                insert_pos_rot(&mut root, c.pos, 0.0, 0.0);
                root.insert("Age".into(), Tag::Int(c.age));
                root.insert("Duration".into(), Tag::Int(c.duration));
                root.insert("WaitTime".into(), Tag::Int(c.wait));
                root.insert("ReapplicationDelay".into(), Tag::Int(c.reapply));
                root.insert("DurationOnUse".into(), Tag::Int(c.duration_on_use));
                root.insert("RadiusOnUse".into(), Tag::Float(c.radius_on_use));
                root.insert("RadiusPerTick".into(), Tag::Float(c.radius_per_tick));
                root.insert("Radius".into(), Tag::Float(c.radius));
                if !c.effects.is_empty() {
                    let list = c
                        .effects
                        .iter()
                        .map(|e| {
                            let mut effect = Compound::new();
                            if let Some(name) = self.effect_name(e.id) {
                                effect.insert("id".into(), Tag::String(name.to_owned()));
                            }
                            effect.insert("amplifier".into(), Tag::Byte(e.amplifier as i8));
                            effect.insert("duration".into(), Tag::Int(e.duration));
                            effect.insert("ambient".into(), Tag::Byte(i8::from(e.ambient)));
                            effect
                                .insert("show_particles".into(), Tag::Byte(i8::from(e.particles)));
                            effect.insert("show_icon".into(), Tag::Byte(i8::from(e.show_icon)));
                            Tag::Compound(effect)
                        })
                        .collect();
                    let mut contents = Compound::new();
                    contents.insert("custom_effects".into(), Tag::List(list));
                    root.insert("potion_contents".into(), Tag::Compound(contents));
                }
                return root;
            }
        }
        {
            let eyes = self.sim().eyes.lock().unwrap();
            if let Some(e) = eyes.get(&target.entity_id) {
                insert_pos_rot(&mut root, e.pos, 0.0, 0.0);
                if let Some(item) = crate::stack_nbt::to_nbt(e.stack, self.item_name(e.stack.item))
                {
                    root.insert("Item".into(), Tag::Compound(item));
                }
                return root;
            }
        }
        if let Some(nbt) = self.fixture_nbt(target.entity_id) {
            return nbt;
        }
        let mobs = self.sim().mobs.lock().unwrap();
        if let Some(entry) = mobs.get(&target.entity_id) {
            // То же, что уходит в файл мира (`Entity.saveWithoutId`).
            root = self.mob_entry_nbt(entry);
        } else {
            root.insert("id".into(), Tag::String(target.name.clone()));
            insert_pose(&mut root, target.pos, target.yaw, target.pitch, 0.0);
            // Предмет на земле: `Item` (`ItemEntity.ITEM`), чтобы `data get`
            // показывал стек.
            let dropped = self.sim().dropped.lock().unwrap();
            if let Some(d) = dropped.get(&target.entity_id)
                && let Some(c) = crate::stack_nbt::to_nbt(d.stack, self.item_name(d.stack.item))
            {
                root.insert("Item".into(), Tag::Compound(c));
            }
        }
        root
    }

    /// `Pos` и `Rotation` у лодки, вагонетки и прочих не-мобов. `Motion` не
    /// трогаем. Без этих тегов — `false`, и командный NBT вагонетки идёт дальше.
    pub(in crate::play) fn apply_data_pose(&self, id: i32, nbt: &Compound) -> bool {
        let pos = list3(nbt.get("Pos"));
        let rot = list2(nbt.get("Rotation"));
        if pos.is_none() && rot.is_none() {
            return false;
        }
        let Some((at, yaw, pitch)) = self.write_loose_pose(id, pos, rot) else {
            return false;
        };
        self.hub.send(
            None,
            chunkwake_protocol::play::entity_position_sync(
                self.ids.entity_position_sync,
                id,
                at,
                yaw,
                pitch,
                true,
            ),
        );
        true
    }

    fn write_loose_pose(
        &self,
        id: i32,
        pos: Option<[f64; 3]>,
        rot: Option<(f32, f32)>,
    ) -> Option<([f64; 3], f32, f32)> {
        {
            let mut arrows = self.sim().arrows.lock().unwrap();
            if let Some(arrow) = arrows.get_mut(&id) {
                if let Some(p) = pos {
                    arrow.pos = p;
                }
                let (yaw, pitch) = arrow.facing();
                return Some((arrow.pos, yaw, pitch));
            }
        }
        {
            let mut fish = self.sim().fish.lock().unwrap();
            if let Some(bobber) = fish.get_mut(&id) {
                if let Some(p) = pos {
                    bobber.pos = p;
                }
                let (yaw, pitch) = rot.unwrap_or((0.0, 0.0));
                return Some((bobber.pos, yaw, pitch));
            }
        }
        {
            let mut boats = self.sim().boats.lock().unwrap();
            if let Some(boat) = boats.get_mut(&id) {
                if let Some(p) = pos {
                    boat.pos = p;
                }
                if let Some((yaw, _)) = rot {
                    boat.yaw = yaw;
                }
                return Some((boat.pos, boat.yaw, 0.0));
            }
        }
        {
            let mut carts = self.sim().minecarts.lock().unwrap();
            if let Some(cart) = carts.get_mut(&id) {
                if let Some(p) = pos {
                    cart.cart.pos = p;
                }
                if let Some((yaw, _)) = rot {
                    cart.cart.yaw = yaw;
                }
                return Some((cart.cart.pos, cart.cart.yaw, 0.0));
            }
        }
        {
            let mut tnt = self.sim().tnt.lock().unwrap();
            if let Some(primed) = tnt.get_mut(&id) {
                if let Some(p) = pos {
                    primed.pos = p;
                }
                let (yaw, pitch) = rot.unwrap_or((0.0, 0.0));
                return Some((primed.pos, yaw, pitch));
            }
        }
        {
            let mut orbs = self.sim().orbs.lock().unwrap();
            if let Some(orb) = orbs.get_mut(&id) {
                if let Some(p) = pos {
                    orb.pos = p;
                }
                let (yaw, pitch) = rot.unwrap_or((0.0, 0.0));
                return Some((orb.pos, yaw, pitch));
            }
        }
        {
            let mut clouds = self.sim().clouds.lock().unwrap();
            if let Some(cloud) = clouds.get_mut(&id) {
                if let Some(p) = pos {
                    cloud.pos = p;
                }
                let (yaw, pitch) = rot.unwrap_or((0.0, 0.0));
                return Some((cloud.pos, yaw, pitch));
            }
        }
        {
            let mut eyes = self.sim().eyes.lock().unwrap();
            if let Some(eye) = eyes.get_mut(&id) {
                if let Some(p) = pos {
                    eye.pos = p;
                }
                let (yaw, pitch) = rot.unwrap_or((0.0, 0.0));
                return Some((eye.pos, yaw, pitch));
            }
        }
        {
            let mut dropped = self.sim().dropped.lock().unwrap();
            if let Some(item) = dropped.get_mut(&id) {
                if let Some(p) = pos {
                    item.pos = p;
                }
                let (yaw, pitch) = rot.unwrap_or((0.0, 0.0));
                return Some((item.pos, yaw, pitch));
            }
        }
        None
    }

    fn apply_entity_fields(&self, target: &Target, nbt: &Compound) {
        if target.game_mode.is_some() {
            if let Some(health) = nbt.get("Health").and_then(super::snbt::number) {
                self.push_control(target.uuid, Control::Health(health as f32));
            }
            if let Some(pos) = list3(nbt.get("Pos")) {
                let (yaw, pitch) = list2(nbt.get("Rotation")).unwrap_or_else(|| {
                    self.live
                        .lock()
                        .unwrap()
                        .get(&target.uuid)
                        .map(|live| (live.yaw, live.pitch))
                        .unwrap_or((target.yaw, target.pitch))
                });
                if let Some(player) = self.hub.players.lock().unwrap().get_mut(&target.uuid) {
                    player.pos = pos;
                    player.yaw = yaw;
                    player.pitch = pitch;
                }
                self.teleport_to(target.uuid, pos, yaw, pitch);
            }
            if let Some(items) = nbt.get("Inventory").and_then(Tag::as_list) {
                for window in player_windows() {
                    self.push_control(target.uuid, Control::Slot(window, None));
                }
                for tag in items {
                    let Some(map) = tag.as_compound() else {
                        continue;
                    };
                    let slot = map.get("Slot").and_then(Tag::as_i64).unwrap_or(0) as i32;
                    let Some(window) = player_slot_to_window(slot) else {
                        continue;
                    };
                    let stack = crate::stack_nbt::from_nbt(map, |name| self.item_id(name));
                    self.push_control(target.uuid, Control::Slot(window, stack));
                }
            }
            return;
        }
        {
            let state = nbt.get("BlockState").and_then(|b| self.state_from_nbt(b));
            let mut blocks = self.sim().falling_blocks.lock().unwrap();
            if let Some(b) = blocks.get_mut(&target.entity_id) {
                b.read_nbt(nbt);
                b.pos = list3(nbt.get("Pos")).unwrap_or(b.pos);
                b.vel = list3(nbt.get("Motion")).unwrap_or(b.vel);
                b.state = state.unwrap_or(b.state);
                return;
            }
        }
        // Житель живёт отдельно от `mobs`: применяем NBT к его состоянию.
        if self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .contains_key(&target.entity_id)
        {
            self.store_villager_nbt(target.entity_id, nbt);
            return;
        }
        // Лодка, вагонетка и прочие не-мобы: `Pos`/`Rotation` уже читаются,
        // но без записи `data merge` оставлял старую точку.
        if self.patch_fixture(target.entity_id, nbt) {
            return;
        }
        let posed = self.apply_data_pose(target.entity_id, nbt);
        if self.apply_minecart_data(target.entity_id, nbt) || posed {
            return;
        }
        let changed: Vec<(u8, chunkwake_protocol::inventory::Slot)> = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(entry) = mobs.get_mut(&target.entity_id) else {
                return;
            };
            if let Some(pos) = list3(nbt.get("Pos")) {
                entry.mob.pos = pos;
                if let Some((yaw, pitch)) = list2(nbt.get("Rotation")) {
                    entry.mob.yaw = yaw;
                    entry.mob.pitch = pitch;
                }
            }
            // `EntityEquipment`/`DropChances` и прочие поля — как при загрузке
            // сущности; клиентам уходит `set_equipment`.
            self.apply_mob_nbt(&mut entry.mob, nbt)
        };
        if !changed.is_empty() {
            self.hub.send_about(
                target.entity_id,
                chunkwake_protocol::play::set_equipment(
                    self.ids.set_equipment,
                    target.entity_id,
                    &changed,
                ),
            );
        }
    }

    /// Значение счёта для `/execute if score`.
    pub fn score(&self, holder: &str, objective: &str) -> Option<i32> {
        self.scoreboard.lock().unwrap().get(holder, objective)
    }

    /// Есть ли цель счёта (`/execute store`, `/scoreboard modify`).
    pub fn has_objective(&self, name: &str) -> bool {
        self.scoreboard
            .lock()
            .unwrap()
            .objectives
            .contains_key(name)
    }

    /// Подпись и способ рисования цели; пакет уходит всем.
    pub(crate) fn modify_objective(
        &self,
        name: &str,
        display: Option<serde_json::Value>,
        render: Option<i32>,
    ) -> bool {
        let updated = {
            let mut board = self.scoreboard.lock().unwrap();
            if !board.modify(name, display, render) {
                return false;
            }
            board.objectives.get(name).map(|objective| {
                (
                    objective.display_name.clone(),
                    objective.render_type,
                    objective.number_format.clone(),
                )
            })
        };
        let Some((display, render, format)) = updated else {
            return false;
        };
        self.send_objective(name, 2, &display, render, format.as_ref());
        true
    }

    /// Формат числа цели. `None` — формат сброшен.
    pub(crate) fn set_objective_format(
        &self,
        name: &str,
        format: Option<chunkwake_protocol::play::NumberFormat>,
    ) -> bool {
        let updated = {
            let mut board = self.scoreboard.lock().unwrap();
            if !board.set_format(name, format) {
                return false;
            }
            board.objectives.get(name).map(|objective| {
                (
                    objective.display_name.clone(),
                    objective.render_type,
                    objective.number_format.clone(),
                )
            })
        };
        let Some((display, render, format)) = updated else {
            return false;
        };
        self.send_objective(name, 2, &display, render, format.as_ref());
        true
    }

    /// Формат одного счёта. Если значение уже есть, оно уходит заново с форматом.
    pub(crate) fn set_score_format(
        &self,
        holder: &str,
        objective: &str,
        format: Option<chunkwake_protocol::play::NumberFormat>,
    ) -> bool {
        let packet = {
            let mut board = self.scoreboard.lock().unwrap();
            if !board.set_score_format(holder, objective, format) {
                return false;
            }
            board
                .get(holder, objective)
                .map(|value| board.value_packet(self.ids.set_score, holder, objective, value))
        };
        if let Some(packet) = packet {
            self.send_score(objective, packet);
        }
        true
    }

    /// Подпись одного счёта. `None` сбрасывает. Если значения ещё нет, ставится 0.
    pub(crate) fn set_score_name(
        &self,
        holder: &str,
        objective: &str,
        name: Option<serde_json::Value>,
    ) -> bool {
        let packet = {
            let mut board = self.scoreboard.lock().unwrap();
            if !board.set_score_name(holder, objective, name) {
                return false;
            }
            board
                .get(holder, objective)
                .map(|value| board.value_packet(self.ids.set_score, holder, objective, value))
        };
        if let Some(packet) = packet {
            self.send_score(objective, packet);
        }
        true
    }

    /// Подпись счёта для тестов.
    pub fn score_display_name(&self, holder: &str, objective: &str) -> Option<serde_json::Value> {
        self.scoreboard
            .lock()
            .unwrap()
            .custom_names
            .get(&(holder.to_owned(), objective.to_owned()))
            .cloned()
    }

    /// Подпись цели для текста команды.
    pub(crate) fn objective_display_name(&self, name: &str) -> Option<serde_json::Value> {
        self.scoreboard
            .lock()
            .unwrap()
            .objectives
            .get(name)
            .map(|objective| objective.display_name.clone())
    }

    /// `displayAutoUpdate`. `None` — цели нет, `Some(false)` — значение уже такое.
    pub(crate) fn set_display_auto_update(&self, name: &str, value: bool) -> Option<bool> {
        let changed = {
            let mut board = self.scoreboard.lock().unwrap();
            board.set_display_auto_update(name, value)?
        };
        if changed {
            let snapshot = self
                .scoreboard
                .lock()
                .unwrap()
                .objectives
                .get(name)
                .map(|o| {
                    (
                        o.display_name.clone(),
                        o.render_type,
                        o.number_format.clone(),
                    )
                });
            if let Some((display, render, format)) = snapshot {
                self.send_objective(name, 2, &display, render, format.as_ref());
            }
        }
        Some(changed)
    }

    /// Имя онлайн-игрока для `displayAutoUpdate`. У текстового держателя его нет.
    fn score_holder_name(&self, holder: &str) -> Option<serde_json::Value> {
        let online = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .any(|player| player.entry.name == holder);
        if !online {
            return None;
        }
        Some(
            self.teams
                .lock()
                .unwrap()
                .formatted_member(holder)
                .unwrap_or_else(|| serde_json::json!({"text": holder})),
        )
    }

    /// Формат цели для тестов.
    pub fn objective_format(&self, name: &str) -> Option<chunkwake_protocol::play::NumberFormat> {
        self.scoreboard
            .lock()
            .unwrap()
            .objectives
            .get(name)
            .and_then(|objective| objective.number_format.clone())
    }

    /// Формат отдельного счёта для тестов.
    pub fn score_format(
        &self,
        holder: &str,
        objective: &str,
    ) -> Option<chunkwake_protocol::play::NumberFormat> {
        self.scoreboard
            .lock()
            .unwrap()
            .score_formats
            .get(&(holder.to_owned(), objective.to_owned()))
            .cloned()
    }

    /// Пакет о показанной цели; о скрытых клиент не знает.
    fn send_objective(
        &self,
        name: &str,
        mode: u8,
        display: &serde_json::Value,
        render: i32,
        format: Option<&chunkwake_protocol::play::NumberFormat>,
    ) {
        if !self.scoreboard.lock().unwrap().is_tracked(name) {
            return;
        }
        self.send_main_board(chunkwake_protocol::play::set_objective(
            self.ids.set_objective,
            name,
            mode,
            display,
            render,
            format,
        ));
    }

    /// Пакет о счёте, если цель показана.
    fn send_score(&self, objective: &str, packet: Vec<u8>) {
        if self.scoreboard.lock().unwrap().is_tracked(objective) {
            self.send_main_board(packet);
        }
    }

    /// Заливает область по правилам `/fill`; возвращает число изменённых блоков.
    ///
    /// `filter` — предикат `replace <filter>`.
    pub(crate) fn fill_region(
        &self,
        from: [i32; 3],
        to: [i32; 3],
        state: u32,
        mode: super::world::FillMode,
        filter: Option<&super::block_predicate::BlockPredicate<'_>>,
    ) -> i64 {
        use super::world::FillMode;
        let (x1, x2) = (from[0].min(to[0]), from[0].max(to[0]));
        let (y1, y2) = (from[1].min(to[1]), from[1].max(to[1]));
        let (z1, z2) = (from[2].min(to[2]), from[2].max(to[2]));
        let air = self
            .survival
            .block_defaults
            .get("minecraft:air")
            .copied()
            .unwrap_or(state);
        // Пачка целиком, как `FillCommand`: блоки ставятся без обновлений,
        // свет и последствия — после записи всей области. По одному блоку
        // жидкость или огонь успевали среагировать посреди заливки.
        let mut list = Vec::new();
        for z in z1..=z2 {
            for y in y1..=y2 {
                for x in x1..=x2 {
                    let position = [x, y, z];
                    let current = self.block(position);
                    if let Some(filter) = filter {
                        let Some(state_id) = current else { continue };
                        if !filter.matches(position, state_id) {
                            continue;
                        }
                    }
                    let edge = x == x1 || x == x2 || y == y1 || y == y2 || z == z1 || z == z2;
                    let place = match mode {
                        FillMode::Replace | FillMode::Destroy | FillMode::Strict => true,
                        // `keep` не трогает непустые блоки, `outline` — только рамку,
                        // `hollow` — рамку и воздух внутри (`FillCommand.Mode`, `HOLLOW_CORE`).
                        FillMode::Keep => {
                            current.is_none_or(|s| self.state_name(s).ends_with(":air"))
                        }
                        FillMode::Outline => edge,
                        FillMode::Hollow => true,
                    };
                    if !place {
                        continue;
                    }
                    if mode == FillMode::Destroy
                        && current.is_some_and(|s| !self.state_name(s).ends_with(":air"))
                    {
                        self.break_drops(position);
                    }
                    let target = match mode {
                        FillMode::Hollow if !edge => air,
                        _ => state,
                    };
                    list.push((position, target));
                }
            }
        }
        // Соседи всех сменившихся клеток без повторов. Раньше — `HashSet` на
        // SipHash: на `/fill` в 16 тыс. блоков это 115 тыс. вставок и четверть
        // всей команды, а порядок обхода был случайным от запуска к запуску.
        let mut origins: Vec<[i32; 3]> = Vec::new();
        let mut changed = 0;
        let olds = self.set_blocks(&list);
        // `onPlace` всех клеток идёт раньше обновлений соседей: от этого
        // зависит очередь тиков жидкости.
        for (&(position, target), old) in list.iter().zip(&olds) {
            if mode != FillMode::Strict && old.is_some_and(|old| old != target) {
                self.wake_fluid(position, 6);
            }
        }
        for (&(position, target), old) in list.iter().zip(olds) {
            if old.is_some_and(|old| old != target) {
                changed += 1;
                // `strict` ставит блоки как есть: ни `onPlace`, ни соседей.
                if mode == FillMode::Strict {
                    continue;
                }
                self.wake_into(&mut origins, position, old.unwrap_or(target));
                if self.settles(target) {
                    origins.extend(self.settle_block(position));
                }
            }
        }
        if !origins.is_empty() {
            self.redstone_update(&origins);
        }
        changed
    }

    /// Копирует область `/clone`. `Ok` — сколько блоков сменилось.
    pub(crate) fn clone_blocks(
        &self,
        begin: [i32; 3],
        end: [i32; 3],
        dest: [i32; 3],
        mask: super::world::CloneMask<'_>,
        mode: super::world::CloneMode,
        strict: bool,
    ) -> Result<i64, super::world::CloneError> {
        use super::world::{CloneError, CloneMask, CloneMode};
        let source_min = [
            begin[0].min(end[0]),
            begin[1].min(end[1]),
            begin[2].min(end[2]),
        ];
        let source_max = [
            begin[0].max(end[0]),
            begin[1].max(end[1]),
            begin[2].max(end[2]),
        ];
        let span = [
            source_max[0] - source_min[0],
            source_max[1] - source_min[1],
            source_max[2] - source_min[2],
        ];
        let dest_max = [dest[0] + span[0], dest[1] + span[1], dest[2] + span[2]];
        if !self.in_world(source_min)
            || !self.in_world(source_max)
            || !self.in_world(dest)
            || !self.in_world(dest_max)
        {
            return Err(CloneError::OutOfBounds);
        }
        if mode == CloneMode::Normal && boxes_overlap(source_min, source_max, dest, dest_max) {
            return Err(CloneError::Overlap);
        }
        let volume = (i64::from(span[0]) + 1) * (i64::from(span[1]) + 1) * (i64::from(span[2]) + 1);
        let limit = self.rule_number("max_block_modifications").max(0);
        if volume > limit {
            return Err(CloneError::TooBig { limit, volume });
        }
        if !self.box_resident(source_min, source_max) || !self.box_resident(dest, dest_max) {
            return Err(CloneError::Unloaded);
        }
        let mut samples = Vec::new();
        for z in source_min[2]..=source_max[2] {
            for y in source_min[1]..=source_max[1] {
                for x in source_min[0]..=source_max[0] {
                    let from = [x, y, z];
                    let Some(state) = self.block(from) else {
                        return Err(CloneError::Unloaded);
                    };
                    let name = self.state_name(state);
                    let keep = match mask {
                        CloneMask::Replace => true,
                        CloneMask::Masked => !is_air_name(name),
                        CloneMask::Filtered(filter) => filter.matches(from, state),
                    };
                    if !keep {
                        continue;
                    }
                    let at = [
                        dest[0] + (x - source_min[0]),
                        dest[1] + (y - source_min[1]),
                        dest[2] + (z - source_min[2]),
                    ];
                    samples.push((from, at, state, self.block_entity(from)));
                }
            }
        }
        let air = self
            .survival
            .block_defaults
            .get("minecraft:air")
            .copied()
            .unwrap_or(0);
        if mode == CloneMode::Move {
            let dest_cells: HashSet<[i32; 3]> = samples.iter().map(|(_, at, _, _)| *at).collect();
            for z in source_min[2]..=source_max[2] {
                for y in source_min[1]..=source_max[1] {
                    for x in source_min[0]..=source_max[0] {
                        let from = [x, y, z];
                        if dest_cells.contains(&from) {
                            continue;
                        }
                        self.set_block(from, air);
                        self.set_block_entity(from, None);
                    }
                }
            }
        }
        let mut changed = 0i64;
        let mut origins: Vec<[i32; 3]> = Vec::new();
        for (_, at, state, be) in &samples {
            if self.set_block(*at, *state).is_some_and(|old| old != *state) {
                changed += 1;
                origins.push(*at);
            }
            self.set_block_entity(*at, be.clone());
        }
        dedup_positions(&mut origins);
        if !strict && !origins.is_empty() {
            self.redstone_update(&origins);
        }
        if changed == 0 {
            Err(CloneError::Failed)
        } else {
            Ok(changed)
        }
    }

    /// Биом каждого блока ящика. `Ok(0)` — ни один не изменился.
    pub(crate) fn fill_biomes(
        &self,
        from: [i32; 3],
        to: [i32; 3],
        biome: u32,
        filter: Option<&std::collections::HashSet<u32>>,
    ) -> Result<i32, &'static str> {
        let (count, packets) = self.write_biomes(from, to, biome, filter)?;
        if count == 0 {
            return Ok(0);
        }
        let view: Vec<(i32, i32, &[u8])> = packets
            .iter()
            .map(|(x, z, data)| (*x, *z, data.as_slice()))
            .collect();
        self.broadcast_packet(chunkwake_protocol::play::chunks_biomes(
            self.ids.chunks_biomes,
            &view,
        ));
        Ok(count)
    }

    /// Записывает биомы: сколько клеток сменилось и биомы задетых чанков.
    #[allow(clippy::type_complexity)]
    pub(crate) fn write_biomes(
        &self,
        from: [i32; 3],
        to: [i32; 3],
        biome: u32,
        filter: Option<&std::collections::HashSet<u32>>,
    ) -> Result<(i32, Vec<(i32, i32, Vec<u8>)>), &'static str> {
        let min = [from[0].min(to[0]), from[1].min(to[1]), from[2].min(to[2])];
        let max = [from[0].max(to[0]), from[1].max(to[1]), from[2].max(to[2])];
        if !self.box_resident(min, max) {
            return Err("argument.pos.unloaded");
        }
        let min_y = self.min_y();
        let mut changed = std::collections::HashSet::new();
        let mut count = 0i32;
        {
            let mut world = self.dim_state().edited.write().unwrap();
            for (cx, cz) in (min[0] >> 4..=max[0] >> 4)
                .flat_map(|cx| (min[2] >> 4..=max[2] >> 4).map(move |cz| (cx, cz)))
            {
                let Some((column, rev)) = world.get_mut(&(cx, cz)) else {
                    return Err("argument.pos.unloaded");
                };
                let span = |lo: i32, hi: i32, at: i32| {
                    (lo - at * 16).max(0) as usize..=(hi - at * 16).min(15) as usize
                };
                let before = count;
                for (i, section) in column.sections.iter_mut().enumerate() {
                    let bottom = min_y + i as i32 * 16;
                    let (lo, hi) = ((min[1] - bottom).max(0), (max[1] - bottom).min(15));
                    if lo > hi {
                        continue;
                    }
                    let start = count;
                    for y in lo as usize..=hi as usize {
                        for z in span(min[2], max[2], cz) {
                            for x in span(min[0], max[0], cx) {
                                let cell = (y * 16 + z) * 16 + x;
                                let old = section.biome.get(cell);
                                if old != biome && filter.is_none_or(|ids| ids.contains(&old)) {
                                    section.biome.set(cell, biome);
                                    count += 1;
                                }
                            }
                        }
                    }
                    if count != start {
                        section.biome.compact();
                    }
                }
                if count != before {
                    *rev += 1;
                    changed.insert((cx, cz));
                }
            }
        }
        if count == 0 {
            return Ok((0, Vec::new()));
        }
        let packets = {
            let world = self.dim_state().edited.read().unwrap();
            let mut frames = self.dim_state().chunk_frames.lock().unwrap();
            let mut dirty = self.dim_state().dirty.lock().unwrap();
            let mut parts = Vec::new();
            for chunk in changed {
                dirty.insert(chunk);
                frames.remove(&chunk);
                if let Some((column, _)) = world.get(&chunk) {
                    parts.push((chunk.0, chunk.1, column.encode_biomes()));
                }
            }
            parts
        };
        Ok((count, packets))
    }

    fn box_resident(&self, min: [i32; 3], max: [i32; 3]) -> bool {
        let (x1, x2) = (min[0] >> 4, max[0] >> 4);
        let (z1, z2) = (min[2] >> 4, max[2] >> 4);
        for x in x1..=x2 {
            for z in z1..=z2 {
                if !self.chunk_resident(x << 4, z << 4) {
                    return false;
                }
            }
        }
        true
    }

    /// Это измерение сервера. Других миров нет.
    pub(crate) fn is_current_dimension(&self, name: &str) -> bool {
        let name = super::args::resource_name(name);
        name == self.login.spawn.dimension
    }

    /// Текущая граница и пакеты её изменения.
    pub(crate) fn border_now(&self) -> i64 {
        self.game_time.load(Ordering::Relaxed)
    }

    pub(crate) fn broadcast_border_size(&self, size: f64) {
        self.hub.send_in(
            self.active_dimension(),
            chunkwake_protocol::play::set_border_size(self.ids.set_border_size, size),
        );
    }

    pub(crate) fn broadcast_border_lerp(&self, from: f64, to: f64, ticks: i64) {
        self.hub.send_in(
            self.active_dimension(),
            chunkwake_protocol::play::set_border_lerp_size(
                self.ids.set_border_lerp_size,
                from,
                to,
                ticks,
            ),
        );
    }

    pub(crate) fn broadcast_border_center(&self, x: f64, z: f64) {
        self.hub.send_in(
            self.active_dimension(),
            chunkwake_protocol::play::set_border_center(self.ids.set_border_center, x, z),
        );
    }

    pub(crate) fn broadcast_border_warning(&self, blocks: Option<i32>, time: Option<i32>) {
        if let Some(blocks) = blocks {
            self.hub.send_in(
                self.active_dimension(),
                chunkwake_protocol::play::set_border_warning_distance(
                    self.ids.set_border_warning_distance,
                    blocks,
                ),
            );
        }
        if let Some(time) = time {
            self.hub.send_in(
                self.active_dimension(),
                chunkwake_protocol::play::set_border_warning_delay(
                    self.ids.set_border_warning_delay,
                    time,
                ),
            );
        }
    }

    /// Число из диапазона `/random`. Именованная последовательность — `RandomSequence`.
    pub(crate) fn random_int(&self, sequence: Option<&str>, lo: i32, hi: i32) -> i32 {
        let span = (i64::from(hi) - i64::from(lo) + 1) as i32;
        let picked = match sequence {
            Some(name) => {
                let mut map = self.random_seq.lock().unwrap();
                let rng = map.entry(name.to_owned()).or_insert_with(|| {
                    chunkwake_worldgen::random::Xoroshiro::from_seed(sequence_salt(
                        self.seed, name, 0, true, true,
                    ))
                });
                rng.next_int_bound(span)
            }
            None => {
                let mut rng = chunkwake_worldgen::random::Xoroshiro::from_seed(rand::random());
                rng.next_int_bound(span)
            }
        };
        lo + picked
    }

    /// Сбрасывает одну последовательность или все.
    pub(crate) fn reset_random(
        &self,
        name: Option<&str>,
        salt: i64,
        include_world: bool,
        include_id: bool,
    ) {
        let mut map = self.random_seq.lock().unwrap();
        match name {
            None => map.clear(),
            Some(name) => {
                map.insert(
                    name.to_owned(),
                    chunkwake_worldgen::random::Xoroshiro::from_seed(sequence_salt(
                        self.seed,
                        name,
                        salt,
                        include_world,
                        include_id,
                    )),
                );
            }
        }
    }

    /// Отправляет готовый пакет всем (`/say`).
    pub(crate) fn broadcast_packet(&self, packet: Vec<u8>) {
        self.hub.send(None, packet);
    }

    /// Рассылает точку возрождения мира (`/setworldspawn`).
    ///
    /// Карта Xaero и точка возрождения на клиенте берут её из
    /// `set_default_spawn_position`, а не из `login`: без рассылки команда
    /// меняла только сервер.
    pub(crate) fn broadcast_world_spawn(&self) {
        let dim = self.active_dim();
        let look = self.vars.world_spawn_look(dim.key());
        let here = self.spawn_point();
        let pos = [
            here[0].floor() as i32,
            here[1].floor() as i32,
            here[2].floor() as i32,
        ];
        self.hub.send_in(
            dim,
            chunkwake_protocol::play::set_default_spawn_position(
                self.ids.set_default_spawn_position,
                dim.key(),
                pos,
                look.0,
                look.1,
            ),
        );
    }

    /// Выбрасывает предмет в мир (`/loot spawn`): тот же путь, что у дропа блока.
    pub(crate) fn drop_in_world(
        &self,
        from: [f64; 3],
        stack: chunkwake_protocol::inventory::Stack,
    ) {
        self.drop_item(from, [0.0, 0.2, 0.0], stack, std::time::Duration::ZERO);
    }

    /// Названный звук одному игроку (`/playsound`): по имени, как
    /// `Holder.direct(SoundEvent.createVariableRangeEvent)`.
    ///
    /// `source` — категория: `master` = 0, `music` = 1, ….
    pub(crate) fn play_named_sound_from(
        &self,
        name: &str,
        uuid: Uuid,
        pos: [f64; 3],
        volume: f32,
        pitch: f32,
        source: i32,
    ) -> bool {
        self.send_to(
            uuid,
            chunkwake_protocol::play::sound_named(
                self.ids.sound,
                name,
                source,
                pos,
                volume,
                pitch,
                rand::random(),
            ),
        );
        true
    }

    /// Останавливает звуки у игрока (`/stopsound`).
    ///
    /// `name == None` — все звуки категории. `source == None` — категория не задана.
    pub(crate) fn stop_sound(&self, uuid: Uuid, name: Option<&str>, source: Option<i32>) {
        self.send_to(
            uuid,
            chunkwake_protocol::play::stop_sound(self.ids.stop_sound, name, source),
        );
    }

    /// Заголовок или подзаголовок (`/title`).
    pub(crate) fn send_title(&self, uuid: Uuid, part: &str, component: serde_json::Value) {
        let id = match part {
            "title" => self.ids.set_title_text,
            "subtitle" => self.ids.set_subtitle_text,
            _ => self.ids.set_action_bar_text,
        };
        self.send_to(
            uuid,
            chunkwake_protocol::play::plain_component_packet(id, &component),
        );
    }

    /// Тайминги заголовка (`/title … times`).
    pub(crate) fn send_title_animation(&self, uuid: Uuid, fade_in: i32, stay: i32, fade_out: i32) {
        self.send_to(
            uuid,
            chunkwake_protocol::play::titles_animation(
                self.ids.set_titles_animation,
                fade_in,
                stay,
                fade_out,
            ),
        );
    }

    /// Сброс заголовка (`/title … clear|reset`).
    pub(crate) fn send_clear_titles(&self, uuid: Uuid, reset: bool) {
        self.send_to(
            uuid,
            chunkwake_protocol::play::clear_titles(self.ids.clear_titles, reset),
        );
    }

    /// Все держатели счёта во всех целях.
    pub(crate) fn objective_holders(&self) -> Vec<String> {
        let board = self.scoreboard.lock().unwrap();
        let mut out: Vec<String> = board
            .scores
            .values()
            .flat_map(|m| m.keys().cloned())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Цели счёта по имени.
    pub(crate) fn objective_names(&self) -> Vec<String> {
        self.scoreboard
            .lock()
            .unwrap()
            .objectives
            .keys()
            .cloned()
            .collect()
    }

    /// Добавляет цель счёта. Клиент узнаёт о ней, когда её покажут в слоте.
    pub(crate) fn add_objective(&self, objective: super::scoreboard::Objective) -> bool {
        self.scoreboard.lock().unwrap().add_objective(objective)
    }

    /// Убирает цель счёта; показанную — и у клиентов.
    pub(crate) fn remove_objective(&self, name: &str) -> bool {
        let mut removed = false;
        self.edit_display(|board| removed = board.remove_objective(name));
        removed
    }

    /// Ставит или снимает счёт; о показанной цели пакет уходит всем.
    pub(crate) fn set_score(&self, holder: &str, objective: &str, value: Option<i32>) -> bool {
        let shown = value.and_then(|_| self.score_holder_name(holder));
        let packet = {
            let mut board = self.scoreboard.lock().unwrap();
            if let Some(shown) = &shown {
                board.apply_auto_name(holder, objective, shown);
            }
            if !board.set(holder, objective, value) {
                return false;
            }
            match value {
                Some(value) => board.value_packet(self.ids.set_score, holder, objective, value),
                None => chunkwake_protocol::play::reset_score(
                    self.ids.reset_score,
                    holder,
                    Some(objective),
                ),
            }
        };
        self.send_score(objective, packet);
        true
    }

    /// Снимает все счета держателя во всех целях (`/scoreboard players reset
    /// <targets>`), рассылая `reset_score` по каждой существующей цели.
    pub(crate) fn reset_holder_scores(&self, holder: &str) -> bool {
        let objectives: Vec<String> = {
            let board = self.scoreboard.lock().unwrap();
            board
                .scores
                .iter()
                .filter(|(_, scores)| scores.contains_key(holder))
                .map(|(objective, _)| objective.clone())
                .collect()
        };
        let mut changed = false;
        for objective in objectives {
            changed |= self.set_score(holder, &objective, None);
        }
        changed
    }

    /// Счёт держателя по всем целям (`/scoreboard players list`).
    pub(crate) fn score_list(&self, holder: &str) -> Vec<(String, i32)> {
        let board = self.scoreboard.lock().unwrap();
        let mut out: Vec<(String, i32)> = board
            .scores
            .iter()
            .filter_map(|(objective, m)| m.get(holder).map(|v| (objective.clone(), *v)))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Показывает цель в слоте (`/scoreboard objectives setdisplay`).
    pub(crate) fn set_objective_display(&self, slot: &str, objective: &str) -> bool {
        if !self.has_objective(objective) {
            return false;
        }
        self.edit_display(|board| {
            board.display.insert(slot.to_owned(), objective.to_owned());
        });
        true
    }

    /// `Objective.getRenderType`: 0 — числа, 1 — сердца.
    pub(crate) fn objective_render_type(&self, name: &str) -> Option<i32> {
        let board = self.scoreboard.lock().unwrap();
        board.objectives.get(name).map(|o| o.render_type)
    }

    /// Цель, показанная в слоте.
    pub(crate) fn displayed_objective(&self, slot: &str) -> Option<String> {
        self.scoreboard.lock().unwrap().display.get(slot).cloned()
    }

    /// Снимает цель со слота (`Scoreboard.clearSlot`); клиенту уходит пустое имя.
    pub(crate) fn clear_objective_display(&self, slot: &str) -> bool {
        let mut removed = false;
        self.edit_display(|board| removed = board.display.remove(slot).is_some());
        removed
    }

    /// Запрос плагина к scoreboard (`sb …`): строки с полями через табуляцию.
    ///
    /// Счёт живёт в мире и общий для всех измерений, поэтому вызов не зависит
    /// от `@<измерение>`. Пустой ответ — операции нет или объект не найден;
    /// `1`/`0` — результат изменения. Табуляция выбрана потому, что держатель
    /// счёта и JSON-компонент могут содержать пробелы.
    pub(crate) fn scoreboard_request(&self, line: &str) -> String {
        use super::scoreboard::{Criterion, Objective};
        use chunkwake_protocol::play::NumberFormat;

        fn format_value(kind: &str, payload: &str) -> Option<Option<NumberFormat>> {
            Some(match kind {
                "" => None,
                "blank" => Some(NumberFormat::Blank),
                "fixed" => Some(NumberFormat::Fixed(
                    serde_json::from_str(payload).unwrap_or_else(|_| json!({ "text": payload })),
                )),
                "styled" => Some(NumberFormat::Styled(
                    serde_json::from_str(payload).unwrap_or_else(|_| json!({})),
                )),
                _ => return None,
            })
        }

        let mut fields = line.split('\t');
        let Some(kind) = fields.next() else {
            return String::new();
        };
        match kind {
            "objectives" => {
                let board = self.scoreboard.lock().unwrap();
                let mut out = String::new();
                for objective in board.objectives.values() {
                    let display = serde_json::to_string(&objective.display_name)
                        .unwrap_or_else(|_| "{\"text\":\"\"}".to_owned());
                    let line = format!(
                        "{}\t{}\t{}\t{}\n",
                        objective.name, objective.criteria, objective.render_type, display
                    );
                    // Буфер моста — 8 КиБ; лучше отдать меньше целей, чем
                    // обрезать строку JSON посередине.
                    if out.len() + line.len() > 7800 {
                        break;
                    }
                    out.push_str(&line);
                }
                out
            }
            "display" => match fields.next() {
                Some("list") => {
                    let board = self.scoreboard.lock().unwrap();
                    board
                        .display
                        .iter()
                        .map(|(slot, objective)| format!("{slot}\t{objective}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                }
                Some("set") => {
                    let (Some(slot), Some(objective)) = (fields.next(), fields.next()) else {
                        return "0".into();
                    };
                    u8::from(self.set_objective_display(slot, objective)).to_string()
                }
                Some("clear") => {
                    let Some(slot) = fields.next() else {
                        return "0".into();
                    };
                    u8::from(self.clear_objective_display(slot)).to_string()
                }
                _ => String::new(),
            },
            "objective" => match fields.next() {
                Some("add") => {
                    let (Some(name), Some(criteria), Some(render), Some(display)) =
                        (fields.next(), fields.next(), fields.next(), fields.next())
                    else {
                        return "0".into();
                    };
                    let display = serde_json::from_str(display)
                        .unwrap_or_else(|_| json!({ "text": display }));
                    let render_type = render.parse::<i32>().unwrap_or(0);
                    let criterion = Criterion::parse(criteria).unwrap_or(Criterion::Other);
                    let criteria = criteria
                        .strip_prefix("minecraft:")
                        .unwrap_or(criteria)
                        .to_owned();
                    let added = self.add_objective(Objective {
                        name: name.to_owned(),
                        display_name: display,
                        criterion,
                        criteria,
                        render_type,
                        number_format: None,
                        display_auto_update: false,
                    });
                    u8::from(added).to_string()
                }
                Some("remove") => {
                    let Some(name) = fields.next() else {
                        return "0".into();
                    };
                    u8::from(self.remove_objective(name)).to_string()
                }
                Some("display") => {
                    let (Some(name), Some(display)) = (fields.next(), fields.next()) else {
                        return "0".into();
                    };
                    let display = serde_json::from_str(display)
                        .unwrap_or_else(|_| json!({ "text": display }));
                    u8::from(self.modify_objective(name, Some(display), None)).to_string()
                }
                Some("render") => {
                    let (Some(name), Some(render)) = (fields.next(), fields.next()) else {
                        return "0".into();
                    };
                    let Ok(render) = render.parse::<i32>() else {
                        return "0".into();
                    };
                    u8::from(self.modify_objective(name, None, Some(render))).to_string()
                }
                Some("format") => {
                    let Some(name) = fields.next() else {
                        return "0".into();
                    };
                    let kind = fields.next().unwrap_or("");
                    let payload = fields.next().unwrap_or("");
                    let Some(format) = format_value(kind, payload) else {
                        return "0".into();
                    };
                    u8::from(self.set_objective_format(name, format)).to_string()
                }
                _ => String::new(),
            },
            "score" => match fields.next() {
                Some("get") => {
                    let (Some(holder), Some(objective)) = (fields.next(), fields.next()) else {
                        return String::new();
                    };
                    self.score(holder, objective)
                        .map(|value| value.to_string())
                        .unwrap_or_default()
                }
                Some("set") => {
                    let (Some(holder), Some(objective), Some(value)) =
                        (fields.next(), fields.next(), fields.next())
                    else {
                        return "0".into();
                    };
                    let Ok(value) = value.parse::<i32>() else {
                        return "0".into();
                    };
                    u8::from(self.set_score(holder, objective, Some(value))).to_string()
                }
                Some("reset") => {
                    let (Some(holder), Some(objective)) = (fields.next(), fields.next()) else {
                        return "0".into();
                    };
                    u8::from(self.set_score(holder, objective, None)).to_string()
                }
                Some("clear") => {
                    let Some(holder) = fields.next() else {
                        return "0".into();
                    };
                    let scores = self.score_list(holder);
                    let mut changed = 0;
                    for (objective, _) in scores {
                        if self.set_score(holder, &objective, None) {
                            changed += 1;
                        }
                    }
                    changed.to_string()
                }
                Some("format") => {
                    let (Some(holder), Some(objective), Some(kind)) =
                        (fields.next(), fields.next(), fields.next())
                    else {
                        return "0".into();
                    };
                    let payload = fields.next().unwrap_or("");
                    let Some(format) = format_value(kind, payload) else {
                        return "0".into();
                    };
                    u8::from(self.set_score_format(holder, objective, format)).to_string()
                }
                Some("name") => {
                    let (Some(holder), Some(objective)) = (fields.next(), fields.next()) else {
                        return "0".into();
                    };
                    let name = fields
                        .next()
                        .filter(|json| !json.is_empty())
                        .and_then(|json| serde_json::from_str(json).ok());
                    u8::from(self.set_score_name(holder, objective, name)).to_string()
                }
                _ => String::new(),
            },
            "scores" => {
                let Some(holder) = fields.next() else {
                    return String::new();
                };
                self.score_list(holder)
                    .into_iter()
                    .map(|(objective, value)| format!("{objective}\t{value}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            "holders" => {
                let Some(objective) = fields.next() else {
                    return String::new();
                };
                let board = self.scoreboard.lock().unwrap();
                board
                    .scores
                    .get(objective)
                    .map(|scores| scores.keys().cloned().collect::<Vec<_>>().join("\n"))
                    .unwrap_or_default()
            }
            "entries" => {
                let board = self.scoreboard.lock().unwrap();
                let mut entries: Vec<String> = board
                    .scores
                    .values()
                    .flat_map(|scores| scores.keys().cloned())
                    .collect();
                entries.sort();
                entries.dedup();
                entries.join("\n")
            }
            "trigger" => match fields.next() {
                Some("get") => {
                    let (Some(holder), Some(objective)) = (fields.next(), fields.next()) else {
                        return "0".into();
                    };
                    let board = self.scoreboard.lock().unwrap();
                    u8::from(
                        board
                            .primed
                            .contains(&(holder.to_owned(), objective.to_owned())),
                    )
                    .to_string()
                }
                Some("set") => {
                    let (Some(holder), Some(objective), Some(value)) =
                        (fields.next(), fields.next(), fields.next())
                    else {
                        return "0".into();
                    };
                    match value {
                        "1" => u8::from(matches!(self.enable_trigger(holder, objective), Ok(true)))
                            .to_string(),
                        _ => {
                            let removed = self
                                .scoreboard
                                .lock()
                                .unwrap()
                                .primed
                                .remove(&(holder.to_owned(), objective.to_owned()));
                            u8::from(removed).to_string()
                        }
                    }
                }
                _ => String::new(),
            },
            _ => String::new(),
        }
    }
}

/// Сущность мира как цель селектора.
pub(crate) fn entity_ref(entity_id: i32, pos: [f64; 3], name: &str) -> Target {
    Target {
        // У сущностей мира нет UUID: берём предсказуемый, чтобы сравнение
        // работало; отличать их достаточно по `entity_id`.
        uuid: entity_uuid(entity_id),
        name: args_name(name),
        entity_id,
        pos,
        yaw: 0.0,
        pitch: 0.0,
        game_mode: None,
        tags: Vec::new(),
        label: None,
        away: None,
    }
}

/// Имя вида для `type=`: `minecraft:cow`.
fn args_name(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

/// Убирает `DataVersion` предметов: он нужен файлам, а в NBT ванили его нет.
fn drop_versions(c: &mut Compound) {
    c.remove("DataVersion");
    for tag in c.values_mut() {
        match tag {
            Tag::Compound(inner) => drop_versions(inner),
            Tag::List(items) => items.iter_mut().for_each(|t| {
                if let Tag::Compound(inner) = t {
                    drop_versions(inner);
                }
            }),
            _ => {}
        }
    }
}

fn is_live_key(key: &str) -> bool {
    if super::super::shared::Shared::owns_key(key) {
        return true;
    }
    // Всё, что `entity_base` собирает из живого состояния: такие поля нельзя
    // замораживать в `entity_extra`, иначе `data get` покажет старое значение
    // (`Sitting` после клика, `equipment` после починки брони, ...).
    matches!(
        key,
        "Pos"
            | "Rotation"
            | "Health"
            | "Inventory"
            | "SelectedItemSlot"
            | "playerGameType"
            | "id"
            | "UUID"
            | "NoAI"
            | "CustomName"
            | "Command"
            | "TrackOutput"
            | "SuccessCount"
            | "LastOutput"
            | "PersistenceRequired"
            | "leash"
            | "active_effects"
            | "equipment"
            | "drop_chances"
            | "Tame"
            | "Owner"
            | "Sitting"
            | "weather_state"
            | "next_weather_age"
            | "IsBaby"
            | "VillagerData"
            | "Offers"
            | "Xp"
            | "Gossips"
            | "LastRestock"
            | "RestocksToday"
            | "DespawnDelay"
            | "CanBreakDoors"
            | "Sheared"
            | "Color"
            | "powered"
            | "Fuse"
            | "ExplosionRadius"
            | "ignited"
            | "EggLayTime"
            | "Size"
            | "wasOnGround"
            | "DragonPhase"
            | "AttackTick"
            | "StunTick"
            | "RoarTick"
            | "variant"
            | "sound_variant"
            | "Variant"
            | "CollarColor"
            | "PatrolLeader"
            | "Patrolling"
            | "patrol_target"
            | "Wave"
            | "CanJoinRaid"
            | "RaidId"
            | "profile"
            | "hidden_layers"
            | "main_hand"
            | "pose"
            | "immovable"
            | "hide_description"
            | "description"
    )
}

/// UUID моба выводится из `entity_id` — тот же вывод, что в `entity_ref`.
fn entity_uuid(entity_id: i32) -> Uuid {
    Uuid::from_u128(u128::from(entity_id as u32).rotate_left(32))
}

fn insert_pos_rot(root: &mut Compound, pos: [f64; 3], yaw: f32, pitch: f32) {
    root.insert(
        "Pos".into(),
        Tag::List(pos.into_iter().map(Tag::Double).collect()),
    );
    root.insert(
        "Rotation".into(),
        Tag::List(vec![Tag::Float(yaw), Tag::Float(pitch)]),
    );
}

fn insert_pose(root: &mut Compound, pos: [f64; 3], yaw: f32, pitch: f32, health: f32) {
    root.insert(
        "Pos".into(),
        Tag::List(pos.into_iter().map(Tag::Double).collect()),
    );
    root.insert(
        "Rotation".into(),
        Tag::List(vec![Tag::Float(yaw), Tag::Float(pitch)]),
    );
    root.insert("Health".into(), Tag::Float(health));
}

fn list3(tag: Option<&Tag>) -> Option<[f64; 3]> {
    let list = tag?.as_list()?;
    let nums: Vec<f64> = list.iter().filter_map(super::snbt::number).collect();
    (nums.len() >= 3).then_some([nums[0], nums[1], nums[2]])
}

fn list2(tag: Option<&Tag>) -> Option<(f32, f32)> {
    let list = tag?.as_list()?;
    let nums: Vec<f64> = list.iter().filter_map(super::snbt::number).collect();
    (nums.len() >= 2).then(|| (nums[0] as f32, nums[1] as f32))
}

/// Имя карты высот, которую знает `positioned over`.
pub(super) fn known_heightmap(name: &str) -> bool {
    matches!(
        name,
        "world_surface" | "motion_blocking" | "motion_blocking_no_leaves" | "ocean_floor"
    )
}

/// Высота столбца для `positioned over`.
pub(crate) enum ColumnHeight {
    /// Клетка над верхним подходящим блоком.
    Y(f64),
    /// Такого имени карты нет.
    Unknown,
    /// Столбца нет в памяти.
    Missing,
}

/// Столбец из памяти. Плоский мир без записи берёт шаблон и чанк не создаёт.
fn with_column<T>(
    plan: &PlayPlan,
    x: i32,
    z: i32,
    f: impl FnOnce(&chunkwake_world::ChunkColumn) -> T,
) -> Option<T> {
    let key = (x >> 4, z >> 4);
    let world = plan.dim_state().edited.read().unwrap();
    if let Some(entry) = world.get(&key) {
        return Some(f(&entry.0));
    }
    drop(world);
    if plan.terrain().is_none() {
        return Some(f(plan.template()));
    }
    None
}

/// Y относительно низа столбца: клетка над верхним блоком, который принял фильтр.
fn column_top(
    column: &chunkwake_world::ChunkColumn,
    x: usize,
    z: usize,
    accept: impl Fn(u32) -> bool,
) -> u32 {
    for si in (0..column.sections.len()).rev() {
        let section = &column.sections[si];
        for local_y in (0..16).rev() {
            let state = section.get((local_y * 16 + z) * 16 + x);
            if accept(state) {
                return (si * 16 + local_y + 1) as u32;
            }
        }
    }
    0
}

fn player_slot_to_window(slot: i32) -> Option<usize> {
    match slot {
        0..=8 => Some(36 + slot as usize),
        9..=35 => Some(slot as usize),
        100 => Some(5),
        101 => Some(6),
        102 => Some(7),
        103 => Some(8),
        -106 => Some(45),
        _ => None,
    }
}

fn player_windows() -> impl Iterator<Item = usize> {
    (9..36).chain(36..45).chain(5..9).chain(std::iter::once(45))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_names_are_namespaced() {
        assert_eq!(args_name("cow"), "minecraft:cow");
        assert_eq!(args_name("minecraft:cow"), "minecraft:cow");
    }

    #[test]
    fn entity_uuids_are_unique_by_id() {
        let a = entity_ref(1, [0.0; 3], "cow");
        let b = entity_ref(2, [0.0; 3], "cow");
        assert_ne!(a.uuid, b.uuid);
        assert_eq!(entity_ref(1, [1.0; 3], "cow").uuid, a.uuid);
        assert_eq!(entity_uuid(1), a.uuid);
    }
}

/// Позиции без повторов в порядке (x, z, y). Сортируются упакованные в `u64`
/// ключи: сравнение массивов `[i32; 3]` занимало 40 % `/fill` на 16 тыс. блоков.
/// Координаты за пределами упаковки (x, z вне ±2²⁵, y вне −2048..2047) —
/// обычная сортировка массивов.
fn dedup_positions(list: &mut Vec<[i32; 3]>) {
    const XZ: i64 = 1 << 25;
    let fits = |&[x, y, z]: &[i32; 3]| {
        (-XZ..XZ).contains(&i64::from(x))
            && (-XZ..XZ).contains(&i64::from(z))
            && (-2048..2048).contains(&y)
    };
    if !list.iter().all(fits) {
        list.sort_unstable();
        list.dedup();
        return;
    }
    let mut keys: Vec<u64> = list
        .iter()
        .map(|&[x, y, z]| {
            (((i64::from(x) + XZ) as u64) << 38)
                | (((i64::from(z) + XZ) as u64) << 12)
                | (y + 2048) as u64
        })
        .collect();
    keys.sort_unstable();
    keys.dedup();
    list.clear();
    list.extend(keys.into_iter().map(|k| {
        [
            ((k >> 38) as i64 - XZ) as i32,
            (k & 0xFFF) as i32 - 2048,
            (((k >> 12) & ((1 << 26) - 1)) as i64 - XZ) as i32,
        ]
    }));
}

#[cfg(test)]
mod dedup_tests {
    use super::dedup_positions;

    #[test]
    fn dedup_positions_roundtrips_and_sorts() {
        let mut list = vec![
            [5, -64, 3],
            [-29_999_984, 2047, 29_999_984],
            [5, -64, 3],
            [-1, 0, -1],
            [5, -63, 3],
        ];
        dedup_positions(&mut list);
        assert_eq!(
            list,
            vec![
                [-29_999_984, 2047, 29_999_984],
                [-1, 0, -1],
                [5, -64, 3],
                [5, -63, 3],
            ]
        );
        let mut far = vec![[1 << 26, 0, 0], [0, 0, 0], [1 << 26, 0, 0]];
        dedup_positions(&mut far);
        assert_eq!(far, vec![[0, 0, 0], [1 << 26, 0, 0]]);
    }

    #[test]
    fn random_sequence_uses_the_resource_hash_and_xoroshiro() {
        assert_eq!(super::java_string_hash("hello"), 99162322);
        assert_eq!(super::java_string_hash("a"), 97);
        assert_eq!(super::identifier_hash("minecraft:stone"), 182203480);
        let salt = super::sequence_salt(42, "minecraft:stone", 0, true, true);
        assert_eq!(salt, 42 ^ i64::from(182203480));
        let mut rng = chunkwake_worldgen::random::Xoroshiro::from_seed(salt);
        assert_eq!(rng.next_int_bound(100), 46);
        let cw = super::sequence_salt(42, "minecraft:cw", 0, true, true);
        let mut rng = chunkwake_worldgen::random::Xoroshiro::from_seed(cw);
        assert_eq!(rng.next_int_bound(100), 23);
    }
}

/// Ответ на `StructuresLocateEvent`.
#[derive(Debug, PartialEq)]
enum LocateReply<'a> {
    Keep,
    Cancel,
    Found([i32; 3]),
    Search(&'a str),
}

fn locate_reply(reply: &str) -> LocateReply<'_> {
    let reply = reply.trim();
    if reply == "c" {
        return LocateReply::Cancel;
    }
    if let Some(at) = reply.strip_prefix("f ") {
        let v: Vec<i32> = at.split(' ').filter_map(|v| v.parse().ok()).collect();
        if let Ok(pos) = <[i32; 3]>::try_from(v) {
            return LocateReply::Found(pos);
        }
    }
    reply
        .strip_prefix("s ")
        .map_or(LocateReply::Keep, LocateReply::Search)
}

#[cfg(test)]
mod locate_tests {
    use super::*;

    #[test]
    fn locate_event_replies() {
        assert_eq!(locate_reply(""), LocateReply::Keep);
        assert_eq!(locate_reply("c"), LocateReply::Cancel);
        assert_eq!(locate_reply("f 1 -2 3"), LocateReply::Found([1, -2, 3]));
        assert_eq!(locate_reply("s a:b,c:d"), LocateReply::Search("a:b,c:d"));
    }
}
