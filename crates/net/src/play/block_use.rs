//! Клик по блоку, у которого есть своё действие (`useItemOn` и
//! `useWithoutItem`): ягоды, компостер, горшок, торт, свечи, колокол, яйцо
//! дракона и вырезание тыквы. Порядок ванильный: сначала предмет в руке,
//! затем «пустая рука» — только для основной.

use super::*;
use world_events::xyz;

/// Кто и чем кликнул.
pub(super) struct Click<'a> {
    pub uuid: Uuid,
    pub entity_id: i32,
    pub mode: i32,
    pub at: &'a play::UseItemOn,
    pub slot: usize,
}

/// Цвет торта со свечой: `red_candle` → `red_candle_cake` и обратно.
fn candle_cake(name: &str) -> Option<String> {
    let path = name.strip_prefix("minecraft:")?;
    (path == "candle" || path.ends_with("_candle")).then(|| format!("minecraft:{path}_cake"))
}

fn cake_candle(name: &str) -> Option<&str> {
    let candle = name.strip_suffix("_cake")?;
    candle.ends_with("candle").then_some(candle)
}

fn is_candle(name: &str) -> bool {
    name == "minecraft:candle" || name.ends_with("_candle")
}

/// `FlowerPotBlock.POTTED_BY_CONTENT`: горшок с растением `name`.
fn potted(name: &str) -> Option<String> {
    let path = name.strip_prefix("minecraft:")?;
    let bush = if path.ends_with("azalea") {
        "_bush"
    } else {
        ""
    };
    Some(format!("minecraft:potted_{path}{bush}"))
}

fn plant_in_pot(name: &str) -> Option<String> {
    let path = name.strip_prefix("minecraft:potted_")?;
    let path = path
        .strip_suffix("azalea_bush")
        .map_or_else(|| path.to_owned(), |head| format!("{head}azalea"));
    Some(format!("minecraft:{path}"))
}

/// `BellBlock.isProperHit`: по какой грани колокол звонит.
pub(super) fn bell_hit(face: i32, facing: &str, attachment: &str, y: f32) -> bool {
    if face < 2 || y > 0.8124 {
        return false;
    }
    let same = matches!(facing, "north" | "south") == (face < 4);
    match attachment {
        "floor" => same,
        "single_wall" | "double_wall" => !same,
        _ => true,
    }
}

/// `CandleBlock.canLight`/`CandleCakeBlock.canLight`/`CampfireBlock.canLight`.
pub(super) fn can_light(pl: &crate::placement::Placement, s: u32) -> bool {
    let name = pl.name(s).unwrap_or("");
    (is_candle(name)
        || cake_candle(name).is_some()
        || matches!(name, "minecraft:campfire" | "minecraft:soul_campfire"))
        && pl.prop(s, "lit") == Some("false")
        && pl.prop(s, "waterlogged") != Some("true")
}

#[own_unit]
impl PlayPlan {
    /// `true` — клик обработан, дальше предмет не действует.
    pub(super) async fn use_block(
        &self,
        conn: &mut Connection,
        click: &Click<'_>,
        state: &mut PlayerState,
    ) -> Result<bool, NetError> {
        let pos = click.at.pos;
        let Some(s) = self.block(pos) else {
            return Ok(false);
        };
        let name = self.state_name(s);
        let pl = &self.survival.placement;
        let held = state.inv.slots[click.slot];
        let item = held.map_or("", |h| self.item_name(h.item));
        let bare = click.at.hand == 0;
        match name {
            "minecraft:sweet_berry_bush" => {
                let age = pl.prop(s, "age");
                if age != Some("3") && item == "minecraft:bone_meal" || !bare {
                    return Ok(false);
                }
                let extra = match age {
                    Some("3") => 1,
                    Some("2") => 0,
                    _ => return Ok(false),
                };
                let count = 1 + rand::random::<u32>() as i32 % 2 + extra;
                let count = count.clamp(1, 3);
                if let Some(n) = pl.with_prop(s, "age", "1") {
                    self.harvest(click.uuid, pos, n, "minecraft:sweet_berries", count, {
                        "minecraft:block.sweet_berry_bush.pick_berries"
                    });
                }
                Ok(true)
            }
            "minecraft:cave_vines" | "minecraft:cave_vines_plant" => {
                if !bare || pl.prop(s, "berries") != Some("true") {
                    return Ok(false);
                }
                if let Some(n) = pl.with_prop(s, "berries", "false")
                    && !self.player_change(click.uuid, pos, n)
                {
                    self.harvest(
                        click.uuid,
                        pos,
                        n,
                        "minecraft:glow_berries",
                        1,
                        "minecraft:block.cave_vines.pick_berries",
                    );
                }
                Ok(true)
            }
            // `DaylightDetectorBlock.useWithoutItem`: день ↔ ночь.
            "minecraft:daylight_detector" => {
                if !bare || click.mode == 2 {
                    return Ok(false);
                }
                let on = pl.prop(s, "inverted") == Some("true");
                if let Some(n) = pl.with_prop(s, "inverted", if on { "false" } else { "true" }) {
                    self.set_block(pos, n);
                    self.changed_by(click.uuid, pos);
                    self.update_daylight(pos);
                }
                Ok(true)
            }
            // `CopperGolemStatueBlock.useItemOn`: любой предмет, кроме топора,
            // меняет позу.
            n if n.ends_with("copper_golem_statue") => {
                if held.is_some_and(|h| self.item_tagged(h.item, "minecraft:axes")) {
                    return Ok(false);
                }
                let next = match pl.prop(s, "copper_golem_pose") {
                    Some("standing") => "sitting",
                    Some("sitting") => "running",
                    Some("running") => "star",
                    _ => "standing",
                };
                self.block_sound(
                    None,
                    "minecraft:entity.copper_golem_become_statue",
                    pos,
                    1.0,
                    1.0,
                );
                if let Some(n) = pl.with_prop(s, "copper_golem_pose", next) {
                    self.set_block(pos, n);
                    self.wake_near(pos);
                }
                self.changed_by(click.uuid, pos);
                Ok(true)
            }
            "minecraft:composter" => self.use_composter(conn, click, state, s).await,
            "minecraft:cake" => {
                if let Some(cake) = candle_cake(item)
                    && pl.prop(s, "bites") == Some("0")
                    && let Some(&n) = self.survival.block_defaults.get(&cake)
                {
                    let used = item.to_owned();
                    self.set_block(pos, n);
                    self.wake_near(pos);
                    self.block_sound(None, "minecraft:block.cake.add_candle", pos, 1.0, 1.0);
                    self.changed_by(click.uuid, pos);
                    self.award_stat(click.uuid, "minecraft:used", &used, 1);
                    self.spend(conn, click, state).await?;
                    return Ok(true);
                }
                Ok(bare && self.eat_cake(conn, click, state, s).await?)
            }
            "minecraft:bell" => {
                let hit = bell_hit(
                    click.at.face,
                    pl.prop(s, "facing").unwrap_or("north"),
                    pl.prop(s, "attachment").unwrap_or("floor"),
                    click.at.cursor[1],
                );
                if !bare || !hit {
                    return Ok(false);
                }
                self.ring_bell(Some(click.uuid), pos, Some(click.at.face as u8));
                Ok(true)
            }
            "minecraft:dragon_egg" => {
                if bare {
                    self.teleport_egg(pos, s);
                }
                Ok(bare)
            }
            "minecraft:pumpkin" if item == "minecraft:shears" => {
                self.carve_pumpkin(conn, click, state).await
            }
            "minecraft:flower_pot" => {
                // Чужой предмет пустой горшок не принимает, но клик съедает
                // (`useWithoutItem` → `CONSUME`).
                let plant = held
                    .and_then(|h| *self.item_blocks.get(h.item as usize)?)
                    .and_then(|b| potted(self.state_name(b)))
                    .and_then(|p| self.survival.block_defaults.get(&p).copied());
                let Some(n) = plant else {
                    return Ok(bare);
                };
                if !self.pot_cancelled(click.uuid, pos, held, true) {
                    self.set_block(pos, n);
                    self.wake_near(pos);
                    self.changed_by(click.uuid, pos);
                    self.award_stat(click.uuid, "minecraft:custom", "minecraft:pot_flower", 1);
                    self.spend(conn, click, state).await?;
                } else {
                    self.send_slots(conn, &mut state.inv, &[click.slot]).await?;
                }
                Ok(true)
            }
            _ if name.starts_with("minecraft:potted_") => {
                let plantable = held
                    .and_then(|h| *self.item_blocks.get(h.item as usize)?)
                    .and_then(|b| potted(self.state_name(b)))
                    .is_some_and(|p| self.survival.block_defaults.contains_key(&p));
                if plantable || !bare {
                    return Ok(plantable);
                }
                let plant = plant_in_pot(name)
                    .and_then(|p| self.item_id(&p))
                    .map(|i| Stack::new(i, 1));
                if self.pot_cancelled(click.uuid, pos, plant, false) {
                    self.send_inventory(conn, &mut state.inv).await?;
                    return Ok(false);
                }
                if let Some(plant) = plant {
                    if let Some(left) = state.inv.add_stack(plant, self.max_stack(plant.item))
                        && let Some((feet, yaw, pitch)) = self.player_at(click.uuid)
                    {
                        self.throw(click.uuid, feet, yaw, pitch, left);
                    }
                    self.send_inventory(conn, &mut state.inv).await?;
                }
                if let Some(&n) = self.survival.block_defaults.get("minecraft:flower_pot") {
                    self.set_block(pos, n);
                    self.wake_near(pos);
                }
                self.changed_by(click.uuid, pos);
                Ok(true)
            }
            _ if is_candle(name) => {
                if held.is_some() || click.mode == 2 || pl.prop(s, "lit") != Some("true") {
                    return Ok(false);
                }
                self.snuff(click.uuid, pos, s);
                Ok(true)
            }
            _ if cake_candle(name).is_some() => {
                if matches!(item, "minecraft:flint_and_steel" | "minecraft:fire_charge") {
                    return Ok(false);
                }
                if held.is_none() && click.at.cursor[1] > 0.5 && pl.prop(s, "lit") == Some("true") {
                    self.snuff(click.uuid, pos, s);
                    return Ok(true);
                }
                Ok(bare && self.eat_cake(conn, click, state, s).await?)
            }
            _ => Ok(false),
        }
    }

    /// `EntityChangeBlockEvent` игрока; `true` — отменено.
    fn player_change(&self, uuid: Uuid, pos: [i32; 3], new: u32) -> bool {
        self.wants(Event::EntityChangeBlock)
            && self.entity_cancelled(Event::EntityChangeBlock, || {
                format!("P:{uuid} {}\n{}", xyz(pos), self.state_string(new))
            })
    }

    fn changed_by(&self, uuid: Uuid, pos: [i32; 3]) {
        self.emit_vibration_from(
            pos.map(|v| f64::from(v) + 0.5),
            "minecraft:block_change",
            uuid,
        );
    }

    /// `ItemStack.consume(1)`: в творческом предмет остаётся.
    async fn spend(
        &self,
        conn: &mut Connection,
        click: &Click<'_>,
        state: &mut PlayerState,
    ) -> Result<(), NetError> {
        if click.mode != 1 {
            state.inv.consume_at(click.slot);
        }
        self.send_slots(conn, &mut state.inv, &[click.slot]).await
    }

    /// Урожай без поломки куста: `PlayerHarvestBlockEvent`, дроп, звук.
    fn harvest(&self, uuid: Uuid, pos: [i32; 3], new: u32, item: &str, count: i32, sound: &str) {
        let Some(id) = self.item_id(item) else {
            return;
        };
        let mut drops = vec![Stack::new(id, count)];
        if self.wants(Event::HarvestBlock) {
            let reply = self.sync_player_event(Event::HarvestBlock, uuid, || {
                format!("{} HAND\n{}", xyz(pos), self.slot_line(Some(drops[0])))
            });
            match reply.as_deref() {
                Some("c") => return,
                Some(r) if !r.is_empty() => drops = self.drops_reply(r),
                _ => {}
            }
        }
        for st in drops {
            self.pop_resource(pos, st);
        }
        self.block_sound(None, sound, pos, 1.0, 0.8 + rand::random::<f32>() * 0.4);
        self.set_block(pos, new);
        self.changed_by(uuid, pos);
    }

    /// Список выпавшего из ответа плагина: `i` и строки стопок.
    fn drops_reply(&self, reply: &str) -> Vec<Stack> {
        crate::live::parse_stacks(reply.lines().skip(1).filter(|l| *l != "-"), |n| {
            self.item_id(n)
        })
    }

    /// `CandleBlock.extinguish`.
    fn snuff(&self, uuid: Uuid, pos: [i32; 3], s: u32) {
        if let Some(n) = self.survival.placement.with_prop(s, "lit", "false") {
            self.set_block(pos, n);
        }
        self.block_sound(None, "minecraft:block.candle.extinguish", pos, 1.0, 1.0);
        self.changed_by(uuid, pos);
    }

    /// `CakeBlock.eat`: кусок торта; у торта со свечой выпадает свеча.
    async fn eat_cake(
        &self,
        conn: &mut Connection,
        click: &Click<'_>,
        state: &mut PlayerState,
        s: u32,
    ) -> Result<bool, NetError> {
        if click.mode != 1 && state.vitals.food >= survival::MAX_FOOD {
            return Ok(false);
        }
        let pl = &self.survival.placement;
        let candle = cake_candle(self.state_name(s)).map(str::to_owned);
        let bites: u8 = pl
            .prop(s, "bites")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let cake = if candle.is_some() {
            self.survival.block_defaults.get("minecraft:cake").copied()
        } else {
            Some(s)
        };
        let next = if bites < 6 {
            cake.and_then(|c| pl.with_prop(c, "bites", &(bites + 1).to_string()))
                .unwrap_or(AIR)
        } else {
            AIR
        };
        let pos = click.at.pos;
        if self.player_change(click.uuid, pos, next) {
            return Ok(false);
        }
        self.award_stat(
            click.uuid,
            "minecraft:custom",
            "minecraft:eat_cake_slice",
            1,
        );
        let old = state.vitals.food;
        let level = (old + 2).min(survival::MAX_FOOD);
        if let Some(level) = self.food_event(click.uuid, level, None).await {
            state.vitals.eat(level - old, 0.4);
        }
        self.send_health(conn, &state.vitals).await?;
        self.set_block(pos, next);
        self.wake_near(pos);
        if let Some((feet, _, _)) = self.player_at(click.uuid) {
            self.emit_vibration_from(feet, "minecraft:eat", click.uuid);
        }
        if self.vars.flag("block_drops")
            && let Some(id) = candle.and_then(|c| self.item_id(&c))
        {
            let c = pos.map(|v| f64::from(v) + 0.5);
            let vel = items::pop_velocity(rand::random(), rand::random());
            self.drop_item(c, vel, Stack::new(id, 1), items::BLOCK_DELAY);
        }
        Ok(true)
    }

    /// `ComposterBlock.useItemOn`/`useWithoutItem`.
    async fn use_composter(
        &self,
        conn: &mut Connection,
        click: &Click<'_>,
        state: &mut PlayerState,
        s: u32,
    ) -> Result<bool, NetError> {
        let pos = click.at.pos;
        let level: i32 = self
            .survival
            .placement
            .prop(s, "level")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if let Some(held) = state.inv.slots[click.slot]
            && level < 8
            && self.compost_percent(held.item) > 0
        {
            if level < 7 {
                let by = format!("P:{}", click.uuid);
                let Some(raised) = self.add_compost(pos, s, held, Some(&by)) else {
                    return Ok(false);
                };
                self.hub.send(
                    None,
                    play::level_event(self.ids.level_event, 1500, pos, raised.into(), false),
                );
                let used = self.item_name(held.item).to_owned();
                self.award_stat(click.uuid, "minecraft:used", &used, 1);
                self.spend(conn, click, state).await?;
            }
            return Ok(true);
        }
        if level != 8 || click.at.hand != 0 {
            return Ok(false);
        }
        self.empty_composter(pos, s);
        self.changed_by(click.uuid, pos);
        Ok(true)
    }

    pub(super) fn compost_percent(&self, item: i32) -> u8 {
        self.survival
            .items
            .get(item as usize)
            .map_or(0, |i| i.compost)
    }

    /// `ComposterBlock.addLayer`: `None` — отменено плагином, иначе поднялся
    /// ли уровень. `by` — токен сущности; у воронки его нет.
    pub(super) fn add_compost(
        &self,
        pos: [i32; 3],
        s: u32,
        stack: Stack,
        by: Option<&str>,
    ) -> Option<bool> {
        let pl = &self.survival.placement;
        let level: i32 = pl.prop(s, "level")?.parse().ok()?;
        let chance = self.compost_percent(stack.item);
        let mut layers = i32::from(level == 0 || rand::random::<u8>() % 100 < chance);
        if self.wants(Event::CompostItem) {
            let reply = self.sync_event(Event::CompostItem, || {
                let one = Stack { count: 1, ..stack };
                format!(
                    "{} {layers} {}\n{}",
                    xyz(pos),
                    by.unwrap_or("-"),
                    self.slot_line(Some(one))
                )
            });
            match reply.as_deref() {
                Some("c") => return None,
                Some(r) => layers = r.parse().unwrap_or(layers),
                None => {}
            }
        }
        if layers <= 0 {
            return Some(false);
        }
        let next = (level + layers).clamp(0, 7);
        let n = pl.with_prop(s, "level", &next.to_string())?;
        if let Some(by) = by
            && self.wants(Event::EntityChangeBlock)
            && self.entity_cancelled(Event::EntityChangeBlock, || {
                format!("{by} {}\n{}", xyz(pos), self.state_string(n))
            })
        {
            return None;
        }
        self.set_block(pos, n);
        self.wake_near(pos);
        if next == 7 {
            self.schedule(pos, 20);
        }
        Some(true)
    }

    /// `ComposterBlock.extractProduce`: костная мука над компостером.
    fn empty_composter(&self, pos: [i32; 3], s: u32) {
        if let Some(id) = self.item_id("minecraft:bone_meal") {
            let spread = || (rand::random::<f64>() - 0.5) * 0.7;
            let at = [
                f64::from(pos[0]) + 0.5 + spread(),
                f64::from(pos[1]) + 1.01,
                f64::from(pos[2]) + 0.5 + spread(),
            ];
            let vel = items::pop_velocity(rand::random(), rand::random());
            self.drop_item(at, vel, Stack::new(id, 1), items::BLOCK_DELAY);
        }
        if let Some(n) = self.survival.placement.with_prop(s, "level", "0") {
            self.set_block(pos, n);
            self.wake_near(pos);
        }
        self.block_sound(None, "minecraft:block.composter.empty", pos, 1.0, 1.0);
    }

    /// `PlayerFlowerPotManipulateEvent`; `true` — отменено.
    fn pot_cancelled(&self, uuid: Uuid, pos: [i32; 3], plant: Slot, placing: bool) -> bool {
        self.veto(Event::FlowerPot, uuid, || {
            format!(
                "{} {}\n{}",
                xyz(pos),
                u8::from(placing),
                self.slot_line(plant.map(|p| Stack { count: 1, ..p }))
            )
        })
    }

    /// `PumpkinBlock.useItemOn` ножницами.
    async fn carve_pumpkin(
        &self,
        conn: &mut Connection,
        click: &Click<'_>,
        state: &mut PlayerState,
    ) -> Result<bool, NetError> {
        let (Some(mut shears), Some(seeds)) = (
            state.inv.slots[click.slot],
            self.item_id("minecraft:pumpkin_seeds"),
        ) else {
            return Ok(false);
        };
        let pos = click.at.pos;
        let yaw = self.player_at(click.uuid).map_or(0.0, |p| p.1);
        // Сверху и снизу — лицом к игроку, сбоку — по грани.
        let dir = if click.at.face < 2 {
            [2, 5, 3, 4][((yaw / 90.0).round() as i32).rem_euclid(4) as usize]
        } else {
            click.at.face as usize
        };
        let mut drops = vec![Stack::new(seeds, 4)];
        if self.wants(Event::ShearBlock) {
            let reply = self.sync_player_event(Event::ShearBlock, click.uuid, || {
                format!(
                    "{} {}\n{}\n{}",
                    xyz(pos),
                    if click.at.hand == 0 {
                        "HAND"
                    } else {
                        "OFF_HAND"
                    },
                    self.slot_line(Some(shears)),
                    self.slot_line(Some(drops[0]))
                )
            });
            match reply.as_deref() {
                Some("c") => return Ok(false),
                Some(r) if !r.is_empty() => drops = self.drops_reply(r),
                _ => {}
            }
        }
        let step = crate::redstone::step([0; 3], dir).map(f64::from);
        for st in drops {
            let at = [
                f64::from(pos[0]) + 0.5 + step[0] * 0.65,
                f64::from(pos[1]) + 0.1,
                f64::from(pos[2]) + 0.5 + step[2] * 0.65,
            ];
            let vel = [
                0.05 * step[0] + rand::random::<f64>() * 0.02,
                0.05,
                0.05 * step[2] + rand::random::<f64>() * 0.02,
            ];
            self.drop_item(at, vel, st, items::BLOCK_DELAY);
        }
        self.block_sound(None, "minecraft:block.pumpkin.carve", pos, 1.0, 1.0);
        let pl = &self.survival.placement;
        if let Some(n) = self
            .survival
            .block_defaults
            .get("minecraft:carved_pumpkin")
            .and_then(|&c| pl.with_prop(c, "facing", crate::placement::DIRS[dir]))
        {
            self.set_block(pos, n);
            self.wake_near(pos);
        }
        self.emit_vibration_from(
            pos.map(|v| f64::from(v) + 0.5),
            "minecraft:shear",
            click.uuid,
        );
        self.award_stat(click.uuid, "minecraft:used", "minecraft:shears", 1);
        if click.mode != 1 {
            if self.wear_player(click.uuid, &mut shears, 1) {
                self.award_stat(click.uuid, "minecraft:broken", "minecraft:shears", 1);
                state.inv.slots[click.slot] = None;
                self.break_in_hand(click.entity_id, click.at.hand != 0);
            } else {
                state.inv.slots[click.slot] = Some(shears);
            }
            self.send_slots(conn, &mut state.inv, &[click.slot]).await?;
        }
        Ok(true)
    }

    /// `DragonEggBlock.teleport`: до тысячи попыток найти место рядом.
    pub(super) fn teleport_egg(&self, pos: [i32; 3], s: u32) {
        let near = |r: i32| (rand::random::<u32>() % r as u32) as i32;
        let now = self.server_ticks.load(Ordering::Relaxed) as i64;
        let border = self.border_at(now);
        for _ in 0..1000 {
            let mut to = [
                pos[0] + near(16) - near(16),
                pos[1] + near(8) - near(8),
                pos[2] + near(16) - near(16),
            ];
            let air = |p: [i32; 3]| self.block(p).map(|s| self.is_kind(s, kinds::AIR));
            if air(to) != Some(true)
                || air([to[0], to[1] - 1, to[2]]) != Some(false)
                || !border.contains_block(now, to)
            {
                continue;
            }
            if self.wants(Event::BlockFromTo) {
                match self
                    .sync_event(Event::BlockFromTo, || format!("{} {}", xyz(pos), xyz(to)))
                    .as_deref()
                {
                    Some("c") => return,
                    Some(r) => {
                        let at: Vec<i32> = r.split(' ').filter_map(|v| v.parse().ok()).collect();
                        if let [x, y, z] = at[..] {
                            to = [x, y, z];
                        }
                    }
                    None => {}
                }
            }
            // `BlockUtil.packDifferenceInPosition(pos, to, 16, 8, 16)`.
            let packed = ((to[0] - pos[0] + 16) & 0xff) << 16
                | ((to[1] - pos[1] + 8) & 0xff) << 8
                | ((to[2] - pos[2] + 16) & 0xff);
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 2015, pos, packed, false),
            );
            self.set_block(to, s);
            self.set_block(pos, AIR);
            self.wake_near(pos);
            self.wake_near(to);
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candles_and_pots_map_both_ways() {
        assert_eq!(
            candle_cake("minecraft:red_candle").as_deref(),
            Some("minecraft:red_candle_cake")
        );
        assert_eq!(candle_cake("minecraft:torch"), None);
        assert_eq!(
            cake_candle("minecraft:candle_cake"),
            Some("minecraft:candle")
        );
        assert_eq!(cake_candle("minecraft:cake"), None);
        for plant in ["minecraft:poppy", "minecraft:flowering_azalea"] {
            let pot = potted(plant).unwrap();
            assert_eq!(plant_in_pot(&pot).as_deref(), Some(plant));
        }
        assert_eq!(
            potted("minecraft:azalea").as_deref(),
            Some("minecraft:potted_azalea_bush")
        );
    }

    #[test]
    fn bell_rings_only_from_its_side() {
        // Напольный — в плоскости `facing`, настенный — поперёк.
        assert!(bell_hit(2, "north", "floor", 0.5));
        assert!(!bell_hit(4, "north", "floor", 0.5));
        assert!(bell_hit(4, "north", "single_wall", 0.5));
        assert!(!bell_hit(2, "north", "double_wall", 0.5));
        assert!(bell_hit(5, "north", "ceiling", 0.5));
        assert!(!bell_hit(1, "north", "ceiling", 0.5));
        assert!(!bell_hit(2, "north", "floor", 0.9));
    }
}
