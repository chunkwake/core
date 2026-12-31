//! Нрав пиглинов (`PiglinAi`) и хоглинов (`HoglinAi`): страхи, отпугивающие
//! блоки, тяга к золоту, праздник после охоты и праздность.

use super::*;

/// Чем занят моб: по смене занятия он подаёт голос.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Act {
    #[default]
    Idle,
    Admire,
    Fight,
    Avoid,
    Celebrate,
    Ride,
}

/// На ком сидит детёныш пиглина.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Saddle {
    /// `isBabyRidingBaby`: под ним детёныш хоглина или пиглина.
    pub kin: bool,
    /// `wantsToStopRiding`: скакун вырос, ранен или сам остался без скакуна.
    pub off: bool,
}

/// Память «мозга» пиглина и хоглина.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mood {
    /// `AVOID_TARGET`: от кого бежит и до какого тика.
    pub fear: Option<(u128, u32)>,
    /// `PACIFIED`: до какого тика хоглин никого не трогает.
    pub pacified: u32,
    /// `CELEBRATE_LOCATION`: где и до какого тика празднует.
    pub feast: Option<([f64; 3], u32)>,
    /// `ATE_RECENTLY`: до какого тика сыт.
    pub fed: u32,
    /// `NEAREST_PLAYER_HOLDING_WANTED_ITEM`.
    pub envy: Option<u128>,
    /// Идёт за увиденным золотом (`GoToWantedItem`).
    pub covets: bool,
    /// `NEAREST_VISIBLE_BABY_HOGLIN` детёныша пиглина.
    pony: Option<u128>,
    /// `RIDE_TARGET`: кого седлает и до какого тика.
    pub ride: Option<(u128, u32)>,
    /// `Ticker` из `babySometimesRideBabyHoglin`.
    ride_wait: u32,
    pub saddle: Option<Saddle>,
    /// Срок `ATTACK_TARGET` хоглина и зоглина и `ANGRY_AT` пиглинов; цель,
    /// которую моб высмотрел сам, срока не имеет.
    pub grudge: Option<u32>,
    /// Тик, на котором цель забылась по сроку.
    pub(super) forgot: Option<u32>,
    pub act: Act,
    /// Последняя замеченная обида.
    noticed: Option<u32>,
}

/// `BehaviorUtils`-память: `lo..=hi` тиков от `now`.
fn span(s: &mut Senses, now: u32, lo: u32, hi: u32) -> u32 {
    now + lo + ((s.rand)() * f64::from(hi - lo + 1)) as u32
}

fn anyone(s: &Senses, uuid: u128) -> Option<Prey> {
    s.players
        .iter()
        .chain(s.crowd)
        .find(|p| p.uuid == uuid)
        .copied()
        .or_else(|| s.victim(uuid))
}

fn sees(m: &Mob, s: &Senses, p: &Prey) -> bool {
    (s.sight)(m.eye(), p.eye())
}

/// `PiglinAi.isZombified`.
fn zombified(p: &Prey) -> bool {
    matches!(p.species, Some(Species::ZombifiedPiglin | Species::Zoglin))
}

/// `hoglinsOutnumberPiglins` пиглина и `piglinsOutnumberHoglins` хоглина:
/// чужих взрослых на виду больше, чем своих вместе с самим мобом.
fn outnumbered(m: &Mob, s: &Senses) -> bool {
    if m.species == Species::Hoglin && m.is_baby() {
        return false;
    }
    let ours = |p: &Prey| match p.species {
        Some(Species::Hoglin) => m.species == Species::Hoglin,
        Some(Species::Piglin | Species::PiglinBrute) => m.species == Species::Piglin,
        _ => false,
    };
    let near = |own: bool| {
        s.crowd
            .iter()
            .filter(|p| p.uuid != m.uuid && !p.baby)
            .filter(|p| {
                matches!(
                    p.species,
                    Some(Species::Hoglin | Species::Piglin | Species::PiglinBrute)
                )
            })
            .filter(|p| ours(p) == own && boxed(m, p, 16.0) && sees(m, s, p))
            .count()
    };
    near(false) > near(true) + 1
}

/// `setAvoidTargetAndDontHuntForAWhile` и `broadcastRetreat`.
fn rout(m: &mut Mob, s: &mut Senses, from: u128) {
    m.take_fright(from, (s.rand)(), (s.rand)());
    m.out.push(Out::Rout(from));
}

/// Обидчика можно бить, и он не дальше нынешней цели на четыре блока
/// (`isOtherTargetMuchFurtherAwayThanCurrentAttackTarget`).
fn resents(m: &Mob, s: &Senses, foe: &Prey) -> bool {
    let now = m.target.and_then(|t| anyone(s, t));
    !s.untouchable.contains(&foe.uuid)
        && now.is_none_or(|p| dist2(foe.pos, m.pos) <= dist2(p.pos, m.pos) + 16.0)
        && dist2(foe.pos, m.pos) <= m.follow_range() * m.follow_range()
}

/// `PiglinAi.maybeRetaliate`: злость на 600 тиков себе и взрослым рядом.
fn retaliate(m: &mut Mob, s: &mut Senses, mut foe: Prey) {
    if m.mood.fear.is_some() || !resents(m, s, &foe) {
        return;
    }
    // `setAngerTargetToNearestTargetablePlayerIfFound`.
    if s.level.universal_anger && foe.kind == PreyKind::Player {
        foe = s
            .players
            .iter()
            .filter(|p| !s.untouchable.contains(&p.uuid) && sees(m, s, p))
            .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            .copied()
            .unwrap_or(foe);
    }
    if foe.species == Some(Species::Hoglin) {
        m.piglin_hunted_recently = span(s, 0, 600, 2400);
    }
    m.hold_grudge(foe.uuid);
    m.out.push(Out::PiglinHunt { target: foe.uuid });
}

/// `babySometimesRideBabyHoglin` и `isBabyRidingBaby` из `updateActivity`.
fn saddle_up(m: &mut Mob, s: &mut Senses) {
    let now = m.tick_count;
    if m.mood.ride.is_some_and(|(_, end)| now >= end) {
        m.mood.ride = None;
    }
    if m.is_baby()
        && m.mood.act == Act::Idle
        && m.mood.ride.is_none()
        && let Some(pony) = m.mood.pony
    {
        if m.mood.ride_wait == 0 {
            m.mood.ride_wait = span(s, 0, 200, 800) - 1;
        } else {
            m.mood.ride_wait -= 1;
            if m.mood.ride_wait == 0 {
                m.mood.ride = Some((pony, span(s, now, 200, 600)));
            }
        }
    }
    if m.mood.ride.is_none() && m.mood.saddle.is_some_and(|on| on.kin) {
        m.out.push(Out::StepOff);
    }
}

/// `wasHurtBy`: новая обида.
fn hurt(m: &mut Mob, s: &mut Senses) {
    let Some((by, stamp)) = m.last_hurt_by.filter(|h| m.mood.noticed != Some(h.1)) else {
        return;
    };
    m.mood.noticed = Some(stamp);
    let Some(foe) = anyone(s, by) else {
        return;
    };
    let now = m.tick_count;
    if m.species == Species::Hoglin {
        m.mood.pacified = 0;
        if m.is_baby() {
            rout(m, s, by);
        } else if foe.species != Some(Species::Hoglin)
            && !(m.mood.fear.is_some() && foe.species == Some(Species::Piglin))
            && resents(m, s, &foe)
            && sees(m, s, &foe)
        {
            m.hold_grudge(by);
            m.out.push(Out::Herd(by));
        }
        return;
    }
    if m.species == Species::Zoglin {
        if resents(m, s, &foe) {
            m.hold_grudge(by);
        }
        return;
    }
    if m.species == Species::PiglinBrute {
        if !matches!(foe.species, Some(Species::Piglin | Species::PiglinBrute)) {
            retaliate(m, s, foe);
        }
        return;
    }
    if foe.species == Some(Species::Piglin) {
        return;
    }
    if m.item(1).is_some() {
        m.out.push(Out::PiglinLetGo);
    }
    m.piglin_admiring = 0;
    m.mood.feast = None;
    if foe.kind == PreyKind::Player {
        m.piglin_admiring_disabled = crate::PIGLIN_ADMIRE_DISABLED_TICKS;
    }
    // Страх другого вида забывается.
    if let Some((from, _)) = m.mood.fear
        && anyone(s, from).is_none_or(|p| (p.species, p.kind) != (foe.species, foe.kind))
    {
        m.mood.fear = None;
    }
    if m.is_baby() {
        m.mood.fear = Some((by, now + 100));
        if !s.untouchable.contains(&by) {
            m.out.push(Out::PiglinHunt { target: by });
        }
    } else if foe.species == Some(Species::Hoglin) && outnumbered(m, s) {
        rout(m, s, by);
    } else {
        retaliate(m, s, foe);
    }
}

/// `PiglinSpecificSensor`/`HoglinSpecificSensor`: раз в 20 тиков.
fn look_round(m: &mut Mob, s: &mut Senses) {
    let now = m.tick_count;
    if let Some((from, _)) = m.mood.fear {
        // `wantsToStopFleeing`.
        let calm = anyone(s, from).is_none_or(|p| match p.species {
            Some(Species::Hoglin) if m.species == Species::Piglin => !outnumbered(m, s),
            _ if m.species == Species::Hoglin => !m.is_baby() && !outnumbered(m, s),
            _ => zombified(&p) && !(boxed(m, &p, 16.0) && sees(m, s, &p)),
        });
        if calm {
            m.mood.fear = None;
        }
    }
    if m.species != Species::Piglin {
        return;
    }
    let nearest = |of: &dyn Fn(&Prey) -> bool| {
        s.crowd
            .iter()
            .filter(|p| of(p) && boxed(m, p, 16.0) && sees(m, s, p))
            .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            .copied()
    };
    let nemesis = |p: &Prey| matches!(p.species, Some(Species::WitherSkeleton | Species::Wither));
    let scare = m
        .is_baby()
        .then(|| nearest(&nemesis))
        .flatten()
        .or_else(|| nearest(&zombified).filter(|p| dist2(p.pos, m.pos) < 36.0));
    m.mood.pony = m
        .is_baby()
        .then(|| nearest(&|p| p.species == Some(Species::Hoglin) && p.baby))
        .flatten()
        .map(|p| p.uuid);
    let envy = s
        .players
        .iter()
        .filter(|p| s.tempters.iter().any(|t| t.pos == p.pos))
        .filter(|p| dist2(p.pos, m.pos) <= 256.0 && sees(m, s, p))
        .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
        .map(|p| p.uuid);
    m.mood.envy = envy;
    if let Some(p) = scare
        && m.mood.fear.is_none()
    {
        m.mood.fear = Some((p.uuid, span(s, now, 100, 140)));
    }
}

/// Срок злости вышел.
fn forget(m: &mut Mob) {
    let now = m.tick_count;
    if m.mood.grudge.is_some_and(|end| now >= end) {
        m.mood.grudge = None;
        m.mood.forgot = Some(now);
        m.target = None;
    }
}

/// Чувства до ИИ: обиды, страхи, праздник и голос.
pub(crate) fn feel(m: &mut Mob, s: &mut Senses) {
    let now = m.tick_count;
    hurt(m, s);
    // `HoglinAi.onHitTarget`: ударил пиглина, а их больше.
    if m.species == Species::Hoglin
        && let Some(hit) = m.struck.take()
        && !m.is_baby()
        && let Some(p) = anyone(s, hit)
    {
        if p.species == Some(Species::Piglin) && outnumbered(m, s) {
            rout(m, s, hit);
        } else {
            m.out.push(Out::Herd(hit));
        }
    }
    forget(m);
    if matches!(m.species, Species::Zoglin | Species::PiglinBrute) {
        return;
    }
    if m.mood.fear.is_some_and(|(_, end)| now >= end) {
        m.mood.fear = None;
    }
    if m.mood.feast.is_some_and(|(_, end)| now >= end) {
        m.mood.feast = None;
    }
    if (i64::from(now) + i64::from(s.entity_id)) % 20 == 0 {
        look_round(m, s);
    }
    m.piglin_dancing = m.mood.feast.is_some() && m.piglin_dancing;
    if m.species == Species::Piglin {
        saddle_up(m, s);
    }
    // `BecomePassiveIfMemoryPresent`.
    if m.species == Species::Hoglin && m.flee_from.is_some() && now >= m.mood.pacified {
        m.mood.pacified = now + 200;
    }
    if m.stays_calm() {
        m.target = None;
    }
    let act = if m.piglin_admiring > 0 || m.mood.covets {
        Act::Admire
    } else if m.target.is_some() {
        Act::Fight
    } else if m.mood.fear.is_some() {
        Act::Avoid
    } else if m.mood.feast.is_some() {
        Act::Celebrate
    } else if m.mood.ride.is_some() {
        Act::Ride
    } else {
        Act::Idle
    };
    if act != m.mood.act {
        m.mood.act = act;
        m.out.push(Out::Voice);
    }
}

/// Что за предмет нашёл пиглин.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Find {
    /// `#piglin_repellents`.
    pub repels: bool,
    /// `#ignored_by_piglin_babies`.
    pub for_adults: bool,
    /// Золотой слиток (`BARTERING_ITEM`).
    pub currency: bool,
    /// `#piglin_loved`.
    pub loved: bool,
    pub nugget: bool,
    /// `#piglin_food`.
    pub food: bool,
}

#[chunkwake_units::own_unit]
impl Mob {
    /// `PiglinAi.wantsToPickup`: `holds_loved` — в левой руке уже золото,
    /// `fits` — влезет в инвентарь, `better` — лучше надетого.
    pub fn piglin_wants(&self, item: Find, holds_loved: bool, fits: bool, better: bool) -> bool {
        if item.repels
            || item.for_adults && self.is_baby()
            || self.piglin_admiring_disabled > 0 && self.target.is_some()
        {
            false
        } else if item.currency {
            !holds_loved
        } else if item.nugget {
            fits
        } else if item.food {
            fits && self.tick_count >= self.mood.fed
        } else if item.loved {
            fits && !holds_loved
        } else {
            better
        }
    }

    /// Боится, усмирён или ещё мал: целей не выбирает.
    pub fn stays_calm(&self) -> bool {
        match self.species {
            Species::Piglin => self.is_baby() || self.mood.fear.is_some(),
            Species::Hoglin => self.mood.fear.is_some() || self.tick_count < self.mood.pacified,
            _ => false,
        }
    }

    /// `setAttackTarget` хоглина и зоглина держит цель 200 тиков,
    /// `setAngerTarget` пиглинов — 600.
    pub fn hold_grudge(&mut self, foe: u128) {
        let ticks = match self.species {
            Species::Piglin | Species::PiglinBrute => 600,
            _ => 200,
        };
        self.target = Some(foe);
        self.mood.grudge = Some(self.tick_count + ticks);
    }

    /// Бежит от `from` 5–20 секунд, а пиглин ещё и не охотится 30–120.
    pub fn take_fright(&mut self, from: u128, a: f64, b: f64) {
        self.target = None;
        self.mood.grudge = None;
        self.mood.fear = Some((from, self.tick_count + 100 + (a * 301.0) as u32));
        if self.species == Species::Piglin {
            self.piglin_hunted_recently = 600 + (b * 1801.0) as u32;
        }
    }

    /// `StartCelebratingIfTargetDead`: цель пиглина пала в `at`.
    pub fn rejoice(&mut self, at: [f64; 3], hoglin: bool, game_time: i64) {
        self.target = None;
        if self.mood.feast.is_none() {
            self.mood.feast = Some((at.map(f64::floor), self.tick_count + 300));
            self.piglin_dancing = hoglin && crate::cube::first_float(game_time) < 0.1;
        }
    }

    /// `PiglinAi.getSoundForCurrentActivity` и `HoglinAi`: каким голосом.
    pub fn voice(&self) -> &'static str {
        let changing = self.hoglin_overworld_time > 0;
        let act = self.mood.act;
        if self.species == Species::Hoglin {
            return match act {
                Act::Avoid => "retreat",
                _ if changing => "retreat",
                Act::Fight => "angry",
                _ if self.flee_from.is_some() => "retreat",
                _ => "ambient",
            };
        }
        match act {
            Act::Fight => "angry",
            _ if changing => "retreat",
            Act::Avoid => "retreat",
            Act::Admire => "admiring_item",
            Act::Celebrate => "celebrate",
            _ if self.mood.envy.is_some() => "jealous",
            _ if self.flee_from.is_some() => "retreat",
            _ => "ambient",
        }
    }
}

/// Бегство от `AVOID_TARGET`: дальность и скорость вида.
fn flight(m: &Mob) -> (f64, f64) {
    if m.species == Species::Hoglin {
        (15.0, 1.3)
    } else {
        (12.0, 1.0)
    }
}

pub(super) fn may_retreat(m: &Mob, c: &Ctx) -> bool {
    let (far, _) = flight(m);
    m.mood
        .fear
        .and_then(|(from, _)| c.anyone(from))
        .is_some_and(|p| !m.nav.is_done() || dist2(p.pos, m.pos) < far * far)
}

pub(super) fn retreat(m: &mut Mob, c: &mut Ctx) {
    let (far, speed) = flight(m);
    if m.nav.is_done()
        && let Some(p) = m.mood.fear.and_then(|(from, _)| c.anyone(from))
        && dist2(p.pos, m.pos) < far * far
        && let Some(to) = pos_away(m, c, 16, 7, p.pos)
    {
        move_to(m, c, to, 0, speed);
    }
}

/// `SetWalkTargetAwayFrom.pos(NEAREST_REPELLENT)`, а у взрослого хоглина ещё
/// и от пиглина: куда отойти и с какой скоростью.
pub(super) fn shun(m: &Mob, c: &mut Ctx) -> Option<([f64; 3], f64)> {
    let hoglin = m.species == Species::Hoglin;
    // Хоглин ради отпугивающего блока бросает прежний путь, пиглин — нет.
    if let Some(at) = m.flee_from
        && dist2(at, m.pos) < 64.0
        && (hoglin || m.nav.is_done())
    {
        return pos_away(m, c, 16, 7, at).map(|to| (to, 1.0));
    }
    if !hoglin || m.is_baby() || m.target.is_some() || !m.nav.is_done() {
        return None;
    }
    let near =
        c.s.crowd
            .iter()
            .filter(|p| p.species == Some(Species::Piglin) && !p.baby)
            .filter(|p| dist2(p.pos, m.pos) < 64.0 && c.sees(m, p))
            .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            .copied()?;
    pos_away(m, c, 16, 7, near.pos).map(|to| (to, 0.4))
}

/// `Activity.ADMIRE_ITEM` без золота в лапе: идёт к увиденному.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Covet {
    item: i32,
    /// Когда устанет идти (`TIME_TRYING_TO_REACH_ADMIRE_ITEM`).
    weary: u32,
    /// `DISABLE_WALK_TO_ADMIRE_ITEM`.
    banned: u32,
}

#[chunkwake_units::own_unit]
impl Covet {
    fn spot(&self, m: &Mob, c: &Ctx, only: Option<i32>) -> Option<(i32, [f64; 3])> {
        if m.piglin_admiring > 0 || m.piglin_admiring_disabled > 0 {
            return None;
        }
        c.s.items
            .iter()
            .filter(|i| i.loved && only.is_none_or(|id| id == i.id))
            .filter(|i| dist2(i.pos, m.pos) < 81.0 && (c.s.sight)(m.eye(), i.pos))
            .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            .map(|i| (i.id, i.pos))
    }

    pub(super) fn can_use(&mut self, m: &Mob, c: &Ctx) -> bool {
        if m.tick_count < self.banned {
            return false;
        }
        let Some((item, _)) = self.spot(m, c, None) else {
            return false;
        };
        self.item = item;
        self.weary = m.tick_count + 200;
        true
    }

    pub(super) fn can_continue(&mut self, m: &Mob, c: &Ctx) -> bool {
        if m.tick_count >= self.weary {
            self.banned = m.tick_count + 200;
            return false;
        }
        self.spot(m, c, Some(self.item)).is_some()
    }

    pub(super) fn tick(&self, m: &mut Mob, c: &mut Ctx) {
        if let Some((_, at)) = self.spot(m, c, Some(self.item)) {
            m.look_ctl.look(at);
            if m.nav.is_done() {
                move_to(m, c, at, 0, 1.0);
            }
        }
    }
}

/// Праздность и праздник пиглина (`Activity.IDLE`, `Activity.CELEBRATE`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PiglinLife {
    /// На кого и до какого тика смотрит.
    gaze: Option<(u128, u32)>,
    look_rest: u32,
    /// Клетка детёныша хоглина, к которой проложен путь.
    pony_at: [f64; 3],
    move_rest: u32,
}

/// Случайный порядок занятий с учётом их долей (`ShufflingList`).
fn shuffled<const N: usize>(c: &mut Ctx, mut shares: [i32; N]) -> [usize; N] {
    std::array::from_fn(|_| {
        let mut at = c.next_int(shares.iter().sum());
        let i = shares
            .iter()
            .position(|&w| {
                at -= w;
                at < 0
            })
            .unwrap_or(0);
        shares[i] = 0;
        i
    })
}

#[chunkwake_units::own_unit]
impl PiglinLife {
    fn wait(m: &Mob, c: &mut Ctx, lo: i32, hi: i32) -> u32 {
        m.tick_count + (lo + c.next_int(hi - lo + 1)) as u32
    }

    /// Ближайший видимый в восьми блоках.
    fn near(m: &Mob, c: &Ctx, players: bool, of: impl Fn(&Prey) -> bool) -> Option<Prey> {
        let crowd: &[Prey] = c.s.crowd;
        c.s.players
            .iter()
            .filter(|_| players)
            .chain(crowd)
            .filter(|p| p.uuid != m.uuid && of(p))
            .filter(|p| dist2(p.pos, m.pos) <= 64.0 && c.sees(m, p))
            .min_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)))
            .copied()
    }

    fn piglin(m: &Mob, c: &Ctx) -> Option<Prey> {
        Self::near(m, c, false, |p| p.species == Some(Species::Piglin))
    }

    fn gaze_at(&mut self, m: &Mob, c: &mut Ctx, who: u128) {
        self.gaze = Some((who, Self::wait(m, c, 45, 90)));
    }

    fn look(&mut self, m: &mut Mob, c: &mut Ctx) {
        if let Some((who, end)) = self.gaze {
            match c.anyone(who).filter(|p| c.sees(m, p)) {
                Some(p) if m.tick_count <= end => m.look_ctl.look(p.eye()),
                _ => self.gaze = None,
            }
        }
        if self.gaze.is_none()
            && let Some(p) = m.mood.envy.and_then(|who| c.player(who))
            && dist2(p.pos, m.pos) <= 196.0
        {
            self.gaze_at(m, c, p.uuid);
        }
    }

    /// Празднует: держится места победы, а в танце — ещё ближе к нему.
    fn feast(&mut self, m: &mut Mob, c: &mut Ctx, at: [f64; 3]) {
        let (close, speed) = if m.piglin_dancing { (4, 0.6) } else { (2, 1.0) };
        let here = m.pos.map(f64::floor);
        if m.nav.is_done() && dist2(here, at) >= f64::from(close * close) {
            let to = [
                at[0] + f64::from(c.next_int(3) - 1) + 0.5,
                at[1],
                at[2] + f64::from(c.next_int(3) - 1) + 0.5,
            ];
            move_to(m, c, to, close, speed);
        }
        if m.tick_count < self.move_rest {
            return;
        }
        for i in shuffled(c, [1, 1, 1]) {
            match i {
                0 if self.gaze.is_none() => {
                    if let Some(p) = Self::piglin(m, c) {
                        self.gaze_at(m, c, p.uuid);
                        return;
                    }
                }
                1 if m.nav.is_done() => {
                    if let Some(to) = land_pos(m, c, 2, 1) {
                        move_to(m, c, to, 0, 0.6);
                    }
                    return;
                }
                2 => {
                    self.move_rest = Self::wait(m, c, 10, 20);
                    return;
                }
                _ => {}
            }
        }
    }

    /// `Activity.RIDE`: `Mount` и `DismountOrSkipMounting`.
    fn ride(&mut self, m: &mut Mob, c: &mut Ctx) {
        let Some((pony, _)) = m.mood.ride else {
            return;
        };
        if let Some(on) = m.mood.saddle {
            if on.off {
                m.mood.ride = None;
                m.out.push(Out::StepOff);
            } else if self.gaze.is_none() {
                self.choose_look(m, c);
            }
            return;
        }
        let near = c
            .anyone(pony)
            .filter(|p| p.baby && dist2(p.pos, m.pos) < 64.0 && !was_hurt_recently(m));
        let Some(p) = near else {
            m.mood.ride = None;
            return;
        };
        if m.passenger {
            return;
        }
        if dist2(p.pos, m.pos) < 1.0 {
            m.nav.stop();
            m.out.push(Out::Climb(pony));
            return;
        }
        m.look_ctl.look(p.eye());
        let at = p.pos.map(f64::floor);
        if m.nav.is_done() || dist2(at, self.pony_at) > 4.0 {
            self.pony_at = at;
            move_to(m, c, p.pos, 1, f64::from(0.8f32));
        }
    }

    fn choose_look(&mut self, m: &Mob, c: &mut Ctx) {
        for i in shuffled(c, [1, 1, 1, 1]) {
            let found = match i {
                3 => {
                    self.look_rest = Self::wait(m, c, 30, 60);
                    return;
                }
                _ if self.gaze.is_some() => None,
                0 => Self::near(m, c, true, |p| {
                    p.species.is_none() && c.player(p.uuid).is_some()
                }),
                1 => Self::piglin(m, c),
                _ => Self::near(m, c, true, |_| true),
            };
            if let Some(p) = found {
                self.gaze_at(m, c, p.uuid);
                return;
            }
        }
    }

    fn choose_walk(&mut self, m: &mut Mob, c: &mut Ctx) {
        let free = m.nav.is_done();
        for i in shuffled(c, [2, 2, 2, 1]) {
            match i {
                0 if free => {
                    if let Some(to) = land_pos(m, c, 10, 7) {
                        move_to(m, c, to, 0, 0.6);
                    }
                    return;
                }
                1 if free => {
                    if let Some(p) = Self::piglin(m, c) {
                        self.gaze_at(m, c, p.uuid);
                        move_to(m, c, p.pos, 2, 0.6);
                        return;
                    }
                }
                2 if free && m.mood.envy.is_none() => {
                    if let Some(p) = self.gaze.and_then(|(who, _)| c.anyone(who)) {
                        move_to(m, c, p.pos, 3, 0.6);
                        return;
                    }
                }
                3 => {
                    self.move_rest = Self::wait(m, c, 30, 60);
                    return;
                }
                _ => {}
            }
        }
    }

    pub(super) fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        self.look(m, c);
        if m.mood.fear.is_none()
            && let Some((at, _)) = m.mood.feast
        {
            self.feast(m, c, at);
            return;
        }
        if m.mood.act == Act::Ride {
            self.ride(m, c);
            return;
        }
        if m.tick_count >= self.look_rest {
            self.choose_look(m, c);
        }
        if m.tick_count >= self.move_rest {
            self.choose_walk(m, c);
        }
    }

    pub(super) fn stop(&mut self, m: &mut Mob) {
        self.gaze = None;
        m.nav.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn someone(species: Species, uuid: u128, x: f64) -> Prey {
        let mut o = Mob::new(species, [x, 64.0, 0.5], uuid);
        o.on_ground = true;
        Prey::of(&o, PreyKind::Other)
    }

    fn player(uuid: u128, x: f64) -> Prey {
        Prey {
            kind: PreyKind::Player,
            uuid,
            pos: [x, 64.0, 0.5],
            swimming: false,
            gold: false,
            sprinting: false,
            sneaking: false,
            species: None,
            baby: false,
            body: crate::Body::PLAYER,
        }
    }

    #[derive(Default)]
    struct Scene {
        crowd: Vec<Prey>,
        players: Vec<Prey>,
        tempters: Vec<crate::Temper>,
        items: Vec<crate::GroundItem>,
    }

    /// Плоская равнина: `each` видит моба после каждого тика.
    fn run(m: &mut Mob, scene: &Scene, ticks: u32, mut each: impl FnMut(&mut Mob)) {
        let shape = |p: [i32; 3]| if p[1] < 64 { crate::FULL } else { &[][..] };
        let water = |_: [i32; 3]| false;
        let w = World {
            shape: &shape,
            water: &water,
            cell: None,
            info: None,
            surface: None,
            min_y: -64,
        };
        let sight = |_: [f64; 3], _: [f64; 3]| true;
        let mut seed = 11u32;
        let mut rand = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(seed >> 8) / f64::from(1 << 24)
        };
        for _ in 0..ticks {
            let mut s = Senses {
                nautilus_targets: &[],
                level: &crate::PLAIN_LEVEL,
                team: None,
                players: &scene.players,
                untouchable: &[],
                grudges: &[],
                crowd: &scene.crowd,
                rand: &mut rand,
                prey: &scene.players,
                tempters: &scene.tempters,
                kin: &[],
                items: &scene.items,
                trusted_hurts: &[],
                sight: &sight,
                difficulty: 2,
                entity_id: 1,
                bright_outside: false,
                mob_griefing: false,
                jump_boost: None,
            };
            crate::tick(m, &w, &mut s);
            each(m);
        }
    }

    fn mob(species: Species) -> Mob {
        let mut m = Mob::new(species, [0.5, 64.0, 0.5], 1);
        m.on_ground = true;
        m
    }

    #[test]
    fn piglin_runs_from_a_zombified_neighbour_and_forgets_the_player() {
        let mut m = mob(Species::Piglin);
        let scene = Scene {
            crowd: vec![someone(Species::ZombifiedPiglin, 2, 4.5)],
            players: vec![player(3, -4.0)],
            ..Scene::default()
        };
        let mut feared = false;
        run(&mut m, &scene, 120, |m| {
            feared |= m.mood.fear.is_some_and(|(who, _)| who == 2);
            assert!(m.mood.fear.is_none() || m.target.is_none());
        });
        assert!(feared);
        assert!(m.pos[0] < 0.0, "стоит на месте: {:?}", m.pos);
    }

    #[test]
    fn baby_piglin_never_fights() {
        let mut m = mob(Species::Piglin);
        m.age = -100;
        let scene = Scene {
            players: vec![player(3, 3.0)],
            ..Scene::default()
        };
        m.last_hurt_by = Some((3, 0));
        let mut called = false;
        run(&mut m, &scene, 60, |m| {
            assert_eq!(m.target, None);
            called |= m
                .out
                .drain(..)
                .any(|o| matches!(o, Out::PiglinHunt { target: 3 }));
        });
        // Обидчика сдаёт взрослым, а сам бежит от него 100 тиков.
        assert!(called);
        assert_eq!(m.mood.fear.map(|f| f.0), Some(3));
    }

    #[test]
    fn outnumbered_piglin_retreats_and_stops_hunting() {
        let mut m = mob(Species::Piglin);
        let scene = Scene {
            crowd: vec![
                someone(Species::Hoglin, 2, 3.0),
                someone(Species::Hoglin, 4, 5.0),
            ],
            ..Scene::default()
        };
        m.last_hurt_by = Some((2, 0));
        run(&mut m, &scene, 1, |_| {});
        assert_eq!(m.mood.fear.map(|f| f.0), Some(2));
        assert!(m.piglin_hunted_recently >= 599);
        assert_eq!(m.voice(), "retreat");
        // Один хоглин против одного пиглина — не повод бежать.
        let mut m = mob(Species::Piglin);
        m.last_hurt_by = Some((2, 0));
        let fair = Scene {
            crowd: scene.crowd[..1].to_vec(),
            ..Scene::default()
        };
        run(&mut m, &fair, 1, |_| {});
        assert_eq!(m.mood.fear, None);
    }

    #[test]
    fn piglin_walks_to_gold_and_gives_up_after_ten_seconds() {
        let mut m = mob(Species::Piglin);
        let scene = Scene {
            items: vec![crate::GroundItem {
                id: 9,
                pos: [6.5, 64.0, 0.5],
                item: 1,
                count: 1,
                pickup_delay: 0,
                ominous_banner: false,
                swallowable: false,
                loved: true,
            }],
            ..Scene::default()
        };
        run(&mut m, &scene, 100, |_| {});
        assert!(m.pos[0] > 4.5, "не подошёл: {:?}", m.pos);
        assert_eq!(m.voice(), "admiring_item");
        run(&mut m, &scene, 120, |_| {});
        assert!(!m.mood.covets);
    }

    #[test]
    fn piglin_envies_the_player_with_gold() {
        let mut m = mob(Species::Piglin);
        let p = Prey {
            gold: true,
            ..player(3, 10.0)
        };
        let scene = Scene {
            players: vec![p],
            tempters: vec![crate::Temper {
                pos: p.pos,
                yaw: 0.0,
                pitch: 0.0,
                kind: crate::TEMPER_FOOD,
            }],
            ..Scene::default()
        };
        run(&mut m, &scene, 60, |_| {});
        assert_eq!(m.voice(), "jealous");
    }

    #[test]
    fn feast_lasts_fifteen_seconds_near_the_kill() {
        let mut m = mob(Species::Piglin);
        m.target = Some(7);
        m.rejoice([8.5, 64.0, 0.5], false, 0);
        assert_eq!(m.target, None);
        run(&mut m, &Scene::default(), 100, |_| {});
        assert_eq!(m.voice(), "celebrate");
        assert!((m.pos[0] - 8.0).abs() < 5.0, "ушёл: {:?}", m.pos);
        run(&mut m, &Scene::default(), 210, |_| {});
        assert_eq!(m.mood.feast, None);
    }

    #[test]
    fn hoglin_near_a_repellent_is_passive_and_walks_off() {
        let mut m = mob(Species::Hoglin);
        m.flee_from = Some([2.5, 64.5, 0.5]);
        let scene = Scene {
            players: vec![player(3, 3.0)],
            ..Scene::default()
        };
        run(&mut m, &scene, 100, |m| assert_eq!(m.target, None));
        assert!(
            dist2(m.pos, [2.5, 64.5, 0.5]) > 16.0,
            "не отошёл: {:?}",
            m.pos
        );
    }

    /// `ATTACK_TARGET` обиженного хоглина живёт 200 тиков.
    #[test]
    fn hoglin_forgets_the_offender_after_ten_seconds() {
        let mut m = mob(Species::Hoglin);
        let scene = Scene {
            crowd: vec![someone(Species::WitherSkeleton, 9, 14.0)],
            ..Scene::default()
        };
        m.last_hurt_by = Some((9, 0));
        let (mut held, mut called) = (0, false);
        run(&mut m, &scene, 260, |m| {
            held += u32::from(m.target == Some(9));
            m.pos = [0.5, 64.0, 0.5];
            m.struck = None;
            called |= m.out.drain(..).any(|o| o == Out::Herd(9));
        });
        assert!(called, "сородичей не позвал");
        assert!((199..=201).contains(&held), "помнил {held}");
        // Игрока он высмотрел сам, и срока у этой цели нет.
        let mut m = mob(Species::Hoglin);
        let scene = Scene {
            players: vec![player(3, 10.0)],
            ..Scene::default()
        };
        run(&mut m, &scene, 30, |m| m.pos = [0.5, 64.0, 0.5]);
        run(&mut m, &scene, 400, |m| {
            m.pos = [0.5, 64.0, 0.5];
            assert_eq!(m.target, Some(3));
        });
    }

    /// `ANGRY_AT`: пиглин помнит обидчика и за стеной, но 600 тиков, а игрок в
    /// золоте после этого снова в безопасности.
    #[test]
    fn piglin_and_brute_hold_anger_for_thirty_seconds() {
        for species in [Species::Piglin, Species::PiglinBrute] {
            let mut m = mob(species);
            let scene = Scene {
                crowd: vec![someone(Species::WitherSkeleton, 9, 9.0)],
                ..Scene::default()
            };
            m.last_hurt_by = Some((9, 0));
            let (mut held, mut called) = (0, false);
            run(&mut m, &scene, 660, |m| {
                held += u32::from(m.target == Some(9));
                m.pos = [0.5, 64.0, 0.5];
                called |= m.out.drain(..).any(|o| o == Out::PiglinHunt { target: 9 });
            });
            assert!(called, "{species:?} не позвал своих");
            assert!((599..=601).contains(&held), "{species:?} помнил {held}");
        }
    }

    /// `babySometimesRideBabyHoglin`: через 10–40 секунд подходит вплотную,
    /// садится, а через 10–30 секунд слезает.
    #[test]
    fn baby_piglin_rides_a_baby_hoglin() {
        let mut m = mob(Species::Piglin);
        m.age = -24_000;
        let mut pony = someone(Species::Hoglin, 2, 5.0);
        pony.baby = true;
        let scene = Scene {
            crowd: vec![pony],
            ..Scene::default()
        };
        let (mut tick, mut up, mut down) = (0, None, None);
        run(&mut m, &scene, 1700, |m| {
            tick += 1;
            // Не даём уйти гулять, пока не решил оседлать.
            if m.mood.ride.is_none() {
                m.pos = [0.5, 64.0, 0.5];
            }
            for o in m.out.drain(..) {
                match o {
                    Out::Climb(2) if up.is_none() => {
                        up = Some(tick);
                        m.passenger = true;
                        m.mood.saddle = Some(Saddle {
                            kin: true,
                            off: false,
                        });
                    }
                    Out::StepOff if down.is_none() => {
                        down = Some(tick);
                        m.passenger = false;
                        m.mood.saddle = None;
                    }
                    _ => {}
                }
            }
        });
        let (up, down) = (up.expect("не сел"), down.expect("не слез"));
        assert!((200..=950).contains(&up), "сел на {up}");
        assert!((100..=600).contains(&(down - up)), "ехал {}", down - up);
        // Скакуна ранили — слезает сразу.
        m.mood.act = Act::Ride;
        m.mood.ride = Some((2, m.tick_count + 500));
        m.mood.saddle = Some(Saddle {
            kin: true,
            off: true,
        });
        run(&mut m, &scene, 2, |_| {});
        assert!(m.out.contains(&Out::StepOff));
        assert_eq!(m.mood.ride, None);
    }
}
