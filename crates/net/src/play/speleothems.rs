//! Капельник, серный шип и сосулька (`SpeleothemBlock`): рост, капли в котёл,
//! таяние сосулек.

use super::*;
use chunkwake_units::own_unit;

/// Чем вид отличается от остальных.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kind {
    name: &'static str,
    /// `blockToGrowOn`: на чём висит растущий сталактит.
    root: &'static str,
    /// `getMaxGrowthLength`.
    longest: i32,
    /// `getStalactiteLandingSound`.
    landing: i32,
}

const KINDS: [Kind; 3] = [
    Kind {
        name: "minecraft:pointed_dripstone",
        root: "minecraft:dripstone_block",
        longest: 7,
        landing: 1045,
    },
    Kind {
        name: "minecraft:sulfur_spike",
        root: "minecraft:sulfur",
        longest: 2,
        landing: 1052,
    },
    Kind {
        name: "minecraft:icicle",
        root: "minecraft:packed_ice",
        longest: 4,
        landing: 1055,
    },
];

/// Шанс роста за случайный тик.
const GROWTH: f32 = 0.011_377_778;
/// Дальше столько клеток капля не ищет ни корень, ни котёл.
const DRIP_REACH: i32 = 11;
const WATER_DRIP: f32 = 0.175_781_25;
const LAVA_DRIP: f32 = 0.058_593_75;

/// Жидкость над корнем сталактита.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drip {
    Water,
    Lava,
}

fn kind_of(name: &str) -> Option<Kind> {
    KINDS.into_iter().find(|k| k.name == name)
}

/// Событие, с которым упавший сталактит разбивается (`onBrokenAfterFall`).
pub(super) fn landing_event(name: &str) -> Option<i32> {
    kind_of(name).map(|k| k.landing)
}

fn up(p: [i32; 3]) -> [i32; 3] {
    [p[0], p[1] + 1, p[2]]
}

fn down(p: [i32; 3]) -> [i32; 3] {
    [p[0], p[1] - 1, p[2]]
}

#[own_unit]
impl PlayPlan {
    /// Случайный тик; `false` — блок не отсюда.
    pub(super) fn tick_speleothem(&self, pos: [i32; 3], state: u32) -> bool {
        let Some(kind) = kind_of(self.state_name(state)) else {
            return false;
        };
        if kind.name == "minecraft:icicle" {
            if !self.speleothem_root(pos, state) && self.icicle_melts(pos) {
                self.melt_icicle(pos, state);
                return true;
            }
        } else if kind.name == "minecraft:pointed_dripstone" {
            self.drip(pos, state, rand::random());
        }
        if rand::random::<f32>() < GROWTH && self.stalactite_root(pos, state) {
            self.grow_speleothem(kind, pos, state, rand::random());
        }
        true
    }

    fn hangs(&self, state: u32) -> bool {
        let pl = &self.survival.placement;
        pl.support.is_speleothem(state) && pl.prop(state, "vertical_direction") == Some("down")
    }

    /// `isTip(state, false)` в сторону `dir`.
    fn bare_tip(&self, kind: Kind, state: u32, dir: &str) -> bool {
        let pl = &self.survival.placement;
        self.state_name(state) == kind.name
            && pl.prop(state, "thickness") == Some("tip")
            && pl.prop(state, "vertical_direction") == Some(dir)
    }

    /// `isStalactiteStartPos`: верхнее звено сталактита.
    fn stalactite_root(&self, pos: [i32; 3], state: u32) -> bool {
        self.hangs(state)
            && self
                .block(up(pos))
                .is_none_or(|s| self.state_name(s) != self.state_name(state))
    }

    /// `IcicleBlock.isStartPos`: звено у опоры, с любой стороны.
    fn speleothem_root(&self, pos: [i32; 3], state: u32) -> bool {
        let root = if self.hangs(state) {
            up(pos)
        } else {
            down(pos)
        };
        self.block(root)
            .is_none_or(|s| self.state_name(s) != self.state_name(state))
    }

    /// `IcicleBlock.wouldMelt`: жаркое измерение, свет ярче 4 или магма под
    /// сосулькой не дальше двух клеток.
    fn icicle_melts(&self, pos: [i32; 3]) -> bool {
        let hot = |p: [i32; 3]| {
            self.block(p).is_some_and(|s| {
                self.survival
                    .block_tags
                    .get("minecraft:melts_icicle_above")
                    .is_some_and(|t| t.contains(self.state_name(s)))
            })
        };
        self.active_dim() == Dimension::Nether
            || self.with_world(|w| w.block_light_at(pos).unwrap_or(0)) > 4
            || hot(down(pos))
            || hot(down(down(pos)))
    }

    /// Стоящая сосулька и кончик над пустотой ломаются, остальное падает.
    fn melt_icicle(&self, pos: [i32; 3], state: u32) {
        let pl = &self.survival.placement;
        let tip = matches!(pl.prop(state, "thickness"), Some("tip" | "tip_merge"));
        let open = self
            .block(down(pos))
            .is_some_and(|s| self.state_name(s).ends_with("air"));
        if !self.hangs(state) || (tip && open) {
            self.pop_block(pos, state);
            self.wake_near(pos);
        } else {
            self.drop_stalactite(pos);
        }
    }

    /// `growStalactiteOrStalagmiteIfPossible`; `upward` — какое из двух
    /// направлений выпало.
    fn grow_speleothem(&self, kind: Kind, pos: [i32; 3], state: u32, upward: bool) {
        let above = self.block(up(pos));
        if above.is_none_or(|s| self.state_name(s) != kind.root) {
            return;
        }
        let icicle = kind.name == "minecraft:icicle";
        if icicle && self.icicle_melts(pos) {
            return;
        }
        // `PointedDripstoneBlock.canGrow`: над корнем стоячая вода.
        if kind.name == "minecraft:pointed_dripstone"
            && !self
                .block(up(up(pos)))
                .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
                .is_some_and(|f| f.kind == crate::fluids::Kind::Water && f.source)
        {
            return;
        }
        let Some(tip) = self.stalactite_tip(kind, pos, state, kind.longest) else {
            return;
        };
        let wet = self
            .block(tip)
            .is_none_or(|s| self.survival.placement.prop(s, "waterlogged") == Some("true"));
        if wet || !self.tip_can_grow(kind, tip, "down") {
            return;
        }
        // Сосулька растёт только вниз (`ONLY_GROW_STALACTITES`).
        if upward && !icicle {
            self.grow_stalagmite_below(kind, tip);
        } else {
            self.extend_speleothem(kind, tip, "down");
        }
    }

    /// `findTip` вниз от `pos`: не дальше `reach` звеньев.
    fn stalactite_tip(
        &self,
        kind: Kind,
        pos: [i32; 3],
        state: u32,
        reach: i32,
    ) -> Option<[i32; 3]> {
        let mut at = pos;
        let mut state = state;
        for _ in 0..reach {
            if self.state_name(state) == kind.name
                && self.survival.placement.prop(state, "thickness") == Some("tip")
            {
                return Some(at);
            }
            if self.state_name(state) != kind.name || !self.hangs(state) {
                return None;
            }
            at = down(at);
            state = self.block(at)?;
        }
        None
    }

    /// `canTipGrow`: впереди воздух или встречный кончик, жидкость мешает.
    fn tip_can_grow(&self, kind: Kind, tip: [i32; 3], dir: &str) -> bool {
        let (next, back) = if dir == "down" {
            (down(tip), "up")
        } else {
            (up(tip), "down")
        };
        self.block(next).is_some_and(|s| {
            crate::fluids::state_fluid(&self.survival.placement, s).is_none()
                && (self.state_name(s).ends_with("air") || self.bare_tip(kind, s, back))
        })
    }

    /// `SpeleothemBlock.grow`: новый кончик или стык с встречным.
    fn extend_speleothem(&self, kind: Kind, from: [i32; 3], dir: &str) {
        let (at, back) = if dir == "down" {
            (down(from), "up")
        } else {
            (up(from), "down")
        };
        let Some(there) = self.block(at) else { return };
        let merges = kind.name != "minecraft:icicle";
        if merges && self.bare_tip(kind, there, back) {
            let (top, bottom) = if back == "up" {
                (up(at), at)
            } else {
                (at, down(at))
            };
            self.put_speleothem(kind, top, "down", "tip_merge", from);
            self.put_speleothem(kind, bottom, "up", "tip_merge", from);
        } else if self.state_name(there).ends_with("air")
            || self.state_name(there) == "minecraft:water"
        {
            self.put_speleothem(kind, at, dir, "tip", from);
        }
    }

    fn put_speleothem(&self, kind: Kind, at: [i32; 3], dir: &str, thick: &str, from: [i32; 3]) {
        let pl = &self.survival.placement;
        let wet = self
            .block(at)
            .and_then(|s| crate::fluids::state_fluid(pl, s))
            .is_some_and(|f| f.kind == crate::fluids::Kind::Water && f.source);
        let state = self
            .survival
            .block_defaults
            .get(kind.name)
            .and_then(|&s| pl.with_prop(s, "vertical_direction", dir))
            .and_then(|s| pl.with_prop(s, "thickness", thick))
            .and_then(|s| pl.with_prop(s, "waterlogged", if wet { "true" } else { "false" }));
        if let Some(state) = state
            && self.spread_block(at, state, from)
        {
            self.wake_near(at);
        }
    }

    /// `growStalagmiteBelow`: до десяти клеток вниз от кончика.
    fn grow_stalagmite_below(&self, kind: Kind, tip: [i32; 3]) {
        let pl = &self.survival.placement;
        let mut at = tip;
        for _ in 0..10 {
            at = down(at);
            let Some(state) = self.block(at) else { return };
            if crate::fluids::state_fluid(pl, state).is_some() {
                return;
            }
            if self.bare_tip(kind, state, "up") && self.tip_can_grow(kind, at, "up") {
                self.extend_speleothem(kind, at, "up");
                return;
            }
            let Some(base) = self.block(down(at)) else {
                return;
            };
            let holds = pl.sturdy(base, 1)
                || self.state_name(base) == kind.name
                    && pl.prop(base, "vertical_direction") == Some("up");
            let flooded = crate::fluids::state_fluid(pl, base)
                .is_some_and(|f| f.kind == crate::fluids::Kind::Water);
            if holds && !flooded {
                self.extend_speleothem(kind, down(at), "up");
                return;
            }
            if kind.name == "minecraft:pointed_dripstone" && !self.drips_through(at, state) {
                return;
            }
        }
    }

    /// `canDripThrough`: капля шириной 4 пикселя проходит мимо формы блока.
    fn drips_through(&self, at: [i32; 3], state: u32) -> bool {
        const LOW: f64 = 6.0 / 16.0;
        const HIGH: f64 = 10.0 / 16.0;
        if self.state_name(state).ends_with("air") {
            return true;
        }
        crate::fluids::state_fluid(&self.survival.placement, state).is_none()
            && !self
                .shape_at(Some(state), at)
                .iter()
                .any(|b| b[0] < HIGH && b[3] > LOW && b[2] < HIGH && b[5] > LOW)
    }

    /// `getFluidAboveStalactite` от верхнего звена: чем капает и откуда.
    /// Грязь над корнем капает водой.
    fn drip_source(&self, root: [i32; 3]) -> Option<(Drip, [i32; 3], bool)> {
        let at = up(up(root));
        let state = self.block(at)?;
        if self.state_name(state) == "minecraft:mud" && self.active_dim() != Dimension::Nether {
            return Some((Drip::Water, at, true));
        }
        let fluid = crate::fluids::state_fluid(&self.survival.placement, state)?;
        if !fluid.source {
            return None;
        }
        let drip = match fluid.kind {
            crate::fluids::Kind::Water => Drip::Water,
            crate::fluids::Kind::Lava => Drip::Lava,
        };
        Some((drip, at, false))
    }

    /// `maybeTransferFluid`: сушит грязь в глину или шлёт каплю в котёл.
    fn drip(&self, pos: [i32; 3], state: u32, roll: f32) {
        if roll > WATER_DRIP || !self.stalactite_root(pos, state) {
            return;
        }
        let Some((drip, source, mud)) = self.drip_source(pos) else {
            return;
        };
        let chance = if drip == Drip::Water {
            WATER_DRIP
        } else {
            LAVA_DRIP
        };
        if roll >= chance {
            return;
        }
        let Some(tip) = self.stalactite_tip(KINDS[0], pos, state, DRIP_REACH) else {
            return;
        };
        if mud {
            if let Some(&clay) = self.survival.block_defaults.get("minecraft:clay")
                && self.form_block(source, clay)
            {
                self.wake_near(source);
                self.emit_vibration(source.map(|c| f64::from(c) + 0.5), "minecraft:block_change");
                self.block_level_event(1504, tip);
            }
            return;
        }
        let Some(cauldron) = self.cauldron_below(tip, drip) else {
            return;
        };
        self.block_level_event(1504, tip);
        self.schedule(cauldron, 50 + (tip[1] - cauldron[1]) as u64);
    }

    /// `findFillableCauldronBelowStalactiteTip`.
    fn cauldron_below(&self, tip: [i32; 3], drip: Drip) -> Option<[i32; 3]> {
        let mut at = tip;
        for _ in 1..DRIP_REACH {
            at = down(at);
            let state = self.block(at)?;
            // `canReceiveStalactiteDrip`: слоистый котёл с водой берёт и
            // полным, капля в него просто пропадёт.
            match self.state_name(state) {
                "minecraft:cauldron" => return Some(at),
                "minecraft:water_cauldron" if drip == Drip::Water => return Some(at),
                _ if !self.drips_through(at, state) => return None,
                _ => {}
            }
        }
        None
    }

    /// `AbstractCauldronBlock.tick`: капля долетела; `false` — не котёл.
    pub(super) fn cauldron_drip(&self, pos: [i32; 3], state: u32) -> bool {
        let name = self.state_name(state);
        if !matches!(name, "minecraft:cauldron" | "minecraft:water_cauldron") {
            return false;
        }
        let Some(drip) = self.drip_above(pos) else {
            return true;
        };
        let pl = &self.survival.placement;
        let defaults = &self.survival.block_defaults;
        let filled = match (name, drip) {
            ("minecraft:cauldron", Drip::Water) => {
                defaults.get("minecraft:water_cauldron").copied()
            }
            ("minecraft:cauldron", Drip::Lava) => defaults.get("minecraft:lava_cauldron").copied(),
            (_, Drip::Water) => match pl.prop(state, "level") {
                Some("1") => pl.with_prop(state, "level", "2"),
                Some("2") => pl.with_prop(state, "level", "3"),
                _ => None,
            },
            _ => None,
        };
        let Some(filled) = filled else { return true };
        // `CauldronLevelChangeEvent` с причиной `NATURAL_FILL`.
        let Some(filled) = self.cauldron_event(pos, filled, "NATURAL_FILL", || "-".to_owned())
        else {
            return true;
        };
        self.set_block(pos, filled);
        self.wake_near(pos);
        self.emit_vibration(pos.map(|c| f64::from(c) + 0.5), "minecraft:block_change");
        self.block_level_event(if drip == Drip::Water { 1047 } else { 1046 }, pos);
        true
    }

    /// `findStalactiteTipAboveCauldron` и `getCauldronFillFluidType`.
    fn drip_above(&self, cauldron: [i32; 3]) -> Option<Drip> {
        let mut at = cauldron;
        let mut tip = None;
        for _ in 1..DRIP_REACH {
            at = up(at);
            let state = self.block(at)?;
            let pl = &self.survival.placement;
            if self.bare_tip(KINDS[0], state, "down")
                && pl.prop(state, "waterlogged") != Some("true")
            {
                tip = Some(at);
                break;
            }
            if !self.drips_through(at, state) {
                return None;
            }
        }
        let mut root = tip?;
        for _ in 1..DRIP_REACH {
            let above = self.block(up(root))?;
            if self.state_name(above) != KINDS[0].name || !self.hangs(above) {
                return self.drip_source(root).map(|d| d.0);
            }
            root = up(root);
        }
        None
    }

    pub(super) fn block_level_event(&self, event: i32, pos: [i32; 3]) {
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, event, pos, 0, false),
        );
    }
}
