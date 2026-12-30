//! `LivingEntity.pushEntities`: живые существа расталкивают друг друга, а в
//! тесноте задыхаются (`max_entity_cramming`).
//!
//! Проход один на мир за тик, после движения мобов: ваниль толкает в конце
//! `aiStep`, и толчок так же действует на движение следующего тика. Пары ищет
//! проход по отсортированной оси X, поэтому стадо в тысячу голов не даёт
//! миллиона сравнений.

use super::mobs::golem_watch::golem_takes_on;
use super::*;

/// `collisions.max-entity-collisions` в Paper.
const MAX_COLLISIONS: u8 = 8;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Id {
    Player(Uuid),
    Mob(i32),
    /// Житель или странствующий торговец.
    Villager(i32),
    /// Лодка и вагонетка: в толпе занимают место, толкаются своим кодом.
    Vehicle(i32),
}

#[derive(Clone, Debug)]
struct Body {
    id: Id,
    uuid: Uuid,
    pos: [f64; 3],
    /// Половина ширины и высота.
    half: f64,
    height: f64,
    /// Имя в команде; пусто, пока команд нет.
    team: Option<String>,
    vehicle: Option<Uuid>,
    /// `isVehicle`: везёт кого-то и сам не сдвигается.
    carries: bool,
    pushable: bool,
    /// Сам толкает соседей (`pushEntities`).
    pushes: bool,
    /// Вид моба (`IronGolem.doPush`).
    species: Option<crate::mobs::Species>,
    /// `Parrot.doPush` пропускает игроков.
    spares_players: bool,
}

fn overlap(a: &Body, b: &Body) -> bool {
    let reach = a.half + b.half;
    (a.pos[0] - b.pos[0]).abs() < reach
        && (a.pos[2] - b.pos[2]).abs() < reach
        && a.pos[1] < b.pos[1] + b.height
        && b.pos[1] < a.pos[1] + a.height
}

/// Соседи каждого тела, задевающие его коробку. Порядок `bodies` меняется.
fn touching(bodies: &mut [Body]) -> Vec<(u32, u32)> {
    bodies.sort_unstable_by(|a, b| (a.pos[0] - a.half).total_cmp(&(b.pos[0] - b.half)));
    let mut pairs = Vec::new();
    for (i, a) in bodies.iter().enumerate() {
        let edge = a.pos[0] + a.half;
        for (j, b) in bodies.iter().enumerate().skip(i + 1) {
            if b.pos[0] - b.half >= edge {
                break;
            }
            if overlap(a, b) {
                pairs.push((i as u32, j as u32));
            }
        }
    }
    pairs
}

/// `list.size() > max - 1`, столько же без пассажиров и `nextInt(4) == 0`.
fn cramming_hurts(around: usize, free: usize, max: i64, roll: u32) -> bool {
    max > 0 && around as i64 >= max && free as i64 >= max && roll.is_multiple_of(4)
}

/// Кого давит теснота.
fn crammed(bodies: &[Body], near: &[Vec<u32>], max: i64, mut roll: impl FnMut() -> u32) -> Vec<Id> {
    let hurts = |i: usize, roll: u32| {
        let free = near[i]
            .iter()
            .filter(|&&j| bodies[j as usize].vehicle.is_none());
        cramming_hurts(near[i].len(), free.count(), max, roll)
    };
    (0..bodies.len())
        .filter(|&i| bodies[i].pushes && near[i].len() as i64 >= max && hurts(i, roll()))
        .map(|i| bodies[i].id)
        .collect()
}

/// Толчки тика: кто (`doPush`) и кого. Каждому хватает [`MAX_COLLISIONS`].
fn shoves(bodies: &[Body], near: &[Vec<u32>]) -> Vec<(usize, usize)> {
    let mut used = vec![0u8; bodies.len()];
    let mut out = Vec::new();
    for (i, body) in bodies.iter().enumerate() {
        if !body.pushes {
            continue;
        }
        for &j in &near[i] {
            let j = j as usize;
            if used[i] >= MAX_COLLISIONS {
                break;
            }
            used[i] += 1;
            used[j] = used[j].saturating_add(1);
            let other = &bodies[j];
            let same_ride = body.vehicle.is_some() && body.vehicle == other.vehicle
                || body.vehicle == Some(other.uuid)
                || other.vehicle == Some(body.uuid);
            if same_ride
                || matches!(other.id, Id::Vehicle(_))
                || body.spares_players && matches!(other.id, Id::Player(_))
            {
                continue;
            }
            out.push((i, j));
        }
    }
    out
}

#[own_unit]
impl PlayPlan {
    pub(super) fn tick_crowds(&self) {
        // Без игроков и симуляции сущности спят.
        if self.hub.players.lock().unwrap().is_empty()
            && self.simulated_set().is_empty()
            && self.sim().forced.lock().unwrap().is_empty()
        {
            return;
        }
        let board = self.team_board();
        let teams = !board.is_empty();
        let (riding, carrying): (FastMap<Uuid, Uuid>, FastSet<Uuid>) = {
            let links = self.links.lock().unwrap();
            let pairs = links.iter().filter_map(|(id, l)| Some((*id, l.vehicle?)));
            let riding: FastMap<Uuid, Uuid> = pairs.collect();
            let carrying = riding.values().copied().collect();
            (riding, carrying)
        };
        let players = self.crowd_players(teams, &riding, &carrying);
        let max = self.rule_number("max_entity_cramming");
        let mut dims: Vec<Dimension> = self.dims.keys().copied().collect();
        dims.sort();
        for dim in dims {
            with_dim(dim, || {
                let mut bodies: Vec<Body> = players
                    .iter()
                    .filter(|(d, _)| *d == dim)
                    .map(|(_, b)| b.clone())
                    .collect();
                self.crowd_mobs(teams, &riding, &carrying, &mut bodies);
                self.crowd_villagers(teams, &riding, &mut bodies);
                self.crowd_vehicles(teams, &mut bodies);
                self.shove(&board, teams, max, &mut bodies);
            });
        }
    }

    fn crowd_players(
        &self,
        teams: bool,
        riding: &FastMap<Uuid, Uuid>,
        carrying: &FastSet<Uuid>,
    ) -> Vec<(Dimension, Body)> {
        let modes: FastMap<Uuid, (i32, f32)> = {
            let live = self.live.lock().unwrap();
            let mode = |l: &crate::live::Live| (i32::from(l.game_mode), l.health);
            live.iter().map(|(id, l)| (*id, mode(l))).collect()
        };
        let players = self.hub.players.lock().unwrap();
        let body = |p: &Online| {
            let uuid = p.entry.uuid;
            let (mode, health) = modes
                .get(&uuid)
                .copied()
                .unwrap_or((p.entry.game_mode, survival::MAX_HEALTH));
            let pushable = mode != 3 && health > 0.0 && !self.bodies.passes_through(p.entity_id);
            let body = Body {
                id: Id::Player(uuid),
                uuid,
                pos: p.pos,
                half: PLAYER_WIDTH / 2.0,
                height: PLAYER_HEIGHT,
                team: teams.then(|| p.entry.name.clone()),
                vehicle: riding.get(&uuid).copied(),
                carries: carrying.contains(&uuid),
                pushable,
                pushes: pushable,
                species: None,
                spares_players: false,
            };
            (p.dimension, body)
        };
        players
            .values()
            .map(body)
            .filter(|(_, b)| b.pushable)
            .collect()
    }

    fn crowd_mobs(
        &self,
        teams: bool,
        riding: &FastMap<Uuid, Uuid>,
        carrying: &FastSet<Uuid>,
        out: &mut Vec<Body>,
    ) {
        use crate::mobs::Species;
        let simulated = self.simulated_set();
        let mobs = self.sim().mobs.lock().unwrap();
        // Мобы на мобах: наездника и скакуна друг от друга не толкает.
        let mounts: FastSet<i32> = mobs.values().filter_map(|e| e.vehicle).collect();
        let mount_uuid = |id: i32| {
            mobs.get(&id)
                .map_or_else(|| entity_uuid(id), |e| Uuid::from_u128(e.mob.uuid))
        };
        for (&id, entry) in mobs.iter() {
            let m = &entry.mob;
            let still = matches!(m.species, Species::Bat | Species::EnderDragon);
            if still
                || m.climbing
                || m.death_time != 0
                || !m.alive()
                || !self.mob_is_simulated(&simulated, m.pos)
                || self.bodies.passes_through(id)
            {
                continue;
            }
            let uuid = Uuid::from_u128(m.uuid);
            let (width, height) = m.size();
            out.push(Body {
                id: Id::Mob(id),
                uuid,
                pos: m.pos,
                half: width / 2.0,
                height,
                team: teams.then(|| uuid.to_string()),
                vehicle: riding
                    .get(&uuid)
                    .copied()
                    .or_else(|| entry.vehicle.map(mount_uuid)),
                carries: m.ridden || mounts.contains(&id) || carrying.contains(&uuid),
                pushable: true,
                // У вредины свой тик идёт без физики (`noPhysics`).
                pushes: m.species != Species::Vex,
                species: Some(m.species),
                spares_players: m.species == Species::Parrot,
            });
        }
    }

    fn crowd_villagers(&self, teams: bool, riding: &FastMap<Uuid, Uuid>, out: &mut Vec<Body>) {
        let villagers = self.sim().villagers.lock().unwrap();
        if villagers.is_empty() {
            return;
        }
        let simulated = self.simulated_set();
        for (&id, v) in villagers.iter() {
            if !v.alive()
                || !self.mob_is_simulated(&simulated, v.pos)
                || self.bodies.passes_through(id)
            {
                continue;
            }
            let (width, height) = v.size();
            let vehicle = v.body.vehicle.map(entity_uuid);
            out.push(Body {
                id: Id::Villager(id),
                uuid: v.uuid,
                pos: v.pos,
                half: width / 2.0,
                height,
                team: teams.then(|| v.uuid.to_string()),
                vehicle: riding.get(&v.uuid).copied().or(vehicle),
                // `LivingEntity.push`: спящего не сдвинуть.
                carries: v.sleeping.is_some(),
                pushable: true,
                pushes: true,
                species: None,
                spares_players: false,
            });
        }
    }

    fn crowd_vehicles(&self, teams: bool, out: &mut Vec<Body>) {
        let mut add = |id: i32, uuid: Uuid, pos: [f64; 3], size: (f64, f64)| {
            out.push(Body {
                id: Id::Vehicle(id),
                uuid,
                pos,
                half: size.0 / 2.0,
                height: size.1,
                team: teams.then(|| uuid.to_string()),
                vehicle: None,
                carries: false,
                pushable: true,
                pushes: false,
                species: None,
                spares_players: false,
            });
        };
        for (id, b) in self.sim().boats.lock().unwrap().iter() {
            add(*id, b.uuid, b.pos, (boats::WIDTH, boats::HEIGHT));
        }
        let cart = (crate::minecart::WIDTH, crate::minecart::HEIGHT);
        for (id, c) in self.sim().minecarts.lock().unwrap().iter() {
            add(*id, c.uuid(), c.cart.pos, cart);
        }
    }

    fn shove(
        &self,
        board: &crate::play::commands::team::Board,
        teams: bool,
        max: i64,
        bodies: &mut [Body],
    ) {
        let mut pairs = touching(bodies);
        if teams {
            pairs.retain(|&(i, j)| {
                let (a, b) = (&bodies[i as usize], &bodies[j as usize]);
                board.can_push(a.team.as_deref(), b.team.as_deref())
            });
        }
        if pairs.is_empty() {
            return;
        }
        let mut near: Vec<Vec<u32>> = vec![Vec::new(); bodies.len()];
        for &(i, j) in &pairs {
            near[i as usize].push(j);
            near[j as usize].push(i);
        }
        if max > 0 {
            self.hurt_crammed(&crammed(bodies, &near, max, rand::random));
        }
        let mut shoves = shoves(bodies, &near);
        if self.wants(Event::EntityCollideWithEntity) {
            // `Entity.push`: сущность — кого толкают, вторая — кто толкает.
            shoves.retain(|&(by, whom)| {
                let token = |b: &Body| match b.id {
                    Id::Player(uuid) => format!("P:{uuid}"),
                    Id::Mob(id) | Id::Villager(id) | Id::Vehicle(id) => self.event_entity(id),
                };
                !self.entity_cancelled(Event::EntityCollideWithEntity, || {
                    format!("{} {}", token(&bodies[whom]), token(&bodies[by]))
                })
            });
        }
        let mut villagers = self.sim().villagers.lock().unwrap();
        let mut mobs = self.sim().mobs.lock().unwrap();
        let mut kick = |b: &Body, [x, z]: [f64; 2], sign: f64| {
            if let Id::Villager(id) = b.id
                && !b.carries
                && let Some(v) = villagers.get_mut(&id)
            {
                v.body.vel[0] += x * sign;
                v.body.vel[2] += z * sign;
            }
            if let Id::Mob(id) = b.id
                && !b.carries
                && let Some(e) = mobs.get_mut(&id)
                // Серный куб раздвигает себя сам (`sulfur::touch_boxes`).
                && e.mob.species != crate::mobs::Species::SulfurCube
            {
                e.mob.needs_sync = true;
                e.mob.vel[0] += x * sign;
                e.mob.vel[2] += z * sign;
            }
        };
        let mut angered: Vec<(i32, u128)> = Vec::new();
        for (by, whom) in shoves {
            let (by, whom) = (&bodies[by], &bodies[whom]);
            if let (Some(golem), Some(foe)) = (by.species, whom.species)
                && golem_takes_on(golem, foe, rand::random())
                && let Id::Mob(id) = by.id
            {
                angered.push((id, whom.uuid.as_u128()));
            }
            if let Some(push) = boats::push_impulse(whom.pos, by.pos) {
                kick(whom, push, -1.0);
                kick(by, push, 1.0);
            }
        }
        for (id, foe) in angered {
            if let Some(e) = mobs.get_mut(&id) {
                e.mob.target = Some(foe);
            }
        }
    }

    fn hurt_crammed(&self, hits: &[Id]) {
        for hit in hits {
            match *hit {
                Id::Player(uuid) => self.cram_player(uuid),
                Id::Mob(id) => {
                    if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
                        let source = crate::mobs::Source::of("minecraft:cramming");
                        let _ = crate::mobs::hurt(&mut e.mob, 6.0, source, 0.0);
                    }
                    self.show_hurt(id);
                }
                Id::Villager(id) => {
                    let blow = villagers::Blow {
                        amount: 6.0,
                        kind: Some("minecraft:cramming"),
                        ..Default::default()
                    };
                    self.strike_villager(id, blow);
                }
                Id::Vehicle(_) => {}
            }
        }
    }

    fn cram_player(&self, uuid: Uuid) {
        let mode = self.live.lock().unwrap().get(&uuid).map(|l| l.game_mode);
        if matches!(mode, Some(0 | 2)) {
            let blame = crate::survival::Blame::NONE;
            self.push_control(
                uuid,
                Control::Hurt(6.0, Cause::Cramming, None, 0.0, 0, blame),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cow(id: i32, x: f64, z: f64) -> Body {
        Body {
            id: Id::Mob(id),
            uuid: Uuid::from_u128(id as u128),
            pos: [x, 64.0, z],
            half: 0.45,
            height: 1.4,
            team: None,
            vehicle: None,
            carries: false,
            pushable: true,
            pushes: true,
            species: None,
            spares_players: false,
        }
    }

    fn near(bodies: &mut [Body]) -> Vec<Vec<u32>> {
        let mut near = vec![Vec::new(); bodies.len()];
        for (i, j) in touching(bodies) {
            near[i as usize].push(j);
            near[j as usize].push(i);
        }
        near
    }

    #[test]
    fn only_overlapping_boxes_touch() {
        let mut high = cow(4, 0.0, 0.0);
        high.pos[1] = 65.4;
        let mut bodies = [cow(1, 0.0, 0.0), cow(2, 0.5, 0.5), cow(3, 0.9, 0.0), high];
        let pairs: Vec<_> = touching(&mut bodies)
            .into_iter()
            .map(|(i, j)| (bodies[i as usize].id, bodies[j as usize].id))
            .collect();
        // Касание гранью (1 и 3, 1 и 4) не считается.
        assert!(pairs.contains(&(Id::Mob(1), Id::Mob(2))));
        assert!(pairs.contains(&(Id::Mob(2), Id::Mob(3))));
        assert_eq!(pairs.len(), 2);
    }

    #[test]
    fn sweep_finds_the_same_pairs_as_brute_force() {
        let mut bodies: Vec<Body> = (0..300)
            .map(|i| {
                let i = f64::from(i);
                cow(i as i32, (i * 7.31) % 19.0, (i * 3.77) % 17.0)
            })
            .collect();
        let found = touching(&mut bodies).len();
        let brute = (0..bodies.len())
            .flat_map(|i| (i + 1..bodies.len()).map(move |j| (i, j)))
            .filter(|&(i, j)| overlap(&bodies[i], &bodies[j]))
            .count();
        assert_eq!(found, brute);
        assert!(found > 0);
    }

    #[test]
    fn both_sides_push_and_riders_do_not() {
        let mut bodies = [cow(1, 0.0, 0.0), cow(2, 0.3, 0.0)];
        let around = near(&mut bodies);
        assert_eq!(shoves(&bodies, &around), [(0, 1), (1, 0)]);
        bodies[1].vehicle = Some(bodies[0].uuid);
        assert!(shoves(&bodies, &around).is_empty());
        bodies[1].vehicle = None;
        bodies[1].pushes = false;
        assert_eq!(shoves(&bodies, &around), [(0, 1)]);
    }

    #[test]
    fn collisions_are_capped() {
        let mut bodies: Vec<Body> = (0..40).map(|i| cow(i, f64::from(i) * 0.01, 0.0)).collect();
        let around = near(&mut bodies);
        let pushed = shoves(&bodies, &around);
        for i in 0..bodies.len() {
            assert!(pushed.iter().filter(|p| p.0 == i).count() <= MAX_COLLISIONS as usize);
        }
    }

    #[test]
    fn cramming_needs_a_full_crowd_and_the_quarter_roll() {
        assert!(!cramming_hurts(23, 23, 24, 0));
        assert!(cramming_hurts(24, 24, 24, 0));
        assert!(!cramming_hurts(24, 24, 24, 1));
        assert!(!cramming_hurts(24, 23, 24, 0));
        assert!(!cramming_hurts(99, 99, 0, 0));
        let mut bodies: Vec<Body> = (0..25).map(|i| cow(i, f64::from(i) * 0.01, 0.0)).collect();
        let around = near(&mut bodies);
        assert_eq!(crammed(&bodies, &around, 24, || 0).len(), 25);
        assert!(crammed(&bodies, &around, 25, || 0).is_empty());
    }
}
