//! Счастливый гаст (`HappyGhast`): седоки, покой, лечение в облаках — и общее
//! для снаряжения мобов: ножницы по поводкам и сбруе, раздатчик со сбруей.

use super::*;
use crate::leash::LeashHolder;

/// Сдвиг глаз игрока и насколько он сидит ниже точки посадки.
const EYES: f64 = 1.62;
const PLAYER_SINK: f64 = 0.6;
/// `visual/cloud_height` верхнего мира и толщина облаков.
const CLOUDS: f64 = 192.33;
const CLOUD_THICKNESS: f64 = 4.0;

/// `Entity.isInClouds`.
fn in_clouds(y: f64, height: f64) -> bool {
    y + height >= CLOUDS && y <= CLOUDS + CLOUD_THICKNESS
}

/// Тег `#dismounts_underwater`.
fn sheds_riders_underwater(species: Species) -> bool {
    matches!(
        species,
        Species::Camel
            | Species::Chicken
            | Species::Donkey
            | Species::HappyGhast
            | Species::Horse
            | Species::Llama
            | Species::Mule
            | Species::Pig
            | Species::Ravager
            | Species::Spider
            | Species::Strider
            | Species::TraderLlama
            | Species::ZombieHorse
    )
}

/// Игрок этого мира на начало тика седел.
struct Rider {
    uuid: Uuid,
    pos: [f64; 3],
    yaw: f32,
    pitch: f32,
    /// Сдвиг за прошлый тик.
    motion: [f64; 3],
}

/// Счётчик пути верхом.
fn ride_stat(species: Species) -> Option<&'static str> {
    Some(match species {
        Species::Horse
        | Species::Donkey
        | Species::Mule
        | Species::SkeletonHorse
        | Species::ZombieHorse
        | Species::Llama
        | Species::TraderLlama
        | Species::Camel
        | Species::CamelHusk => "minecraft:horse_one_cm",
        Species::Pig => "minecraft:pig_one_cm",
        Species::Strider => "minecraft:strider_one_cm",
        Species::HappyGhast => "minecraft:happy_ghast_one_cm",
        Species::Nautilus | Species::ZombieNautilus => "minecraft:nautilus_one_cm",
        _ => return None,
    })
}

/// Ноги игрока на месте `seat` скакуна.
fn player_seat_pos(m: &Mob, seat: usize) -> [f64; 3] {
    let mut p = mb::riding::seat_pos(m, seat);
    p[1] -= PLAYER_SINK;
    p
}

#[own_unit]
impl PlayPlan {
    /// Тик оседланных мобов и счастливых гастов: `ridden` — все, на ком сидит
    /// игрок, `happy` — все счастливые гасты бодрствующих чанков.
    pub(super) fn tick_saddles(&self, ridden: &[i32], happy: &[i32]) {
        if ridden.is_empty() && happy.is_empty() {
            return;
        }
        let dim = self.active_dim();
        let players: Vec<Rider> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.dimension == dim && p.entry.game_mode != 3)
            .map(|p| Rider {
                uuid: p.entry.uuid,
                pos: p.pos,
                yaw: p.yaw,
                pitch: p.pitch,
                motion: p.known_motion,
            })
            .collect();
        let raining = self.vars.weather().rain;
        let mut seats: Vec<(Uuid, [f64; 3])> = Vec::new();
        let mut eyes: Vec<(Uuid, [f64; 3], f32)> = Vec::new();
        let mut travelled: Vec<(Uuid, &'static str)> = Vec::new();
        let mut sounds: Vec<(&'static str, [f64; 3])> = Vec::new();
        let mut healed: Vec<(i32, f32)> = Vec::new();
        let mut settled: Vec<(i32, [f64; 3], f32, f32)> = Vec::new();
        let mut hurt: Vec<(i32, [f64; 3], bool)> = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for id in ridden {
                let Some(e) = mobs.get(id) else { continue };
                let sheds = sheds_riders_underwater(e.mob.species);
                let stat = ride_stat(e.mob.species);
                for (seat, (uuid, _)) in e.players().enumerate() {
                    let at = player_seat_pos(&e.mob, seat);
                    travelled.extend(stat.map(|s| (uuid, s)));
                    if e.mob.species == Species::HappyGhast {
                        seats.push((uuid, at));
                    }
                    if sheds {
                        eyes.push((uuid, [at[0], at[1] + EYES, at[2]], e.mob.yaw));
                    }
                }
            }
            let mut aboard: FastMap<i32, u8> = FastMap::default();
            // Кто летит на гастах, на чужой спине не стоит.
            let mut flying: Vec<Uuid> = Vec::new();
            if !happy.is_empty() {
                for e in mobs.values() {
                    if let Some(v) = e.vehicle {
                        *aboard.entry(v).or_default() += 1;
                    }
                    if e.mob.species == Species::HappyGhast {
                        flying.extend(e.players().map(|r| r.0));
                    }
                }
            }
            for &id in happy {
                let Some(e) = mobs.get_mut(&id) else {
                    continue;
                };
                if !e.mob.alive() {
                    continue;
                }
                let above = players
                    .iter()
                    .any(|p| !flying.contains(&p.uuid) && mb::ghast::stands_above(&e.mob, p.pos));
                let riders = aboard.get(&id).copied().unwrap_or(0) + e.players().count() as u8;
                if let Some(sound) = mb::ghast::passengers_changed(&mut e.mob, riders, above) {
                    sounds.push((sound, e.mob.pos));
                }
                if mb::ghast::happy_tick(&mut e.mob, above) {
                    settled.push((id, e.mob.pos, e.mob.yaw, e.mob.pitch));
                }
                if let Some((rider, _)) = e.rider
                    && e.mob.steered()
                    && let Some(p) = players.iter().find(|p| p.uuid == rider)
                {
                    mb::ghast::tick_ridden(&mut e.mob, p.yaw, p.pitch);
                }
                // `HappyGhast.continuousHeal`.
                if e.mob.health < e.mob.max_health() && e.mob.tick_count.is_multiple_of(20) {
                    let clouds =
                        dim == Dimension::Overworld && in_clouds(e.mob.pos[1], e.mob.size().1);
                    hurt.push((
                        id,
                        e.mob.pos,
                        clouds || e.mob.tick_count.is_multiple_of(600),
                    ));
                }
            }
        }
        if raining && hurt.iter().any(|h| !h.2) {
            self.with_world(|w| {
                for (_, pos, fast) in hurt.iter_mut().filter(|h| !h.2) {
                    *fast = self.precipitation_on(w, pos.map(|v| v.floor() as i32));
                }
            });
        }
        if hurt.iter().any(|h| h.2) {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for &(id, _, heals) in &hurt {
                if heals && let Some(e) = mobs.get_mut(&id) {
                    let before = e.mob.health;
                    e.mob.health = (before + 1.0).min(e.mob.max_health());
                    healed.push((id, before));
                }
            }
        }
        // `ServerPlayer.checkRidingStatistics`.
        for (uuid, stat) in travelled {
            let Some(p) = players.iter().find(|p| p.uuid == uuid) else {
                continue;
            };
            let way = p.motion.iter().map(|v| v * v).sum::<f64>().sqrt();
            let cm = (way * 100.0).round() as i32;
            if cm > 0 {
                self.award_stat(uuid, "minecraft:custom", stat, cm);
            }
        }
        for (id, before) in healed {
            self.confirm_regain(id, before, "REGEN");
        }
        for (sound, pos) in sounds {
            self.play_sound(None, sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
        }
        // Замерший гаст — опора: клиенту нужна точная позиция.
        for (id, pos, yaw, pitch) in settled {
            self.hub.send_about(
                id,
                play::teleport_entity(self.ids.teleport_entity, id, pos, yaw, pitch, false),
            );
        }
        for &(uuid, pos) in &seats {
            self.moved(
                uuid,
                Move {
                    pos: Some(pos),
                    rot: None,
                    on_ground: false,
                },
            );
        }
        // `LivingEntity.baseTick`: под водой седок соскальзывает.
        if eyes.is_empty() {
            return;
        }
        let sunk: Vec<(Uuid, f32)> = self.with_world(|w| {
            eyes.iter()
                .filter(|(_, eye, _)| {
                    let cell = eye.map(|v| v.floor() as i32);
                    self.water_at(w.block(cell))
                })
                .map(|&(uuid, _, yaw)| (uuid, yaw))
                .collect()
        });
        for (uuid, _) in sunk {
            let (yaw, pitch) = self.player_at(uuid).map_or((0.0, 0.0), |p| (p.1, p.2));
            if let Some(spot) = self.leave_horse(uuid, yaw) {
                let _ = self.push_control(uuid, Control::Teleport(spot, yaw, pitch));
            }
        }
    }

    /// `Level.precipitationAt`: дождь или снег под открытым небом.
    fn precipitation_on(&self, w: &WorldView<'_>, cell: [i32; 3]) -> bool {
        w.sky_light_at(cell) == Some(15)
            && w.biome_at(cell).is_some_and(|biome| {
                self.survival
                    .weather_biomes
                    .get(biome as usize)
                    .copied()
                    .unwrap_or_default()
                    .precipitation_at(cell, self.login.spawn.sea_level)
                    != crate::weather::Precipitation::None
            })
    }

    /// `HappyGhast.mobInteract` взрослого: `None` — решает общий разбор
    /// (упряжь, бирка), иначе ответ на клик.
    pub(super) fn use_happy_ghast(
        &self,
        target: i32,
        item: Option<&str>,
        sneaking: bool,
    ) -> Option<Option<MobUse>> {
        let mobs = self.sim().mobs.lock().unwrap();
        let e = mobs.get(&target)?;
        let m = &e.mob;
        if m.species != Species::HappyGhast || m.is_baby() {
            return None;
        }
        let gear = item.is_some_and(|n| {
            n == "minecraft:name_tag"
                || m.body_armor.is_none() && mb::mount_armor_acceptable(m.species, n)
        });
        if gear {
            return None;
        }
        let rides = m.alive()
            && m.body_armor.is_some()
            && !sneaking
            && e.player_seat(&mobs, target).is_some();
        Some(rides.then_some(MobUse::Ride))
    }

    /// Ножницы по мобу до его собственного `mobInteract`: сначала все
    /// поводки, затем сбруя (`Mob.attemptToShearEquipment`).
    pub(super) fn shear_gear(
        &self,
        uuid: Uuid,
        target: i32,
        creative: bool,
        sneaking: bool,
    ) -> bool {
        if self.shear_leashes(Some(uuid), target) {
            return true;
        }
        if sneaking {
            return false;
        }
        let saddle = self.item_id("minecraft:saddle");
        let taken = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let carries = mobs.values().any(|r| r.vehicle == Some(target));
            let Some(e) = mobs.get_mut(&target) else {
                return false;
            };
            let vehicle = carries || e.players().next().is_some();
            let m = &mut e.mob;
            // `Wolf.canShearEquipment`: только хозяину.
            let allowed = if m.species == Species::Wolf {
                m.owner == Some(uuid.as_u128())
            } else {
                !vehicle
            };
            if !allowed || !m.alive() {
                return false;
            }
            let bound = |s: &Stack| {
                !creative
                    && chunkwake_protocol::components::stack_level(
                        s.extra,
                        "minecraft:binding_curse",
                    ) > 0
            };
            let body = m
                .body_armor
                .filter(|s| !bound(s))
                .and_then(|s| Some((s, self.shearing_sound(&s)?)));
            let (stack, sound, slot) = if let Some((stack, sound)) = body {
                m.body_armor = None;
                (stack, sound, 6)
            } else if let Some(item) = saddle.filter(|_| m.horse_saddle) {
                m.horse_saddle = false;
                let stack = Stack::new(item, 1);
                (stack, "minecraft:item.saddle.unequip".to_owned(), 7)
            } else {
                return false;
            };
            let (up, _) = mb::riding::seat(m);
            let at = [m.pos[0], m.pos[1] + up, m.pos[2]];
            (stack, sound, slot, at, m.pos, m.species, m.is_baby())
        };
        let (stack, sound, slot, at, pos, species, baby) = taken;
        self.hub.send_about(
            target,
            play::set_equipment(self.ids.set_equipment, target, &[(slot, None)]),
        );
        self.emit_vibration_from(pos, "minecraft:shear", uuid);
        self.drop_item(
            at,
            items::pop_velocity(rand::random(), rand::random()),
            stack,
            items::BLOCK_DELAY,
        );
        self.advancement_sheared_equipment(uuid, species.name(), baby, self.item_name(stack.item));
        self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
        self.refresh_mob(target);
        true
    }

    /// `Equippable.shearingSound` предмета, который снимается ножницами.
    fn shearing_sound(&self, stack: &Stack) -> Option<String> {
        if let Some(eq) = &chunkwake_protocol::components::get(stack.extra).equippable {
            return eq
                .can_be_sheared
                .then(|| eq.shearing_sound.clone().unwrap_or_default());
        }
        let name = self.item_name(stack.item);
        let sound = if name.ends_with("_harness") {
            "minecraft:entity.happy_ghast.unequip"
        } else if name.ends_with("_carpet") {
            "minecraft:item.llama_carpet.unequip"
        } else if name.ends_with("_horse_armor") {
            "minecraft:item.horse_armor.unequip"
        } else if name.ends_with("_nautilus_armor") {
            "minecraft:item.armor.unequip_nautilus"
        } else if name == "minecraft:wolf_armor" {
            "minecraft:item.armor.unequip_wolf"
        } else {
            return None;
        };
        Some(sound.to_owned())
    }

    /// Раздатчик надевает сбрую на моба перед собой
    /// (`EquipmentDispenseItemBehavior`): `Some(true)` — предмет ушёл,
    /// `Some(false)` — плагин отменил, `None` — некому.
    pub(in crate::play) fn dispense_gear(
        &self,
        dispenser: [i32; 3],
        front: [i32; 3],
        stack: Stack,
    ) -> Option<bool> {
        let name = self.item_name(stack.item).to_owned();
        let saddle = name == "minecraft:saddle";
        let lo = front.map(f64::from);
        let target = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.iter().find_map(|(&id, e)| {
                let m = &e.mob;
                let (w, h) = m.size();
                let inside = (0..3).all(|i| {
                    let (a, b) = if i == 1 {
                        (m.pos[1], m.pos[1] + h)
                    } else {
                        (m.pos[i] - w / 2.0, m.pos[i] + w / 2.0)
                    };
                    b > lo[i] && a < lo[i] + 1.0
                });
                let horse = mb::horse_tameable(m.species) || m.species == Species::SkeletonHorse;
                let wears = if saddle {
                    mb::mount_can_equip_saddle(m.species) && !m.horse_saddle
                } else {
                    (mb::mount_armor_acceptable(m.species, &name)
                        || m.species == Species::Wolf && name == "minecraft:wolf_armor")
                        && m.body_armor.is_none()
                };
                let ready = m.alive()
                    && (!horse && m.species != Species::Wolf || m.tamed)
                    && (!m.is_baby() || horse && !saddle);
                (inside && wears && ready).then_some(id)
            })
        }?;
        if self.wants(Event::DispenseArmor) {
            let token = self.event_entity(target);
            let one = self.slot_line(Some(Stack { count: 1, ..stack }));
            if self.world_cancelled(Event::DispenseArmor, || {
                format!("{} {token}\n{one}", world_events::xyz(dispenser))
            }) {
                return Some(false);
            }
        }
        let worn = Stack { count: 1, ..stack };
        let pos = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let m = &mut mobs.get_mut(&target)?.mob;
            if saddle {
                m.horse_saddle = true;
            } else {
                m.body_armor = Some(worn);
            }
            m.persistent = true;
            m.pos
        };
        self.hub.send_about(
            target,
            play::set_equipment(
                self.ids.set_equipment,
                target,
                &[(if saddle { 7 } else { 6 }, Some(worn))],
            ),
        );
        if let Some(sound) = self.equip_sound(stack.item, stack.extra) {
            self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
        }
        self.refresh_mob(target);
        Some(true)
    }

    /// `Entity.interact` с приседом: игрок перевешивает своих мобов и лодки
    /// с поводка в руке на эту сущность.
    pub(in crate::play) fn leash_mobs_to(&self, player: Uuid, target: i32) -> bool {
        let holder = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&target)
                .filter(|e| e.mob.alive() && !e.mob.is_baby() && e.mob.species.can_be_leashed())
                .map(|e| (e.mob.uuid, e.mob.pos, e.mob.size()))
        };
        let Some((uuid, pos, (_, height))) = holder else {
            return false;
        };
        let center = crate::leash::center(pos, height);
        let mut tied = false;
        for (id, far) in self.leashed_near(LeashHolder::Entity(player), center) {
            if id == target
                || far > self.leash_reach(id).0
                || !self.leash_allowed_to(player, id, Some(target))
            {
                continue;
            }
            self.set_leash(id, Some(LeashHolder::Entity(Uuid::from_u128(uuid))));
            self.hub.send_about(
                id,
                play::set_entity_link(self.ids.set_entity_link, id, target),
            );
            tied = true;
        }
        if tied {
            self.emit_vibration_from(pos, "minecraft:entity_action", player);
            self.play_sound(
                None,
                "minecraft:entity.lead.tied",
                crate::sounds::NEUTRAL,
                pos,
                1.0,
                1.0,
            );
        }
        tied
    }

    /// `Entity.shearOffAllLeashConnections`: срезать поводок сущности и всех,
    /// кто привязан к ней.
    pub(in crate::play) fn shear_leashes(&self, by: Option<Uuid>, target: i32) -> bool {
        let own = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&target).map(|e| {
                let center = crate::leash::center(e.mob.pos, e.mob.size().1);
                (e.mob.uuid, e.mob.pos, center, e.mob.leash.is_some())
            })
        };
        let Some((uuid, pos, center, leashed)) = own else {
            return false;
        };
        let mut cut: Vec<i32> = leashed.then_some(target).into_iter().collect();
        let me = LeashHolder::Entity(Uuid::from_u128(uuid));
        cut.extend(self.leashed_near(me, center).into_iter().map(|c| c.0));
        let mut dropped = false;
        for id in cut {
            let lead = match by {
                Some(player) => match self.unleash_allowed(player, id) {
                    Some(lead) => lead,
                    None => continue,
                },
                None => self.unleash_drops(id, "SHEAR"),
            };
            let at = self.set_leash(id, None);
            if let Some(at) = at.filter(|_| lead) {
                self.drop_lead(at);
            }
            self.hub
                .send_about(id, play::set_entity_link(self.ids.set_entity_link, id, 0));
            dropped = true;
        }
        if dropped {
            match by {
                Some(player) => self.emit_vibration_from(pos, "minecraft:shear", player),
                None => self.emit_vibration(pos, "minecraft:shear"),
            }
            self.play_sound(
                None,
                "minecraft:item.shears.snip",
                if by.is_some() {
                    crate::sounds::PLAYERS
                } else {
                    crate::sounds::NEUTRAL
                },
                pos.map(|v| v.floor() + 0.5),
                1.0,
                1.0,
            );
        }
        dropped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clouds_touch_the_box_from_below_and_above() {
        assert!(!in_clouds(188.0, 4.0));
        assert!(in_clouds(188.4, 4.0));
        assert!(in_clouds(196.33, 4.0));
        assert!(!in_clouds(196.4, 4.0));
    }

    #[test]
    fn happy_ghast_seats_four_players() {
        let mut e = MobEntry::new(Mob::new(Species::HappyGhast, [0.5, 64.0, 0.5], 1));
        let empty = FastMap::default();
        for seat in 0..4 {
            assert_eq!(e.player_seat(&empty, 7), Some(seat));
            e.seat_player((Uuid::from_u128(seat as u128 + 1), seat as i32));
        }
        assert_eq!(e.player_seat(&empty, 7), None);
        // Первый слез — управляет второй.
        assert!(e.unseat_player(Uuid::from_u128(1)));
        assert_eq!(e.rider.map(|r| r.1), Some(1));
        assert_eq!(e.players().map(|r| r.1).collect::<Vec<_>>(), [1, 2, 3]);
        assert!(!e.unseat_player(Uuid::from_u128(1)));
    }
}
