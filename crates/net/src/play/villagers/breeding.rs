//! Размножение.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `VillagerMakeLove`: пара, 275-325 тиков, свободная кровать и ребёнок.
    pub(super) fn breed_step(
        &self,
        id: i32,
        v: &mut Villager,
        others: &[VillagerRef],
        breedable: &[(i32, bool, String)],
        births: &mut Vec<Birth>,
        later: &mut Vec<Later>,
    ) -> Option<([f64; 3], f32)> {
        let now = self.game_time();
        if let Some(target) = v.breed_target {
            let Some((other_id, _, pos)) = others
                .iter()
                .find(|(other, uuid, _)| *other != id && *uuid == target)
            else {
                v.breed_target = None;
                v.breed_partner = None;
                v.breed_until = 0;
                return None;
            };
            let partner_ok = breedable.iter().any(|(pid, ok, _)| pid == other_id && *ok);
            // `VillagerMakeLove.canStillUse`: `time <= birthTimestamp`
            // и `isBreedingPossible` (цель видна, оба могут размножаться).
            if !partner_ok || !self.can_breed(v) {
                v.breed_target = None;
                v.breed_partner = None;
                v.breed_until = 0;
                return None;
            }
            if v.breed_until == 0 {
                v.breed_until = now + 275 + i64::from(rand::random::<u32>() % 50);
                // `VillagerMakeLove.start`: event 18 (сердечки) обоим.
                self.hub
                    .send(None, inv::entity_event(self.ids.entity_event, id, 18));
                if let Some(partner) = v.breed_partner {
                    self.hub
                        .send(None, inv::entity_event(self.ids.entity_event, partner, 18));
                }
            }
            // `canStillUse` ложно после `birthTimestamp` без рождения —
            // поведение останавливается и `BREED_TARGET` стирается.
            if now > v.breed_until {
                v.breed_target = None;
                v.breed_partner = None;
                v.breed_until = 0;
                return None;
            }
            let dist = crate::mobs::dist2(v.pos, *pos);
            if dist > 5.0 {
                // `tick`: пока пара дальше 5 (в квадрате), идём навстречу
                // (`lockGazeAndWalkToEachOther(..., 0.5, 2)`).
                if let Some(step) = stop_point(v.pos, *pos, COURT_STOP) {
                    return self.walk_step(v, step, 0.5);
                }
                let yaw = look_yaw(v.pos, *pos);
                v.yaw = yaw;
                return Some((v.pos, yaw));
            }
            // Близко: взгляд друг на друга и шаг навстречу каждый тик, причём
            // обоим — `lockGazeAndWalkToEachOther` ставит цель и партнёру.
            let yaw = look_yaw(v.pos, *pos);
            v.yaw = yaw;
            later.push(Later::Come(*other_id, v.pos));
            if now >= v.breed_until {
                // `eatAndDigestFood` обоим, затем `tryToGiveBirth`.
                self.eat_and_digest_food(v);
                if let Some(partner) = v.breed_partner {
                    later.push(Later::Eat(partner));
                }
                self.try_birth(id, v, breedable, births);
            } else if rand::random::<u32>().is_multiple_of(35) {
                // `VillagerMakeLove.tick`: 1/35 — сердечки (12) обоим.
                self.hub
                    .send(None, inv::entity_event(self.ids.entity_event, id, 12));
                if let Some(partner) = v.breed_partner {
                    self.hub
                        .send(None, inv::entity_event(self.ids.entity_event, partner, 12));
                }
            }
            return Some((v.pos, yaw));
        }
        if !self.can_breed(v) || v.activity != Activity::Idle {
            return None;
        }
        let partner = others
            .iter()
            .filter(|(other, _, _)| *other != id)
            .filter(|(other, _, pos)| {
                breedable.iter().any(|(pid, ok, _)| pid == other && *ok)
                    && crate::mobs::dist2(v.pos, *pos) <= 8.0 * 8.0
            })
            .min_by(|a, b| {
                crate::mobs::dist2(v.pos, a.2).total_cmp(&crate::mobs::dist2(v.pos, b.2))
            });
        let (partner_id, uuid, pos) = partner?;
        v.breed_target = Some(*uuid);
        v.breed_partner = Some(*partner_id);
        v.breed_until = 0;
        self.walk_step(v, *pos, 0.21)
    }

    /// `VillagerMakeLove.tryToGiveBirth`: свободная кровать и запрос на
    /// рождение (сам спавн — после цикла, без блокировки жителей).
    pub(super) fn try_birth(
        &self,
        id: i32,
        v: &mut Villager,
        breedable: &[(i32, bool, String)],
        births: &mut Vec<Birth>,
    ) {
        let Some(bed) = self.take_vacant_bed(v) else {
            self.hub
                .send(None, inv::entity_event(self.ids.entity_event, id, 13));
            if let Some(partner) = v.breed_partner {
                self.hub
                    .send(None, inv::entity_event(self.ids.entity_event, partner, 13));
            }
            v.breed_target = None;
            v.breed_partner = None;
            v.breed_until = 0;
            return;
        };
        let partner_kind = v
            .breed_partner
            .and_then(|pid| breedable.iter().find(|(bid, _, _)| *bid == pid))
            .map(|(_, _, kind)| kind.clone())
            .unwrap_or_else(|| v.kind.clone());
        // `Villager.getBreedOffspring`: 50% биом, 25% родитель, 25% партнёр.
        // Биомы в симуляции не моделируются, поэтому ветка биома — plains.
        let kind = offspring_kind(
            rand::random::<f64>(),
            "minecraft:plains",
            &v.kind,
            &partner_kind,
        );
        births.push(Birth {
            parent: id,
            partner: v.breed_partner,
            pos: v.pos,
            kind,
            bed,
        });
        v.breed_target = None;
        v.breed_partner = None;
        v.breed_until = 0;
    }

    /// Выполняет отложенные рождения: ребёнок с `Age:-24000`, кулдаун
    /// `6000` у обоих родителей (вне блокировки жителей).
    pub(super) fn process_births(&self, births: Vec<Birth>) {
        for birth in births {
            let Some(child) = self.summon_trader(TraderKind::Villager, birth.pos, None) else {
                self.release_poi(birth.bed);
                continue;
            };
            {
                let mut villagers = self.sim().villagers.lock().unwrap();
                if let Some(c) = villagers.get_mut(&child) {
                    c.age = -24_000;
                    c.kind = birth.kind.clone();
                    c.profession = "minecraft:none".into();
                    c.level = 1;
                    c.xp = 0;
                    c.offers.clear();
                    c.home = Some(birth.bed);
                    c.sent_pos = play::quantize(birth.pos);
                }
                if let Some(p) = villagers.get_mut(&birth.parent) {
                    p.age = 6000;
                }
                if let Some(pid) = birth.partner
                    && let Some(p) = villagers.get_mut(&pid)
                {
                    p.age = 6000;
                }
            }
            self.claim_poi(birth.bed, child);
            self.hub.send(
                None,
                play::entity_meta(
                    self.ids.set_entity_data,
                    child,
                    &[(16, play::Meta::Bool(true))],
                ),
            );
            self.hub
                .send(None, inv::entity_event(self.ids.entity_event, child, 12));
        }
    }
}
