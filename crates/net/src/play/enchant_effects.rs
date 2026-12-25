//! Чары, которые действуют на мир и сущностей: удар (`post_attack`), Скорость
//! души, Ледоход, Порыв ветра и Выпад.

use super::*;
use crate::enchanting as en;
use chunkwake_data::enchanting::PostEffect;

/// Слоты окна инвентаря в порядке `EquipmentSlot`: имя слота чар и номер.
const WORN: [(&str, usize); 5] = [
    ("offhand", survival::OFFHAND),
    ("feet", 8),
    ("legs", 7),
    ("chest", 6),
    ("head", 5),
];

/// Слоты снаряжения моба (`Mob::equipment`).
const MOB_WORN: [&str; 6] = ["mainhand", "offhand", "feet", "legs", "chest", "head"];

/// Шаг игрока за тик: для чар обуви.
#[derive(Clone, Copy)]
pub(super) struct Step {
    pub feet: [f64; 3],
    pub moved: f64,
    /// `blockPosition` сменилась (`LivingEntity.onChangedBlock`).
    pub changed_block: bool,
    pub flying: bool,
    pub tick: u64,
    pub creative: bool,
}

fn list_of(stack: &Slot) -> Vec<(i32, i32)> {
    stack
        .filter(|s| s.extra != 0)
        .map(|s| {
            chunkwake_protocol::components::get(s.extra)
                .enchantments
                .clone()
        })
        .unwrap_or_default()
}

/// Клетки `replace_disk` вокруг `below`: центр ближе `radius`.
fn frost_disk(feet: [f64; 3], radius: i32) -> Vec<[i32; 3]> {
    let o = feet.map(|v| v.floor() as i32);
    let mut out = Vec::new();
    for x in o[0] - radius..=o[0] + radius {
        for z in o[2] - radius..=o[2] + radius {
            let d = (f64::from(x) + 0.5 - feet[0]).powi(2) + (f64::from(z) + 0.5 - feet[2]).powi(2);
            if d < f64::from(radius * radius) {
                out.push([x, o[1] - 1, z]);
            }
        }
    }
    out
}

#[own_unit]
impl PlayPlan {
    /// `EnchantmentHelper.modifyDamage`: прибавка чар предмета по виду цели.
    pub(super) fn weapon_bonus(&self, held: Slot, target: &str) -> f32 {
        let Some(stack) = held.filter(|s| s.extra != 0) else {
            return 0.0;
        };
        let extra = chunkwake_protocol::components::get(stack.extra);
        en::weapon_damage(&self.survival.enchanting, &extra.enchantments, target)
    }

    /// То же для моба с оружием в руке по цели с этим UUID.
    pub(super) fn mob_weapon_bonus(&self, attacker: u128, target: u128) -> f32 {
        let (held, kind) = {
            let sim = self.sim();
            let mobs = sim.mobs.lock().unwrap();
            let Some(held) = mobs
                .values()
                .find(|e| e.mob.uuid == attacker)
                .and_then(|e| e.mob.equipment[0])
                .filter(|s| s.extra != 0)
            else {
                return 0.0;
            };
            let kind = mobs
                .values()
                .find(|e| e.mob.uuid == target)
                .map(|e| e.mob.species.name());
            (held, kind)
        };
        self.weapon_bonus(Some(held), kind.unwrap_or("minecraft:player"))
    }

    /// `PREVENT_EQUIPMENT_DROP`: Проклятие утраты.
    pub(super) fn vanishes(&self, stack: &Stack) -> bool {
        stack.extra != 0
            && en::vanishes(
                &self.survival.enchanting,
                &chunkwake_protocol::components::get(stack.extra).enchantments,
            )
    }

    /// `LivingEntity.doHurtEquipment` для слота окна инвентаря; `true` — вещь
    /// изменилась и слот надо переслать.
    pub(super) fn wear_armor(
        &self,
        me: &Online,
        inv: &mut Inventory,
        slot: usize,
        damage: f32,
        cause: Cause,
    ) -> bool {
        let Some(worn) = inv.slots[slot].filter(|_| damage > 0.0) else {
            return false;
        };
        let name = self.item_name(worn.item);
        let Some(info) = self.survival.items.get(worn.item as usize) else {
            return false;
        };
        let extra = chunkwake_protocol::components::get(worn.extra);
        // Компонент `equippable` с `damage_on_hurt`: у элитр он выключен.
        let hurts = match &extra.equippable {
            Some(e) => e.damage_on_hurt,
            None => info.equip.is_some() && name != "minecraft:elytra",
        };
        // `ItemStack.canBeHurtBy`: незеритовую броню огонь не портит.
        if !hurts || cause.is_fire() && name.starts_with("minecraft:netherite_") {
            return false;
        }
        self.wear_slot(
            me.entry.uuid,
            me.entity_id,
            inv,
            slot,
            (damage / 4.0).max(1.0) as i32,
        )
    }

    /// Износ вещи в слоте окна: сломанная пропадает с звуком и осколками.
    fn wear_slot(
        &self,
        uuid: Uuid,
        entity: i32,
        inv: &mut Inventory,
        slot: usize,
        amount: i32,
    ) -> bool {
        let Some(mut worn) = inv.slots[slot] else {
            return false;
        };
        let before = worn.damage;
        if self.wear_player(uuid, &mut worn, amount) {
            // `LivingEntity.entityEventForEquipmentBreak`.
            let event = match slot {
                5 => 49,
                6 => 50,
                7 => 51,
                8 => 52,
                survival::OFFHAND => 48,
                _ => 47,
            };
            let packet = inv::entity_event(self.ids.entity_event, entity, event);
            self.hub.send_about(entity, packet);
            self.award_stat(uuid, "minecraft:broken", self.item_name(worn.item), 1);
            inv.slots[slot] = None;
            return true;
        }
        inv.slots[slot] = Some(worn);
        worn.damage != before
    }

    /// Удар по игроку прошёл: чары оружия бьющего и вещей самого игрока.
    /// Возвращает изношенные слоты.
    pub(super) fn struck_player(
        &self,
        me: &Online,
        inv: &mut Inventory,
        by: u128,
        direct: bool,
    ) -> Vec<usize> {
        let victim = me.entry.uuid.as_u128();
        if direct {
            self.weapon_effects(by, victim, "minecraft:player");
        }
        let mut slots = vec![("mainhand", inv.held_slot())];
        slots.extend(WORN);
        let lists: Vec<_> = slots.iter().map(|&(_, i)| list_of(&inv.slots[i])).collect();
        if lists.iter().all(Vec::is_empty) {
            return Vec::new();
        }
        let gear: Vec<(&str, &[(i32, i32)])> = slots
            .iter()
            .zip(&lists)
            .map(|(&(name, _), l)| (name, l.as_slice()))
            .collect();
        let hit = en::Struck {
            by_victim: true,
            victim: "minecraft:player",
            direct,
        };
        let mut worn = Vec::new();
        for (i, to_attacker, effect, level) in
            en::post_attack(&self.survival.enchanting, &gear, hit, rand::random)
        {
            if let PostEffect::Wear(amount) = effect {
                let slot = slots[i].1;
                let amount = amount.calc(level) as i32;
                if self.wear_slot(me.entry.uuid, me.entity_id, inv, slot, amount) {
                    worn.push(slot);
                }
            } else {
                let (target, other) = if to_attacker {
                    (by, victim)
                } else {
                    (victim, by)
                };
                self.afflict(target, other, effect, level);
            }
        }
        worn
    }

    /// Чары предмета в руке бьющего (`doPostAttackEffectsWithItemSource`).
    fn weapon_effects(&self, by: u128, victim: u128, kind: &str) {
        let Some((_, held)) = self.fighter(by) else {
            return;
        };
        let list = list_of(&held);
        if list.is_empty() {
            return;
        }
        let hit = en::Struck {
            by_victim: false,
            victim: kind,
            direct: true,
        };
        for (_, to_attacker, effect, level) in en::post_attack(
            &self.survival.enchanting,
            &[("mainhand", &list)],
            hit,
            rand::random,
        ) {
            let (target, other) = if to_attacker {
                (by, victim)
            } else {
                (victim, by)
            };
            self.afflict(target, other, effect, level);
        }
    }

    /// Удары по мобам за тик: чары оружия и вещей моба.
    pub(super) fn strike_effects(&self, strikes: Vec<(i32, Vec<(u128, bool)>)>) {
        for (id, hits) in strikes {
            let Some((kind, uuid, gear)) = self
                .sim()
                .mobs
                .lock()
                .unwrap()
                .get(&id)
                .map(|e| (e.mob.species.name(), e.mob.uuid, e.mob.equipment))
            else {
                continue;
            };
            let lists: Vec<_> = gear.iter().map(list_of).collect();
            let armed = lists.iter().any(|l| !l.is_empty());
            for (by, direct) in hits {
                if direct {
                    self.weapon_effects(by, uuid, kind);
                }
                if !armed {
                    continue;
                }
                let gear: Vec<(&str, &[(i32, i32)])> = MOB_WORN
                    .iter()
                    .zip(&lists)
                    .map(|(&n, l)| (n, l.as_slice()))
                    .collect();
                let hit = en::Struck {
                    by_victim: true,
                    victim: kind,
                    direct,
                };
                for (i, to_attacker, effect, level) in
                    en::post_attack(&self.survival.enchanting, &gear, hit, rand::random)
                {
                    if let PostEffect::Wear(amount) = effect {
                        self.wear_mob(id, i, amount.calc(level) as i32);
                    } else {
                        let (target, other) = if to_attacker { (by, uuid) } else { (uuid, by) };
                        self.afflict(target, other, effect, level);
                    }
                }
            }
        }
    }

    /// Износ вещи моба: сломанная пропадает.
    fn wear_mob(&self, id: i32, slot: usize, mut amount: i32) {
        // `EntityDamageItemEvent` мобов: отмена или новый урон.
        if self.wants(Event::MobItemDamage) {
            let worn = self
                .sim()
                .mobs
                .lock()
                .unwrap()
                .get(&id)
                .and_then(|e| e.mob.equipment[slot].map(|s| (e.mob.species, s)));
            let Some((species, worn)) = worn else { return };
            let reply = self.sync_event(Event::MobItemDamage, || {
                format!(
                    "{} {amount}\n{}",
                    entity_events::mob_token(id, species),
                    crate::stack_nbt::to_line(worn, self.item_name(worn.item))
                )
            });
            match reply.as_deref() {
                Some("c") => return,
                Some(r) => amount = r.parse().unwrap_or(amount),
                None => {}
            }
        }
        let broke = {
            let sim = self.sim();
            let mut mobs = sim.mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else { return };
            let Some(mut worn) = e.mob.equipment[slot] else {
                return;
            };
            let broke = self.wear_many(&mut worn, amount);
            e.mob.equipment[slot] = (!broke).then_some(worn);
            broke
        };
        if broke {
            let event = [47, 48, 52, 51, 50, 49][slot];
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, event));
            let place = [0, 5, 1, 2, 3, 4][slot];
            self.hub.send_about(
                id,
                play::set_equipment(self.ids.set_equipment, id, &[(place, None)]),
            );
        }
    }

    /// Действие чар на сущность `target`; `owner` — чьи это чары.
    fn afflict(&self, target: u128, owner: u128, effect: &PostEffect, level: i32) {
        let id = Uuid::from_u128(target);
        let player = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&id)
            .map(|p| (p.entity_id, p.pos, p.on_ground, p.entry.game_mode));
        if player.is_some_and(|p| matches!(p.3, 1 | 3)) {
            return;
        }
        let from = self.command_target(Uuid::from_u128(owner)).map(|t| t.pos);
        match effect {
            PostEffect::Ignite(seconds) => {
                let ticks = (seconds.calc(level) * 20.0) as u32;
                let token = self.token_of(target);
                let Some(ticks) = self.combust(&token, ticks, &self.token_of(owner)) else {
                    return;
                };
                if player.is_some() {
                    self.push_control(id, Control::Ignite(ticks as _));
                } else if let Some(e) = self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .values_mut()
                    .find(|e| e.mob.uuid == target && !e.mob.species.info().fire_immune)
                {
                    e.environment.burning = e.environment.burning.max(ticks as _);
                }
            }
            PostEffect::Effect {
                name,
                duration,
                amplifier,
            } => {
                let Some(&effect) = self.survival.effects.get(name.as_str()) else {
                    return;
                };
                let between = |(lo, hi): &(
                    chunkwake_data::enchanting::LevelValue,
                    chunkwake_data::enchanting::LevelValue,
                )| {
                    let (lo, hi) = (lo.calc(level), hi.calc(level));
                    lo + (hi - lo).max(0.0) * rand::random::<f32>()
                };
                let effect = survival::Effect::plain(
                    effect,
                    between(amplifier).round().max(0.0) as u8,
                    (between(duration) * 20.0).round() as i32,
                );
                if player.is_some() {
                    self.push_control(
                        id,
                        Control::Effect {
                            effect,
                            force: false,
                            command: false,
                        },
                    );
                } else if let Some(e) = self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .values_mut()
                    .find(|e| e.mob.uuid == target)
                {
                    e.mob.add_effect(effect);
                }
            }
            PostEffect::Hurt { kind, min, max } => {
                let (min, max) = (min.calc(level), max.calc(level));
                let amount = min + (max - min).max(0.0) * rand::random::<f32>();
                let kind = survival::intern_name(kind);
                if let Some((entity, pos, on_ground, _)) = player {
                    let cause = Cause::from_damage_type(kind);
                    let blame = survival::Blame::by(owner);
                    if !self.push_control(id, Control::Hurt(amount, cause, from, 0.0, 0, blame)) {
                        return;
                    }
                    // Шипы отбрасывают: их нет в `#no_knockback`.
                    let yields = 1.0 - self.player_attribute(id, "minecraft:knockback_resistance");
                    let Some(from) = from.filter(|_| yields > 0.0) else {
                        return;
                    };
                    let (dx, dz) = (pos[0] - from[0], pos[2] - from[2]);
                    let len = dx.hypot(dz).max(1e-4);
                    let power = 0.4 * yields;
                    let up = if on_ground { power.min(0.4) } else { 0.0 };
                    let vel = [dx / len * power, up, dz / len * power];
                    let owner = Uuid::from_u128(owner);
                    if let Some(vel) = self.pushed(entity, "DAMAGE", owner, vel) {
                        self.hub.send(
                            None,
                            play::set_entity_motion(self.ids.set_entity_motion, entity, vel),
                        );
                    }
                } else {
                    let hurt = {
                        let sim = self.sim();
                        let mut mobs = sim.mobs.lock().unwrap();
                        mobs.iter_mut()
                            .find(|(_, e)| e.mob.uuid == target && e.mob.alive())
                            .and_then(|(&mob, e)| {
                                let mut src = match from {
                                    Some(from) => crate::mobs::Source::at(from, Some(owner)),
                                    None => crate::mobs::Source::of(kind),
                                };
                                src.kind = kind;
                                crate::mobs::hurt(&mut e.mob, amount, src, crate::mobs::KNOCKBACK)
                                    .map(|_| mob)
                            })
                    };
                    if let Some(mob) = hurt {
                        self.hub.send_about(
                            mob,
                            play::hurt_animation(self.ids.hurt_animation, mob, 0.0),
                        );
                        self.refresh_mob(mob);
                    }
                }
            }
            PostEffect::Wear(_) => {}
        }
    }

    // --- обувь ---

    /// `EnchantmentHelper.runLocationChangedEffects` и тик чар: Скорость души и
    /// Ледоход. `true` — ботинки изменились.
    pub(super) fn boots_step(
        &self,
        uuid: Uuid,
        inv: &mut Inventory,
        v: &mut Vitals,
        step: Step,
    ) -> bool {
        let Some(boots) = inv.slots[8].filter(|s| s.extra != 0) else {
            v.soul_speed = 0;
            return false;
        };
        let level = |n: &str| chunkwake_protocol::components::stack_level(boots.extra, n);
        let (soul, frost) = (
            level("minecraft:soul_speed"),
            level("minecraft:frost_walker"),
        );
        if soul <= 0 && frost <= 0 {
            v.soul_speed = 0;
            return false;
        }
        let Some((entity, on_ground)) = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| (p.entity_id, p.on_ground))
        else {
            return false;
        };
        let riding = self.vehicle_of(uuid).is_some();
        if frost > 0 && step.changed_block && on_ground && !riding {
            self.freeze_water(uuid, step.feet, (3 + frost - 1).clamp(0, 16));
        }
        if soul <= 0 || riding || step.flying {
            v.soul_speed = 0;
            return false;
        }
        // `getBlockPosBelowThatAffectsMyMovement`: полблока под ногами.
        let f = step.feet;
        let under = [f[0].floor(), (f[1] - 0.500001).floor(), f[2].floor()].map(|c| c as i32);
        let on_soul = self.block(under).is_some_and(|s| {
            matches!(
                self.state_name(s),
                "minecraft:soul_sand" | "minecraft:soul_soil"
            )
        });
        if on_soul {
            v.soul_speed = soul;
        } else if on_ground {
            v.soul_speed = 0;
        }
        if !on_soul || !on_ground {
            return false;
        }
        if step.moved > 1e-5 && step.tick.is_multiple_of(5) {
            self.soul_trail(f, step.moved);
        }
        step.changed_block
            && !step.creative
            && rand::random::<f32>() < 0.04
            && self.wear_slot(uuid, entity, inv, 8, 1)
    }

    fn soul_trail(&self, feet: [f64; 3], _moved: f64) {
        let particle = self
            .particle_types
            .lock()
            .unwrap()
            .get("minecraft:soul")
            .copied();
        if let Some(particle) = particle {
            let r: [f64; 2] = rand::random();
            let at = [
                feet[0] + (r[0] - 0.5) * 0.6,
                feet[1] + 0.1,
                feet[2] + (r[1] - 0.5) * 0.6,
            ];
            self.hub.send(
                None,
                play::level_particles(
                    self.ids.level_particles,
                    particle,
                    false,
                    at,
                    [0.0, 0.1, 0.0],
                    1.0,
                    0,
                ),
            );
        }
        if rand::random::<f32>() < 0.35 {
            self.play_sound(
                None,
                "minecraft:particle.soul_escape",
                crate::sounds::PLAYERS,
                feet,
                0.6,
                0.6 + rand::random::<f32>() * 0.4,
            );
        }
    }

    /// `replace_disk` Ледохода: стоячая вода без сущностей становится
    /// инеистым льдом (`EntityBlockFormEvent`).
    fn freeze_water(&self, uuid: Uuid, feet: [f64; 3], radius: i32) {
        let defaults = &self.survival.block_defaults;
        let (Some(&ice), Some(&water)) = (
            defaults.get("minecraft:frosted_ice"),
            defaults.get("minecraft:water"),
        ) else {
            return;
        };
        for pos in frost_disk(feet, radius) {
            let above = [pos[0], pos[1] + 1, pos[2]];
            if self.block(pos) != Some(water)
                || !self
                    .block(above)
                    .is_some_and(|s| self.state_name(s).ends_with("air"))
                || self.cell_occupied(pos)
            {
                continue;
            }
            if self.form_block_by(pos, ice, &format!("P:{uuid}")) {
                self.schedule(pos, rand::Rng::gen_range(&mut rand::thread_rng(), 60..=120));
                self.emit_vibration_from(
                    pos.map(|c| f64::from(c) + 0.5),
                    "minecraft:block_place",
                    uuid,
                );
            }
        }
    }

    /// `Level.isUnobstructed`: игроки и мобы в клетке мешают льду.
    fn cell_occupied(&self, pos: [i32; 3]) -> bool {
        let c = pos.map(f64::from);
        let inside = |p: [f64; 3], w: f64, h: f64| {
            p[0] + w / 2.0 > c[0]
                && p[0] - w / 2.0 < c[0] + 1.0
                && p[2] + w / 2.0 > c[2]
                && p[2] - w / 2.0 < c[2] + 1.0
                && p[1] + h > c[1]
                && p[1] < c[1] + 1.0
        };
        let dim = self.active_dim();
        let players = self.hub.players.lock().unwrap();
        if players
            .values()
            .any(|p| p.dimension == dim && p.entry.game_mode != 3 && inside(p.pos, 0.6, 1.8))
        {
            return true;
        }
        drop(players);
        let sim = self.sim();
        let mobs = sim.mobs.lock().unwrap();
        mobs.values().any(|e| {
            let near = (e.mob.pos[0] - c[0]).abs() < 8.0 && (e.mob.pos[2] - c[2]).abs() < 8.0;
            near && {
                let (w, h) = e.mob.size();
                inside(e.mob.pos, w, h)
            }
        })
    }

    fn frosted_around(&self, pos: [i32; 3]) -> Vec<[i32; 3]> {
        (0..6)
            .map(|d| crate::redstone::step(pos, d))
            .filter(|&p| {
                self.block(p)
                    .is_some_and(|s| self.state_name(s) == "minecraft:frosted_ice")
            })
            .collect()
    }

    /// `FrostedIceBlock.tick`: тает на свету от краёв к середине.
    pub(super) fn frosted_ice_tick(&self, pos: [i32; 3], state: u32) {
        let delay = || rand::Rng::gen_range(&mut rand::thread_rng(), 20..=40);
        let age = |s: u32| {
            self.survival
                .placement
                .prop(s, "age")
                .and_then(|a| a.parse::<i32>().ok())
                .unwrap_or(0)
        };
        if rand::random::<u32>().is_multiple_of(3) || self.frosted_around(pos).len() < 4 {
            let light = if self.active_dim() == Dimension::End {
                self.with_world(|w| w.block_light_at(pos).map(i32::from))
            } else {
                self.raw_brightness_at(pos)
            };
            if light.unwrap_or(0) > 11 - age(state) - 1 && self.slightly_melt(pos, state) {
                for near in self.frosted_around(pos) {
                    let Some(s) = self.block(near) else { continue };
                    if !self.slightly_melt(near, s) {
                        self.schedule(near, delay());
                    }
                }
                return;
            }
        }
        self.schedule(pos, delay());
    }

    /// `slightlyMelt`: на стадию старше; `true` — растаял совсем.
    fn slightly_melt(&self, pos: [i32; 3], state: u32) -> bool {
        let pl = &self.survival.placement;
        let next = match pl.prop(state, "age") {
            Some("0") => "1",
            Some("1") => "2",
            Some("2") => "3",
            _ => {
                self.melt(pos);
                return true;
            }
        };
        if let Some(next) = pl.with_prop(state, "age", next) {
            self.set_with_event(Event::BlockFade, pos, next, String::new);
        }
        false
    }

    /// `IceBlock.melt`: вода, а в Незере — пусто. Соседний инеистый лёд, у
    /// которого осталось меньше двух соседей, тает следом (`neighborChanged`).
    fn melt(&self, pos: [i32; 3]) {
        let water = self.survival.block_defaults.get("minecraft:water").copied();
        let to = match water {
            Some(w) if self.active_dim() != Dimension::Nether => w,
            _ => AIR,
        };
        let mut queue = vec![pos];
        while let Some(pos) = queue.pop() {
            if !self
                .block(pos)
                .is_some_and(|s| self.state_name(s) == "minecraft:frosted_ice")
                || !self.fade_block(pos, to)
            {
                continue;
            }
            for near in self.frosted_around(pos) {
                if self.frosted_around(near).len() < 2 {
                    queue.push(near);
                }
            }
        }
    }

    /// `IceBlock.playerDestroy`: сломанный без шёлка лёд над опорой или
    /// жидкостью оставляет воду.
    pub(super) fn ice_broken(&self, pos: [i32; 3], old: u32, held: Slot) {
        if !matches!(
            self.state_name(old),
            "minecraft:ice" | "minecraft:frosted_ice"
        ) || self.active_dim() == Dimension::Nether
            || held.is_some_and(|s| {
                chunkwake_protocol::components::stack_level(s.extra, "minecraft:silk_touch") > 0
            })
        {
            return;
        }
        let below = [pos[0], pos[1] - 1, pos[2]];
        let holds = self.block(below).is_some_and(|s| {
            chunkwake_world::has_flag(s, chunkwake_world::flags::SOLID)
                || matches!(self.state_name(s), "minecraft:water" | "minecraft:lava")
        });
        if holds && let Some(&water) = self.survival.block_defaults.get("minecraft:water") {
            self.set_block(pos, water);
            self.wake_near(pos);
        }
    }

    // --- ветер и выпад ---

    /// Порыв ветра (`wind_burst`): булава после падения подбрасывает всех
    /// вокруг, и самого владельца. Урона нет, блоки только срабатывают.
    pub(super) fn mace_wind(&self, at: [f64; 3], level: i32) {
        if level <= 0 {
            return;
        }
        let power = match level {
            1 => 1.2,
            2 => 1.75,
            3 => 2.2,
            n => 1.5 + 0.35 * f64::from(n - 1),
        };
        self.gust(at, 3.5, power);
        self.trigger_blocks(at, 3.5);
        let particle = self
            .particle_types
            .lock()
            .unwrap()
            .get("minecraft:gust_emitter_large")
            .copied();
        if let Some(particle) = particle {
            self.hub.send(
                None,
                play::level_particles(
                    self.ids.level_particles,
                    particle,
                    false,
                    at,
                    [0.0; 3],
                    0.0,
                    1,
                ),
            );
        }
        self.play_sound(
            None,
            "minecraft:entity.wind_charge.wind_burst",
            crate::sounds::BLOCKS,
            at,
            1.0,
            1.0,
        );
        self.emit_vibration(at, "minecraft:explode");
    }

    /// `ServerExplosion.hurtEntities` без урона: толчок от центра к глазам.
    fn gust(&self, center: [f64; 3], radius: f64, multiplier: f64) {
        let push = |feet: [f64; 3], size: (f64, f64), eye: f64| {
            let far = (0..3)
                .map(|i| (feet[i] - center[i]).powi(2))
                .sum::<f64>()
                .sqrt();
            let dist = far / (radius * 2.0);
            if dist > 1.0 {
                return None;
            }
            let head = [feet[0], feet[1] + eye, feet[2]];
            let d: [f64; 3] = std::array::from_fn(|i| head[i] - center[i]);
            let len = d.iter().map(|v| v * v).sum::<f64>().sqrt();
            if len < 1e-6 {
                return None;
            }
            let power = (1.0 - dist) * self.explosion_exposure(center, feet, size) * multiplier;
            Some(d.map(|v| v / len * power))
        };
        let dim = self.active_dim();
        let players: Vec<(Uuid, [f64; 3])> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.dimension == dim && p.entry.game_mode != 3)
            .map(|p| (p.entry.uuid, p.pos))
            .collect();
        for (uuid, feet) in players {
            if self.abilities(uuid).flying {
                continue;
            }
            let yields =
                1.0 - self.player_attribute(uuid, "minecraft:explosion_knockback_resistance");
            if let Some(v) = push(feet, crate::mobs::PLAYER_SIZE, EYE_HEIGHT) {
                self.push_control(uuid, Control::Velocity(v.map(|c| c * yields)));
            }
        }
        let sim = self.sim();
        let mut mobs = sim.mobs.lock().unwrap();
        for e in mobs.values_mut().filter(|e| e.mob.alive()) {
            let near = (0..3).all(|i| (e.mob.pos[i] - center[i]).abs() <= radius * 2.0);
            if near && let Some(v) = push(e.mob.pos, e.mob.size(), e.mob.eye_height()) {
                for (vel, add) in e.mob.vel.iter_mut().zip(v) {
                    *vel += add;
                }
            }
        }
    }

    /// `BlockInteraction.TRIGGER`: ветер открывает двери, люки и калитки,
    /// нажимает кнопки, дёргает рычаги и задувает свечи.
    pub(super) fn trigger_blocks(&self, center: [f64; 3], radius: f64) {
        let reach = radius * 1.3 * 4.0 / 3.0;
        let o = center.map(|c| c.floor() as i32);
        let n = reach.ceil() as i32;
        let pl = &self.survival.placement;
        for x in -n..=n {
            for y in -n..=n {
                for z in -n..=n {
                    let pos = [o[0] + x, o[1] + y, o[2] + z];
                    let d = (0..3)
                        .map(|i| (f64::from(pos[i]) + 0.5 - center[i]).powi(2))
                        .sum::<f64>()
                        .sqrt();
                    // Луч теряет силу случайно: 0.7–1.3 радиуса.
                    if d > radius * (0.7 + 0.6 * rand::random::<f64>()) * 4.0 / 3.0 {
                        continue;
                    }
                    let Some(state) = self.block(pos).filter(|&s| s != AIR) else {
                        continue;
                    };
                    let name = self.state_name(state).to_owned();
                    let off = |key: &str| pl.prop(state, key) == Some("false");
                    if name.ends_with("_door")
                        || name.ends_with("_trapdoor")
                        || name.ends_with("_fence_gate")
                    {
                        // `BlockSetType.canOpenByWindCharge`: железо не поддаётся.
                        if name.starts_with("minecraft:iron_")
                            || !off("powered")
                            || pl.prop(state, "half") == Some("upper")
                        {
                            continue;
                        }
                        self.blow_open(pos, state);
                    } else if crate::redstone::is_button(&name) {
                        if off("powered")
                            && let Some(on) = pl.with_prop(state, "powered", "true")
                        {
                            self.set_block(pos, on);
                            let (sound, v, p) = crate::redstone::click_sound(&name, true);
                            self.block_sound(None, &sound, pos, v, p);
                            self.schedule(
                                pos,
                                if name.ends_with("stone_button") {
                                    20
                                } else {
                                    30
                                },
                            );
                            self.update_power(on, pos);
                        }
                    } else if name == "minecraft:lever" {
                        let on = off("powered");
                        if let Some(next) =
                            pl.with_prop(state, "powered", if on { "true" } else { "false" })
                        {
                            self.set_block(pos, next);
                            let pitch = if on { 0.6 } else { 0.5 };
                            self.block_sound(None, "minecraft:block.lever.click", pos, 0.3, pitch);
                            self.update_power(next, pos);
                        }
                    } else if name.contains("candle")
                        && pl.prop(state, "lit") == Some("true")
                        && let Some(out) = pl.with_prop(state, "lit", "false")
                    {
                        self.set_block(pos, out);
                        self.block_sound(None, "minecraft:block.candle.extinguish", pos, 1.0, 1.0);
                    }
                }
            }
        }
    }

    /// Дверь, люк или калитка от ветра: открыть закрытое и наоборот.
    fn blow_open(&self, pos: [i32; 3], state: u32) {
        let pl = &self.survival.placement;
        let Some(action) = toggle_action(pl, state) else {
            return;
        };
        self.set_block(pos, action.next);
        if let Some(o) = pl
            .partner(state)
            .filter(|_| self.state_name(state).ends_with("_door"))
        {
            let p = [pos[0] + o[0], pos[1] + o[1], pos[2] + o[2]];
            let value = if action.opening { "true" } else { "false" };
            if let Some(next) = self
                .block(p)
                .filter(|&s| pl.name(s) == pl.name(state))
                .and_then(|s| pl.with_prop(s, "open", value))
            {
                self.set_block(p, next);
            }
        }
        self.block_sound(None, &action.sound, pos, 1.0, crate::sounds::pitch_09());
        self.emit_vibration(pos.map(|c| f64::from(c) + 0.5), action.vibration);
    }

    /// `EnchantmentHelper.doLungeEffects`: Выпад копья бросает вперёд за еду.
    pub(super) fn lunge(
        &self,
        uuid: Uuid,
        inv: &mut Inventory,
        v: &mut Vitals,
        creative: bool,
        yaw: f32,
    ) -> bool {
        let slot = inv.held_slot();
        let level = inv.slots[slot].map_or(0, |s| {
            chunkwake_protocol::components::stack_level(s.extra, "minecraft:lunge")
        });
        if level <= 0 || !creative && v.food < 7 || self.vehicle_of(uuid).is_some() {
            return false;
        }
        let Some((entity, feet, gliding)) = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| (p.entity_id, p.pos, p.gliding))
        else {
            return false;
        };
        let wet = self
            .block(feet.map(|c| c.floor() as i32))
            .is_some_and(|s| self.environment_kind(Some(s)) & crate::environment::WATER != 0);
        if gliding || wet {
            return false;
        }
        // `EntityLungeEvent` отменяет только сам рывок: звук и расход остаются.
        if let Some(strength) = self.lunge_power(uuid, level) {
            let power = 0.458 * f64::from(strength);
            let (_, _, pitch) = self.player_at(uuid).unwrap_or_default();
            let flat = f64::from(pitch).to_radians().cos() * power;
            let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
            self.push_control(uuid, Control::Velocity([-sin * flat, 0.0, cos * flat]));
        }
        let n = 1 + rand::random::<u32>() % 3;
        self.play_sound(
            None,
            &format!("minecraft:item.spear.lunge_{n}"),
            crate::sounds::PLAYERS,
            feet,
            1.0,
            1.0,
        );
        if creative {
            return false;
        }
        self.exhaust(uuid, v, 4.0 * level as f32, "ENCHANTMENT_EFFECT");
        self.wear_slot(uuid, entity, inv, slot, 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frost_walker_disk_grows_with_level() {
        let one = frost_disk([0.5, 64.0, 0.5], 3);
        assert!(one.contains(&[0, 63, 0]) && one.contains(&[2, 63, 2]));
        assert!(!one.contains(&[3, 63, 0]), "центр ровно в трёх блоках");
        assert_eq!(one.len(), 25);
        assert!(frost_disk([0.5, 64.0, 0.5], 4).len() > one.len());
    }
}
