//! Состояние живых существ, которое ваниль держит полями `LivingEntity` и не
//! пишет в NBT: стрелы и жала в теле, `collides` плагинов.

use super::*;

/// `DATA_ARROW_COUNT_ID` и `DATA_STINGER_COUNT_ID`.
const META_ARROWS: u8 = 12;
const META_STINGERS: u8 = 13;
/// Раз в минуту забываются исчезнувшие сущности.
const BODY_SWEEP: u64 = 1200;

/// Застрявшее одного вида: сколько и через сколько тиков выпадет одно.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Stuck {
    count: i32,
    time: i32,
}

#[chunkwake_units::own_unit]
impl Stuck {
    /// `LivingEntity.tick`: `removeArrowTime = 20 * (30 - count)`; `true` — пора убавить.
    fn tick(&mut self) -> bool {
        if self.count <= 0 {
            return false;
        }
        if self.time <= 0 {
            self.time = 20 * (30 - self.count);
        }
        self.time -= 1;
        self.time <= 0
    }
}

#[derive(Default)]
pub(super) struct Bodies {
    /// id → стрелы и жала.
    stuck: Mutex<FastMap<i32, [Stuck; 2]>>,
    /// `LivingEntity.collides == false`.
    ghosts: Mutex<FastSet<i32>>,
    /// Есть ли вообще такие: проверка на каждого моба не берёт замок зря.
    any_ghost: AtomicBool,
}

#[chunkwake_units::own_unit]
impl Bodies {
    pub(super) fn passes_through(&self, id: i32) -> bool {
        self.any_ghost.load(Ordering::Relaxed) && self.ghosts.lock().unwrap().contains(&id)
    }

    /// Есть ли в теле стрелы или жала.
    pub(super) fn stuck_in(&self, id: i32) -> bool {
        self.stuck.lock().unwrap().contains_key(&id)
    }

    pub(super) fn forget(&self, id: i32) {
        self.stuck.lock().unwrap().remove(&id);
        if self.any_ghost.load(Ordering::Relaxed) {
            let mut ghosts = self.ghosts.lock().unwrap();
            ghosts.remove(&id);
            self.any_ghost.store(!ghosts.is_empty(), Ordering::Relaxed);
        }
    }

    fn of(&self, id: i32) -> [Stuck; 2] {
        self.stuck
            .lock()
            .unwrap()
            .get(&id)
            .copied()
            .unwrap_or_default()
    }
}

#[own_unit]
impl PlayPlan {
    /// Стрелы и жала для нового зрителя; `None` — тело чистое.
    pub(super) fn body_spawn(&self, id: i32) -> Option<Vec<u8>> {
        let stuck = self.bodies.of(id);
        (stuck.iter().any(|s| s.count > 0)).then(|| self.body_packet(id, stuck))
    }

    fn body_packet(&self, id: i32, [arrows, stings]: [Stuck; 2]) -> Vec<u8> {
        play::entity_meta(
            self.ids.set_entity_data,
            id,
            &[
                (META_ARROWS, play::Meta::Int(arrows.count)),
                (META_STINGERS, play::Meta::Int(stings.count)),
            ],
        )
    }

    fn set_stuck(&self, id: i32, kind: usize, count: i32) {
        let stuck = {
            let mut all = self.bodies.stuck.lock().unwrap();
            let entry = all.entry(id).or_default();
            entry[kind].count = count.max(0);
            let now = *entry;
            if now.iter().all(|s| s.count == 0) {
                all.remove(&id);
            }
            now
        };
        let packet = self.body_packet(id, stuck);
        // `broadcastAndSend`: игрок видит стрелы и в себе.
        let own = {
            let players = self.hub.players.lock().unwrap();
            players
                .values()
                .find(|p| p.entity_id == id)
                .map(|p| p.entry.uuid)
        };
        if let Some(uuid) = own {
            self.send_to(uuid, packet.clone());
        }
        self.hub.send_about(id, packet);
    }

    /// `setArrowCount`: `ArrowBodyCountChangeEvent` может отменить или поправить.
    pub(super) fn set_arrows_in_body(&self, id: i32, count: i32, reset: bool) {
        let old = self.bodies.of(id)[0].count;
        let reply = self.sync_event(Event::ArrowBodyCountChange, || {
            format!(
                "{} {old} {count} {}",
                self.event_entity(id),
                u8::from(reset)
            )
        });
        let reply = reply.as_deref().map_or("", str::trim);
        if reply != "c" {
            self.set_stuck(id, 0, reply.parse().unwrap_or(count));
        }
    }

    /// Стрела застряла в живом теле (`AbstractArrow.onHitEntity`).
    pub(super) fn arrow_stuck(&self, id: i32) {
        self.set_arrows_in_body(id, self.bodies.of(id)[0].count + 1, false);
    }

    /// `AbstractArrow.getPierceLevel() > 0`: такая не застревает.
    pub(super) fn arrow_pierces(&self, id: i32) -> bool {
        let arrows = self.sim().arrows.lock().unwrap();
        arrows.get(&id).is_some_and(|a| a.pierce > 0)
    }

    /// `Bee.doHurtTarget`: жало остаётся в теле.
    pub(super) fn sting_stuck(&self, id: i32) {
        self.set_stuck(id, 1, self.bodies.of(id)[1].count + 1);
    }

    /// `ServerPlayer.reset`: возрождённый игрок чист.
    pub(super) fn clear_body(&self, id: i32) {
        if self.bodies.of(id)[0].count > 0 {
            self.set_arrows_in_body(id, 0, true);
        }
        if self.bodies.of(id)[1].count > 0 {
            self.set_stuck(id, 1, 0);
        }
    }

    /// Живое существо с этим номером есть в мире `dim`.
    fn has_body(&self, dim: Dimension, id: i32) -> bool {
        let Some(state) = self.dims.get(&dim) else {
            return false;
        };
        let sim = &state.sim;
        sim.mobs.lock().unwrap().contains_key(&id)
            || sim.villagers.lock().unwrap().contains_key(&id)
            || sim.armor_stands.lock().unwrap().contains_key(&id)
            || self
                .hub
                .players
                .lock()
                .unwrap()
                .values()
                .any(|p| p.entity_id == id && p.dimension == dim)
    }

    /// Забыть исчезнувших: номера сущностей не повторяются.
    fn sweep_bodies(&self) {
        let mut ids: Vec<i32> = self.bodies.stuck.lock().unwrap().keys().copied().collect();
        ids.extend(self.bodies.ghosts.lock().unwrap().iter());
        for id in ids {
            if !self.dims.keys().any(|&dim| self.has_body(dim, id)) {
                self.bodies.forget(id);
            }
        }
    }

    pub(super) fn tick_bodies(&self) {
        let dim = self.active_dim();
        if dim == Dimension::Overworld && self.server_tick().is_multiple_of(BODY_SWEEP) {
            self.sweep_bodies();
        }
        let here: Vec<i32> = {
            let ids: Vec<i32> = self.bodies.stuck.lock().unwrap().keys().copied().collect();
            ids.into_iter()
                .filter(|&id| self.has_body(dim, id))
                .collect()
        };
        let mut due = Vec::new();
        let mut all = self.bodies.stuck.lock().unwrap();
        for id in here {
            let Some(stuck) = all.get_mut(&id) else {
                continue;
            };
            for (kind, s) in stuck.iter_mut().enumerate() {
                if s.tick() {
                    due.push((id, kind, s.count - 1));
                }
            }
        }
        drop(all);
        for (id, kind, count) in due {
            if kind == 0 {
                self.set_arrows_in_body(id, count, false);
            } else {
                self.set_stuck(id, kind, count);
            }
        }
    }

    /// `body <id> <поле> [значение]`: `arrows`, `arrowtime`, `stings`,
    /// `stingtime`, `collides`; `arrows! n` — без события.
    pub(super) fn body_request(&self, line: &str) -> String {
        let mut f = line.split(' ');
        let (Some(id), Some(field)) = (f.next().and_then(|v| v.parse().ok()), f.next()) else {
            return String::new();
        };
        let set = f.next().and_then(|v| v.parse::<i32>().ok());
        let kind = usize::from(field.starts_with("sting"));
        match (field, set) {
            ("arrows", Some(n)) => self.set_arrows_in_body(id, n, false),
            ("arrows!" | "stings", Some(n)) => self.set_stuck(id, kind, n),
            ("arrowtime" | "stingtime", Some(n)) => {
                if let Some(s) = self.bodies.stuck.lock().unwrap().get_mut(&id) {
                    s[kind].time = n;
                }
            }
            ("collides", Some(on)) => {
                let mut ghosts = self.bodies.ghosts.lock().unwrap();
                if on == 0 {
                    ghosts.insert(id);
                } else {
                    ghosts.remove(&id);
                }
                self.bodies
                    .any_ghost
                    .store(!ghosts.is_empty(), Ordering::Relaxed);
            }
            _ => {}
        }
        let now = self.bodies.of(id)[kind];
        match field {
            "arrows" | "arrows!" | "stings" => now.count.to_string(),
            "arrowtime" | "stingtime" => now.time.to_string(),
            "collides" => u8::from(!self.bodies.passes_through(id)).to_string(),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_fall_out_faster_when_there_are_many() {
        let mut one = Stuck { count: 1, time: 0 };
        let mut ticks = 1;
        while !one.tick() {
            ticks += 1;
        }
        assert_eq!(ticks, 20 * 29);
        // Больше тридцати — по одной за тик.
        assert!(Stuck { count: 31, time: 0 }.tick());
        assert!(!Stuck::default().tick());
    }

    #[test]
    fn collides_flag_is_per_entity() {
        let bodies = Bodies::default();
        assert!(!bodies.passes_through(5));
        bodies.ghosts.lock().unwrap().insert(5);
        bodies.any_ghost.store(true, Ordering::Relaxed);
        assert!(bodies.passes_through(5));
        assert!(!bodies.passes_through(6));
        bodies.forget(5);
        assert!(!bodies.passes_through(5));
        assert!(!bodies.any_ghost.load(Ordering::Relaxed));
    }
}
