//! Заклинания разбойников и дальний бой (`SpellcasterUseSpellGoal`,
//! `RangedAttackGoal`).

use super::*;

/// `SpellcasterIllager.IllagerSpell`: номер уходит клиенту.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SpellKind {
    SummonVex = 1,
    Fangs = 2,
    Wololo = 3,
    Disappear = 4,
    Blindness = 5,
}

/// `SpellcasterIllager.SpellcasterUseSpellGoal`.
#[derive(Clone, Debug, PartialEq)]
pub struct Spell {
    pub kind: SpellKind,
    /// `attackWarmupDelay`.
    warmup: i32,
    /// `nextAttackTickCount`.
    next: u32,
    /// Кого заколдовывает: овца эвокера или прошлая цель слепоты.
    on: Option<u128>,
}

/// Клык эвокера: место, поворот и задержка появления.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fang {
    pub x: f64,
    pub z: f64,
    pub angle: f32,
    pub warmup: u16,
}

/// `EvokerAttackSpellGoal.performSpellCasting`: ближе трёх блоков — кольца
/// из 5 и 8 клыков, дальше — 16 клыков в линию.
pub fn evoker_fangs(caster: [f64; 3], target: [f64; 3]) -> Vec<Fang> {
    use std::f32::consts::PI;
    let angle = (target[2] - caster[2]).atan2(target[0] - caster[0]) as f32;
    let at = |angle: f32, reach: f64, turn: f32, warmup| Fang {
        x: caster[0] + f64::from(chunkwake_worldgen::carver::cos(f64::from(angle))) * reach,
        z: caster[2] + f64::from(chunkwake_worldgen::carver::sin(f64::from(angle))) * reach,
        angle: turn,
        warmup,
    };
    if dist2(caster, target) < 9.0 {
        let near = (0..5).map(|i| angle + i as f32 * PI * 0.4);
        let far = (0..8).map(|i| angle + i as f32 * PI * 2.0 / 8.0 + PI * 2.0 / 5.0);
        near.map(|a| at(a, 1.5, a, 0))
            .chain(far.map(|a| at(a, 2.5, a, 3)))
            .collect()
    } else {
        (0..16)
            .map(|i| at(angle, 1.25 * f64::from(i + 1), angle, i as u16))
            .collect()
    }
}

#[chunkwake_units::own_unit]
impl Spell {
    pub fn new(kind: SpellKind) -> Self {
        Self {
            kind,
            warmup: 0,
            next: 0,
            on: None,
        }
    }

    /// `getCastingTime` и `getCastingInterval`.
    fn times(kind: SpellKind) -> (u32, u32) {
        match kind {
            SpellKind::SummonVex => (100, 340),
            SpellKind::Fangs => (40, 100),
            SpellKind::Wololo => (60, 140),
            SpellKind::Disappear => (20, 340),
            SpellKind::Blindness => (20, 180),
        }
    }

    pub(super) fn key(&self) -> &'static str {
        match self.kind {
            SpellKind::SummonVex => "evoker_summon_spell",
            SpellKind::Fangs => "evoker_attack_spell",
            SpellKind::Wololo => "evoker_wololo_spell",
            SpellKind::Disappear => "illusioner_mirror_spell",
            SpellKind::Blindness => "illusioner_blindness_spell",
        }
    }

    pub(super) fn can_use(&mut self, m: &Mob, c: &mut Ctx) -> bool {
        if m.spell_cast > 0 || m.tick_count < self.next {
            return false;
        }
        if self.kind == SpellKind::Wololo {
            if m.target.is_some() || !c.s.mob_griefing {
                return false;
            }
            let sheep: Vec<u128> =
                c.s.crowd
                    .iter()
                    .filter(|p| {
                        p.kind == PreyKind::BlueSheep
                            && dist2(p.pos, m.pos) <= 256.0
                            && (p.pos[1] - m.pos[1]).abs() <= 4.0 + m.size().1
                            && c.sees(m, p)
                    })
                    .map(|p| p.uuid)
                    .collect();
            self.on = (!sheep.is_empty()).then(|| sheep[c.next_int(sheep.len() as i32) as usize]);
            return self.on.is_some();
        }
        let Some(target) = m.target.filter(|&t| target_prey(m, c, t).is_some()) else {
            return false;
        };
        match self.kind {
            SpellKind::SummonVex => {
                let vexes =
                    c.s.crowd
                        .iter()
                        .filter(|p| p.species == Some(Species::Vex) && dist2(p.pos, m.pos) <= 256.0)
                        .count() as i32;
                c.next_int(8) + 1 > vexes
            }
            SpellKind::Disappear => !m.hidden,
            SpellKind::Blindness => self.on != Some(target) && c.s.difficulty == 3,
            _ => true,
        }
    }

    pub(super) fn can_continue(&self, m: &Mob, c: &Ctx) -> bool {
        let on = if self.kind == SpellKind::Wololo {
            self.on.is_some()
        } else {
            m.target.is_some_and(|t| target_prey(m, c, t).is_some())
        };
        on && self.warmup > 0
    }

    pub(super) fn start(&mut self, m: &mut Mob) {
        let (casting, interval) = Self::times(self.kind);
        self.warmup = reduced(if self.kind == SpellKind::Wololo {
            40
        } else {
            20
        });
        m.spell_cast = casting;
        self.next = m.tick_count + interval;
        m.evoker_spell = self.kind as u8;
        m.out.push(Out::Say(match self.kind {
            SpellKind::SummonVex => "minecraft:entity.evoker.prepare_summon",
            SpellKind::Fangs => "minecraft:entity.evoker.prepare_attack",
            SpellKind::Wololo => "minecraft:entity.evoker.prepare_wololo",
            SpellKind::Disappear => "minecraft:entity.illusioner.prepare_mirror",
            SpellKind::Blindness => "minecraft:entity.illusioner.prepare_blindness",
        }));
        if self.kind == SpellKind::Blindness {
            self.on = m.target;
        }
    }

    pub(super) fn stop(&mut self) {
        if self.kind == SpellKind::Wololo {
            self.on = None;
        }
    }

    pub(super) fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        self.warmup -= 1;
        if self.warmup != 0 {
            return;
        }
        match self.kind {
            SpellKind::SummonVex => {
                let feet = m.pos.map(|v| v.floor() as i32);
                for _ in 0..3 {
                    let (x, z) = (c.next_int(5) - 2, c.next_int(5) - 2);
                    let at = [feet[0] + x, feet[1] + 1, feet[2] + z];
                    let life = 20 * (30 + c.next_int(90));
                    m.out.push(Out::SummonVex { at, life });
                }
            }
            SpellKind::Fangs => {
                if let Some(p) = m.target.and_then(|t| target_prey(m, c, t)) {
                    let low = p.pos[1].min(m.pos[1]);
                    let high = p.pos[1].max(m.pos[1]) + 1.0;
                    for fang in evoker_fangs(m.pos, p.pos) {
                        m.out.push(Out::EvokerFang { fang, low, high });
                    }
                }
            }
            SpellKind::Wololo => {
                if let Some(target) = self.on {
                    m.out.push(Out::EvokerWololo { target });
                }
            }
            SpellKind::Disappear => m.out.push(Out::IllusionerMirror),
            SpellKind::Blindness => {
                if let Some(target) = m.target {
                    m.out.push(Out::IllusionerBlindness { target });
                }
            }
        }
        m.out.push(Out::Say(if m.species == Species::Evoker {
            "minecraft:entity.evoker.cast_spell"
        } else {
            "minecraft:entity.illusioner.cast_spell"
        }));
    }
}

/// `RangedAttackGoal`: ведьма и снежный голем. Чем стрелять, решает вид.
#[derive(Clone, Debug, PartialEq)]
pub struct Lob {
    speed: f64,
    interval: i32,
    radius: f64,
    attack: i32,
    seen: i32,
    target: Option<u128>,
}

#[chunkwake_units::own_unit]
impl Lob {
    pub fn new(speed: f64, interval: i32, radius: f64) -> Self {
        Self {
            speed,
            interval,
            radius,
            attack: -1,
            seen: 0,
            target: None,
        }
    }

    pub(super) fn can_use(&mut self, m: &Mob, c: &Ctx) -> bool {
        let live = m.target.filter(|&t| c.anyone(t).is_some());
        if live.is_some() {
            self.target = live;
        }
        live.is_some()
    }

    pub(super) fn can_continue(&mut self, m: &Mob, c: &Ctx) -> bool {
        self.can_use(m, c) || self.target.is_some_and(|t| c.anyone(t).is_some()) && !m.nav.is_done()
    }

    pub(super) fn stop(&mut self) {
        self.target = None;
        self.seen = 0;
        self.attack = -1;
    }

    pub(super) fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        let Some(p) = self.target.and_then(|t| c.anyone(t)) else {
            return;
        };
        let d2 = dist2(m.pos, p.pos);
        let see = c.sees(m, &p);
        self.seen = if see { self.seen + 1 } else { 0 };
        if d2 <= self.radius * self.radius && self.seen >= 5 {
            m.nav.stop();
        } else {
            move_to(m, c, p.pos, 1, self.speed);
        }
        m.look_ctl.set(p.eye(), 30.0, 30.0);
        self.attack -= 1;
        if self.attack == 0 {
            if !see {
                return;
            }
            m.out.push(if m.species == Species::Witch {
                Out::WitchAttack { target: p.uuid }
            } else {
                Out::Snowball { target: p.uuid }
            });
            self.attack = self.interval;
        } else if self.attack < 0 {
            self.attack = self.interval;
        }
    }
}
