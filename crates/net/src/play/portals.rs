//! Порталы Ада и Края.

use super::*;

/// Сколько тиков после перехода портал молчит: `Player.getDimensionChangingDelay`.
pub const PORTAL_COOLDOWN: u64 = 10;

/// Итог `PlayerPortalEvent`: куда и как искать выход.
pub(super) struct PortalExit {
    pub(super) pos: [f64; 3],
    pub(super) look: (f32, f32),
    pub(super) dim: Dimension,
    pub(super) search: i32,
    pub(super) create: bool,
}

/// `BlockPos.spiralAround(center, radius, EAST, SOUTH)` по x/z: центр, затем
/// витки квадратной спирали; порядок важен — при равных расстояниях
/// `createPortal` берёт первое найденное место.
pub(super) fn spiral_around(center: [i32; 2], radius: i32) -> Vec<[i32; 2]> {
    // Восток (+x), юг (+z), запад, север.
    const DIRS: [[i32; 2]; 4] = [[1, 0], [0, 1], [-1, 0], [0, -1]];
    let legs = 4 * radius;
    let (mut leg, mut leg_size, mut leg_index) = (-1i32, 0i32, 0i32);
    let mut last = [center[0], center[1] + 1];
    let mut out = Vec::new();
    loop {
        let d = DIRS[((leg + 4) % 4) as usize];
        let cursor = [last[0] + d[0], last[1] + d[1]];
        last = cursor;
        if leg_index >= leg_size {
            if leg >= legs {
                return out;
            }
            leg += 1;
            leg_index = 0;
            leg_size = leg / 2 + 1;
        }
        leg_index += 1;
        out.push(cursor);
    }
}

/// Горизонтальный след рамки 4×5 и, для запасного варианта, очищаемой
/// площадки 2×3. Проверяются все блоки, которые `create_portal` меняет.
pub(super) fn portal_footprint_in_border(
    border: &commands::state::WorldBorder,
    now: i64,
    at: [i32; 3],
    axis_x: bool,
    fallback: bool,
) -> bool {
    let [x, _, z] = at;
    let (min, max) = match (axis_x, fallback) {
        (true, false) => ([x - 1, z], [x + 2, z]),
        (false, false) => ([x, z - 1], [x, z + 2]),
        (true, true) => ([x - 1, z - 1], [x + 2, z + 1]),
        (false, true) => ([x - 1, z - 1], [x + 1, z + 2]),
    };
    border.contains_box(now, min, max)
}

pub(super) fn fallback_portal_origin(
    border: &commands::state::WorldBorder,
    now: i64,
    origin: [i32; 3],
    axis_x: bool,
    y: i32,
) -> Option<[i32; 3]> {
    let dir = if axis_x { [1, 0] } else { [0, 1] };
    spiral_around([origin[0], origin[2]], 16)
        .into_iter()
        .map(|[x, z]| [x - dir[0], y, z - dir[1]])
        .find(|&at| portal_footprint_in_border(border, now, at, axis_x, true))
}

/// `PortalShape.getRelativePosition`: доля по ширине и высоте
/// портала и смещение поперёк от середины блока.
pub(super) fn portal_relative(
    area: &crate::redstone::PortalRect,
    pos: [f64; 3],
    size: (f64, f64),
) -> (f64, f64, f64) {
    let (along, across) = if area.along_x { (0, 2) } else { (2, 0) };
    let min = area.bottom_left;
    let width = area.width as f64 - size.0;
    let height = area.height as f64 - size.1;
    let right = if width > 0.0 {
        let start = min[along] as f64 + size.0 / 2.0;
        ((pos[along] - start) / width).clamp(0.0, 1.0)
    } else {
        0.5
    };
    let up = if height > 0.0 {
        ((pos[1] - min[1] as f64) / height).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let forward = pos[across] - (min[across] as f64 + 0.5);
    (right, up, forward)
}

#[own_unit]
impl PlayPlan {
    /// Огонь в пустой клетке или ТНТ в указанной клетке.
    /// `BaseFireBlock.onPlace`: огонь в пустой рамке портала её зажигает.
    ///
    /// Рамка ищется обеими осями (сначала та, что «вдоль» взгляда): в ванили
    /// предпочтение даётся оси, поперёк которой стоит игрок, но поджиг через
    /// рамку работает при любой.
    pub(crate) fn try_light_portal(&self, pos: [i32; 3], _age: u8) -> bool {
        let pl = &self.survival.placement;
        // `findEmptyPortalShape`: внутри рамки ещё ни одного блока портала.
        let empty = |at: &[i32; 3]| self.block(*at).is_some_and(|s| !pl.support.is_portal(s));
        let Some(rect) = [true, false]
            .into_iter()
            .filter_map(|along_x| self.portal_shape(pos, along_x))
            .find(|rect| rect.blocks().iter().all(empty))
        else {
            return false;
        };
        let Some(portal) = pl.default_state("minecraft:nether_portal") else {
            return false;
        };
        let Some(portal) = pl.with_prop(portal, "axis", rect.axis()) else {
            return false;
        };
        if !self.portal_create_event("FIRE", || {
            rect.blocks().into_iter().map(|at| (at, portal)).collect()
        }) {
            return false;
        }
        for at in rect.blocks() {
            self.set_block(at, portal);
        }
        true
    }

    /// `PortalShape.findAnyShape` вдоль X или Z.
    fn portal_shape(&self, pos: [i32; 3], along_x: bool) -> Option<crate::redstone::PortalRect> {
        // Тег `nether_portal_frame`: плачущий обсидиан рамкой не служит.
        let frame = |p: [i32; 3]| {
            self.block(p)
                .is_some_and(|s| self.state_name(s) == "minecraft:obsidian")
        };
        let empty = |p: [i32; 3]| {
            self.block(p).is_some_and(|s| {
                let n = self.state_name(s);
                n.ends_with("air")
                    || n == "minecraft:fire"
                    || n == "minecraft:soul_fire"
                    || n == "minecraft:nether_portal"
            })
        };
        crate::redstone::portal_shape(pos, self.min_y(), along_x, frame, empty)
    }

    /// `PortalShape.isComplete` для клетки портала `pos`.
    pub(super) fn portal_complete(&self, pos: [i32; 3], along_x: bool) -> bool {
        let pl = &self.survival.placement;
        self.portal_shape(pos, along_x).is_some_and(|rect| {
            rect.blocks()
                .into_iter()
                .all(|at| self.block(at).is_some_and(|s| pl.support.is_portal(s)))
        })
    }

    /// `NetherPortalBlock.entityInside`: игрок, стоящий в портале, переходит.
    pub(super) fn scan_portals(&self) {
        let here = self.active_dim();
        let players: Vec<(Uuid, [f64; 3], i32)> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            // Миры тикают по очереди: каждый считает время только своим.
            .filter(|p| p.collects && p.dimension == here)
            .map(|p| (p.entry.uuid, p.pos, p.entry.game_mode))
            .collect();
        for (uuid, feet, mode) in players {
            self.portal_at(uuid, feet, mode);
        }
    }

    /// Шаг `scan_portals` для одного игрока в его измерении — как
    /// `Entity.setAsInsidePortal` + `handlePortal` с `PortalProcessor`:
    /// время в портале копится по тику и тает на 4 вне его; переход, когда
    /// оно достигло задержки (`players_nether_portal_default_delay` 80,
    /// в творческом `…_creative_delay` 0; у портала Края и шлюза — 0). После
    /// перехода кулдаун `Player.getDimensionChangingDelay` (10 тиков), и пока
    /// игрок стоит в портале, он обновляется: обратно — только выйдя и зайдя.
    pub(super) fn portal_at(&self, uuid: Uuid, feet: [f64; 3], mode: i32) {
        let at = [
            feet[0].floor() as i32,
            feet[1].floor() as i32,
            feet[2].floor() as i32,
        ];
        // Коробка игрока задевает клетку ног и над ней.
        let portal = [at, [at[0], at[1] + 1, at[2]]].into_iter().find_map(|p| {
            let name = self.state_name(self.block(p)?);
            matches!(
                name,
                "minecraft:nether_portal" | "minecraft:end_portal" | "minecraft:end_gateway"
            )
            .then(|| (p, name))
        });
        let now = self.game_time.load(Ordering::Relaxed) as u64;
        let Some((at, name)) = portal else {
            let mut times = self.portal_time.lock().unwrap();
            if let Some(t) = times.get_mut(&uuid) {
                *t = t.saturating_sub(4);
                if *t == 0 {
                    times.remove(&uuid);
                }
            }
            return;
        };
        {
            let mut cd = self.portal_cooldown.lock().unwrap();
            if cd.get(&uuid).is_some_and(|until| *until > now) {
                cd.insert(uuid, now + PORTAL_COOLDOWN);
                return;
            }
        }
        if name == "minecraft:nether_portal"
            && !self.rule_flag("allow_entering_nether_using_portals")
        {
            return;
        }
        if self.portal_enter_cancelled(&format!("P:{uuid}"), name, at) {
            return;
        }
        let delay = match name {
            "minecraft:nether_portal" => {
                let rule = if matches!(mode, 1 | 3) {
                    "players_nether_portal_creative_delay"
                } else {
                    "players_nether_portal_default_delay"
                };
                self.rule_number(rule).max(0) as u32
            }
            _ => 0,
        };
        {
            let mut times = self.portal_time.lock().unwrap();
            let t = times.entry(uuid).or_insert(0);
            let ready = *t >= delay;
            *t += 1;
            if !ready {
                return;
            }
            times.remove(&uuid);
        }
        self.portal_cooldown
            .lock()
            .unwrap()
            .insert(uuid, now + PORTAL_COOLDOWN);
        let from = self.active_dim();
        let look = self.player_at(uuid).map_or((0.0, 0.0), |p| (p.1, p.2));
        match name {
            "minecraft:end_gateway" => {
                let Some(exit) = self.gateway_exit(at) else {
                    return;
                };
                let Some(e) =
                    self.portal_event(uuid, "END_GATEWAY", (exit, look.0, look.1, from), 0)
                else {
                    return;
                };
                self.switch_player_dimension_look(uuid, e.dim, e.pos, e.look);
            }
            "minecraft:end_portal" => {
                if let Some((exit, to)) = self.end_travel(uuid, from) {
                    let Some(e) =
                        self.portal_event(uuid, "END_PORTAL", (exit, look.0, look.1, to), 0)
                    else {
                        return;
                    };
                    self.switch_player_dimension_look(uuid, e.dim, e.pos, e.look);
                }
            }
            _ => {
                let Some((exit, to, turn)) = self.nether_travel(uuid, feet, from, at) else {
                    return;
                };
                self.switch_player_dimension_turned(uuid, to, exit, turn);
            }
        }
    }

    /// `EndPortalBlock`: в Край — на обсидиановую площадку у (100, 49, 0);
    /// из Края — на точку возрождения, а в первый раз сначала титры
    /// (`showEndCredits`, переход после `PERFORM_RESPAWN`).
    pub(super) fn end_travel(&self, uuid: Uuid, from: Dimension) -> Option<([f64; 3], Dimension)> {
        if from != Dimension::End {
            if !self.has_dimension(Dimension::End) {
                return None;
            }
            self.end_platform([100, 49, 0]);
            return Some(([100.5, 49.0, 0.5], Dimension::End));
        }
        if self.seen_credits.lock().unwrap().insert(uuid) {
            self.won_game.lock().unwrap().insert(uuid);
            self.push_control(uuid, Control::Credits);
            return None;
        }
        let at = self.respawn_target(uuid, false);
        if at.missing {
            self.spawn_points.lock().unwrap().insert(uuid, None);
        }
        Some((at.pos, at.dim))
    }

    /// `TheEndGatewayBlockEntity.getPortalPosition`: точный выход — середина
    /// низа `exit_portal`, иначе самый высокий блок рядом с ним. Шлюз без
    /// выхода находит остров и ставит там обратный; `None` — вне Края. Без
    /// блок-сущности выход у площадки (100, 50, 0).
    pub(super) fn gateway_exit(&self, at: [i32; 3]) -> Option<[f64; 3]> {
        let middle = |p: [i32; 3]| {
            [
                f64::from(p[0]) + 0.5,
                f64::from(p[1]),
                f64::from(p[2]) + 0.5,
            ]
        };
        let Some(mut be) = self
            .block_entity(at)
            .filter(|b| b.id == "minecraft:end_gateway")
        else {
            return Some(middle([100, 50, 0]));
        };
        let exit = be
            .nbt
            .get("exit_portal")
            .and_then(|t| t.as_int_array())
            .and_then(|a| <[i32; 3]>::try_from(a).ok());
        let exact = be
            .nbt
            .get("ExactTeleport")
            .and_then(|t| t.as_i64())
            .is_some_and(|v| v != 0);
        let exit = match exit {
            Some(exit) => exit,
            None if self.active_dim() != Dimension::End => return None,
            None => {
                let mut exit = self.outer_island(at);
                exit[1] += 10;
                self.return_gateway(exit, at);
                let tag = chunkwake_world::nbt::Tag::IntArray(exit.to_vec());
                be.nbt.insert("exit_portal".into(), tag);
                self.set_block_entity(at, Some(be));
                exit
            }
        };
        if exact {
            return Some(middle(exit));
        }
        // `findExitPosition`: бедрок оправы и сам столбец шлюза не в счёт.
        self.arrive_near(exit, 5);
        let [x, y, z] = self.tallest_block([exit[0], exit[1] + 2, exit[2]], 5, false);
        Some(middle([x, y + 1, z]))
    }

    /// Чанки вокруг места прибытия: ваниль грузит их чтением блока.
    fn arrive_near(&self, at: [i32; 3], reach: i32) {
        for x in (at[0] - reach) >> 4..=(at[0] + reach) >> 4 {
            for z in (at[2] - reach) >> 4..=(at[2] + reach) >> 4 {
                self.load_chunk(x, z, true);
            }
        }
    }

    /// Обратный шлюз `EndGatewayFeature.knownExit(from, false)`.
    fn return_gateway(&self, at: [i32; 3], from: [i32; 3]) {
        let name = "minecraft:end_gateway_delayed";
        self.arrive_near(at, 1);
        commands::place_cmd::grow_feature(self, name, at, 0, true);
        if let Some(mut be) = self.block_entity(at) {
            let tag = chunkwake_world::nbt::Tag::IntArray(from.to_vec());
            be.nbt.insert("exit_portal".into(), tag);
            self.set_block_entity(at, Some(be));
        }
    }

    /// `findOrCreateValidTeleportPos`: остров в 1024 блоках от центра по лучу
    /// через шлюз; пусто — вырастает новый.
    fn outer_island(&self, gateway: [i32; 3]) -> [i32; 3] {
        let (dx, dz) = (f64::from(gateway[0]), f64::from(gateway[2]));
        let len = dx.hypot(dz);
        // `Vec3.normalize`: у самого центра направления нет.
        let (dx, dz) = if len < 1.0e-5 {
            (0.0, 0.0)
        } else {
            (dx / len, dz / len)
        };
        let chunk = |r: f64| {
            let cell = |v: f64| (v * r / 16.0).floor() as i32;
            (cell(dx), cell(dz))
        };
        let empty = |r: f64| {
            let (x, z) = chunk(r);
            self.load_chunk(x, z, true);
            self.chunk_top(x, z).is_none()
        };
        let mut r = 1024.0;
        for _ in 0..16 {
            if empty(r) {
                break;
            }
            r -= 16.0;
        }
        for _ in 0..16 {
            if !empty(r) {
                break;
            }
            r += 16.0;
        }
        let (cx, cz) = chunk(r);
        self.load_chunk(cx, cz, true);
        let spot = self.island_spot(cx, cz).unwrap_or_else(|| {
            let cell = |v: f64| (v * r + 0.5).floor() as i32;
            let at = [cell(dx), 75, cell(dz)];
            self.arrive_near(at, 8);
            // `BlockPos.asLong`.
            let [x, y, z] = at.map(i64::from);
            let seed = (x & 0x3ff_ffff) << 38 | (z & 0x3ff_ffff) << 12 | (y & 0xfff);
            commands::place_cmd::grow_feature(self, "minecraft:end_island", at, seed, true);
            at
        });
        self.arrive_near(spot, 16);
        self.tallest_block(spot, 16, true)
    }

    /// Верх самой высокой непустой секции чанка.
    fn chunk_top(&self, cx: i32, cz: i32) -> Option<i32> {
        let world = self.dim_state().edited.read().unwrap();
        let (column, _) = world.get(&(cx, cz))?;
        let filled = column.sections.iter().rposition(|s| s.non_air() > 0)?;
        Some(self.min_y() + filled as i32 * 16 + 15)
    }

    /// `findValidSpawnInChunk`: ближайший к (0, 0, 0) камень Края от высоты 30
    /// с двумя свободными клетками сверху.
    fn island_spot(&self, cx: i32, cz: i32) -> Option<[i32; 3]> {
        let top = self.chunk_top(cx, cz)?;
        let block = |p| self.with_world(|w| w.block(p));
        let free = |p| !block(p).is_some_and(|s| self.full_cube(s));
        let mut best: Option<(f64, [i32; 3])> = None;
        for z in cz * 16..cz * 16 + 16 {
            for y in 30..=top {
                for x in cx * 16..cx * 16 + 16 {
                    let stone = block([x, y, z])
                        .is_some_and(|s| self.state_name(s) == "minecraft:end_stone");
                    if !stone || !free([x, y + 1, z]) || !free([x, y + 2, z]) {
                        continue;
                    }
                    let d = [x, y, z].map(|v| (f64::from(v) + 0.5).powi(2));
                    let d = d[0] + d[1] + d[2];
                    if best.is_none_or(|(b, _)| d < b) {
                        best = Some((d, [x, y, z]));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    /// `findTallestBlock`: самый высокий полный блок квадрата; нет — `around`.
    fn tallest_block(&self, around: [i32; 3], dist: i32, bedrock: bool) -> [i32; 3] {
        let floor = self.min_y();
        let ceiling = ((around[0] - dist) >> 4..=(around[0] + dist) >> 4)
            .flat_map(|x| ((around[2] - dist) >> 4..=(around[2] + dist) >> 4).map(move |z| (x, z)))
            .filter_map(|(x, z)| self.chunk_top(x, z))
            .max()
            .unwrap_or(floor);
        let mut best: Option<[i32; 3]> = None;
        for dx in -dist..=dist {
            for dz in -dist..=dist {
                if dx == 0 && dz == 0 && !bedrock {
                    continue;
                }
                let (x, z) = (around[0] + dx, around[2] + dz);
                let low = best.map_or(floor, |b| b[1]);
                let found = (low + 1..=ceiling).rev().find(|&y| {
                    self.with_world(|w| w.block([x, y, z])).is_some_and(|s| {
                        s != AIR
                            && self.full_cube(s)
                            && (bedrock || self.state_name(s) != "minecraft:bedrock")
                    })
                });
                if let Some(y) = found {
                    best = Some([x, y, z]);
                }
            }
        }
        best.unwrap_or(around)
    }

    /// `EndPlatformFeature.createEndPlatform`: обсидиан 5×5 под точкой и
    /// три слоя воздуха над ним.
    pub(super) fn end_platform(&self, origin: [i32; 3]) {
        let pl = &self.survival.placement;
        let Some(obsidian) = pl.default_state("minecraft:obsidian") else {
            return;
        };
        if !with_dim(Dimension::End, || {
            self.portal_create_event("END_PLATFORM", || {
                (-2..=2)
                    .flat_map(|dz| (-2..=2).map(move |dx| (dx, dz)))
                    .map(|(dx, dz)| ([origin[0] + dx, origin[1] - 1, origin[2] + dz], obsidian))
                    .collect()
            })
        }) {
            return;
        }
        for dz in -2..=2 {
            for dx in -2..=2 {
                for dy in -1..3 {
                    let p = [origin[0] + dx, origin[1] + dy, origin[2] + dz];
                    let want = if dy == -1 { obsidian } else { AIR };
                    if self.block_in(Dimension::End, p) != Some(want) {
                        self.set_block_in(Dimension::End, p, want);
                    }
                }
            }
        }
    }

    /// `EnderEyeItem.useOn`: глаз в рамку, и если кольцо из двенадцати рамок
    /// с глазами сошлось — портал 3×3 внутри.
    /// `ServerLevel.globalLevelEvent`: 1023, 1028 и 1038.
    ///
    /// Правило включено — пакет с `global` каждому игроку, точка звука не
    /// дальше 32 блоков от него в сторону события (в другом измерении — у ног).
    /// Выключено — обычный `levelEvent` на 64 блока в этом измерении, без флага:
    /// клиент эти три звука тогда не играет.
    pub fn global_level_event(&self, event: i32, pos: [i32; 3], data: i32) {
        let here = self.active_dim();
        let players: Vec<(Uuid, [f64; 3], Dimension)> = self
            .hub
            .players
            .lock()
            .unwrap()
            .iter()
            .map(|(id, p)| (*id, p.pos, p.dimension))
            .collect();
        let global = self.rule_flag("global_sound_events");
        for (id, feet, dim) in players {
            let (at, flag) = if global {
                (global_sound_block(pos, feet, dim == here), true)
            } else if dim == here && hears_local_level_event(pos, feet) {
                (pos, false)
            } else {
                continue;
            };
            self.global_sounds
                .lock()
                .unwrap()
                .push((id, event, at, flag));
            self.send_to(
                id,
                play::level_event(self.ids.level_event, event, at, data, flag),
            );
        }
    }

    pub(crate) fn insert_ender_eye(&self, pos: [i32; 3]) -> bool {
        let pl = &self.survival.placement;
        let Some(state) = self.block(pos) else {
            return false;
        };
        if self.state_name(state) != "minecraft:end_portal_frame"
            || pl.prop(state, "eye") != Some("false")
        {
            return false;
        }
        let Some(filled) = pl.with_prop(state, "eye", "true") else {
            return false;
        };
        self.set_block(pos, filled);
        self.wake_near(pos);
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 1503, pos, 0, false),
        );
        if let Some(min) = self.end_portal_ring(pos)
            && let Some(portal) = pl.default_state("minecraft:end_portal")
        {
            for x in 0..3 {
                for z in 0..3 {
                    self.set_block([min[0] + x, min[1], min[2] + z], portal);
                }
            }
            let at = [min[0] + 1, min[1], min[2] + 1];
            self.global_level_event(1038, at, 0);
        }
        true
    }

    /// `EndPortalFrameBlock.getOrCreatePortalShape().find`: угол 3×3 внутри
    /// кольца рамок с глазами вокруг `pos`.
    ///
    /// Шаблон ищется во всех восьми ориентациях, а направления рамок в нём
    /// абсолютные, поэтому годится любое кольцо, где рамки каждой стороны
    /// смотрят одинаково, противоположные стороны — встречно, а соседние —
    /// поперёк (внутрь, наружу и смешанные варианты).
    pub(super) fn end_portal_ring(&self, pos: [i32; 3]) -> Option<[i32; 3]> {
        const DIRS: [&str; 4] = ["north", "east", "south", "west"];
        let pl = &self.survival.placement;
        let facing = |p: [i32; 3]| -> Option<usize> {
            let s = self.block(p)?;
            if self.state_name(s) != "minecraft:end_portal_frame"
                || pl.prop(s, "eye") != Some("true")
            {
                return None;
            }
            DIRS.iter().position(|d| Some(*d) == pl.prop(s, "facing"))
        };
        let y = pos[1];
        for mx in pos[0] - 3..=pos[0] + 1 {
            'z: for mz in pos[2] - 3..=pos[2] + 1 {
                // Стороны: север, юг, запад, восток.
                let sides: [[[i32; 3]; 3]; 4] = [
                    std::array::from_fn(|i| [mx + i as i32, y, mz - 1]),
                    std::array::from_fn(|i| [mx + i as i32, y, mz + 3]),
                    std::array::from_fn(|i| [mx - 1, y, mz + i as i32]),
                    std::array::from_fn(|i| [mx + 3, y, mz + i as i32]),
                ];
                if !sides.iter().flatten().any(|p| *p == pos) {
                    continue;
                }
                let mut f = [0usize; 4];
                for (k, side) in sides.iter().enumerate() {
                    let first = facing(side[0]);
                    let Some(first) = first else { continue 'z };
                    if side[1..].iter().any(|p| facing(*p) != Some(first)) {
                        continue 'z;
                    }
                    f[k] = first;
                }
                if (f[0] + 2) % 4 == f[1] && (f[2] + 2) % 4 == f[3] && f[0] % 2 != f[2] % 2 {
                    return Some([mx, y, mz]);
                }
            }
        }
        None
    }

    /// `NetherPortalBlock.getPortalDestination`: точка выхода и мир.
    ///
    /// Позиция игрока масштабируется (`getTeleportationScale`, высота та же),
    /// у неё ищется готовый портал (`PortalForcer.findClosestPortalPosition`),
    /// иначе строится новый (`createPortal`) с осью входного. Игрок выходит в
    /// том же месте портала, что и вошёл (`getRelativePortalPosition`), с
    /// поворотом на 90°, если оси порталов разные. Возвращает точку, мир и
    /// добавку к повороту.
    pub(super) fn nether_travel(
        &self,
        uuid: Uuid,
        feet: [f64; 3],
        from: Dimension,
        entry: [i32; 3],
    ) -> Option<([f64; 3], Dimension, f32)> {
        let look = self.player_at(uuid).map_or((0.0, 0.0), |p| (p.1, p.2));
        self.nether_exit(
            feet,
            (PLAYER_WIDTH, PLAYER_HEIGHT),
            from,
            entry,
            &format!("P:{uuid}"),
            |rough, to, search| {
                self.portal_event(uuid, "NETHER_PORTAL", (rough, look.0, look.1, to), search)
            },
        )
    }

    /// То же для любой сущности размера `size`; `event` — событие портала с
    /// примерной точкой, миром и радиусом поиска.
    pub(super) fn nether_exit(
        &self,
        feet: [f64; 3],
        size: (f64, f64),
        from: Dimension,
        entry: [i32; 3],
        token: &str,
        event: impl FnOnce([f64; 3], Dimension, i32) -> Option<PortalExit>,
    ) -> Option<([f64; 3], Dimension, f32)> {
        let to = match (from, self.has_dimension(Dimension::Nether)) {
            (Dimension::Overworld, true) => Dimension::Nether,
            (Dimension::Nether, _) => Dimension::Overworld,
            _ => return None,
        };
        let to = self.portal_ready(token, to)?;
        let pl = &self.survival.placement;
        let entry_state = self.block_in(from, entry)?;
        let entry_axis_x = pl.prop(entry_state, "axis") != Some("z");
        let scale = from.coordinate_scale(to);
        let now = self.game_time.load(Ordering::Relaxed);
        let approx = self
            .vars
            .border_at(to, now)
            .clamp_to_bounds(now, [feet[0] * scale, feet[1], feet[2] * scale]);
        // Paper: событие до поиска, с примерной точкой; плагин может
        // отменить переход, сменить цель, радиус поиска и запретить постройку.
        let rough = [approx[0] as f64, approx[1] as f64, approx[2] as f64];
        let search = if to == Dimension::Nether { 16 } else { 128 };
        let e = event(rough, to, search)?;
        let (to, approx) = if e.pos != rough || e.dim != to {
            let p = e.pos.map(|v| v.floor() as i32);
            (e.dim, p)
        } else {
            (to, approx)
        };
        let exit = match self.closest_portal(to, approx, e.search) {
            Some(pos) => self.portal_rect_around(to, pos)?,
            None if e.create => self.create_portal(to, approx, entry_axis_x)?,
            None => return None,
        };
        // `getDimensionTransitionFromExit` + `createDimensionTransition`.
        let (right, up, forward) = match self.portal_rect_around(from, entry) {
            Some(area) => portal_relative(&area, feet, size),
            None => (0.5, 0.0, 0.0),
        };
        let (w, h) = size;
        let offset_right = w / 2.0 + (exit.width as f64 - w) * right;
        let offset_up = (exit.height as f64 - h) * up;
        let offset_forward = 0.5 + forward;
        let [x, y, z] = exit.bottom_left;
        let target = if exit.along_x {
            [
                x as f64 + offset_right,
                y as f64 + offset_up,
                z as f64 + offset_forward,
            ]
        } else {
            [
                x as f64 + offset_forward,
                y as f64 + offset_up,
                z as f64 + offset_right,
            ]
        };
        let turn = if exit.along_x == entry_axis_x {
            0.0
        } else {
            90.0
        };
        Some((target, to, turn))
    }

    /// `PortalForcer.findClosestPortalPosition`: блок портала из точек
    /// интереса в квадрате 16 (в Ад) или 128 (в оверворлд) по x/z на любой
    /// высоте; ближайший, при равенстве — ниже.
    pub(super) fn closest_portal(
        &self,
        dim: Dimension,
        around: [i32; 3],
        radius: i32,
    ) -> Option<[i32; 3]> {
        let now = self.game_time.load(Ordering::Relaxed);
        let border = self.vars.border_at(dim, now);
        // `ensureLoadedAndValid`: чанки квадрата с порталами читаются с диска.
        with_dim(dim, || {
            let corner = |by: i32| ((around[0] + by) >> 4, (around[2] + by) >> 4);
            self.ensure_saved_with(corner(-radius), corner(radius), "minecraft:nether_portal");
        });
        let candidates: Vec<[i32; 3]> = {
            let map = self.dims.get(&dim)?.pois.lock().unwrap();
            let (c0, c1) = ((around[0] - radius) >> 4, (around[0] + radius) >> 4);
            let (d0, d1) = ((around[2] - radius) >> 4, (around[2] + radius) >> 4);
            let mut out = Vec::new();
            for cx in c0..=c1 {
                for cz in d0..=d1 {
                    let Some(list) = map.get(&(cx, cz)) else {
                        continue;
                    };
                    out.extend(
                        list.iter()
                            .filter(|(pos, kind)| {
                                *kind == "minecraft:nether_portal"
                                    && (pos[0] - around[0]).abs() <= radius
                                    && (pos[2] - around[2]).abs() <= radius
                            })
                            .map(|(pos, _)| *pos),
                    );
                }
            }
            out
        };
        let dist = |p: &[i32; 3]| -> i64 {
            (0..3)
                .map(|i| (p[i] as i64 - around[i] as i64).pow(2))
                .sum()
        };
        candidates
            .into_iter()
            .filter(|p| {
                border.contains_block(now, *p)
                    && self
                        .block_in(dim, *p)
                        .is_some_and(|s| self.state_name(s) == "minecraft:nether_portal")
            })
            .min_by(|a, b| dist(a).cmp(&dist(b)).then(a[1].cmp(&b[1])))
    }

    /// `BlockUtil.getLargestRectangleAround` для портала: низ-лево и размеры
    /// области того же состояния вокруг блока.
    pub(super) fn portal_rect_around(
        &self,
        dim: Dimension,
        pos: [i32; 3],
    ) -> Option<crate::redstone::PortalRect> {
        let state = self.block_in(dim, pos)?;
        let along_x = self.survival.placement.prop(state, "axis") != Some("z");
        let same = |p: [i32; 3]| self.block_in(dim, p) == Some(state);
        let step = |p: [i32; 3], n: i32| {
            if along_x {
                [p[0] + n, p[1], p[2]]
            } else {
                [p[0], p[1], p[2] + n]
            }
        };
        let mut low = pos;
        let mut n = 0;
        while n < 21 && same([low[0], low[1] - 1, low[2]]) {
            low[1] -= 1;
            n += 1;
        }
        let mut n = 0;
        while n < 21 && same(step(low, -1)) {
            low = step(low, -1);
            n += 1;
        }
        let mut width = 1;
        while width < 21 && same(step(low, width)) {
            width += 1;
        }
        let mut height = 1;
        while height < 21
            && (0..width).all(|w| same([step(low, w)[0], low[1] + height, step(low, w)[2]]))
        {
            height += 1;
        }
        Some(crate::redstone::PortalRect {
            bottom_left: low,
            width,
            height,
            along_x,
        })
    }

    /// `PortalForcer.createPortal`: по спирали радиуса 16 вокруг точки
    /// ищется столбец, где рамка 4×5 встаёт на твёрдое в пустоте («полное»
    /// место — с запасом по обе стороны, иначе «частичное»); выше логической
    /// высоты мира портал не ставится. Не нашлось — площадка из обсидиана
    /// 3×2 на высоте `clamp(y, 70, верх − 9)`. След всех новых блоков
    /// должен полностью попадать внутрь границы мира.
    pub(super) fn create_portal(
        &self,
        dim: Dimension,
        origin: [i32; 3],
        axis_x: bool,
    ) -> Option<crate::redstone::PortalRect> {
        let pl = &self.survival.placement;
        let obsidian = pl.default_state("minecraft:obsidian")?;
        let portal = pl.with_prop(
            pl.default_state("minecraft:nether_portal")?,
            "axis",
            if axis_x { "x" } else { "z" },
        )?;
        let min_y = self.min_y_of(dim);
        let height = self.template_of(dim)?.height() as i32;
        let max_y = min_y + height - 1;
        let logical = if dim == Dimension::Nether {
            128
        } else {
            height
        };
        let max_placeable = max_y.min(min_y + logical - 1);
        let now = self.game_time.load(Ordering::Relaxed);
        let border = self.vars.border_at(dim, now);
        // Направление вдоль оси (+x или +z) и по часовой от него.
        let dir = if axis_x { [1, 0] } else { [0, 1] };
        let cw = if axis_x { [0, 1] } else { [-1, 0] };
        let replaceable = self.survival.block_tags.get("minecraft:replaceable");
        let can_replace = |p: [i32; 3]| {
            self.block_in(dim, p).is_some_and(|s| {
                let name = self.state_name(s);
                replaceable.is_some_and(|t| t.contains(name))
                    && !matches!(
                        name,
                        "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column"
                    )
                    && pl.prop(s, "waterlogged") != Some("true")
            })
        };
        let solid = |p: [i32; 3]| {
            self.block_in(dim, p)
                .is_some_and(|s| chunkwake_world::has_flag(s, chunkwake_world::flags::SOLID))
        };
        let blocks_motion = |p: [i32; 3]| {
            self.block_in(dim, p).is_some_and(|s| {
                let name = self.state_name(s);
                chunkwake_world::has_flag(s, chunkwake_world::flags::SOLID)
                    || matches!(
                        name,
                        "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column"
                    )
                    || pl.prop(s, "waterlogged") == Some("true")
            })
        };
        let host = |o: [i32; 3], offset: i32| {
            for w in -1..3 {
                for h in -1..4 {
                    let p = [
                        o[0] + dir[0] * w + cw[0] * offset,
                        o[1] + h,
                        o[2] + dir[1] * w + cw[1] * offset,
                    ];
                    if h < 0 && !solid(p) {
                        return false;
                    }
                    if h >= 0 && !can_replace(p) {
                        return false;
                    }
                }
            }
            true
        };
        let dist =
            |p: [i32; 3]| -> f64 { (0..3).map(|i| ((p[i] - origin[i]) as f64).powi(2)).sum() };
        let mut full: Option<([i32; 3], f64)> = None;
        let mut partial: Option<([i32; 3], f64)> = None;
        for [cx, cz] in spiral_around([origin[0], origin[2]], 16) {
            if !portal_footprint_in_border(&border, now, [cx, 0, cz], axis_x, false) {
                continue;
            }
            // `getHeight(MOTION_BLOCKING)`: над верхним блоком, что мешает
            // движению или держит жидкость.
            let mut top = min_y;
            for y in (min_y..=max_y).rev() {
                if blocks_motion([cx, y, cz]) {
                    top = y + 1;
                    break;
                }
            }
            let start = max_placeable.min(top);
            let mut y = start;
            while y >= min_y {
                if can_replace([cx, y, cz]) {
                    let first_empty = y;
                    while y > min_y && can_replace([cx, y - 1, cz]) {
                        y -= 1;
                    }
                    if y + 4 <= max_placeable {
                        let delta = first_empty - y;
                        if delta <= 0 || delta >= 3 {
                            let at = [cx, y, cz];
                            if host(at, 0) {
                                let d = dist(at);
                                if host(at, -1)
                                    && host(at, 1)
                                    && full.is_none_or(|(_, best)| best > d)
                                {
                                    full = Some((at, d));
                                }
                                if full.is_none() && partial.is_none_or(|(_, best)| best > d) {
                                    partial = Some((at, d));
                                }
                            }
                        }
                    }
                }
                y -= 1;
            }
        }
        let at = match full.or(partial) {
            Some((at, _)) => at,
            None => {
                let low = (min_y + 1).max(70);
                let high = max_placeable - 9;
                if high < low {
                    return None;
                }
                let at = fallback_portal_origin(
                    &border,
                    now,
                    origin,
                    axis_x,
                    origin[1].clamp(low, high),
                )?;
                for b in -1..2 {
                    for w in 0..2 {
                        for h in -1..3 {
                            let p = [
                                at[0] + w * dir[0] + b * cw[0],
                                at[1] + h,
                                at[2] + w * dir[1] + b * cw[1],
                            ];
                            self.set_block_in(dim, p, if h < 0 { obsidian } else { AIR });
                        }
                    }
                }
                at
            }
        };
        let cell = |w: i32, h: i32| [at[0] + w * dir[0], at[1] + h, at[2] + w * dir[1]];
        if !with_dim(dim, || {
            self.portal_create_event("NETHER_PAIR", || {
                (-1..3)
                    .flat_map(|w| (-1..4).map(move |h| (w, h)))
                    .map(|(w, h)| {
                        let frame = w == -1 || w == 2 || h == -1 || h == 3;
                        (cell(w, h), if frame { obsidian } else { portal })
                    })
                    .collect()
            })
        }) {
            return None;
        }
        for w in -1..3 {
            for h in -1..4 {
                if w == -1 || w == 2 || h == -1 || h == 3 {
                    self.set_block_in(
                        dim,
                        [at[0] + w * dir[0], at[1] + h, at[2] + w * dir[1]],
                        obsidian,
                    );
                }
            }
        }
        for w in 0..2 {
            for h in 0..3 {
                self.set_block_in(
                    dim,
                    [at[0] + w * dir[0], at[1] + h, at[2] + w * dir[1]],
                    portal,
                );
            }
        }
        Some(crate::redstone::PortalRect {
            bottom_left: at,
            width: 2,
            height: 3,
            along_x: axis_x,
        })
    }

    /// Меняет измерение игроку: `respawn` клиенту и пересылка чанков.
    /// `/tp` из команды: в `execute in <мир>` — переход в тот мир, как
    /// `Entity.teleport` в другой `ServerLevel`.
    pub(crate) fn command_teleport(&self, uuid: Uuid, pos: [f64; 3], yaw: f32, pitch: f32) -> bool {
        self.command_shift(
            uuid,
            crate::live::Shift {
                pos,
                yaw,
                pitch,
                relatives: 0,
                from: None,
                look: None,
            },
        )
    }

    /// `/tp` игрока: относительные поля и `facing` доходят до клиента.
    pub(crate) fn command_shift(&self, uuid: Uuid, shift: crate::live::Shift) -> bool {
        let crate::live::Shift {
            pos, yaw, pitch, ..
        } = shift;
        // `TeleportCommand.performTeleport` → `PlayerTeleportEvent` с `COMMAND`;
        // отмена — без переноса (команда всё равно сообщает об успехе, как Paper).
        let target = (pos, yaw, pitch, self.active_dim());
        let Some((pos, yaw, pitch, dim)) = self.teleport_event(uuid, "COMMAND", target) else {
            return true;
        };
        let here = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| p.dimension);
        if let Some(here) = here
            && here != dim
            && self.dims.contains_key(&dim)
        {
            self.switch_player_dimension_look(uuid, dim, pos, (yaw, pitch));
            return true;
        }
        if (pos, yaw, pitch) != (shift.pos, shift.yaw, shift.pitch) {
            // Плагин выбрал другое место.
            return self.teleport_player(uuid, pos, yaw, pitch);
        }
        self.push_control(uuid, Control::Shift(shift))
    }

    /// Переход с поворотом: взгляд сохраняется и доворачивается на `turn`
    /// (`Relative.ROTATION` у портала Ада).
    pub(super) fn switch_player_dimension_turned(
        &self,
        uuid: Uuid,
        to: Dimension,
        pos: [f64; 3],
        turn: f32,
    ) {
        let look = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map_or((turn, 0.0), |p| (p.yaw + turn, p.pitch));
        self.switch_player_dimension_look(uuid, to, pos, look);
    }

    /// Переход с заданным взглядом (`/tp` в другое измерение).
    pub(super) fn switch_player_dimension_look(
        &self,
        uuid: Uuid,
        to: Dimension,
        pos: [f64; 3],
        look: (f32, f32),
    ) {
        let mut from = to;
        let mut before = None;
        if let Some(p) = self.hub.players.lock().unwrap().get_mut(&uuid) {
            before = Some(p.pos);
            p.pos = pos;
            from = p.dimension;
            p.dimension = to;
        }
        if from != to {
            self.silence_locator(uuid, from);
            self.announce_locator(uuid);
        } else {
            self.move_locator(uuid);
        }
        // Активное измерение переключается только потому, что вся работа с
        // блоками идёт через него: `set_block`, генерация и поток чанков.
        // У игрока измерение уже своё (`Online::dimension`), но код мира
        // однопоточный — пока в Аду один игрок, этого достаточно.
        self.active.store(to.slot(), Ordering::Release);
        self.push_control(uuid, Control::DimensionChange(to, pos, look));
        self.changed_world(uuid, from, to);
        if let Some(before) = before {
            self.track_nether_travel(uuid, from, to, before, pos);
        }
    }

    /// `ServerPlayer.triggerDimensionChangeTriggers`: запоминаем точку входа в
    /// Нижний мир и при возврате в Верхний мир считаем горизонталь.
    pub(super) fn track_nether_travel(
        &self,
        uuid: Uuid,
        from: Dimension,
        to: Dimension,
        before: [f64; 3],
        after: [f64; 3],
    ) {
        let mut entries = self.nether_entry.lock().unwrap();
        if from == Dimension::Overworld && to == Dimension::Nether {
            entries.insert(uuid, before);
            return;
        }
        if from == Dimension::Nether && to == Dimension::Overworld {
            if let Some(entry) = entries.remove(&uuid) {
                let dx = after[0] - entry[0];
                let dz = after[2] - entry[2];
                drop(entries);
                self.advancement_nether_travel(uuid, (dx * dx + dz * dz).sqrt());
            }
            return;
        }
        if to != Dimension::Nether {
            entries.remove(&uuid);
        }
    }
}
