//! Неживые мишени: рамки, картины, стойки, лодки, вагонетки, узлы поводка.
//!
//! Снаряд задевает любую сущность с `isPickable`, а `hurtServer` у каждой свой:
//! рамка отдаёт предмет, картина ломается, лодка копит урон. Здесь же — `setPos`
//! для сущностей, у которых нет своего тика движения.

use super::*;
use crate::arrows::{Fixture, ThrownKind};

/// Снаряд, задевший мишень.
#[derive(Clone, Copy)]
pub(super) struct FixtureHit {
    pub target: i32,
    pub owner: Option<Uuid>,
    pub damage: f32,
    /// Чем ранит (`ArmorStand` ломают не все снаряды).
    pub thrown: Option<ThrownKind>,
    /// Горящая стрела взрывает вагонетку с ТНТ; число — квадрат её скорости.
    pub flaming: Option<f64>,
}

#[own_unit]
impl PlayPlan {
    /// Мишени мира для снарядов этого тика.
    pub(super) fn projectile_fixtures(&self) -> Vec<Fixture> {
        let sim = self.sim();
        // `BlockAttachedEntity.hurtServer`: без `mob_griefing` мобам нельзя.
        let guarded = !self.vars.flag("mob_griefing");
        let mut out = Vec::new();
        let plain = |id, bounds| Fixture {
            id,
            bounds,
            riders: Vec::new(),
            refuses: false,
            refuses_mobs: guarded,
        };
        self.frame_fixtures(&mut |id, bounds, fixed| {
            out.push(Fixture {
                refuses: fixed,
                ..plain(id, bounds)
            });
        });
        self.painting_boxes(&mut |id, bounds| out.push(plain(id, bounds)));
        self.stand_boxes(&mut |id, bounds, invisible| {
            out.push(Fixture {
                refuses: invisible,
                ..plain(id, bounds)
            });
        });
        self.attached_boxes(&mut |id, bounds| out.push(plain(id, bounds)));
        for (&id, b) in sim.boats.lock().unwrap().iter() {
            out.push(Fixture {
                riders: b.rider_uuids(),
                refuses_mobs: false,
                ..plain(id, boxed(b.pos, (1.375, 0.5625)))
            });
        }
        for (&id, e) in sim.minecarts.lock().unwrap().iter() {
            out.push(Fixture {
                riders: e.rider_uuids(),
                refuses_mobs: false,
                ..plain(id, boxed(e.cart.pos, (0.98, 0.7)))
            });
        }
        // `Interaction` ловит снаряды, но урона не принимает.
        for (&id, d) in sim.displays.lock().unwrap().iter() {
            if let Some(size) = d.interaction_size() {
                out.push(Fixture {
                    refuses: true,
                    ..plain(id, boxed(d.pos, size))
                });
            }
        }
        if !out.is_empty() {
            self.mark_invulnerable(out.iter_mut().map(|f| (f.id, &mut f.refuses)));
        }
        out
    }

    /// `hurtServer` мишени от снаряда.
    pub(super) fn hurt_fixture(&self, hit: FixtureHit) {
        let id = hit.target;
        let player = hit.owner.filter(|uuid| {
            let players = self.hub.players.lock().unwrap();
            players.contains_key(uuid)
        });
        let creative = player.is_some_and(|uuid| self.is_creative(uuid));
        if self.is_item_frame(id) {
            if !self.projectile_item_frame(id, creative)
                && self.hanging_shot(id, player, "minecraft:item_frame")
            {
                self.break_item_frame(id, creative);
            }
        } else if self.is_painting(id) {
            if self.hanging_shot(id, player, "minecraft:painting") {
                self.break_painting(id, creative);
            }
        } else if self.is_armor_stand(id) {
            // `#always_kills_armor_stands`: стрелы, трезубец, огненные шары,
            // черепа и заряды ветра; снежок и яйцо стойке ничего не делают.
            let kills = match hit.thrown {
                None => true,
                Some(kind) => matches!(
                    kind,
                    ThrownKind::SmallFireball
                        | ThrownKind::LargeFireball
                        | ThrownKind::DragonFireball
                        | ThrownKind::WitherSkull
                        | ThrownKind::WindCharge
                ),
            };
            if kills {
                self.break_armor_stand(id, creative);
            }
        } else if self.sim().boats.lock().unwrap().contains_key(&id) {
            if let Some(damage) = self.vehicle_shot(id, player, hit.damage, creative) {
                self.hurt_boat(id, damage, creative);
            }
        } else if self.sim().minecarts.lock().unwrap().contains_key(&id) {
            if let Some(speed) = hit.flaming
                && self.blow_minecart(id, speed)
            {
                return;
            }
            if let Some(damage) = self.vehicle_shot(id, player, hit.damage, creative) {
                self.hurt_minecart(id, damage, creative, false);
            }
        } else {
            self.hurt_attached(id, hit.owner.map(|uuid| uuid.as_u128()));
        }
    }

    /// `HangingBreakByEntityEvent` для игрока, иначе `HangingBreakEvent`.
    fn hanging_shot(&self, id: i32, player: Option<Uuid>, kind: &str) -> bool {
        let Some(uuid) = player else {
            return self.hanging_break_event(id, "ENTITY");
        };
        let at = self.plugin_entity(id).map_or([0.0; 3], |e| e.pos);
        let block = at.map(|v| v.floor() as i32);
        !self.hanging_cancelled(Event::HangingBreak, uuid, kind, id, block, 0)
    }

    /// События урона транспорту зовутся, только если стрелял игрок.
    fn vehicle_shot(
        &self,
        id: i32,
        player: Option<Uuid>,
        damage: f32,
        creative: bool,
    ) -> Option<f32> {
        let Some(uuid) = player else {
            return Some(damage);
        };
        let dealt = self.vehicle_damage(id);
        self.vehicle_hit(uuid, id, damage, creative, dealt)
    }

    /// `Entity.setPos` для всего, кроме мобов и жителей: место, которое увидит
    /// клиент, и поворот. `look` — новый поворот, `settle` — `/tp` гасит
    /// вертикальную скорость. `None` — такой сущности нет.
    pub(super) fn write_place(
        &self,
        id: i32,
        pos: [f64; 3],
        look: Option<(f32, f32)>,
        settle: bool,
    ) -> Option<([f64; 3], f32, f32)> {
        let sim = self.sim();
        let fall = |vel: &mut [f64; 3]| {
            if settle {
                vel[1] = 0.0;
            }
        };
        if let Some(d) = sim.dropped.lock().unwrap().get_mut(&id) {
            d.pos = pos;
            return Some((pos, 0.0, 0.0));
        }
        if let Some(a) = sim.arrows.lock().unwrap().get_mut(&id) {
            a.pos = pos;
            fall(&mut a.vel);
            let (yaw, pitch) = a.facing();
            return Some((pos, yaw, pitch));
        }
        if let Some(b) = sim.boats.lock().unwrap().get_mut(&id) {
            b.pos = pos;
            fall(&mut b.vel);
            b.yaw = look.map_or(b.yaw, |l| l.0);
            return Some((pos, b.yaw, 0.0));
        }
        if let Some(e) = sim.minecarts.lock().unwrap().get_mut(&id) {
            e.cart.pos = pos;
            fall(&mut e.cart.vel);
            e.cart.yaw = look.map_or(e.cart.yaw, |l| l.0);
            return Some((pos, e.cart.yaw, 0.0));
        }
        if let Some(t) = sim.tnt.lock().unwrap().get_mut(&id) {
            t.pos = pos;
            fall(&mut t.vel);
            return Some((pos, 0.0, 0.0));
        }
        if let Some(o) = sim.orbs.lock().unwrap().get_mut(&id) {
            o.pos = pos;
            fall(&mut o.vel);
            o.on_ground |= settle;
            return Some((pos, 0.0, 0.0));
        }
        if let Some(c) = sim.clouds.lock().unwrap().get_mut(&id) {
            c.pos = pos;
            return Some((pos, 0.0, 0.0));
        }
        if let Some(e) = sim.eyes.lock().unwrap().get_mut(&id) {
            e.pos = pos;
            fall(&mut e.vel);
            return Some((pos, 0.0, 0.0));
        }
        if let Some(f) = sim.fish.lock().unwrap().get_mut(&id) {
            f.pos = pos;
            fall(&mut f.vel);
            return Some((pos, 0.0, 0.0));
        }
        if let Some(b) = sim.falling_blocks.lock().unwrap().get_mut(&id) {
            b.pos = pos;
            fall(&mut b.vel);
            return Some((pos, 0.0, 0.0));
        }
        if let Some(st) = sim.armor_stands.lock().unwrap().get_mut(&id) {
            st.pos = pos;
            fall(&mut st.vel);
            st.yaw = look.map_or(st.yaw, |l| l.0);
            return Some((pos, st.yaw, 0.0));
        }
        if let Some(d) = sim.displays.lock().unwrap().get_mut(&id) {
            d.pos = pos;
            (d.yaw, d.pitch) = look.unwrap_or((d.yaw, d.pitch));
            return Some((pos, d.yaw, d.pitch));
        }
        // `BlockAttachedEntity.setPos`: блок под точкой, сторона прежняя, а
        // клиенту уходит угол блока (`HangingEntity.trackingPosition`).
        let block = pos.map(|v| v.floor() as i32);
        let corner = block.map(f64::from);
        let frame = {
            let mut frames = sim.item_frames.lock().unwrap();
            frames.get_mut(&id).map(|f| {
                let was = std::mem::replace(&mut f.pos, block);
                (was, f.angles())
            })
        };
        if let Some((was, (yaw, pitch))) = frame {
            self.contents_changed(was);
            self.contents_changed(block);
            return Some((corner, yaw, pitch));
        }
        if let Some(p) = sim.paintings.lock().unwrap().get_mut(&id) {
            p.pos = block;
            let (yaw, pitch) = p.angles();
            return Some((corner, yaw, pitch));
        }
        None
    }

    /// То же без пакета: клиент ставит седока сам.
    pub(super) fn set_place(&self, id: i32, pos: [f64; 3]) {
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.mob.pos = pos;
            e.sent = play::quantize(pos);
        } else if self.write_place(id, pos, None, false).is_none() {
            let mut props = self.sim().props.lock().unwrap();
            if let Some(p) = props.get_mut(&id) {
                p.pos = pos;
            }
        }
    }
}

/// Рамка сущности с точкой в середине низа.
fn boxed([x, y, z]: [f64; 3], (width, height): (f64, f64)) -> [[f64; 3]; 2] {
    let r = width / 2.0;
    [[x - r, y, z - r], [x + r, y + height, z + r]]
}

/// Урон снаряда не-мобам (`onHitEntity`); у стрел он считается по скорости.
pub(super) fn thrown_damage(kind: ThrownKind, vel: [f64; 3]) -> f32 {
    match kind {
        ThrownKind::SmallFireball => 5.0,
        ThrownKind::LargeFireball => 6.0,
        ThrownKind::WitherSkull => 8.0,
        ThrownKind::WindCharge | ThrownKind::LlamaSpit => 1.0,
        ThrownKind::ShulkerBullet => 4.0,
        ThrownKind::IceBall => crate::arrows::ice_ball_damage(vel),
        _ => 0.0,
    }
}
