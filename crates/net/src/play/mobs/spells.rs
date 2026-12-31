//! Заклинания эвокера и зелья ведьмы: то, что меняет мир.

use super::*;
use crate::mobs::goals::Fang;

#[own_unit]
impl PlayPlan {
    /// Голос моба по ходу цели: громкость 1, обычная высота.
    pub(super) fn mob_say(&self, id: i32, sound: &str) {
        let Some((pos, species, baby)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .filter(|e| !e.mob.silent)
            .map(|e| (e.mob.pos, e.mob.species, e.mob.is_baby()))
        else {
            return;
        };
        let base = if baby { 1.5 } else { 1.0 };
        let pitch = base + (rand::random::<f32>() - rand::random::<f32>()) * 0.2;
        self.play_sound(None, sound, sound_source(species), pos, 1.0, pitch);
    }

    /// `EvokerAttackSpellGoal.createSpellEntity`: клык встаёт на твёрдую
    /// опору между `high` и `low`; урон и исчезновение ведёт `tick_arrows`.
    pub(super) fn mob_evoker_fang(&self, id: i32, fang: Fang, low: f64, high: f64) {
        let Some(uuid) = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.uuid) else {
            return;
        };
        let (x, z) = (fang.x.floor() as i32, fang.z.floor() as i32);
        let sturdy = |y: i32| {
            self.block([x, y, z])
                .is_some_and(|s| self.survival.placement.sturdy(s, 1))
        };
        let floor = low.floor() as i32 - 1;
        let Some(y) = (floor..=high.floor() as i32).rev().find(|&y| sturdy(y - 1)) else {
            return;
        };
        let top = self.block([x, y, z]).map_or(0.0, |s| {
            self.shape_at(Some(s), [x, y, z])
                .iter()
                .fold(0.0, |t, b| b[4].max(t))
        });
        let Some(ty) = self
            .survival
            .entity_types
            .get("minecraft:evoker_fangs")
            .copied()
        else {
            return;
        };
        let pos = [fang.x, f64::from(y) + top, fang.z];
        let mut shot = crate::arrows::Arrow::flight(pos, [0.0; 3], true);
        shot.thrown_kind = Some(crate::arrows::ThrownKind::Fangs);
        shot.entity = Some("minecraft:evoker_fangs");
        shot.life = fang.warmup;
        shot.rot = Some((fang.angle.to_degrees(), 0.0));
        shot.owner = Some(Uuid::from_u128(uuid));
        shot.left_owner = false;
        self.launch(ty, shot);
        self.emit_vibration(pos, "minecraft:entity_place");
    }

    /// `EvokerSummonSpellGoal.performSpellCasting`: досаждатель служит
    /// эвокеру, кружит у места призыва и живёт `life` тиков.
    pub(super) fn mob_summon_vex(&self, id: i32, at: [i32; 3], life: i32) {
        let Some(owner) = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.uuid) else {
            return;
        };
        // `snapTo(BlockPos)`: угол клетки по высоте, середина по сторонам.
        let pos = [
            f64::from(at[0]) + 0.5,
            f64::from(at[1]),
            f64::from(at[2]) + 0.5,
        ];
        let vex = self.spawn_mob_with(Species::Vex, pos, 0.0, false, Some("SPELL"), |m| {
            m.owner = Some(owner);
            m.bound_origin = Some(at);
            m.limited_life = life;
        });
        if vex.is_some() {
            self.emit_vibration(pos, "minecraft:entity_place");
        }
    }

    /// `Witch.performRangedAttack`: своих лечит, прочих замедляет, травит,
    /// ослабляет или бьёт — splash-зельем из глаз.
    pub(super) fn mob_witch_attack(&self, id: i32, target: Uuid) {
        let player = {
            let players = self.hub.players.lock().unwrap();
            players.get(&target).map(|p| (p.pos, p.known_motion))
        };
        let status = player.and_then(|_| {
            let live = self.live.lock().unwrap();
            live.get(&target).map(|l| (l.health, l.effects.clone()))
        });
        let (eye, feet, uuid, goal) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            // Цель: ноги, глаза, скорость, здоровье, эффекты, свой ли.
            let goal = if let Some((pos, vel)) = player {
                let (health, effects) = status.unwrap_or((20.0, Vec::new()));
                Some((pos, pos[1] + mb::PLAYER_EYE, vel, health, effects, false))
            } else {
                mobs.values()
                    .find(|e| e.mob.uuid == target.as_u128() && e.mob.alive())
                    .map(|e| {
                        let m = &e.mob;
                        let raider = m.species.is_raider();
                        (
                            m.pos,
                            m.eye()[1],
                            m.vel,
                            m.health,
                            m.effects.clone(),
                            raider,
                        )
                    })
            };
            let Some(e) = mobs
                .get_mut(&id)
                .filter(|e| e.mob.alive() && e.mob.witch_drink_time <= 0)
            else {
                return;
            };
            if goal.as_ref().is_some_and(|g| g.5) {
                e.mob.target = None;
            }
            (e.mob.eye(), e.mob.pos, e.mob.uuid, goal)
        };
        let Some((to, to_eye, vel, health, effects, raider)) = goal.or_else(|| {
            let (to, height) = self.shot_target(target)?;
            Some((to, to[1] + height * 0.85, [0.0; 3], 20.0, Vec::new(), false))
        }) else {
            return;
        };
        let has = |name: &str| {
            let id = self.survival.effects.get(name);
            id.is_some_and(|id| effects.iter().any(|e| e.id == *id))
        };
        let dx = to[0] + vel[0] - feet[0];
        let dy = to_eye - f64::from(1.1f32) - feet[1];
        let dz = to[2] + vel[2] - feet[2];
        let dist = (dx * dx + dz * dz).sqrt();
        let potion = if raider && health <= 4.0 {
            "minecraft:healing"
        } else if raider {
            "minecraft:regeneration"
        } else {
            mb::witch_attack_potion(
                dist,
                health,
                has("minecraft:poison"),
                has("minecraft:slowness"),
                has("minecraft:weakness"),
                rand::random(),
            )
        };
        if self.wants(Event::WitchThrowPotion) {
            let token = entity_events::mob_token(id, Species::Witch);
            let victim = self.token_of(target.as_u128());
            if self.entity_cancelled(Event::WitchThrowPotion, || {
                format!("{token} {victim} {potion}")
            }) {
                return;
            }
        }
        let Some(potion) = chunkwake_protocol::components::potion_id(potion) else {
            return;
        };
        // `rangedAttackUncertainty`: чем сложнее, тем точнее.
        let spread = f64::from(14 - i32::from(self.difficulty().id()) * 4);
        let vel = crate::arrows::shoot(
            [dx, dy + dist * 0.2, dz],
            if dist <= 2.0 { 0.45 } else { 0.75 },
            spread,
            [rand::random(), rand::random(), rand::random()],
        );
        let from = [eye[0], eye[1] - 0.1, eye[2]];
        let mut shot = crate::arrows::Arrow::flight(from, vel, true);
        shot.thrown_kind = Some(crate::arrows::ThrownKind::Potion);
        shot.potion_extra = brewed_stack(0, potion).extra;
        shot.owner = Some(Uuid::from_u128(uuid));
        shot.left_owner = false;
        self.launch(self.survival.potion_entity_type, shot);
        self.play_sound(
            None,
            "minecraft:entity.witch.throw",
            crate::sounds::HOSTILE,
            feet,
            1.0,
            0.8 + rand::random::<f32>() * 0.4,
        );
    }
}
