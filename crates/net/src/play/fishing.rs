//! Рыбалка (`FishingRodItem`, `FishingHook`): заброс, поплавок, поклёвка
//! и добыча по таблице `gameplay/fishing`.
//!
//! Поплавок — отдельная сущность `minecraft:fishing_bobber`: летит с
//! гравитацией 0.03, цепляет игроков, мобов и предметы, на воде переходит в
//! `BOBBING`, ждёт 100–600 тиков (`Lure` уменьшает), затем 20–80 до поклёвки
//! и `nibble` 20–40 — окно, в которое повторный ПКМ вытаскивает добычу. На
//! каждом шаге — `PlayerFishEvent`, как в Paper. Таблица: рыба 85, мусор 10,
//! сокровища 5 (+2 за уровень Luck of the Sea), сокровища только на
//! открытой воде.

use super::*;

#[derive(Clone, Copy, Debug)]
pub struct Bobber {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub uuid: Uuid,
    pub owner: Uuid,
    pub biting: bool,
    /// Окно поклёвки (`nibble`).
    pub nibble: i32,
    pub time_until_lured: i32,
    pub time_until_hooked: i32,
    pub open_water: bool,
    pub out_of_water: u8,
    pub life: u32,
    pub on_ground: bool,
    /// `DATA_HOOKED_ENTITY`: entity_id + 1 (0 — не зацеплено).
    pub hooked: Option<i32>,
    pub lure: i32,
    pub luck: i32,
    pub mode: Mode,
    /// Угол, с которого подплывает рыба.
    pub angle: f32,
    /// Настройки `FishHook`: ожидание, приманивание и угол (от, до).
    pub wait: [i32; 2],
    pub lure_time: [i32; 2],
    pub lure_angle: [f32; 2],
    pub apply_lure: bool,
    pub sky: bool,
    pub rain: bool,
}

/// `FishingHook.FishHookState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Flying,
    Hooked,
    Bobbing,
}

/// `EntityType.FISHING_BOBBER.sized(0.25, 0.25)`.
const BOBBER_SIZE: f64 = 0.25;

/// `Mth.nextInt(random, from, to)`: обе границы включены.
fn between([from, to]: [i32; 2]) -> i32 {
    if from >= to {
        from
    } else {
        rand::Rng::gen_range(&mut rand::thread_rng(), from..=to)
    }
}

fn betweenf(from: f32, to: f32) -> f32 {
    if from >= to {
        from
    } else {
        from + rand::random::<f32>() * (to - from)
    }
}

/// `RandomSource.triangle`.
fn triangle(mid: f64, spread: f64) -> f64 {
    mid + spread * (rand::random::<f64>() - rand::random::<f64>())
}

/// Доля отрезка `from → from + mv`, на которой он входит в коробку.
fn enters(lo: [f64; 3], hi: [f64; 3], from: [f64; 3], mv: [f64; 3]) -> Option<f64> {
    let (mut near, mut far) = (0.0f64, 1.0f64);
    for i in 0..3 {
        if mv[i].abs() < 1e-9 {
            if from[i] < lo[i] || from[i] > hi[i] {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo[i] - from[i]) / mv[i], (hi[i] - from[i]) / mv[i]);
        near = near.max(a.min(b));
        far = far.min(a.max(b));
    }
    (near <= far).then_some(near)
}

/// `FishingHook.calculateOpenWater`: слои −1..2 вокруг клетки; `kind` отвечает
/// `Some(true)` — вода, `Some(false)` — воздух или кувшинка, `None` — прочее.
fn is_open_water(cell: [i32; 3], kind: &impl Fn([i32; 3]) -> Option<bool>) -> bool {
    let mut below: Option<bool> = None;
    for dy in -1..=2 {
        let first = kind([cell[0] - 2, cell[1] + dy, cell[2] - 2]);
        let Some(water) = first else {
            return false;
        };
        for dx in -2..=2 {
            for dz in -2..=2 {
                if kind([cell[0] + dx, cell[1] + dy, cell[2] + dz]) != first {
                    return false;
                }
            }
        }
        // Воздух не бывает нижним слоем, вода — над воздухом.
        if (water && below == Some(false)) || (!water && below.is_none()) {
            return false;
        }
        below = Some(water);
    }
    true
}

/// Одна запись таблицы `gameplay/fishing`: предмет и модификаторы.
#[derive(Clone, Copy)]
struct FishingDrop {
    name: &'static str,
    weight: i32,
    count: i32,
    /// `set_damage`: максимальная доля оставшейся прочности.
    damage: Option<f32>,
    /// `set_potion`: id зелья.
    potion: Option<&'static str>,
    /// `enchant_with_levels`: уровни.
    enchant_levels: Option<i32>,
    /// `location_check`: запись только в биомах джунглей.
    jungle_only: bool,
}

const fn drop(name: &'static str, weight: i32) -> FishingDrop {
    FishingDrop {
        name,
        weight,
        count: 1,
        damage: None,
        potion: None,
        enchant_levels: None,
        jungle_only: false,
    }
}

const fn damaged(name: &'static str, weight: i32, damage: f32) -> FishingDrop {
    FishingDrop {
        damage: Some(damage),
        ..drop(name, weight)
    }
}

const fn potion(name: &'static str, weight: i32) -> FishingDrop {
    FishingDrop {
        potion: Some("minecraft:water"),
        ..drop(name, weight)
    }
}

const fn enchanted(
    name: &'static str,
    weight: i32,
    damage: Option<f32>,
    levels: i32,
) -> FishingDrop {
    FishingDrop {
        damage,
        enchant_levels: Some(levels),
        ..drop(name, weight)
    }
}

const fn jungle(name: &'static str, weight: i32) -> FishingDrop {
    FishingDrop {
        jungle_only: true,
        ..drop(name, weight)
    }
}

const FISH_TABLE: &[FishingDrop] = &[
    drop("minecraft:cod", 60),
    drop("minecraft:salmon", 25),
    drop("minecraft:pufferfish", 13),
    drop("minecraft:tropical_fish", 2),
];

const JUNK_TABLE: &[FishingDrop] = &[
    drop("minecraft:lily_pad", 17),
    damaged("minecraft:leather_boots", 10, 0.9),
    drop("minecraft:leather", 10),
    drop("minecraft:bone", 10),
    potion("minecraft:potion", 10),
    drop("minecraft:string", 5),
    damaged("minecraft:fishing_rod", 2, 0.9),
    drop("minecraft:bowl", 10),
    drop("minecraft:stick", 5),
    FishingDrop {
        count: 10,
        ..drop("minecraft:ink_sac", 1)
    },
    drop("minecraft:tripwire_hook", 10),
    drop("minecraft:rotten_flesh", 10),
    jungle("minecraft:bamboo", 10),
];

const TREASURE_TABLE: &[FishingDrop] = &[
    drop("minecraft:name_tag", 1),
    drop("minecraft:saddle", 1),
    enchanted("minecraft:bow", 1, Some(0.25), 30),
    enchanted("minecraft:fishing_rod", 1, Some(0.25), 30),
    enchanted("minecraft:book", 1, None, 30),
    drop("minecraft:nautilus_shell", 1),
];

/// `SetItemDamageFunction`: `floor((1 − clamp(damage, 0, 1)) × maxDamage)`.
fn set_damage(damage: f32, max: i32) -> i32 {
    let remaining = 1.0 - damage.clamp(0.0, 1.0);
    (remaining * max as f32).floor() as i32
}

#[own_unit]
impl PlayPlan {
    fn bobber_type(&self) -> Option<i32> {
        self.survival
            .entity_types
            .get("minecraft:fishing_bobber")
            .copied()
    }

    /// ПКМ рыболовной удочкой: вытащить поплавок или забросить новый.
    /// `None` — удочка сломалась.
    pub(super) fn fishing_use(
        &self,
        uuid: Uuid,
        stack: Stack,
        creative: bool,
        offhand: bool,
    ) -> Option<Stack> {
        let existing = self.bobber_of(uuid);
        let damage = if let Some(id) = existing {
            self.reel_in(id, uuid, offhand)
        } else {
            self.cast_bobber(uuid, stack, offhand);
            0
        };
        if creative {
            return Some(stack);
        }
        let max = self.stack_max_damage(&stack);
        let unbreaking =
            chunkwake_protocol::components::stack_level(stack.extra, "minecraft:unbreaking");
        let mut d = stack.damage;
        for _ in 0..damage.max(0) {
            if unbreaking > 0 && !rand::random::<u32>().is_multiple_of(unbreaking as u32 + 1) {
                continue;
            }
            d += 1;
        }
        if max > 0 && d >= max {
            None
        } else {
            Some(Stack { damage: d, ..stack })
        }
    }

    /// Поплавок игрока в этом измерении (`Player.fishing`).
    pub(super) fn bobber_of(&self, uuid: Uuid) -> Option<i32> {
        let fish = self.sim().fish.lock().unwrap();
        fish.iter()
            .find(|(_, b)| b.owner == uuid)
            .map(|(&id, _)| id)
    }

    /// `shouldStopFishing`: удочка убрана из рук, игрок умер или наблюдатель.
    pub(super) fn stop_fishing(&self, uuid: Uuid) {
        if let Some(id) = self.bobber_of(uuid) {
            self.discard_bobber(id);
        }
    }

    fn discard_bobber(&self, id: i32) {
        if self.sim().fish.lock().unwrap().remove(&id).is_some() {
            self.hub.remove_tracked(&[id]);
        }
    }

    /// `PlayerFishEvent`: `Err` — отменено, `Ok` — опыт за улов.
    fn fish_event(
        &self,
        id: i32,
        owner: Uuid,
        state: &str,
        hand: Option<bool>,
        caught: Option<i32>,
        xp: i32,
    ) -> Result<i32, ()> {
        let reply = self.sync_player_event(Event::PlayerFish, owner, || {
            let hand = match hand {
                None => "-",
                Some(false) => "HAND",
                Some(true) => "OFF_HAND",
            };
            format!(
                "{state} {hand} {xp} {} {}",
                self.object_token(id, "minecraft:fishing_bobber"),
                caught.map_or_else(|| "-".to_owned(), |c| self.caught_token(c)),
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => Err(()),
            Some(v) => Ok(v.parse().unwrap_or(xp)),
            None => Ok(xp),
        }
    }

    fn caught_token(&self, id: i32) -> String {
        if let Some(e) = self.sim().mobs.lock().unwrap().get(&id) {
            return entity_events::mob_token(id, e.mob.species);
        }
        if let Some(uuid) = self.player_by_entity(id) {
            return format!("P:{uuid}");
        }
        self.object_token(id, "minecraft:item")
    }

    fn player_by_entity(&self, id: i32) -> Option<Uuid> {
        let players = self.hub.players.lock().unwrap();
        players
            .values()
            .find(|p| p.entity_id == id)
            .map(|p| p.entry.uuid)
    }

    fn cast_bobber(&self, uuid: Uuid, stack: Stack, offhand: bool) {
        let Some((feet, yaw, pitch)) = self.player_at(uuid) else {
            return;
        };
        let (lure, luck) = (
            chunkwake_protocol::components::stack_level(stack.extra, "minecraft:lure"),
            chunkwake_protocol::components::stack_level(stack.extra, "minecraft:luck_of_the_sea"),
        );
        // Конструктор `FishingHook(Player, …)`: перед глазами, скорость по взгляду.
        let (yr, xr) = (
            f64::from(-yaw).to_radians() - std::f64::consts::PI,
            f64::from(-pitch).to_radians(),
        );
        let (ycos, ysin) = (yr.cos(), yr.sin());
        let (xcos, xsin) = (-xr.cos(), xr.sin());
        let pos = [
            feet[0] - ysin * 0.3,
            feet[1] + EYE_HEIGHT,
            feet[2] - ycos * 0.3,
        ];
        let aim = [-ysin, (-(xsin / xcos)).clamp(-5.0, 5.0), -ycos];
        let dist = (aim[0] * aim[0] + aim[1] * aim[1] + aim[2] * aim[2]).sqrt();
        let vel = aim.map(|v| v * (0.6 / dist + triangle(0.5, 0.010_336_5)));
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let bobber = Bobber {
            pos,
            vel,
            uuid: Uuid::from_u128(rand::random()),
            owner: uuid,
            biting: false,
            nibble: 0,
            time_until_lured: 0,
            time_until_hooked: 0,
            open_water: true,
            out_of_water: 0,
            life: 0,
            on_ground: false,
            hooked: None,
            lure: lure.max(0) * 100,
            luck: luck.max(0),
            mode: Mode::Flying,
            angle: 0.0,
            wait: [100, 600],
            lure_time: [20, 80],
            lure_angle: [0.0, 360.0],
            apply_lure: true,
            sky: true,
            rain: true,
        };
        self.sim().fish.lock().unwrap().insert(id, bobber);
        self.mark_work();
        // Клиентам — только после события: отменённый заброс никто не видит.
        if self
            .fish_event(id, uuid, "FISHING", Some(offhand), None, 0)
            .is_err()
        {
            self.sim().fish.lock().unwrap().remove(&id);
            return;
        }
        let Some(bobber) = self.sim().fish.lock().unwrap().get(&id).copied() else {
            return;
        };
        if let Some(ty) = self.bobber_type() {
            let range = self.tracking_range(ty);
            let packets = self.bobber_packets(id, &bobber, ty);
            self.hub.spawn_tracked(Tracked { id, pos, range }, packets);
        }
        self.play_sound(
            None,
            "minecraft:entity.fishing_bobber.throw",
            crate::sounds::NEUTRAL,
            feet,
            0.5,
            0.4 / (rand::random::<f32>() * 0.4 + 0.8),
        );
        self.emit_vibration_from(feet, "minecraft:item_interact_start", uuid);
    }

    /// Появление поплавка: `data` пакета — ID владельца, по нему клиент
    /// рисует леску.
    fn bobber_packets(&self, id: i32, b: &Bobber, ty: i32) -> Vec<Vec<u8>> {
        let (yaw, pitch) = crate::arrows::rotation(b.vel);
        let owner = {
            let players = self.hub.players.lock().unwrap();
            players.get(&b.owner).map_or(id, |p| p.entity_id)
        };
        vec![
            play::add_entity_moving(
                self.ids.add_entity,
                id,
                b.uuid,
                ty,
                b.pos,
                b.vel,
                yaw,
                pitch,
                owner,
            ),
            play::entity_meta(
                self.ids.set_entity_data,
                id,
                &[
                    (8, play::Meta::Int(b.hooked.map_or(0, |h| h + 1))),
                    (9, play::Meta::Bool(b.biting)),
                ],
            ),
        ]
    }

    /// `FishingHook.retrieve`: добыча, вытягивание сущности или просто
    /// снятие. Возвращает износ удочки; отменённое событие оставляет поплавок.
    fn reel_in(&self, id: i32, uuid: Uuid, offhand: bool) -> i32 {
        let Some(b) = self.sim().fish.lock().unwrap().get(&id).copied() else {
            return 0;
        };
        let event = |state: &str, caught: Option<i32>| {
            self.fish_event(id, uuid, state, Some(offhand), caught, 0)
        };
        let mut damage = 0;
        if let Some(hooked) = b.hooked {
            if event("CAUGHT_ENTITY", Some(hooked)).is_err() {
                return 0;
            }
            // Плагин мог отцепить добычу.
            let still = self
                .sim()
                .fish
                .lock()
                .unwrap()
                .get(&id)
                .and_then(|b| b.hooked);
            if let Some(hooked) = still {
                self.pull_entity(&b, hooked);
                self.hub.send_about(
                    id,
                    chunkwake_protocol::inventory::entity_event(self.ids.entity_event, id, 31),
                );
                let item = self.sim().dropped.lock().unwrap().contains_key(&hooked);
                damage = if item { 3 } else { 5 };
            }
        } else if b.nibble > 0 {
            if !self.fishing_catch(id, &b, uuid, offhand) {
                return 0;
            }
            damage = 1;
        }
        if b.on_ground {
            if event("IN_GROUND", None).is_err() {
                return 0;
            }
            damage = 2;
        }
        if damage == 0 && event("REEL_IN", None).is_err() {
            return 0;
        }
        self.discard_bobber(id);
        if let Some((feet, _, _)) = self.player_at(uuid) {
            self.play_sound(
                None,
                "minecraft:entity.fishing_bobber.retrieve",
                crate::sounds::NEUTRAL,
                feet,
                1.0,
                0.4 / (rand::random::<f32>() * 0.4 + 0.8),
            );
            self.emit_vibration_from(feet, "minecraft:item_interact_finish", uuid);
        }
        damage
    }

    /// `FishHook.pullHookedEntity`/`retrieve` из плагина.
    pub(super) fn plugin_hook(&self, id: i32, action: &str) -> String {
        let Some(b) = self.sim().fish.lock().unwrap().get(&id).copied() else {
            return String::new();
        };
        match action {
            "pull" => {
                let Some(hooked) = b.hooked else {
                    return "0".into();
                };
                self.pull_entity(&b, hooked);
                "1".into()
            }
            "retrieve" => self.reel_in(id, b.owner, false).to_string(),
            _ => String::new(),
        }
    }

    /// Коробка сущности, за которую может зацепиться крючок.
    fn hooked_box(&self, id: i32) -> Option<([f64; 3], f64, f64)> {
        if let Some(e) = self.sim().mobs.lock().unwrap().get(&id) {
            let (w, h) = e.mob.size();
            return e.mob.alive().then_some((e.mob.pos, w, h));
        }
        if let Some(d) = self.sim().dropped.lock().unwrap().get(&id) {
            return Some((d.pos, 0.25, 0.25));
        }
        let dim = self.active_dim();
        let players = self.hub.players.lock().unwrap();
        players
            .values()
            .find(|p| p.entity_id == id && p.dimension == dim && p.collects)
            .map(|p| (p.pos, 0.6, 1.8))
    }

    /// `ProjectileUtil.getHitResultOnMoveVector`: первый игрок, моб или
    /// предмет на пути поплавка; владельца крючок не цепляет.
    fn hook_target(&self, b: &Bobber) -> Option<i32> {
        // `inflate(0.3)` цели и половина самого поплавка по высоте.
        const MARGIN: f64 = 0.3;
        let mut best: Option<(f64, i32)> = None;
        let mut offer = |id: i32, p: [f64; 3], w: f64, h: f64| {
            let r = w / 2.0 + MARGIN;
            let lo = [p[0] - r, p[1] - MARGIN, p[2] - r];
            let hi = [p[0] + r, p[1] + h + MARGIN, p[2] + r];
            if let Some(t) = enters(lo, hi, b.pos, b.vel)
                && best.is_none_or(|(old, _)| t < old)
            {
                best = Some((t, id));
            }
        };
        for (&id, e) in self.sim().mobs.lock().unwrap().iter() {
            if e.mob.alive() {
                let (w, h) = e.mob.size();
                offer(id, e.mob.pos, w, h);
            }
        }
        for (&id, d) in self.sim().dropped.lock().unwrap().iter() {
            offer(id, d.pos, 0.25, 0.25);
        }
        let dim = self.active_dim();
        for p in self.hub.players.lock().unwrap().values() {
            if p.entry.uuid != b.owner && p.dimension == dim && p.collects {
                offer(p.entity_id, p.pos, 0.6, 1.8);
            }
        }
        best.map(|(_, id)| id)
    }

    /// `pullEntity`: рывок к владельцу. Игрока тянет его клиент по событию 31.
    fn pull_entity(&self, b: &Bobber, id: i32) {
        let Some((feet, _, _)) = self.player_at(b.owner) else {
            return;
        };
        let pull: [f64; 3] = std::array::from_fn(|i| (feet[i] - b.pos[i]) * 0.1);
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            for (v, p) in e.mob.vel.iter_mut().zip(pull) {
                *v += p;
            }
        }
        if let Some(d) = self.sim().dropped.lock().unwrap().get_mut(&id) {
            for (v, p) in d.vel.iter_mut().zip(pull) {
                *v += p;
            }
        }
    }

    /// Улов: предмет летит к игроку, опыт — под ноги. `false` — отменено.
    fn fishing_catch(&self, id: i32, b: &Bobber, uuid: Uuid, offhand: bool) -> bool {
        let Some((feet, _, _)) = self.player_at(uuid) else {
            return true;
        };
        let luck = b.luck + self.player_attribute(uuid, "minecraft:luck") as i32;
        let mut caught: Option<&'static str> = None;
        for drop in self.fishing_loot(luck, b.open_water, b.pos) {
            let Some(mut item) = self.item_id(drop.name) else {
                continue;
            };
            caught.get_or_insert(drop.name);
            let mut stack = Stack::new(item, drop.count);
            // `SetItemDamageFunction`: доля оставшейся прочности равномерна
            // в `0..max`, урон — `floor((1 − доля) × maxDamage)`.
            if let Some(max_fraction) = drop.damage {
                let max = self.item_max_damage(item);
                if max > 0 {
                    stack.damage = set_damage(rand::random::<f32>() * max_fraction, max);
                }
            }
            // `SetPotionFunction`: `minecraft:water`.
            if let Some(potion) = drop.potion
                && let Some(extra) = self.with_potion(stack.extra, potion)
            {
                stack.extra = extra;
            }
            // `EnchantWithLevelsFunction`: 30 уровней, тег `#on_random_loot`.
            if let Some(levels) = drop.enchant_levels {
                let options = self
                    .survival
                    .trades
                    .enchant_tags
                    .get("minecraft:on_random_loot")
                    .cloned()
                    .unwrap_or_default();
                let enchantable = self
                    .survival
                    .enchanting
                    .enchantable
                    .get(drop.name)
                    .copied()
                    .unwrap_or(1);
                let mut rng = rand::thread_rng();
                let enchants = super::villagers::select_enchantments(
                    &self.survival.enchanting.defs,
                    &options,
                    drop.name,
                    enchantable,
                    levels,
                    &mut rng,
                );
                if !enchants.is_empty() {
                    let mut extra = (*chunkwake_protocol::components::get(stack.extra)).clone();
                    if drop.name == "minecraft:book" {
                        // `EnchantmentHelper.enchantItem`: книга становится
                        // зачарованной, чары — в `stored_enchantments`.
                        if let Some(book) = self.item_id("minecraft:enchanted_book") {
                            item = book;
                        }
                        extra.stored = enchants;
                    } else {
                        extra.enchantments = enchants;
                    }
                    stack.item = item;
                    stack.extra = chunkwake_protocol::components::intern(extra);
                }
            }
            let d: [f64; 3] = std::array::from_fn(|i| feet[i] - b.pos[i]);
            let far = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().sqrt();
            let vel = [d[0] * 0.1, d[1] * 0.1 + far * 0.08, d[2] * 0.1];
            let entity = self.drop_item(b.pos, vel, stack, Duration::ZERO);
            let xp = between([1, 6]);
            match self.fish_event(id, uuid, "CAUGHT_FISH", Some(offhand), Some(entity), xp) {
                Err(()) => {
                    self.sim().dropped.lock().unwrap().remove(&entity);
                    self.hub.remove_tracked(&[entity]);
                    return false;
                }
                Ok(xp) if xp > 0 => self.spawn_orbs_with(
                    [feet[0], feet[1] + 0.5, feet[2] + 0.5],
                    xp,
                    crate::orbs::REASON_FISHING,
                    Some(uuid),
                    None,
                ),
                Ok(_) => {}
            }
            // `#minecraft:fishes`: мусор и сокровища в счёт рыбы не идут.
            if FISH_TABLE.iter().any(|f| f.name == drop.name) {
                self.award_stat(uuid, "minecraft:custom", "minecraft:fish_caught", 1);
            }
        }
        if let Some(name) = caught {
            self.advancement_trigger(uuid, "minecraft:fishing_rod_hooked", Some(name));
        }
        true
    }

    /// Таблица `gameplay/fishing`: мусор 10 (`quality` −2), сокровища 5
    /// (`quality` +2, только на открытой воде), рыба 85 (`quality` −1).
    fn fishing_loot(&self, luck: i32, open_water: bool, at: [f64; 3]) -> Vec<FishingDrop> {
        let mut pools: Vec<(&str, i32, i32)> = vec![("junk", 10, -2), ("fish", 85, -1)];
        if open_water {
            pools.insert(1, ("treasure", 5, 2));
        }
        let total: i32 = pools.iter().map(|(_, w, q)| (*w + q * luck).max(0)).sum();
        if total <= 0 {
            return vec![FISH_TABLE[0]];
        }
        let mut roll = rand::random::<u32>() % total as u32;
        let mut kind = "fish";
        for (name, w, q) in pools {
            let weight = (w + q * luck).max(0) as u32;
            if roll < weight {
                kind = name;
                break;
            }
            roll -= weight;
        }
        let jungle = self
            .biome_name_at([
                at[0].floor() as i32,
                at[1].floor() as i32,
                at[2].floor() as i32,
            ])
            .is_some_and(|b| {
                matches!(
                    b.as_str(),
                    "minecraft:jungle" | "minecraft:sparse_jungle" | "minecraft:bamboo_jungle"
                )
            });
        let table: Vec<FishingDrop> = match kind {
            "junk" => JUNK_TABLE
                .iter()
                .copied()
                .filter(|d| !d.jungle_only || jungle)
                .collect(),
            "treasure" => TREASURE_TABLE.to_vec(),
            _ => FISH_TABLE.to_vec(),
        };
        let sum: i32 = table.iter().map(|d| d.weight).sum();
        if sum <= 0 {
            return vec![FISH_TABLE[0]];
        }
        let mut r = rand::random::<u32>() % sum as u32;
        for drop in table {
            if r < drop.weight as u32 {
                return vec![drop];
            }
            r -= drop.weight as u32;
        }
        vec![FISH_TABLE[0]]
    }

    pub(super) fn track_fish(&self, out: &mut Vec<Tracked>) {
        let Some(ty) = self.bobber_type() else {
            return;
        };
        let range = self.tracking_range(ty);
        for (&id, b) in self.sim().fish.lock().unwrap().iter() {
            out.push(Tracked {
                id,
                pos: b.pos,
                range,
            });
        }
    }

    pub(super) fn fish_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let ty = self.bobber_type()?;
        let fish = self.sim().fish.lock().unwrap();
        let b = fish.get(&id)?;
        let b = *b;
        std::mem::drop(fish);
        Some(self.bobber_packets(id, &b, ty))
    }

    /// Тик поплавков (`FishingHook.tick`).
    pub(super) fn tick_fishing(&self) {
        let ids: Vec<i32> = {
            let fish = self.sim().fish.lock().unwrap();
            if fish.is_empty() {
                return;
            }
            fish.keys().copied().collect()
        };
        let simulated = self.simulated_set();
        for id in ids {
            // Копия на время шага: событие плагина видит и меняет живую запись.
            let Some(before) = self.sim().fish.lock().unwrap().get(&id).copied() else {
                continue;
            };
            let chunk = [before.pos[0], before.pos[2]].map(|v| (v.floor() as i32) >> 4);
            if !simulated.is_empty() && !simulated.contains(&(chunk[0], chunk[1])) {
                continue;
            }
            let mut b = before;
            if !self.step_bobber(id, &mut b) {
                self.discard_bobber(id);
                continue;
            }
            if let Some(live) = self.sim().fish.lock().unwrap().get_mut(&id) {
                *live = b;
            } else {
                continue;
            }
            let mut packets = Vec::new();
            if b.mode != before.mode && self.wants(Event::FishHookState) {
                let state = match b.mode {
                    Mode::Flying => "UNHOOKED",
                    Mode::Hooked => "HOOKED_ENTITY",
                    Mode::Bobbing => "BOBBING",
                };
                self.sync_event(Event::FishHookState, || {
                    format!("{} {state}", self.event_entity(id))
                });
            }
            if b.hooked != before.hooked || b.biting != before.biting {
                packets.push((
                    id,
                    play::entity_meta(
                        self.ids.set_entity_data,
                        id,
                        &[
                            (8, play::Meta::Int(b.hooked.map_or(0, |h| h + 1))),
                            (9, play::Meta::Bool(b.biting)),
                        ],
                    ),
                ));
            }
            if b.pos != before.pos {
                let (yaw, pitch) = crate::arrows::rotation(b.vel);
                packets.push((
                    id,
                    play::entity_position_sync(
                        self.ids.entity_position_sync,
                        id,
                        b.pos,
                        yaw,
                        pitch,
                        b.on_ground,
                    ),
                ));
            }
            if !packets.is_empty() {
                self.hub.send_many_about(packets);
            }
        }
    }

    /// Записать шаг, спросить плагины и прочитать то, что они поменяли.
    fn ask_fish(&self, id: i32, b: &mut Bobber, state: &str) -> bool {
        if !self.event_listens(Event::PlayerFish) {
            return true;
        }
        self.sim().fish.lock().unwrap().insert(id, *b);
        let ok = self.fish_event(id, b.owner, state, None, None, 0).is_ok();
        if let Some(live) = self.sim().fish.lock().unwrap().get(&id) {
            *b = *live;
        }
        ok
    }

    fn water_depth(&self, cell: [i32; 3]) -> f64 {
        let water = |p: [i32; 3]| {
            self.block(p)
                .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
                .filter(|f| f.kind == crate::fluids::Kind::Water)
        };
        match water(cell) {
            None => 0.0,
            Some(_) if water([cell[0], cell[1] + 1, cell[2]]).is_some() => 1.0,
            Some(f) => f64::from(f.amount) / 9.0,
        }
    }

    /// Один тик поплавка; `false` — исчез.
    fn step_bobber(&self, id: i32, b: &mut Bobber) -> bool {
        let dim = self.active_dim();
        let owner = {
            let players = self.hub.players.lock().unwrap();
            players
                .get(&b.owner)
                .filter(|p| p.dimension == dim && p.collects)
                .map(|p| p.pos)
        };
        let Some(feet) = owner else {
            return false;
        };
        let far: f64 = (0..3).map(|i| (feet[i] - b.pos[i]).powi(2)).sum();
        if far > 1024.0 {
            return false;
        }
        if b.on_ground {
            b.life += 1;
            if b.life >= 1200 {
                return false;
            }
        } else {
            b.life = 0;
        }
        let cell = b.pos.map(|c| c.floor() as i32);
        let depth = self.water_depth(cell);
        match b.mode {
            Mode::Flying => {
                if b.hooked.is_some() {
                    b.vel = [0.0; 3];
                    b.mode = Mode::Hooked;
                    return true;
                }
                if depth > 0.0 {
                    b.vel = [b.vel[0] * 0.3, b.vel[1] * 0.2, b.vel[2] * 0.3];
                    b.mode = Mode::Bobbing;
                    return true;
                }
                if let Some(target) = self.hook_target(b)
                    && !self.hook_hit_cancelled(id, b, target)
                {
                    b.hooked = Some(target);
                }
            }
            Mode::Hooked => {
                let place = b.hooked.and_then(|h| self.hooked_box(h));
                if let Some((p, _, h)) = place {
                    b.pos = [p[0], p[1] + h * 0.8, p[2]];
                } else {
                    b.hooked = None;
                    b.mode = Mode::Flying;
                }
                return true;
            }
            Mode::Bobbing => {
                let mut force = b.pos[1] + b.vel[1] - f64::from(cell[1]) - depth;
                if force.abs() < 0.01 {
                    force += force.signum() * 0.1;
                }
                b.vel = [
                    b.vel[0] * 0.9,
                    b.vel[1] - force * f64::from(rand::random::<f32>()) * 0.2,
                    b.vel[2] * 0.9,
                ];
                b.open_water = if b.nibble <= 0 && b.time_until_hooked <= 0 {
                    true
                } else {
                    b.open_water && b.out_of_water < 10 && self.open_water(cell)
                };
                if depth > 0.0 {
                    b.out_of_water = b.out_of_water.saturating_sub(1);
                    if b.biting {
                        b.vel[1] -= 0.1 * f64::from(rand::random::<f32>() * rand::random::<f32>());
                    }
                    self.catching_fish(id, b, cell);
                } else {
                    b.out_of_water = (b.out_of_water + 1).min(10);
                }
            }
        }
        if depth <= 0.0 && !b.on_ground && b.hooked.is_none() {
            b.vel[1] -= 0.03;
        }
        let moved = self.with_world(|w| self.sweep_box(b.pos, BOBBER_SIZE, BOBBER_SIZE, b.vel, w));
        let blocked: [bool; 3] = std::array::from_fn(|i| (moved[i] - b.vel[i]).abs() > 1e-7);
        for (p, m) in b.pos.iter_mut().zip(moved) {
            *p += m;
        }
        b.on_ground = blocked[1] && b.vel[1] < 0.0;
        for (v, stopped) in b.vel.iter_mut().zip(blocked) {
            if stopped {
                *v = 0.0;
            }
        }
        if b.mode == Mode::Flying && (b.on_ground || blocked[0] || blocked[2]) {
            b.vel = [0.0; 3];
        }
        b.vel = b.vel.map(|v| v * 0.92);
        true
    }

    /// `ProjectileHitEvent` крючка.
    fn hook_hit_cancelled(&self, id: i32, b: &Bobber, target: i32) -> bool {
        self.entity_cancelled(Event::ProjectileHit, || {
            format!(
                "{} {} {} {}\n{}",
                self.object_token(id, "minecraft:fishing_bobber"),
                b.pos[0],
                b.pos[1],
                b.pos[2],
                self.caught_token(target)
            )
        })
    }

    /// `FishingHook.catchingFish`: ожидание, рыба плывёт, поклёвка.
    fn catching_fish(&self, id: i32, b: &mut Bobber, cell: [i32; 3]) {
        let above = [cell[0], cell[1] + 1, cell[2]];
        let mut speed = 1;
        if b.rain
            && rand::random::<f32>() < 0.25
            && self.vars.weather().rain
            && self.raining_at(above)
        {
            speed += 1;
        }
        if b.sky && rand::random::<f32>() < 0.5 && !self.can_see_sky(above.map(f64::from)) {
            speed -= 1;
        }
        let surface = f64::from(cell[1]) + 1.0;
        let on_water = |x: f64, z: f64| {
            let p = [x.floor() as i32, cell[1], z.floor() as i32];
            self.block(p)
                .is_some_and(|s| self.state_name(s) == "minecraft:water")
        };
        let spray = |name: &str, pos: [f64; 3], delta: [f32; 3], speed: f32, count: i32| {
            if let Some(kind) = self.particle_id(name) {
                self.hub.send_about(
                    id,
                    play::level_particles(
                        self.ids.level_particles,
                        kind,
                        false,
                        pos,
                        delta,
                        speed,
                        count,
                    ),
                );
            }
        };
        if b.nibble > 0 {
            b.nibble -= 1;
            if b.nibble <= 0 {
                b.time_until_lured = 0;
                b.time_until_hooked = 0;
                b.biting = false;
                self.ask_fish(id, b, "FAILED_ATTEMPT");
            }
        } else if b.time_until_hooked > 0 {
            b.time_until_hooked -= speed;
            if b.time_until_hooked > 0 {
                b.angle += triangle(0.0, 9.188) as f32;
                let (sin, cos) = b.angle.to_radians().sin_cos();
                let far = b.time_until_hooked as f32 * 0.1;
                let x = b.pos[0] + f64::from(sin * far);
                let z = b.pos[2] + f64::from(cos * far);
                if on_water(x, z) {
                    if rand::random::<f32>() < 0.15 {
                        spray(
                            "minecraft:bubble",
                            [x, surface - 0.1, z],
                            [sin, 0.1, cos],
                            0.0,
                            1,
                        );
                    }
                    let (dx, dz) = (sin * 0.04, cos * 0.04);
                    spray(
                        "minecraft:fishing",
                        [x, surface, z],
                        [dz, 0.01, -dx],
                        1.0,
                        0,
                    );
                    spray(
                        "minecraft:fishing",
                        [x, surface, z],
                        [-dz, 0.01, dx],
                        1.0,
                        0,
                    );
                }
            } else {
                if !self.ask_fish(id, b, "BITE") {
                    return;
                }
                self.play_sound(
                    None,
                    "minecraft:entity.fishing_bobber.splash",
                    crate::sounds::NEUTRAL,
                    b.pos,
                    0.25,
                    1.0 + (rand::random::<f32>() - rand::random::<f32>()) * 0.4,
                );
                let at = [b.pos[0], b.pos[1] + 0.5, b.pos[2]];
                let w = BOBBER_SIZE as f32;
                let count = (1.0 + w * 20.0) as i32;
                spray("minecraft:bubble", at, [w, 0.0, w], 0.2, count);
                spray("minecraft:fishing", at, [w, 0.0, w], 0.2, count);
                b.nibble = between([20, 40]);
                b.biting = true;
                b.vel[1] = f64::from(-0.4 * betweenf(0.6, 1.0));
            }
        } else if b.time_until_lured > 0 {
            b.time_until_lured -= speed;
            let left = b.time_until_lured as f32;
            let tease = 0.15
                + match b.time_until_lured {
                    ..20 => (20.0 - left) * 0.05,
                    20..40 => (40.0 - left) * 0.02,
                    40..60 => (60.0 - left) * 0.01,
                    _ => 0.0,
                };
            if rand::random::<f32>() < tease {
                let (sin, cos) = betweenf(0.0, 360.0).to_radians().sin_cos();
                let far = betweenf(25.0, 60.0) * 0.1;
                let x = b.pos[0] + f64::from(sin * far);
                let z = b.pos[2] + f64::from(cos * far);
                if on_water(x, z) {
                    let count = between([2, 3]);
                    spray(
                        "minecraft:splash",
                        [x, surface, z],
                        [0.1, 0.0, 0.1],
                        0.0,
                        count,
                    );
                }
            }
            if b.time_until_lured <= 0 {
                b.angle = betweenf(b.lure_angle[0], b.lure_angle[1]);
                b.time_until_hooked = between(b.lure_time);
                if !self.ask_fish(id, b, "LURED") {
                    b.time_until_hooked = 0;
                }
            }
        } else {
            b.reset_wait();
        }
    }

    /// `calculateOpenWater`: клетка — вода-источник без коллизии, воздух или кувшинка.
    fn open_water(&self, cell: [i32; 3]) -> bool {
        is_open_water(cell, &|p| {
            let s = self.block(p)?;
            if self.is_kind(s, kinds::AIR) || self.state_name(s) == "minecraft:lily_pad" {
                return Some(false);
            }
            let fluid = crate::fluids::state_fluid(&self.survival.placement, s)?;
            (fluid.kind == crate::fluids::Kind::Water
                && fluid.source
                && self.collision_boxes(s).is_empty())
            .then_some(true)
        })
    }
}

#[chunkwake_units::own_unit]
impl Bobber {
    /// `resetTimeUntilLured`: чары не сокращают ожидание до нуля.
    pub fn reset_wait(&mut self) {
        self.time_until_lured = between(self.wait);
        if self.apply_lure {
            self.time_until_lured -= if self.lure >= self.wait[1] {
                self.time_until_lured - 1
            } else {
                self.lure
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fishing_tables_match_vanilla_26_3() {
        assert_eq!(FISH_TABLE.iter().map(|d| d.weight).sum::<i32>(), 100);
        assert_eq!(JUNK_TABLE.iter().map(|d| d.weight).sum::<i32>(), 110);
        assert_eq!(TREASURE_TABLE.len(), 6);
        // `set_count: 10` у чернильного мешка, остальное по одному.
        let ink = JUNK_TABLE
            .iter()
            .find(|d| d.name == "minecraft:ink_sac")
            .unwrap();
        assert_eq!(ink.count, 10);
        // `set_potion: minecraft:water`.
        let bottle = JUNK_TABLE
            .iter()
            .find(|d| d.name == "minecraft:potion")
            .unwrap();
        assert_eq!(bottle.potion, Some("minecraft:water"));
        // `location_check`: бамбук только в джунглях.
        let bamboo = JUNK_TABLE
            .iter()
            .find(|d| d.name == "minecraft:bamboo")
            .unwrap();
        assert!(bamboo.jungle_only);
        // Сокровища: книга — именно `minecraft:book`, чары добавит функция.
        assert!(
            TREASURE_TABLE
                .iter()
                .all(|d| d.name != "minecraft:enchanted_book")
        );
        let book = TREASURE_TABLE
            .iter()
            .find(|d| d.name == "minecraft:book")
            .unwrap();
        assert_eq!(book.enchant_levels, Some(30));
        assert_eq!(book.damage, None);
        for name in ["minecraft:bow", "minecraft:fishing_rod"] {
            let d = TREASURE_TABLE.iter().find(|d| d.name == name).unwrap();
            assert_eq!(d.damage, Some(0.25));
            assert_eq!(d.enchant_levels, Some(30));
        }
        let boots = JUNK_TABLE
            .iter()
            .find(|d| d.name == "minecraft:leather_boots")
            .unwrap();
        assert_eq!(boots.damage, Some(0.9));
    }

    #[test]
    fn hook_enters_boxes_on_its_way() {
        let (lo, hi) = ([1.0, 0.0, -0.5], [2.0, 2.0, 0.5]);
        assert_eq!(enters(lo, hi, [0.0, 1.0, 0.0], [2.0, 0.0, 0.0]), Some(0.5));
        assert_eq!(enters(lo, hi, [0.0, 1.0, 0.0], [0.5, 0.0, 0.0]), None);
        assert_eq!(enters(lo, hi, [0.0, 3.0, 0.0], [2.0, 0.0, 0.0]), None);
        assert_eq!(enters(lo, hi, [1.5, 1.0, 0.0], [0.0; 3]), Some(0.0));
    }

    #[test]
    fn open_water_needs_two_wide_layers() {
        // Вода по y ≤ 0, выше воздух.
        let sea = |p: [i32; 3]| Some(p[1] <= 0);
        assert!(is_open_water([0, 0, 0], &sea));
        // Берег в двух блоках портит воду, в трёх — нет.
        let shore = |x: i32| move |p: [i32; 3]| (p[0] < x || p[1] > 0).then_some(p[1] <= 0);
        assert!(!is_open_water([0, 0, 0], &shore(2)));
        assert!(is_open_water([0, 0, 0], &shore(3)));
        // Поплавок в воздухе или вода над воздухом — не открытая вода.
        assert!(!is_open_water([0, 3, 0], &sea));
        assert!(!is_open_water([0, 0, 0], &|p| Some(p[1] != 0)));
    }

    #[test]
    fn waits_stay_in_vanilla_bounds() {
        for _ in 0..2000 {
            assert!((20..=40).contains(&between([20, 40])));
        }
        assert_eq!(between([7, 7]), 7);
    }

    #[test]
    fn set_damage_uses_remaining_durability() {
        assert_eq!(set_damage(0.0, 100), 100);
        assert_eq!(set_damage(0.25, 100), 75);
        assert_eq!(set_damage(0.9, 100), 10);
        assert_eq!(set_damage(1.0, 100), 0);
        assert_eq!(set_damage(1.5, 100), 0);
        assert_eq!(set_damage(0.5, 0), 0);
    }

    #[test]
    fn category_weights_include_luck_quality() {
        // junk 10 − 2·luck, treasure 5 + 2·luck (только открытая вода), fish 85 − luck.
        let weight = |base: i32, quality: i32, luck: i32| (base + quality * luck).max(0);
        assert_eq!(weight(10, -2, 0), 10);
        assert_eq!(weight(5, 2, 0), 5);
        assert_eq!(weight(85, -1, 0), 85);
        assert_eq!(weight(10, -2, 3), 4);
        assert_eq!(weight(5, 2, 3), 11);
        assert_eq!(weight(85, -1, 3), 82);
    }
}
