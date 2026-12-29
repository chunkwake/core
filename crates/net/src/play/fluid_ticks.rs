//! Жидкости и вёдра.

use super::*;

/// Сдвиг `y` на каждый вид жидкости: высоты мира сюда не достают.
const KEY_STEP: i32 = 1 << 16;

/// Место жидкости в очереди тиков. Ваниль ведёт записи по паре «клетка и вид»
/// (`LevelChunkTicks`). С 26.4 источник и течение — одна жидкость: запись,
/// оставшаяся от убранной воды, разбудит и новую в той же клетке.
pub(super) fn fluid_key(p: [i32; 3], f: crate::fluids::Fluid) -> [i32; 3] {
    let kind = i32::from(f.kind == crate::fluids::Kind::Lava);
    [p[0], p[1] + kind * KEY_STEP, p[2]]
}

/// Отложенные тики измерения по чанкам, как их пишет `LevelChunkTicks.save`.
pub(super) struct PendingTicks {
    blocks: HashMap<(i32, i32), Vec<crate::ticks::SavedTick>>,
    fluids: HashMap<(i32, i32), Vec<crate::ticks::SavedTick>>,
}

#[own_unit]
impl PendingTicks {
    pub(super) fn has(&self, chunk: (i32, i32)) -> bool {
        self.blocks.contains_key(&chunk) || self.fluids.contains_key(&chunk)
    }

    /// Кладёт тики чанка в столбец, который сейчас пишут на диск.
    pub(super) fn stamp(&self, chunk: (i32, i32), c: &mut ChunkColumn) {
        c.saved_ticks = self.blocks.get(&chunk).cloned().unwrap_or_default();
        let fluids = self.fluids.get(&chunk).into_iter().flatten();
        c.saved_fluids = fluids.map(|&(k, t, p)| (key_cell(k), t, p)).collect();
    }
}

/// Клетка по записи очереди.
fn key_cell(k: [i32; 3]) -> [i32; 3] {
    let half = KEY_STEP / 2;
    [k[0], (k[1] + half).rem_euclid(KEY_STEP) - half, k[2]]
}

#[own_unit]
impl PlayPlan {
    pub(super) fn pending_ticks(&self) -> PendingTicks {
        let now = self.server_ticks.load(Ordering::Relaxed);
        let blocks = self.sim().redstone_ticks.lock().unwrap().by_chunk(now);
        let fluids = self.sim().fluid_ticks.lock().unwrap().by_chunk(now);
        PendingTicks { blocks, fluids }
    }

    /// Тики столбцов, прочитанных с диска. Пережившие выгрузку точнее
    /// записанных и остаются.
    pub(super) fn adopt_ticks(
        &self,
        blocks: &[crate::ticks::SavedTick],
        fluids: &[crate::ticks::SavedTick],
    ) {
        if blocks.is_empty() && fluids.is_empty() {
            return;
        }
        let now = self.server_ticks.load(Ordering::Relaxed);
        {
            let mut queue = self.sim().redstone_ticks.lock().unwrap();
            for &(p, left, priority) in blocks {
                queue.schedule_as(p, now + left, priority);
            }
        }
        for &(p, left, _) in fluids {
            self.schedule_fluid(p, now + left);
        }
        self.mark_work();
    }

    /// Тик жидкости клетки, если она там есть.
    pub(super) fn schedule_fluid(&self, p: [i32; 3], at: u64) {
        let Some(f) = self
            .block(p)
            .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
        else {
            return;
        };
        self.sim()
            .fluid_ticks
            .lock()
            .unwrap()
            .schedule(fluid_key(p, f), at, false);
    }

    /// Жидкости в `p` и вокруг: лава у воды застывает, остальные — тик через задержку.
    pub(super) fn wake_fluids(&self, p: [i32; 3]) {
        // Порядок очереди — как в ванили: сначала сам блок (`onPlace`), затем
        // соседи (`NeighborUpdater.UPDATE_ORDER`).
        for d in [6, 4, 5, 0, 1, 2, 3] {
            let n = if d == 6 {
                p
            } else {
                crate::redstone::step(p, d)
            };
            self.wake_fluid(n, if d == 6 { 6 } else { d ^ 1 });
        }
    }

    /// Низ `y` не выше поверхности жидкости клетки `p`
    /// (`Entity.updateFluidHeightAndDoFluidPushing`).
    pub(super) fn wades(&self, w: &WorldView<'_>, y: f64, p: [i32; 3]) -> bool {
        use crate::fluids::state_fluid;
        let pl = &self.survival.placement;
        let at = |q: [i32; 3]| w.block(q).and_then(|s| state_fluid(pl, s));
        let Some(f) = at(p) else { return false };
        if y - f64::from(p[1]) < f64::from(f32::from(f.amount) / 9.0) {
            return true;
        }
        at([p[0], p[1] + 1, p[2]]).is_some_and(|a| a.kind == f.kind)
    }

    /// Номер первой сущности, созданной в текущей фазе сущностей.
    pub(super) fn newborn(&self) -> i32 {
        match self.sim().newborn.load(Ordering::Relaxed) {
            0 => i32::MAX,
            id => id,
        }
    }

    /// Жидкость одной клетки; `changed` — сторона изменившегося соседа, 6 —
    /// сменился сам блок (`LiquidBlock.onPlace` и `neighborChanged`).
    pub(super) fn wake_fluid(&self, n: [i32; 3], changed: usize) {
        use crate::fluids as fl;
        let Some(s) = self.block(n) else { return };
        let pl = &self.survival.placement;
        let Some(f) = fl::state_fluid(pl, s) else {
            return;
        };
        if f.source && f.kind == fl::Kind::Water {
            self.wake_bubbles(n, s, changed);
        }
        if f.kind == fl::Kind::Lava {
            let at = |q: [i32; 3]| self.block(q).unwrap_or(AIR);
            let c = fl::Ctx {
                pl,
                at: &at,
                water_sources: self.vars.flag("water_source_conversion"),
                lava_sources: self.lava_sources_form(),
                washed: &|s| self.is_kind(s, kinds::WASHED),
                own: None,
            };
            if let Some(b) = c.lava_meets(n) {
                if let Some(&id) = self.survival.block_defaults.get(b) {
                    self.set_block(n, id);
                    self.fizz(n);
                }
                return;
            }
        }
        let at = self.server_ticks.load(std::sync::atomic::Ordering::Relaxed) + f.kind.delay();
        self.sim()
            .fluid_ticks
            .lock()
            .unwrap()
            .schedule(fluid_key(n, f), at, false);
        self.mark_work();
    }

    /// Ведро в руке (`BucketItem.use`): пустое черпает источник под взглядом,
    /// полное выливает перед блоком. `false` — в руке не ведро или некуда.
    pub(super) async fn use_bucket(
        &self,
        conn: &mut Connection,
        uuid: Uuid,
        inv: &mut Inventory,
        hand: i32,
        survival: bool,
    ) -> Result<bool, NetError> {
        use crate::fluids as fl;
        let slot = if hand == 0 {
            inv.held_slot()
        } else {
            survival::OFFHAND
        };
        let Some(held) = inv.slots[slot] else {
            return Ok(false);
        };
        let bucket = self.item_name(held.item).to_owned();
        // `MobBucketItem`: вода плюс моб внутри (`checkExtraContent`) и свой
        // звук опустошения. Ведро серного куба воду не ставит.
        let dry = bucket == "minecraft:sulfur_cube_bucket";
        let mob = block_items::mob_bucket(&bucket)
            .and_then(|(name, sound, _)| Some((crate::mobs::Species::from_name(name)?, sound)));
        let pour = match bucket.as_str() {
            "minecraft:bucket" => None,
            "minecraft:water_bucket" => Some(fl::Kind::Water),
            "minecraft:lava_bucket" => Some(fl::Kind::Lava),
            _ if mob.is_some() => Some(fl::Kind::Water),
            _ => return Ok(false),
        };
        let Some((feet, yaw, pitch)) = self.player_at(uuid) else {
            return Ok(false);
        };
        let (y, p) = (yaw.to_radians() as f64, pitch.to_radians() as f64);
        let dir = [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()];
        let eye = [feet[0], feet[1] + EYE_HEIGHT, feet[2]];
        let pl = &self.survival.placement;
        let fluid = |q: [i32; 3]| fl::state_fluid(pl, self.block(q).unwrap_or(AIR));
        let solid = |q: [i32; 3]| {
            let n = self.state_name(self.block(q).unwrap_or(AIR));
            !matches!(
                n,
                "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air" | ""
            ) && fl::fluid_of(n, None).is_none()
        };
        // Пустое ведро видит источники, полное — только блоки.
        let hit = fl::trace(eye, dir, 4.5, |q| {
            solid(q) || (pour.is_none() && fluid(q).is_some_and(|f| f.source))
        });
        let Some((at, face)) = hit else {
            return Ok(false);
        };
        let hand_name = if hand == 0 { "HAND" } else { "OFF_HAND" };
        let face_name = FACES.get(face).copied().unwrap_or("UP");
        let (target, result, sound) = match pour {
            None => {
                let Some(f) = fluid(at).filter(|f| f.source) else {
                    return Ok(false);
                };
                let (filled, sound) = match f.kind {
                    fl::Kind::Water => ("minecraft:water_bucket", "minecraft:item.bucket.fill"),
                    fl::Kind::Lava => ("minecraft:lava_bucket", "minecraft:item.bucket.fill_lava"),
                };
                (at, filled, sound)
            }
            Some(kind) => {
                // Заводняемый блок (ступени, плиты, забор…) — вода внутрь;
                // заменяемый (трава) — льём в него, иначе перед ним.
                let soak = !dry && kind == fl::Kind::Water && self.waterloggable(at);
                let target = if soak {
                    at
                } else if solid(at) && !self.fluid_replaceable(at) {
                    crate::redstone::step(at, face)
                } else {
                    at
                };
                if solid(target)
                    && !self.fluid_replaceable(target)
                    && !(!dry && kind == fl::Kind::Water && self.waterloggable(target))
                {
                    return Ok(false);
                }
                let sound = if kind == fl::Kind::Water {
                    "minecraft:item.bucket.empty"
                } else {
                    "minecraft:item.bucket.empty_lava"
                };
                (target, "minecraft:bucket", sound)
            }
        };
        let action = if pour.is_some() { "EMPTY" } else { "FILL" };
        if self
            .cancelled(Event::Bucket, uuid, || {
                format!(
                    "{action} {} {} {} {face_name} {bucket} {hand_name}",
                    target[0], target[1], target[2]
                )
            })
            .await
        {
            // Вернуть клиенту то, что он уже предсказал.
            let s = self.block(target).unwrap_or(AIR);
            conn.send(&play::block_update(self.ids.block_update, target, s as i32))
                .await?;
            self.send_slots(conn, inv, &[slot]).await?;
            return Ok(true);
        }
        match pour {
            None => self.drain(target),
            Some(kind) if !dry => self.pour(target, kind),
            Some(_) => {}
        }
        let at = [
            target[0] as f64 + 0.5,
            target[1] as f64,
            target[2] as f64 + 0.5,
        ];
        if let Some((species, empty)) = mob {
            // `playEmptySound`: свой звук игрок уже сыграл сам.
            self.play_sound(
                Some(uuid),
                empty,
                crate::sounds::NEUTRAL,
                target.map(|v| v as f64 + 0.5),
                1.0,
                1.0,
            );
            self.spawn_from_bucket(species, at, held);
            self.emit_vibration(target.map(|v| v as f64 + 0.5), "minecraft:entity_place");
        } else {
            self.block_sound(Some(uuid), sound, target, 1.0, 1.0);
        }
        if survival {
            let Some(item) = self.item_id(result) else {
                return Ok(true);
            };
            if held.count == 1 {
                inv.slots[slot] = Some(Stack {
                    item,
                    count: 1,
                    damage: 0,
                    extra: 0,
                });
                self.send_slots(conn, inv, &[slot]).await?;
            } else {
                inv.slots[slot] = Some(Stack {
                    count: held.count - 1,
                    ..held
                });
                let (mut changed, left) = inv.add(item, 1, 16);
                changed.push(slot);
                self.send_slots(conn, inv, &changed).await?;
                if left > 0 {
                    let one = Stack {
                        item,
                        count: 1,
                        damage: 0,
                        extra: 0,
                    };
                    self.drop_item(
                        eye,
                        [dir[0] * 0.3, 0.1, dir[2] * 0.3],
                        one,
                        items::THROW_DELAY,
                    );
                }
            }
        } else if pour.is_none()
            && !inv
                .slots
                .iter()
                .any(|s| s.is_some_and(|s| self.item_name(s.item) == result))
        {
            // Креатив: полное ведро добавляется, пустое остаётся.
            if let Some(item) = self.item_id(result) {
                let (changed, _) = inv.add(item, 1, 1);
                self.send_slots(conn, inv, &changed).await?;
            }
        }
        Ok(true)
    }

    /// Блок со свойством `waterlogged=false`: вода из ведра заходит внутрь.
    pub(super) fn waterloggable(&self, p: [i32; 3]) -> bool {
        self.block(p)
            .is_some_and(|s| self.survival.placement.prop(s, "waterlogged") == Some("false"))
    }

    /// Вылить источник в `p`: заводнить блок, смыть растение или занять пустоту.
    pub(super) fn pour(&self, p: [i32; 3], kind: crate::fluids::Kind) {
        let Some(s) = self.block(p) else { return };
        let pl = &self.survival.placement;
        if kind == crate::fluids::Kind::Water && self.douse_campfire(None, p, true) {
            return;
        }
        if kind == crate::fluids::Kind::Water
            && let Some(w) = pl
                .prop(s, "waterlogged")
                .filter(|v| *v == "false")
                .and_then(|_| pl.with_prop(s, "waterlogged", "true"))
        {
            self.set_block(p, w);
            if self.state_name(w) == dried_ghast::NAME {
                self.dried_ghast_placed(p, w);
            }
            return;
        }
        let n = self.state_name(s);
        let empty = matches!(
            n,
            "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
        );
        if !empty && crate::fluids::fluid_of(n, None).is_none() {
            self.pop_block(p, s);
        }
        self.set_block(
            p,
            self.fluid_state(Some(crate::fluids::Fluid::source(kind))),
        );
    }

    /// Зачерпнуть источник в `p`: снять заводнение или оставить воздух.
    pub(super) fn drain(&self, p: [i32; 3]) {
        let Some(s) = self.block(p) else { return };
        let pl = &self.survival.placement;
        if pl.prop(s, "waterlogged") == Some("true") {
            if let Some(d) = pl.with_prop(s, "waterlogged", "false") {
                self.set_block(p, d);
            }
            return;
        }
        self.set_block(p, AIR);
    }

    /// Блок, который жидкость смывает (`canBeReplaced` для жидкостей):
    /// растения, факелы, снег слоем, редстоун-пыль и подобное без коллизии.
    pub(super) fn fluid_replaceable(&self, p: [i32; 3]) -> bool {
        let Some(s) = self.block(p) else { return false };
        self.fluid_replaceable_of(s)
    }

    /// То же по состоянию блока: свет и стрелы уже держат состояние в руках.
    pub(super) fn fluid_replaceable_of(&self, s: u32) -> bool {
        chunkwake_world::has_flag(s, chunkwake_world::flags::REPLACEABLE)
    }

    /// Имя пути состояния без пространства имён: `torch` у `minecraft:torch`.
    #[allow(dead_code)]
    pub(super) fn state_path(&self, s: u32) -> &str {
        let n = self.state_name(s);
        n.strip_prefix("minecraft:").unwrap_or(n)
    }

    /// `minecraft:piston[extended=false,facing=north]` (`BlockData.getAsString`).
    pub(super) fn state_string(&self, s: u32) -> String {
        let pl = &self.survival.placement;
        let props = pl.props(s);
        let name = self.state_name(s);
        if props.is_empty() {
            return name.to_owned();
        }
        let list: Vec<String> = props.iter().map(|(k, v)| format!("{k}={v}")).collect();
        format!("{name}[{}]", list.join(","))
    }

    /// Обратное к `state_string`: имя (можно без `minecraft:`) и свойства.
    pub(super) fn parse_state(&self, spec: &str) -> Option<u32> {
        let (name, props) = match spec.split_once('[') {
            Some((n, p)) => (n, p.trim_end_matches(']')),
            None => (spec, ""),
        };
        let name = if name.contains(':') {
            name.to_owned()
        } else {
            format!("minecraft:{name}")
        };
        let mut s = *self.survival.block_defaults.get(&name)?;
        for kv in props.split(',').filter(|kv| !kv.is_empty()) {
            let (k, v) = kv.split_once('=')?;
            s = self.survival.placement.with_prop(s, k.trim(), v.trim())?;
        }
        Some(s)
    }

    /// Шипение лавы (`LevelEvent.LAVA_FIZZ`).
    pub(super) fn fizz(&self, p: [i32; 3]) {
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, crate::fluids::FIZZ, p, 0, false),
        );
    }

    /// Состояние блока жидкости (`None` — воздух).
    pub(super) fn fluid_state(&self, f: Option<crate::fluids::Fluid>) -> u32 {
        let Some(f) = f else { return AIR };
        let Some(&d) = self.survival.block_defaults.get(f.kind.block()) else {
            return AIR;
        };
        self.survival
            .placement
            .with_prop(d, "level", &f.level().to_string())
            .unwrap_or(d)
    }

    /// Наступившие тики жидкостей: растекание, высыхание, смыв, застывание.
    /// Лава собирается в источник только в ультратёплом измерении и при правиле.
    pub(super) fn lava_sources_form(&self) -> bool {
        self.vars.flag("lava_source_conversion")
            && self.active_dimension().environment() == DynamicEnvironment::Nether
    }

    pub(super) fn tick_fluids(&self, now: u64) {
        // Очередь жидкостей своя у каждого измерения; тикаем все, а не только
        // то, в котором стоит игрок (`ServerLevel` тикает независимо).
        let mut dims: Vec<Dimension> = self.dims.keys().copied().collect();
        dims.sort();
        for dim in dims {
            with_dim(dim, || self.tick_fluids_in(now));
        }
    }

    /// `Level.setBlock` жидкости: соседние блоки узнают о смене. Воздух и сама
    /// жидкость на неё не отзываются, поэтому посреди потока волны нет.
    fn flow_into(&self, pos: [i32; 3], state: u32) {
        let Some(old) = self.set_block(pos, state) else {
            return;
        };
        let deaf = |d: usize| {
            self.block(crate::redstone::step(pos, d)).is_none_or(|s| {
                s == AIR || matches!(self.state_path(s), "water" | "lava" | "stone" | "dirt")
            })
        };
        if old != state && !(0..6).all(deaf) {
            self.wake(pos, old);
        }
    }

    pub(super) fn tick_fluids_in(&self, now: u64) {
        use crate::fluids as fl;
        if self.sim().fluid_ticks.lock().unwrap().is_empty() {
            return;
        }
        // Вне тикающих чанков тик откладывается, а не теряется.
        let due = self.take_ticking(&self.sim().fluid_ticks, now);
        self.run_block_regions(due, move |key| {
            let p = key_cell(key);
            // `ServerLevel.tickFluid`: вид сменился — запись устарела.
            let now = self
                .block(p)
                .and_then(|s| fl::state_fluid(&self.survival.placement, s));
            if now.is_none_or(|f| fluid_key(p, f) != key) {
                return;
            }
            let changes = {
                let at = |q: [i32; 3]| self.block(q).unwrap_or(AIR);
                fl::Ctx {
                    pl: &self.survival.placement,
                    at: &at,
                    water_sources: self.vars.flag("water_source_conversion"),
                    lava_sources: self.lava_sources_form(),
                    washed: &|s| self.is_kind(s, kinds::WASHED),
                    own: None,
                }
                .tick(p)
            };
            for c in changes {
                match c {
                    fl::Change::Set { pos, fluid, wash } => {
                        // `FlowingFluid.spread`: растекание — `BlockFromToEvent`,
                        // смена уровня своей клетки — `FluidLevelChangeEvent`.
                        let mut replaced = None;
                        if pos != p
                            && fluid.is_some()
                            && self.world_cancelled(Event::BlockFromTo, || {
                                format!("{} {}", world_events::xyz(p), world_events::xyz(pos))
                            })
                        {
                            continue;
                        }
                        if pos == p && self.wants(Event::FluidLevel) {
                            let new = self.fluid_state(fluid);
                            match self.state_event(Event::FluidLevel, pos, new, String::new) {
                                Some(s) => replaced = (s != new).then_some(s),
                                None => continue,
                            }
                        }
                        if wash && let Some(s) = self.block(pos) {
                            // Лава сжигает без дропа, вода смывает с дропом.
                            if fluid.is_some_and(|f| f.kind == fl::Kind::Lava) {
                                self.fizz(pos);
                            } else {
                                self.pop_block_by(pos, s, Some(p));
                            }
                        }
                        // `SimpleWaterloggedBlock.placeLiquid`.
                        if pos != p
                            && fluid.is_some_and(|f| f.source)
                            && let Some(wet) = self.block(pos).and_then(|s| {
                                let pl = &self.survival.placement;
                                pl.prop(s, "waterlogged")?;
                                pl.with_prop(s, "waterlogged", "true")
                            })
                        {
                            self.flow_into(pos, wet);
                            continue;
                        }
                        self.flow_into(pos, replaced.unwrap_or_else(|| self.fluid_state(fluid)));
                    }
                    fl::Change::Solidify { pos, block } => {
                        if let Some(&id) = self.survival.block_defaults.get(block)
                            && self.form_block(pos, id)
                        {
                            self.fizz(pos);
                        }
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod key_tests {
    use super::{fluid_key, key_cell};
    use crate::fluids::{Fluid, Kind, fluid_of};

    #[test]
    fn source_and_flow_share_a_pending_tick() {
        let p = [7, -64, -3];
        let flow = fluid_of("minecraft:water", Some("1")).unwrap();
        assert_eq!(fluid_key(p, Fluid::source(Kind::Water)), fluid_key(p, flow));
        let lava = fluid_key(p, Fluid::source(Kind::Lava));
        assert_ne!(lava, fluid_key(p, flow));
        assert_eq!(key_cell(lava), p);
    }
}
