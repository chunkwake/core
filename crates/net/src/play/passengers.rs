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

#[own_unit]
impl PlayPlan {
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
            if self.queue_saved_entity(&rider, &mut known) {
                wait.push((vehicle, uuid));
            }
        }
        let mut waiting = self.sim().pending_riders.lock().unwrap();
        // Ссылку на того же пассажира уже могла поставить сама вагонетка.
        waiting.retain(|w| !wait.contains(w));
        waiting.extend(wait);
    }

    /// Вписывает пассажиров транспорта внутрь него, как хранит ваниль.
    pub(super) fn nest_riders(by_chunk: &mut std::collections::HashMap<(i32, i32), Vec<Compound>>) {
        let links = |c: &Compound| -> Vec<Uuid> {
            let list = c.get("Passengers").and_then(Tag::as_list).unwrap_or(&[]);
            let stubs = list.iter().filter_map(Tag::as_compound);
            stubs
                .filter(|p| !p.contains_key("id"))
                .filter_map(|p| entities::nbt_uuid(p.get("UUID")))
                .collect()
        };
        let wanted: FastSet<Uuid> = by_chunk.values().flatten().flat_map(links).collect();
        if wanted.is_empty() {
            return;
        }
        let mut found: FastMap<Uuid, Compound> = FastMap::default();
        for list in by_chunk.values_mut() {
            for c in list.extract_if(.., |c| {
                entities::nbt_uuid(c.get("UUID")).is_some_and(|u| wanted.contains(&u))
            }) {
                if let Some(uuid) = entities::nbt_uuid(c.get("UUID")) {
                    found.insert(uuid, c);
                }
            }
        }
        for c in by_chunk.values_mut().flatten() {
            // `Entity.saveWithoutId`: X и Z пассажира — от транспорта.
            let at = |tag: &Tag| tag.as_list().map(<[Tag]>::to_vec);
            let base = c.get("Pos").and_then(at);
            let Some(Tag::List(list)) = c.get_mut("Passengers") else {
                continue;
            };
            for seat in list {
                let uuid = seat
                    .as_compound()
                    .and_then(|p| entities::nbt_uuid(p.get("UUID")));
                if let Some(mut rider) = uuid.and_then(|u| found.remove(&u)) {
                    if let (Some(base), Some(Tag::List(own))) = (&base, rider.get_mut("Pos"))
                        && let ([x, _, z], [own_x, _, own_z]) = (&base[..], &mut own[..])
                    {
                        *own_x = x.clone();
                        *own_z = z.clone();
                    }
                    *seat = Tag::Compound(rider);
                }
            }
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
        PlayPlan::nest_riders(&mut chunks);
        assert_eq!(chunks[&(1, 0)].len(), 1, "пассажир не лежит отдельно");
        let inside = riders_of(&chunks[&(0, 0)][0]);
        assert_eq!(inside.len(), 1, "ссылка на игрока остаётся ссылкой");
        assert_eq!(inside[0].get("Age"), Some(&Tag::Int(-5)));
    }
}
