//! Удары игрока по мобам: ближний бой, булава, копьё, размах.

use super::*;

/// `Player.attack`: сила удара по заряду и признак крита.
#[derive(Clone, Copy, Debug)]
pub(in crate::play) struct MeleeHit {
    pub scale: f32,
    pub crit: bool,
    /// `LivingEntity.isFallFlying`: ломает smash-атаку булавы.
    pub gliding: bool,
    /// Атрибут `attack_damage`: рука, оружие, эффекты, модификаторы.
    pub base: f32,
    /// Добавка `attack_knockback` к отбрасыванию (`getKnockback` / 2).
    pub push: f64,
    /// Удар от плагина: `Player.attack` без проверки дальности.
    pub far: bool,
}

/// Толчок игрока ударом: `LivingEntity.hurtServer` отбрасывает на 0.4 от
/// атакующего, затем `causeExtraKnockback` гасит это вдвое и добавляет `extra`
/// по его взгляду. `yields` — доля, которую пропускает `knockback_resistance`.
pub(super) fn melee_push(
    away: [f64; 2],
    yaw: f32,
    extra: f64,
    yields: f64,
    on_ground: bool,
) -> Option<[f64; 3]> {
    let len = away[0].hypot(away[1]);
    let mut vel = [0.0; 3];
    let base = mb::KNOCKBACK * yields;
    if len > 1e-6 && base > 0.0 {
        vel = [
            away[0] / len * base,
            if on_ground { base.min(0.4) } else { 0.0 },
            away[1] / len * base,
        ];
    }
    let extra = extra * yields;
    if extra > 0.0 {
        let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
        vel = [
            vel[0] / 2.0 - sin * extra,
            if on_ground {
                (vel[1] / 2.0 + extra).min(0.4)
            } else {
                vel[1]
            },
            vel[2] / 2.0 + cos * extra,
        ];
    }
    (vel != [0.0; 3]).then_some(vel)
}

/// `Player.doSweepAttack`: база урона, заряд и Sweeping Edge.
#[derive(Clone, Copy, Debug)]
pub(in crate::play) struct SweepHit {
    pub scale: f32,
    pub slot: usize,
    /// Урон предмета без чар (`1 + attack_damage`).
    pub item_damage: f32,
    /// Бонус Остроты (`getEnchantedDamage`).
    pub weapon: Slot,
    pub sweeping: i32,
    /// Уровень `minecraft:breach` у меча (обычно 0 — Breach только на булаве).
    pub breach: i32,
}

#[own_unit]
impl PlayPlan {
    /// `/summon minecraft:item <pos> {Item:{...}}`: `ItemEntity` с готовой
    /// стопкой, как `SummonCommand.createEntity`.
    pub(in crate::play) fn summon_item_nbt(
        &self,
        pos: [f64; 3],
        nbt: Option<&Compound>,
    ) -> Option<i32> {
        let stack = nbt
            .and_then(|n| n.get("Item").and_then(Tag::as_compound))
            .and_then(|c| crate::stack_nbt::from_nbt(c, |name| self.item_id(name)))
            .or_else(|| self.item_id("minecraft:stone").map(|i| Stack::new(i, 1)))?;
        Some(self.drop_item(pos, [0.0; 3], stack, std::time::Duration::ZERO))
    }

    /// Пометить убийцу для добычи/статистики (стрелы, трезубец, riptide).
    pub(in crate::play) fn set_mob_killer(
        &self,
        id: i32,
        uuid: Uuid,
        slot: i32,
        damage: Option<&'static str>,
    ) {
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.killer = Some((uuid, slot));
            e.killer_damage = damage;
        }
    }

    /// `Player.startAutoSpinAttack`: урон по мобам вокруг и пометка убийцы.
    pub(in crate::play) fn riptide_spin(&self, uuid: Uuid, feet: [f64; 3], level: i32) {
        let radius = 3.0 + 0.5 * f64::from(level);
        let mut hits = Vec::new();
        let near = |p: [f64; 3]| {
            ((p[0] - feet[0]).powi(2) + (p[1] - feet[1]).powi(2) + (p[2] - feet[2]).powi(2)).sqrt()
                <= radius
        };
        // `checkAutoSpinAttack`: плагины решают по каждой цели до замка.
        let mut spared = Vec::new();
        if self.wants(Event::SpinAttack) {
            let targets: Vec<i32> = self
                .sim()
                .mobs
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, e)| near(e.mob.pos))
                .map(|(&id, _)| id)
                .collect();
            spared = targets
                .into_iter()
                .filter(|&id| !self.spin_allowed(uuid, id))
                .collect();
        }
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter_mut() {
                let p = e.mob.pos;
                if !near(p) || spared.contains(&id) {
                    continue;
                }
                let dead = crate::mobs::hurt(
                    &mut e.mob,
                    8.0,
                    crate::mobs::Source::at(feet, Some(uuid.as_u128()))
                        .kind("minecraft:player_attack"),
                    0.3,
                )
                .is_some_and(|dead| dead);
                if dead {
                    e.killer = Some((uuid, -1));
                    e.killer_damage = Some("minecraft:trident");
                }
                hits.push((id, p, dead));
            }
        }
        for (id, pos, dead) in hits {
            self.hub
                .send(None, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
            if dead {
                self.emit_vibration(pos, "minecraft:entity_die");
            }
        }
    }

    /// Урон удара игрока: `base × (0.2 + scale²·0.8)`, крит ×1.5,
    /// бонус чар (`magicBoost`) масштабируется отдельно.
    pub(in crate::play) fn melee_damage(base: f32, bonus: f32, scale: f32, crit: bool) -> f32 {
        let scale = scale.clamp(0.0, 1.0);
        let mut damage = base * (0.2 + scale * scale * 0.8);
        if crit {
            damage *= 1.5;
        }
        damage + bonus * scale
    }

    /// `Player.doSweepAttack`: `1 + sweeping_damage_ratio × item_damage`
    /// плюс бонус чар, затем всё умножается на заряд. Sweeping Edge даёт
    /// `level / (level + 1)` (`minecraft:sweeping_edge` в данных 26.3).
    /// `MaceItem.getAttackDamageBonus` без чар: 4×падение до 3 блоков,
    /// 12 + 2×(h−3) до 8, дальше 22 + (h−8).
    pub(in crate::play) fn mace_smash_bonus(fall: f32) -> f32 {
        if fall <= 3.0 {
            4.0 * fall
        } else if fall <= 8.0 {
            12.0 + 2.0 * (fall - 3.0)
        } else {
            22.0 + fall - 8.0
        }
    }

    /// Бонус булавы с Density: `getAttackDamageBonus` плюс
    /// `smash_damage_per_fallen_block × fall` (`0.5 × уровень`).
    pub(in crate::play) fn mace_smash_damage(fall: f32, density: i32) -> f32 {
        Self::mace_smash_bonus(fall) + 0.5 * density.max(0) as f32 * fall
    }

    pub(in crate::play) fn sweep_damage(
        item_damage: f32,
        sharpness: f32,
        sweeping: i32,
        scale: f32,
    ) -> f32 {
        let ratio = if sweeping > 0 {
            f64::from(sweeping) / f64::from(sweeping + 1)
        } else {
            0.0
        };
        let base = 1.0 + ratio as f32 * item_damage + sharpness;
        base * scale.clamp(0.0, 1.0)
    }

    /// Заряд и крит удара: `Player.attack` передаёт их в урон и эффекты.
    pub(in crate::play) fn melee_hit(
        &self,
        uuid: Uuid,
        inv: &Inventory,
        vitals: &Vitals,
        passenger: bool,
        gliding: bool,
    ) -> MeleeHit {
        let value = |name: &str| self.session_attribute(uuid, name, inv, &vitals.effects);
        let speed = value("minecraft:attack_speed") as f32;
        let scale = vitals.attack_scale(speed);
        let (pos, on_ground) = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map_or(([0.0; 3], true), |p| (p.pos, p.on_ground));
        // `fallDistance > 0`: крит только на падении, не на подъёме прыжка.
        let crit = scale > 0.9
            && vitals.fall_distance() > 0.0
            && !on_ground
            && !self.standing_in_water(pos)
            && !self.on_climbable(pos)
            && self.effect_amp(vitals, "minecraft:blindness").is_none()
            && !vitals.sprinting
            && !passenger;
        MeleeHit {
            scale,
            crit,
            gliding,
            base: value("minecraft:attack_damage") as f32,
            push: value("minecraft:attack_knockback") / 2.0,
            far: false,
        }
    }

    /// `Entity.onClimbable`: лестницы, лианы и подмостки.
    pub(super) fn on_climbable(&self, feet: [f64; 3]) -> bool {
        let p = [
            feet[0].floor() as i32,
            feet[1].floor() as i32,
            feet[2].floor() as i32,
        ];
        [p, [p[0], p[1] + 1, p[2]]].iter().any(|&q| {
            self.block(q).is_some_and(|s| {
                matches!(
                    self.state_name(s),
                    "minecraft:ladder"
                        | "minecraft:vine"
                        | "minecraft:scaffolding"
                        | "minecraft:twisting_vines"
                        | "minecraft:twisting_vines_plant"
                        | "minecraft:weeping_vines"
                        | "minecraft:weeping_vines_plant"
                        | "minecraft:cave_vines"
                        | "minecraft:cave_vines_plant"
                )
            })
        })
    }

    /// Удар игрока по мобу (`Player.attack`). Возвращает слот оружия, если оно износилось.
    /// `MaceItem.smashAttack`: звук, частицы и отбрасывание живых в радиусе
    /// 3.5 блока; сила `(3.5 − d) × 0.7`, на падении > 5 — вдвое.
    pub(super) fn mace_smash(&self, target: i32, user: [f64; 3], fall: f32, on_ground: bool) {
        let heavy = fall > 5.0;
        let sound = if on_ground {
            if heavy {
                "minecraft:item.mace.smash_ground_heavy"
            } else {
                "minecraft:item.mace.smash_ground"
            }
        } else {
            "minecraft:item.mace.smash_air"
        };
        self.play_sound(None, sound, crate::sounds::PLAYERS, user, 1.0, 1.0);
        let mut mobs = self.sim().mobs.lock().unwrap();
        let Some(at) = mobs.get(&target).map(|e| e.mob.pos) else {
            return;
        };
        self.hub.send(
            None,
            play::level_event(
                self.ids.level_event,
                2013,
                [
                    at[0].floor() as i32,
                    at[1].floor() as i32,
                    at[2].floor() as i32,
                ],
                750,
                false,
            ),
        );
        let multiplier = if heavy { 2.0 } else { 1.0 };
        for (&id, e) in mobs.iter_mut() {
            if id == target || !e.mob.alive() {
                continue;
            }
            let d = [
                e.mob.pos[0] - at[0],
                e.mob.pos[1] - at[1],
                e.mob.pos[2] - at[2],
            ];
            let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if dist > 3.5 || dist < 1e-4 {
                continue;
            }
            let power = (3.5 - dist) * 0.7 * multiplier;
            e.mob.vel[0] += d[0] / dist * power;
            e.mob.vel[1] += 0.7;
            e.mob.vel[2] += d[2] / dist * power;
        }
    }

    /// `LivingEntity.getAttackRangeWith`: компонент предмета или
    /// `AttackRange.defaultFor` (дальность взаимодействия).
    pub(super) fn attack_range_for(&self, held: Slot) -> chunkwake_data::world::AttackRangeInfo {
        held.and_then(|s| self.survival.items.get(s.item as usize))
            .and_then(|i| i.attack_range)
            .unwrap_or(chunkwake_data::world::AttackRangeInfo::ENTITY)
    }

    /// `AttackRange.isInRange` для рамки цели: расстояние от глаз до ближайшей
    /// точки AABB в пределах `[min − margin, max + margin]`.
    pub(super) fn in_attack_range(
        &self,
        eye: [f64; 3],
        pos: [f64; 3],
        size: (f64, f64),
        range: chunkwake_data::world::AttackRangeInfo,
        creative: bool,
        mob: bool,
    ) -> bool {
        let min = f64::from(range.effective_min(creative, mob) - range.hitbox_margin);
        let max = f64::from(range.effective_max(creative, mob) + range.hitbox_margin);
        let d2: f64 = (0..3)
            .map(|i| {
                let lo = match i {
                    0 | 2 => pos[i] - size.0 / 2.0,
                    1 => pos[i],
                    _ => unreachable!(),
                };
                let hi = match i {
                    0 | 2 => pos[i] + size.0 / 2.0,
                    1 => pos[i] + size.1,
                    _ => unreachable!(),
                };
                let c = eye[i].clamp(lo, hi);
                (eye[i] - c).powi(2)
            })
            .sum();
        let d = d2.sqrt();
        d >= min.max(0.0) && d <= max
    }

    /// Первый блок на луче (`ClipContext.Block.COLLIDER`).
    pub(super) fn ray_blocked(&self, eye: [f64; 3], dir: [f64; 3], max: f64) -> Option<f64> {
        let mut d = 0.0;
        while d <= max {
            let c = [
                (eye[0] + dir[0] * d).floor() as i32,
                (eye[1] + dir[1] * d).floor() as i32,
                (eye[2] + dir[2] * d).floor() as i32,
            ];
            if self
                .block(c)
                .is_some_and(|s| !self.shape_at(Some(s), c).is_empty())
            {
                return Some(d);
            }
            d += 0.1;
        }
        None
    }

    /// `LivingEntity.stabAttack` для набора целей: урон `deals_damage`,
    /// отбрасывание `deals_knockback`, звук удара и анимация.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn stab_targets(
        &self,
        uuid: Uuid,
        eye: [f64; 3],
        yaw: f32,
        slot: usize,
        ids: &[i32],
        damage: f32,
        weapon: Stack,
        deals_knockback: bool,
        knockback_level: i32,
    ) -> usize {
        let power = 0.4 + 0.5 * f64::from(knockback_level.max(0));
        let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
        let mut hits = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for &id in ids {
                let Some(e) = mobs.get_mut(&id) else { continue };
                if !e.mob.alive() {
                    continue;
                }
                let mut died = false;
                let bonus = self.weapon_bonus(Some(weapon), e.mob.species.name());
                let mut hit = mb::hurt(
                    &mut e.mob,
                    damage + bonus,
                    mb::Source::at(eye, Some(uuid.as_u128())).kind("minecraft:player_attack"),
                    mb::KNOCKBACK,
                )
                .is_some_and(|d| {
                    died = d;
                    true
                });
                if died {
                    e.killer = Some((uuid, slot as i32));
                    e.killer_damage = None;
                }
                if deals_knockback {
                    // `causeExtraKnockback(target, 0.4 + getKnockback)`.
                    mb::knockback(&mut e.mob, power, sin, -cos);
                    hit = true;
                }
                if hit {
                    hits.push((
                        id,
                        died,
                        e.mob.pos,
                        e.mob.sound(if died { "death" } else { "hurt" }),
                        e.mob.volume(),
                        e.mob.is_baby(),
                        sound_source(e.mob.species),
                    ));
                }
            }
        }
        for (id, died, pos, sound, volume, baby, source) in &hits {
            self.hub
                .send_about(*id, play::hurt_animation(self.ids.hurt_animation, *id, yaw));
            self.refresh_mob(*id);
            self.play_sound(None, sound, *source, *pos, *volume, mob_pitch(*baby));
            self.emit_vibration_from(*pos, "minecraft:entity_damage", uuid);
            if *died {
                self.emit_vibration_from(*pos, "minecraft:entity_die", uuid);
                self.hub
                    .send_about(*id, inv::entity_event(self.ids.entity_event, *id, 3));
            }
        }
        hits.len()
    }

    /// `PiercingWeapon.attack`: удар копьём вдоль взгляда по всем целям в
    /// `attack_range`; урон — `ATTACK_DAMAGE` без заряда атаки.
    pub(in crate::play) fn piercing_attack(
        &self,
        uuid: Uuid,
        inv: &mut Inventory,
        vitals: &mut Vitals,
        creative: bool,
    ) -> bool {
        let slot = inv.held_slot();
        let Some(stack) = inv.slots[slot] else {
            return false;
        };
        let Some(item) = self.survival.items.get(stack.item as usize) else {
            return false;
        };
        let Some(piercing) = item.piercing else {
            return false;
        };
        let Some((feet, yaw, pitch)) = self.player_at(uuid) else {
            return false;
        };
        let eye = super::eye_of(feet);
        let dir = crate::arrows::aim(f64::from(yaw), f64::from(pitch), 0.0);
        let range = item.attack_range.unwrap_or_default();
        let margin = f64::from(range.hitbox_margin);
        let min = (f64::from(range.effective_min(creative, false)) - margin).max(0.0);
        let max = f64::from(range.effective_max(creative, false)) + margin;
        let blocked = self.ray_blocked(eye, dir, max);
        let mut targets = Vec::new();
        {
            let mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter() {
                if !e.mob.alive() {
                    continue;
                }
                let size = e.mob.size();
                let Some(t) = ray_aabb(eye, dir, e.mob.pos, size, margin) else {
                    continue;
                };
                if t < min || t > max || blocked.is_some_and(|b| b < t) {
                    continue;
                }
                targets.push((t, id));
            }
        }
        targets.sort_by(|a, b| a.0.total_cmp(&b.0));
        let level = |n: &str| chunkwake_protocol::components::stack_level(stack.extra, n);
        let ids: Vec<i32> = targets.into_iter().map(|(_, id)| id).collect();
        let hit = self.stab_targets(
            uuid,
            eye,
            yaw,
            slot,
            &ids,
            1.0 + item.attack,
            stack,
            piercing.deals_knockback,
            level("minecraft:knockback"),
        );
        if hit > 0
            && !creative
            && let Some(mut worn) = inv.slots[slot]
        {
            for _ in 0..hit {
                if self.wear_player(uuid, &mut worn, 1) {
                    inv.slots[slot] = None;
                    break;
                }
            }
            if inv.slots[slot].is_some() {
                inv.slots[slot] = Some(worn);
            }
        }
        if hit > 0
            && let Some(s) = piercing.hit_sound
        {
            self.play_sound(None, s, crate::sounds::PLAYERS, eye, 1.0, 1.0);
        }
        if let Some(s) = piercing.sound {
            self.play_sound(None, s, crate::sounds::PLAYERS, eye, 1.0, 1.0);
        }
        let lunged = self.lunge(uuid, inv, vitals, creative, yaw);
        vitals.reset_attack();
        hit > 0 || lunged
    }

    /// `KineticWeapon.damageEntities`: пока копьё удерживают, цели вдоль
    /// взгляда получают урон `ATTACK_DAMAGE + floor(относительная скорость ×
    /// damage_multiplier)` и отбрасывание/снятие с транспорта по условиям.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::play) fn kinetic_strike(
        &self,
        uuid: Uuid,
        entity: i32,
        inv: &mut Inventory,
        ticks_used: i32,
        attacker_speed: f64,
        creative: bool,
        recent: &mut HashMap<i32, Instant>,
    ) -> bool {
        let slot = inv.held_slot();
        let Some(stack) = inv.slots[slot] else {
            return false;
        };
        let Some(item) = self.survival.items.get(stack.item as usize) else {
            return false;
        };
        let Some(kinetic) = item.kinetic else {
            return false;
        };
        if ticks_used < kinetic.delay_ticks {
            return false;
        }
        let ticks = ticks_used - kinetic.delay_ticks;
        let factor = 1.0;
        let Some((feet, yaw, pitch)) = self.player_at(uuid) else {
            return false;
        };
        let eye = super::eye_of(feet);
        let dir = crate::arrows::aim(f64::from(yaw), f64::from(pitch), 0.0);
        let range = item.attack_range.unwrap_or_default();
        let margin = f64::from(range.hitbox_margin);
        let min = (f64::from(range.effective_min(creative, false)) - margin).max(0.0);
        let max = f64::from(range.effective_max(creative, false)) + margin;
        let blocked = self.ray_blocked(eye, dir, max);
        let cooldown = Duration::from_millis((kinetic.contact_cooldown_ticks.max(0) as u64) * 50);
        let base = 1.0 + item.attack;
        let level = |n: &str| chunkwake_protocol::components::stack_level(stack.extra, n);
        let mut chosen: Vec<(i32, f32, bool, bool)> = Vec::new();
        {
            let mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter() {
                if !e.mob.alive() {
                    continue;
                }
                let size = e.mob.size();
                let Some(t) = ray_aabb(eye, dir, e.mob.pos, size, margin) else {
                    continue;
                };
                if t < min || t > max || blocked.is_some_and(|b| b < t) {
                    continue;
                }
                if recent.get(&id).is_some_and(|at| at.elapsed() < cooldown) {
                    continue;
                }
                // `rememberStabbedEntity` — до проверки условий.
                recent.insert(id, Instant::now());
                let target_speed = (0..3).map(|i| dir[i] * e.mob.vel[i] * 20.0).sum::<f64>();
                let relative = (attacker_speed - target_speed).max(0.0);
                let knockback = kinetic
                    .knockback
                    .is_some_and(|c| c.test(ticks, attacker_speed, relative, factor));
                let damage = kinetic
                    .damage
                    .is_some_and(|c| c.test(ticks, attacker_speed, relative, factor));
                if !knockback && !damage {
                    continue;
                }
                let amount =
                    f64::from(base) + (relative * f64::from(kinetic.damage_multiplier)).floor();
                let bonus = self.weapon_bonus(Some(stack), e.mob.species.name());
                chosen.push((id, (amount as f32) + bonus, damage, knockback));
            }
        }
        if chosen.is_empty() {
            return false;
        }
        let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
        let power = 0.4 + 0.5 * f64::from(level("minecraft:knockback").max(0));
        let mut hits = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (id, damage, deals_damage, deals_knockback) in chosen {
                let Some(e) = mobs.get_mut(&id) else { continue };
                if !e.mob.alive() {
                    continue;
                }
                let mut died = false;
                let mut hit = false;
                if deals_damage
                    && let Some(d) = mb::hurt(
                        &mut e.mob,
                        damage,
                        mb::Source::at(eye, Some(uuid.as_u128())).kind("minecraft:player_attack"),
                        mb::KNOCKBACK,
                    )
                {
                    died = d;
                    hit = true;
                    if died {
                        e.killer = Some((uuid, slot as i32));
                        e.killer_damage = None;
                    }
                }
                if deals_knockback {
                    mb::knockback(&mut e.mob, power, sin, -cos);
                    hit = true;
                }
                if hit {
                    hits.push((
                        id,
                        died,
                        e.mob.pos,
                        e.mob.sound(if died { "death" } else { "hurt" }),
                        e.mob.volume(),
                        e.mob.is_baby(),
                        sound_source(e.mob.species),
                    ));
                }
            }
        }
        for (id, died, pos, sound, volume, baby, source) in &hits {
            self.hub
                .send_about(*id, play::hurt_animation(self.ids.hurt_animation, *id, yaw));
            self.refresh_mob(*id);
            self.play_sound(None, sound, *source, *pos, *volume, mob_pitch(*baby));
            self.emit_vibration_from(*pos, "minecraft:entity_damage", uuid);
            if *died {
                self.emit_vibration_from(*pos, "minecraft:entity_die", uuid);
                self.hub
                    .send_about(*id, inv::entity_event(self.ids.entity_event, *id, 3));
            }
        }
        if !hits.is_empty() {
            if !creative && let Some(mut worn) = inv.slots[slot] {
                for _ in 0..hits.len() {
                    if self.wear_player(uuid, &mut worn, 1) {
                        inv.slots[slot] = None;
                        break;
                    }
                }
                if inv.slots[slot].is_some() {
                    inv.slots[slot] = Some(worn);
                }
            }
            self.hub
                .send_about(entity, play::animate(self.ids.animate, entity, 2));
            if let Some(s) = kinetic.hit_sound {
                // `makeLocalHitSound`: звук только атакующему.
                self.player_sound(uuid, s, 1.0, 1.0);
            }
        }
        !hits.is_empty()
    }

    /// Игрок по ID сущности (для PvP): UUID, позиция, «на земле», режим.
    pub(super) fn player_entity(&self, id: i32) -> Option<(Uuid, [f64; 3], bool, i32)> {
        self.hub
            .players
            .lock()
            .unwrap()
            .iter()
            .find(|(_, p)| p.entity_id == id)
            .map(|(uuid, p)| (*uuid, p.pos, p.on_ground, p.entry.game_mode))
    }

    /// `Player.attack` по другому игроку: тот же расчёт урона, что по мобу,
    /// но получатель — сессия защищающегося (`Control::Hurt`).
    pub(in crate::play) fn attack_player(
        &self,
        uuid: Uuid,
        target: i32,
        inv: &mut Inventory,
        vitals: &mut Vitals,
        hit: MeleeHit,
        creative: bool,
    ) -> Option<usize> {
        let (target_uuid, target_pos, target_ground, mode) = self.player_entity(target)?;
        if target_uuid == uuid || matches!(mode, 1 | 3) {
            return None;
        }
        // `Player.skipAttackInteraction` → `canHarmPlayer`: союзника без
        // friendly fire не бьём; заряд и прочность при этом не тратятся.
        let (attacker_name, target_name) = {
            let players = self.hub.players.lock().unwrap();
            (
                players.get(&uuid)?.entry.name.clone(),
                players.get(&target_uuid)?.entry.name.clone(),
            )
        };
        if !self.can_harm_player(&attacker_name, &target_name) {
            return None;
        }
        let (pos, yaw, _) = self.player_at(uuid)?;
        let on_ground = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .is_some_and(|p| p.on_ground);
        let slot = inv.held_slot();
        let held = inv.slots[slot];
        let item = held.and_then(|s| self.survival.items.get(s.item as usize));
        if !hit.far
            && !self.in_attack_range(
                super::eye_of(pos),
                target_pos,
                (0.6, 1.8),
                self.attack_range_for(held),
                creative,
                false,
            )
        {
            return None;
        }
        let level = |n: &str| {
            held.map_or(0, |s| {
                chunkwake_protocol::components::stack_level(s.extra, n)
            })
        };
        let base = hit.base;
        let bonus = self.weapon_bonus(held, "minecraft:player");
        let full = hit.scale > 0.9;
        let sprint_knock = vitals.sprinting && full;
        let sword = held.is_some_and(|s| {
            self.survival
                .item_tags
                .get("minecraft:swords")
                .is_some_and(|set| set.contains(self.item_name(s.item)))
        });
        let sweep = full && !hit.crit && !sprint_knock && on_ground && sword;
        let sweeping = level("minecraft:sweeping_edge");
        let mut damage = Self::melee_damage(base, bonus, hit.scale, hit.crit);
        let fall = vitals.fall_distance() as f32;
        let smash = held.is_some_and(|s| self.item_name(s.item) == "minecraft:mace")
            && fall > 1.5
            && !hit.gliding;
        if smash {
            damage += Self::mace_smash_damage(fall, level("minecraft:density"))
                * if hit.crit { 1.5 } else { 1.0 };
        }
        let full = hit.scale > 0.9;
        let sprint_knock = vitals.sprinting && full;
        let extra = 0.5 * f64::from(level("minecraft:knockback"))
            + hit.push
            + if sprint_knock { 0.5 } else { 0.0 };
        let name = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map_or("Player".to_owned(), |p| p.entry.name.clone());
        let disable = item
            .and_then(|i| i.weapon)
            .map_or(0.0, |w| w.disable_blocking_for_seconds);
        if !self.push_control(
            target_uuid,
            Control::Hurt(
                damage,
                Cause::Player(survival::intern_name(&name)),
                Some(pos),
                disable,
                level("minecraft:breach"),
                survival::Blame {
                    crit: hit.crit,
                    ..survival::Blame::by(uuid.as_u128())
                },
            ),
        ) {
            return None;
        }
        if let Some(l) = self.live.lock().unwrap().get_mut(&target_uuid) {
            l.last_hurt_by = Some(uuid.as_u128());
            l.last_hurt_by_at = self.game_time.load(Ordering::Relaxed);
        }
        let away = [target_pos[0] - pos[0], target_pos[2] - pos[2]];
        let yields = 1.0 - self.player_attribute(target_uuid, "minecraft:knockback_resistance");
        if let Some(vel) = melee_push(away, yaw, extra, yields, target_ground)
            && let Some(vel) = self.pushed(target, "ENTITY_ATTACK", uuid, vel)
        {
            self.hub.send(
                None,
                play::set_entity_motion(self.ids.set_entity_motion, target, vel),
            );
        }
        if sweep {
            self.play_sound(
                None,
                "minecraft:entity.player.attack.sweep",
                crate::sounds::PLAYERS,
                pos,
                1.0,
                1.0,
            );
            self.sweep_attack(
                uuid,
                target_pos,
                (0.6, 1.8),
                pos,
                yaw,
                SweepHit {
                    scale: hit.scale,
                    slot,
                    item_damage: base,
                    weapon: held,
                    sweeping,
                    breach: level("minecraft:breach"),
                },
                None,
                Some(target_uuid),
            );
        }
        if smash {
            vitals.reset_fall(pos);
            self.mace_wind(pos, level("minecraft:wind_burst"));
        }
        if creative {
            return None;
        }
        let mut worn = held?;
        let wear = item
            .and_then(|i| i.weapon)
            .map_or(1, |w| w.item_damage_per_attack.max(1));
        for _ in 0..wear {
            if self.wear_player(uuid, &mut worn, 1) {
                inv.slots[slot] = None;
                return Some(slot);
            }
        }
        inv.slots[slot] = Some(worn);
        Some(slot)
    }

    pub(in crate::play) async fn attack_mob(
        &self,
        uuid: Uuid,
        target: i32,
        inv: &mut Inventory,
        creative: bool,
        vitals: &mut Vitals,
        hit: MeleeHit,
    ) -> Option<usize> {
        let scale = hit.scale;
        let crit = hit.crit;
        let (pos, yaw, on_ground) = {
            let players = self.hub.players.lock().unwrap();
            let p = players.get(&uuid)?;
            (p.pos, p.yaw, p.on_ground)
        };
        let slot = inv.held_slot();
        let held = inv.slots[slot];
        let item = held.and_then(|s| self.survival.items.get(s.item as usize));
        let level = |n: &str| {
            held.map_or(0, |s| {
                chunkwake_protocol::components::stack_level(s.extra, n)
            })
        };
        let base = hit.base;
        let kind = {
            let sim = self.sim();
            let mobs = sim.mobs.lock().unwrap();
            mobs.get(&target).map(|e| e.mob.species.name())
        };
        let bonus = self.weapon_bonus(held, kind.unwrap_or("minecraft:villager"));
        let mut damage = Self::melee_damage(base, bonus, scale, crit);
        // `MaceItem`: бонус за падение не масштабируется зарядом, но крит
        // умножает его вместе с базовым уроном.
        let mace = held.is_some_and(|s| self.item_name(s.item) == "minecraft:mace");
        let fall = vitals.fall_distance() as f32;
        let smash = mace && fall > 1.5 && !hit.gliding;
        if smash {
            let density = level("minecraft:density");
            let bonus = Self::mace_smash_damage(fall, density);
            damage += bonus * if crit { 1.5 } else { 1.0 };
        }
        let full = scale > 0.9;
        let sprinting = vitals.sprinting;
        let sprint_knock = sprinting && full;
        let sword = held.is_some_and(|s| {
            self.survival
                .item_tags
                .get("minecraft:swords")
                .is_some_and(|set| set.contains(self.item_name(s.item)))
        });
        let sweep = full && !crit && !sprint_knock && on_ground && sword;
        let sweeping = level("minecraft:sweeping_edge");
        // `Villager` хранится отдельно от `mobs`: ближний бой, репутация и
        // смерть — через `hurt_villager`.
        let villager_pos = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .get(&target)
            .map(|v| v.pos);
        if let Some(vpos) = villager_pos {
            if damage <= 0.0
                || !hit.far
                    && !self.in_attack_range(
                        super::eye_of(pos),
                        vpos,
                        (0.6, 1.95),
                        self.attack_range_for(held),
                        creative,
                        false,
                    )
            {
                return None;
            }
            vitals.reset_attack();
            self.hurt_villager(target, damage, Some(uuid));
            self.advancement_player_hurt_entity(
                uuid,
                "minecraft:villager",
                "minecraft:player",
                "minecraft:player_attack",
            );
            if !creative && let Some(mut worn) = held {
                let wear = item
                    .and_then(|i| i.weapon)
                    .map_or(1, |w| w.item_damage_per_attack.max(1));
                for _ in 0..wear {
                    if self.wear_player(uuid, &mut worn, 1) {
                        inv.slots[slot] = None;
                        return Some(slot);
                    }
                }
                inv.slots[slot] = Some(worn);
            }
            return Some(slot);
        }
        let species = self.sim().mobs.lock().unwrap().get(&target)?.mob.species;
        let (target_box_pos, target_box_size) = {
            let mobs = self.sim().mobs.lock().unwrap();
            let e = mobs.get(&target)?;
            // `AttackRange.isInRange`: дальность предмета в руке (у копья —
            // 4.5, у обычного удара — 3.0), а не прежние 6 блоков.
            if !hit.far
                && !self.in_attack_range(
                    super::eye_of(pos),
                    e.mob.pos,
                    e.mob.size(),
                    self.attack_range_for(held),
                    creative,
                    false,
                )
            {
                return None;
            }
            (e.mob.pos, e.mob.size())
        };
        // `Player.onAttack`: заряд сбрасывается до расчёта урона.
        vitals.reset_attack();
        match self
            .plugin_event(Event::MobDamage, uuid, || {
                entity_events::damage_arg(
                    &entity_events::mob_token(target, species),
                    "ENTITY_ATTACK minecraft:player_attack",
                    damage,
                    &format!("{}\nP:{uuid}\nP:{uuid}", u8::from(crit)),
                )
            })
            .await
            .as_deref()
            .map(str::trim)
        {
            Some("c") => return None,
            Some(r) if r.starts_with("d ") => damage = r[2..].parse().unwrap_or(damage),
            _ => {}
        }
        if damage <= 0.0 {
            return None;
        }
        // `LivingEntity.getKnockback` = (атрибут + чары) / 2; база 0.4 уже
        // применяется в `hurt`, это — добавка `causeExtraKnockback`.
        let extra = 0.5 * f64::from(level("minecraft:knockback"))
            + hit.push
            + if sprint_knock { 0.5 } else { 0.0 };
        let (result, mpos, species, baby, sound, target_ground, dealt) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let e = mobs.get_mut(&target)?;
            let health_before = e.mob.health;
            // Обидчика монстр берёт целью сам (`HurtByTargetGoal`), творческого — нет.
            let r = mb::hurt(
                &mut e.mob,
                damage,
                mb::Source::at(pos, Some(uuid.as_u128()))
                    .kind("minecraft:player_attack")
                    .breach(level("minecraft:breach"))
                    .asked(),
                mb::KNOCKBACK,
            );
            if r.is_some() && extra > 0.0 {
                // `causeExtraKnockback` толкает по взгляду, а не от игрока.
                let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
                mb::knockback(&mut e.mob, extra, sin, -cos);
            }
            if r == Some(true) {
                e.killer = Some((uuid, slot as i32));
            }
            let died = r == Some(true);
            let sound = (
                e.mob.sound(if died { "death" } else { "hurt" }),
                e.mob.volume(),
            );
            (
                r,
                e.mob.pos,
                e.mob.species,
                e.mob.is_baby(),
                sound,
                e.mob.on_ground,
                (health_before - e.mob.health).max(0.0),
            )
        };
        // `hurt` вернул None — урон не прошёл, триггер не шлём.
        let died = result?;
        self.advancement_player_hurt_entity(
            uuid,
            species.name(),
            "minecraft:player",
            "minecraft:player_attack",
        );
        if dealt > 0.0 {
            self.award_stat(
                uuid,
                "minecraft:custom",
                "minecraft:damage_dealt",
                (dealt * 10.0).round() as i32,
            );
        }
        let strikes = match held {
            Some(s) if mace => self.smash_attempt(uuid, target, s, smash),
            _ => smash,
        };
        if strikes {
            self.mace_smash(target, pos, fall, target_ground);
        }
        if smash {
            vitals.reset_fall(pos);
            self.mace_wind(pos, level("minecraft:wind_burst"));
        }
        self.emit_vibration_from(mpos, "minecraft:entity_damage", uuid);
        if died {
            self.emit_vibration_from(mpos, "minecraft:entity_die", uuid);
        }
        self.hub.send_about(
            target,
            play::hurt_animation(self.ids.hurt_animation, target, yaw),
        );
        let packets = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&target).map(|e| self.mob_packets(target, &e.mob))
        };
        if let Some(data) = packets.and_then(|p| p.into_iter().nth(2)) {
            self.hub.send_about(target, data);
        }
        self.play_sound(
            None,
            &sound.0,
            sound_source(species),
            mpos,
            sound.1,
            mob_pitch(baby),
        );
        if sprint_knock {
            self.play_sound(
                None,
                "minecraft:entity.player.attack.knockback",
                crate::sounds::PLAYERS,
                pos,
                1.0,
                1.0,
            );
        }
        if crit {
            self.play_sound(
                None,
                "minecraft:entity.player.attack.crit",
                crate::sounds::PLAYERS,
                pos,
                1.0,
                1.0,
            );
            self.hub
                .send_about(target, play::animate(self.ids.animate, target, 1));
        } else if !sweep {
            self.play_sound(
                None,
                if full {
                    "minecraft:entity.player.attack.strong"
                } else {
                    "minecraft:entity.player.attack.weak"
                },
                crate::sounds::PLAYERS,
                pos,
                1.0,
                1.0,
            );
        } else {
            self.play_sound(
                None,
                "minecraft:entity.player.attack.sweep",
                crate::sounds::PLAYERS,
                pos,
                1.0,
                1.0,
            );
            self.sweep_attack(
                uuid,
                target_box_pos,
                target_box_size,
                pos,
                yaw,
                SweepHit {
                    scale,
                    slot,
                    item_damage: base,
                    weapon: held,
                    sweeping,
                    breach: level("minecraft:breach"),
                },
                Some(target),
                None,
            );
        }
        // `EnchantmentHelper` бонус (Острота и т.п.) — «магический крит».
        if bonus > 0.0 {
            self.hub
                .send_about(target, play::animate(self.ids.animate, target, 2));
        }
        if died {
            self.hub
                .send_about(target, inv::entity_event(self.ids.entity_event, target, 3));
        }
        if creative {
            return None;
        }
        let mut s = inv.slots[slot]?;
        // `Weapon.itemDamagePerAttack`: у топора 2 за удар.
        let wear = item
            .and_then(|i| i.weapon)
            .map_or(1, |w| w.item_damage_per_attack.max(1));
        for _ in 0..wear {
            if self.wear_player(uuid, &mut s, 1) {
                inv.slots[slot] = None;
                break;
            }
        }
        if inv.slots[slot].is_some() {
            inv.slots[slot] = Some(s);
        }
        Some(slot)
    }

    /// Применить один эффект зелья к мобу (`AreaEffectCloud`): `None` —
    /// не instant, добавляет `active_effects`; иначе лечит/ранит.
    pub(in crate::play) fn mob_potion_effect(
        &self,
        id: i32,
        effect: survival::Effect,
        instant: survival::Instant,
        strength: f64,
        owner: Option<u128>,
    ) -> bool {
        let mut hit = None;
        let mut healed = false;
        // Здоровье до лечения: прибавку подтверждает `EntityRegainHealthEvent`.
        let before;
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(entry) = mobs.get_mut(&id) else {
                return false;
            };
            if !entry.mob.alive() {
                return false;
            }
            let undead = entry.mob.species.is_undead();
            before = entry.mob.health;
            let amount = |base: f32| crate::potions::splash_instant_amount(base, strength);
            let hurt = |entry: &mut MobEntry, amount: f32| {
                mb::hurt(
                    &mut entry.mob,
                    amount,
                    mb::Source {
                        attacker: owner,
                        ..mb::Source::of("minecraft:indirect_magic")
                    },
                    0.0,
                )
            };
            let mut died_now = None;
            match instant {
                survival::Instant::Heal(base) => {
                    if undead {
                        died_now = hurt(entry, amount(base));
                    } else {
                        entry.mob.health =
                            (entry.mob.health + amount(base)).min(entry.mob.max_health());
                        healed = true;
                    }
                }
                survival::Instant::Harm(base) => {
                    if undead {
                        entry.mob.health =
                            (entry.mob.health + amount(base)).min(entry.mob.max_health());
                        healed = true;
                    } else {
                        died_now = hurt(entry, amount(base));
                    }
                }
                survival::Instant::Eat(..) => return false,
                survival::Instant::None => {
                    entry.mob.add_effect(effect);
                    return true;
                }
            }
            if let Some(died) = died_now {
                hit = Some((died, entry.mob.sound(if died { "death" } else { "hurt" })));
            }
        }
        if healed {
            self.confirm_regain(id, before, "MAGIC");
            // `LivingEntity.setHealth` синхронизирует `DATA_HEALTH_ID`.
            self.refresh_mob(id);
        }
        if let Some((died, sound)) = hit {
            let mobs = self.sim().mobs.lock().unwrap();
            if let Some(entry) = mobs.get(&id) {
                let pos = entry.mob.pos;
                let volume = entry.mob.volume();
                let baby = entry.mob.is_baby();
                let species = entry.mob.species;
                drop(mobs);
                self.play_sound(
                    None,
                    &sound,
                    sound_source(species),
                    pos,
                    volume,
                    mob_pitch(baby),
                );
                self.hub
                    .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
                self.refresh_mob(id);
                self.emit_vibration(pos, "minecraft:entity_damage");
                if died {
                    self.emit_vibration(pos, "minecraft:entity_die");
                    self.hub
                        .send_about(id, inv::entity_event(self.ids.entity_event, id, 3));
                }
            }
        }
        true
    }

    /// `ThrownSplashPotion.onHitAsPotion` для мобов: те же эффекты и
    /// масштаб по расстоянию, но в `Mob.effects`.
    pub(in crate::play) fn splash_mobs(
        &self,
        effects: &[survival::Effect],
        pos: [f64; 3],
        picked: Option<&entity_events::Splash>,
        owner: Option<u128>,
    ) {
        let instant: Vec<(survival::Effect, survival::Instant)> = effects
            .iter()
            .map(|e| {
                (
                    *e,
                    survival::instant_effect(
                        self.effect_name(e.id).unwrap_or_default(),
                        e.amplifier,
                    ),
                )
            })
            .collect();
        let mut hits = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, entry) in mobs.iter_mut() {
                if !entry.mob.alive() {
                    continue;
                }
                let p = entry.mob.pos;
                let (_, height) = entry.mob.size();
                let distance = ((p[0] - pos[0]).powi(2)
                    + (p[1] + height * 0.5 - pos[1]).powi(2)
                    + (p[2] - pos[2]).powi(2))
                .sqrt();
                if distance > 4.0 {
                    continue;
                }
                let mut strength = crate::potions::splash_strength(distance, false);
                if let Some(picked) = picked {
                    match picked.get(&entity_events::mob_token(id, entry.mob.species)) {
                        Some(&s) => strength = s,
                        None => continue,
                    }
                }
                let undead = entry.mob.species.is_undead();
                for (effect, instant) in &instant {
                    let hurt = |entry: &mut MobEntry, amount: f32| {
                        mb::hurt(
                            &mut entry.mob,
                            amount,
                            mb::Source::at(pos, owner).kind("minecraft:indirect_magic"),
                            0.0,
                        )
                    };
                    match *instant {
                        survival::Instant::Heal(amount) => {
                            let amount = crate::potions::splash_instant_amount(amount, strength);
                            if undead {
                                if let Some(died) = hurt(entry, amount) {
                                    hits.push((
                                        id,
                                        (
                                            entry.mob.sound(if died { "death" } else { "hurt" }),
                                            entry.mob.pos,
                                            entry.mob.volume(),
                                            entry.mob.is_baby(),
                                            sound_source(entry.mob.species),
                                        ),
                                        died,
                                    ));
                                }
                            } else {
                                entry.mob.health =
                                    (entry.mob.health + amount).min(entry.mob.max_health());
                            }
                            continue;
                        }
                        survival::Instant::Harm(amount) => {
                            let amount = crate::potions::splash_instant_amount(amount, strength);
                            if undead {
                                entry.mob.health =
                                    (entry.mob.health + amount).min(entry.mob.max_health());
                            } else if let Some(died) = hurt(entry, amount) {
                                hits.push((
                                    id,
                                    (
                                        entry.mob.sound(if died { "death" } else { "hurt" }),
                                        entry.mob.pos,
                                        entry.mob.volume(),
                                        entry.mob.is_baby(),
                                        sound_source(entry.mob.species),
                                    ),
                                    died,
                                ));
                            }
                            continue;
                        }
                        survival::Instant::None => {}
                        survival::Instant::Eat(..) => continue,
                    }
                    let mut effect = *effect;
                    if effect.duration > 1 {
                        effect.duration = (effect.duration as f64 * strength).round() as i32;
                    }
                    if effect.duration < 20 {
                        continue;
                    }
                    entry.mob.add_effect(effect);
                }
            }
        }
        for (id, (name, p, volume, baby, source), died) in hits {
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
            self.refresh_mob(id);
            self.play_sound(None, &name, source, p, volume, mob_pitch(baby));
            self.emit_vibration(p, "minecraft:entity_damage");
            if died {
                self.emit_vibration(p, "minecraft:entity_die");
                self.hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, 3));
            }
        }
    }

    /// `Player.doSweepAttack`: `1 + sweeping_damage_ratio × урон` всем живым
    /// вокруг цели, кроме самой цели и союзников. Бьёт и мобов, и игроков.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sweep_attack(
        &self,
        uuid: Uuid,
        target_pos: [f64; 3],
        target_size: (f64, f64),
        pos: [f64; 3],
        yaw: f32,
        sweep: SweepHit,
        exclude_mob: Option<i32>,
        exclude_player: Option<Uuid>,
    ) {
        // Бонус чар у каждой задетой цели свой (`getEnchantedDamage`).
        let amount_for = |kind: &str| {
            Self::sweep_damage(
                sweep.item_damage,
                self.weapon_bonus(sweep.weapon, kind),
                sweep.sweeping,
                sweep.scale,
            )
        };
        let slot = sweep.slot;
        let Some(name) = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| p.entry.name.clone())
        else {
            return;
        };
        let cause = Cause::Player(survival::intern_name(&name));
        let mut hits = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter_mut() {
                if Some(id) == exclude_mob || !e.mob.alive() {
                    continue;
                }
                let p = e.mob.pos;
                let size = e.mob.size();
                // AABB цели, раздутый на (1.0, 0.25, 1.0).
                if (p[0] - target_pos[0]).abs() > target_size.0 / 2.0 + 1.0 + size.0 / 2.0
                    || (p[2] - target_pos[2]).abs() > target_size.0 / 2.0 + 1.0 + size.0 / 2.0
                    || p[1] > target_pos[1] + target_size.1 + 0.25
                    || p[1] + size.1 < target_pos[1] - 0.25
                {
                    continue;
                }
                let d2: f64 = (0..3).map(|i| (p[i] - pos[i]).powi(2)).sum();
                if d2 >= 9.0 {
                    continue;
                }
                // `LivingEntity.hurtServer` вместе с `knockback(0.4)`.
                let amount = amount_for(e.mob.species.name());
                let r = mb::hurt(
                    &mut e.mob,
                    amount,
                    mb::Source::at(pos, Some(uuid.as_u128())).kind("sweep"),
                    mb::KNOCKBACK,
                );
                if let Some(died) = r {
                    if died {
                        e.killer = Some((uuid, slot as i32));
                        e.killer_damage = None;
                    }
                    hits.push((
                        id,
                        (
                            e.mob.sound(if died { "death" } else { "hurt" }),
                            p,
                            e.mob.volume(),
                            e.mob.is_baby(),
                            sound_source(e.mob.species),
                        ),
                        died,
                    ));
                }
            }
        }
        for (id, (name, p, volume, baby, source), died) in hits {
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, yaw));
            self.refresh_mob(id);
            self.play_sound(None, &name, source, p, volume, mob_pitch(baby));
            self.emit_vibration_from(p, "minecraft:entity_damage", uuid);
            if died {
                self.emit_vibration_from(p, "minecraft:entity_die", uuid);
            }
        }
        // Игроки в той же области: урон считается в их сессии.
        let mut hits = Vec::new();
        {
            let players = self.hub.players.lock().unwrap();
            for (&other, p) in players.iter() {
                if Some(other) == exclude_player
                    || other == uuid
                    || matches!(p.entry.game_mode, 1 | 3)
                {
                    continue;
                }
                // `Player.attack`: разящий удар не задевает союзников.
                if self.allied(&name, &p.entry.name) {
                    continue;
                }
                let at = p.pos;
                let (width, height) = (0.6, 1.8);
                if (at[0] - target_pos[0]).abs() > target_size.0 / 2.0 + 1.0 + width / 2.0
                    || (at[2] - target_pos[2]).abs() > target_size.0 / 2.0 + 1.0 + width / 2.0
                    || at[1] > target_pos[1] + target_size.1 + 0.25
                    || at[1] + height < target_pos[1] - 0.25
                {
                    continue;
                }
                let d2: f64 = (0..3).map(|i| (at[i] - pos[i]).powi(2)).sum();
                if d2 >= 9.0 {
                    continue;
                }
                hits.push((p.entity_id, other, at, p.on_ground));
            }
        }
        let amount = amount_for("minecraft:player");
        for (id, other, at, on_ground) in hits {
            if !self.push_control(
                other,
                Control::Hurt(
                    amount,
                    cause,
                    Some(pos),
                    0.0,
                    sweep.breach,
                    survival::Blame {
                        sweep: true,
                        ..survival::Blame::by(uuid.as_u128())
                    },
                ),
            ) {
                continue;
            }
            let (dx, dz) = (at[0] - pos[0], at[2] - pos[2]);
            let len = (dx * dx + dz * dz).sqrt();
            if len > 1e-6 {
                let vel = [
                    -dx / len * 0.4,
                    if on_ground { 0.4 } else { 0.0 },
                    -dz / len * 0.4,
                ];
                self.hub.send(
                    None,
                    play::set_entity_motion(self.ids.set_entity_motion, id, vel),
                );
            }
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, yaw));
            self.emit_vibration_from(at, "minecraft:entity_damage", uuid);
        }
        // Частицы `sweep_attack` перед игроком.
        if let Some(&particle) = self
            .particle_types
            .lock()
            .unwrap()
            .get("minecraft:sweep_attack")
        {
            let a = f64::from(yaw).to_radians();
            let at = [pos[0] - a.sin(), pos[1] + 0.5, pos[2] + a.cos()];
            self.hub.send(
                None,
                play::level_particles(
                    self.ids.level_particles,
                    particle,
                    false,
                    at,
                    [-(a.sin() as f32), 0.0, a.cos() as f32],
                    0.0,
                    0,
                ),
            );
        }
    }

    /// Яйцо призыва `<вид>_spawn_egg` по клику на блок: моб на грани `face`.
    pub(in crate::play) fn use_spawn_egg(
        &self,
        item: &str,
        block: [i32; 3],
        face: i32,
        yaw: f32,
        player: Uuid,
    ) -> bool {
        let Some(species) = item
            .strip_prefix("minecraft:")
            .and_then(|n| n.strip_suffix("_spawn_egg"))
            .and_then(Species::from_name)
        else {
            return false;
        };
        // Спавнер от яйца меняет моба, а не призывает его рядом.
        if let Some(changed) = self.set_spawner_mob(block, species) {
            if !changed {
                self.send_json(player, r#"{"translate":"advMode.notEnabled.spawner"}"#);
            }
            return changed;
        }
        // Блок без коробки (трава, снег в слой) уступает место мобу.
        let solid = !self.shape_at(self.block(block), block).is_empty();
        let d = if solid {
            play::direction_offset(face).unwrap_or([0, 1, 0])
        } else {
            [0; 3]
        };
        let at = [block[0] + d[0], block[1] + d[1], block[2] + d[2]];
        let pos = [at[0] as f64 + 0.5, at[1] as f64, at[2] as f64 + 0.5];
        self.spawn_mob(species, pos, yaw + 180.0, false, Some("SPAWNER_EGG"));
        true
    }
}

/// Пересечение луча с AABB сущности (`ProjectileUtil.getEntityHitResult`);
/// возвращает расстояние до входа в рамку.
pub(super) fn ray_aabb(
    eye: [f64; 3],
    dir: [f64; 3],
    pos: [f64; 3],
    size: (f64, f64),
    margin: f64,
) -> Option<f64> {
    let min = [
        pos[0] - size.0 / 2.0 - margin,
        pos[1] - margin,
        pos[2] - size.0 / 2.0 - margin,
    ];
    let max = [
        pos[0] + size.0 / 2.0 + margin,
        pos[1] + size.1 + margin,
        pos[2] + size.0 / 2.0 + margin,
    ];
    let mut near = 0.0f64;
    let mut far = f64::INFINITY;
    for i in 0..3 {
        if dir[i].abs() < 1e-9 {
            if eye[i] < min[i] || eye[i] > max[i] {
                return None;
            }
            continue;
        }
        let inv = 1.0 / dir[i];
        let mut t1 = (min[i] - eye[i]) * inv;
        let mut t2 = (max[i] - eye[i]) * inv;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        near = near.max(t1);
        far = far.min(t2);
        if near > far {
            return None;
        }
    }
    (far >= 0.0).then_some(near.max(0.0))
}

#[own_unit]
impl PlayPlan {
    /// `FireworkRocketEntity.dealExplosionDamage` по мобу: урон `fireworks`,
    /// анимация, метаданные и звук.
    pub(in crate::play) fn firework_hurt_mob(
        &self,
        id: i32,
        damage: f32,
        pos: [f64; 3],
        owner: Option<Uuid>,
    ) {
        let src =
            crate::mobs::Source::at(pos, owner.map(|u| u.as_u128())).kind("minecraft:fireworks");
        self.hurt_mob_by(id, damage, src);
    }

    /// `hurtServer` вне ИИ (команда, плагин, фейерверк): урон, звук и вибрация.
    /// `false` — моба нет или урон не прошёл.
    pub(in crate::play) fn hurt_mob_by(
        &self,
        id: i32,
        damage: f32,
        src: crate::mobs::Source,
    ) -> bool {
        // Слушателя могли добавить в этом же тике: раны нужны ему уже сейчас.
        crate::mobs::LOG_WOUNDS.store(self.wants(Event::MobDamage), Ordering::Relaxed);
        let by_player = src
            .attacker
            .map(Uuid::from_u128)
            .filter(|u| self.hub.players.lock().unwrap().contains_key(u));
        let (pos, sound, volume, baby, source, died) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else {
                return false;
            };
            // Это не удар рукой: чары после удара (`post_attack`) молчат.
            let strikes = e.mob.strikes.len();
            let hurt = crate::mobs::hurt(&mut e.mob, damage, src, 0.0);
            e.mob.strikes.truncate(strikes);
            let Some(died) = hurt else {
                return false;
            };
            if died && let Some(uuid) = by_player {
                e.killer = Some((uuid, -1));
                e.killer_damage = (!src.kind.is_empty()).then_some(src.kind);
            }
            (
                e.mob.pos,
                e.mob.sound(if died { "death" } else { "hurt" }),
                e.mob.volume(),
                e.mob.is_baby(),
                sound_source(e.mob.species),
                died,
            )
        };
        self.hub
            .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
        self.refresh_mob(id);
        self.play_sound(None, &sound, source, pos, volume, mob_pitch(baby));
        self.emit_vibration(pos, "minecraft:entity_damage");
        if died {
            self.emit_vibration(pos, "minecraft:entity_die");
        }
        true
    }
}
