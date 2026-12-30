//! Поводки (`Leashable`, `LeadItem`, `LeashFenceKnotEntity`).
//!
//! Привязь живёт в [`crate::leash::Leash`] у моба или лодки: к игроку
//! (`LeadItem` по сущности), к узлу на заборе (`use_item_on` по забору или
//! по узлу). Каждый тик держатель ищется по UUID/блоку; дальше 12 блоков
//! поводок рвётся и падает предметом, а натянутый дальше 6 тянет пружиной
//! ([`leash::spring`]). У счастливого гаста пределы 16 и 10.

use super::*;
use crate::leash::{self, Leash, LeashHolder};

/// Узел на заборе (`LeashFenceKnotEntity`): виден клиентам как
/// `minecraft:leash_knot` в точке `y + 0.375`.
#[derive(Clone, Copy, Debug)]
pub struct Knot {
    pub pos: [f64; 3],
    pub block: [i32; 3],
    pub uuid: Uuid,
    /// Кто-то был привязан: узел исчезает вслед за последним
    /// (`notifyLeasheeRemoved`), а поставленный `/summon` стоит и пустым.
    held: bool,
    since_check: i32,
}

#[own_unit]
impl PlayPlan {
    fn knot_type(&self) -> Option<i32> {
        self.survival
            .entity_types
            .get("minecraft:leash_knot")
            .copied()
    }

    /// Найти узел в блоке или создать его (`getOrCreateKnot`).
    /// `true` — узел только что появился (нужно разослать спавн).
    pub(super) fn ensure_knot(&self, block: [i32; 3]) -> (i32, bool) {
        {
            let knots = self.sim().knots.lock().unwrap();
            if let Some((&id, _)) = knots.iter().find(|(_, k)| k.block == block) {
                return (id, false);
            }
        }
        (self.add_knot(block, None), true)
    }

    /// Новый узел в блоке, есть там другой или нет (`/summon`).
    pub(super) fn add_knot(&self, block: [i32; 3], uuid: Option<Uuid>) -> i32 {
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let pos = knot_pos(block);
        let knot = Knot {
            pos,
            block,
            uuid: uuid.unwrap_or_else(|| Uuid::from_u128(rand::random())),
            held: false,
            since_check: 0,
        };
        self.sim().knots.lock().unwrap().insert(id, knot);
        self.note_native(id, knot.uuid);
        self.mark_work();
        if let Some(ty) = self.knot_type()
            && let Some(packets) = self.knot_spawn(id)
        {
            let range = self.tracking_range(ty);
            self.hub.spawn_tracked(Tracked { id, pos, range }, packets);
        }
        id
    }

    /// Блок узла по ID сущности.
    pub(super) fn knot_block(&self, id: i32) -> Option<[i32; 3]> {
        self.sim().knots.lock().unwrap().get(&id).map(|k| k.block)
    }

    pub(super) fn track_knots(&self, out: &mut Vec<Tracked>) {
        let Some(ty) = self.knot_type() else {
            return;
        };
        let range = self.tracking_range(ty);
        for (&id, k) in self.sim().knots.lock().unwrap().iter() {
            out.push(Tracked {
                id,
                pos: k.pos,
                range,
            });
        }
    }

    /// Пакеты спавна узла для нового зрителя.
    pub(super) fn knot_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let ty = self.knot_type()?;
        let knots = self.sim().knots.lock().unwrap();
        let k = knots.get(&id)?;
        Some(vec![play::add_entity_moving(
            self.ids.add_entity,
            id,
            k.uuid,
            ty,
            // `getAddEntityPacket(…, getPos())`: клиенту уходит угол блока.
            k.block.map(f64::from),
            [0.0; 3],
            0.0,
            0.0,
            0,
        )])
    }

    /// ID узла по блоку (для `set_entity_link`).
    pub(super) fn knot_id_at(&self, block: [i32; 3]) -> Option<i32> {
        self.sim()
            .knots
            .lock()
            .unwrap()
            .iter()
            .find(|(_, k)| k.block == block)
            .map(|(&id, _)| id)
    }

    fn remove_knot(&self, id: i32) {
        if self.sim().knots.lock().unwrap().remove(&id).is_some() {
            self.hub.remove_tracked(&[id]);
        }
    }

    /// `BlockAttachedEntity.kill` узла: поводки падают, звучит `LEAD_UNTIED`.
    pub(super) fn break_knot(&self, id: i32) {
        let Some(knot) = self.sim().knots.lock().unwrap().get(&id).copied() else {
            return;
        };
        let silent = self.shared_of(id).silent;
        self.free_knot(id);
        self.remove_knot(id);
        self.emit_vibration(knot.pos, "minecraft:entity_die");
        if !silent {
            self.play_sound(
                None,
                "minecraft:item.lead.untied",
                crate::sounds::NEUTRAL,
                knot.pos,
                1.0,
                1.0,
            );
        }
    }

    /// `Leashable.tickLeash` с убитым держателем: привязи падают предметом.
    pub(super) fn free_knot(&self, id: i32) {
        let Some(block) = self.knot_block(id) else {
            return;
        };
        for leashed in self.leashed_to_knot(block) {
            let mob = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                mobs.get_mut(&leashed).map(|e| {
                    e.mob.leash = None;
                    e.mob.pos
                })
            };
            let pos = mob.or_else(|| {
                let mut boats = self.sim().boats.lock().unwrap();
                boats.get_mut(&leashed).map(|b| {
                    b.leash = None;
                    b.pos
                })
            });
            self.hub.send_about(
                leashed,
                play::set_entity_link(self.ids.set_entity_link, leashed, 0),
            );
            if let Some(pos) = pos
                && self.unleash_drops(leashed, "HOLDER_GONE")
            {
                self.drop_lead(pos);
            }
        }
    }

    /// `/tp` узла: `setPos` ставит его в середину блока, привязи уходят с ним.
    pub(super) fn place_knot(&self, id: i32, pos: [f64; 3]) -> bool {
        let to = pos.map(|v| v.floor() as i32);
        let from = {
            let mut knots = self.sim().knots.lock().unwrap();
            let Some(knot) = knots.get_mut(&id) else {
                return false;
            };
            let from = knot.block;
            (knot.block, knot.pos) = (to, knot_pos(to));
            from
        };
        let moved = |leash: &mut Option<Leash>| {
            if let Some(l) = leash
                && l.holder == LeashHolder::Knot(from)
            {
                l.holder = LeashHolder::Knot(to);
            }
        };
        for e in self.sim().mobs.lock().unwrap().values_mut() {
            moved(&mut e.mob.leash);
        }
        for b in self.sim().boats.lock().unwrap().values_mut() {
            moved(&mut b.leash);
        }
        self.hub.send_about(
            id,
            play::entity_position_sync(
                self.ids.entity_position_sync,
                id,
                knot_pos(to),
                0.0,
                0.0,
                false,
            ),
        );
        true
    }

    /// Номер и место каждого узла.
    pub(super) fn plugin_knots(&self) -> Vec<(i32, [f64; 3])> {
        let knots = self.sim().knots.lock().unwrap();
        knots.iter().map(|(&id, k)| (id, k.pos)).collect()
    }

    /// Раз в 100 тиков узел проверяет забор (`survives`).
    fn check_knots(&self) {
        let simulated = self.simulated_set();
        let mut check = Vec::new();
        for (&id, k) in self.sim().knots.lock().unwrap().iter_mut() {
            let chunk = (k.block[0] >> 4, k.block[2] >> 4);
            if !simulated.is_empty() && !simulated.contains(&chunk) {
                continue;
            }
            k.since_check += 1;
            if k.since_check > 100 {
                k.since_check = 0;
                check.push((id, k.block));
            }
        }
        for (id, block) in check {
            let Some(state) = self.block(block) else {
                continue;
            };
            let fences = self.survival.block_tags.get("minecraft:fences");
            if !fences.is_some_and(|t| t.contains(self.state_name(state))) {
                self.break_knot(id);
            }
        }
    }

    /// ID держателя для `set_entity_link`: игрок, моб, лодка или узел.
    pub(super) fn leash_holder_id(&self, holder: LeashHolder) -> Option<i32> {
        match holder {
            LeashHolder::Entity(uuid) => {
                if let Some(p) = self.hub.players.lock().unwrap().get(&uuid) {
                    return Some(p.entity_id);
                }
                if let Some(id) = self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|(_, e)| Uuid::from_u128(e.mob.uuid) == uuid)
                    .map(|(&id, _)| id)
                {
                    return Some(id);
                }
                self.sim()
                    .boats
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|(_, b)| b.uuid == uuid)
                    .map(|(&id, _)| id)
            }
            LeashHolder::Knot(block) => self.knot_id_at(block),
        }
    }

    /// `ServerEntity.sendPairingData`: поводок вместе со спавном сущности.
    pub(super) fn entity_leash_link(&self, id: i32) -> Option<Vec<u8>> {
        // Замок мобов отпущен до лодок: `mob_vehicle_passengers` берёт их
        // в обратном порядке, и два зрителя останавливали мир.
        let mob = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&id).and_then(|e| e.mob.leash)
        };
        let leash = mob.or_else(|| {
            let boats = self.sim().boats.lock().unwrap();
            boats.get(&id).and_then(|b| b.leash)
        })?;
        let holder = self.leash_holder_id(leash.holder)?;
        Some(play::set_entity_link(self.ids.set_entity_link, id, holder))
    }

    /// `LeadItem` по сущности: `Some(true)` — привязали (тратится предмет),
    /// `Some(false)` — отвязали/узел, `None` — не поводок.
    pub(super) fn leash_entity(
        &self,
        player: Uuid,
        player_id: i32,
        target: i32,
        creative: bool,
        lead: bool,
    ) -> Option<bool> {
        // Узел на заборе: привязать мобов игрока или снять с узла.
        if let Some(block) = self.knot_block(target) {
            let mut moved = Vec::new();
            {
                let mut mobs = self.sim().mobs.lock().unwrap();
                let ids: Vec<i32> = mobs.keys().copied().collect();
                for id in ids {
                    if let Some(e) = mobs.get_mut(&id)
                        && e.mob
                            .leash
                            .is_some_and(|l| l.holder == LeashHolder::Entity(player))
                    {
                        e.mob.leash = Some(Leash::to(LeashHolder::Knot(block)));
                        moved.push(id);
                    }
                }
            }
            {
                let mut boats = self.sim().boats.lock().unwrap();
                let ids: Vec<i32> = boats.keys().copied().collect();
                for id in ids {
                    if let Some(b) = boats.get_mut(&id)
                        && b.leash
                            .is_some_and(|l| l.holder == LeashHolder::Entity(player))
                    {
                        b.leash = Some(Leash::to(LeashHolder::Knot(block)));
                        moved.push(id);
                    }
                }
            }
            if moved.is_empty() && !self.sneaking(player) {
                // Пустая рука по узлу снимает мобов на игрока.
                for id in self.leashed_to_knot(block) {
                    let _ = self.leash_entity_force(id, player, player_id);
                }
                return Some(false);
            }
            let knot = self.ensure_knot(block).0;
            for id in moved {
                self.hub.send_about(
                    id,
                    play::set_entity_link(self.ids.set_entity_link, id, knot),
                );
            }
            self.play_sound(
                None,
                "minecraft:item.lead.tied",
                crate::sounds::NEUTRAL,
                knot_pos(block),
                1.0,
                1.0,
            );
            return Some(false);
        }
        if self.sim().mobs.lock().unwrap().contains_key(&target) {
            return self.leash_mob(target, player, player_id, creative, lead);
        }
        if self.sim().boats.lock().unwrap().contains_key(&target) {
            return self.leash_boat(target, player, player_id, creative, lead);
        }
        None
    }

    /// `Entity.interact` для моба (`canBeLeashed`: не монстр, панда и
    /// черепаха — отказ).
    fn leash_mob(
        &self,
        target: i32,
        player: Uuid,
        player_id: i32,
        creative: bool,
        lead: bool,
    ) -> Option<bool> {
        let (pos, current, source) = {
            let mobs = self.sim().mobs.lock().unwrap();
            let e = mobs.get(&target)?;
            let mob = &e.mob;
            // Свой поводок снимает любой клик, что бы ни было в руке.
            let mine = |l: Leash| l.holder == LeashHolder::Entity(player);
            let held = mob.leash.is_some_and(mine);
            if !mob.alive() || !held && !(lead && mob.can_be_leashed()) {
                return None;
            }
            // `CamelHusk.isMobControlled` проверяет только первого пассажира.
            if !held
                && (mob.species.is_nautilus()
                    && (mob.target.is_some() || mob.nautilus_angry_at.is_some())
                    || ((mob.species == crate::mobs::Species::ZombieNautilus
                        || (mob.species == crate::mobs::Species::ZombieHorse && !mob.tamed)
                        || (mob.species == crate::mobs::Species::CamelHusk && e.rider.is_none()))
                        && mobs
                            .values()
                            .any(|r| r.vehicle == Some(target) && r.mob.alive())))
            {
                return None;
            }
            (mob.pos, mob.leash, mobs::sound_source(mob.species))
        };
        if let Some(l) = current {
            if l.holder == LeashHolder::Entity(player) {
                let drop = self.unleash_allowed(player, target)?;
                if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&target) {
                    e.mob.leash = None;
                }
                if drop && !creative {
                    self.drop_lead(pos);
                }
                self.play_sound(None, "minecraft:item.lead.untied", source, pos, 1.0, 1.0);
                self.hub.send_about(
                    target,
                    play::set_entity_link(self.ids.set_entity_link, target, 0),
                );
                return Some(false);
            }
            if self.is_player(l.holder) {
                return None;
            }
        }
        if !self.leash_allowed(player, target) {
            return None;
        }
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&target) {
            e.mob.leash = Some(Leash::to(LeashHolder::Entity(player)));
        }
        if current.is_some() && !creative {
            self.drop_lead(pos);
        }
        self.play_sound(None, "minecraft:item.lead.tied", source, pos, 1.0, 1.0);
        self.hub.send_about(
            target,
            play::set_entity_link(self.ids.set_entity_link, target, player_id),
        );
        Some(true)
    }

    fn leash_boat(
        &self,
        target: i32,
        player: Uuid,
        player_id: i32,
        creative: bool,
        lead: bool,
    ) -> Option<bool> {
        let (pos, current) = {
            let boats = self.sim().boats.lock().unwrap();
            let b = boats.get(&target)?;
            (b.pos, b.leash)
        };
        if let Some(l) = current {
            if l.holder == LeashHolder::Entity(player) {
                if let Some(b) = self.sim().boats.lock().unwrap().get_mut(&target) {
                    b.leash = None;
                }
                if !creative {
                    self.drop_lead(pos);
                }
                self.play_sound(
                    None,
                    "minecraft:item.lead.untied",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                self.hub.send_about(
                    target,
                    play::set_entity_link(self.ids.set_entity_link, target, 0),
                );
                return Some(false);
            }
            if self.is_player(l.holder) {
                return None;
            }
        }
        if !lead {
            return None;
        }
        if let Some(b) = self.sim().boats.lock().unwrap().get_mut(&target) {
            b.leash = Some(Leash::to(LeashHolder::Entity(player)));
        }
        if current.is_some() && !creative {
            self.drop_lead(pos);
        }
        self.play_sound(
            None,
            "minecraft:item.lead.tied",
            crate::sounds::NEUTRAL,
            pos,
            1.0,
            1.0,
        );
        self.hub.send_about(
            target,
            play::set_entity_link(self.ids.set_entity_link, target, player_id),
        );
        Some(true)
    }

    fn is_player(&self, holder: LeashHolder) -> bool {
        matches!(holder, LeashHolder::Entity(u) if self.hub.players.lock().unwrap().contains_key(&u))
    }

    pub(super) fn sneaking(&self, player: Uuid) -> bool {
        self.live
            .lock()
            .unwrap()
            .get(&player)
            .is_some_and(|l| l.sneaking)
    }

    pub(super) fn drop_lead(&self, pos: [f64; 3]) {
        if !self.rule_flag("entity_drops") {
            return;
        }
        if let Some(item) = self.item_id("minecraft:lead") {
            self.drop_item(
                pos,
                items::pop_velocity(rand::random(), rand::random()),
                Stack::new(item, 1),
                items::BLOCK_DELAY,
            );
        }
    }

    /// Предел и свободная длина поводка сущности.
    pub(super) fn leash_reach(&self, id: i32) -> (f64, f64) {
        let mobs = self.sim().mobs.lock().unwrap();
        mobs.get(&id)
            .map_or((leash::TOO_FAR, leash::ELASTIC), |e| e.mob.leash_reach())
    }

    /// `Leashable.leashableInArea`: кто привязан к `holder` в кубе 32 блока
    /// вокруг `center`, и как далеко он от него.
    pub(super) fn leashed_near(&self, holder: LeashHolder, center: [f64; 3]) -> Vec<(i32, f64)> {
        let mut out = Vec::new();
        let mut check = |id: i32, at: [f64; 3], width: f64, height: f64| {
            let c = leash::center(at, height);
            let near = |i: usize, size: f64| (c[i] - center[i]).abs() < 16.0 + size / 2.0;
            if near(0, width) && near(1, height) && near(2, width) {
                out.push((id, dist(c, center)));
            }
        };
        for (&id, e) in self.sim().mobs.lock().unwrap().iter() {
            if e.mob.leash.is_some_and(|l| l.holder == holder) {
                let (w, h) = e.mob.size();
                check(id, e.mob.pos, w, h);
            }
        }
        for (&id, b) in self.sim().boats.lock().unwrap().iter() {
            if b.leash.is_some_and(|l| l.holder == holder) {
                check(id, b.pos, boats::WIDTH, boats::HEIGHT);
            }
        }
        out
    }

    /// Перевесить (`Some`) или снять (`None`) поводок; место сущности.
    pub(super) fn set_leash(&self, id: i32, holder: Option<LeashHolder>) -> Option<[f64; 3]> {
        let leash = holder.map(Leash::to);
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.mob.leash = leash;
            return Some(e.mob.pos);
        }
        let mut boats = self.sim().boats.lock().unwrap();
        let b = boats.get_mut(&id)?;
        b.leash = leash;
        Some(b.pos)
    }

    /// Сущности, привязанные к узлу.
    fn leashed_to_knot(&self, block: [i32; 3]) -> Vec<i32> {
        let mut out = Vec::new();
        out.extend(
            self.sim()
                .mobs
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, e)| {
                    e.mob
                        .leash
                        .is_some_and(|l| l.holder == LeashHolder::Knot(block))
                })
                .map(|(&id, _)| id),
        );
        out.extend(
            self.sim()
                .boats
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, b)| {
                    b.leash
                        .is_some_and(|l| l.holder == LeashHolder::Knot(block))
                })
                .map(|(&id, _)| id),
        );
        out
    }

    fn leash_entity_force(&self, target: i32, player: Uuid, player_id: i32) -> Option<bool> {
        if self.sim().mobs.lock().unwrap().contains_key(&target) {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let e = mobs.get_mut(&target)?;
            e.mob.leash = Some(Leash::to(LeashHolder::Entity(player)));
            drop(mobs);
        } else {
            let mut boats = self.sim().boats.lock().unwrap();
            let b = boats.get_mut(&target)?;
            b.leash = Some(Leash::to(LeashHolder::Entity(player)));
            drop(boats);
        }
        self.hub.send_about(
            target,
            play::set_entity_link(self.ids.set_entity_link, target, player_id),
        );
        Some(false)
    }

    /// `LeadItem.useOn` по забору: привязать мобов игрока к узлу в этом блоке.
    pub(super) fn leash_to_fence(&self, player: Uuid, player_id: i32, block: [i32; 3]) -> bool {
        let (knot, created) = self.ensure_knot(block);
        let center = [
            block[0] as f64 + 0.5,
            block[1] as f64 + 0.375,
            block[2] as f64 + 0.5,
        ];
        let mut attached = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let ids: Vec<i32> = mobs.keys().copied().collect();
            for id in ids {
                let Some(e) = mobs.get_mut(&id) else { continue };
                let (w, h) = e.mob.size();
                let c = crate::leash::center(e.mob.pos, h);
                let near = (c[0] - center[0]).powi(2)
                    + (c[1] - center[1]).powi(2)
                    + (c[2] - center[2]).powi(2)
                    <= 16.0 * 16.0;
                if near
                    && e.mob
                        .leash
                        .is_some_and(|l| l.holder == LeashHolder::Entity(player))
                {
                    let _ = w;
                    e.mob.leash = Some(Leash::to(LeashHolder::Knot(block)));
                    attached.push(id);
                }
            }
        }
        {
            let mut boats = self.sim().boats.lock().unwrap();
            for (&id, b) in boats.iter_mut() {
                let c = crate::leash::center(b.pos, crate::play::boats::HEIGHT);
                let near = (c[0] - center[0]).powi(2)
                    + (c[1] - center[1]).powi(2)
                    + (c[2] - center[2]).powi(2)
                    <= 16.0 * 16.0;
                if near
                    && b.leash
                        .is_some_and(|l| l.holder == LeashHolder::Entity(player))
                {
                    b.leash = Some(Leash::to(LeashHolder::Knot(block)));
                    attached.push(id);
                }
            }
        }
        if attached.is_empty() {
            if created {
                self.remove_knot(knot);
            }
            return false;
        }
        self.play_sound(
            None,
            "minecraft:item.lead.tied",
            crate::sounds::NEUTRAL,
            center,
            1.0,
            1.0,
        );
        for id in attached {
            self.hub.send_about(
                id,
                play::set_entity_link(self.ids.set_entity_link, id, knot),
            );
        }
        let _ = player_id;
        true
    }

    /// `Leashable.tickLeash` для мобов и лодок.
    pub(super) fn tick_leashes(&self) {
        let simulated = self.simulated_set();
        let awake = |p: [f64; 3]| {
            simulated.is_empty()
                || simulated.contains(&((p[0].floor() as i32) >> 4, (p[2].floor() as i32) >> 4))
        };
        let mut leases: Vec<(i32, bool, Leash)> = Vec::new();
        {
            let mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter() {
                if let Some(l) = e.mob.leash {
                    leases.push((id, true, l));
                }
            }
        }
        {
            let boats = self.sim().boats.lock().unwrap();
            for (&id, b) in boats.iter() {
                if let Some(l) = b.leash {
                    leases.push((id, false, l));
                }
            }
        }
        // Держатели-сущности: игроки, мобы, лодки. Нужны только привязям к
        // сущности; раньше словарь всех мобов строился каждый тик, даже когда
        // на поводке не было никого. Порядок вставки тот же: игроки, мобы, лодки.
        let mut holders: FastMap<Uuid, leash::End> = FastMap::default();
        if leases
            .iter()
            .any(|(_, _, l)| matches!(l.holder, LeashHolder::Entity(_)))
        {
            let dim = self.active_dim();
            for p in self.hub.players.lock().unwrap().values() {
                if p.dimension == dim {
                    let end = leash::End {
                        pos: p.pos,
                        yaw: p.yaw,
                        width: 0.6,
                        height: 1.8,
                        motion: p.known_motion,
                        quad: false,
                    };
                    holders.insert(p.entry.uuid, end);
                }
            }
            for e in self.sim().mobs.lock().unwrap().values() {
                let mut end = mob_end(&e.mob);
                // `HappyGhast.supportQuadLeashAsHolder`.
                end.quad = e.mob.species == crate::mobs::Species::HappyGhast;
                holders.insert(Uuid::from_u128(e.mob.uuid), end);
            }
            for b in self.sim().boats.lock().unwrap().values() {
                let end = leash::End {
                    quad: false,
                    ..boat_end(b)
                };
                holders.insert(b.uuid, end);
            }
        }
        // Недостающие узлы создаём заранее и запоминаем блоки.
        let mut knot_ids: FastMap<[i32; 3], i32> = FastMap::default();
        let mut links: Vec<(i32, i32)> = Vec::new();
        let mut used: FastSet<[i32; 3]> = FastSet::default();
        for &(id, _, l) in &leases {
            if let LeashHolder::Knot(block) = l.holder {
                used.insert(block);
                let (knot, created) = self.ensure_knot(block);
                knot_ids.insert(block, knot);
                if created {
                    links.push((id, knot));
                }
            }
        }
        let mut drops = Vec::new();
        let mut breaks: Vec<[f64; 3]> = Vec::new();
        // Гасты, на которых висит груз с четырьмя креплениями.
        let mut carriers: FastSet<Uuid> = FastSet::default();
        // Мобы.
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for &(id, is_mob, mut l) in &leases {
                if !is_mob {
                    continue;
                }
                let Some(e) = mobs.get_mut(&id) else { continue };
                if e.mob.leash != Some(l) || !awake(e.mob.pos) {
                    continue;
                }
                let holder = match l.holder {
                    LeashHolder::Entity(u) => holders.get(&u).copied(),
                    LeashHolder::Knot(block) => knot_ids.get(&block).map(|_| {
                        used.insert(block);
                        knot_end(block)
                    }),
                };
                let Some(holder) = holder else {
                    l.lost += 1;
                    if l.lost >= leash::LOST_TICKS {
                        e.mob.leash = None;
                        links.push((id, 0));
                        drops.push((id, e.mob.pos, "HOLDER_GONE"));
                    } else {
                        e.mob.leash = Some(l);
                    }
                    continue;
                };
                let end = mob_end(&e.mob);
                if end.quad
                    && holder.quad
                    && let LeashHolder::Entity(u) = l.holder
                {
                    carriers.insert(u);
                }
                let (snap, elastic) = e.mob.leash_reach();
                let dist = dist(end.center(), holder.center());
                if dist > snap {
                    e.mob.leash = None;
                    links.push((id, 0));
                    drops.push((id, e.mob.pos, "DISTANCE"));
                    breaks.push(holder.pos);
                } else {
                    if dist > elastic - holder.width - end.width
                        && let Some((push, spin)) = leash::spring(&end, &holder, elastic)
                    {
                        for (v, p) in e.mob.vel.iter_mut().zip(push) {
                            *v += p;
                        }
                        l.spin += spin;
                        e.mob.elastic_pull();
                    }
                    e.mob.yaw = (f64::from(e.mob.yaw) - l.spin) as f32;
                    l.spin *= friction(e.mob.on_ground, e.mob.in_water);
                    e.mob.leash = Some(l);
                }
            }
        }
        // Лодки.
        {
            let mut boats = self.sim().boats.lock().unwrap();
            for &(id, is_mob, mut l) in &leases {
                if is_mob {
                    continue;
                }
                let Some(b) = boats.get_mut(&id) else {
                    continue;
                };
                if b.leash != Some(l) || !awake(b.pos) {
                    continue;
                }
                let holder = match l.holder {
                    LeashHolder::Entity(u) => holders.get(&u).copied(),
                    LeashHolder::Knot(block) => knot_ids.get(&block).map(|_| {
                        used.insert(block);
                        knot_end(block)
                    }),
                };
                let Some(holder) = holder else {
                    l.lost += 1;
                    if l.lost >= leash::LOST_TICKS {
                        b.leash = None;
                        links.push((id, 0));
                        drops.push((id, b.pos, "HOLDER_GONE"));
                    } else {
                        b.leash = Some(l);
                    }
                    continue;
                };
                let end = boat_end(b);
                if holder.quad
                    && let LeashHolder::Entity(u) = l.holder
                {
                    carriers.insert(u);
                }
                let dist = dist(end.center(), holder.center());
                if dist > leash::TOO_FAR {
                    b.leash = None;
                    links.push((id, 0));
                    drops.push((id, b.pos, "DISTANCE"));
                    breaks.push(holder.pos);
                } else {
                    if dist > leash::ELASTIC - holder.width - boats::WIDTH
                        && let Some((push, spin)) = leash::spring(&end, &holder, leash::ELASTIC)
                    {
                        for (v, p) in b.vel.iter_mut().zip(push) {
                            *v += p;
                        }
                        l.spin += spin;
                    }
                    b.yaw = (f64::from(b.yaw) - l.spin) as f32;
                    l.spin *= friction(false, false);
                    b.leash = Some(l);
                }
            }
        }
        // `Entity.notifyLeashHolder`.
        if !carriers.is_empty() {
            for e in self.sim().mobs.lock().unwrap().values_mut() {
                if carriers.contains(&Uuid::from_u128(e.mob.uuid)) {
                    e.mob.notify_leash_holder();
                }
            }
        }
        for (id, holder) in links {
            self.hub.send_about(
                id,
                play::set_entity_link(self.ids.set_entity_link, id, holder),
            );
        }
        for (id, pos, reason) in drops {
            if self.unleash_drops(id, reason) {
                self.drop_lead(pos);
            }
        }
        for pos in breaks {
            self.play_sound(
                None,
                "minecraft:item.lead.break",
                crate::sounds::NEUTRAL,
                pos,
                1.0,
                1.0,
            );
        }
        // Узлы без привязей убираем (`LeashFenceKnotEntity.notifyLeasheeRemoved`).
        let unused: Vec<i32> = {
            let mut knots = self.sim().knots.lock().unwrap();
            let left = knots.iter_mut().filter_map(|(&id, k)| {
                let was = std::mem::replace(&mut k.held, used.contains(&k.block));
                (was && !k.held).then_some(id)
            });
            left.collect()
        };
        for id in unused {
            self.remove_knot(id);
        }
        self.check_knots();
    }
}

/// `supportQuadLeash`: лошади, верблюды и нюхач; ламы — нет.
fn mob_end(m: &crate::mobs::Mob) -> leash::End {
    use crate::mobs::Species::*;
    let (width, height) = m.size();
    leash::End {
        pos: m.pos,
        yaw: m.yaw,
        width,
        height,
        motion: if m.no_ai { [0.0; 3] } else { m.vel },
        quad: matches!(
            m.species,
            Horse | Donkey | Mule | SkeletonHorse | ZombieHorse | Camel | CamelHusk | Sniffer
        ),
    }
}

fn boat_end(b: &boats::Boat) -> leash::End {
    leash::End {
        pos: b.pos,
        yaw: b.yaw,
        width: boats::WIDTH,
        height: boats::HEIGHT,
        motion: b.vel,
        quad: true,
    }
}

fn knot_end(block: [i32; 3]) -> leash::End {
    leash::End {
        pos: knot_pos(block),
        yaw: 0.0,
        width: 0.375,
        height: 0.5,
        motion: [0.0; 3],
        quad: false,
    }
}

/// `Leashable.angularFriction`; скользкость опоры — обычная.
fn friction(on_ground: bool, in_liquid: bool) -> f64 {
    let f: f32 = match (on_ground, in_liquid) {
        (true, _) => 0.6 * 0.91,
        (_, true) => 0.8,
        _ => 0.91,
    };
    f64::from(f)
}

/// Позиция узла (`OFFSET_Y` 0.375).
fn knot_pos(block: [i32; 3]) -> [f64; 3] {
    [
        block[0] as f64 + 0.5,
        block[1] as f64 + 0.375,
        block[2] as f64 + 0.5,
    ]
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}
