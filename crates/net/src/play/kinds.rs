//! Виды состояний блоков по номеру — для горячих путей (`set_block`,
//! случайные и отложенные тики), где сравнение имён строк стоило дороже
//! самой работы. Таблица строится один раз из имён и свойств.
//!
//! Здесь же листва по `LeavesBlock`: `updateShape` ставит тик через 1,
//! `tick` пересчитывает `distance` по шести соседям, случайный тик есть
//! только у распадающейся (`distance` 7 без `persistent`).

use super::PlayPlan;
use crate::live::Event;
use chunkwake_units::own_unit;

/// Огонь и огонь душ.
pub(super) const FIRE: u16 = 1;
/// Любая кровать (`*_bed`).
pub(super) const BED: u16 = 1 << 1;
/// Блок со свойством `distance` листвы (`LeavesBlock.DISTANCE`).
pub(super) const LEAVES: u16 = 1 << 2;
/// `#prevents_nearby_leaf_decay`: для листвы на расстоянии 0.
pub(super) const LEAF_ANCHOR: u16 = 1 << 3;
/// Листва, которая распадается: `distance` 7 и `persistent=false`.
pub(super) const DECAYING: u16 = 1 << 4;
/// Окисляемая медь (`WeatheringCopper`).
pub(super) const WEATHERING: u16 = 1 << 5;
/// Лава.
pub(super) const LAVA: u16 = 1 << 6;
/// Воздух любого вида (`minecraft:air`, `cave_air`, `void_air`).
pub(super) const AIR: u16 = 1 << 7;
/// Строительные леса.
pub(super) const SCAFFOLD: u16 = 1 << 8;

/// `#washed_away_by_fluids`: блок, на место которого течёт жидкость.
pub(super) const WASHED: u16 = 1 << 9;

/// Полка (`ShelfBlock`).
pub(super) const SHELF: u16 = 1 << 10;

/// Что тик мобов спрашивает о состоянии блока: вид среды
/// (`environment::block_kind`), вода (`fluids::state_fluid`) и
/// `#edible_for_sheep`. Без таблицы каждый вопрос — сравнение строк.
#[derive(Clone, Copy, Default)]
pub(crate) struct MobCell {
    pub env: u16,
    pub water: bool,
    pub edible_sheep: bool,
    /// Под этим блоком трава не живёт (`SpreadingSnowyBlock.canStayAlive`):
    /// полная жидкость или форма, закрывающая свет всей нижней гранью.
    pub smothers: bool,
    /// Чем блок интересен целям мобов: биты [`cell_tags`].
    pub tags: u16,
}

/// Биты [`MobCell::tags`].
pub(crate) mod cell_tags {
    pub const WARM: u16 = 1;
    pub const SNIFFABLE: u16 = 1 << 1;
    pub const SAND: u16 = 1 << 2;
    pub const SILVERFISH: u16 = 1 << 3;
    pub const SWEET_BERRY: u16 = 1 << 4;
    pub const GLOW_BERRY: u16 = 1 << 5;
    pub const CARROT: u16 = 1 << 6;
    pub const AIR: u16 = 1 << 7;
    pub const PERCH: u16 = 1 << 8;
    pub const SNOW: u16 = 1 << 9;
    pub const REPLACEABLE: u16 = 1 << 10;
    pub const TURTLE_EGG: u16 = 1 << 11;
    pub const BAMBOO: u16 = 1 << 12;
}

/// `useShapeForLightOcclusion`: свет закрывает форма блока, а не он целиком.
fn shapes_light(name: &str) -> bool {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    name.ends_with("_slab")
        || name.ends_with("_stairs")
        || matches!(
            name,
            "snow"
                | "farmland"
                | "dirt_path"
                | "daylight_detector"
                | "enchanting_table"
                | "end_portal_frame"
                | "lectern"
                | "stonecutter"
                | "piston"
                | "sticky_piston"
                | "piston_head"
                | "sculk_sensor"
                | "calibrated_sculk_sensor"
                | "sculk_shrieker"
        )
}

#[own_unit]
impl PlayPlan {
    /// [`MobCell`] всех состояний.
    pub(super) fn mob_cells(&self) -> &[MobCell] {
        self.mob_cells.get_or_init(|| {
            let pl = &self.survival.placement;
            let edible = self.survival.block_tags.get("minecraft:edible_for_sheep");
            let tag = |name: &str| self.survival.block_tags.get(name);
            let (warm, sniffable, sand, logs) = (
                tag("minecraft:strider_warm_blocks"),
                tag("minecraft:sniffer_diggable_block"),
                tag("minecraft:sand"),
                tag("minecraft:logs"),
            );
            let tags = |state: u32| {
                use cell_tags::*;
                let name = self.state_name(state);
                let on = |yes: bool, bit: u16| if yes { bit } else { 0 };
                on(warm.is_some_and(|t| t.contains(name)), WARM)
                    | on(sniffable.is_some_and(|t| t.contains(name)), SNIFFABLE)
                    | on(sand.is_some_and(|t| t.contains(name)), SAND)
                    | on(
                        matches!(
                            name,
                            "minecraft:stone"
                                | "minecraft:cobblestone"
                                | "minecraft:stone_bricks"
                                | "minecraft:mossy_stone_bricks"
                                | "minecraft:cracked_stone_bricks"
                                | "minecraft:chiseled_stone_bricks"
                                | "minecraft:deepslate"
                        ),
                        SILVERFISH,
                    )
                    | on(name == "minecraft:sweet_berry_bush", SWEET_BERRY)
                    | on(
                        matches!(name, "minecraft:cave_vines" | "minecraft:cave_vines_plant")
                            && pl.prop(state, "berries") == Some("true"),
                        GLOW_BERRY,
                    )
                    | on(name == "minecraft:carrots", CARROT)
                    | on(name.ends_with(":air"), AIR)
                    | on(
                        logs.is_some_and(|t| t.contains(name)) || name.ends_with("_leaves"),
                        PERCH,
                    )
                    | on(name == "minecraft:snow", SNOW)
                    | on(pl.support.replaceable(pl, state), REPLACEABLE)
                    | on(name == "minecraft:turtle_egg", TURTLE_EGG)
                    | on(name == "minecraft:bamboo", BAMBOO)
            };
            (0..self.survival.block_names.len() as u32)
                .map(|state| {
                    let fluid = crate::fluids::state_fluid(pl, state);
                    MobCell {
                        env: self.environment_kind_of(state),
                        water: fluid.is_some_and(|f| f.kind == crate::fluids::Kind::Water),
                        edible_sheep: edible.is_some_and(|t| t.contains(self.state_name(state))),
                        smothers: fluid.is_some_and(|f| f.amount >= 8)
                            || shapes_light(self.state_name(state))
                                && pl.sturdy(state, 0)
                                && pl.prop(state, "layers") != Some("1"),
                        tags: tags(state),
                    }
                })
                .collect()
        })
    }

    /// [`crate::mobs::Surface`] всех состояний.
    pub(super) fn surfaces(&self) -> &[crate::mobs::Surface] {
        use crate::mobs::{Grip, Surface};
        self.surfaces.get_or_init(|| {
            let physics = self.survival.physics.as_deref();
            (0..self.survival.block_names.len() as u32)
                .map(|state| {
                    let name = self.state_name(state);
                    let of = |list: Option<&Vec<f32>>, plain: f32| {
                        list.and_then(|l| l.get(state as usize))
                            .copied()
                            .unwrap_or(plain)
                    };
                    let drag = || self.survival.placement.prop(state, "drag") == Some("true");
                    Surface {
                        friction: of(physics.map(|p| &p.friction), 0.6),
                        speed: of(physics.map(|p| &p.speed), 1.0),
                        bounce: match name {
                            "minecraft:slime_block" => 1.0,
                            _ if name.ends_with("_bed") => 0.75,
                            _ => 0.0,
                        },
                        fall: if matches!(name, "minecraft:pointed_dripstone" | "minecraft:icicle")
                            && self.survival.placement.prop(state, "vertical_direction")
                                == Some("up")
                            && self.survival.placement.prop(state, "thickness") == Some("tip")
                        {
                            crate::mobs::Landing::SPIKE
                        } else {
                            super::players::landing_on(name)
                        },
                        grip: match name {
                            "minecraft:cobweb" => Grip::Web,
                            "minecraft:sweet_berry_bush" => Grip::Berries,
                            "minecraft:powder_snow" => Grip::Snow,
                            "minecraft:honey_block" => Grip::Honey,
                            "minecraft:slime_block" => Grip::Slime,
                            "minecraft:bubble_column" => Grip::Bubbles { drag: drag() },
                            _ => Grip::None,
                        },
                    }
                })
                .collect()
        })
    }

    pub(super) fn surface(&self, state: Option<u32>) -> crate::mobs::Surface {
        state
            .and_then(|s| self.surfaces().get(s as usize))
            .copied()
            .unwrap_or(crate::mobs::Surface::PLAIN)
    }

    /// Флаги видов всех состояний.
    pub(super) fn kinds(&self) -> &[u16] {
        self.state_kinds.get_or_init(|| {
            let pl = &self.survival.placement;
            let anchors = self
                .survival
                .block_tags
                .get("minecraft:prevents_nearby_leaf_decay")
                .or_else(|| self.survival.block_tags.get("minecraft:logs"));
            let washed = self
                .survival
                .block_tags
                .get("minecraft:washed_away_by_fluids");
            (0..self.survival.block_names.len() as u32)
                .map(|state| {
                    let name = self.state_name(state);
                    let mut k = 0;
                    if washed.is_some_and(|set| set.contains(name)) {
                        k |= WASHED;
                    }
                    if crate::fire::is_fire(name) {
                        k |= FIRE;
                    }
                    if name.ends_with("_bed") {
                        k |= BED;
                    }
                    if name.ends_with("_leaves") && pl.prop(state, "distance").is_some() {
                        k |= LEAVES;
                        if pl.prop(state, "distance") == Some("7")
                            && pl.prop(state, "persistent") == Some("false")
                        {
                            k |= DECAYING;
                        }
                    }
                    if anchors.is_some_and(|set| set.contains(name)) {
                        k |= LEAF_ANCHOR;
                    }
                    if self.survival.transforms.weathering.contains_key(name) {
                        k |= WEATHERING;
                    }
                    if name.ends_with("_shelf") {
                        k |= SHELF;
                    }
                    if name == "minecraft:lava" {
                        k |= LAVA;
                    }
                    if name.ends_with(":air") {
                        k |= AIR;
                    }
                    if name == "minecraft:scaffolding" {
                        k |= SCAFFOLD;
                    }
                    k
                })
                .collect()
        })
    }

    /// Есть ли у состояния хоть один из флагов `f`.
    #[inline]
    pub(super) fn is_kind(&self, state: u32, f: u16) -> bool {
        self.kinds().get(state as usize).is_some_and(|k| k & f != 0)
    }

    /// `LeavesBlock.getDistanceAt`: якорь — 0, листва — своё `distance`, прочее — 7.
    fn leaf_distance_of(&self, state: u32) -> u8 {
        if self.is_kind(state, LEAF_ANCHOR) {
            return 0;
        }
        if self.is_kind(state, LEAVES) {
            return self
                .survival
                .placement
                .prop(state, "distance")
                .and_then(|d| d.parse().ok())
                .unwrap_or(7);
        }
        7
    }

    /// `LeavesBlock.updateShape` у листвы `leaves` рядом со сменившимся
    /// блоком `changed`: тик через 1, если расстояние могло поменяться.
    pub(super) fn leaves_shape(&self, leaves_pos: [i32; 3], leaves: u32, changed: u32) {
        let i = self.leaf_distance_of(changed) + 1;
        if i != 1 || self.leaf_distance_of(leaves) != i {
            self.schedule(leaves_pos, 1);
        }
    }

    /// `LeavesBlock.tick`: `distance` = min по шести соседям + 1 (до 7).
    pub(super) fn leaves_tick(&self, pos: [i32; 3], state: u32) {
        let mut d = 7u8;
        for dir in 0..6 {
            let n = crate::redstone::step(pos, dir);
            let s = self.block(n).unwrap_or(0);
            d = d.min(self.leaf_distance_of(s) + 1);
            if d == 1 {
                break;
            }
        }
        if let Some(next) = self
            .survival
            .placement
            .with_prop(state, "distance", &d.to_string())
            && next != state
        {
            self.set_block(pos, next);
        }
    }

    /// `ScaffoldingBlockItem.updatePlacementContext`: леса по лесам
    /// наращиваются вверх, а клик по верху тянет их туда, куда смотрит игрок;
    /// вприсядку — в сторону грани. `None` — ставить некуда.
    pub(super) fn scaffolding_target(
        &self,
        clicked: [i32; 3],
        face: i32,
        yaw: f32,
        sneaking: bool,
    ) -> Option<[i32; 3]> {
        let dir = if sneaking {
            face.clamp(0, 5) as usize
        } else if face == 1 {
            // `Direction.fromYRot`: юг, запад, север, восток.
            [3, 4, 2, 5][((yaw / 90.0 + 0.5).floor() as i32 & 3) as usize]
        } else {
            1
        };
        let pl = &self.survival.placement;
        let mut at = crate::redstone::step(clicked, dir);
        let mut across = 0;
        while across < 7 {
            let here = self.block(at)?;
            if !self.is_kind(here, SCAFFOLD) {
                let fluid = crate::fluids::fluid_of(self.state_name(here), None).is_some();
                let free = here == super::AIR || fluid || pl.support.replaceable(pl, here);
                return free.then_some(at);
            }
            at = crate::redstone::step(at, dir);
            across += i32::from(dir >= 2);
        }
        None
    }

    /// `ScaffoldingBlock.getDistance`: сколько блоков лесов до опоры, 7 — её нет.
    pub(super) fn scaffolding_distance(&self, pos: [i32; 3]) -> u8 {
        let pl = &self.survival.placement;
        let of = |s: u32| {
            pl.prop(s, "distance")
                .and_then(|d| d.parse().ok())
                .unwrap_or(7u8)
        };
        let below = self.block(crate::redstone::step(pos, 0)).unwrap_or(0);
        let mut d = 7;
        if self.is_kind(below, SCAFFOLD) {
            d = of(below);
        } else if pl.sturdy(below, 1) {
            return 0;
        }
        for dir in 2..6 {
            let n = self.block(crate::redstone::step(pos, dir)).unwrap_or(0);
            if self.is_kind(n, SCAFFOLD) {
                d = d.min(of(n) + 1);
            }
        }
        d
    }

    /// Состояние лесов в `pos` на расстоянии `distance` от опоры.
    pub(super) fn scaffolding_state(&self, pos: [i32; 3], state: u32, distance: u8) -> u32 {
        let pl = &self.survival.placement;
        let below = self.block(crate::redstone::step(pos, 0)).unwrap_or(0);
        let bottom = distance > 0 && !self.is_kind(below, SCAFFOLD);
        pl.with_prop(state, "distance", &distance.to_string())
            .and_then(|s| pl.with_prop(s, "bottom", if bottom { "true" } else { "false" }))
            .unwrap_or(state)
    }

    /// `ScaffoldingBlock.tick`: леса без опоры ломаются, а поставленные без
    /// неё сразу — падают.
    pub(super) fn scaffolding_tick(&self, pos: [i32; 3], state: u32) {
        let distance = self.scaffolding_distance(pos);
        let next = self.scaffolding_state(pos, state, distance);
        if distance < 7 {
            if next != state {
                self.set_block(pos, next);
                self.wake_near(pos);
            }
        } else if self.survival.placement.prop(state, "distance") == Some("7") {
            self.drop_block(pos, next, None);
        } else {
            self.pop_block(pos, state);
            self.wake_near(pos);
        }
    }

    /// `LeavesBlock.randomTick`: распадающаяся листва роняет добычу и
    /// исчезает (`removeBlock` — без частиц разрушения).
    pub(super) fn leaves_decay(&self, pos: [i32; 3], state: u32) {
        // `LeavesDecayEvent` (CraftBukkit в `LeavesBlock.randomTick`).
        if self
            .sync_event(Event::LeavesDecay, || {
                format!("{} {} {}", pos[0], pos[1], pos[2])
            })
            .is_some_and(|r| r.trim() == "c")
        {
            return;
        }
        self.set_block(pos, 0);
        // `removeBlock` будит соседей: снег и лианы на листве осыпаются.
        self.wake_near(pos);
        for st in self.block_loot(state, None, None) {
            self.pop_resource(pos, st);
        }
    }
}
