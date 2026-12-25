//! `FallingBlockEntity`: песок, гравий, наковальни, цементный порошок,
//! сталактиты и блоки, пущенные плагинами.

use super::*;
use world_events::xyz;

const GRAVITY: f64 = 0.04;
const DRAG: f64 = 0.98;
const LIFETIME: u32 = 600;
const SIZE: f64 = 0.98;
/// `EntityType.FALLING_BLOCK.updateInterval`: между пакетами падение
/// считает сам клиент.
const UPDATE_INTERVAL: u32 = 20;

/// Один падающий блок. `pos` — нижняя точка сущности.
#[derive(Clone, Copy, Debug)]
pub struct FallingBlock {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub state: u32,
    pub age: u32,
    /// `Entity.isNoGravity`.
    pub no_gravity: bool,
    pub fall: f64,
    /// `dropItem`: не нашёл места — выпал предметом.
    pub drop_item: bool,
    /// `cancelDrop`: разбивается без следа.
    pub cancel_drop: bool,
    /// `hurtEntities`, урон за блок падения и его предел.
    pub hurts: bool,
    pub hurt_per_block: f32,
    pub hurt_max: i32,
    pub auto_expire: bool,
}

#[chunkwake_units::own_unit]
impl FallingBlock {
    pub fn new(pos: [f64; 3], state: u32) -> Self {
        Self {
            pos,
            vel: [0.0; 3],
            state,
            age: 0,
            no_gravity: false,
            fall: 0.0,
            drop_item: true,
            cancel_drop: false,
            hurts: false,
            hurt_per_block: 0.0,
            hurt_max: 40,
            auto_expire: true,
        }
    }

    /// `readAdditionalSaveData`; отсутствующий ключ ничего не меняет.
    pub fn read_nbt(&mut self, n: &Compound) {
        let num = |k: &str| n.get(k).and_then(entities::tag_num);
        let flag = |k: &str, old: bool| num(k).map_or(old, |v| v != 0.0);
        self.age = num("Time").map_or(self.age, |v| v.max(0.0) as u32);
        self.drop_item = flag("DropItem", self.drop_item);
        self.cancel_drop = flag("CancelDrop", self.cancel_drop);
        self.hurts = flag("HurtEntities", self.hurts);
        self.hurt_per_block = num("FallHurtAmount").map_or(self.hurt_per_block, |v| v as f32);
        self.hurt_max = num("FallHurtMax").map_or(self.hurt_max, |v| v as i32);
        self.auto_expire = flag("Paper.AutoExpire", self.auto_expire);
    }
}

/// Чем закончился тик одного блока.
enum End {
    /// Упёрся в опору или (порошок) попал в воду: клетка и «в воде».
    Land([i32; 3], bool),
    /// Вышел срок: предмет вместо блока.
    Expire,
}

fn cell_of(p: [f64; 3]) -> [i32; 3] {
    p.map(|v| v.floor() as i32)
}

fn is_anvil(name: &str) -> bool {
    matches!(
        name,
        "minecraft:anvil" | "minecraft:chipped_anvil" | "minecraft:damaged_anvil"
    )
}

/// `minecraft:furnace[facing=north,lit=true]` → `{Name, Properties}`.
fn state_text_nbt(text: &str) -> Compound {
    let (name, props) = text
        .strip_suffix(']')
        .and_then(|t| t.split_once('['))
        .unwrap_or((text, ""));
    let mut out = Compound::new();
    out.insert("Name".into(), Tag::String(name.into()));
    let mut map = Compound::new();
    for (k, v) in props.split(',').filter_map(|p| p.split_once('=')) {
        map.insert(k.into(), Tag::String(v.into()));
    }
    if !map.is_empty() {
        out.insert("Properties".into(), Tag::Compound(map));
    }
    out
}

#[own_unit]
impl PlayPlan {
    /// `BlockState.CODEC`: `{Name, Properties}`.
    pub(super) fn state_from_nbt(&self, b: &Compound) -> Option<u32> {
        let name = b.get("Name")?.as_str()?;
        let props = b.get("Properties").and_then(Tag::as_compound);
        let props: Vec<String> = props
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some(format!("{k}={}", v.as_str()?)))
            .collect();
        self.parse_state(&if props.is_empty() {
            name.to_owned()
        } else {
            format!("{name}[{}]", props.join(","))
        })
    }

    pub(super) fn state_to_nbt(&self, state: u32) -> Compound {
        state_text_nbt(&self.state_string(state))
    }

    /// `World.spawnEntity(FALLING_BLOCK)` и `/summon`: блок из `BlockState`,
    /// иначе тот, что стоит в точке спавна (`CraftEntityTypes`), иначе песок.
    pub(super) fn summon_falling_block(
        &self,
        pos: [f64; 3],
        nbt: Option<&Compound>,
    ) -> Option<i32> {
        let given = nbt
            .and_then(|n| n.get("BlockState"))
            .and_then(Tag::as_compound)
            .and_then(|b| self.state_from_nbt(b));
        let state = given
            .or_else(|| {
                let s = self.block(cell_of(pos))?;
                (!self.is_kind(s, kinds::AIR)).then_some(s)
            })
            .or_else(|| self.survival.block_defaults.get("minecraft:sand").copied())?;
        let mut fb = FallingBlock::new(pos, state);
        if let Some(n) = nbt {
            fb.read_nbt(n);
            fb.vel = entities::nbt_motion(n);
            fb.no_gravity = n
                .get("NoGravity")
                .and_then(Tag::as_i64)
                .is_some_and(|v| v != 0);
        }
        Some(self.insert_falling(fb))
    }

    fn falling_entity_type(&self) -> i32 {
        self.survival
            .entity_types
            .get("minecraft:falling_block")
            .copied()
            .unwrap_or_default()
    }

    fn falling_packets(&self, id: i32, fb: &FallingBlock) -> Vec<Vec<u8>> {
        vec![play::add_entity_moving(
            self.ids.add_entity,
            id,
            Uuid::from_u128(id as u128),
            self.falling_entity_type(),
            fb.pos,
            fb.vel,
            0.0,
            0.0,
            fb.state as i32,
        )]
    }

    /// `World.spawnFallingBlock`: блок летит из `pos`, мир не меняется.
    pub(super) fn add_falling_block(&self, pos: [f64; 3], state: u32) -> i32 {
        self.insert_falling(FallingBlock::new(pos, state))
    }

    fn insert_falling(&self, fb: FallingBlock) -> i32 {
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        self.sim().falling_blocks.lock().unwrap().insert(id, fb);
        self.show_falling(id);
        id
    }

    fn show_falling(&self, id: i32) {
        let Some(fb) = self.sim().falling_blocks.lock().unwrap().get(&id).copied() else {
            return;
        };
        let range = self.tracking_range(self.falling_entity_type());
        self.mark_work();
        self.hub.spawn_tracked(
            Tracked {
                id,
                pos: fb.pos,
                range,
            },
            self.falling_packets(id, &fb),
        );
    }

    /// `FallingBlockEntity.fall`: блок в `pos` становится сущностью.
    /// `hurt` — урон за блок падения (сталактит); наковальня бьёт сама.
    pub(super) fn drop_block(&self, pos: [i32; 3], state: u32, hurt: Option<f32>) -> bool {
        let pl = &self.survival.placement;
        let remains = self.remains(state);
        let dry = pl.with_prop(state, "waterlogged", "false").unwrap_or(state);
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let mut fb = FallingBlock::new(
            [
                f64::from(pos[0]) + 0.5,
                f64::from(pos[1]),
                f64::from(pos[2]) + 0.5,
            ],
            dry,
        );
        let hurt = hurt.or_else(|| is_anvil(self.state_name(state)).then_some(2.0));
        if let Some(per) = hurt {
            fb.hurts = true;
            fb.hurt_per_block = per;
        }
        // Плагин видит сущность уже в событии, клиент — после него.
        self.sim().falling_blocks.lock().unwrap().insert(id, fb);
        if self.falling_change(id, pos, remains) {
            self.sim().falling_blocks.lock().unwrap().remove(&id);
            return false;
        }
        self.set_block(pos, remains);
        self.redstone_update(&crate::redstone::around(pos));
        self.show_falling(id);
        true
    }

    /// `EntityChangeBlockEvent` падающего блока; `true` — отменено.
    fn falling_change(&self, id: i32, pos: [i32; 3], new: u32) -> bool {
        self.wants(Event::EntityChangeBlock)
            && self.entity_cancelled(Event::EntityChangeBlock, || {
                format!(
                    "{} {}\n{}",
                    self.object_token(id, "minecraft:falling_block"),
                    xyz(pos),
                    self.state_string(new)
                )
            })
    }

    /// `SpeleothemBlock.spawnFallingStalactite`: весь сталактит вниз до
    /// кончика; бьёт только кончик.
    pub(super) fn drop_stalactite(&self, top: [i32; 3]) {
        let pl = &self.survival.placement;
        let mut p = top;
        while let Some(s) = self.block(p).filter(|s| {
            pl.support.is_speleothem(*s) && pl.prop(*s, "vertical_direction") == Some("down")
        }) {
            let tip = matches!(pl.prop(s, "thickness"), Some("tip" | "tip_merge"));
            let size = (1 + top[1] - p[1]).max(6);
            self.drop_block(p, s, tip.then_some(size as f32));
            if tip {
                break;
            }
            p[1] -= 1;
        }
    }

    /// Пакеты падающего блока для нового зрителя.
    pub(super) fn falling_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let blocks = self.sim().falling_blocks.lock().unwrap();
        let fb = blocks.get(&id)?;
        Some(self.falling_packets(id, fb))
    }

    /// `FallingBlockEntity.tick`.
    pub(super) fn tick_falling_blocks(&self) {
        if self.sim().falling_blocks.lock().unwrap().is_empty() {
            return;
        }
        let dim = self.active_dim();
        let min_y = self.min_y();
        let max_y = min_y + self.template().height() as i32 - 1;
        let pl = &self.survival.placement;
        let mut ends = Vec::new();
        let mut moves = Vec::new();
        let mut frogspawn = Vec::new();
        {
            let mut blocks = self.sim().falling_blocks.lock().unwrap();
            self.with_world(|w| {
                for (&id, fb) in blocks.iter_mut() {
                    // Незагруженный чанк: сущность не тикает.
                    let c = cell_of(fb.pos);
                    if c[1] >= min_y && c[1] <= max_y && w.block(c).is_none() {
                        continue;
                    }
                    fb.age += 1;
                    if !fb.no_gravity {
                        fb.vel[1] -= GRAVITY;
                    }
                    let mv = fb.vel;
                    let got = self.sweep_box(fb.pos, SIZE, SIZE, mv, w);
                    let old = fb.pos;
                    fb.pos = std::array::from_fn(|i| old[i] + got[i]);
                    let grounded = got[1] != mv[1] && mv[1] < 0.0;
                    for i in [0, 2] {
                        if got[i] != mv[i] {
                            fb.vel[i] = 0.0;
                        }
                    }
                    fb.fall += (-got[1]).max(0.0);
                    let speed = fb.vel.iter().map(|v| v * v).sum::<f64>();
                    if got[1] != mv[1] {
                        fb.vel[1] = 0.0;
                    }
                    let mut cell = cell_of(fb.pos);
                    if w.block(cell)
                        .is_some_and(|s| self.state_name(s) == "minecraft:frogspawn")
                    {
                        frogspawn.push(cell);
                    }
                    // Быстрый порошок не пролетает воду насквозь.
                    let powder = pl.support.habit(fb.state) == crate::support::Habit::Powder;
                    let wet = |c: [i32; 3]| {
                        w.block(c).is_some_and(|s| {
                            crate::fluids::state_fluid(pl, s)
                                .is_some_and(|f| f.kind == crate::fluids::Kind::Water)
                        })
                    };
                    let mut in_water = powder && wet(cell);
                    if powder && !in_water && speed > 1.0 {
                        let from = old[1].floor() as i32;
                        if let Some(y) =
                            (cell[1]..=from).rev().find(|y| wet([cell[0], *y, cell[2]]))
                        {
                            cell[1] = y;
                            in_water = true;
                        }
                    }
                    if grounded || in_water {
                        ends.push((id, End::Land(cell, in_water)));
                    } else if fb.pos[1] < f64::from(min_y) - 64.0
                        || fb.auto_expire
                            && (fb.age > LIFETIME
                                || fb.age > 100 && (cell[1] <= min_y || cell[1] > max_y))
                    {
                        ends.push((id, End::Expire));
                    } else if fb.age.is_multiple_of(UPDATE_INTERVAL) {
                        moves.push((id, fb.pos, fb.vel));
                    }
                    for v in &mut fb.vel {
                        *v *= DRAG;
                    }
                }
            });
        }
        for p in frogspawn {
            self.set_block(p, AIR);
        }
        for (id, pos, vel) in moves {
            self.hub.send_in(
                dim,
                play::teleport_entity(self.ids.teleport_entity, id, pos, 0.0, 0.0, false),
            );
            self.hub.send_in(
                dim,
                play::set_entity_motion(self.ids.set_entity_motion, id, vel),
            );
        }
        for (id, end) in ends {
            match end {
                End::Land(cell, in_water) => self.land_block(id, cell, in_water),
                End::Expire => {
                    if let Some(fb) = self.take_falling(id) {
                        self.falling_item(&fb);
                    }
                }
            }
        }
    }

    fn take_falling(&self, id: i32) -> Option<FallingBlock> {
        let fb = self.sim().falling_blocks.lock().unwrap().remove(&id);
        if fb.is_some() {
            self.hub.remove_tracked(&[id]);
        }
        fb
    }

    /// Посадка: урон под блоком, установка в мир либо предмет.
    fn land_block(&self, id: i32, cell: [i32; 3], in_water: bool) {
        let pl = &self.survival.placement;
        let sup = &pl.support;
        let Some(mut fb) = self.sim().falling_blocks.lock().unwrap().get(&id).copied() else {
            return;
        };
        self.falling_hurt(id, &mut fb);
        let at = |p: [i32; 3]| self.block(p).unwrap_or(AIR);
        let here = at(cell);
        if self.state_name(here) == "minecraft:moving_piston" {
            return;
        }
        let anvil = is_anvil(self.state_name(fb.state));
        let broken = || {
            if anvil {
                self.hub.send(
                    None,
                    play::level_event(self.ids.level_event, 1029, cell, 0, false),
                );
            }
        };
        if fb.cancel_drop {
            self.take_falling(id);
            broken();
            return;
        }
        let replace = if sup.is_empty() {
            self.fluid_replaceable_of(here)
        } else {
            sup.free(here)
                && (sup.is_air(here) || sup.replaceable(pl, here) || self.is_liquid(here))
        };
        let below = [cell[0], cell[1] - 1, cell[2]];
        let keeps_falling = !in_water && sup.free(at(below)) && below[1] >= self.min_y();
        if !replace || keeps_falling || !sup.survives(pl, fb.state, cell, &at) {
            self.take_falling(id);
            if fb.drop_item && self.vars.flag("entity_drops") {
                broken();
            }
            self.falling_item(&fb);
            return;
        }
        let mut state = fb.state;
        if crate::fluids::state_fluid(pl, here)
            .is_some_and(|f| f.kind == crate::fluids::Kind::Water && f.source)
            && let Some(n) = pl.with_prop(state, "waterlogged", "true")
        {
            state = n;
        }
        if self.falling_change(id, cell, state) {
            self.take_falling(id);
            return;
        }
        self.set_block(cell, state);
        self.hub.send(
            None,
            play::block_update(self.ids.block_update, cell, state as i32),
        );
        self.take_falling(id);
        if anvil {
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 1031, cell, 0, false),
            );
        }
        // `ConcretePowderBlock.onLand`: в воде порошок сразу твердеет.
        if in_water && let Some(solid) = self.concrete_of(state) {
            self.form_block(cell, solid);
        }
        self.redstone_update(&crate::redstone::around(cell));
    }

    fn is_liquid(&self, s: u32) -> bool {
        crate::fluids::fluid_of(self.state_name(s), None).is_some()
    }

    /// `spawnAtLocation`: блок предметом, если правило и флаг позволяют.
    fn falling_item(&self, fb: &FallingBlock) {
        if !fb.drop_item || !self.vars.flag("entity_drops") {
            return;
        }
        if let Some(item) = self.item_id(self.state_name(fb.state)) {
            let vel = items::pop_velocity(rand::random(), rand::random());
            self.drop_item(fb.pos, vel, Stack::new(item, 1), items::BLOCK_DELAY);
        }
    }

    /// `causeFallDamage`: урон всем под блоком и износ наковальни.
    fn falling_hurt(&self, id: i32, fb: &mut FallingBlock) {
        let blocks = (fb.fall - 1.0).ceil();
        if !fb.hurts || blocks < 0.0 {
            return;
        }
        let damage = (blocks as f32 * fb.hurt_per_block)
            .floor()
            .min(fb.hurt_max as f32);
        let name = self.state_name(fb.state);
        let anvil = is_anvil(name);
        let (cause, kind) = if anvil {
            (Cause::FallingAnvil, "minecraft:falling_anvil")
        } else if self.survival.placement.support.is_speleothem(fb.state) {
            (Cause::FallingStalactite, "minecraft:falling_stalactite")
        } else {
            (Cause::FallingBlock, "minecraft:falling_block")
        };
        if damage > 0.0 {
            let min = [fb.pos[0] - SIZE / 2.0, fb.pos[1], fb.pos[2] - SIZE / 2.0];
            let max = [min[0] + SIZE, min[1] + SIZE, min[2] + SIZE];
            for token in self.tokens_in(min, max) {
                if let Some(uuid) = token.strip_prefix("P:").and_then(|u| u.parse().ok()) {
                    self.push_control(
                        uuid,
                        Control::Hurt(
                            damage,
                            cause,
                            Some(fb.pos),
                            0.0,
                            0,
                            survival::Blame::NONE.via(id, "minecraft:falling_block"),
                        ),
                    );
                } else if let Some(mob) =
                    token.split(':').nth(1).and_then(|v| v.parse::<i32>().ok())
                {
                    let src =
                        crate::mobs::Source::of(kind).via(Some((id, "minecraft:falling_block")));
                    self.hurt_mob_by(mob, damage, src);
                }
            }
        }
        if anvil && damage > 0.0 && rand::random::<f32>() < 0.05 + blocks as f32 * 0.05 {
            match self.worn_anvil(fb.state) {
                Some(n) => fb.state = n,
                None => fb.cancel_drop = true,
            }
        }
    }

    /// `AnvilBlock.damage`: следующая ступень износа; `None` — рассыпалась.
    fn worn_anvil(&self, state: u32) -> Option<u32> {
        let next = match self.state_name(state) {
            "minecraft:anvil" => "minecraft:chipped_anvil",
            "minecraft:chipped_anvil" => "minecraft:damaged_anvil",
            _ => return None,
        };
        let pl = &self.survival.placement;
        let n = *self.survival.block_defaults.get(next)?;
        pl.with_prop(n, "facing", pl.prop(state, "facing")?)
    }
}

#[cfg(test)]
mod state_nbt_tests {
    use super::*;

    #[test]
    fn properties_are_split_from_the_name() {
        let c = state_text_nbt("minecraft:furnace[facing=north,lit=true]");
        assert_eq!(
            c.get("Name").and_then(Tag::as_str),
            Some("minecraft:furnace")
        );
        let p = c.get("Properties").and_then(Tag::as_compound).unwrap();
        assert_eq!(p.get("lit").and_then(Tag::as_str), Some("true"));
        assert!(!state_text_nbt("minecraft:stone").contains_key("Properties"));
    }
}
