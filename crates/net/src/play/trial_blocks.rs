//! Испытательные спавнеры и хранилища в мире: индекс загруженных блоков, тик,
//! NBT, игроки, добыча и события плагинов. Сами автоматы — в
//! [`trial_spawners`](super::trial_spawners) и [`vaults`](super::vaults).
//!
//! Замок индекса держится только на время выборки. У каждого блока замок свой:
//! под ним идут события плагинов, замок `mobs` при этом не держится.

use super::entity_events::mob_token;
use super::trial_config::{FullConfig, weighted};
use super::trial_spawners::{Spawner, SpawnerData, State, TrialEnv, block_key};
use super::vaults::{self, Vault, VaultConfig, VaultData, VaultEnv};
use super::*;
use crate::mobs::{self as mb, Species};

pub(super) const SPAWNER_ID: &str = "minecraft:trial_spawner";
const VAULT_ID: &str = "minecraft:vault";
/// Обычный спавнер: блок и его блок-сущность названы по-разному.
pub(super) const MOB_SPAWNER: &str = "minecraft:spawner";
pub(super) const MOB_SPAWNER_ENTITY: &str = "minecraft:mob_spawner";

/// Загруженный блок; `dead` — NBT поменяли снаружи, копию пора бросить.
pub(super) struct Entry<T> {
    dead: AtomicBool,
    pub state: Mutex<T>,
}

impl<T> Entry<T> {
    fn new(state: T) -> Arc<Self> {
        Arc::new(Self {
            dead: AtomicBool::new(false),
            state: Mutex::new(state),
        })
    }
}

/// Блоки измерения, у которых есть работа в тике.
#[derive(Default)]
pub(super) struct TrialBlocks {
    spawners: FxHashMap<[i32; 3], Arc<Entry<Spawner>>>,
    vaults: FxHashMap<[i32; 3], Arc<Entry<Vault>>>,
    /// Обычные спавнеры ([`spawners`](super::spawners)).
    pub(super) mob_spawners: FxHashMap<[i32; 3], super::spawners::SpawnerState>,
    pending: Vec<[i32; 3]>,
}

impl TrialBlocks {
    pub(super) fn is_empty(&self) -> bool {
        self.spawners.is_empty()
            && self.vaults.is_empty()
            && self.mob_spawners.is_empty()
            && self.pending.is_empty()
    }

    /// Забыть копию блока и прочитать его заново в ближайший тик.
    fn invalidate(&mut self, pos: [i32; 3]) {
        if let Some(e) = self.spawners.remove(&pos) {
            e.dead.store(true, Ordering::Release);
        }
        if let Some(e) = self.vaults.remove(&pos) {
            e.dead.store(true, Ordering::Release);
        }
        self.mob_spawners.remove(&pos);
        self.pending.push(pos);
    }
}

/// Нужна ли блок-сущности регистрация.
pub(super) fn ticks(id: &str) -> bool {
    matches!(id, SPAWNER_ID | VAULT_ID | MOB_SPAWNER | MOB_SPAWNER_ENTITY)
}

/// `BlockPos.closerThan` от позиции сущности.
fn block_closer(pos: [i32; 3], at: [f64; 3], range: f64) -> bool {
    let d: f64 = (0..3)
        .map(|a| (at[a].floor() - f64::from(pos[a])).powi(2))
        .sum();
    d < range * range
}

/// Пересекает ли отрезок `a..b` коробку.
fn segment_hits(a: [f64; 3], b: [f64; 3], lo: [f64; 3], hi: [f64; 3]) -> bool {
    let (mut near, mut far) = (0.0f64, 1.0f64);
    for i in 0..3 {
        let d = b[i] - a[i];
        if d.abs() < 1e-9 {
            if a[i] < lo[i] || a[i] > hi[i] {
                return false;
            }
            continue;
        }
        let (t1, t2) = ((lo[i] - a[i]) / d, (hi[i] - a[i]) / d);
        near = near.max(t1.min(t2));
        far = far.min(t1.max(t2));
    }
    near <= far
}

/// Клетки вдоль отрезка по порядку.
fn cells_along(a: [f64; 3], b: [f64; 3]) -> impl Iterator<Item = [i32; 3]> {
    let cell = a.map(|v| v.floor() as i32);
    let end = b.map(|v| v.floor() as i32);
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let step = d.map(|v| if v > 0.0 { 1 } else { -1 });
    let delta = d.map(|v| {
        if v == 0.0 {
            f64::INFINITY
        } else {
            (1.0 / v).abs()
        }
    });
    let mut next: [f64; 3] = std::array::from_fn(|i| {
        if d[i] == 0.0 {
            return f64::INFINITY;
        }
        let edge = f64::from(cell[i] + i32::from(d[i] > 0.0));
        (edge - a[i]) / d[i]
    });
    let mut at = Some(cell);
    std::iter::from_fn(move || {
        let current = at?;
        at = (current != end)
            .then(|| {
                let axis = (0..3)
                    .min_by(|&i, &j| next[i].total_cmp(&next[j]))
                    .unwrap_or(0);
                let mut to = current;
                to[axis] += step[axis];
                (next[axis] <= 1.0)
                    .then_some(to)
                    .inspect(|_| next[axis] += delta[axis])
            })
            .flatten();
        Some(current)
    })
}

#[own_unit]
impl PlayPlan {
    /// Блок-сущность из загруженного или сгенерированного чанка.
    pub(super) fn adopt_trial_block(&self, pos: [i32; 3]) {
        self.sim().trials.lock().unwrap().pending.push(pos);
        self.mark_work();
    }

    /// Блок или его NBT поменяли в обход автомата.
    pub(super) fn trial_block_changed(&self, pos: [i32; 3]) {
        self.sim().trials.lock().unwrap().invalidate(pos);
        self.mark_work();
    }

    pub(super) fn tick_trial_blocks(&self) {
        let (spawners, vaults) = {
            let mut index = self.sim().trials.lock().unwrap();
            if index.is_empty() {
                return;
            }
            let pending = std::mem::take(&mut index.pending);
            drop(index);
            for pos in pending {
                self.load_trial_block(pos);
            }
            let index = self.sim().trials.lock().unwrap();
            let spawners: Vec<_> = index
                .spawners
                .iter()
                .map(|(p, e)| (*p, Arc::clone(e)))
                .collect();
            let vaults: Vec<_> = index
                .vaults
                .iter()
                .map(|(p, e)| (*p, Arc::clone(e)))
                .collect();
            (spawners, vaults)
        };
        let simulated = self.block_ticking_set();
        let active =
            |p: [i32; 3]| simulated.is_empty() || simulated.contains(&(p[0] >> 4, p[2] >> 4));
        self.tick_block_spawners(active);
        for (pos, entry) in spawners {
            if !active(pos) {
                continue;
            }
            match self.block(pos) {
                Some(s) if self.state_name(s) == SPAWNER_ID => self.tick_trial_spawner(pos, &entry),
                _ => {
                    self.sim().trials.lock().unwrap().spawners.remove(&pos);
                }
            }
        }
        for (pos, entry) in vaults {
            if !active(pos) {
                continue;
            }
            match self.block(pos) {
                Some(s) if self.state_name(s) == VAULT_ID => self.tick_vault(pos, &entry),
                _ => {
                    self.sim().trials.lock().unwrap().vaults.remove(&pos);
                }
            }
        }
    }

    /// Читает блок в индекс; уже загруженный не трогает.
    fn load_trial_block(&self, pos: [i32; 3]) {
        let Some(state) = self.block(pos) else {
            return;
        };
        let name = self.state_name(state);
        if !ticks(name) {
            return;
        }
        let entity = if name == MOB_SPAWNER {
            MOB_SPAWNER_ENTITY
        } else {
            name
        };
        let Some(be) = self.block_entity(pos).filter(|be| be.id == entity) else {
            return;
        };
        if name == MOB_SPAWNER {
            let spawner = super::spawners::SpawnerState::load(&be.nbt);
            let mut index = self.sim().trials.lock().unwrap();
            index.mob_spawners.entry(pos).or_insert(spawner);
            return;
        }
        let placement = &self.survival.placement;
        let ominous = placement.prop(state, "ominous") == Some("true");
        if name == SPAWNER_ID {
            let config = FullConfig::from_nbt(&be.nbt, |id| {
                self.survival.loot.trial_spawners.get(id).map(|v| &**v)
            });
            let spawner = Spawner::new(
                SpawnerData::load(&be.nbt),
                Arc::new(config),
                State::from_name(placement.prop(state, "trial_spawner_state").unwrap_or("")),
                ominous,
            );
            let mut index = self.sim().trials.lock().unwrap();
            index
                .spawners
                .entry(pos)
                .or_insert_with(|| Entry::new(spawner));
        } else {
            let config = self.vault_config(&be.nbt);
            let data = VaultData::load(&be.nbt, |c| {
                crate::stack_nbt::from_nbt(c, |n| self.item_id(n))
            });
            let vault = Vault::new(
                data,
                config,
                vaults::State::from_name(placement.prop(state, "vault_state").unwrap_or("")),
                ominous,
            );
            let mut index = self.sim().trials.lock().unwrap();
            index.vaults.entry(pos).or_insert_with(|| Entry::new(vault));
        }
    }

    fn vault_config(&self, nbt: &Compound) -> VaultConfig {
        let empty = Compound::new();
        let c = nbt
            .get("config")
            .and_then(Tag::as_compound)
            .unwrap_or(&empty);
        let text = |k: &str| c.get(k).and_then(Tag::as_str).map(str::to_owned);
        let range = |k: &str, default: f64| match c.get(k) {
            Some(Tag::Double(d)) => *d,
            Some(Tag::Float(f)) => f64::from(*f),
            Some(t) => t.as_i64().map_or(default, |v| v as f64),
            None => default,
        };
        VaultConfig {
            loot_table: text("loot_table")
                .unwrap_or_else(|| "minecraft:chests/trial_chambers/reward".into()),
            activation_range: range("activation_range", 4.0),
            deactivation_range: range("deactivation_range", 4.5),
            key: match c.get("key_item").and_then(Tag::as_compound) {
                Some(k) => crate::stack_nbt::from_nbt(k, |n| self.item_id(n)),
                None => self
                    .item_id("minecraft:trial_key")
                    .map(|i| Stack::new(i, 1)),
            },
            display_table: text("override_loot_table_to_display"),
        }
    }

    /// Переписывает NBT блока и при `send` рассылает его клиентам.
    pub(super) fn save_trial_entity(
        &self,
        pos: [i32; 3],
        id: &str,
        send: bool,
        edit: impl FnOnce(&mut Compound),
    ) {
        let Some(mut be) = self.block_entity(pos).filter(|be| be.id == id) else {
            return;
        };
        edit(&mut be.nbt);
        self.put_block_entity(pos, Some(be.clone()));
        if !send {
            return;
        }
        let Some(&kind) = chunkwake_world::BLOCK_ENTITY_TYPES
            .get()
            .and_then(|t| t.get(&be.id))
        else {
            return;
        };
        // `TrialSpawnerStateData.getUpdateTag`: время следующего моба клиент
        // видит только у действующего спавнера.
        let Some(mut tag) = chunkwake_world::update_tag(&be) else {
            return;
        };
        let active = self.block(pos).is_some_and(|s| {
            self.survival.placement.prop(s, "trial_spawner_state") == Some("active")
        });
        if id == SPAWNER_ID && !active {
            tag.remove("next_mob_spawns_at");
        }
        let bytes = chunkwake_world::nbt::write_network(&tag);
        self.hub.send(
            None,
            play::block_entity_data(self.ids.block_entity_data, pos, kind, &bytes),
        );
    }

    /// `TrialSpawner.overrideEntityToSpawn`: оба набора призывают только этого
    /// моба, счёт и игроки забываются, автомат начинает сначала.
    pub(super) fn override_trial_mob(&self, pos: [i32; 3], entity: Tag) {
        self.save_trial_entity(pos, SPAWNER_ID, true, |c| {
            for key in ["normal_config", "ominous_config"] {
                let mut config = match c.remove(key) {
                    Some(Tag::Compound(own)) => own,
                    Some(Tag::String(id)) => self
                        .survival
                        .loot
                        .trial_spawners
                        .get(&super::commands::args::resource_name(&id))
                        .and_then(|v| crate::stack_nbt::json_to_tag(v).as_compound().cloned())
                        .unwrap_or_default(),
                    _ => Compound::new(),
                };
                let data = Compound::from([("entity".into(), entity.clone())]);
                let entry = Compound::from([
                    ("data".into(), Tag::Compound(data)),
                    ("weight".into(), Tag::Int(1)),
                ]);
                config.insert(
                    "spawn_potentials".into(),
                    Tag::List(vec![Tag::Compound(entry)]),
                );
                c.insert(key.into(), Tag::Compound(config));
            }
            for key in [
                "registered_players",
                "current_mobs",
                "cooldown_ends_at",
                "next_mob_spawns_at",
                "total_mobs_spawned",
                "spawn_data",
            ] {
                c.remove(key);
            }
        });
        self.set_trial_prop(pos, "trial_spawner_state", "inactive");
    }

    /// Ставит свойство блока; блок-сущность при этом остаётся.
    fn set_trial_prop(&self, pos: [i32; 3], key: &str, value: &str) {
        let Some(state) = self.block(pos) else {
            return;
        };
        if let Some(next) = self.survival.placement.with_prop(state, key, value)
            && next != state
        {
            self.set_block(pos, next);
        }
    }

    fn tick_trial_spawner(&self, pos: [i32; 3], entry: &Entry<Spawner>) {
        let mut spawner = entry.state.lock().unwrap();
        if entry.dead.load(Ordering::Acquire) {
            return;
        }
        let before = spawner.state;
        spawner.tick(pos, &mut SpawnerWorld { plan: self, pos });
        if entry.dead.load(Ordering::Acquire) {
            return;
        }
        let changed = spawner.state != before;
        if changed {
            self.set_trial_prop(pos, "trial_spawner_state", spawner.state.name());
        }
        if !spawner.dirty {
            return;
        }
        spawner.dirty = false;
        let send = std::mem::take(&mut spawner.updated) || changed;
        self.save_trial_entity(pos, SPAWNER_ID, send, |nbt| spawner.data.store(nbt));
    }

    fn tick_vault(&self, pos: [i32; 3], entry: &Entry<Vault>) {
        // Занят щелчком игрока (идёт событие плагина) — дотикает в следующий раз:
        // ждать здесь нельзя.
        let Ok(mut vault) = entry.state.try_lock() else {
            return;
        };
        vault.tick(&mut VaultWorld { plan: self, pos });
        if !entry.dead.load(Ordering::Acquire) {
            self.save_vault(pos, &mut vault);
        }
    }

    fn save_vault(&self, pos: [i32; 3], vault: &mut Vault) {
        if !vault.dirty && !vault.shared_dirty {
            return;
        }
        vault.dirty = false;
        let send = std::mem::take(&mut vault.shared_dirty);
        self.save_trial_entity(pos, VAULT_ID, send, |nbt| {
            vault.data.store(nbt, |s| {
                crate::stack_nbt::named_nbt(s, self.item_name(s.item), &|i| {
                    Some(self.item_name(i).to_owned())
                })
            })
        });
    }

    /// `VaultBlock.useItemOn`: `Some(n)` — щелчок принят хранилищем, из руки
    /// надо забрать `n` ключей; `None` — блок не вмешивается.
    pub(super) fn use_vault(&self, uuid: Uuid, pos: [i32; 3], held: Stack) -> Option<i32> {
        let state = self.block(pos)?;
        if self.state_name(state) != VAULT_ID
            || self.survival.placement.prop(state, "vault_state") != Some("active")
        {
            return None;
        }
        self.load_trial_block(pos);
        let entry = self
            .sim()
            .trials
            .lock()
            .unwrap()
            .vaults
            .get(&pos)
            .map(Arc::clone)?;
        let mut vault = entry.state.lock().unwrap();
        let used = vault.try_insert_key(uuid.as_u128(), held, &mut VaultWorld { plan: self, pos });
        if used > 0 {
            self.award_stat(uuid, "minecraft:used", self.item_name(held.item), 1);
        }
        if !entry.dead.load(Ordering::Acquire) {
            self.save_vault(pos, &mut vault);
        }
        Some(used)
    }

    /// Игроки измерения: `(uuid, позиция, режим игры)`.
    pub(super) fn trial_players(&self) -> Vec<(Uuid, [f64; 3], u8)> {
        let dim = self.active_dim();
        self.hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.dimension == dim)
            .map(|p| (p.entry.uuid, p.pos, p.entry.game_mode as u8))
            .collect()
    }

    /// `ClipContext.Block.VISUAL`: первая клетка на отрезке с непрозрачной
    /// для взгляда формой.
    pub(super) fn visual_clip(&self, a: [f64; 3], b: [f64; 3]) -> Option<[i32; 3]> {
        cells_along(a, b).find(|&c| {
            let state = self.block(c);
            // `TransparentBlock` (стёкла) взгляду не мешает.
            if state.is_some_and(|s| self.state_name(s).ends_with("glass")) {
                return false;
            }
            self.shape_at(state, c).iter().any(|x| {
                let lo = std::array::from_fn(|i| x[i] + f64::from(c[i]));
                let hi = std::array::from_fn(|i| x[i + 3] + f64::from(c[i]));
                segment_hits(a, b, lo, hi)
            })
        })
    }

    /// `inLineOfSight`: от точки до центра блока.
    fn sees_block(&self, from: [f64; 3], pos: [i32; 3]) -> bool {
        let to = pos.map(|v| f64::from(v) + 0.5);
        self.visual_clip(from, to).is_none_or(|hit| hit == pos)
    }

    /// `BlockDispenseLootEvent`: `None` — отменено, иначе выдаваемые стопки.
    fn dispense_loot_event(
        &self,
        pos: [i32; 3],
        player: Option<Uuid>,
        table: &str,
        items: Vec<Stack>,
    ) -> Option<Vec<Stack>> {
        let reply = self.sync_event(Event::BlockDispenseLoot, || {
            let who = player.map_or_else(|| "-".into(), |u| u.to_string());
            let head = format!("{} {} {} {who} {table}", pos[0], pos[1], pos[2]);
            self.stack_lines(head, &items)
        });
        match reply.as_deref() {
            Some("c") => None,
            Some(r) => Some(self.replaced_stacks(r).unwrap_or(items)),
            None => Some(items),
        }
    }

    /// `DefaultDispenseItemBehavior.spawnItem` вверх со скоростью 2 из точки
    /// на 1,2 выше низа блока.
    fn throw_up(&self, pos: [i32; 3], stack: Stack) {
        let tri =
            |mode: f64| mode + 0.0172275 * 2.0 * (rand::random::<f64>() - rand::random::<f64>());
        let from = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]) + 1.2 - 0.125,
            f64::from(pos[2]) + 0.5,
        ];
        self.drop_item(from, [tri(0.0), tri(0.2), tri(0.0)], stack, Duration::ZERO);
    }

    fn trial_level_event(&self, pos: [i32; 3], event: i32, data: i32) {
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, event, pos, data, false),
        );
    }

    /// `dropPreservedEquipment` и `remove(DISCARDED)` при переходе в зловещий режим.
    fn discard_trial_mob(&self, uuid: u128) {
        let found = self.sim().mobs.lock().unwrap().iter().find_map(|(id, e)| {
            (e.mob.uuid == uuid).then(|| {
                let kept: Vec<Stack> = e
                    .mob
                    .equipment
                    .iter()
                    .zip(e.mob.drop_chances)
                    .filter_map(|(s, chance)| s.filter(|_| chance > 1.0))
                    .collect();
                (*id, e.mob.pos, kept)
            })
        });
        let object = || {
            let target = self.command_target(Uuid::from_u128(uuid))?;
            Some((target.entity_id, target.pos, Vec::new()))
        };
        let Some((id, at, kept)) = found.or_else(object) else {
            return;
        };
        self.trial_level_event(at.map(|v| v.floor() as i32), 3012, 0);
        for stack in kept {
            self.drop_item(at, [0.0, 0.2, 0.0], stack, Duration::from_millis(500));
        }
        self.remove_entity(id);
    }

    /// `TrialSpawnerData.equipment`: стопки по слотам и шансы их выпадения.
    pub(super) fn trial_equipment(
        &self,
        pos: [i32; 3],
        data: &Compound,
    ) -> Vec<(usize, Stack, Option<f32>)> {
        let Some(equipment) = data.get("equipment").and_then(Tag::as_compound) else {
            return Vec::new();
        };
        let Some(table) = equipment.get("loot_table").and_then(Tag::as_str) else {
            return Vec::new();
        };
        let mut out: Vec<(usize, Stack, Option<f32>)> = Vec::new();
        for mut stack in self.table_loot(table, Some(pos), None, 0) {
            // `EquipmentSlot` в порядке `Mob::equipment`.
            let (slot, name) = match crate::arrows::armor_slot(self.item_name(stack.item)) {
                Some(5) => (5, "head"),
                Some(6) => (4, "chest"),
                Some(7) => (3, "legs"),
                Some(8) => (2, "feet"),
                _ if self.item_name(stack.item) == "minecraft:shield" => (1, "offhand"),
                _ => (0, "mainhand"),
            };
            if out.iter().any(|o| o.0 == slot) {
                continue;
            }
            if slot >= 2 {
                stack.count = 1;
            }
            let chance = match equipment.get("slot_drop_chances") {
                Some(Tag::Compound(map)) => map.get(name),
                other => other,
            };
            let chance = match chance {
                Some(Tag::Float(f)) => Some(*f),
                Some(Tag::Double(d)) => Some(*d as f32),
                Some(t) => t.as_i64().map(|v| v as f32),
                None => None,
            };
            out.push((slot, stack, chance));
        }
        out
    }

    /// `TrialSpawner.spawnMob`.
    fn spawn_trial_mob(
        &self,
        pos: [i32; 3],
        data: &Compound,
        range: i32,
        ominous: bool,
    ) -> Option<u128> {
        let entity = data.get("entity").and_then(Tag::as_compound)?;
        let kind = crate::play::commands::args::resource_name(entity.get("id")?.as_str()?);
        let species = Species::from_name(&kind);
        let fixed = super::spawners::fixed_pos(entity);
        let at = fixed.unwrap_or_else(|| {
            let spread = |c: i32| {
                f64::from(c)
                    + (rand::random::<f64>() - rand::random::<f64>()) * f64::from(range)
                    + 0.5
            };
            let y = pos[1] + (rand::random::<u8>() % 3) as i32 - 1;
            [spread(pos[0]), f64::from(y), spread(pos[2])]
        });
        if !self.sees_block(at, pos) {
            return None;
        }
        let cell = at.map(|v| v.floor() as i32);
        let custom = data.get("custom_spawn_rules");
        let Some(species) = species else {
            return self.spawn_trial_object(pos, &kind, at, entity, custom, ominous);
        };
        if !self.spawner_place_fits(species, at, custom, true) {
            return None;
        }
        let equipment = self.trial_equipment(pos, data);
        let id = self.spawn_trial_entity(species, at, entity, |m| {
            for (slot, stack, chance) in equipment {
                m.equipment[slot] = Some(stack);
                if let Some(c) = chance {
                    m.drop_chances[slot] = c;
                }
            }
        })?;
        if self.entity_cancelled(Event::TrialSpawnerSpawn, || {
            format!(
                "{} {} {} {}",
                mob_token(id, species),
                pos[0],
                pos[1],
                pos[2]
            )
        }) {
            self.remove_entity(id);
            return None;
        }
        self.trial_spawn_effects(pos, cell, at, ominous);
        self.mob_uuid(id)
    }

    fn trial_spawn_effects(&self, pos: [i32; 3], cell: [i32; 3], at: [f64; 3], ominous: bool) {
        let flag = i32::from(ominous);
        self.trial_level_event(pos, 3011, flag);
        self.trial_level_event(cell, 3012, flag);
        self.emit_game_event(at, "entity_place");
    }

    /// Не-моб из `spawn_data` (стойка, вагонетка, лодка): правил вида и
    /// снаряжения у него нет.
    fn spawn_trial_object(
        &self,
        pos: [i32; 3],
        kind: &str,
        at: [f64; 3],
        entity: &Compound,
        custom: Option<&Tag>,
        ominous: bool,
    ) -> Option<u128> {
        let (w, h) = super::commands::selector_facts::kind_size(kind);
        let cell = at.map(|v| v.floor() as i32);
        let rules = custom.and_then(Tag::as_compound);
        if !mb::box_free(at, w, h, &|c| self.shape_at(self.block(c), c))
            || rules.is_some_and(|r| !self.custom_spawn_rules_fit(r, cell))
        {
            return None;
        }
        let yaw = rand::random::<f32>() * 360.0;
        let id = self.summon_object(kind, at, yaw, Some(entity))?;
        if let Some(target) = self.command_target(entity_uuid(id)) {
            self.keep_summoned_nbt(&target, entity);
        }
        self.board_summoned(id, entity);
        self.trial_spawn_effects(pos, cell, at, ominous);
        Some(self.native_uuid(id).as_u128())
    }
}

/// Мир глазами спавнера.
struct SpawnerWorld<'a> {
    plan: &'a PlayPlan,
    pos: [i32; 3],
}

impl TrialEnv for SpawnerWorld<'_> {
    fn now(&self) -> i64 {
        self.plan.game_time.load(Ordering::Relaxed)
    }

    fn random(&mut self) -> f64 {
        rand::random()
    }

    fn can_spawn(&mut self) -> bool {
        self.plan.rule_flag("spawner_blocks_work")
            && self.plan.difficulty() != Difficulty::Peaceful
            && self.plan.rule_flag("spawn_mobs")
    }

    fn mob_gone(&mut self, mob: u128) -> bool {
        let mobs = self.plan.sim().mobs.lock().unwrap();
        let near = |at| block_closer(self.pos, at, 47.000_1);
        if let Some(e) = mobs.values().find(|e| e.mob.uuid == mob) {
            return !(e.mob.health > 0.0 && near(e.mob.pos));
        }
        drop(mobs);
        // Не-моб из `spawn_data`.
        let object = self.plan.command_target(Uuid::from_u128(mob));
        !object.is_some_and(|t| near(t.pos))
    }

    fn detect(&mut self, range: i32, line_of_sight: bool) -> Vec<u128> {
        self.plan
            .trial_players()
            .into_iter()
            // Ни творческий режим, ни наблюдатель.
            .filter(|&(_, at, mode)| {
                mode != 1 && mode != 3 && block_closer(self.pos, at, f64::from(range))
            })
            .filter(|&(_, at, _)| {
                !line_of_sight || self.plan.sees_block([at[0], at[1] + 1.62, at[2]], self.pos)
            })
            .map(|p| p.0.as_u128())
            .collect()
    }

    fn omen_player(&mut self, players: &[u128]) -> Option<(u128, bool)> {
        let effects = &self.plan.survival.effects;
        let trial = effects.get("minecraft:trial_omen").copied();
        let bad = effects.get("minecraft:bad_omen").copied();
        let live = self.plan.live.lock().unwrap();
        let with = |id: Option<i32>| {
            players.iter().copied().find(|&p| {
                live.get(&Uuid::from_u128(p))
                    .is_some_and(|l| l.effects.iter().any(|e| Some(e.id) == id))
            })
        };
        with(trial)
            .map(|p| (p, false))
            .or_else(|| with(bad).map(|p| (p, true)))
    }

    fn accept_omen(&mut self, player: u128, bad: bool) {
        let uuid = Uuid::from_u128(player);
        let effects = &self.plan.survival.effects;
        if bad
            && let (Some(&from), Some(&to)) = (
                effects.get("minecraft:bad_omen"),
                effects.get("minecraft:trial_omen"),
            )
        {
            // `transformBadOmenIntoTrialOmen`: 15 минут на уровень.
            let amplifier = self.plan.live.lock().unwrap().get(&uuid).and_then(|l| {
                l.effects
                    .iter()
                    .find(|e| e.id == from)
                    .map(|e| i32::from(e.amplifier))
            });
            let duration = 18_000 * (amplifier.unwrap_or(0) + 1);
            self.plan.clear_effects(uuid, Some(from), false);
            self.plan.give_effect(uuid, to, 0, duration, true);
        }
        if let Some((at, ..)) = self.plan.player_at(uuid) {
            let eye = [at[0], at[1] + 1.62, at[2]].map(|v| v.floor() as i32);
            self.plan.trial_level_event(eye, 3020, 0);
        }
    }

    fn level_event(&mut self, event: i32, data: i32) {
        self.plan.trial_level_event(self.pos, event, data);
    }

    fn sound(&mut self, name: &str) {
        self.plan.block_sound(None, name, self.pos, 1.0, 1.0);
    }

    fn set_ominous(&mut self, ominous: bool) {
        self.plan
            .set_trial_prop(self.pos, "ominous", if ominous { "true" } else { "false" });
    }

    fn discard_mob(&mut self, mob: u128) {
        self.plan.discard_trial_mob(mob);
    }

    fn spawn(&mut self, data: &Compound, range: i32, ominous: bool) -> Option<u128> {
        self.plan.spawn_trial_mob(self.pos, data, range, ominous)
    }

    fn eject(&mut self, table: &str) {
        let items = self.plan.table_loot(table, Some(self.pos), None, 0);
        if items.is_empty() {
            return;
        }
        let Some(items) = self.plan.dispense_loot_event(self.pos, None, table, items) else {
            return;
        };
        for stack in items {
            self.plan.throw_up(self.pos, stack);
            self.plan.trial_level_event(self.pos, 3014, 0);
        }
    }

    fn drop_ominous(
        &mut self,
        table: &str,
        ready: bool,
        range: i32,
        players: &[u128],
        mobs: &[u128],
    ) -> bool {
        ready
            && self
                .plan
                .drop_ominous_item(self.pos, table, range, players, mobs)
    }
}

/// Мир глазами хранилища.
struct VaultWorld<'a> {
    plan: &'a PlayPlan,
    pos: [i32; 3],
}

impl VaultEnv for VaultWorld<'_> {
    fn now(&self) -> i64 {
        self.plan.game_time.load(Ordering::Relaxed)
    }

    fn detect(&mut self, range: f64) -> Vec<u128> {
        self.plan
            .trial_players()
            .into_iter()
            .filter(|&(_, at, mode)| mode != 3 && block_closer(self.pos, at, range))
            .map(|p| p.0.as_u128())
            .collect()
    }

    fn resolve_loot(&mut self, table: &str, player: u128) -> Option<Vec<Stack>> {
        let items = self.plan.table_loot(table, Some(self.pos), None, 0);
        if items.is_empty() {
            return Some(items);
        }
        let uuid = Uuid::from_u128(player);
        self.plan
            .dispense_loot_event(self.pos, Some(uuid), table, items)
    }

    fn display_item(&mut self, table: &str) -> Option<Option<Stack>> {
        let items = self.plan.table_loot(table, Some(self.pos), None, 0);
        let list: Vec<(i32, Stack)> = items.into_iter().map(|s| (1, s)).collect();
        let item = weighted(&list, rand::random()).copied();
        let reply = self.plan.sync_event(Event::VaultDisplayItem, || {
            format!(
                "{} {} {}\n{}",
                self.pos[0],
                self.pos[1],
                self.pos[2],
                self.plan.slot_line(item)
            )
        });
        match reply.as_deref() {
            Some("c") => None,
            Some(r) => Some(
                self.plan
                    .replaced_stacks(r)
                    .map_or(item, |v| v.into_iter().next()),
            ),
            None => Some(item),
        }
    }

    fn change_state(
        &mut self,
        from: vaults::State,
        to: vaults::State,
        player: Option<u128>,
    ) -> bool {
        let pos = self.pos;
        if self.plan.world_cancelled(Event::VaultChangeState, || {
            let who = player.map_or_else(|| "-".into(), |p| Uuid::from_u128(p).to_string());
            format!(
                "{} {} {} {who} {} {}",
                pos[0],
                pos[1],
                pos[2],
                from.name(),
                to.name()
            )
        }) {
            return false;
        }
        self.plan.set_trial_prop(pos, "vault_state", to.name());
        true
    }

    fn level_event(&mut self, event: i32, data: i32) {
        self.plan.trial_level_event(self.pos, event, data);
    }

    fn sound(&mut self, name: &str, pitch: f32) {
        self.plan.block_sound(None, name, self.pos, 1.0, pitch);
    }

    fn eject(&mut self, item: Stack) {
        self.plan.throw_up(self.pos, item);
    }
}

/// Семя добычи зловещих предметов: соседние спавнеры раздают одно и то же.
pub(super) fn ominous_seed(world_seed: i64, pos: [i32; 3]) -> i64 {
    let low = [
        (pos[0] as f32 / 30.0).floor() as i32,
        (pos[1] as f32 / 20.0).floor() as i32,
        (pos[2] as f32 / 30.0).floor() as i32,
    ];
    world_seed.wrapping_add(block_key(low))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_follow_the_segment() {
        let cells: Vec<_> = cells_along([0.5, 0.5, 0.5], [3.5, 0.5, 0.5]).collect();
        assert_eq!(cells, vec![[0, 0, 0], [1, 0, 0], [2, 0, 0], [3, 0, 0]]);
        let cells: Vec<_> = cells_along([0.5, 2.5, 0.5], [-0.5, 0.5, 0.5]).collect();
        assert_eq!(cells.first(), Some(&[0, 2, 0]));
        assert_eq!(cells.last(), Some(&[-1, 0, 0]));
        assert_eq!(cells.len(), 4);
    }

    #[test]
    fn detection_range_uses_block_positions() {
        assert!(block_closer([0, 0, 0], [3.9, 0.0, 0.0], 4.0));
        assert!(!block_closer([0, 0, 0], [4.0, 0.0, 0.0], 4.0));
        assert!(segment_hits(
            [0.0, 0.5, 0.5],
            [2.0, 0.5, 0.5],
            [1.0, 0.0, 0.0],
            [1.5, 1.0, 1.0]
        ));
        assert!(!segment_hits(
            [0.0, 0.9, 0.5],
            [2.0, 0.9, 0.5],
            [1.0, 0.0, 0.0],
            [1.5, 0.5, 1.0]
        ));
    }
}
