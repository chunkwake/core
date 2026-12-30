//! Пакеты состояния play (формат 26.3). ID передаются параметром.

use crate::configuration::write_nbt_string_root;
use crate::packets::ProfileProperty;
use crate::{Reader, Result, Writer};
use uuid::Uuid;

/// `CommonPlayerSpawnInfo` из login/respawn.
#[derive(Clone, Debug)]
pub struct SpawnInfo {
    /// Сетевой ID в реестре `dimension_type`.
    pub dimension_type: i32,
    /// Ключ измерения (`minecraft:overworld`).
    pub dimension: String,
    pub game_mode: u8,
    pub previous_game_mode: Option<u8>,
    pub is_flat: bool,
    /// Измерение и блок последней смерти: на них указывает компас восстановления.
    pub last_death: Option<(String, [i32; 3])>,
    pub portal_cooldown: i32,
    pub sea_level: i32,
}

#[derive(Clone, Debug)]
pub struct Login {
    pub entity_id: i32,
    pub hardcore: bool,
    pub dimensions: Vec<String>,
    pub max_players: i32,
    pub view_distance: i32,
    pub simulation_distance: i32,
    pub reduced_debug_info: bool,
    pub show_death_screen: bool,
    pub limited_crafting: bool,
    pub spawn: SpawnInfo,
    pub online_mode: bool,
    pub enforces_secure_chat: bool,
}

pub fn login(id: i32, l: &Login) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .i32(l.entity_id)
        .bool(l.hardcore)
        .var_int(l.dimensions.len() as i32);
    for d in &l.dimensions {
        w.string(d);
    }
    w.var_int(l.max_players)
        .var_int(l.view_distance)
        .var_int(l.simulation_distance)
        .bool(l.reduced_debug_info)
        .bool(l.show_death_screen)
        .bool(l.limited_crafting);
    write_spawn_info(&mut w, &l.spawn);
    w.bool(l.online_mode).bool(l.enforces_secure_chat);
    w.buf
}

/// `CommonPlayerSpawnInfo`: общий для `login` и `respawn`.
pub fn write_spawn_info(w: &mut Writer, s: &SpawnInfo) {
    w.var_int(s.dimension_type)
        .string(&s.dimension)
        .var_int(s.game_mode as i32)
        // OPTIONAL_VAR_INT: 0 — нет значения, иначе значение + 1.
        .var_int(s.previous_game_mode.map_or(0, |g| g as i32 + 1))
        .bool(s.is_flat)
        .bool(s.last_death.is_some());
    if let Some((dimension, pos)) = &s.last_death {
        w.string(dimension).i64(pack_block_pos(*pos));
    }
    w.var_int(s.portal_cooldown).var_int(s.sea_level);
}

/// Коды `ClientboundGameEventPacket.Type`.
pub mod game_event {
    /// `NO_RESPAWN_BLOCK_AVAILABLE`: «кровать или якорь недоступны».
    pub const NO_RESPAWN_BLOCK_AVAILABLE: u8 = 0;
    pub const CHANGE_GAME_MODE: u8 = 3;
    /// `WIN_GAME`: 0 — сразу респаун, 1 — титры.
    pub const WIN_GAME: u8 = 4;
    /// `GUARDIAN_ELDER_EFFECT`: вспышка проклятия древнего стража.
    pub const GUARDIAN_ELDER_EFFECT: u8 = 10;
    /// `IMMEDIATE_RESPAWN`: 0 — экран смерти, 1 — респаун сразу.
    pub const IMMEDIATE_RESPAWN: u8 = 11;
    /// `LIMITED_CRAFTING`: 1 — только открытые рецепты.
    pub const LIMITED_CRAFTING: u8 = 12;
    pub const LEVEL_CHUNKS_LOAD_START: u8 = 13;
}

pub fn game_event(id: i32, event: u8, param: f32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).u8(event).f32(param);
    w.buf
}

/// `ClientboundGameRuleValuesPacket`: карта `minecraft:правило` → строка значения.
///
/// Клиент просит её действием `REQUEST_GAMERULE_VALUES` и рисует редактор правил.
pub fn game_rule_values(id: i32, rules: &[(&str, &str)]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(rules.len() as i32);
    for (key, value) in rules {
        if key.contains(':') {
            w.string(key).string(value);
        } else {
            w.string(&format!("minecraft:{key}")).string(value);
        }
    }
    w.buf
}

pub fn set_chunk_cache_center(id: i32, x: i32, z: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(x).var_int(z);
    w.buf
}

/// `ClientboundSetChunkCacheRadiusPacket`: радиус обзора клиента в чанках.
pub fn set_chunk_cache_radius(id: i32, radius: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(radius);
    w.buf
}

/// `set_default_spawn_position`: измерение, `BlockPos` и угол взгляда спавна.
/// Без этого пакета Xaero не выбирает мир карты и не рисует тайлы.
pub fn set_default_spawn_position(
    id: i32,
    dimension: &str,
    pos: [i32; 3],
    yaw: f32,
    pitch: f32,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .string(dimension)
        .i64(pack_block_pos(pos))
        .f32(yaw)
        .f32(pitch);
    w.buf
}

/// Снимок границы для `initialize_border`.
#[derive(Clone, Copy, Debug)]
pub struct BorderState {
    pub center_x: f64,
    pub center_z: f64,
    /// Диаметр в начале анимации. Без анимации равен `new_size`.
    pub old_size: f64,
    pub new_size: f64,
    /// Оставшееся время сдвига в тиках. 0 — граница уже стоит.
    pub lerp_ticks: i64,
    pub warning_blocks: i32,
    pub warning_time: i32,
}

impl BorderState {
    /// Ванильный `WorldBorder`: центр в нуле, диаметр 59999968.
    pub fn vanilla() -> Self {
        const SIZE: f64 = 5.9999968e7;
        Self {
            center_x: 0.0,
            center_z: 0.0,
            old_size: SIZE,
            new_size: SIZE,
            lerp_ticks: 0,
            warning_blocks: 5,
            warning_time: 300,
        }
    }
}

/// `initialize_border` с ванильными значениями `WorldBorder`.
/// Xaero по этому пакету понимает, что сервер без мода, и включает локальную карту.
pub fn initialize_border(id: i32) -> Vec<u8> {
    initialize_border_state(id, BorderState::vanilla())
}

/// `initialize_border` с текущей границей мира.
pub fn initialize_border_state(id: i32, border: BorderState) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .f64(border.center_x)
        .f64(border.center_z)
        .f64(border.old_size)
        .f64(border.new_size)
        .var_long(border.lerp_ticks.max(0))
        .var_int(29999984)
        .var_int(border.warning_blocks)
        .var_int(border.warning_time);
    w.buf
}

/// `ticking_state`: частота тиков и заморозка (`/tick rate`, `/tick freeze`).
pub fn ticking_state(id: i32, rate: f32, frozen: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).f32(rate).bool(frozen);
    w.buf
}

/// `ticking_step`: сколько тиков отыграть замороженному миру.
pub fn ticking_step(id: i32, steps: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(steps);
    w.buf
}

/// `set_border_center`: новый центр границы.
pub fn set_border_center(id: i32, x: f64, z: f64) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).f64(x).f64(z);
    w.buf
}

/// `set_border_size`: диаметр без анимации.
pub fn set_border_size(id: i32, size: f64) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).f64(size);
    w.buf
}

/// `set_border_lerp_size`: старый и новый диаметр и время сдвига в миллисекундах.
pub fn set_border_lerp_size(id: i32, old: f64, new: f64, millis: i64) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).f64(old).f64(new).var_long(millis.max(0));
    w.buf
}

/// `set_border_warning_delay`: за сколько тиков экран краснеет у границы.
pub fn set_border_warning_delay(id: i32, ticks: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(ticks);
    w.buf
}

/// `set_border_warning_distance`: за сколько блоков до границы экран краснеет.
pub fn set_border_warning_distance(id: i32, blocks: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(blocks);
    w.buf
}

/// `set_camera`: чья сущность становится камерой (`/spectate`).
pub fn set_camera(id: i32, entity_id: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id);
    w.buf
}

/// `swing_animation`: рука, вид взмаха (`none`/`whack`/`stab`) и длительность.
pub fn swing_animation(id: i32, entity_id: i32, hand: i32, kind: i32, duration: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity_id)
        .var_int(hand)
        .var_int(kind)
        .var_int(duration);
    w.buf
}

/// `boss_event` ADD: имя, заполнение 0..1, цвет, деление и флаги (небо, музыка, туман).
pub fn boss_event_add(
    id: i32,
    uuid: Uuid,
    name: &serde_json::Value,
    progress: f32,
    color: i32,
    overlay: i32,
    flags: u8,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).uuid(uuid).var_int(0);
    crate::text::write_component(&mut w, name);
    w.f32(progress.clamp(0.0, 1.0))
        .var_int(color)
        .var_int(overlay)
        .u8(flags);
    w.buf
}

/// `boss_event` UPDATE_PROPERTIES: 1 — темнеет небо, 2 — музыка, 4 — туман.
pub fn boss_event_flags(id: i32, uuid: Uuid, flags: u8) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).uuid(uuid).var_int(5).u8(flags);
    w.buf
}

/// `boss_event` REMOVE.
pub fn boss_event_remove(id: i32, uuid: Uuid) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).uuid(uuid).var_int(1);
    w.buf
}

/// `boss_event` UPDATE_PROGRESS.
pub fn boss_event_progress(id: i32, uuid: Uuid, progress: f32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .uuid(uuid)
        .var_int(2)
        .f32(progress.clamp(0.0, 1.0));
    w.buf
}

/// `boss_event` UPDATE_NAME.
pub fn boss_event_name(id: i32, uuid: Uuid, name: &serde_json::Value) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).uuid(uuid).var_int(3);
    crate::text::write_component(&mut w, name);
    w.buf
}

/// `boss_event` UPDATE_STYLE: цвет и деление.
pub fn boss_event_style(id: i32, uuid: Uuid, color: i32, overlay: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .uuid(uuid)
        .var_int(4)
        .var_int(color)
        .var_int(overlay);
    w.buf
}

/// `post_effects`: полный список эффектов экрана игрока.
pub fn post_effects(id: i32, effects: &[String]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(effects.len() as i32);
    for effect in effects {
        w.string(effect);
    }
    w.buf
}

/// `set_passengers`: кто сидит на сущности (`/ride`).
pub fn set_passengers(id: i32, vehicle: i32, passengers: &[i32]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(vehicle)
        .var_int(passengers.len() as i32);
    for entity in passengers {
        w.var_int(*entity);
    }
    w.buf
}

/// `set_entity_link`: привязь сущности к держателю (0 — снять поводок).
pub fn set_entity_link(id: i32, entity: i32, holder: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).i32(entity).i32(holder);
    w.buf
}

/// `level_chunk_with_light`: координаты + заранее закодированное тело чанка.
pub fn level_chunk_with_light(id: i32, x: i32, z: i32, body: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).i32(x).i32(z);
    w.buf.extend_from_slice(body);
    w.buf
}

/// Позиция чанка упакована как в `ChunkPos::pack`: x в младших 32 битах, z в старших.
pub fn forget_level_chunk(id: i32, x: i32, z: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    w.i64(((z as i64) << 32) | (x as u32 as i64));
    w.buf
}

pub fn chunk_batch_start(id: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    w.buf
}

pub fn chunk_batch_finished(id: i32, batch_size: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(batch_size);
    w.buf
}

/// Абсолютный телепорт (`relatives` = 0), скорость нулевая.
pub fn player_position(id: i32, teleport_id: i32, pos: [f64; 3], yaw: f32, pitch: f32) -> Vec<u8> {
    player_position_relative(id, teleport_id, pos, yaw, pitch, 0)
}

/// `Relative`: какие поля `player_position` — прибавка к тому, что у клиента.
pub mod relative {
    pub const X: i32 = 1;
    pub const Y_ROT: i32 = 1 << 3;
    pub const X_ROT: i32 = 1 << 4;
    pub const DELTA_X: i32 = 1 << 5;
    /// Вся скорость и её поворот (`Relative.DELTA`).
    pub const KEEP_DELTA: i32 = 0b1111 << 5;
}

/// `player_position` с набором `Relative` (`relatives`, см. [`relative`]).
pub fn player_position_relative(
    id: i32,
    teleport_id: i32,
    pos: [f64; 3],
    yaw: f32,
    pitch: f32,
    relatives: i32,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(teleport_id);
    for v in pos {
        w.f64(v);
    }
    for _ in 0..3 {
        w.f64(0.0);
    }
    w.f32(yaw).f32(pitch).i32(relatives);
    w.buf
}

/// `player_look_at`: клиент сам поворачивается к точке. `eyes` — считать от
/// глаз; `entity` — номер сущности и смотреть ли ей в глаза.
pub fn player_look_at(id: i32, eyes: bool, at: [f64; 3], entity: Option<(i32, bool)>) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(i32::from(eyes));
    for v in at {
        w.f64(v);
    }
    w.bool(entity.is_some());
    if let Some((entity, eyes)) = entity {
        w.var_int(entity).var_int(i32::from(eyes));
    }
    w.buf
}

pub fn keep_alive(id: i32, payload: i64) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).i64(payload);
    w.buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Reader;

    /// `PositionMoveRotation` и маска `Relative` в конце.
    #[test]
    fn relative_position_ends_with_its_mask() {
        let mask = relative::X | relative::Y_ROT;
        let p = player_position_relative(0x46, 1, [2.0, -60.0, 8.5], 10.0, 0.0, mask);
        assert_eq!(p[p.len() - 4..], mask.to_be_bytes());
        let whole = player_position_relative(0x46, 1, [8.5, -60.0, 8.5], 90.0, 0.0, 0);
        assert_eq!(
            whole,
            player_position(0x46, 1, [8.5, -60.0, 8.5], 90.0, 0.0)
        );
    }

    /// `ServerboundSignUpdatePacket` (26.4): место, строки, затем сторона.
    #[test]
    fn sign_update_ends_with_its_side() {
        let mut w = Writer::new();
        w.i64(pack_block_pos([3, -60, 5]));
        for l in ["Привет", "", "b", "c"] {
            w.string(l);
        }
        w.var_int(1);
        let mut r = Reader::new(&w.buf);
        let u = read_sign_update(&mut r).unwrap();
        assert!(r.remaining().is_empty());
        assert_eq!((u.pos, u.front), ([3, -60, 5], true));
        assert_eq!(u.lines[0], "Привет");
        *w.buf.last_mut().unwrap() = 0;
        assert!(!read_sign_update(&mut Reader::new(&w.buf)).unwrap().front);
    }

    /// `ClientboundPlayerLookAtPacket`: якорь, точка, признак сущности.
    #[test]
    fn look_at_layout() {
        let at = player_look_at(1, false, [0.0; 3], None);
        assert_eq!((at.len(), at[1], at[26]), (27, 0, 0));
        let entity = player_look_at(1, false, [0.0; 3], Some((7, true)));
        assert_eq!(entity[26..], [1, 7, 1]);
    }

    /// Звук вне реестра: 0, имя и «своей дальности нет».
    #[test]
    fn unknown_sound_travels_by_name() {
        let p = sound_named(9, "a:b", 3, [1.0, 0.0, 0.0], 1.0, 1.0, 0);
        assert_eq!(p[..8], [9, 0, 3, b'a', b':', b'b', 0, 3]);
        assert_eq!(p[8..12], 8i32.to_be_bytes());
    }

    #[test]
    fn player_position_layout() {
        let p = player_position(0x46, 1, [8.5, -60.0, 8.5], 90.0, 0.0);
        let mut r = Reader::new(&p);
        assert_eq!(r.var_int().unwrap(), 0x46);
        assert_eq!(r.var_int().unwrap(), 1);
        // 3 double позиции + 3 double скорости + 2 float + int relatives.
        assert_eq!(r.remaining().len(), 6 * 8 + 2 * 4 + 4);
    }

    #[test]
    fn optional_game_mode() {
        let mut l = Login {
            entity_id: 1,
            hardcore: false,
            dimensions: vec!["minecraft:overworld".into()],
            max_players: 20,
            view_distance: 8,
            simulation_distance: 8,
            reduced_debug_info: false,
            show_death_screen: true,
            limited_crafting: false,
            spawn: SpawnInfo {
                dimension_type: 0,
                dimension: "minecraft:overworld".into(),
                game_mode: 1,
                previous_game_mode: None,
                is_flat: true,
                last_death: None,
                portal_cooldown: 0,
                sea_level: 63,
            },
            online_mode: false,
            enforces_secure_chat: false,
        };
        let none = login(0x30, &l);
        l.spawn.previous_game_mode = Some(0);
        let some = login(0x30, &l);
        assert_eq!(none.len(), some.len(), "both 1-byte VarInts");
        assert_ne!(none, some);
        // `Optional<GlobalPos>`: ключ измерения и упакованный блок.
        l.spawn.last_death = Some(("minecraft:the_nether".into(), [1, 2, 3]));
        let died = login(0x30, &l);
        assert_eq!(
            died.len(),
            some.len() + 1 + "minecraft:the_nether".len() + 8
        );
    }

    /// `ClientboundExplodePacket` и `ClientboundAddEntityMotionPacket` 26.4.1.
    #[test]
    fn explosion_packets() {
        let packet = explode(
            0x25,
            &Explode {
                center: [1.0, 2.0, 3.0],
                radius: 4.0,
                blocks: 17,
                particle: Some(9),
                sound: None,
                block_particles: &[(5, 0.5, 1.0, 1)],
            },
        );
        let mut r = Reader::new(&packet);
        assert_eq!(r.var_int().unwrap(), 0x25);
        let center = [r.f64().unwrap(), r.f64().unwrap(), r.f64().unwrap()];
        assert_eq!(center, [1.0, 2.0, 3.0]);
        assert_eq!(r.f32().unwrap(), 4.0);
        assert_eq!(r.i32().unwrap(), 17);
        assert_eq!((r.u8().unwrap(), r.var_int().unwrap()), (1, 9));
        assert_eq!(r.u8().unwrap(), 0, "звука нет");
        assert_eq!((r.var_int().unwrap(), r.var_int().unwrap()), (1, 5));
        assert_eq!((r.f32().unwrap(), r.f32().unwrap()), (0.5, 1.0));
        assert_eq!(r.var_int().unwrap(), 1);
        assert!(r.remaining().is_empty());

        let push = add_entity_motion(2, 40, [0.0, 0.5, 0.0]);
        let mut r = Reader::new(&push);
        assert_eq!((r.var_int().unwrap(), r.var_int().unwrap()), (2, 40));
        assert!((read_lp_vec3(&mut r).unwrap()[1] - 0.5).abs() < 1.0e-4);
    }

    #[test]
    fn spawn_and_border_packets() {
        let pkt = set_default_spawn_position(7, "minecraft:overworld", [8, -60, 8], 0.0, 90.0);
        let mut r = Reader::new(&pkt);
        assert_eq!(r.var_int().unwrap(), 7);
        assert_eq!(r.string(256).unwrap(), "minecraft:overworld");
        assert_eq!(unpack_block_pos(r.i64().unwrap()), [8, -60, 8]);
        assert_eq!(r.f32().unwrap(), 0.0);
        assert_eq!(r.f32().unwrap(), 90.0);
        assert!(r.remaining().is_empty());

        let radius = set_chunk_cache_radius(4, 12);
        let mut r = Reader::new(&radius);
        assert_eq!(r.var_int().unwrap(), 4);
        assert_eq!(r.var_int().unwrap(), 12);
        assert!(r.remaining().is_empty());

        let border = initialize_border(3);
        let mut r = Reader::new(&border);
        assert_eq!(r.var_int().unwrap(), 3);
        assert_eq!((r.f64().unwrap(), r.f64().unwrap()), (0.0, 0.0));
        assert_eq!(r.f64().unwrap(), 5.9999968e7);
        assert_eq!(r.f64().unwrap(), 5.9999968e7);
        assert_eq!(r.var_long().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 29999984);
        assert_eq!(r.var_int().unwrap(), 5);
        assert_eq!(r.var_int().unwrap(), 300);
        assert!(r.remaining().is_empty());
    }

    #[test]
    fn border_swing_and_passengers_packets() {
        let center = set_border_center(1, 4.0, -2.0);
        let mut r = Reader::new(&center);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!((r.f64().unwrap(), r.f64().unwrap()), (4.0, -2.0));
        assert!(r.remaining().is_empty());

        let size = set_border_size(2, 32.0);
        let mut r = Reader::new(&size);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.f64().unwrap(), 32.0);

        let lerp = set_border_lerp_size(3, 32.0, 64.0, 1000);
        let mut r = Reader::new(&lerp);
        assert_eq!(r.var_int().unwrap(), 3);
        assert_eq!(r.f64().unwrap(), 32.0);
        assert_eq!(r.f64().unwrap(), 64.0);
        assert_eq!(r.var_long().unwrap(), 1000);

        let swing = swing_animation(4, 9, 1, 2, 6);
        let mut r = Reader::new(&swing);
        assert_eq!(r.var_int().unwrap(), 4);
        assert_eq!(r.var_int().unwrap(), 9);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.var_int().unwrap(), 6);
        assert!(r.remaining().is_empty());

        let ride = set_passengers(5, 3, &[8, 9]);
        let mut r = Reader::new(&ride);
        assert_eq!(r.var_int().unwrap(), 5);
        assert_eq!(r.var_int().unwrap(), 3);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.var_int().unwrap(), 8);
        assert_eq!(r.var_int().unwrap(), 9);
        assert!(r.remaining().is_empty());
    }

    #[test]
    fn boss_and_post_effect_packets() {
        let uuid = Uuid::from_u128(7);
        let gone = boss_event_remove(9, uuid);
        let mut r = Reader::new(&gone);
        assert_eq!(r.var_int().unwrap(), 9);
        assert_eq!(r.uuid().unwrap(), uuid);
        assert_eq!(r.var_int().unwrap(), 1);
        assert!(r.remaining().is_empty());

        let progress = boss_event_progress(9, uuid, 0.25);
        let mut r = Reader::new(&progress);
        assert_eq!(r.var_int().unwrap(), 9);
        assert_eq!(r.uuid().unwrap(), uuid);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.f32().unwrap(), 0.25);
        assert!(r.remaining().is_empty());

        let effects = post_effects(4, &["minecraft:blur".into(), "minecraft:creeper".into()]);
        let mut r = Reader::new(&effects);
        assert_eq!(r.var_int().unwrap(), 4);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.string(64).unwrap(), "minecraft:blur");
        assert_eq!(r.string(64).unwrap(), "minecraft:creeper");
        assert!(r.remaining().is_empty());

        let biomes = chunks_biomes(13, &[(0, 0, &[1, 2, 3])]);
        let mut r = Reader::new(&biomes);
        assert_eq!(r.var_int().unwrap(), 13);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.i64().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 3);
        assert_eq!(r.remaining(), &[1, 2, 3]);

        let survival = player_abilities(1, 0, false, false, 0.05, 0.1);
        assert_eq!(survival[1], 0);
        let allowed = player_abilities(1, 0, true, false, 0.05, 0.1);
        assert_eq!(allowed[1], 0x04);
        let creative = player_abilities(1, 1, true, true, 0.1, 0.2);
        assert_eq!(creative[1], 0x0f);
        assert_eq!(creative[2..6], 0.1f32.to_be_bytes());
        assert_eq!(creative[6..10], 0.2f32.to_be_bytes());

        let point = waypoint_position(141, 0, uuid, "minecraft:default", Some(0xFF5555), [1, 2, 3]);
        let mut r = Reader::new(&point);
        assert_eq!(r.var_int().unwrap(), 141);
        assert_eq!(r.var_int().unwrap(), 0);
        assert!(r.bool().unwrap());
        assert_eq!(r.uuid().unwrap(), uuid);
        assert_eq!(r.string(64).unwrap(), "minecraft:default");
        assert!(r.bool().unwrap());
        assert_eq!(r.u8().unwrap(), 0xFF);
        assert_eq!(r.u8().unwrap(), 0x55);
        assert_eq!(r.u8().unwrap(), 0x55);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.var_int().unwrap(), 3);
        assert!(r.remaining().is_empty());

        let clear = clear_dialog(142);
        let mut r = Reader::new(&clear);
        assert_eq!(r.var_int().unwrap(), 142);
        assert!(r.remaining().is_empty());

        let flame = level_particles(48, 16, true, [1.0, 2.0, 3.0], [0.1, 0.0, 0.0], 0.5, 4);
        let mut r = Reader::new(&flame);
        assert_eq!(r.var_int().unwrap(), 48);
        assert_eq!(r.var_int().unwrap(), 16);
        assert!(r.bool().unwrap());
        assert!(!r.bool().unwrap());
        assert_eq!(r.f64().unwrap(), 1.0);
        assert_eq!(r.f64().unwrap(), 2.0);
        assert_eq!(r.f64().unwrap(), 3.0);
        assert_eq!(r.f32().unwrap(), 0.1);
        assert_eq!(r.f32().unwrap(), 0.0);
        assert_eq!(r.f32().unwrap(), 0.0);
        assert_eq!(r.f32().unwrap(), 0.5);
        assert_eq!(r.f32().unwrap(), 0.5);
        assert_eq!(r.f32().unwrap(), 0.5);
        assert_eq!(r.var_int().unwrap(), 4);
        assert_eq!(r.var_int().unwrap(), 0);
        assert!(r.remaining().is_empty());

        // Раздельные скорости и `RandomizationType`.
        let custom = level_particles_full(
            48,
            16,
            None,
            true,
            [0.0; 3],
            [0.0; 3],
            [0.1, 0.2, 0.3],
            7,
            2,
        );
        let mut r = Reader::new(&custom);
        assert_eq!(r.var_int().unwrap(), 48);
        assert_eq!(r.var_int().unwrap(), 16);
        assert!(r.bool().unwrap());
        assert!(!r.bool().unwrap());
        for _ in 0..3 {
            r.f64().unwrap();
        }
        for _ in 0..3 {
            r.f32().unwrap();
        }
        assert_eq!(r.f32().unwrap(), 0.1);
        assert_eq!(r.f32().unwrap(), 0.2);
        assert_eq!(r.f32().unwrap(), 0.3);
        assert_eq!(r.var_int().unwrap(), 7);
        assert_eq!(r.var_int().unwrap(), 2);
        assert!(r.remaining().is_empty());

        // `dust`: тело из цвета ARGB и масштаба идёт сразу после id типа.
        let body = dust_body(0xFF11_2233u32 as i32, 1.5);
        let dust = level_particles_with(48, 14, Some(&body), false, [0.0; 3], [0.0; 3], 0.0, 1);
        let mut r = Reader::new(&dust);
        assert_eq!(r.var_int().unwrap(), 48);
        assert_eq!(r.var_int().unwrap(), 14);
        // Цвет ARGB — четыре байта: старшие и младшие половины.
        let high = r.u16().unwrap() as u32;
        let low = r.u16().unwrap() as u32;
        assert_eq!((high << 16) | low, 0xFF11_2233u32, "цвет ARGB в теле dust");
        assert_eq!(r.f32().unwrap(), 1.5);
        // Дальше: force, alwaysShow, позиция (3×f64), разброс (3×f32), три скорости,
        // количество и тип рандомизации.
        assert!(!r.bool().unwrap());
        assert!(!r.bool().unwrap());
        for _ in 0..3 {
            assert_eq!(r.f64().unwrap(), 0.0);
        }
        for _ in 0..6 {
            assert_eq!(r.f32().unwrap(), 0.0);
        }
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 0);
        assert!(r.remaining().is_empty());
    }
}

/// `chunks_biomes`: позиции чанков (`ChunkPos.pack`) и контейнеры биомов секций.
pub fn chunks_biomes(id: i32, chunks: &[(i32, i32, &[u8])]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(chunks.len() as i32);
    for &(x, z, data) in chunks {
        let packed = (x as u32 as u64) | ((z as u32 as u64) << 32);
        w.i64(packed as i64).byte_array(data);
    }
    w.buf
}

/// `system_chat`: текстовый компонент (NBT-строка) и флаг action bar.
pub fn system_chat(id: i32, text: &str, overlay: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    write_nbt_string_root(&mut w, text);
    w.bool(overlay);
    w.buf
}

/// Запись таб-листа для `player_info_update`.
#[derive(Clone, Debug)]
pub struct PlayerEntry {
    pub uuid: Uuid,
    pub name: String,
    pub properties: Vec<ProfileProperty>,
    pub game_mode: i32,
    pub latency_ms: i32,
    /// `isModelPartShown(HAT)`: второй слой головы в таб-листе.
    pub show_hat: bool,
    /// Имя в таб-листе от плагина (`setPlayerListName`); `None` — ник.
    pub display_name: Option<serde_json::Value>,
    /// `setPlayerListOrder`: больше — выше в списке.
    pub list_order: i32,
}

/// Действия `ClientboundPlayerInfoUpdatePacket$Action` (порядковые номера в EnumSet).
const ADD_PLAYER: u8 = 1 << 0;
const UPDATE_GAME_MODE: u8 = 1 << 2;
const UPDATE_LISTED: u8 = 1 << 3;
const UPDATE_LATENCY: u8 = 1 << 4;
const UPDATE_DISPLAY_NAME: u8 = 1 << 5;
const UPDATE_LIST_ORDER: u8 = 1 << 6;

/// `player_info_update` с добавлением игроков в таб-лист.
///
/// Как `createPlayerInitializing`, кроме сеанса чата: подписанного чата нет.
/// Имя и порядок едут, только если их хоть у кого-то меняли.
pub fn player_info_add(id: i32, players: &[PlayerEntry]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    // EnumSet из 8 действий — фиксированный битсет в 1 байт.
    let custom = players
        .iter()
        .any(|p| p.display_name.is_some() || p.list_order != 0);
    let extra = if custom {
        UPDATE_DISPLAY_NAME | UPDATE_LIST_ORDER
    } else {
        0
    };
    w.u8(ADD_PLAYER | UPDATE_GAME_MODE | UPDATE_LISTED | UPDATE_LATENCY | UPDATE_HAT | extra);
    w.var_int(players.len() as i32);
    for p in players {
        w.uuid(p.uuid).string(&p.name);
        w.var_int(p.properties.len() as i32);
        for prop in &p.properties {
            w.string(&prop.name)
                .string(&prop.value)
                .bool(prop.signature.is_some());
            if let Some(sig) = &prop.signature {
                w.string(sig);
            }
        }
        w.var_int(p.game_mode).bool(true).var_int(p.latency_ms);
        if custom {
            write_list_name(&mut w, p.display_name.as_ref());
            w.var_int(p.list_order);
        }
        w.bool(p.show_hat);
    }
    w.buf
}

fn write_list_name(w: &mut Writer, name: Option<&serde_json::Value>) {
    w.bool(name.is_some());
    if let Some(name) = name {
        crate::text::write_component(w, name);
    }
}

fn player_info_one(id: i32, action: u8, uuid: Uuid) -> Writer {
    let mut w = Writer::new();
    w.var_int(id).u8(action).var_int(1).uuid(uuid);
    w
}

/// `player_info_update`: имя в таб-листе (`None` — вернуть ник).
pub fn player_info_display_name(id: i32, uuid: Uuid, name: Option<&serde_json::Value>) -> Vec<u8> {
    let mut w = player_info_one(id, UPDATE_DISPLAY_NAME, uuid);
    write_list_name(&mut w, name);
    w.buf
}

/// `player_info_update`: порядок в таб-листе.
pub fn player_info_order(id: i32, uuid: Uuid, order: i32) -> Vec<u8> {
    let mut w = player_info_one(id, UPDATE_LIST_ORDER, uuid);
    w.var_int(order);
    w.buf
}

/// `player_info_update`: показывать ли игрока в таб-листе.
pub fn player_info_listed(id: i32, uuid: Uuid, listed: bool) -> Vec<u8> {
    let mut w = player_info_one(id, UPDATE_LISTED, uuid);
    w.bool(listed);
    w.buf
}

/// `UPDATE_HAT` — последнее из восьми действий.
const UPDATE_HAT: u8 = 1 << 7;

/// `player_info_update` с флагом шляпы (`ServerboundClientInformation` сменил
/// `PlayerModelPart.HAT`): таб-лист рисует голову со вторым слоем или без.
pub fn player_info_hat(id: i32, uuid: Uuid, shown: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .u8(UPDATE_HAT)
        .var_int(1)
        .uuid(uuid)
        .bool(shown);
    w.buf
}

/// `ClientboundTabListPacket`: заголовок и подвал списка игроков.
pub fn tab_list(id: i32, header: &serde_json::Value, footer: &serde_json::Value) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    crate::text::write_component(&mut w, header);
    crate::text::write_component(&mut w, footer);
    w.buf
}

/// `player_info_update` только с режимом игры (таб-лист).
pub fn player_info_game_mode(id: i32, uuid: Uuid, game_mode: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .u8(UPDATE_GAME_MODE)
        .var_int(1)
        .uuid(uuid)
        .var_int(game_mode);
    w.buf
}

/// `waypoint`: операция (`TRACK` 0, `UNTRACK` 1, `UPDATE` 2) и точка с позицией.
///
/// Иконка — идентификатор стиля и необязательный цвет RGB. Позиция — три varint.
pub fn waypoint_position(
    id: i32,
    operation: i32,
    uuid: Uuid,
    style: &str,
    color: Option<i32>,
    pos: [i32; 3],
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(operation)
        .bool(true)
        .uuid(uuid)
        .string(style);
    match color {
        Some(rgb) => {
            w.bool(true)
                .u8(((rgb >> 16) & 0xff) as u8)
                .u8(((rgb >> 8) & 0xff) as u8)
                .u8((rgb & 0xff) as u8);
        }
        None => {
            w.bool(false);
        }
    }
    w.var_int(1).var_int(pos[0]).var_int(pos[1]).var_int(pos[2]);
    w.buf
}

/// `clear_dialog`: пустой пакет, клиент закрывает открытый диалог.
pub fn clear_dialog(id: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    w.buf
}

/// `level_particles` для простой частицы: id типа, затем позиция и разброс.
///
/// Три скорости — одно значение, как у короткого конструктора пакета.
/// `randomization` 0 — `DEFAULT`.
pub fn level_particles(
    id: i32,
    particle: i32,
    force: bool,
    pos: [f64; 3],
    delta: [f32; 3],
    speed: f32,
    count: i32,
) -> Vec<u8> {
    level_particles_with(id, particle, None, force, pos, delta, speed, count)
}

/// `level_particles` с телом частицы: у `dust` это цвет ARGB и масштаб.
///
/// Порядок полей тела — порядок `STREAM_CODEC` самого варианта: id типа
/// пишется кодеком реестра, дальше идут поля опций.
#[allow(clippy::too_many_arguments)]
pub fn level_particles_with(
    id: i32,
    particle: i32,
    body: Option<&[u8]>,
    force: bool,
    pos: [f64; 3],
    delta: [f32; 3],
    speed: f32,
    count: i32,
) -> Vec<u8> {
    level_particles_full(id, particle, body, force, pos, delta, [speed; 3], count, 0)
}

/// Как [`level_particles_with`], но с раздельными скоростями по осям и
/// `Particle.RandomizationType` (`0` — `DEFAULT`).
#[allow(clippy::too_many_arguments)]
pub fn level_particles_full(
    id: i32,
    particle: i32,
    body: Option<&[u8]>,
    force: bool,
    pos: [f64; 3],
    delta: [f32; 3],
    speeds: [f32; 3],
    count: i32,
    randomization: i32,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(particle);
    if let Some(body) = body {
        w.buf.extend_from_slice(body);
    }
    w.bool(force)
        .bool(false)
        .f64(pos[0])
        .f64(pos[1])
        .f64(pos[2])
        .f32(delta[0])
        .f32(delta[1])
        .f32(delta[2])
        .f32(speeds[0])
        .f32(speeds[1])
        .f32(speeds[2])
        .var_int(count)
        .var_int(randomization);
    w.buf
}

/// Частица `trail` из `from` в `to`: видна при любых настройках клиента.
pub fn trail(id: i32, kind: i32, from: [f64; 3], to: [f64; 3], color: i32, ticks: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(kind);
    w.buf.extend_from_slice(&trail_body(to, color, ticks));
    w.bool(true).bool(true);
    w.f64(from[0]).f64(from[1]).f64(from[2]);
    for _ in 0..6 {
        w.f32(0.0);
    }
    w.var_int(1).var_int(0);
    w.buf
}

/// Тело `TrailParticleOption`: точка, к которой летит след, цвет RGB и
/// длительность в тиках.
pub fn trail_body(target: [f64; 3], color: i32, duration: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.f64(target[0])
        .f64(target[1])
        .f64(target[2])
        .i32(color)
        .var_int(duration);
    w.buf
}

/// Тело `DustParticleOptions`: цвет ARGB и масштаб.
pub fn dust_body(argb: i32, scale: f32) -> Vec<u8> {
    let mut w = Writer::new();
    w.i32(argb).f32(scale);
    w.buf
}

/// `ClientboundPlayerAbilitiesPacket`: неуязвимость и мгновенная ломка — по
/// режиму игры, полёт и скорости — нынешние способности игрока.
pub fn player_abilities(
    id: i32,
    game_mode: u8,
    may_fly: bool,
    flying: bool,
    fly_speed: f32,
    walk_speed: f32,
) -> Vec<u8> {
    let mut flags: u8 = match game_mode {
        1 => 0x01 | 0x08,
        3 => 0x01,
        _ => 0,
    };
    if flying {
        flags |= 0x02;
    }
    if may_fly {
        flags |= 0x04;
    }
    let mut w = Writer::new();
    w.var_int(id).u8(flags).f32(fly_speed).f32(walk_speed);
    w.buf
}

pub fn player_info_remove(id: i32, uuids: &[Uuid]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(uuids.len() as i32);
    for &u in uuids {
        w.uuid(u);
    }
    w.buf
}

/// Текст из `ServerboundChatPacket` (поле после ID; подпись и прочее игнорируем).
pub fn read_chat_message<'a>(r: &mut Reader<'a>) -> Result<&'a str> {
    r.string(256)
}

/// `ServerboundSetJigsawBlockPacket`: правки редактора блока-загадки.
#[derive(Debug, Clone, PartialEq)]
pub struct SetJigsawBlock {
    pub pos: [i32; 3],
    pub name: String,
    pub target: String,
    pub pool: String,
    pub final_state: String,
    /// `rollable` или `aligned`.
    pub joint: String,
    pub selection_priority: i32,
    pub placement_priority: i32,
}

/// `ServerboundSetJigsawBlockPacket`. Поля — как в `JigsawBlockEntity`.
pub fn read_set_jigsaw_block(r: &mut Reader) -> Result<SetJigsawBlock> {
    let pos = unpack_block_pos(r.i64()?);
    let name = r.string(32767)?.to_owned();
    let target = r.string(32767)?.to_owned();
    let pool = r.string(32767)?.to_owned();
    let final_state = r.string(32767)?.to_owned();
    let joint_text = r.string(32767)?;
    // `JointType.CODEC.byName(..., ALIGNED)`: неизвестное значение — aligned.
    let joint = if joint_text == "rollable" {
        "rollable"
    } else {
        "aligned"
    };
    let selection_priority = r.var_int()?;
    let placement_priority = r.var_int()?;
    Ok(SetJigsawBlock {
        pos,
        name,
        target,
        pool,
        final_state: final_state.to_owned(),
        joint: joint.to_owned(),
        selection_priority,
        placement_priority,
    })
}

/// `ServerboundSetStructureBlockPacket` (26.3: offset/size — сжатые байты).
#[derive(Debug, Clone, PartialEq)]
pub struct SetStructureBlock {
    pub pos: [i32; 3],
    /// `StructureBlockEntity.UpdateType`: 0 `UPDATE_DATA`, 1 `SAVE_AREA`,
    /// 2 `LOAD_AREA`, 3 `SCAN_AREA`.
    pub update_type: i32,
    /// `StructureMode`: 0 `SAVE`, 1 `LOAD`, 2 `CORNER`, 3 `DATA`.
    pub mode: i32,
    pub name: String,
    pub offset: [i32; 3],
    pub size: [i32; 3],
    /// `Mirror`: 0 `NONE`, 1 `LEFT_RIGHT`, 2 `FRONT_BACK`.
    pub mirror: i32,
    /// `Rotation`: 0 `NONE`, 1 `CLOCKWISE_90`, 2 `CLOCKWISE_180`,
    /// 3 `COUNTERCLOCKWISE_90`.
    pub rotation: i32,
    pub metadata: String,
    pub ignore_entities: bool,
    pub strict: bool,
    pub show_air: bool,
    pub show_bounding_box: bool,
    pub integrity: f32,
    pub seed: i64,
}

/// `ServerboundSetStructureBlockPacket`.
pub fn read_set_structure_block(r: &mut Reader) -> Result<SetStructureBlock> {
    let pos = unpack_block_pos(r.i64()?);
    let update_type = r.var_int()?;
    if !(0..=3).contains(&update_type) {
        return Err(crate::ProtocolError::InvalidValue(
            "structure block update type",
        ));
    }
    let mode = r.var_int()?;
    if !(0..=3).contains(&mode) {
        return Err(crate::ProtocolError::InvalidValue("structure mode"));
    }
    let name = r.string(32767)?.to_owned();
    let offset = [
        i32::from(r.u8()? as i8).clamp(-48, 48),
        i32::from(r.u8()? as i8).clamp(-48, 48),
        i32::from(r.u8()? as i8).clamp(-48, 48),
    ];
    let size = [
        i32::from(r.u8()? as i8).clamp(0, 48),
        i32::from(r.u8()? as i8).clamp(0, 48),
        i32::from(r.u8()? as i8).clamp(0, 48),
    ];
    let mirror = r.var_int()?;
    if !(0..=2).contains(&mirror) {
        return Err(crate::ProtocolError::InvalidValue("structure mirror"));
    }
    // `Rotation.STREAM_CODEC`: `idMapper` с `OutOfBoundsStrategy.WRAP`.
    let rotation = r.var_int()?.rem_euclid(4);
    let metadata = r.string(128)?.to_owned();
    let integrity = r.f32()?.clamp(0.0, 1.0);
    let seed = r.var_long()?;
    let flags = r.u8()?;
    Ok(SetStructureBlock {
        pos,
        update_type,
        mode,
        name,
        offset,
        size,
        mirror,
        rotation,
        metadata,
        ignore_entities: flags & 1 != 0,
        strict: flags & 8 != 0,
        show_air: flags & 2 != 0,
        show_bounding_box: flags & 4 != 0,
        integrity,
        seed,
    })
}

/// `ServerboundJigsawGeneratePacket`: кнопка Generate в редакторе блока-загадки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JigsawGenerate {
    pub pos: [i32; 3],
    pub levels: i32,
    pub keep_jigsaws: bool,
}

/// `ServerboundJigsawGeneratePacket`.
pub fn read_jigsaw_generate(r: &mut Reader) -> Result<JigsawGenerate> {
    Ok(JigsawGenerate {
        pos: unpack_block_pos(r.i64()?),
        levels: r.var_int()?,
        keep_jigsaws: r.bool()?,
    })
}

/// `TestInstanceBlockEntity.Data` из пакета действия блока тестов.
#[derive(Debug, Clone, PartialEq)]
pub struct TestInstanceData {
    /// Идентификатор `test_instance` из реестра (`None` — тест не выбран).
    pub test: Option<String>,
    pub size: [i32; 3],
    /// `Rotation`: 0 `NONE`, 1 `CLOCKWISE_90`, 2 `CLOCKWISE_180`,
    /// 3 `COUNTERCLOCKWISE_90`.
    pub rotation: i32,
    pub ignore_entities: bool,
    /// `Status`: 0 `CLEARED`, 1 `RUNNING`, 2 `FINISHED`.
    pub status: i32,
    pub error_message: Option<serde_json::Value>,
}

/// `ServerboundTestInstanceBlockActionPacket`: действие с блоком тестов.
#[derive(Debug, Clone, PartialEq)]
pub struct TestInstanceBlockAction {
    pub pos: [i32; 3],
    /// `Action`: 0 `INIT`, 1 `QUERY`, 2 `SET`, 3 `RESET`, 4 `SAVE`,
    /// 5 `EXPORT`, 6 `RUN`.
    pub action: i32,
    pub data: TestInstanceData,
}

/// `ServerboundTestInstanceBlockActionPacket`.
pub fn read_test_instance_block_action(r: &mut Reader) -> Result<TestInstanceBlockAction> {
    let pos = unpack_block_pos(r.i64()?);
    let raw_action = r.var_int()?;
    let action = if (0..=6).contains(&raw_action) {
        raw_action
    } else {
        0
    };
    let test = if r.bool()? {
        Some(r.string(32767)?.to_owned())
    } else {
        None
    };
    let size = [r.var_int()?, r.var_int()?, r.var_int()?];
    let rotation = r.var_int()?.rem_euclid(4);
    let ignore_entities = r.bool()?;
    let raw_status = r.var_int()?;
    let status = if (0..=2).contains(&raw_status) {
        raw_status
    } else {
        0
    };
    let error_message = if r.bool()? {
        Some(crate::text::read_component(r)?)
    } else {
        None
    };
    Ok(TestInstanceBlockAction {
        pos,
        action,
        data: TestInstanceData {
            test,
            size,
            rotation,
            ignore_entities,
            status,
            error_message,
        },
    })
}

/// `ClientboundTestInstanceBlockStatus`: описание теста и (для QUERY) размер
/// шаблона.
pub fn test_instance_block_status(
    id: i32,
    status: &serde_json::Value,
    size: Option<[i32; 3]>,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    crate::text::write_component(&mut w, status);
    match size {
        Some([x, y, z]) => {
            w.bool(true).var_int(x).var_int(y).var_int(z);
        }
        None => {
            w.bool(false);
        }
    }
    w.buf
}

/// `ServerboundSetTestBlockPacket`: правки редактора тестового блока.
#[derive(Debug, Clone, PartialEq)]
pub struct SetTestBlock {
    pub pos: [i32; 3],
    /// `TestBlockMode`: 0 `START`, 1 `LOG`, 2 `FAIL`, 3 `ACCEPT`.
    pub mode: i32,
    pub message: String,
}

/// `ServerboundSetTestBlockPacket`.
pub fn read_set_test_block(r: &mut Reader) -> Result<SetTestBlock> {
    let pos = unpack_block_pos(r.i64()?);
    let raw_mode = r.var_int()?;
    let mode = if (0..=3).contains(&raw_mode) {
        raw_mode
    } else {
        0
    };
    let message = r.string(32767)?.to_owned();
    Ok(SetTestBlock { pos, mode, message })
}

/// `ServerboundCookieResponsePacket`: идентификатор и необязательное значение
/// (не длиннее 5120 байт, как `ClientboundStoreCookiePacket`).
pub fn read_cookie_response(r: &mut Reader) -> Result<(String, Option<Vec<u8>>)> {
    let key = r.string(32767)?.to_owned();
    let mut value = None;
    if r.bool()? {
        let len = r.var_int()?;
        if !(0..=5120).contains(&len) {
            return Err(crate::ProtocolError::BadLength(len));
        }
        value = Some(r.bytes(len as usize)?.to_vec());
    }
    Ok((key, value))
}

#[cfg(test)]
mod chat_tests {
    use super::*;

    #[test]
    fn equipment_slots_travel_as_ordinals() {
        // Номера `getId`: рука, ступни, ноги, грудь, голова, вторая рука.
        let slots: Vec<_> = (0..8).map(|id| (id, None)).collect();
        let p = set_equipment(1, 9, &slots);
        // id пакета, сущность, затем пары «слот, пустая стопка».
        let wire: Vec<u8> = p[2..].iter().step_by(2).map(|b| b & 0x7f).collect();
        assert_eq!(wire, [0, 2, 3, 4, 5, 1, 6, 7]);
        assert_eq!(p[p.len() - 2] & 0x80, 0);
    }

    #[test]
    fn player_info_carries_custom_name_and_order() {
        let entry = PlayerEntry {
            uuid: Uuid::from_u128(7),
            name: "Steve".into(),
            properties: vec![],
            game_mode: 0,
            latency_ms: 0,
            show_hat: false,
            display_name: Some(serde_json::json!({"text": "Boss"})),
            list_order: 5,
        };
        let p = player_info_add(0x40, std::slice::from_ref(&entry));
        // Все действия, кроме `INITIALIZE_CHAT`.
        assert_eq!(p[1], 0b1111_1101);
        // Конец записи: порядок и шляпа.
        assert_eq!(p[p.len() - 2..], [5, 0]);
        let reset = player_info_display_name(0x40, entry.uuid, None);
        assert_eq!((reset[1], reset[reset.len() - 1]), (0b10_0000, 0));
    }

    #[test]
    fn player_info_layout() {
        let u = Uuid::from_u128(7);
        let p = player_info_add(
            0x40,
            &[PlayerEntry {
                uuid: u,
                name: "Steve".into(),
                properties: vec![],
                game_mode: 1,
                latency_ms: 5,
                show_hat: true,
                display_name: None,
                list_order: 0,
            }],
        );
        let mut r = Reader::new(&p);
        assert_eq!(r.var_int().unwrap(), 0x40);
        assert_eq!(r.u8().unwrap(), 0b1001_1101);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.uuid().unwrap(), u);
        assert_eq!(r.string(16).unwrap(), "Steve");
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(
            (
                r.var_int().unwrap(),
                r.bool().unwrap(),
                r.var_int().unwrap()
            ),
            (1, true, 5)
        );
        assert!(r.bool().unwrap());
        assert!(r.remaining().is_empty());
    }

    #[test]
    fn player_chat_layout() {
        let sender = Uuid::from_u128(9);
        let unsigned = serde_json::json!({ "text": "hi" });
        let name = serde_json::json!({ "text": "" });
        let blank = player_chat(
            0x42,
            sender,
            3,
            &PlayerChatBody {
                content: "hi",
                timestamp: 1_700_000_000_000,
                salt: 0,
                unsigned: Some(&unsigned),
                chat_type: ChatKind::Registered(0),
                name: &name,
                target: None,
            },
        );
        let p = number_chat(&blank, 300).unwrap();
        let mut r = Reader::new(&p);
        assert_eq!(r.var_int().unwrap(), 0x42);
        assert_eq!(r.var_int().unwrap(), 300);
        assert_eq!(r.uuid().unwrap(), sender);
        assert_eq!(r.var_int().unwrap(), 3);
        assert!(!r.bool().unwrap());
        assert_eq!(r.string(256).unwrap(), "hi");
        assert_eq!(r.i64().unwrap(), 1_700_000_000_000);
        assert_eq!(r.i64().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 0);
        assert!(r.bool().unwrap());
        assert_eq!(crate::text::read_component(&mut r).unwrap(), unsigned);
        assert_eq!(r.var_int().unwrap(), 0);
        // `ByteBufCodecs.holder`: 0 — вписанное значение, номер сдвинут на 1.
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(crate::text::read_component(&mut r).unwrap(), name);
        assert!(!r.bool().unwrap());
        assert!(r.remaining().is_empty());
    }

    #[test]
    fn player_chat_translate_roundtrip() {
        let unsigned = serde_json::json!({
            "translate": "chat.type.text",
            "with": ["boater", "hello-from-bot"],
        });
        let name = serde_json::json!({ "text": "" });
        let p = player_chat(
            0x42,
            Uuid::from_u128(1),
            0,
            &PlayerChatBody {
                content: "hello-from-bot",
                timestamp: 0,
                salt: 0,
                unsigned: Some(&unsigned),
                chat_type: ChatKind::Registered(0),
                name: &name,
                target: None,
            },
        );
        let mut r = Reader::new(&p);
        r.var_int().unwrap();
        r.var_int().unwrap();
        r.uuid().unwrap();
        r.var_int().unwrap();
        r.bool().unwrap();
        r.string(256).unwrap();
        r.i64().unwrap();
        r.i64().unwrap();
        assert_eq!(r.var_int().unwrap(), 0);
        assert!(r.bool().unwrap());
        let component = crate::text::read_component(&mut r).unwrap();
        assert_eq!(component, unsigned);
    }
}

/// Угол в градусах → байт (1/256 оборота), как `Mth.packDegrees`.
pub fn angle(deg: f32) -> u8 {
    (deg * 256.0 / 360.0).floor() as i32 as u8
}

/// `add_entity` без начальной скорости (LpVec3 нулевого вектора — один байт 0).
#[allow(clippy::too_many_arguments)]
pub fn add_entity(
    id: i32,
    entity_id: i32,
    uuid: Uuid,
    entity_type: i32,
    pos: [f64; 3],
    yaw: f32,
    pitch: f32,
    data: i32,
) -> Vec<u8> {
    add_entity_moving(
        id,
        entity_id,
        uuid,
        entity_type,
        pos,
        [0.0; 3],
        yaw,
        pitch,
        data,
    )
}

/// `add_entity` с начальной скоростью (блоков за тик).
#[allow(clippy::too_many_arguments)]
pub fn add_entity_moving(
    id: i32,
    entity_id: i32,
    uuid: Uuid,
    entity_type: i32,
    pos: [f64; 3],
    movement: [f64; 3],
    yaw: f32,
    pitch: f32,
    data: i32,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity_id)
        .uuid(uuid)
        .var_int(entity_type);
    for v in pos {
        w.f64(v);
    }
    lp_vec3(&mut w, movement);
    w.u8(angle(pitch))
        .u8(angle(yaw))
        .u8(angle(yaw)) // голова
        .var_int(data);
    w.buf
}

/// `LpVec3`: вектор скорости, 15 бит на ось с общим масштабом
/// (`net.minecraft.network.LpVec3.write`).
pub fn lp_vec3(w: &mut Writer, v: [f64; 3]) {
    let v = v.map(|c| {
        if c.is_nan() {
            0.0
        } else {
            c.clamp(-1.7179869183e10, 1.7179869183e10)
        }
    });
    let max = v[0].abs().max(v[1].abs()).max(v[2].abs());
    if max < 3.051944088384301e-5 {
        w.u8(0);
        return;
    }
    let scale = max.ceil() as i64;
    let more = scale & 3 != scale;
    let markers = if more { scale & 3 | 4 } else { scale };
    let pack = |c: f64| ((c / scale as f64 * 0.5 + 0.5) * 32766.0).round() as i64;
    let packed = markers | pack(v[0]) << 3 | pack(v[1]) << 18 | pack(v[2]) << 33;
    w.u8(packed as u8)
        .u8((packed >> 8) as u8)
        .i32((packed >> 16) as u32 as i32);
    if more {
        w.var_int((scale >> 2) as i32);
    }
}

/// `set_entity_motion`: скорость сущности (блоков за тик).
pub fn set_entity_motion(id: i32, entity_id: i32, movement: [f64; 3]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id);
    lp_vec3(&mut w, movement);
    w.buf
}

/// `add_entity_motion`: прибавка к скорости (толчок взрывом), а не новая скорость.
pub fn add_entity_motion(id: i32, entity_id: i32, impulse: [f64; 3]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id);
    lp_vec3(&mut w, impulse);
    w.buf
}

/// Взрыв для клиента (`ClientboundExplodePacket`): звук, вспышку и дым от
/// выбитых блоков он рисует сам.
pub struct Explode<'a> {
    pub center: [f64; 3],
    pub radius: f32,
    /// Сколько блоков задето: от этого зависит число частиц.
    pub blocks: i32,
    /// Частица вспышки и звук — ID в реестрах; `None` — без них.
    pub particle: Option<i32>,
    pub sound: Option<i32>,
    /// Частицы блоков: ID, масштаб, скорость, вес.
    pub block_particles: &'a [(i32, f32, f32, i32)],
}

pub fn explode(id: i32, e: &Explode<'_>) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    for v in e.center {
        w.f64(v);
    }
    w.f32(e.radius).i32(e.blocks);
    w.bool(e.particle.is_some());
    if let Some(particle) = e.particle {
        w.var_int(particle);
    }
    w.bool(e.sound.is_some());
    if let Some(sound) = e.sound {
        // `Holder`: 0 — значение целиком, иначе ID + 1.
        w.var_int(sound + 1);
    }
    w.var_int(e.block_particles.len() as i32);
    for &(particle, scaling, speed, weight) in e.block_particles {
        w.var_int(particle).f32(scaling).f32(speed).var_int(weight);
    }
    w.buf
}

/// `entity_position_sync`: точная позиция сущности; голова смотрит туда же,
/// куда тело.
///
/// Именно этот пакет, а не `teleport_entity`: клиент считает дельты
/// `move_entity_*` от своей базы (`VecDeltaCodec.base`), и сдвигают её только
/// они, `add_entity` и `entity_position_sync`. После `teleport_entity` база
/// остаётся прежней, и следующая дельта навсегда уводит сущность в сторону.
pub fn entity_position_sync(
    id: i32,
    entity_id: i32,
    pos: [f64; 3],
    yaw: f32,
    pitch: f32,
    on_ground: bool,
) -> Vec<u8> {
    entity_position_sync_head(id, entity_id, pos, (yaw, pitch, yaw), on_ground)
}

/// То же с отдельным поворотом головы: `(тело, наклон, голова)`.
pub fn entity_position_sync_head(
    id: i32,
    entity_id: i32,
    pos: [f64; 3],
    (yaw, pitch, head): (f32, f32, f32),
    on_ground: bool,
) -> Vec<u8> {
    let mut w = Writer::new();
    // `PositionPath.Type.LINEAR`: одна точка без шагов.
    w.var_int(id).var_int(entity_id).var_int(0);
    for v in pos {
        w.f64(v);
    }
    w.f32(yaw).f32(pitch).f32(head).bool(on_ground);
    w.buf
}

/// `ClientboundMoveVehiclePacket`: сервер ставит транспорт, который ведёт
/// сам клиент (его `entity_position_sync` водитель не слушает).
pub fn move_vehicle(id: i32, pos: [f64; 3], yaw: f32, pitch: f32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    for v in pos {
        w.f64(v);
    }
    w.f32(yaw).f32(pitch);
    w.buf
}

/// `ServerboundMoveVehiclePacket`: позиция, поворот и «на земле».
pub fn read_move_vehicle(r: &mut Reader) -> Result<([f64; 3], f32, f32, bool)> {
    let pos = [r.f64()?, r.f64()?, r.f64()?];
    let (yaw, pitch) = (r.f32()?, r.f32()?);
    if !pos.iter().all(|v| v.is_finite()) || !yaw.is_finite() || !pitch.is_finite() {
        return Err(crate::ProtocolError::InvalidValue(
            "vehicle movement is not finite",
        ));
    }
    Ok((pos, yaw, pitch, r.bool()?))
}

pub fn rotate_head(id: i32, entity_id: i32, yaw: f32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id).u8(angle(yaw));
    w.buf
}

pub fn remove_entities(id: i32, entity_ids: &[i32]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_ids.len() as i32);
    for &e in entity_ids {
        w.var_int(e);
    }
    w.buf
}

/// Поля `ServerboundMovePlayerPacket` после ID: что есть в пакете, то `Some`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Move {
    pub pos: Option<[f64; 3]>,
    pub rot: Option<(f32, f32)>,
    pub on_ground: bool,
}

pub fn read_move(r: &mut Reader, has_pos: bool, has_rot: bool) -> Result<Move> {
    let pos = if has_pos {
        let pos = [r.f64()?, r.f64()?, r.f64()?];
        // NaN и бесконечность ломают позицию игрока, сравнения границ и
        // вычисление чанков; ванильный сервер такие пакеты не принимает.
        if !pos.iter().all(|v| v.is_finite()) {
            return Err(crate::ProtocolError::InvalidValue(
                "movement position is not finite",
            ));
        }
        Some(pos)
    } else {
        None
    };
    let rot = if has_rot {
        let (yaw, pitch) = (r.f32()?, r.f32()?);
        if !yaw.is_finite() || !pitch.is_finite() {
            return Err(crate::ProtocolError::InvalidValue(
                "movement rotation is not finite",
            ));
        }
        Some((yaw, pitch))
    } else {
        None
    };
    Ok(Move {
        pos,
        rot,
        on_ground: r.u8()? & 1 != 0,
    })
}

/// `move_entity_pos_rot` с линейной дельтой (шагов 0): смещение в 1/4096 блока.
pub fn move_entity_pos_rot(
    id: i32,
    entity_id: i32,
    delta: [i16; 3],
    yaw: f32,
    pitch: f32,
    on_ground: bool,
) -> Vec<u8> {
    let mut w = Writer::new();
    // Свойства: бит 0 — onGround, остальные — число шагов (0 = линейная дельта).
    w.var_int(id).var_int(entity_id).var_int(on_ground as i32);
    for d in delta {
        w.u16(d as u16);
    }
    w.u8(angle(yaw)).u8(angle(pitch));
    w.buf
}

/// `move_entity_pos` с линейной дельтой: сдвиг без поворота.
pub fn move_entity_pos(id: i32, entity_id: i32, delta: [i16; 3], on_ground: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id).var_int(on_ground as i32);
    for d in delta {
        w.u16(d as u16);
    }
    w.buf
}

/// `ServerEntity.positionChanged`: сдвиг короче `sqrt(7.63e-6)` блока клиентам
/// не нужен.
pub fn moved(from: [i64; 3], to: [i64; 3]) -> bool {
    let sum: f64 = (0..3)
        .map(|i| ((to[i] - from[i]) as f64 / 4096.0).powi(2))
        .sum();
    sum >= f64::from(7.6293945E-6f32)
}

/// Поворот сменился хотя бы на единицу пакета (1/256 оборота).
pub fn turned(from: f32, to: f32) -> bool {
    angle(from) != angle(to)
}

/// `move_entity_rot`: поворот без сдвига.
pub fn move_entity_rot(id: i32, entity_id: i32, yaw: f32, pitch: f32, on_ground: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id).u8(u8::from(on_ground));
    w.u8(angle(yaw)).u8(angle(pitch));
    w.buf
}

/// База, от которой дельту не посчитать: следующий пакет о движении будет
/// `entity_position_sync`. Ставится, когда кто-то из зрителей мог получить
/// сущность не с той точки, что разослана остальным.
pub const UNSENT: [i64; 3] = [i64::MAX / 2; 3];

/// Позиция в единицах дельты (`VecDeltaCodec.encode`: `Math.round(v * 4096)`,
/// половина округляется вверх и у отрицательных).
pub fn quantize(pos: [f64; 3]) -> [i64; 3] {
    pos.map(|v| (v * 4096.0 + 0.5).floor() as i64)
}

/// Дельта между квантованными позициями, если каждая компонента влезает в short.
pub fn delta(from: [i64; 3], to: [i64; 3]) -> Option<[i16; 3]> {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    Some([
        i16::try_from(d[0]).ok()?,
        i16::try_from(d[1]).ok()?,
        i16::try_from(d[2]).ok()?,
    ])
}

#[cfg(test)]
mod move_tests {
    use super::*;

    /// `VecDeltaCodec.delta(...).lengthSqr() >= 7.6293945E-6F`.
    #[test]
    fn tiny_steps_are_not_sent() {
        assert!(!moved([0; 3], [11, 0, 0]));
        assert!(moved([0; 3], [12, 0, 0]));
        assert!(moved(UNSENT, [0; 3]));
        assert!(!turned(0.1, 1.3));
        assert!(turned(0.1, 1.5));
    }

    #[test]
    fn position_only_step_has_no_rotation() {
        assert_eq!(
            move_entity_pos(9, 7, [1, 0, -1], true),
            [9, 7, 1, 0, 1, 0, 0, 0xff, 0xff]
        );
    }

    #[test]
    fn pose_metadata_uses_serializer_20() {
        let p = entity_meta(0x10, 7, &[(6, Meta::Pose(2))]);
        assert_eq!(p, [0x10, 7, 6, 20, 2, 0xff]);
    }

    #[test]
    fn metadata_serializers_match_vanilla_26_3_ids() {
        // `EntityDataSerializers` порядок регистрации: BYTE(0), INT(1),
        // LONG(2), FLOAT(3), STRING(4), COMPONENT(5), OPTIONAL_COMPONENT(6),
        // ITEM_STACK(7), BOOLEAN(8), ROTATIONS(9), BLOCK_POS(10),
        // OPTIONAL_BLOCK_POS(11), DIRECTION(12), OPTIONAL_LIVING_ENTITY_REFERENCE(13),
        // BLOCK_STATE(14), OPTIONAL_BLOCK_STATE(15), PARTICLE(16), PARTICLES(17),
        // VILLAGER_DATA(18), OPTIONAL_UNSIGNED_INT(19), POSE(20), ...
        // FROG_VARIANT(27), SNIFFER_STATE(35), ARMADILLO_STATE(36),
        // COPPER_GOLEM_STATE(37), WEATHERING_COPPER_STATE(38), VECTOR3(39), QUATERNION(40).
        let ids = |field: Meta| {
            let p = entity_meta(0, 5, &[(1, field)]);
            let mut r = Reader::new(&p);
            let _ = r.var_int();
            let _ = r.var_int();
            let _ = r.u8();
            r.var_int().unwrap()
        };
        assert_eq!(ids(Meta::Bool(true)), 8);
        assert_eq!(ids(Meta::Particle(vec![1])), 16);
        assert_eq!(ids(Meta::Particles(vec![])), 17);
        assert_eq!(ids(Meta::Pose(1)), 20);
        assert_eq!(ids(Meta::CatVariant(1)), 21);
        assert_eq!(ids(Meta::CatSoundVariant(1)), 22);
        assert_eq!(ids(Meta::CowVariant(1)), 23);
        assert_eq!(ids(Meta::ZombieNautilusVariant(1)), 32);
        assert_eq!(ids(Meta::CowSoundVariant(1)), 24);
        assert_eq!(ids(Meta::WolfVariant(1)), 25);
        assert_eq!(ids(Meta::WolfSoundVariant(1)), 26);
        assert_eq!(ids(Meta::FrogVariant(1)), 27);
        assert_eq!(ids(Meta::PigVariant(1)), 28);
        assert_eq!(ids(Meta::PigSoundVariant(1)), 29);
        assert_eq!(ids(Meta::ChickenVariant(1)), 30);
        assert_eq!(ids(Meta::ChickenSoundVariant(1)), 31);
        assert_eq!(ids(Meta::SnifferState(1)), 35);
        assert_eq!(ids(Meta::ArmadilloState(1)), 36);
        assert_eq!(ids(Meta::GolemState(1)), 37);
        assert_eq!(ids(Meta::WeatheringState(1)), 38);
        assert_eq!(ids(Meta::Vector3([0.0; 3])), 39);
        assert_eq!(ids(Meta::Quaternion([0.0; 4])), 40);
        assert_eq!(ids(Meta::Profile(Box::default())), 41);
        assert_eq!(ids(Meta::HumanoidArm(true)), 42);
        assert_eq!(ids(Meta::DyeColor(3)), 43);
        // `mob_data`: BOOLEAN для детёныша; видимость имени шлют общие поля.
        let data = mob_data(
            0,
            5,
            Some(20.0),
            Some(true),
            None,
            Some(&serde_json::json!("x")),
        );
        assert!(
            data.windows(3).any(|w| w == [16, 8, 1]),
            "baby serializer: {data:?}"
        );
        let sleeping = crate::inventory::set_entity_sleeping(0, 5, None);
        assert!(sleeping.windows(2).any(|w| w == [6, 20]), "{sleeping:?}");
        let boat = crate::inventory::boat_data(0, 5, 0, 0, 0.0, (true, false));
        assert!(boat.windows(3).any(|w| w == [11, 8, 1]), "{boat:?}");
        assert!(boat.windows(3).any(|w| w == [12, 8, 0]), "{boat:?}");
        let cart = crate::inventory::furnace_cart_fuel(0, 5, true);
        assert!(cart.windows(3).any(|w| w == [13, 8, 1]), "{cart:?}");
    }

    #[test]
    fn deltas() {
        let a = quantize([1.0, 2.0, 3.0]);
        assert_eq!(delta(a, quantize([1.5, 2.0, 2.0])), Some([2048, 0, -4096]));
        assert_eq!(
            delta(a, quantize([9.0, 2.0, 3.0])),
            None,
            "8 блоков не влезает"
        );
        assert_eq!(delta(UNSENT, a), None, "неизвестная база — точная позиция");
        assert_eq!(delta(UNSENT, quantize([-3.0e7, 0.0, 0.0])), None);
        // `Math.round`: половина — вверх, иначе база разойдётся с клиентом.
        assert_eq!(quantize([-0.5 / 4096.0, 0.5 / 4096.0, 0.0]), [0, 1, 0]);
        let p = move_entity_pos_rot(0x33, 7, [1, -1, 0], 90.0, 0.0, true);
        assert_eq!(p, [0x33, 7, 1, 0, 1, 0xff, 0xff, 0, 0, 64, 0]);
        assert_eq!(
            move_entity_rot(0x34, 7, 90.0, 0.0, false),
            [0x34, 7, 0, 64, 0]
        );
    }

    #[test]
    fn non_finite_movement_is_rejected() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut w = Writer::new();
            w.f64(bad).f64(0.0).f64(0.0).u8(1);
            assert!(
                read_move(&mut Reader::new(&w.buf), true, false).is_err(),
                "position {bad} must be rejected"
            );
        }
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut w = Writer::new();
            w.f32(bad).f32(0.0).u8(1);
            assert!(
                read_move(&mut Reader::new(&w.buf), false, true).is_err(),
                "rotation {bad} must be rejected"
            );
        }
        let mut w = Writer::new();
        w.f64(1.0).f64(2.0).f64(3.0).u8(1);
        assert!(read_move(&mut Reader::new(&w.buf), true, false).is_ok());
    }

    #[test]
    fn non_finite_vehicle_movement_is_rejected() {
        let mut w = Writer::new();
        w.f64(0.0)
            .f64(f64::NAN)
            .f64(0.0)
            .f32(0.0)
            .f32(0.0)
            .bool(true);
        assert!(read_move_vehicle(&mut Reader::new(&w.buf)).is_err());
        let mut w = Writer::new();
        w.f64(0.0)
            .f64(0.0)
            .f64(0.0)
            .f32(f32::INFINITY)
            .f32(0.0)
            .bool(true);
        assert!(read_move_vehicle(&mut Reader::new(&w.buf)).is_err());
        let mut w = Writer::new();
        w.f64(1.0).f64(2.0).f64(3.0).f32(90.0).f32(0.0).bool(true);
        assert!(read_move_vehicle(&mut Reader::new(&w.buf)).is_ok());
    }
}

/// `BlockPos.asLong`: x — 26 бит (старшие), z — 26, y — 12 (младшие).
pub fn pack_block_pos([x, y, z]: [i32; 3]) -> i64 {
    ((x as i64 & 0x3ff_ffff) << 38) | ((z as i64 & 0x3ff_ffff) << 12) | (y as i64 & 0xfff)
}

pub fn unpack_block_pos(v: i64) -> [i32; 3] {
    [
        (v >> 38) as i32,
        (v << 52 >> 52) as i32,
        (v << 26 >> 38) as i32,
    ]
}

pub fn block_update(id: i32, pos: [i32; 3], state: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).i64(pack_block_pos(pos)).var_int(state);
    w.buf
}

/// `block_entity_data`: позиция, тип блок-сущности и сетевой NBT (без имени).
pub fn block_entity_data(id: i32, pos: [i32; 3], kind: i32, nbt: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).i64(pack_block_pos(pos)).var_int(kind);
    w.buf.extend_from_slice(nbt);
    w.buf
}

/// `ClientboundTagQueryPacket`: ответ на F3+I. `None` — блока/сущности нет,
/// `writeNbt(null)` пишет END.
pub fn tag_query(id: i32, transaction: i32, nbt: Option<&[u8]>) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(transaction);
    match nbt {
        Some(bytes) => w.buf.extend_from_slice(bytes),
        None => {
            w.u8(0);
        }
    }
    w.buf
}

/// `ClientboundOpenSignEditorPacket`: редактор таблички у клиента (`is_front_text`).
pub fn open_sign_editor(id: i32, pos: [i32; 3], front: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).i64(pack_block_pos(pos)).bool(front);
    w.buf
}

/// `ClientboundTransferPacket`: клиент переподключается к `host:port`.
pub fn transfer(id: i32, host: &str, port: u16) -> Vec<u8> {
    let mut w = Writer::new();
    // Свойства для нового сервера (`properties`): передавать нечего.
    w.var_int(id)
        .string(host)
        .var_int(i32::from(port))
        .var_int(0);
    w.buf
}

/// `ClientboundResourcePackPushPacket`: пачка, URL, SHA-1 hex, обязательность
/// и необязательный запрос.
pub fn resource_pack_push(
    id: i32,
    pack: Uuid,
    url: &str,
    hash: &str,
    required: bool,
    prompt: Option<&serde_json::Value>,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .uuid(pack)
        .string(url)
        .string(hash)
        .bool(required);
    match prompt {
        Some(prompt) => {
            w.bool(true);
            crate::text::write_component(&mut w, prompt);
        }
        None => {
            w.bool(false);
        }
    }
    w.buf
}

/// `ClientboundResourcePackPopPacket`: снять пачку `pack` или все (`None`).
pub fn resource_pack_pop(id: i32, pack: Option<Uuid>) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    match pack {
        Some(pack) => {
            w.bool(true).uuid(pack);
        }
        None => {
            w.bool(false);
        }
    }
    w.buf
}

/// `ClientboundSoundPacket`: звук из реестра в точке (координаты × 8), с зерном.
pub fn sound(
    id: i32,
    sound: i32,
    source: i32,
    pos: [f64; 3],
    volume: f32,
    pitch: f32,
    seed: i64,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(sound + 1)
        .var_int(source)
        .i32((pos[0] * 8.0) as i32)
        .i32((pos[1] * 8.0) as i32)
        .i32((pos[2] * 8.0) as i32)
        .f32(volume)
        .f32(pitch)
        .i64(seed);
    w.buf
}

/// То же по имени: звука может не быть в реестре.
pub fn sound_named(
    id: i32,
    name: &str,
    source: i32,
    pos: [f64; 3],
    volume: f32,
    pitch: f32,
    seed: i64,
) -> Vec<u8> {
    let mut w = Writer::new();
    // `ByteBufCodecs.holder`: 0 — звук целиком: имя и необязательная дальность.
    w.var_int(id).var_int(0).string(name).bool(false);
    w.var_int(source);
    for v in pos {
        w.i32((v * 8.0) as i32);
    }
    w.f32(volume).f32(pitch).i64(seed);
    w.buf
}

/// `ClientboundSoundEntityPacket`: звук из реестра, привязанный к сущности;
/// клиент ведёт его за сущностью, координаты не передаются.
pub fn sound_entity(
    id: i32,
    sound: i32,
    source: i32,
    entity: i32,
    volume: f32,
    pitch: f32,
    seed: i64,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(sound + 1)
        .var_int(source)
        .var_int(entity)
        .f32(volume)
        .f32(pitch)
        .i64(seed);
    w.buf
}

/// То же по имени: звук ресурс-пака, которого нет в реестре.
pub fn sound_entity_named(
    id: i32,
    name: &str,
    source: i32,
    entity: i32,
    volume: f32,
    pitch: f32,
    seed: i64,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(0).string(name).bool(false);
    w.var_int(source)
        .var_int(entity)
        .f32(volume)
        .f32(pitch)
        .i64(seed);
    w.buf
}

/// `ClientboundLevelEventPacket`: событие мира (2001 — ломка блока с частицами и звуком).
pub fn level_event(id: i32, event: i32, pos: [i32; 3], data: i32, global: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .i32(event)
        .i64(pack_block_pos(pos))
        .i32(data)
        .bool(global);
    w.buf
}

/// `block_event`: крышка сундука (`action` 1, `param` — сколько игроков смотрят).
/// `block` — ID в реестре `block`, не состояние.
pub fn block_event(id: i32, pos: [i32; 3], action: u8, param: u8, block: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .i64(pack_block_pos(pos))
        .u8(action)
        .u8(param)
        .var_int(block);
    w.buf
}

/// `ClientboundSetTitleTextPacket` / `set_subtitle_text` / `set_action_bar_text`:
/// текстовый компонент без дополнительных полей.
pub fn plain_component_packet(id: i32, text: &serde_json::Value) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    crate::text::write_component(&mut w, text);
    w.buf
}

/// Тело player-chat пакета (без адресации): текст, время и тип чата.
pub struct PlayerChatBody<'a> {
    pub content: &'a str,
    pub timestamp: i64,
    pub salt: i64,
    /// Что показать вместо `content` (плагин изменил сообщение).
    pub unsigned: Option<&'a serde_json::Value>,
    pub chat_type: ChatKind,
    pub name: &'a serde_json::Value,
    pub target: Option<&'a serde_json::Value>,
}

/// `ClientboundPlayerChatPacket`: сообщение игрока (unsigned-вариант).
///
/// Раскладка (26.x): globalIndex, sender, index, signature?,
/// body(content,timestamp,salt), lastSeen, unsignedContent?, filterMask,
/// chatType(id, name, target?). Мы не подписываем чат (`signature = None`).
///
/// `globalIndex` — сквозной номер сообщений у каждого получателя свой: здесь
/// пишется ноль, настоящий ставит [`number_chat`] при отправке.
pub fn player_chat(id: i32, sender: Uuid, index: i32, body: &PlayerChatBody<'_>) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(0)
        .uuid(sender)
        .var_int(index)
        .bool(false)
        .string(body.content)
        .i64(body.timestamp)
        .i64(body.salt)
        .var_int(0)
        .bool(body.unsigned.is_some());
    if let Some(unsigned) = body.unsigned {
        crate::text::write_component(&mut w, unsigned);
    }
    w.var_int(0);
    write_bound_chat(&mut w, body.chat_type, body.name, body.target);
    w.buf
}

/// Тот же `player_chat` с номером `index` (`nextChatIndex++`): клиент рвёт
/// соединение, если номера идут не подряд.
pub fn number_chat(packet: &[u8], index: i32) -> Result<Vec<u8>> {
    let mut r = Reader::new(packet);
    let id = r.var_int()?;
    r.var_int()?;
    let mut w = Writer::new();
    w.var_int(id).var_int(index);
    w.buf.extend_from_slice(r.remaining());
    Ok(w.buf)
}

/// `Holder<ChatType>` в пакете.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatKind {
    /// Запись реестра `chat_type` по сетевому номеру.
    Registered(i32),
    /// Вид без обвязки: показать только текст сообщения.
    Raw,
}

/// `ChatType.Bound`: вид, имя отправителя и имя адресата.
fn write_bound_chat(
    w: &mut Writer,
    kind: ChatKind,
    name: &serde_json::Value,
    target: Option<&serde_json::Value>,
) {
    match kind {
        ChatKind::Registered(id) => {
            w.var_int(id + 1);
        }
        ChatKind::Raw => {
            // Вписанный вид: строка и озвучка — `%s` с параметром CONTENT,
            // пустой стиль.
            w.var_int(0);
            for _ in 0..2 {
                w.string("%s").var_int(1).var_int(2).u8(10).u8(0);
            }
        }
    }
    crate::text::write_component(w, name);
    w.bool(target.is_some());
    if let Some(target) = target {
        crate::text::write_component(w, target);
    }
}

/// `ClientboundDisguisedChatPacket`: сообщение без подписи игрока.
pub fn disguised_chat(
    id: i32,
    message: &serde_json::Value,
    kind: ChatKind,
    name: &serde_json::Value,
    target: Option<&serde_json::Value>,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    crate::text::write_component(&mut w, message);
    write_bound_chat(&mut w, kind, name, target);
    w.buf
}

/// `ClientboundPlayerCombatKillPacket`: экран смерти и его текст.
pub fn player_combat_kill(id: i32, player: i32, message: &serde_json::Value) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(player);
    crate::text::write_component(&mut w, message);
    w.buf
}

/// `ClientboundSetTitlesAnimationPacket`: тики появления, пребывания, исчезновения.
pub fn titles_animation(id: i32, fade_in: i32, stay: i32, fade_out: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).i32(fade_in).i32(stay).i32(fade_out);
    w.buf
}

/// `ClientboundClearTitlesPacket`: сбросить заголовок (`reset` — сразу).
pub fn clear_titles(id: i32, reset: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).bool(reset);
    w.buf
}

/// `ClientboundStopSoundPacket`: остановить звук (`sound` — `None` значит все).
///
/// Источник `Some(0)` — категория `master`. `None` — категория не задана.
pub fn stop_sound(id: i32, sound: Option<&str>, source: Option<i32>) -> Vec<u8> {
    let mut w = Writer::new();
    // Флаги: 1 — есть источник, 2 — есть имя звука.
    w.var_int(id)
        .u8(u8::from(source.is_some()) | (u8::from(sound.is_some()) << 1));
    if let Some(source) = source {
        w.var_int(source);
    }
    if let Some(sound) = sound {
        w.string(sound);
    }
    w.buf
}

/// Формат числа на счёте: пусто, стиль или фиксированный текст.
#[derive(Clone, Debug, PartialEq)]
pub enum NumberFormat {
    Blank,
    Styled(serde_json::Value),
    Fixed(serde_json::Value),
}

/// `ClientboundSetPlayerTeamPacket` (`set_player_team`).
///
/// `mode`: 0 — создать, 1 — удалить, 2 — обновить параметры, 3 — добавить
/// участников, 4 — убрать участников.
#[allow(clippy::too_many_arguments)]
pub fn set_player_team(
    id: i32,
    name: &str,
    mode: u8,
    display: &serde_json::Value,
    prefix: &serde_json::Value,
    suffix: &serde_json::Value,
    nametag: i32,
    collision: i32,
    color: Option<i32>,
    flags: u8,
    players: &[String],
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).string(name).u8(mode);
    if mode == 0 || mode == 2 {
        crate::text::write_component(&mut w, display);
        crate::text::write_component(&mut w, prefix);
        crate::text::write_component(&mut w, suffix);
        w.var_int(nametag).var_int(collision).bool(color.is_some());
        if let Some(color) = color {
            w.var_int(color);
        }
        w.u8(flags);
    }
    if mode == 0 || mode == 3 || mode == 4 {
        w.var_int(players.len() as i32);
        for player in players {
            w.string(player);
        }
    }
    w.buf
}

/// `ClientboundSetObjectivePacket`: `mode` 0 — создать, 1 — убрать, 2 — обновить.
pub fn set_objective(
    id: i32,
    name: &str,
    mode: u8,
    display_name: &serde_json::Value,
    render_type: i32,
    format: Option<&NumberFormat>,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).string(name).u8(mode);
    if mode != 1 {
        crate::text::write_component(&mut w, display_name);
        w.var_int(render_type);
        write_optional_format(&mut w, format);
    }
    w.buf
}

/// `NumberFormatTypes.OPTIONAL_STREAM_CODEC`: флаг и тело.
fn write_optional_format(w: &mut Writer, format: Option<&NumberFormat>) {
    w.bool(format.is_some());
    if let Some(format) = format {
        write_number_format(w, format);
    }
}

fn write_number_format(w: &mut Writer, format: &NumberFormat) {
    match format {
        NumberFormat::Blank => {
            w.var_int(0);
        }
        NumberFormat::Styled(value) => {
            w.var_int(1);
            crate::text::write_component(w, value);
        }
        NumberFormat::Fixed(value) => {
            w.var_int(2);
            crate::text::write_component(w, value);
        }
    }
}

/// `ClientboundSetScorePacket`: держатель, цель, значение, подпись и формат.
pub fn set_score(
    id: i32,
    holder: &str,
    objective: &str,
    value: i32,
    display_name: Option<&serde_json::Value>,
    format: Option<&NumberFormat>,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .string(holder)
        .string(objective)
        .var_int(value);
    w.bool(display_name.is_some());
    if let Some(name) = display_name {
        crate::text::write_component(&mut w, name);
    }
    write_optional_format(&mut w, format);
    w.buf
}

/// `ClientboundResetScorePacket`: снять счёт (или всю цель держателя).
pub fn reset_score(id: i32, holder: &str, objective: Option<&str>) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).string(holder);
    match objective {
        Some(objective) => {
            w.bool(true);
            w.string(objective);
        }
        None => {
            w.bool(false);
        }
    }
    w.buf
}

/// `DisplaySlot.id` по имени слота.
pub fn display_slot_id(slot: &str) -> Option<i32> {
    const TEAMS: [&str; 16] = [
        "black",
        "dark_blue",
        "dark_green",
        "dark_aqua",
        "dark_red",
        "dark_purple",
        "gold",
        "gray",
        "dark_gray",
        "blue",
        "green",
        "aqua",
        "red",
        "light_purple",
        "yellow",
        "white",
    ];
    Some(match slot {
        "list" => 0,
        "sidebar" => 1,
        "below_name" => 2,
        _ => {
            let color = slot.strip_prefix("sidebar.team.")?;
            TEAMS.iter().position(|name| *name == color)? as i32 + 3
        }
    })
}

/// `ClientboundSetDisplayObjectivePacket`: цель в слоте; пустое имя — слот пуст.
pub fn set_display_objective(id: i32, slot: &str, objective: &str) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(display_slot_id(slot).unwrap_or(1))
        .string(objective);
    w.buf
}

/// `ClientboundSetTimePacket` 26.3: возраст мира и карта изменившихся часов
/// `(сетевой id, всего тиков, доля тика, скорость)`; пустая карта — только
/// сверка игрового времени.
pub fn set_time(id: i32, game_time: i64, clocks: &[(i32, i64, f32, f32)]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).i64(game_time).var_int(clocks.len() as i32);
    for &(clock, total, partial, rate) in clocks {
        w.var_int(clock).var_long(total).f32(partial).f32(rate);
    }
    w.buf
}

/// `change_difficulty`: байт сложности (0 мирный … 3 сложный) и флаг блокировки.
pub fn change_difficulty(id: i32, difficulty: u8, locked: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).u8(difficulty).bool(locked);
    w.buf
}

/// `ClientboundPongResponsePacket`: ответ на `ping_request` тем же временем.
pub fn pong_response(id: i32, payload: i64) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).i64(payload);
    w.buf
}

/// `ClientboundSelectAdvancementsTabPacket`: выбранная вкладка достижений
/// или `None` (закрыть).
pub fn select_advancements_tab(id: i32, tab: Option<&str>) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    match tab {
        Some(tab) => {
            w.bool(true).string(tab);
        }
        None => {
            w.bool(false);
        }
    }
    w.buf
}

/// `ClientboundBlockDestructionPacket`: трещины на блоке; стадия вне 0..=9 убирает их.
pub fn block_destruction(id: i32, entity: i32, pos: [i32; 3], stage: i8) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity)
        .i64(pack_block_pos(pos))
        .u8(stage as u8);
    w.buf
}

/// Несколько блоков одной секции: `SectionPos.asLong` (x, z по 22 бита, y 20),
/// затем VarLong `state << 12 | x << 8 | z << 4 | y` (локальные координаты).
pub fn section_blocks_update(id: i32, section: [i32; 3], blocks: &[(u16, u32)]) -> Vec<u8> {
    let [x, y, z] = section;
    let pos =
        ((x as i64 & 0x3f_ffff) << 42) | ((z as i64 & 0x3f_ffff) << 20) | (y as i64 & 0xf_ffff);
    let mut w = Writer::new();
    w.var_int(id).i64(pos).var_int(blocks.len() as i32);
    for &(local, state) in blocks {
        w.var_long(((state as i64) << 12) | local as i64);
    }
    w.buf
}

pub fn block_changed_ack(id: i32, sequence: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(sequence);
    w.buf
}

/// `minecraft:cooldown`: группа `use_cooldown` и длительность в тиках.
pub fn cooldown(id: i32, group: &str, ticks: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).string(group).var_int(ticks);
    w.buf
}

/// `Direction.get3DDataValue` → смещение соседнего блока.
pub fn direction_offset(d: i32) -> Option<[i32; 3]> {
    Some(match d {
        0 => [0, -1, 0],
        1 => [0, 1, 0],
        2 => [0, 0, -1],
        3 => [0, 0, 1],
        4 => [-1, 0, 0],
        5 => [1, 0, 0],
        _ => return None,
    })
}

/// `ServerboundPlayerActionPacket` после ID.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerAction {
    /// Код `Action` (см. константы ниже).
    pub action: i32,
    pub pos: [i32; 3],
    pub face: u8,
    pub sequence: i32,
}

/// `ServerboundPlayerActionPacket.Action`.
pub const START_DESTROY_BLOCK: i32 = 0;
pub const ABORT_DESTROY_BLOCK: i32 = 2;
pub const STOP_DESTROY_BLOCK: i32 = 3;
pub const DROP_ALL_ITEMS: i32 = 4;
pub const DROP_ITEM: i32 = 5;
pub const RELEASE_USE_ITEM: i32 = 6;
/// `CANCEL_USE_ITEM`: прервать использование без выстрела (с 26.4).
pub const CANCEL_USE_ITEM: i32 = 7;
pub const SWAP_ITEM_WITH_OFFHAND: i32 = 8;
/// `STAB`: удар копьём (`PiercingWeapon.attack`).
pub const STAB: i32 = 9;

/// `ServerboundPlayerCommandPacket.Action` (26.3, после ID сущности).
/// 0 — встать с кровати, 3/4 — прыжок на скакуне, 5 — инвентарь скакуна.
/// Присед приходит в `player_input`, не здесь.
pub const STOP_SLEEPING: i32 = 0;
pub const START_SPRINTING: i32 = 1;
pub const STOP_SPRINTING: i32 = 2;
pub const START_RIDING_JUMP: i32 = 3;
pub const OPEN_INVENTORY: i32 = 5;
/// Клиент уже включил бит «полёт на элитрах» локально и ждёт, что сервер его погасит.
pub const START_FALL_FLYING: i32 = 6;

pub fn read_player_action(r: &mut Reader) -> Result<PlayerAction> {
    Ok(PlayerAction {
        action: r.var_int()?,
        pos: unpack_block_pos(r.i64()?),
        face: r.u8()?,
        sequence: r.var_int()?,
    })
}

/// `ServerboundUseItemOnPacket` после ID: рука, BlockHitResult, sequence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UseItemOn {
    pub hand: i32,
    pub pos: [i32; 3],
    pub face: i32,
    /// Точка попадания внутри блока.
    pub cursor: [f32; 3],
    pub sequence: i32,
}

pub fn read_use_item_on(r: &mut Reader) -> Result<UseItemOn> {
    let hand = r.var_int()?;
    let pos = unpack_block_pos(r.i64()?);
    let face = r.var_int()?;
    let cursor = [r.f32()?, r.f32()?, r.f32()?];
    // inside, worldBorderHit.
    r.bytes(2)?;
    Ok(UseItemOn {
        hand,
        pos,
        face,
        cursor,
        sequence: r.var_int()?,
    })
}

/// `ServerboundSignUpdatePacket` после ID: позиция, четыре строки (каждая до
/// 384 символов) и сторона — `SignTextSlot` (0 — задняя, 1 — передняя).
#[derive(Clone, Debug, PartialEq)]
pub struct SignUpdate {
    pub pos: [i32; 3],
    pub front: bool,
    pub lines: [String; 4],
}

pub fn read_sign_update(r: &mut Reader) -> Result<SignUpdate> {
    let pos = unpack_block_pos(r.i64()?);
    let mut lines: [String; 4] = Default::default();
    for l in &mut lines {
        *l = r.string(384)?.to_owned();
    }
    let front = r.var_int()? == 1;
    Ok(SignUpdate { pos, front, lines })
}

/// `ServerboundEditBookPacket` после ID: слот инвентаря (0–8 или 40),
/// до 100 страниц по 1024 символа и название до 32 — если книгу подписывают.
#[derive(Clone, Debug, PartialEq)]
pub struct EditBook {
    pub slot: i32,
    pub pages: Vec<String>,
    pub title: Option<String>,
}

pub fn read_edit_book(r: &mut Reader) -> Result<EditBook> {
    let slot = r.var_int()?;
    let n = r.var_int()?;
    if !(0..=100).contains(&n) {
        return Err(crate::ProtocolError::BadLength(n));
    }
    let mut pages = Vec::with_capacity(n as usize);
    for _ in 0..n {
        pages.push(r.string(1024)?.to_owned());
    }
    let title = if r.bool()? {
        Some(r.string(32)?.to_owned())
    } else {
        None
    };
    Ok(EditBook { slot, pages, title })
}

/// `ClientboundOpenBookPacket`: открыть подписанную книгу в руке (0 — основная).
pub fn open_book(id: i32, hand: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(hand);
    w.buf
}

#[cfg(test)]
mod block_tests {
    use super::*;

    #[test]
    fn edit_book_reads_pages_and_title() {
        let mut w = Writer::new();
        w.var_int(40)
            .var_int(2)
            .string("a")
            .string("b")
            .bool(true)
            .string("T");
        let b = read_edit_book(&mut crate::Reader::new(&w.buf)).unwrap();
        assert_eq!(b.slot, 40);
        assert_eq!(b.pages, ["a", "b"]);
        assert_eq!(b.title.as_deref(), Some("T"));
    }

    #[test]
    fn block_event_time_and_difficulty_roundtrip() {
        let ev = block_event(7, [1, 64, -2], 1, 3, 42);
        let mut r = crate::Reader::new(&ev);
        assert_eq!(r.var_int().unwrap(), 7);
        assert_eq!(unpack_block_pos(r.i64().unwrap()), [1, 64, -2]);
        assert_eq!(r.u8().unwrap(), 1);
        assert_eq!(r.u8().unwrap(), 3);
        assert_eq!(r.var_int().unwrap(), 42);

        let time = set_time(9, 10, &[(0, 1000, 0.0, 1.0)]);
        let mut r = crate::Reader::new(&time);
        assert_eq!(r.var_int().unwrap(), 9);
        assert_eq!(r.i64().unwrap(), 10);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 1000);
        assert_eq!(r.f32().unwrap(), 0.0);
        assert_eq!(r.f32().unwrap(), 1.0);
        assert!(r.remaining().is_empty());

        let cool = cooldown(22, "minecraft:ender_pearl", 20);
        let mut r = crate::Reader::new(&cool);
        assert_eq!(r.var_int().unwrap(), 22);
        assert_eq!(r.string(32767).unwrap(), "minecraft:ender_pearl");
        assert_eq!(r.var_int().unwrap(), 20);
        assert!(r.remaining().is_empty());

        let paused = set_time(9, 10, &[(0, 1000, 0.0, 0.0)]);
        let mut r = crate::Reader::new(&paused);
        assert_eq!(r.var_int().unwrap(), 9);
        assert_eq!(r.i64().unwrap(), 10);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 1000);
        assert_eq!(r.f32().unwrap(), 0.0);
        assert_eq!(r.f32().unwrap(), 0.0);
        assert!(r.remaining().is_empty());

        let rules = game_rule_values(
            40,
            &[("keep_inventory", "true"), ("random_tick_speed", "3")],
        );
        let mut r = crate::Reader::new(&rules);
        assert_eq!(r.var_int().unwrap(), 40);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.string(64).unwrap(), "minecraft:keep_inventory");
        assert_eq!(r.string(32).unwrap(), "true");
        assert_eq!(r.string(64).unwrap(), "minecraft:random_tick_speed");
        assert_eq!(r.string(32).unwrap(), "3");
        assert!(r.remaining().is_empty());

        let diff = change_difficulty(4, 2, false);
        let mut r = crate::Reader::new(&diff);
        assert_eq!(r.var_int().unwrap(), 4);
        assert_eq!(r.u8().unwrap(), 2);
        assert!(!r.bool().unwrap());
        assert!(r.remaining().is_empty());
        assert_eq!(OPEN_INVENTORY, 5);
        assert_eq!(START_FALL_FLYING, 6);
        assert_eq!(START_SPRINTING, 1);
        assert_eq!(STOP_SPRINTING, 2);
    }

    #[test]
    fn block_pos_roundtrip() {
        for p in [
            [0, 0, 0],
            [1, -64, -1],
            [-30_000_000, 2047, 29_999_999],
            [8, -61, 8],
        ] {
            assert_eq!(unpack_block_pos(pack_block_pos(p)), p);
        }
        // Известное значение: (1, 2, 3).
        assert_eq!(pack_block_pos([1, 2, 3]), (1 << 38) | (3 << 12) | 2);
    }
}

/// `LpVec3` обратно (`net.minecraft.network.LpVec3.read`).
pub fn read_lp_vec3(r: &mut Reader) -> Result<[f64; 3]> {
    let a = r.u8()? as i64;
    if a == 0 {
        return Ok([0.0; 3]);
    }
    let b = r.u8()? as i64;
    let c = u32::from_be_bytes(r.bytes(4)?.try_into().unwrap()) as i64;
    let packed = c << 16 | b << 8 | a;
    let mut scale = a & 3;
    if a & 4 != 0 {
        scale |= (r.var_int()? as i64) << 2;
    }
    let unpack = |v: i64| ((v & 32767).min(32766) as f64 * 2.0 / 32766.0 - 1.0) * scale as f64;
    Ok([
        unpack(packed >> 3),
        unpack(packed >> 18),
        unpack(packed >> 33),
    ])
}

/// `interact`: правый клик по сущности (рука, точка на рамке, шифт).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interact {
    pub entity: i32,
    pub hand: i32,
    pub at: [f64; 3],
    pub sneaking: bool,
}

pub fn read_interact(r: &mut Reader) -> Result<Interact> {
    Ok(Interact {
        entity: r.var_int()?,
        hand: r.var_int()?,
        at: read_lp_vec3(r)?,
        sneaking: r.bool()?,
    })
}

/// `set_beacon`: два необязательных эффекта (`Optional<Holder<MobEffect>>`).
pub fn read_set_beacon(r: &mut Reader) -> Result<(Option<i32>, Option<i32>)> {
    let primary = if r.bool()? { Some(r.var_int()?) } else { None };
    let secondary = if r.bool()? { Some(r.var_int()?) } else { None };
    Ok((primary, secondary))
}

/// Метаданные моба (`set_entity_data`): здоровье живого (9, `FLOAT`), детёныш
/// (`AgeableMob.DATA_BABY_ID` 16, `BOOLEAN`), шерсть овцы (`Sheep.DATA_WOOL_ID` 18, `BYTE`),
/// имя (2, `OPTIONAL_COMPONENT`) и его видимость (3, `BOOLEAN`).
pub fn mob_data(
    id: i32,
    entity_id: i32,
    health: Option<f32>,
    baby: Option<bool>,
    wool: Option<u8>,
    name: Option<&serde_json::Value>,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id);
    if let Some(health) = health {
        w.u8(9).var_int(3).f32(health);
    }
    if let Some(baby) = baby {
        w.u8(16).var_int(8).bool(baby);
    }
    if let Some(wool) = wool {
        w.u8(18).var_int(0).u8(wool);
    }
    if let Some(name) = name {
        w.u8(2).var_int(6).bool(true);
        crate::text::write_component(&mut w, name);
    }
    w.u8(0xff);
    w.buf
}

/// Флаги моба (`Mob.DATA_MOB_FLAGS_ID`, индекс 15): 1 — без ИИ, 2 — левша,
/// 4 — агрессивен (зомби поднимает руки).
pub fn mob_flags(id: i32, entity_id: i32, flags: u8) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id);
    w.u8(15).var_int(0).u8(flags);
    w.u8(0xff);
    w.buf
}

/// Значение `SynchedEntityData`: байт, целое (`VarInt`) или логическое.
#[derive(Clone, Debug, PartialEq)]
pub enum Meta {
    Byte(u8),
    Int(i32),
    Float(f32),
    Bool(bool),
    /// `EntityDataSerializers.STRING` (id 4).
    String(String),
    /// `EntityDataSerializers.COMPONENT` (id 5).
    Component(serde_json::Value),
    /// `EntityDataSerializers.OPTIONAL_COMPONENT` (id 6): `CustomName`.
    OptComponent(Option<serde_json::Value>),
    /// `EntityDataSerializers.ITEM_STACK` (id 7): `ItemStack.OPTIONAL_STREAM_CODEC`.
    Slot(crate::inventory::Slot),
    /// `EntityDataSerializers.ROTATIONS` (id 9): три угла `FLOAT`.
    Rotations([f32; 3]),
    /// `EntityDataSerializers.PARTICLES` (id 17): частицы и их цвет, если есть.
    Particles(Vec<(i32, Option<i32>)>),
    /// `EntityDataSerializers.PARTICLE` (id 16): номер вида и его параметры.
    Particle(Vec<u8>),
    VillagerData {
        kind: i32,
        profession: i32,
        level: i32,
    },
    /// `EntityDataSerializers.COPPER_GOLEM_STATE` (id 37): VarInt.
    GolemState(i32),
    /// `EntityDataSerializers.WEATHERING_COPPER_STATE` (id 38): VarInt.
    WeatheringState(i32),
    /// `EntityDataSerializers.ARMADILLO_STATE` (id 36): VarInt.
    ArmadilloState(u8),
    /// `EntityDataSerializers.OPTIONAL_LIVING_ENTITY_REFERENCE` (id 13):
    /// флаг и UUID цели.
    OptUuid(Option<u128>),
    /// `EntityDataSerializers.FROG_VARIANT` (id 27): VarInt.
    FrogVariant(u8),
    /// `EntityDataSerializers.CAT_VARIANT` (id 21): VarInt ID реестра.
    CatVariant(u8),
    /// `EntityDataSerializers.CAT_SOUND_VARIANT` (id 22): VarInt ID реестра.
    CatSoundVariant(u8),
    /// `EntityDataSerializers.COW_VARIANT` (id 23): VarInt ID реестра.
    CowVariant(u8),
    /// `EntityDataSerializers.COW_SOUND_VARIANT` (id 24): VarInt ID реестра.
    CowSoundVariant(u8),
    /// `EntityDataSerializers.WOLF_VARIANT` (id 25): VarInt ID реестра.
    WolfVariant(u8),
    /// `EntityDataSerializers.WOLF_SOUND_VARIANT` (id 26): VarInt ID реестра.
    WolfSoundVariant(u8),
    /// `EntityDataSerializers.PIG_VARIANT` (id 28): VarInt ID реестра.
    PigVariant(u8),
    /// `EntityDataSerializers.PIG_SOUND_VARIANT` (id 29): VarInt ID реестра.
    PigSoundVariant(u8),
    /// `EntityDataSerializers.CHICKEN_VARIANT` (id 30): VarInt ID реестра.
    ChickenVariant(u8),
    /// `EntityDataSerializers.CHICKEN_SOUND_VARIANT` (id 31): VarInt ID реестра.
    ChickenSoundVariant(u8),
    /// `EntityDataSerializers.ZOMBIE_NAUTILUS_VARIANT` (id 32).
    ZombieNautilusVariant(u8),
    /// `EntityDataSerializers.SNIFFER_STATE` (id 35): VarInt.
    SnifferState(u8),
    /// `EntityDataSerializers.LONG` (id 2): VarLong.
    VarLong(i64),
    /// `EntityDataSerializers.OPTIONAL_UNSIGNED_INT` (id 19): 0 = нет,
    /// иначе значение + 1.
    OptInt(Option<i32>),
    /// `EntityDataSerializers.BLOCK_POS` (id 10).
    BlockPos([i32; 3]),
    /// `EntityDataSerializers.OPTIONAL_BLOCK_POS` (id 11): флаг + позиция.
    OptBlockPos(Option<[i32; 3]>),
    /// `EntityDataSerializers.BLOCK_STATE` (id 14): ID состояния.
    BlockState(i32),
    /// `EntityDataSerializers.OPTIONAL_BLOCK_STATE` (id 15): ID состояния, 0 — нет.
    OptBlockState(Option<i32>),
    /// `EntityDataSerializers.DIRECTION` (id 12): 3D data value как VarInt.
    Direction(u8),
    /// `EntityDataSerializers.POSE` (id 21): `Pose` как VarInt.
    Pose(u8),
    /// `EntityDataSerializers.VECTOR3` (id 39): три `FLOAT`.
    Vector3([f32; 3]),
    /// `EntityDataSerializers.QUATERNION` (id 40): четыре `FLOAT` (x, y, z, w).
    Quaternion([f32; 4]),
    /// `EntityDataSerializers.RESOLVABLE_PROFILE` (id 41).
    Profile(Box<crate::components::ItemProfile>),
    /// `EntityDataSerializers.HUMANOID_ARM` (id 42): `true` — правая.
    HumanoidArm(bool),
    /// `EntityDataSerializers.DYE_COLOR` (id 43): VarInt.
    DyeColor(u8),
}

/// `set_entity_data` с произвольными полями `(индекс, значение)`.
/// `ClientboundShowDialogPacket`: `Holder<Dialog>` как ID записи реестра.
pub fn show_dialog(id: i32, dialog: i32) -> Vec<u8> {
    let mut w = Writer::new();
    // `ByteBufCodecs.holder`: номер записи плюс один, 0 — диалог целиком.
    w.var_int(id).var_int(dialog + 1);
    w.buf
}

pub fn entity_meta(id: i32, entity_id: i32, fields: &[(u8, Meta)]) -> Vec<u8> {
    let mut w = Writer::new();
    // Список до маркера `0xFF`: индекс поля — байт, тип — VarInt.
    w.var_int(id).var_int(entity_id);
    for (i, v) in fields {
        match v {
            Meta::Byte(b) => {
                w.u8(*i).var_int(0).u8(*b);
            }
            Meta::Int(n) => {
                w.u8(*i).var_int(1).var_int(*n);
            }
            Meta::Float(v) => {
                w.u8(*i).var_int(3).f32(*v);
            }
            Meta::Bool(b) => {
                w.u8(*i).var_int(8).bool(*b);
            }
            Meta::String(s) => {
                w.u8(*i).var_int(4).string(s);
            }
            Meta::Component(c) => {
                w.u8(*i).var_int(5);
                crate::text::write_component(&mut w, c);
            }
            Meta::OptComponent(c) => {
                w.u8(*i).var_int(6).bool(c.is_some());
                if let Some(c) = c {
                    crate::text::write_component(&mut w, c);
                }
            }
            Meta::Slot(s) => {
                w.u8(*i).var_int(7);
                crate::inventory::write_stack(&mut w, *s);
            }
            Meta::Rotations(r) => {
                w.u8(*i).var_int(9);
                for v in r {
                    w.f32(*v);
                }
            }
            Meta::Particles(list) => {
                w.u8(*i).var_int(17).var_int(list.len() as i32);
                for (particle, color) in list {
                    w.var_int(*particle);
                    if let Some(color) = color {
                        w.i32(*color);
                    }
                }
            }
            Meta::Particle(body) => {
                w.u8(*i).var_int(16);
                w.buf.extend_from_slice(body);
            }
            Meta::VillagerData {
                kind,
                profession,
                level,
            } => {
                w.u8(*i)
                    .var_int(18)
                    .var_int(*kind)
                    .var_int(*profession)
                    .var_int(*level);
            }
            Meta::GolemState(v) => {
                w.u8(*i).var_int(37).var_int(*v);
            }
            Meta::WeatheringState(v) => {
                w.u8(*i).var_int(38).var_int(*v);
            }
            Meta::ArmadilloState(v) => {
                w.u8(*i).var_int(36).var_int(i32::from(*v));
            }
            Meta::FrogVariant(v) => {
                w.u8(*i).var_int(27).var_int(i32::from(*v));
            }
            Meta::CatVariant(v) => {
                w.u8(*i).var_int(21).var_int(i32::from(*v));
            }
            Meta::CatSoundVariant(v) => {
                w.u8(*i).var_int(22).var_int(i32::from(*v));
            }
            Meta::CowVariant(v) => {
                w.u8(*i).var_int(23).var_int(i32::from(*v));
            }
            Meta::CowSoundVariant(v) => {
                w.u8(*i).var_int(24).var_int(i32::from(*v));
            }
            Meta::WolfVariant(v) => {
                w.u8(*i).var_int(25).var_int(i32::from(*v));
            }
            Meta::WolfSoundVariant(v) => {
                w.u8(*i).var_int(26).var_int(i32::from(*v));
            }
            Meta::PigVariant(v) => {
                w.u8(*i).var_int(28).var_int(i32::from(*v));
            }
            Meta::PigSoundVariant(v) => {
                w.u8(*i).var_int(29).var_int(i32::from(*v));
            }
            Meta::ChickenVariant(v) => {
                w.u8(*i).var_int(30).var_int(i32::from(*v));
            }
            Meta::ChickenSoundVariant(v) => {
                w.u8(*i).var_int(31).var_int(i32::from(*v));
            }
            Meta::ZombieNautilusVariant(v) => {
                w.u8(*i).var_int(32).var_int(i32::from(*v));
            }
            Meta::SnifferState(v) => {
                w.u8(*i).var_int(35).var_int(i32::from(*v));
            }
            Meta::VarLong(v) => {
                w.u8(*i).var_int(2).var_long(*v);
            }
            Meta::OptInt(v) => {
                w.u8(*i).var_int(19).var_int(match v {
                    Some(n) => n + 1,
                    None => 0,
                });
            }
            Meta::OptUuid(uuid) => {
                w.u8(*i).var_int(13);
                match uuid {
                    Some(u) => {
                        w.bool(true).uuid(Uuid::from_u128(*u));
                    }
                    None => {
                        w.bool(false);
                    }
                }
            }
            Meta::BlockPos(pos) => {
                w.u8(*i).var_int(10).i64(pack_block_pos(*pos));
            }
            Meta::OptBlockPos(pos) => {
                w.u8(*i).var_int(11);
                match pos {
                    Some(p) => {
                        w.bool(true).i64(pack_block_pos(*p));
                    }
                    None => {
                        w.bool(false);
                    }
                }
            }
            Meta::Pose(pose) => {
                w.u8(*i).var_int(20).var_int(i32::from(*pose));
            }
            Meta::BlockState(state) => {
                w.u8(*i).var_int(14).var_int(*state);
            }
            Meta::OptBlockState(state) => {
                // `OPTIONAL_BLOCK_STATE_CODEC`: одно число, 0 — блока нет.
                w.u8(*i).var_int(15).var_int(state.unwrap_or(0));
            }
            Meta::Direction(dir) => {
                w.u8(*i).var_int(12).var_int(i32::from(*dir));
            }
            Meta::Vector3(v) => {
                w.u8(*i).var_int(39);
                for n in v {
                    w.f32(*n);
                }
            }
            Meta::Quaternion(q) => {
                w.u8(*i).var_int(40);
                for n in q {
                    w.f32(*n);
                }
            }
            Meta::Profile(profile) => {
                w.u8(*i).var_int(41);
                crate::inventory::write_profile(&mut w, profile);
            }
            Meta::HumanoidArm(right) => {
                w.u8(*i).var_int(42).var_int(i32::from(*right));
            }
            Meta::DyeColor(color) => {
                w.u8(*i).var_int(43).var_int(i32::from(*color));
            }
        };
    }
    w.u8(0xff);
    w.buf
}

/// `EquipmentSlot.getId` (рука, ступни, ноги, грудь, голова, вторая рука, тело,
/// седло) в `ordinal`, где вторая рука идёт сразу за первой.
const EQUIPMENT_ORDINALS: [u8; 8] = [0, 2, 3, 4, 5, 1, 6, 7];

/// `set_equipment`: слоты (`EquipmentSlot.getId`, 0 — основная рука) и стопки.
/// По сети едет не `getId`, а порядковый номер слота.
pub fn set_equipment(id: i32, entity_id: i32, slots: &[(u8, crate::inventory::Slot)]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id);
    for (n, &(slot, stack)) in slots.iter().enumerate() {
        let more = if n + 1 < slots.len() { 0x80 } else { 0 };
        w.u8(EQUIPMENT_ORDINALS[usize::from(slot & 7)] | more);
        crate::inventory::write_stack(&mut w, stack);
    }
    w.buf
}

/// `show_dialog` с диалогом целиком (`nbt` — сетевой тег).
pub fn show_inline_dialog(id: i32, nbt: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(0);
    w.buf.extend_from_slice(nbt);
    w.buf
}

/// `player_rotation`: взгляд игрока, оба угла абсолютные.
pub fn player_rotation(id: i32, yaw: f32, pitch: f32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).f32(yaw).bool(false).f32(pitch).bool(false);
    w.buf
}

/// `hurt_animation`: покраснение и наклон от удара с направления `yaw`.
pub fn hurt_animation(id: i32, entity_id: i32, yaw: f32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id).f32(yaw);
    w.buf
}

/// `animate`: действие над сущностью (1 — крит, 2 — магический крит).
pub fn animate(id: i32, entity_id: i32, action: u8) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id).u8(action);
    w.buf
}

#[cfg(test)]
mod lp_tests {
    use super::*;

    #[test]
    fn lp_vec3_roundtrip() {
        for v in [[0.0, 0.0, 0.0], [0.3, -0.7, 0.45], [5.5, 0.25, -9.0]] {
            let mut w = Writer::new();
            lp_vec3(&mut w, v);
            let back = read_lp_vec3(&mut Reader::new(&w.buf)).unwrap();
            for i in 0..3 {
                assert!(
                    (back[i] - v[i]).abs() < 1e-3 * v[i].abs().max(1.0),
                    "{v:?} {back:?}"
                );
            }
        }
    }

    #[test]
    fn dragon_breath_particle_carries_its_power() {
        let ids = |m| entity_meta(1, 2, &[(10, m)]);
        let body = ids(Meta::Particle(vec![8, 0x3F, 0x80, 0, 0]));
        assert_eq!(body, [1, 2, 10, 16, 8, 0x3F, 0x80, 0, 0, 0xFF]);
    }

    #[test]
    fn particles_meta_uses_serializer_17() {
        let p = entity_meta(
            1,
            2,
            &[(10, Meta::Particles(vec![(33, Some(0x26FF_0000u32 as i32))]))],
        );
        let mut r = Reader::new(&p);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.u8().unwrap(), 10);
        assert_eq!(r.var_int().unwrap(), 17);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 33);
        assert_eq!(
            i32::from_be_bytes(r.bytes(4).unwrap().try_into().unwrap()),
            0x26FF_0000u32 as i32
        );
        assert_eq!(r.u8().unwrap(), 0xff);
        assert!(r.remaining().is_empty());
    }

    #[test]
    fn rotations_meta_uses_serializer_9() {
        let p = entity_meta(1, 2, &[(16, Meta::Rotations([1.5, -2.0, 3.0]))]);
        let mut r = Reader::new(&p);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.u8().unwrap(), 16);
        assert_eq!(r.var_int().unwrap(), 9);
        assert_eq!(r.f32().unwrap(), 1.5);
        assert_eq!(r.f32().unwrap(), -2.0);
        assert_eq!(r.f32().unwrap(), 3.0);
        assert_eq!(r.u8().unwrap(), 0xff);
        assert!(r.remaining().is_empty());
    }

    #[test]
    fn float_meta_uses_serializer_3() {
        let p = entity_meta(1, 2, &[(8, Meta::Float(2.5))]);
        let mut r = Reader::new(&p);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.u8().unwrap(), 8);
        assert_eq!(r.var_int().unwrap(), 3);
        assert_eq!(r.f32().unwrap(), 2.5);
        assert_eq!(r.u8().unwrap(), 0xff);
        assert!(r.remaining().is_empty());
    }

    #[test]
    fn show_dialog_is_registry_id() {
        let p = show_dialog(90, 7);
        let mut r = Reader::new(&p);
        assert_eq!(r.var_int().unwrap(), 90);
        assert_eq!(r.var_int().unwrap(), 8);
        assert!(r.remaining().is_empty());
    }

    #[test]
    fn command_minecart_meta_uses_string_and_component_serializers() {
        let p = entity_meta(
            1,
            2,
            &[
                (13, Meta::String("/say hi".into())),
                (14, Meta::Component(serde_json::json!({"text": "ok"}))),
            ],
        );
        let mut r = Reader::new(&p);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.u8().unwrap(), 13);
        assert_eq!(r.var_int().unwrap(), 4);
        assert_eq!(r.string(32767).unwrap(), "/say hi");
        assert_eq!(r.u8().unwrap(), 14);
        assert_eq!(r.var_int().unwrap(), 5);
        assert_eq!(
            crate::text::read_component(&mut r).unwrap(),
            serde_json::json!({"text": "ok"})
        );
        assert_eq!(r.u8().unwrap(), 0xff);
        assert!(r.remaining().is_empty());
    }
}

#[cfg(test)]
mod copper_golem_meta_tests {
    use super::*;

    /// `EntityDataSerializers.OPTIONAL_BLOCK_POS` (id 11): луч кристалла.
    #[test]
    fn opt_block_pos_meta_uses_serializer_11() {
        let packet = entity_meta(0, 7, &[(8, Meta::OptBlockPos(Some([1, 2, 3])))]);
        let mut r = Reader::new(&packet);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 7);
        assert_eq!(r.u8().unwrap(), 8);
        assert_eq!(r.var_int().unwrap(), 11);
        assert!(r.bool().unwrap());
        assert_eq!(r.i64().unwrap(), pack_block_pos([1, 2, 3]));
        assert_eq!(r.u8().unwrap(), 0xff);
        assert!(r.remaining().is_empty());
    }

    /// `CopperGolem`: индекс 16 — `WEATHERING_COPPER_STATE` (38),
    /// индекс 17 — `COPPER_GOLEM_STATE` (37), значения — VarInt.
    #[test]
    fn copper_golem_meta_uses_new_serializers() {
        let packet = entity_meta(
            0,
            5,
            &[(16, Meta::WeatheringState(3)), (17, Meta::GolemState(1))],
        );
        let mut r = Reader::new(&packet);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 5);
        assert_eq!(r.u8().unwrap(), 16);
        assert_eq!(r.var_int().unwrap(), 38);
        assert_eq!(r.var_int().unwrap(), 3);
        assert_eq!(r.u8().unwrap(), 17);
        assert_eq!(r.var_int().unwrap(), 37);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.u8().unwrap(), 0xff);
        assert!(r.remaining().is_empty());
    }

    /// `Fox`: OPTIONAL_LIVING_ENTITY_REFERENCE (13) — флаг и UUID.
    #[test]
    fn optional_living_entity_reference_meta() {
        let uuid = Uuid::from_u128(0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10);
        let packet = entity_meta(0, 5, &[(20, Meta::OptUuid(Some(uuid.as_u128())))]);
        let mut r = Reader::new(&packet);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 5);
        assert_eq!(r.u8().unwrap(), 20);
        assert_eq!(r.var_int().unwrap(), 13);
        assert!(r.bool().unwrap());
        assert_eq!(r.uuid().unwrap(), uuid);
        assert_eq!(r.u8().unwrap(), 0xff);
        assert!(r.remaining().is_empty());

        let packet = entity_meta(0, 5, &[(21, Meta::OptUuid(None))]);
        let mut r = Reader::new(&packet);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 5);
        assert_eq!(r.u8().unwrap(), 21);
        assert_eq!(r.var_int().unwrap(), 13);
        assert!(!r.bool().unwrap());
        assert_eq!(r.u8().unwrap(), 0xff);
        assert!(r.remaining().is_empty());
    }

    /// `Frog`: FROG_VARIANT (27) и OPTIONAL_UNSIGNED_INT (19).
    #[test]
    fn frog_meta_serializers() {
        let packet = entity_meta(
            0,
            5,
            &[(18, Meta::FrogVariant(2)), (19, Meta::OptInt(Some(7)))],
        );
        let mut r = Reader::new(&packet);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 5);
        assert_eq!(r.u8().unwrap(), 18);
        assert_eq!(r.var_int().unwrap(), 27);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.u8().unwrap(), 19);
        assert_eq!(r.var_int().unwrap(), 19);
        assert_eq!(r.var_int().unwrap(), 8);
        assert_eq!(r.u8().unwrap(), 0xff);

        let packet = entity_meta(0, 5, &[(19, Meta::OptInt(None))]);
        let mut r = Reader::new(&packet);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 5);
        assert_eq!(r.u8().unwrap(), 19);
        assert_eq!(r.var_int().unwrap(), 19);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.u8().unwrap(), 0xff);
        assert!(r.remaining().is_empty());
    }

    #[test]
    fn sound_entity_packet_layout() {
        let packet = sound_entity(61, 7, 2, 42, 0.8, 1.2, 99);
        let mut r = Reader::new(&packet);
        assert_eq!(r.var_int().unwrap(), 61);
        assert_eq!(r.var_int().unwrap(), 8);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.var_int().unwrap(), 42);
        assert_eq!(r.f32().unwrap(), 0.8);
        assert_eq!(r.f32().unwrap(), 1.2);
        assert_eq!(r.i64().unwrap(), 99);
        assert!(r.remaining().is_empty());
    }

    #[test]
    fn resource_pack_push_and_pop_packets() {
        let uuid = Uuid::from_u128(42);
        let prompt = serde_json::json!({"text": "Need it"});
        let push = resource_pack_push(
            82,
            uuid,
            "https://example.test/p.zip",
            "abcd",
            true,
            Some(&prompt),
        );
        let mut r = Reader::new(&push);
        assert_eq!(r.var_int().unwrap(), 82);
        assert_eq!(r.uuid().unwrap(), uuid);
        assert_eq!(r.string(256).unwrap(), "https://example.test/p.zip");
        assert_eq!(r.string(64).unwrap(), "abcd");
        assert!(r.bool().unwrap());
        assert!(r.bool().unwrap());
        assert_eq!(crate::text::read_component(&mut r).unwrap(), prompt);
        assert!(r.remaining().is_empty());

        let pop = resource_pack_pop(81, None);
        let mut r = Reader::new(&pop);
        assert_eq!(r.var_int().unwrap(), 81);
        assert!(!r.bool().unwrap());
        assert!(r.remaining().is_empty());

        let pop = resource_pack_pop(81, Some(uuid));
        let mut r = Reader::new(&pop);
        assert_eq!(r.var_int().unwrap(), 81);
        assert!(r.bool().unwrap());
        assert_eq!(r.uuid().unwrap(), uuid);
        assert!(r.remaining().is_empty());
    }
}

#[cfg(test)]
mod block_editor_packet_tests {
    use super::*;

    #[test]
    fn set_jigsaw_block_fields_and_joint_default() {
        let mut w = Writer::new();
        w.i64(pack_block_pos([10, 64, -5]))
            .string("minecraft:building")
            .string("minecraft:corner")
            .string("minecraft:village/plains")
            .string("minecraft:oak_planks")
            .string("unknown")
            .var_int(-3)
            .var_int(7);
        let mut r = Reader::new(&w.buf);
        let u = read_set_jigsaw_block(&mut r).unwrap();
        assert_eq!(u.pos, [10, 64, -5]);
        assert_eq!(u.name, "minecraft:building");
        assert_eq!(u.target, "minecraft:corner");
        assert_eq!(u.pool, "minecraft:village/plains");
        assert_eq!(u.final_state, "minecraft:oak_planks");
        assert_eq!(u.joint, "aligned");
        assert_eq!(u.selection_priority, -3);
        assert_eq!(u.placement_priority, 7);
    }

    #[test]
    fn set_structure_block_compressed_offset_size_and_flags() {
        let mut w = Writer::new();
        w.i64(pack_block_pos([1, 2, 3]))
            .var_int(2)
            .var_int(1)
            .string("minecraft:probe")
            .u8((-17i8) as u8)
            .u8(60i8 as u8)
            .u8((-60i8) as u8)
            .u8(100u8)
            .u8(4)
            .u8(48)
            .var_int(2)
            .var_int(7)
            .string("meta")
            .f32(0.25)
            .var_long(123456789)
            .u8(1 | 8 | 4);
        let mut r = Reader::new(&w.buf);
        let u = read_set_structure_block(&mut r).unwrap();
        assert_eq!(u.pos, [1, 2, 3]);
        assert_eq!(u.update_type, 2);
        assert_eq!(u.mode, 1);
        assert_eq!(u.name, "minecraft:probe");
        assert_eq!(u.offset, [-17, 48, -48]);
        assert_eq!(u.size, [48, 4, 48]);
        assert_eq!(u.mirror, 2);
        assert_eq!(u.rotation, 3);
        assert_eq!(u.metadata, "meta");
        assert_eq!(u.integrity, 0.25);
        assert_eq!(u.seed, 123456789);
        assert!(u.ignore_entities);
        assert!(u.strict);
        assert!(!u.show_air);
        assert!(u.show_bounding_box);
    }

    #[test]
    fn jigsaw_generate_reads_pos_levels_and_keep() {
        let mut w = Writer::new();
        w.i64(pack_block_pos([4, 80, -2])).var_int(7).bool(true);
        let mut r = Reader::new(&w.buf);
        let u = read_jigsaw_generate(&mut r).unwrap();
        assert_eq!(u.pos, [4, 80, -2]);
        assert_eq!(u.levels, 7);
        assert!(u.keep_jigsaws);
    }

    #[test]
    fn test_instance_block_action_roundtrip_fields() {
        let mut w = Writer::new();
        w.i64(pack_block_pos([2, 70, -4]))
            .var_int(2)
            .bool(true)
            .string("minecraft:always_pass")
            .var_int(3)
            .var_int(4)
            .var_int(5)
            .var_int(1)
            .bool(true)
            .var_int(2)
            .bool(true);
        crate::text::write_component(
            &mut w,
            &serde_json::json!({"translate": "test.instance", "color": "red"}),
        );
        let mut r = Reader::new(&w.buf);
        let u = read_test_instance_block_action(&mut r).unwrap();
        assert_eq!(u.pos, [2, 70, -4]);
        assert_eq!(u.action, 2);
        assert_eq!(u.data.test.as_deref(), Some("minecraft:always_pass"));
        assert_eq!(u.data.size, [3, 4, 5]);
        assert_eq!(u.data.rotation, 1);
        assert!(u.data.ignore_entities);
        assert_eq!(u.data.status, 2);
        assert!(
            u.data
                .error_message
                .unwrap()
                .get("translate")
                .and_then(|v| v.as_str())
                == Some("test.instance")
        );
    }

    #[test]
    fn test_instance_status_packet_encodes_component_and_size() {
        let status = serde_json::json!({"translate": "test_instance.description.no_test"});
        let bytes = test_instance_block_status(42, &status, Some([1, 2, 3]));
        let mut r = Reader::new(&bytes);
        assert_eq!(r.var_int().unwrap(), 42);
        assert_eq!(crate::text::read_component(&mut r).unwrap(), status);
        assert!(r.bool().unwrap());
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.var_int().unwrap(), 3);
        let bytes = test_instance_block_status(42, &status, None);
        let mut r = Reader::new(&bytes);
        assert_eq!(r.var_int().unwrap(), 42);
        let _ = crate::text::read_component(&mut r).unwrap();
        assert!(!r.bool().unwrap());
    }

    #[test]
    fn set_test_block_reads_mode_and_message() {
        let mut w = Writer::new();
        w.i64(pack_block_pos([0, 70, 0])).var_int(3).string("ok");
        let mut r = Reader::new(&w.buf);
        let u = read_set_test_block(&mut r).unwrap();
        assert_eq!(u.pos, [0, 70, 0]);
        assert_eq!(u.mode, 3);
        assert_eq!(u.message, "ok");
    }
}
