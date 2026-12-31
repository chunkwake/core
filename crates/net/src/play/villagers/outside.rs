//! Что с жителями делают взрывы, снаряды и зелья.

use super::*;
use crate::arrows::ThrownKind;

/// Кого можно задеть: UUID, ноги, размер и номер сущности.
pub(in crate::play) type Mark = (u128, [f64; 3], (f64, f64), i32);

/// Горение от снаряда (`igniteForSeconds(5)`).
const SHOT_FIRE: u32 = 100;

#[own_unit]
impl PlayPlan {
    /// Живые жители и торговцы измерения.
    pub(in crate::play) fn villager_marks(&self) -> Vec<Mark> {
        let villagers = self.sim().villagers.lock().unwrap();
        let alive = villagers.iter().filter(|(_, v)| v.alive());
        alive
            .map(|(&id, v)| (v.uuid.as_u128(), v.pos, v.size(), id))
            .collect()
    }

    pub(in crate::play) fn villager_by_uuid(&self, uuid: u128) -> Option<i32> {
        let villagers = self.sim().villagers.lock().unwrap();
        let mut all = villagers.iter();
        all.find(|(_, v)| v.alive() && v.uuid.as_u128() == uuid)
            .map(|(&id, _)| id)
    }

    /// `LivingEntity.addEffect` для жителя.
    pub(in crate::play) fn give_villager_effect(
        &self,
        id: i32,
        effect: crate::survival::Effect,
    ) -> bool {
        let mut villagers = self.sim().villagers.lock().unwrap();
        let Some(v) = villagers.get_mut(&id).filter(|v| v.alive()) else {
            return false;
        };
        v.add_effect(effect);
        true
    }

    /// Поджигает не меньше чем на `ticks`.
    pub(in crate::play) fn ignite_villager(&self, id: i32, ticks: u32) {
        if let Some(v) = self.sim().villagers.lock().unwrap().get_mut(&id) {
            let burning = &mut v.body.environment.burning;
            *burning = (*burning).max(ticks);
        }
    }

    /// Взрыв: урон и толчок. `amount_of` считает их по ногам, размеру и глазам.
    pub(in crate::play) fn blast_villagers(
        &self,
        kind: &'static str,
        by: Option<u128>,
        direct: Option<(i32, &'static str)>,
        amount_of: impl Fn([f64; 3], (f64, f64), f64) -> Option<(f32, [f64; 3])>,
    ) {
        let mut hits = Vec::new();
        for (&id, v) in self.sim().villagers.lock().unwrap().iter_mut() {
            if !v.alive() {
                continue;
            }
            if let Some((damage, push)) = amount_of(v.pos, v.size(), v.eye_height()) {
                for (vel, add) in v.body.vel.iter_mut().zip(push) {
                    *vel += add;
                }
                hits.push((id, damage));
            }
        }
        if hits.is_empty() {
            return;
        }
        let blow = Blow {
            kind: Some(kind),
            direct,
            ..self.blow_by(by)
        };
        for (id, amount) in hits {
            if amount > 0.0 {
                self.strike_villager(id, Blow { amount, ..blow });
            }
        }
    }

    /// Прямое попадание особого снаряда; его взрыв считает вызывающий.
    pub(in crate::play) fn villager_shot(
        &self,
        id: i32,
        kind: ThrownKind,
        owner: Option<Uuid>,
        from: [f64; 3],
        direct: Option<(i32, &'static str)>,
    ) {
        use ThrownKind as K;
        let (amount, damage) = match kind {
            K::ShulkerBullet => (4.0, "minecraft:mob_projectile"),
            K::LargeFireball => (6.0, "minecraft:fireball"),
            K::SmallFireball => (5.0, "minecraft:fireball"),
            K::WitherSkull if owner.is_some() => (8.0, "minecraft:wither_skull"),
            K::WitherSkull => (5.0, "minecraft:magic"),
            K::WindCharge => (1.0, "minecraft:wind_charge"),
            _ => return,
        };
        let blow = Blow {
            amount,
            kind: Some(damage),
            from: (damage != "minecraft:magic").then_some(from),
            direct,
            ..self.blow_by(owner.map(|o| o.as_u128()))
        };
        if !self.strike_villager(id, blow) {
            return;
        }
        let effect = |name: &str, level, ticks| {
            if let Some(&effect) = self.survival.effects.get(name) {
                let effect = crate::survival::Effect::plain(effect, level, ticks);
                self.give_villager_effect(id, effect);
            }
        };
        match kind {
            K::ShulkerBullet => effect("minecraft:levitation", 0, 200),
            K::SmallFireball => self.ignite_villager(id, SHOT_FIRE),
            K::WitherSkull => match self.difficulty().id() {
                2 => effect("minecraft:wither", 1, 200),
                3 => effect("minecraft:wither", 1, 800),
                _ => {}
            },
            _ => {}
        }
    }

    /// Одно действие зелья или облака; `false` — такого жителя нет.
    pub(in crate::play) fn villager_potion(
        &self,
        id: i32,
        effect: crate::survival::Effect,
        instant: survival::Instant,
        strength: f64,
        owner: Option<u128>,
        from: Option<[f64; 3]>,
    ) -> bool {
        let amount = |base| crate::potions::splash_instant_amount(base, strength);
        match instant {
            survival::Instant::Heal(base) => {
                let health = {
                    let mut villagers = self.sim().villagers.lock().unwrap();
                    let Some(v) = villagers.get_mut(&id).filter(|v| v.alive()) else {
                        return false;
                    };
                    v.health = (v.health + amount(base)).min(v.max_health());
                    v.health
                };
                let meta = self.ids.set_entity_data;
                self.hub
                    .send_about(id, play::mob_data(meta, id, Some(health), None, None, None));
                true
            }
            survival::Instant::Harm(base) => {
                let blow = Blow {
                    amount: amount(base),
                    kind: Some("minecraft:indirect_magic"),
                    from,
                    ..self.blow_by(owner)
                };
                self.strike_villager(id, blow)
            }
            survival::Instant::Eat(..) => false,
            survival::Instant::None => self.give_villager_effect(id, effect),
        }
    }

    /// `ThrownSplashPotion.onHitAsPotion` для жителей.
    pub(in crate::play) fn splash_villagers(
        &self,
        effects: &[(crate::survival::Effect, survival::Instant)],
        pos: [f64; 3],
        margin: f64,
        picked: Option<&crate::play::entity_events::Splash>,
        direct: Option<Uuid>,
        owner: Option<u128>,
    ) {
        for (uuid, feet, size, id) in self.villager_marks() {
            let hit = direct.is_some_and(|d| d.as_u128() == uuid);
            let reach = crate::potions::splash_reach(pos, margin, feet, size);
            let Some(distance) = reach.or(hit.then_some(0.0)) else {
                continue;
            };
            let mut strength = crate::potions::splash_strength(distance, hit);
            if let Some(picked) = picked {
                match picked.get(&self.event_entity(id)) {
                    Some(&s) => strength = s,
                    None => continue,
                }
            }
            for &(mut effect, instant) in effects {
                if instant == survival::Instant::None {
                    if effect.duration > 1 {
                        effect.duration = (effect.duration as f64 * strength).round() as i32;
                    }
                    if effect.duration < 20 {
                        continue;
                    }
                }
                self.villager_potion(id, effect, instant, strength, owner, Some(pos));
            }
        }
    }
}
