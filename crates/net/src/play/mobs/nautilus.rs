//! `AbstractNautilus.mobInteract`: у диких взрослых своя приманка для
//! приручения. Любую рыбу они замечают, но съедят только иглобрюха.

use super::*;

pub(super) fn clear_input(m: &mut Mob) {
    m.nautilus_input = 0;
    m.xxa = 0.0;
    m.yya = 0.0;
    m.zza = 0.0;
    m.move_speed = 0.0;
}

pub(super) fn tick_ridden(m: &mut Mob, yaw: f32, pitch: f32) {
    if !m.horse_saddle {
        clear_input(m);
        return;
    }
    let delta = (yaw - m.yaw + 180.0).rem_euclid(360.0) - 180.0;
    m.yaw += delta * 0.5;
    m.head_yaw = m.yaw;
    m.pitch = pitch * 0.5;
    let key = |bit: u8| f64::from(u8::from(m.nautilus_input & bit != 0));
    let forward = key(1) - key(2);
    let forward = if forward < 0.0 {
        forward * 0.5
    } else {
        forward
    };
    let (sin, cos) = f64::from(pitch).to_radians().sin_cos();
    m.xxa = key(4) - key(8);
    m.yya = -sin * forward;
    m.zza = cos * forward;
    m.move_speed = m.speed() * if m.in_water { 0.0325 } else { 0.02 };
}

fn dash(m: &mut Mob, power: i32, yaw: f32, pitch: f32, block_factor: f64) -> bool {
    if !m.horse_saddle || !m.ridden || m.nautilus_dash_cooldown != 0 || power < 0 {
        return false;
    }
    let scale = if power >= 90 {
        1.0
    } else {
        0.4 + 0.4 * f64::from(power) / 90.0
    };
    let impulse = scale * m.speed() * block_factor * if m.in_water { 1.2 } else { 0.5 };
    let (sy, cy) = f64::from(yaw).to_radians().sin_cos();
    let (sp, cp) = f64::from(pitch).to_radians().sin_cos();
    m.vel[0] -= impulse * sy * cp;
    m.vel[1] -= impulse * sp;
    m.vel[2] += impulse * cy * cp;
    m.nautilus_dash_cooldown = 40;
    true
}

pub(super) fn tick_dash(m: &mut Mob) -> bool {
    let ready = m.nautilus_dash_cooldown == 1;
    m.nautilus_dash_cooldown = m.nautilus_dash_cooldown.saturating_sub(1);
    ready
}

#[own_unit]
impl PlayPlan {
    /// Клавиши седока: наутилус плывёт по ним, лежачий верблюд от «вперёд»
    /// встаёт.
    pub(in crate::play) fn ride_input(&self, uuid: Uuid, id: i32, input: u8) {
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id)
            && e.rider.is_some_and(|r| r.0 == uuid)
        {
            e.mob.rider_forward = input & 3 == 1;
            if e.mob.species.is_nautilus() {
                e.mob.nautilus_input = input;
            }
        }
    }

    pub(in crate::play) fn nautilus_jump(&self, uuid: Uuid, id: i32, power: i32) {
        let Some((_, yaw, pitch)) = self.player_at(uuid) else {
            return;
        };
        let (pos, vel, sound, source, mount) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else { return };
            let m = &mut e.mob;
            if !m.species.is_nautilus() || !m.alive() || e.rider.is_none_or(|r| r.0 != uuid) {
                return;
            }
            let [x, y, z] = m.pos;
            let factor = if !m.in_water
                && self
                    .block([
                        x.floor() as i32,
                        (y - 0.500001).floor() as i32,
                        z.floor() as i32,
                    ])
                    .is_some_and(|b| {
                        matches!(
                            self.state_name(b),
                            "minecraft:soul_sand" | "minecraft:honey_block"
                        )
                    }) {
                0.4
            } else {
                1.0
            };
            if !dash(m, power, yaw, pitch, factor) {
                return;
            }
            (
                m.pos,
                m.vel,
                m.sound("dash"),
                sound_source(m.species),
                m.uuid,
            )
        };
        self.hub.send_about(
            id,
            play::set_entity_motion(self.ids.set_entity_motion, id, vel),
        );
        self.play_sound(None, &sound, source, pos, 1.0, 1.0);
        self.emit_vibration_from(pos, "minecraft:entity_action", Uuid::from_u128(mount));
    }

    pub(super) fn nautilus_breath(&self, riders: &[Uuid], now: i64) {
        if riders.is_empty() {
            return;
        }
        let Some(&id) = self
            .survival
            .effects
            .get("minecraft:breath_of_the_nautilus")
        else {
            return;
        };
        for &uuid in riders {
            if now % 40 != 0
                && self
                    .live
                    .lock()
                    .unwrap()
                    .get(&uuid)
                    .is_some_and(|l| l.effects.iter().any(|fx| fx.id == id))
            {
                continue;
            }
            let effect = crate::survival::Effect {
                ambient: true,
                ..crate::survival::Effect::plain(id, 0, 60)
            };
            let _ = self.push_control(
                uuid,
                Control::Effect {
                    effect,
                    force: false,
                    command: false,
                },
            );
        }
    }
}

#[derive(Debug, PartialEq)]
enum Feeding {
    Tame(bool),
    Heal,
    Grow,
    Love,
}

fn feed(
    m: &mut Mob,
    player: u128,
    in_tag: impl Fn(&str) -> bool,
    nutrition: Option<i32>,
    tame_roll: impl FnOnce() -> bool,
) -> Option<Feeding> {
    if !m.tamed && !m.is_baby() {
        if !in_tag("minecraft:nautilus_taming_items") {
            return None;
        }
        let success = tame_roll();
        if success {
            m.owner = Some(player);
            m.tamed = true;
            m.nav.stop();
        }
        return Some(Feeding::Tame(success));
    }
    if !in_tag("minecraft:nautilus_food") {
        return None;
    }
    if m.is_baby() {
        if m.age_locked {
            return None;
        }
        m.age = feed_baby(m.age);
        m.fed();
        return Some(Feeding::Grow);
    }
    if m.health < m.max_health() {
        // `TamableAnimal.feed`: для рыбы из ведра нет компонента FOOD.
        m.health = (m.health + nutrition.map_or(1.0, |n| 2.0 * n as f32)).min(m.max_health());
        return Some(Feeding::Heal);
    }
    // `Animal.mobInteract` у обоих видов; у зомби нет цели спаривания,
    // `ZombieNautilus.getBreedOffspring` возвращает null.
    if m.can_fall_in_love() {
        m.love = 600;
        return Some(Feeding::Love);
    }
    None
}

/// `ItemUtils.createFilledResult`: полное ведро воды в руку, инвентарь
/// или на землю. В творческом оставить рыбу и выдать воду только один раз.
pub(super) fn use_food(
    inv: &mut Inventory,
    slot: usize,
    creative: bool,
    water: Option<i32>,
    changed: &mut Vec<usize>,
) -> Option<Stack> {
    if !creative {
        inv.consume_at(slot);
        changed.push(slot);
    }
    let bucket = Stack::new(water?, 1);
    if inv.slots[slot].is_none() {
        inv.slots[slot] = Some(bucket);
    } else if !creative || !inv.slots.iter().flatten().any(|s| s.same_kind(&bucket)) {
        let (slots, left) = inv.add(bucket.item, 1, 1);
        changed.extend(slots);
        if left > 0 && !creative {
            return Some(bucket);
        }
    }
    None
}

#[own_unit]
impl PlayPlan {
    pub(super) fn feed_nautilus(
        &self,
        uuid: Uuid,
        target: i32,
        inv: &mut Inventory,
        slot: usize,
        creative: bool,
    ) -> Option<MobUse> {
        let stack = inv.slots[slot]?;
        let name = self.item_name(stack.item);
        let in_tag = |key: &str| {
            self.survival
                .item_tags
                .get(key)
                .is_some_and(|tag| tag.contains(name))
        };
        let water = if in_tag("minecraft:nautilus_bucket_food") {
            Some(self.item_id("minecraft:water_bucket")?)
        } else {
            None
        };
        let nutrition = effective_food(
            self.survival
                .items
                .get(stack.item as usize)
                .and_then(|i| i.food),
            stack.extra,
        )
        .map(|f| f.nutrition);
        let (act, pos, species, sound) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let m = &mut mobs.get_mut(&target)?.mob;
            if !m.alive() || !m.species.is_nautilus() {
                return None;
            }
            let act = feed(m, uuid.as_u128(), in_tag, nutrition, || {
                rand::Rng::gen_range(&mut rand::thread_rng(), 0..3) == 0
            })?;
            if act == Feeding::Love {
                self.love_cause.lock().unwrap().insert(target, uuid);
            }
            (act, m.pos, m.species, m.sound("eat"))
        };
        let mut changed = Vec::new();
        if let Some(left) = use_food(inv, slot, creative, water, &mut changed)
            && let Some((feet, yaw, pitch)) = self.player_at(uuid)
        {
            self.throw(uuid, feet, yaw, pitch, left);
        }
        let event = match act {
            Feeding::Tame(true) => {
                self.advancement_tame_animal(uuid, species.name(), false, &inv.slots, inv.selected);
                Some(7)
            }
            Feeding::Tame(false) => Some(6),
            Feeding::Love => Some(18),
            Feeding::Heal | Feeding::Grow => None,
        };
        if let Some(event) = event {
            self.hub.send_about(
                target,
                inv::entity_event(self.ids.entity_event, target, event),
            );
        }
        self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
        self.refresh_mob_meta(target);
        Some(match act {
            Feeding::Tame(_) | Feeding::Love => MobUse::Served(changed),
            Feeding::Heal | Feeding::Grow => MobUse::Slots(changed),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nautilus_rider_needs_saddle_for_movement_and_dash_only() {
        for species in [Species::Nautilus, Species::ZombieNautilus] {
            assert!(mb::horse_can_mount(species, true, false, false));
            assert!(!mb::horse_can_mount(species, false, true, false));
            assert!(!mb::horse_can_mount(species, true, true, true));
            assert_eq!(mb::ride_seats(species), 1);
            let mut m = Mob::new(species, [0.0; 3], 8);
            m.ridden = true;
            m.in_water = true;
            assert!(!dash(&mut m, 90, 0.0, 0.0, 1.0));
            m.horse_saddle = true;
            m.yaw = 179.0;
            m.nautilus_input = 2;
            tick_ridden(&mut m, -179.0, -30.0);
            assert_eq!((m.yaw, m.pitch), (180.0, -15.0));
            assert!((m.yya + 0.25).abs() < 1e-6 && m.zza < 0.0);
            assert_eq!(m.move_speed, m.speed() * 0.0325);
            let base = MobMeta::of(&m);
            assert!(dash(&mut m, 90, 90.0, 0.0, 1.0));
            assert!((m.vel[0] + 1.2 * m.speed()).abs() < 1e-6);
            assert_eq!(
                MobMeta::of(&m).fields(species, Some(base)),
                vec![(20, play::Meta::Bool(true))]
            );
            for elapsed in 1..=40 {
                assert!(!dash(&mut m, 90, 0.0, 0.0, 1.0));
                assert_eq!(tick_dash(&mut m), elapsed == 40);
                assert_eq!(MobMeta::of(&m).nautilus_dash, elapsed <= 6);
            }
            m.in_water = false;
            assert!(dash(&mut m, 45, 0.0, -90.0, 0.4));
            assert!((m.vel[1] - 0.12 * m.speed()).abs() < 1e-6);
        }
    }

    #[test]
    fn nautilus_taming_precedes_healing_and_breeding() {
        for species in [Species::Nautilus, Species::ZombieNautilus] {
            let mut m = Mob::new(species, [0.0; 3], 8);
            m.health = 10.0;
            let cod = |tag: &str| tag == "minecraft:nautilus_food";
            assert_eq!(feed(&mut m, 23, cod, Some(2), || panic!()), None);
            for success in [false, true] {
                assert_eq!(
                    feed(&mut m, 23, |_| true, Some(1), || success),
                    Some(Feeding::Tame(success))
                );
                assert_eq!(m.owner, success.then_some(23));
                assert_eq!(m.health, 10.0);
            }
            assert_eq!(
                feed(&mut m, 42, cod, None, || panic!()),
                Some(Feeding::Heal)
            );
            assert_eq!(m.health, 11.0);
            assert_eq!(
                feed(&mut m, 42, cod, Some(6), || panic!()),
                Some(Feeding::Heal)
            );
            assert_eq!(m.health, 15.0);
            assert_eq!(m.owner, Some(23));
            assert_eq!(
                feed(&mut m, 42, cod, Some(2), || panic!()),
                Some(Feeding::Love)
            );
            assert_eq!(feed(&mut m, 42, cod, Some(2), || panic!()), None);
        }
    }

    #[test]
    fn nautilus_baby_food_respects_age_lock() {
        let mut m = Mob::new(Species::Nautilus, [0.0; 3], 8);
        m.age = -1200;
        m.age_locked = true;
        let fish = |tag: &str| tag == "minecraft:nautilus_food";
        assert_eq!(feed(&mut m, 23, fish, None, || panic!()), None);
        m.age_locked = false;
        assert_eq!(
            feed(&mut m, 23, fish, None, || panic!()),
            Some(Feeding::Grow)
        );
        assert_eq!(m.age, -1080);
        assert!(!m.tamed);
    }

    #[test]
    fn nautilus_bucket_returns_water_even_in_creative() {
        let mut inv = Inventory::default();
        inv.slots[45] = Some(Stack::new(1, 1));
        let mut changed = Vec::new();
        for _ in 0..2 {
            assert_eq!(use_food(&mut inv, 45, true, Some(2), &mut changed), None);
        }
        assert_eq!(changed.len(), 1);
        assert_eq!(inv.slots[changed[0]], Some(Stack::new(2, 1)));
        assert_eq!(inv.slots[45], Some(Stack::new(1, 1)));
        assert_eq!(use_food(&mut inv, 45, false, Some(2), &mut changed), None);
        assert_eq!(inv.slots[45], Some(Stack::new(2, 1)));
        inv.slots.fill(Some(Stack::new(1, 2)));
        assert_eq!(
            use_food(&mut inv, 45, false, Some(2), &mut changed),
            Some(Stack::new(2, 1))
        );
        assert_eq!(inv.slots[45], Some(Stack::new(1, 1)));
    }
}
