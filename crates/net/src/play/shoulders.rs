//! Попугаи на плечах игрока (`ServerPlayer.handleShoulderEntities`): моб
//! уходит из мира в NBT игрока и возвращается, когда тот оттолкнётся,
//! нырнёт, взлетит, ляжет спать, получит урон или погибнет.

use super::*;
use crate::mobs::{self as mb, Species};
use chunkwake_world::nbt::{Compound, Tag};

/// `Player.DATA_SHOULDER_PARROT_LEFT` и `_RIGHT`.
const META_LEFT: u8 = 19;
/// `removeEntitiesOnShoulder`: раньше попугай не слетает.
const SETTLE: i64 = 20;

/// Плечи одного игрока: левое, правое и тик последней посадки.
#[derive(Clone, Default)]
pub(super) struct Shoulders {
    pub(super) seats: [Option<Compound>; 2],
    since: i64,
}

#[own_unit]
impl Shoulders {
    pub(super) fn loaded(seats: [Option<Compound>; 2]) -> Self {
        Self { seats, since: 0 }
    }

    /// `setEntityOnShoulder`: сперва левое плечо, потом правое.
    fn sit(&mut self, mob: Compound, now: i64) -> bool {
        let Some(seat) = self.seats.iter_mut().find(|s| s.is_none()) else {
            return false;
        };
        *seat = Some(mob);
        self.since = now;
        true
    }

    /// `removeEntitiesOnShoulder`.
    fn leave(&mut self, now: i64) -> Vec<Compound> {
        if self.since + SETTLE >= now {
            return Vec::new();
        }
        self.seats.iter_mut().filter_map(Option::take).collect()
    }

    /// `extractParrotVariant`: окрас для метаданных.
    fn variants(&self) -> [Option<i32>; 2] {
        [0, 1].map(|i| {
            let tag = self.seats[i].as_ref()?;
            let parrot = tag.get("id").and_then(Tag::as_str) == Some("minecraft:parrot");
            let variant = tag.get("Variant").and_then(Tag::as_i64).unwrap_or(0);
            parrot.then_some(variant.clamp(0, 4) as i32)
        })
    }
}

#[own_unit]
impl PlayPlan {
    /// Плечи из сохранения при входе.
    pub(super) fn load_shoulders(&self, uuid: Uuid, seats: [Option<Compound>; 2]) {
        let mut all = self.shoulders.lock().unwrap();
        if seats.iter().any(Option::is_some) {
            all.insert(uuid, Shoulders::loaded(seats));
        } else {
            all.remove(&uuid);
        }
    }

    pub(super) fn saved_shoulders(&self, uuid: Uuid) -> [Option<Compound>; 2] {
        let all = self.shoulders.lock().unwrap();
        all.get(&uuid).map(|s| s.seats.clone()).unwrap_or_default()
    }

    /// Попугаи на плечах для нового зрителя и самого игрока; `None` — пусто.
    pub(super) fn shoulder_packet(&self, uuid: Uuid, entity_id: i32) -> Option<Vec<u8>> {
        let variants = self.shoulders.lock().unwrap().get(&uuid)?.variants();
        variants
            .iter()
            .any(Option::is_some)
            .then(|| self.shoulder_meta(entity_id, variants))
    }

    fn shoulder_meta(&self, entity_id: i32, [left, right]: [Option<i32>; 2]) -> Vec<u8> {
        play::entity_meta(
            self.ids.set_entity_data,
            entity_id,
            &[
                (META_LEFT, play::Meta::OptInt(left)),
                (META_LEFT + 1, play::Meta::OptInt(right)),
            ],
        )
    }

    /// `ShoulderRidingEntity.setEntityOnShoulder`: моб садится, если игрок
    /// стоит на земле, не едет и не в воде.
    pub(super) fn mob_shoulder(&self, id: i32, owner: Uuid) {
        let grounded = self
            .live
            .lock()
            .unwrap()
            .get(&owner)
            .is_some_and(|l| l.extra.on_ground && l.health > 0.0);
        let Some((pos, entity_id, _)) = self.player_spot(owner) else {
            return;
        };
        if !grounded || self.vehicle_of(owner).is_some() || self.unfit_for_parrots(pos) {
            return;
        }
        if !self
            .shoulders
            .lock()
            .unwrap()
            .get(&owner)
            .is_none_or(|s| s.seats.iter().any(Option::is_none))
        {
            return;
        }
        let taken = self.sim().mobs.lock().unwrap().remove(&id);
        let Some(e) = taken else {
            return;
        };
        self.hub.remove_tracked(&[id]);
        let mut tag = mobs::mob_to_nbt(&e.mob, &self.survival.effects, &self.item_names);
        tag.insert("id".into(), Tag::String(e.mob.species.name().to_owned()));
        let now = self.game_time();
        let variants = {
            let mut all = self.shoulders.lock().unwrap();
            let seats = all.entry(owner).or_default();
            seats.sit(tag, now);
            seats.variants()
        };
        self.hub.send(None, self.shoulder_meta(entity_id, variants));
    }

    /// `ServerPlayer.removeEntitiesOnShoulder`: попугаи слетают у головы.
    pub(super) fn release_shoulders(&self, uuid: Uuid) {
        if self.shoulders.lock().unwrap().is_empty() {
            return;
        }
        let Some((pos, entity_id, dim)) = self.player_spot(uuid) else {
            return;
        };
        let now = self.game_time();
        let gone = {
            let mut all = self.shoulders.lock().unwrap();
            let Some(seats) = all.get_mut(&uuid) else {
                return;
            };
            let gone = seats.leave(now);
            if gone.is_empty() {
                return;
            }
            all.remove(&uuid);
            gone
        };
        self.hub
            .send(None, self.shoulder_meta(entity_id, [None; 2]));
        let at = [pos[0], pos[1] + f64::from(0.7f32), pos[2]];
        with_dim(dim, || {
            for tag in gone {
                let species = tag
                    .get("id")
                    .and_then(Tag::as_str)
                    .and_then(Species::from_name);
                let Some(species) = species else {
                    continue;
                };
                self.spawn_shoulder_mob(species, at, uuid, &tag);
            }
        });
    }

    fn player_spot(&self, uuid: Uuid) -> Option<([f64; 3], i32, Dimension)> {
        let players = self.hub.players.lock().unwrap();
        players
            .get(&uuid)
            .map(|p| (p.pos, p.entity_id, p.dimension))
    }

    /// Ноги в воде или рыхлом снегу.
    fn unfit_for_parrots(&self, pos: [f64; 3]) -> bool {
        use crate::environment::{POWDER_SNOW, WATER};
        let state = self.block(pos.map(|v| v.floor() as i32));
        self.environment_kind(state) & (WATER | POWDER_SNOW) != 0
    }

    /// `ServerPlayer.handleShoulderEntities` для всех, у кого кто-то сидит.
    pub(super) fn tick_shoulders(&self) {
        let seated: Vec<(Uuid, [Option<Compound>; 2])> = {
            let all = self.shoulders.lock().unwrap();
            if all.is_empty() {
                return;
            }
            all.iter().map(|(&u, s)| (u, s.seats.clone())).collect()
        };
        for (uuid, seats) in seated {
            let Some((pos, _, dim)) = self.player_spot(uuid) else {
                continue;
            };
            let state = self.live.lock().unwrap().get(&uuid).map(|l| {
                l.extra.fall > 0.5
                    || l.extra.flags & crate::live::FLYING_FLAG != 0
                    || l.extra.sleep_ticks >= 0
                    || l.game_mode == 3
            });
            let Some(shaken) = state else {
                continue;
            };
            let off = with_dim(dim, || {
                for tag in seats.iter().flatten() {
                    self.shoulder_ambient(tag, pos);
                }
                shaken || self.unfit_for_parrots(pos)
            });
            if off {
                self.release_shoulders(uuid);
            }
        }
    }

    /// `playShoulderEntityAmbientSound`: раз в 200 тиков попугай передразнивает
    /// моба рядом или подаёт голос.
    fn shoulder_ambient(&self, tag: &Compound, pos: [f64; 3]) {
        let silent = tag.get("Silent").and_then(Tag::as_i64).unwrap_or(0) != 0;
        let parrot = tag.get("id").and_then(Tag::as_str) == Some("minecraft:parrot");
        if silent || !parrot || !rand::random::<u32>().is_multiple_of(200) {
            return;
        }
        let near: Vec<&'static str> = if rand::random::<bool>() {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.values()
                .filter(|e| mb::parrot_target_in_range(pos, (0.6, 1.8), e.mob.pos, e.mob.size()))
                .filter_map(|e| mb::parrot_imitation_sound(e.mob.species))
                .collect()
        } else {
            Vec::new()
        };
        let (sound, volume) = if near.is_empty() {
            ("minecraft:entity.parrot.ambient", 1.0)
        } else {
            (near[rand::random::<u32>() as usize % near.len()], 0.7)
        };
        let pitch = mb::parrot_imitation_pitch(rand::random(), rand::random());
        self.play_sound(None, sound, crate::sounds::PLAYERS, pos, volume, pitch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parrot(variant: i32) -> Compound {
        Compound::from([
            ("id".into(), Tag::String("minecraft:parrot".into())),
            ("Variant".into(), Tag::Int(variant)),
        ])
    }

    #[test]
    fn left_shoulder_fills_first_and_two_is_all() {
        let mut s = Shoulders::default();
        assert!(s.sit(parrot(3), 100));
        assert_eq!(s.variants(), [Some(3), None]);
        assert!(s.sit(parrot(1), 110));
        assert_eq!(s.variants(), [Some(3), Some(1)]);
        assert!(!s.sit(parrot(0), 120));
    }

    /// `timeEntitySatOnShoulder + 20 < gameTime`.
    #[test]
    fn nobody_leaves_within_a_second() {
        let mut s = Shoulders::default();
        s.sit(parrot(0), 100);
        assert!(s.leave(120).is_empty());
        assert_eq!(s.leave(121).len(), 1);
        assert_eq!(s.variants(), [None, None]);
    }
}
