//! Живые пассажиры лодок и вагонеток: мобы и жители одним видом.
//!
//! Мобы и жители лежат в разных таблицах, а транспорту всё равно, кого везти:
//! он сажает, двигает и высаживает через [`Passenger`].

use super::*;
use mobs::MobEntry;
use villagers::Villager;

pub(super) trait Passenger {
    fn uuid(&self) -> Uuid;
    fn pos(&self) -> [f64; 3];
    fn yaw(&self) -> f32;
    fn size(&self) -> (f64, f64);
    fn alive(&self) -> bool;
    fn kind(&self) -> &'static str;
    fn vehicle(&self) -> Option<i32>;
    fn set_vehicle(&mut self, vehicle: Option<i32>);
    /// Ставит на место; `true` — клиентам пора сказать.
    fn ride_to(&mut self, pos: [f64; 3], yaw: f32) -> bool;
    fn shove(&mut self, push: [f64; 2]);
    /// Сидит в полной лодке боком (`instanceof Animal`).
    fn sideways(&self) -> bool {
        false
    }
    /// Садится в лодку сам (нет в `#cannot_be_pushed_onto_boats`).
    fn boards(&self) -> bool {
        true
    }
    /// На сколько сидит ниже точки посадки (`getVehicleAttachmentPoint`).
    fn low(&self) -> f64 {
        0.0
    }
}

impl Passenger for MobEntry {
    fn uuid(&self) -> Uuid {
        Uuid::from_u128(self.mob.uuid)
    }
    fn pos(&self) -> [f64; 3] {
        self.mob.pos
    }
    fn yaw(&self) -> f32 {
        self.mob.yaw
    }
    fn size(&self) -> (f64, f64) {
        self.mob.size()
    }
    fn alive(&self) -> bool {
        self.mob.alive()
    }
    fn kind(&self) -> &'static str {
        self.mob.species.name()
    }
    fn vehicle(&self) -> Option<i32> {
        self.vehicle
    }
    fn set_vehicle(&mut self, vehicle: Option<i32>) {
        MobEntry::set_vehicle(self, vehicle);
    }
    fn ride_to(&mut self, pos: [f64; 3], yaw: f32) -> bool {
        MobEntry::ride_to(self, pos, yaw)
    }
    fn shove(&mut self, [x, z]: [f64; 2]) {
        self.mob.needs_sync = true;
        self.mob.vel[0] += x;
        self.mob.vel[2] += z;
    }
    fn sideways(&self) -> bool {
        self.mob.species.is_animal()
    }
    fn boards(&self) -> bool {
        boats::boardable(&self.mob)
    }
    fn low(&self) -> f64 {
        crate::mobs::riding::sink(&self.mob, None)
    }
}

impl Passenger for Villager {
    fn uuid(&self) -> Uuid {
        self.uuid
    }
    fn pos(&self) -> [f64; 3] {
        self.pos
    }
    fn yaw(&self) -> f32 {
        self.yaw
    }
    fn size(&self) -> (f64, f64) {
        Villager::size(self)
    }
    fn alive(&self) -> bool {
        Villager::alive(self)
    }
    fn kind(&self) -> &'static str {
        self.trader.entity_name()
    }
    fn vehicle(&self) -> Option<i32> {
        self.body.vehicle
    }
    fn set_vehicle(&mut self, vehicle: Option<i32>) {
        self.body.vehicle = vehicle;
    }
    fn ride_to(&mut self, pos: [f64; 3], yaw: f32) -> bool {
        self.body.vel = [0.0; 3];
        self.body.fall = 0.0;
        self.body.on_ground = false;
        let at = play::quantize(pos);
        let changed = at != self.sent_pos || (yaw - self.yaw).abs() > 0.5;
        (self.pos, self.yaw, self.sent_pos) = (pos, yaw, at);
        changed
    }
    fn shove(&mut self, [x, z]: [f64; 2]) {
        self.body.vel[0] += x;
        self.body.vel[2] += z;
    }
}

/// Все живые измерения, пока держат оба замка.
pub(super) struct Living<'a> {
    pub mobs: &'a mut FastMap<i32, MobEntry>,
    pub villagers: &'a mut FastMap<i32, Villager>,
}

impl Living<'_> {
    pub(super) fn get_mut(&mut self, id: i32) -> Option<&mut dyn Passenger> {
        if let Some(e) = self.mobs.get_mut(&id) {
            return Some(e);
        }
        self.villagers.get_mut(&id).map(|v| v as _)
    }

    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = (i32, &mut dyn Passenger)> {
        let mobs = self.mobs.iter_mut().map(|(&id, e)| (id, e as _));
        mobs.chain(self.villagers.iter_mut().map(|(&id, v)| (id, v as _)))
    }
}

/// `Passengers` записи: полные теги с `id`; остальные — ссылки по `UUID`.
fn riders_of(c: &Compound) -> Vec<Compound> {
    let list = c.get("Passengers").and_then(Tag::as_list).unwrap_or(&[]);
    let full = list.iter().filter_map(Tag::as_compound);
    full.filter(|p| p.contains_key("id")).cloned().collect()
}

/// Ссылки на пассажиров: сами они лежат в записи отдельно.
pub(super) fn rider_links(riders: impl IntoIterator<Item = Uuid>) -> Option<Tag> {
    let one = |uuid| Tag::Compound(Compound::from([("UUID".into(), boats::uuid_tag(uuid))]));
    let list: Vec<Tag> = riders.into_iter().map(one).collect();
    (!list.is_empty()).then_some(Tag::List(list))
}

/// Копия записи, где у каждого пассажира есть UUID и место; `None` — пассажиров
/// нет. В `/summon` их не пишут, а без места моб не разбирается.
pub(super) fn with_rider_uuids(c: &Compound) -> Option<Compound> {
    c.get("Passengers").and_then(Tag::as_list)?;
    let mut c = c.clone();
    let pos = c.get("Pos").cloned();
    if let Some(Tag::List(list)) = c.get_mut("Passengers") {
        for item in list {
            if let Tag::Compound(rider) = item
                && rider.contains_key("id")
            {
                if let Some(pos) = &pos {
                    rider.entry("Pos".into()).or_insert_with(|| pos.clone());
                }
                rider
                    .entry("UUID".into())
                    .or_insert_with(|| boats::uuid_tag(Uuid::from_u128(rand::random())));
            }
        }
    }
    Some(c)
}

/// Кто на ком сидит: транспорт → седоки.
type Seats = FastMap<Uuid, Vec<Uuid>>;

fn seat_uuid(tag: &Tag) -> Option<Uuid> {
    entities::nbt_uuid(tag.as_compound()?.get("UUID"))
}

/// Вписывает в `c` его седоков из `found`, и так на каждом этаже.
fn nest(c: &mut Compound, found: &mut FastMap<Uuid, Compound>, seats: &Seats) {
    // `Entity.saveWithoutId`: X и Z пассажира — от транспорта.
    let base = c.get("Pos").and_then(Tag::as_list).map(<[Tag]>::to_vec);
    let settle = |mut rider: Compound, found: &mut FastMap<Uuid, Compound>| {
        if let (Some(base), Some(Tag::List(own))) = (&base, rider.get_mut("Pos"))
            && let ([x, _, z], [own_x, _, own_z]) = (&base[..], &mut own[..])
        {
            *own_x = x.clone();
            *own_z = z.clone();
        }
        nest(&mut rider, found, seats);
        Tag::Compound(rider)
    };
    if let Some(Tag::List(list)) = c.get_mut("Passengers") {
        for seat in list {
            let whole = seat.as_compound().is_some_and(|p| p.contains_key("id"));
            if whole {
                if let Tag::Compound(rider) = seat {
                    nest(rider, found, seats);
                }
            } else if let Some(rider) = seat_uuid(seat).and_then(|u| found.remove(&u)) {
                *seat = settle(rider, found);
            }
        }
    }
    let own = entities::nbt_uuid(c.get("UUID")).and_then(|u| seats.get(&u));
    for rider in own.into_iter().flatten() {
        let Some(rider) = found.remove(rider) else {
            continue;
        };
        let rider = settle(rider, found);
        let list = c
            .entry("Passengers".into())
            .or_insert_with(|| Tag::List(Vec::new()));
        if let Tag::List(list) = list {
            list.push(rider);
        }
    }
}

#[own_unit]
impl PlayPlan {
    /// Поднимает пассажиров записи `c` транспорта `vehicle` и записывает их в
    /// очередь посадки. `seated` уже сидят: очередь только их собственным.
    pub(super) fn board_saved(
        &self,
        vehicle: Uuid,
        c: &Compound,
        known: &mut std::collections::HashSet<u128>,
        seated: &[u128],
    ) {
        for mut rider in riders_of(c) {
            let own = entities::nbt_uuid(rider.get("UUID"));
            if let Some(own) = own.filter(|u| seated.contains(&u.as_u128())) {
                let rider = with_rider_uuids(&rider).unwrap_or(rider);
                self.board_saved(own, &rider, known, &[]);
                continue;
            }
            if let Some(pos) = c.get("Pos") {
                rider.insert("Pos".into(), pos.clone());
            }
            if let Some(key) = self.queue_saved(&rider, known) {
                let mut waiting = self.sim().pending_rides.lock().unwrap();
                waiting.push((vehicle, key));
            }
        }
    }

    /// `Passengers` из `/summon`: лодка и вагонетка сажают своих сами.
    pub(super) fn board_summoned(&self, id: i32, c: &Compound) {
        let Some(mut c) = with_rider_uuids(c) else {
            return;
        };
        if self.sim().minecarts.lock().unwrap().contains_key(&id) {
            return;
        }
        if self.sim().boats.lock().unwrap().contains_key(&id) {
            return;
        }
        if let Some(at) = self.command_target(entity_uuid(id)) {
            c.insert("Pos".into(), Tag::List(at.pos.map(Tag::Double).to_vec()));
        }
        let mut known = self.known_uuids();
        self.board_saved(entity_uuid(id), &c, &mut known, &[]);
        self.mark_work();
    }

    /// Пассажиры лодки или вагонетки `vehicle` из её NBT (`Entity.load` через
    /// `EntityType.loadEntityRecursive`): каждый появляется в мире и ждёт
    /// посадки в [`Self::seat_waiting`].
    pub(super) fn load_riders(&self, vehicle: i32, pos: [f64; 3], c: &Compound) {
        let riders = riders_of(c);
        if riders.is_empty() {
            return;
        }
        let mut wait = Vec::new();
        for mut rider in riders {
            let uuid = entities::nbt_uuid(rider.get("UUID"))
                .unwrap_or_else(|| Uuid::from_u128(rand::random()));
            rider.insert("UUID".into(), boats::uuid_tag(uuid));
            rider.insert("Pos".into(), Tag::List(pos.map(Tag::Double).to_vec()));
            let mut known = self.known_uuids();
            let kind = rider.get("id").and_then(Tag::as_str).unwrap_or("");
            let living = crate::mobs::Species::from_name(kind).is_some()
                || matches!(kind, "minecraft:villager" | "minecraft:wandering_trader");
            let Some(key) = self.queue_saved(&rider, &mut known) else {
                continue;
            };
            if living {
                wait.push((vehicle, uuid));
            } else {
                let mut waiting = self.sim().pending_rides.lock().unwrap();
                waiting.push((entity_uuid(vehicle), key));
            }
        }
        let mut waiting = self.sim().pending_riders.lock().unwrap();
        // Ссылку на того же пассажира уже могла поставить сама вагонетка.
        waiting.retain(|w| !wait.contains(w));
        waiting.extend(wait);
    }

    /// Вписывает пассажиров транспорта внутрь него, как хранит ваниль:
    /// ссылки по UUID в самих записях и пары (транспорт, седок) из `rides`.
    pub(super) fn nest_riders(
        by_chunk: &mut std::collections::HashMap<(i32, i32), Vec<Compound>>,
        rides: &[(Uuid, Uuid)],
    ) {
        fn links(c: &Compound, out: &mut FastSet<Uuid>) {
            let list = c.get("Passengers").and_then(Tag::as_list).unwrap_or(&[]);
            for tag in list {
                match tag.as_compound() {
                    Some(p) if p.contains_key("id") => links(p, out),
                    _ => out.extend(seat_uuid(tag)),
                }
            }
        }
        let mut wanted: FastSet<Uuid> = rides.iter().map(|r| r.1).collect();
        for c in by_chunk.values().flatten() {
            links(c, &mut wanted);
        }
        if wanted.is_empty() {
            return;
        }
        let mut seats = Seats::default();
        for &(vehicle, rider) in rides {
            seats.entry(vehicle).or_default().push(rider);
        }
        let mut found: FastMap<Uuid, Compound> = FastMap::default();
        let mut homes: FastMap<Uuid, (i32, i32)> = FastMap::default();
        for (pos, list) in by_chunk.iter_mut() {
            for c in list.extract_if(.., |c| {
                entities::nbt_uuid(c.get("UUID")).is_some_and(|u| wanted.contains(&u))
            }) {
                if let Some(uuid) = entities::nbt_uuid(c.get("UUID")) {
                    homes.insert(uuid, *pos);
                    found.insert(uuid, c);
                }
            }
        }
        for c in by_chunk.values_mut().flatten() {
            nest(c, &mut found, &seats);
        }
        // Транспорт в файл не попал: седок пишется сам по себе.
        for (uuid, c) in found {
            by_chunk.entry(homes[&uuid]).or_default().push(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entity(uuid: u128, more: &[(&str, Tag)]) -> Compound {
        let mut c = Compound::new();
        c.insert("id".into(), Tag::String("minecraft:villager".into()));
        c.insert("UUID".into(), boats::uuid_tag(Uuid::from_u128(uuid)));
        for (k, v) in more {
            c.insert((*k).into(), v.clone());
        }
        c
    }

    #[test]
    fn riders_are_saved_inside_their_vehicle() {
        let link = rider_links([Uuid::from_u128(2), Uuid::from_u128(9)]).unwrap();
        let boat = entity(1, &[("Passengers", link)]);
        let rider = entity(2, &[("Age", Tag::Int(-5))]);
        let mut chunks = std::collections::HashMap::from([
            ((0, 0), vec![boat]),
            ((1, 0), vec![rider, entity(3, &[])]),
        ]);
        PlayPlan::nest_riders(&mut chunks, &[]);
        assert_eq!(chunks[&(1, 0)].len(), 1, "пассажир не лежит отдельно");
        let inside = riders_of(&chunks[&(0, 0)][0]);
        assert_eq!(inside.len(), 1, "ссылка на игрока остаётся ссылкой");
        assert_eq!(inside[0].get("Age"), Some(&Tag::Int(-5)));
    }
}
