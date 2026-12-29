//! Лук, арбалет и копьё.

use super::*;
use crate::mobs::goals::CrossbowPull;

/// Удержание копья (`KineticWeapon`) игроком.
pub(super) struct SpearUse {
    pub(super) slot: usize,
    pub(super) item: i32,
    pub(super) started: Instant,
    /// Позиция на прошлом тике: `getKnownSpeed` для скорости атакующего.
    pub(super) last_pos: [f64; 3],
    /// `recentKineticEnemies`: цель → когда её задели.
    pub(super) recent: HashMap<i32, Instant>,
}

/// Что сделал `use_item` с луком или арбалетом.
pub(super) enum RangedUse {
    Ignore,
    /// Начато натяжение: слот оружия.
    Draw(usize),
    /// Выстрел уже произведён (заряженный арбалет).
    Done,
}

pub(super) struct OwnedShot {
    pub(super) uuid: Uuid,
    pub(super) eye: [f64; 3],
    pub(super) yaw: f32,
    pub(super) pitch: f32,
    pub(super) yaw_offset: f64,
    pub(super) speed: f64,
    pub(super) base: f64,
    pub(super) crit: bool,
    pub(super) punch: i32,
    pub(super) pierce: i32,
    pub(super) rocket: bool,
    /// Стек ракеты (`FireworkRocketEntity.DATA_ID_FIREWORKS_ITEM`).
    pub(super) rocket_stack: Option<Stack>,
    /// Стрела, которую выпустили: вид, зелье и что подберут.
    pub(super) ammo: Option<Stack>,
    /// Оружие, из которого выпущена стрела (`firedFromWeapon`).
    pub(super) weapon: Option<Stack>,
    /// Стрела не подбирается (Бесконечность, креатив, `setConsumeItem(false)`).
    pub(super) creative_only: bool,
}

/// `CrossbowItem.getShotPitch`: первый снаряд залпа звучит ровно, остальные —
/// то выше, то ниже.
pub(super) fn crossbow_pitch(index: usize) -> f32 {
    if index == 0 {
        return 1.0;
    }
    let base = if index % 2 == 1 { 0.63 } else { 0.43 };
    1.0 / (rand::random::<f32>() * 0.5 + 1.8) + base
}

#[own_unit]
impl PlayPlan {
    /// `Projectile.shootFromRotation`: снаряд уносит с собой скорость стрелка;
    /// вертикальную — только в воздухе.
    pub(super) fn add_shooter_motion(&self, uuid: Uuid, vel: &mut [f64; 3]) {
        let players = self.hub.players.lock().unwrap();
        let Some(p) = players.get(&uuid) else { return };
        let [x, y, z] = p.known_motion;
        let up = if p.on_ground { 0.0 } else { y };
        for (v, add) in vel.iter_mut().zip([x, up, z]) {
            *v += add;
        }
    }

    /// Готовый снаряд стрелка, который ждёт событий: id и вид сущности.
    pub(super) fn hold_owned(&self, shot: OwnedShot) -> (i32, i32) {
        let dir = crate::arrows::aim(shot.yaw as f64, shot.pitch as f64, shot.yaw_offset);
        let mut vel =
            crate::arrows::shoot(dir, shot.speed, crate::arrows::BOW_SPREAD, rand::random());
        // Лук стреляет `shootFromRotation`, арбалет — `shoot`: его болт скорость
        // стрелка не берёт.
        if shot
            .weapon
            .is_some_and(|w| self.item_name(w.item) == "minecraft:bow")
        {
            self.add_shooter_motion(shot.uuid, &mut vel);
        }
        // Стрела рождается на 0.1 ниже глаз, ракета — на 0.15.
        let [x, y, z] = shot.eye;
        let mut arrow = match shot.rocket_stack {
            Some(stack) => {
                let mut rocket = self.new_rocket(stack, [x, y - f64::from(0.15f32), z]);
                rocket.vel = vel;
                rocket.angled = true;
                rocket
            }
            None => crate::arrows::Arrow::flight([x, y - f64::from(0.1f32), z], vel, false),
        };
        if let Some(ammo) = shot.ammo {
            self.arm_arrow(&mut arrow, ammo);
        }
        arrow.owner = Some(shot.uuid);
        arrow.left_owner = false;
        arrow.base_damage = shot.base;
        arrow.weapon = shot.weapon;
        arrow.crit = shot.crit;
        arrow.punch = shot.punch;
        arrow.pierce = shot.pierce;
        arrow.creative_only = shot.creative_only;
        if !shot.rocket
            && shot.weapon.is_some_and(|w| {
                chunkwake_protocol::components::stack_level(w.extra, "minecraft:flame") > 0
            })
        {
            arrow.fire_ticks = crate::arrows::FLAME_FIRE_TICKS;
        }
        let ty = self.shot_type(arrow.entity_name());
        (self.hold_shot(arrow), ty)
    }

    /// Правый клик по луку или арбалету. Заряженный арбалет стреляет сразу.
    pub(super) async fn use_ranged(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        entity: i32,
        inv: &mut survival::Inventory,
        hand: i32,
        mode: u8,
    ) -> Result<RangedUse, NetError> {
        if mode == 3 {
            return Ok(RangedUse::Ignore);
        }
        let Some(slot) = Self::hand_index(inv, hand) else {
            return Ok(RangedUse::Ignore);
        };
        let Some(stack) = inv.slots[slot] else {
            return Ok(RangedUse::Ignore);
        };
        match self.item_name(stack.item) {
            "minecraft:crossbow"
                if !chunkwake_protocol::components::get(stack.extra)
                    .charged
                    .is_empty() =>
            {
                self.fire_crossbow(conn, uuid, entity, inv, slot, mode)
                    .await?;
                Ok(RangedUse::Done)
            }
            "minecraft:crossbow" | "minecraft:bow" => Ok(RangedUse::Draw(slot)),
            _ => Ok(RangedUse::Ignore),
        }
    }

    /// Отпускание: лук стреляет, арбалет вкладывает снаряд, если зарядка дошла.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn release_draw(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        entity: i32,
        inv: &mut survival::Inventory,
        slot: usize,
        start: u64,
        now: u64,
        mode: u8,
    ) -> Result<(), NetError> {
        let Some(stack) = inv.slots[slot] else {
            return Ok(());
        };
        let ticks = now.saturating_sub(start) as u32;
        match self.item_name(stack.item) {
            "minecraft:bow" => {
                self.release_bow(conn, uuid, entity, inv, slot, ticks, mode)
                    .await
            }
            "minecraft:crossbow" => {
                let quick = chunkwake_protocol::components::stack_level(
                    stack.extra,
                    "minecraft:quick_charge",
                );
                if ticks < crate::arrows::crossbow_charge(quick) {
                    return Ok(());
                }
                self.load_crossbow(conn, uuid, inv, slot, mode).await
            }
            _ => Ok(()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn release_bow(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        entity: i32,
        inv: &mut survival::Inventory,
        slot: usize,
        ticks: u32,
        mode: u8,
    ) -> Result<(), NetError> {
        let power = crate::arrows::bow_power(ticks);
        if power < 0.1 {
            return Ok(());
        }
        let Some(stack) = inv.slots[slot] else {
            return Ok(());
        };
        let creative = mode == 1;
        let infinity =
            chunkwake_protocol::components::stack_level(stack.extra, "minecraft:infinity") > 0;
        let ammo = self.projectile_slot(uuid, stack, inv, false);
        if ammo.is_none() && !creative {
            return Ok(());
        }
        let plain = ammo.is_none_or(|i| {
            inv.slots[i].is_some_and(|s| self.item_name(s.item) == "minecraft:arrow")
        });
        let Some((feet, yaw, pitch)) = self.player_at(uuid) else {
            return Ok(());
        };
        let level = chunkwake_protocol::components::stack_level(stack.extra, "minecraft:power");
        let base = if level <= 0 {
            crate::arrows::BASE_DAMAGE
        } else {
            crate::arrows::BASE_DAMAGE + 0.5 + 0.5 * level as f64
        };
        let punch = chunkwake_protocol::components::stack_level(stack.extra, "minecraft:punch");
        let spends = !creative && !(infinity && plain);
        let (shot, ty) = self.hold_owned(OwnedShot {
            uuid,
            eye: eye_of(feet),
            yaw,
            pitch,
            yaw_offset: 0.0,
            speed: crate::arrows::BOW_SPEED * power,
            base,
            crit: power >= 1.0,
            punch,
            pierce: 0,
            rocket: false,
            rocket_stack: None,
            ammo: ammo.and_then(|i| inv.slots[i]),
            creative_only: !spends,
            weapon: Some(stack),
        });
        let bullet = ammo
            .and_then(|i| inv.slots[i])
            .or_else(|| self.item_id("minecraft:arrow").map(|i| Stack::new(i, 1)));
        let Some(consume) = self.shoot_bow_event(uuid, stack, bullet, power, slot, spends, shot)
        else {
            self.drop_shot(shot);
            return self.send_slots(conn, inv, &[slot]).await;
        };
        if consume != spends
            && let Some(a) = self.sim().arrows.lock().unwrap().get_mut(&shot)
        {
            a.creative_only = !consume;
        }
        let mut changed = vec![slot];
        if let Some(i) = ammo.filter(|_| consume) {
            inv.consume_at(i);
            changed.push(i);
        }
        self.release_shot(shot, ty);
        if !creative && let Some(mut s) = inv.slots[slot] {
            let broke = self.wear_player(uuid, &mut s, 1);
            inv.slots[slot] = (!broke).then_some(s);
            if broke {
                self.award_stat(uuid, "minecraft:broken", self.item_name(s.item), 1);
                self.break_in_hand(entity, slot == survival::OFFHAND);
            }
        }
        let pitch_s = 1.0 / (rand::random::<f32>() * 0.4 + 1.2) + power as f32 * 0.5;
        self.player_sound(uuid, "minecraft:entity.arrow.shoot", 1.0, pitch_s);
        changed.sort_unstable();
        changed.dedup();
        self.send_slots(conn, inv, &changed).await
    }

    pub(super) async fn load_crossbow(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        inv: &mut survival::Inventory,
        slot: usize,
        mode: u8,
    ) -> Result<(), NetError> {
        let Some(stack) = inv.slots[slot] else {
            return Ok(());
        };
        let creative = mode == 1;
        let ammo = self.projectile_slot(uuid, stack, inv, true);
        let hand = if slot == inv.held_slot() {
            "HAND"
        } else {
            "OFF_HAND"
        };
        let Some(consume) = self.crossbow_load(&format!("P:{uuid}"), hand, stack) else {
            return Ok(());
        };
        let projectile = if let Some(i) = ammo {
            let Some(s) = inv.slots[i] else {
                return Ok(());
            };
            if !creative && consume {
                inv.consume_at(i);
            }
            Stack { count: 1, ..s }
        } else if creative && let Some(id) = self.item_id("minecraft:arrow") {
            Stack::new(id, 1)
        } else {
            return Ok(());
        };
        let mut next = stack;
        next.extra = charged_extra(stack.extra, vec![projectile]);
        inv.slots[slot] = Some(next);
        let mut changed = vec![slot];
        if let Some(i) = ammo.filter(|_| !creative) {
            changed.push(i);
        }
        if let Some((feet, _, _)) = self.player_at(uuid) {
            self.crossbow_sound(feet, stack, CrossbowPull::Loaded, crate::sounds::PLAYERS);
        }
        self.send_slots(conn, inv, &changed).await
    }

    /// `CrossbowItem.onUseTick`: щелчки натяжения, а на последнем тике
    /// снаряд ложится сам — отпускать кнопку для этого не нужно.
    pub(super) async fn pull_crossbow(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        inv: &mut survival::Inventory,
        slot: usize,
        held: u64,
        mode: u8,
    ) -> Result<(), NetError> {
        let Some(stack) = inv.slots[slot] else {
            return Ok(());
        };
        if self.item_name(stack.item) != "minecraft:crossbow" {
            return Ok(());
        }
        let quick =
            chunkwake_protocol::components::stack_level(stack.extra, "minecraft:quick_charge");
        let charge = crate::arrows::crossbow_charge(quick) as i32;
        match crate::mobs::goals::crossbow_pull(held.min(1 << 20) as i32, charge) {
            Some(CrossbowPull::Loaded) => {
                if chunkwake_protocol::components::get(stack.extra)
                    .charged
                    .is_empty()
                {
                    self.load_crossbow(conn, uuid, inv, slot, mode).await?;
                }
            }
            Some(pull) => {
                if let Some((feet, _, _)) = self.player_at(uuid) {
                    self.crossbow_sound(feet, stack, pull, crate::sounds::PLAYERS);
                }
            }
            None => {}
        }
        Ok(())
    }

    /// Звук натяжения: первый щелчок свой у каждого уровня «Быстрой
    /// перезарядки», среднего с ней нет (`crossbow_charging_sounds`).
    pub(super) fn crossbow_sound(
        &self,
        pos: [f64; 3],
        bow: Stack,
        pull: CrossbowPull,
        source: i32,
    ) {
        let quick =
            chunkwake_protocol::components::stack_level(bow.extra, "minecraft:quick_charge");
        let (name, source, volume, pitch) = match pull {
            CrossbowPull::Start => {
                let name = match quick {
                    ..=0 => "minecraft:item.crossbow.loading_start",
                    1 => "minecraft:item.crossbow.quick_charge_1",
                    2 => "minecraft:item.crossbow.quick_charge_2",
                    _ => "minecraft:item.crossbow.quick_charge_3",
                };
                (name, crate::sounds::PLAYERS, 0.5, 1.0)
            }
            CrossbowPull::Middle if quick > 0 => return,
            CrossbowPull::Middle => (
                "minecraft:item.crossbow.loading_middle",
                crate::sounds::PLAYERS,
                0.5,
                1.0,
            ),
            CrossbowPull::Loaded => (
                "minecraft:item.crossbow.loading_end",
                source,
                1.0,
                1.0 / (rand::random::<f32>() * 0.5 + 1.0) + 0.2,
            ),
        };
        self.play_sound(None, name, source, pos, volume, pitch);
    }

    pub(super) async fn fire_crossbow(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        entity: i32,
        inv: &mut survival::Inventory,
        slot: usize,
        mode: u8,
    ) -> Result<(), NetError> {
        let Some(stack) = inv.slots[slot] else {
            return Ok(());
        };
        let loaded = chunkwake_protocol::components::get(stack.extra)
            .charged
            .clone();
        if loaded.is_empty() {
            return Ok(());
        }
        let Some((feet, yaw, pitch)) = self.player_at(uuid) else {
            return Ok(());
        };
        self.advancement_shot_crossbow(uuid, self.item_name(stack.item));
        let multi =
            chunkwake_protocol::components::stack_level(stack.extra, "minecraft:multishot") > 0;
        let pierce = chunkwake_protocol::components::stack_level(stack.extra, "minecraft:piercing");
        let offsets: &[f64] = if multi {
            &crate::arrows::MULTISHOT_YAW
        } else {
            &[0.0]
        };
        let eye = eye_of(feet);
        // `ProjectileWeaponItem.shoot`: прочность тратит каждый снаряд
        // (ракета — 3), отмена обрывает залп, а арбалет уже разряжен.
        let mut wear = 0;
        'volley: for ammo in &loaded {
            let name = self.item_name(ammo.item);
            let rocket = name == "minecraft:firework_rocket";
            let speed = if rocket {
                crate::arrows::CROSSBOW_ROCKET
            } else {
                crate::arrows::CROSSBOW_ARROW
            };
            for (i, &off) in offsets.iter().enumerate() {
                let (shot, ty) = self.hold_owned(OwnedShot {
                    uuid,
                    eye,
                    yaw,
                    pitch,
                    yaw_offset: off,
                    speed,
                    base: crate::arrows::BASE_DAMAGE,
                    crit: false,
                    punch: 0,
                    pierce: if rocket { 0 } else { pierce },
                    rocket,
                    rocket_stack: rocket.then_some(*ammo),
                    ammo: (!rocket).then_some(*ammo),
                    // Мультивыстрел: боковые стрелы не подбираются (`Projectile.pickup`).
                    creative_only: off != 0.0 || mode == 1,
                    weapon: Some(stack),
                });
                // Снаряд потрачен при зарядке: `setConsumeItem` ни на что не влияет.
                if self
                    .shoot_bow_event(uuid, stack, Some(*ammo), 1.0, slot, true, shot)
                    .is_none()
                {
                    self.drop_shot(shot);
                    break 'volley;
                }
                self.release_shot(shot, ty);
                self.player_sound(
                    uuid,
                    "minecraft:item.crossbow.shoot",
                    1.0,
                    crossbow_pitch(i),
                );
                wear += if rocket { 3 } else { 1 };
            }
        }
        let mut next = stack;
        next.extra = charged_extra(stack.extra, Vec::new());
        let creative = mode == 1;
        if !creative && wear > 0 && self.wear_player(uuid, &mut next, wear) {
            self.award_stat(uuid, "minecraft:broken", self.item_name(next.item), 1);
            inv.slots[slot] = None;
            self.break_in_hand(entity, slot == survival::OFFHAND);
        } else {
            inv.slots[slot] = Some(next);
        }
        self.send_slots(conn, inv, &[slot]).await
    }

    /// `EntityShootBowEvent` перед выстрелом: `None` — плагин отменил,
    /// иначе тратить ли снаряд (`setConsumeItem`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn shoot_bow_event(
        &self,
        uuid: Uuid,
        weapon: Stack,
        ammo: Slot,
        force: f64,
        slot: usize,
        consume: bool,
        shot: i32,
    ) -> Option<bool> {
        let hand = if slot == survival::OFFHAND {
            "OFF_HAND"
        } else {
            "HAND"
        };
        match self
            .sync_player_event(Event::ShootBow, uuid, || {
                format!(
                    "P:{uuid} {} {force} {hand} {}\n{}\n{}",
                    self.shot_token(shot),
                    u8::from(consume),
                    self.slot_line(Some(weapon)),
                    self.slot_line(ammo),
                )
            })
            .as_deref()
            .map(str::trim)
        {
            Some("c") => None,
            Some("1") => Some(true),
            Some("0") => Some(false),
            _ => Some(consume),
        }
    }
}
