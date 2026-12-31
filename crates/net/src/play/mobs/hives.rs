//! Ульи и гнёзда (`BeehiveBlockEntity`): пчёлы внутри и их вылет.

use super::*;
use crate::live::Event;
use rand::Rng;

/// `BeehiveBlockEntity.MAX_OCCUPANTS`; Paper хранит свой предел в NBT.
const MAX_BEES: i64 = 3;
/// `MIN_OCCUPATION_TICKS_NECTAR` и `..._NECTARLESS`.
const STAY_WITH_NECTAR: i32 = 2400;
const STAY: i32 = 600;
/// `BeehiveBlockEntity.IGNORED_BEE_TAGS`.
const FORGOTTEN: [&str; 25] = [
    "Air",
    "drop_chances",
    "equipment",
    "Brain",
    "CanPickUpLoot",
    "DeathTime",
    "fall_distance",
    "FallFlying",
    "Fire",
    "HurtTime",
    "LeftHanded",
    "Motion",
    "NoGravity",
    "OnGround",
    "PortalCooldown",
    "Pos",
    "Rotation",
    "sleeping_pos",
    "CannotEnterHiveTicks",
    "TicksSincePollination",
    "CropsGrownSincePollination",
    "hive_pos",
    "Passengers",
    "leash",
    "UUID",
];

/// Пчела в улье: сколько сидит и сколько обязана просидеть.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::play) struct Guest {
    ticks: i32,
    min: i32,
    nectar: bool,
}

/// `BeehiveBlockEntity.BeeReleaseStatus`; мёд сдаёт только пчела с нектаром.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Leave {
    HoneyDelivered,
    Released,
    Emergency,
}

/// Блок-сущность улья; `bee_nest` писали старые версии ядра.
pub(in crate::play) fn is_hive_entity(id: &str) -> bool {
    matches!(id, "minecraft:beehive" | "minecraft:bee_nest")
}

/// Список жильцов: `bees` или старый `Bees`.
fn bees_of(nbt: &Compound) -> &[Tag] {
    nbt.get("bees")
        .or_else(|| nbt.get("Bees"))
        .and_then(Tag::as_list)
        .map_or(&[], |l| l)
}

fn bee_data(bee: &Tag) -> Option<&Compound> {
    let c = bee.as_compound()?;
    c.get("entity_data")
        .or_else(|| c.get("EntityData"))
        .and_then(Tag::as_compound)
}

fn guest(bee: &Tag) -> Guest {
    let nectar = bee_data(bee)
        .and_then(|d| d.get("HasNectar"))
        .and_then(Tag::as_i64)
        .is_some_and(|v| v != 0);
    let int = |new: &str, old: &str| {
        let c = bee.as_compound()?;
        let v = c.get(new).or_else(|| c.get(old))?.as_i64()?;
        Some(v.clamp(0, i64::from(i32::MAX)) as i32)
    };
    Guest {
        ticks: int("ticks_in_hive", "TicksInHive").unwrap_or(0),
        min: int("min_ticks_in_hive", "MinOccupationTicks").unwrap_or(stay(nectar)),
        nectar,
    }
}

fn stay(nectar: bool) -> i32 {
    if nectar { STAY_WITH_NECTAR } else { STAY }
}

/// `Occupant.of`: пчела без того, что улей не помнит.
fn occupant(mut data: Compound) -> Compound {
    for key in FORGOTTEN {
        data.remove(key);
    }
    let nectar = data
        .get("HasNectar")
        .and_then(Tag::as_i64)
        .is_some_and(|v| v != 0);
    Compound::from([
        ("entity_data".into(), Tag::Compound(data)),
        ("ticks_in_hive".into(), Tag::Int(0)),
        ("min_ticks_in_hive".into(), Tag::Int(stay(nectar))),
    ])
}

/// `BeehiveBlockEntity.isFull`.
pub(in crate::play) fn hive_full(nbt: Option<&Compound>) -> bool {
    let max = nbt
        .and_then(|n| n.get("Bukkit.MaxEntities"))
        .and_then(Tag::as_i64)
        .unwrap_or(MAX_BEES);
    nbt.map_or(0, |n| bees_of(n).len()) as i64 >= max
}

/// `Occupant.setBeeReleaseData`: возраст и любовь шли и внутри.
fn aged(age: i32, love: i32, ticks: i32) -> (i32, i32) {
    let age = if age < 0 {
        (age + ticks).min(0)
    } else {
        (age - ticks).max(0)
    };
    (age, (love - ticks).max(0))
}

/// `releaseOccupant`: сколько мёда прибавит пчела с нектаром.
fn honey_after(level: i32, lucky: bool) -> i32 {
    (level + if lucky { 2 } else { 1 }).min(5)
}

#[own_unit]
impl PlayPlan {
    /// Атрибут `gameplay/bees_stay_in_hive`: ночь (12542..23460) или непогода.
    pub(in crate::play) fn bees_stay_in(&self) -> bool {
        if self.active_dim().environment() != DynamicEnvironment::Normal {
            return false;
        }
        (12542..23460).contains(&self.day_time().rem_euclid(24000)) || self.wet_weather()
    }

    /// `Level.isRaining`: сила дождя больше 0.2, гроза без дождя не бывает.
    pub(in crate::play) fn wet_weather(&self) -> bool {
        self.active_dim().environment() == DynamicEnvironment::Normal
            && super::super::world_clock::raining(self.weather_level().0)
    }

    /// Блок из тега `#minecraft:beehives`.
    pub(in crate::play) fn is_hive(&self, s: u32) -> bool {
        self.state_tagged("minecraft:beehives", s)
    }

    /// Улей глазами пчелы; `None` — улья нет, `Some(None)` — чанк не загружен.
    pub(super) fn hive_view(
        &self,
        w: &WorldView<'_>,
        at: [i32; 3],
    ) -> Option<Option<mb::goals::HiveView>> {
        let Some(column) = w.column(at[0] >> 4, at[2] >> 4) else {
            return Some(None);
        };
        if !w.block(at).is_some_and(|s| self.is_hive(s)) {
            return None;
        }
        Some(Some(mb::goals::HiveView {
            full: hive_full(column.block_entities.get(&at).map(|be| &be.nbt)),
            fire: self.fire_around(w, at),
        }))
    }

    /// Что пчела узнаёт перед тиком целей: её улей и ответ на поиск нового.
    pub(super) fn bee_senses(&self, w: &WorldView<'_>, m: &mut Mob) {
        if std::mem::take(&mut m.bee.ask_hives) {
            let hives = self.hives_with_space(w, m.pos);
            m.choose_hive(&hives);
        }
        if m.bee.hive.is_none() || m.tick_count.is_multiple_of(4) {
            match m.hive_pos.map(|at| self.hive_view(w, at)) {
                // Улей в незагруженном чанке: верим памяти.
                Some(Some(None)) => m.bee.hive = m.bee.hive.or(Some(Default::default())),
                Some(view) => m.bee.hive = view.flatten(),
                None => m.bee.hive = None,
            }
        }
    }

    /// `BeehiveBlockEntity.isFireNearby`: огонь в кубе 3×3×3.
    fn fire_around(&self, w: &WorldView<'_>, at: [i32; 3]) -> bool {
        (0..27).any(|i| {
            let p = [at[0] + i % 3 - 1, at[1] + i / 9 - 1, at[2] + i / 3 % 3 - 1];
            w.block(p)
                .is_some_and(|s| self.state_name(s) == "minecraft:fire")
        })
    }

    /// `BeeLocateHiveGoal.findNearbyHivesWithSpace`: ульи с местом в 20 блоках.
    pub(super) fn hives_with_space(&self, w: &WorldView<'_>, pos: [f64; 3]) -> Vec<[i32; 3]> {
        const FAR: i32 = 20;
        let b = pos.map(|v| v.floor() as i32);
        let d2 = |p: &[i32; 3]| (0..3).map(|i| (p[i] - b[i]).pow(2)).sum::<i32>();
        let mut found: Vec<[i32; 3]> = Vec::new();
        {
            let pois = self.dim_state().pois.lock().unwrap();
            for cx in (b[0] - FAR) >> 4..=(b[0] + FAR) >> 4 {
                for cz in (b[2] - FAR) >> 4..=(b[2] + FAR) >> 4 {
                    let list = pois.get(&(cx, cz)).into_iter().flatten();
                    found.extend(
                        list.filter(|(p, kind)| is_hive_entity(kind) && d2(p) <= FAR * FAR)
                            .map(|(p, _)| *p),
                    );
                }
            }
        }
        found.retain(|&p| {
            w.column(p[0] >> 4, p[2] >> 4)
                .is_some_and(|c| !hive_full(c.block_entities.get(&p).map(|be| &be.nbt)))
        });
        found.sort_by_key(d2);
        found
    }

    /// `BeehiveBlockEntity.addOccupant`: пчела `id` входит в улей.
    pub(super) fn bee_enter_hive(&self, id: i32, hive: [i32; 3], data: Compound) {
        let state = self.block(hive).filter(|&s| self.is_hive(s));
        self.store_hive(hive);
        let be = self.block_entity(hive);
        if state.is_none() || hive_full(be.as_ref().map(|be| &be.nbt)) {
            return;
        }
        if self.wants(Event::EntityEnterBlock) && !self.hive_entry_allowed(id, hive) {
            return;
        }
        if !self.remove_entity(id) {
            return;
        }
        let mut nbt = be.map(|be| be.nbt).unwrap_or_default();
        let flower = data.get("flower_pos").cloned();
        if let Some(flower) = flower
            && (!nbt.contains_key("flower_pos") || rand::random())
        {
            nbt.insert("flower_pos".into(), flower);
        }
        let mut bees = bees_of(&nbt).to_vec();
        bees.push(Tag::Compound(occupant(data)));
        self.put_bees(hive, nbt, bees);
        self.play_sound(
            None,
            "minecraft:block.beehive.enter",
            crate::sounds::BLOCKS,
            hive.map(f64::from),
            1.0,
            1.0,
        );
        self.emit_vibration(hive.map(|v| f64::from(v) + 0.5), "minecraft:block_change");
    }

    fn put_bees(&self, pos: [i32; 3], mut nbt: Compound, bees: Vec<Tag>) {
        nbt.remove("Bees");
        nbt.insert("bees".into(), Tag::List(bees));
        self.set_block_entity(
            pos,
            Some(chunkwake_world::BlockEntity {
                id: "minecraft:beehive".into(),
                nbt,
            }),
        );
    }

    /// Блок-сущность улья появилась или изменилась: тик перечитает жильцов.
    pub(in crate::play) fn adopt_hive(&self, pos: [i32; 3]) {
        self.sim().hives.lock().unwrap().remove(&pos);
        self.sim().pending_hives.lock().unwrap().push(pos);
    }

    /// Время в улье между событиями живёт в памяти — вернуть его в NBT.
    pub(in crate::play) fn store_hive(&self, pos: [i32; 3]) {
        let Some(guests) = self.sim().hives.lock().unwrap().remove(&pos) else {
            return;
        };
        let Some(be) = self.block_entity(pos).filter(|be| is_hive_entity(&be.id)) else {
            return;
        };
        let mut bees = bees_of(&be.nbt).to_vec();
        for (bee, guest) in bees.iter_mut().zip(&guests) {
            if let Tag::Compound(c) = bee {
                c.insert("ticks_in_hive".into(), Tag::Int(guest.ticks));
                c.insert("min_ticks_in_hive".into(), Tag::Int(guest.min));
            }
        }
        self.put_bees(pos, be.nbt, bees);
    }

    /// `BeehiveBlockEntity.serverTick` всех ульев с жильцами.
    pub(in crate::play) fn tick_hives(&self) {
        let mut pending = std::mem::take(&mut *self.sim().pending_hives.lock().unwrap());
        pending.sort_unstable();
        pending.dedup();
        for pos in pending {
            let Some(be) = self.block_entity(pos).filter(|be| is_hive_entity(&be.id)) else {
                continue;
            };
            let guests: Vec<Guest> = bees_of(&be.nbt).iter().map(guest).collect();
            if !guests.is_empty() {
                self.sim().hives.lock().unwrap().insert(pos, guests);
            }
        }
        let simulated = self.block_ticking_set();
        let mut ticked: Vec<([i32; 3], Vec<usize>, Vec<usize>)> = Vec::new();
        for (&pos, guests) in self.sim().hives.lock().unwrap().iter_mut() {
            if !simulated.is_empty() && !simulated.contains(&(pos[0] >> 4, pos[2] >> 4)) {
                continue;
            }
            let (mut full, mut empty) = (Vec::new(), Vec::new());
            for (i, g) in guests.iter_mut().enumerate() {
                if g.ticks > g.min {
                    let list = if g.nectar { &mut full } else { &mut empty };
                    list.push(i);
                }
                g.ticks = g.ticks.saturating_add(1);
            }
            ticked.push((pos, full, empty));
        }
        if ticked.is_empty() {
            return;
        }
        let stay_in = self.bees_stay_in();
        for (pos, full, empty) in ticked {
            // Огонь вплотную (`BeehiveBlock.updateShape`) выгоняет всех.
            let (state, burning) = self.with_world(|w| {
                let burning = (0..6).any(|d| {
                    w.block(crate::redstone::place(pos, d, 1))
                        .is_some_and(|s| self.state_name(s) == "minecraft:fire")
                });
                (w.block(pos), burning)
            });
            let Some(state) = state.filter(|&s| self.is_hive(s)) else {
                self.sim().hives.lock().unwrap().remove(&pos);
                continue;
            };
            if burning {
                self.release_bees(pos, state, None, Leave::Emergency);
                continue;
            }
            if !stay_in && !(full.is_empty() && empty.is_empty()) {
                // Вылет сдвигает номера, поэтому пустые ждут следующего тика.
                let mut gone = self.release_bees(pos, state, Some(&full), Leave::HoneyDelivered);
                if gone.is_empty() {
                    gone = self.release_bees(pos, state, Some(&empty), Leave::Released);
                }
                // `setChanged`: рядом пожар — вылетают и остальные.
                if !gone.is_empty() && self.with_world(|w| self.fire_around(w, pos)) {
                    self.release_bees(pos, state, None, Leave::Emergency);
                }
            }
            if rand::random::<f64>() < 0.005 {
                self.play_sound(
                    None,
                    "minecraft:block.beehive.work",
                    crate::sounds::BLOCKS,
                    [
                        f64::from(pos[0]) + 0.5,
                        f64::from(pos[1]),
                        f64::from(pos[2]) + 0.5,
                    ],
                    1.0,
                    1.0,
                );
            }
        }
    }

    /// `releaseOccupant` для жильцов `pick` (`None` — для всех): кто вылетел.
    fn release_bees(
        &self,
        pos: [i32; 3],
        state: u32,
        pick: Option<&[usize]>,
        leave: Leave,
    ) -> Vec<(i32, [f64; 3])> {
        if pick.is_some_and(<[usize]>::is_empty) {
            return Vec::new();
        }
        let pl = &self.survival.placement;
        let facing = pl
            .prop(state, "facing")
            .and_then(|f| crate::redstone::DIRS.iter().position(|d| *d == f))
            .unwrap_or(2);
        let front = crate::redstone::place(pos, facing, 1);
        let blocked = !self.shape_at(self.block(front), front).is_empty();
        if leave != Leave::Emergency && (blocked || self.bees_stay_in()) {
            return Vec::new();
        }
        self.store_hive(pos);
        let Some(be) = self.block_entity(pos).filter(|be| is_hive_entity(&be.id)) else {
            return Vec::new();
        };
        let flower = match be.nbt.get("flower_pos") {
            Some(Tag::IntArray(a)) => <[i32; 3]>::try_from(&a[..]).ok(),
            _ => None,
        };
        let step = crate::placement::step(facing);
        let mut kept = Vec::new();
        let mut spawned = Vec::new();
        for (i, bee) in bees_of(&be.nbt).iter().enumerate() {
            let id = pick
                .is_none_or(|p| p.contains(&i))
                .then(|| self.let_bee_out(pos, step, blocked, flower, bee, leave))
                .flatten();
            match id {
                Some(id) => spawned.push(id),
                None => kept.push(bee.clone()),
            }
        }
        if spawned.is_empty() {
            return spawned;
        }
        self.put_bees(pos, be.nbt.clone(), kept);
        if leave == Leave::HoneyDelivered {
            for _ in &spawned {
                self.add_honey(pos);
            }
        }
        spawned
    }

    fn add_honey(&self, pos: [i32; 3]) {
        let pl = &self.survival.placement;
        let Some(s) = self.block(pos).filter(|&s| self.is_hive(s)) else {
            return;
        };
        let level = pl.prop(s, "honey_level").and_then(|v| v.parse().ok());
        let Some(level) = level.filter(|&l: &i32| l < 5) else {
            return;
        };
        let next = honey_after(level, rand::random::<u32>().is_multiple_of(100));
        if let Some(next) = pl.with_prop(s, "honey_level", &next.to_string()) {
            self.set_block(pos, next);
            self.wake_near(pos);
        }
    }

    /// `Occupant.createEntity` и место вылета перед летком.
    fn let_bee_out(
        &self,
        hive: [i32; 3],
        step: [i32; 3],
        blocked: bool,
        flower: Option<[i32; 3]>,
        bee: &Tag,
        leave: Leave,
    ) -> Option<(i32, [f64; 3])> {
        let mut data = bee_data(bee)?.clone();
        for key in FORGOTTEN {
            data.remove(key);
        }
        let ticks = guest(bee).ticks;
        let center = hive.map(|v| f64::from(v) + 0.5);
        let mut at = center;
        let id = self.spawn_mob_final_saved(
            Species::Bee,
            center,
            0.0,
            false,
            Some("BEEHIVE"),
            false,
            Some(&data),
            |m| {
                if !m.age_locked {
                    (m.age, _) = aged(m.age, 0, ticks);
                }
                (_, m.love) = aged(0, m.love, ticks);
                m.no_gravity = true;
                m.hive_pos = Some(hive);
                if m.bee.flower.is_none() && rand::random::<f32>() < 0.9 {
                    m.bee.flower = flower;
                }
                if leave == Leave::HoneyDelivered {
                    m.drop_off_nectar();
                }
                let (width, height) = m.size();
                let away = if blocked { 0.0 } else { 0.55 + width / 2.0 };
                at = [
                    center[0] + away * f64::from(step[0]),
                    center[1] - height / 2.0,
                    center[2] + away * f64::from(step[2]),
                ];
                m.pos = at;
            },
        )?;
        self.block_sound(None, "minecraft:block.beehive.exit", hive, 1.0, 1.0);
        self.emit_vibration(center, "minecraft:block_change");
        Some((id, at))
    }

    /// `BeehiveBlockEntity.emptyAllLivingFromHive`: `player` — виновник, на
    /// него злятся вылетевшие рядом; дым костра их успокаивает.
    pub(in crate::play) fn empty_hive(
        &self,
        pos: [i32; 3],
        state: u32,
        player: Option<Uuid>,
        emergency: bool,
    ) -> usize {
        let leave = if emergency {
            Leave::Emergency
        } else {
            Leave::Released
        };
        let bees = self.release_bees(pos, state, None, leave);
        if let Some(uuid) = player
            && let Some((feet, _, _)) = self.player_at(uuid)
        {
            let smoked = self.smoked_hive(pos);
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (id, at) in &bees {
                if mb::dist2(*at, feet) > 16.0 {
                    continue;
                }
                let Some(e) = mobs.get_mut(id) else { continue };
                if smoked {
                    e.mob.hive_wait = 400;
                } else {
                    e.mob.target = Some(uuid.as_u128());
                }
            }
        }
        bees.len()
    }

    /// `BeehiveBlock.angerNearbyBees`: пчёлы вокруг берутся за случайных
    /// игроков из той же рамки.
    pub(in crate::play) fn anger_bees_near(&self, pos: [i32; 3]) {
        let lo = [pos[0] - 8, pos[1] - 6, pos[2] - 8].map(f64::from);
        let hi = [pos[0] + 9, pos[1] + 7, pos[2] + 9].map(f64::from);
        let inside = |at: [f64; 3], (w, h): (f64, f64)| {
            at[0] + w / 2.0 > lo[0]
                && at[0] - w / 2.0 < hi[0]
                && at[1] + h > lo[1]
                && at[1] < hi[1]
                && at[2] + w / 2.0 > lo[2]
                && at[2] - w / 2.0 < hi[2]
        };
        let dim = self.active_dim();
        let players: Vec<u128> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.dimension == dim && p.collects && inside(p.pos, (0.6, 1.8)))
            .map(|p| p.entry.uuid.as_u128())
            .collect();
        if players.is_empty() {
            return;
        }
        let mut rng = rand::thread_rng();
        for e in self.sim().mobs.lock().unwrap().values_mut() {
            if e.mob.species == Species::Bee
                && e.mob.target.is_none()
                && inside(e.mob.pos, e.mob.size())
            {
                e.mob.target = Some(players[rng.gen_range(0..players.len())]);
            }
        }
    }

    /// `BeeGrowCropGoal.tick`: обе клетки под пчелой, каждая может подрасти.
    pub(super) fn bee_grow_crops(&self, id: i32, from: [f64; 3]) {
        let b = from.map(|v| v.floor() as i32);
        for dy in 1..=2 {
            let p = [b[0], b[1] - dy, b[2]];
            let Some(next) = self.block(p).and_then(|s| self.bee_growth(s)) else {
                continue;
            };
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 2011, p, 15, false),
            );
            self.set_block(p, next);
            self.wake_near(p);
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
                e.mob.crops_grown = e.mob.crops_grown.saturating_add(1);
            }
        }
    }

    /// Во что вырастет посев из `#minecraft:bee_growables`.
    fn bee_growth(&self, s: u32) -> Option<u32> {
        if !self.state_tagged("minecraft:bee_growables", s) {
            return None;
        }
        let name = self.state_name(s);
        let pl = &self.survival.placement;
        if name.starts_with("minecraft:cave_vines") {
            return (pl.prop(s, "berries") == Some("false"))
                .then(|| pl.with_prop(s, "berries", "true"))
                .flatten();
        }
        let next = bee_crop_next_age(name, pl.prop(s, "age")?.parse().ok()?)?;
        // `TorchflowerCropBlock.getStateForAge(2)` — уже сам цветок.
        if name == "minecraft:torchflower_crop" && next == 2 {
            return self
                .survival
                .block_defaults
                .get("minecraft:torchflower")
                .copied();
        }
        pl.with_prop(s, "age", &next.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bee(nectar: bool) -> Compound {
        Compound::from([
            ("id".into(), Tag::String("minecraft:bee".into())),
            ("HasNectar".into(), Tag::Byte(i8::from(nectar))),
            ("UUID".into(), Tag::IntArray(vec![1, 2, 3, 4])),
            ("Pos".into(), Tag::List(vec![Tag::Double(0.0); 3])),
            ("hive_pos".into(), Tag::IntArray(vec![0; 3])),
            ("Age".into(), Tag::Int(-5)),
        ])
    }

    #[test]
    fn occupant_forgets_place_and_waits_by_nectar() {
        let full = Tag::Compound(occupant(bee(true)));
        assert_eq!(
            guest(&full),
            Guest {
                ticks: 0,
                min: 2400,
                nectar: true
            }
        );
        let data = bee_data(&full).unwrap();
        assert!(data.contains_key("Age") && data.contains_key("id"));
        for key in ["UUID", "Pos", "hive_pos"] {
            assert!(!data.contains_key(key), "{key}");
        }
        assert_eq!(guest(&Tag::Compound(occupant(bee(false)))).min, 600);
    }

    #[test]
    fn hive_holds_three_unless_told_otherwise() {
        let hive = |n: usize| {
            let list = vec![Tag::Compound(Compound::new()); n];
            Compound::from([("bees".into(), Tag::List(list))])
        };
        assert!(!hive_full(None));
        assert!(!hive_full(Some(&hive(2))));
        assert!(hive_full(Some(&hive(3))));
        let mut wide = hive(3);
        wide.insert("Bukkit.MaxEntities".into(), Tag::Int(5));
        assert!(!hive_full(Some(&wide)));
    }

    #[test]
    fn time_inside_counts_for_age_and_love() {
        assert_eq!(aged(-1000, 0, 600), (-400, 0));
        assert_eq!(aged(-100, 50, 600), (0, 0));
        assert_eq!(aged(6000, 700, 600), (5400, 100));
        assert_eq!(aged(0, 0, 600), (0, 0));
    }

    #[test]
    fn honey_never_overflows() {
        assert_eq!(honey_after(0, false), 1);
        assert_eq!(honey_after(3, true), 5);
        assert_eq!(honey_after(4, true), 5);
    }
}
