//! Тесты `play`.

use super::crafting::add_banner_pattern;
use super::redstone_signals::{command_block_signal, creaking_heart_signal, shelf_analog_signal};
use super::storage::acknowledge_player_save;
use super::{
    CHEST_SINGLE, CUSTOM_FIRST, CUSTOM_PER_ENV, ChestState, ClientLoading, DimSpec, Dimension,
    DragonFight, DynamicEnvironment, DynamicFactoryFn, DynamicGen, DynamicSpec,
    DynamicWorldOptions, DynamicWorldType, FastMap, GameModeChange, LOAD_GATED_PACKETS, Stage,
    apply_inventory_open_reply, block_entity_data_nbt, brush_progress, bump_container_revisions,
    chiseled_shelf_slot, chunks_around, container_entity, container_revision_of, container_size,
    create_dynamic_world, derived_seed, dominant_axis, dragon_fight_nbt, dynamic_world_args,
    end_crystal_positions, entity_uuid, game_mode_change, gateway_place, generated_block_entity,
    in_view, lectern_page_request, parse_dragon_fight, poi_kind_changed, shelf_slot,
    update_container_viewers, within_pick_range,
};
use crate::survival::PlayerState;
use chunkwake_protocol::inventory::Stack;
use chunkwake_world::nbt::{Compound, Tag};
use uuid::Uuid;

/// Слоты динамических миров — общий статический реестр процесса: тесты,
/// которые их занимают, не должны идти параллельно.
static CUSTOM_SLOTS_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn item_damage_accumulates_and_breaks_at_max() {
    assert_eq!(super::worn_damage(0, 7, 25), (7, false));
    assert_eq!(super::worn_damage(20, 7, 25), (25, true));
    assert_eq!(super::worn_damage(5, 7, 0), (5, false));
}

#[test]
fn global_sound_sits_on_the_player_or_thirty_two_blocks_toward_it() {
    let event = [0, 64, 0];
    let feet = [0.0, 64.0, 0.0];
    assert_eq!(super::global_sound_block(event, feet, true), [0, 64, 0]);
    assert_eq!(
        super::global_sound_block([100, 64, 0], feet, true),
        [31, 64, 0]
    );
    assert_eq!(
        super::global_sound_block(event, [10.9, -1.2, 3.0], false),
        [10, -2, 3]
    );
    assert!(super::hears_local_level_event([0, 0, 0], [63.9, 0.0, 0.0]));
    assert!(!super::hears_local_level_event([0, 0, 0], [64.0, 0.0, 0.0]));
}

#[test]
fn tracked_entity_uuid_is_stable_and_distinct_per_id() {
    // Один и тот же ID — один UUID в спавне, селекторах и плагинах.
    assert_eq!(entity_uuid(42), entity_uuid(42));
    assert_ne!(entity_uuid(42), entity_uuid(43));
    assert_eq!(
        entity_uuid(1).to_string(),
        "00000000-0000-0000-0000-000100000000"
    );
}

#[test]
fn poi_claim_survives_only_unchanged_poi_kind() {
    // Смена `occupied` у кровати: тип тот же — claim сохраняется.
    assert!(!poi_kind_changed(
        Some("minecraft:home"),
        Some("minecraft:home")
    ));
    // Блок сломали — POI исчез.
    assert!(poi_kind_changed(Some("minecraft:home"), None));
    // POI сменил тип.
    assert!(poi_kind_changed(
        Some("minecraft:home"),
        Some("minecraft:farmer")
    ));
    // Поставили POI на пустое место (сброс возможного stale claim).
    assert!(poi_kind_changed(None, Some("minecraft:home")));
    assert!(!poi_kind_changed(None, None));
}

#[test]
fn brush_progress_reaches_dusted_three_and_completes_tenth_hit() {
    assert_eq!(brush_progress(0), (1, 0, false));
    assert_eq!(brush_progress(2), (3, 1, false));
    assert_eq!(brush_progress(5), (6, 2, false));
    assert_eq!(brush_progress(8), (9, 3, false));
    assert_eq!(brush_progress(9), (10, 3, true));
}

/// `EnderDragonFight.CODEC`: стадия, кристаллы, портал и шлюзы переживают запись.
#[test]
fn dragon_fight_state_roundtrips() {
    let mut f = DragonFight {
        scan: false,
        killed: true,
        has_previously_killed: true,
        stage: Some(Stage::Pillars),
        stage_time: 77,
        dragon: Some(u128::MAX - 5),
        portal: Some([0, 61, 0]),
        gateways: vec![4, 0, 19],
        respawn_crystals: vec![1, 1 << 100],
        ..DragonFight::default()
    };
    let check = |f: &DragonFight| {
        let back = parse_dragon_fight(&dragon_fight_nbt(f));
        assert_eq!((back.scan, back.killed), (f.scan, f.killed));
        assert_eq!(back.has_previously_killed, f.has_previously_killed);
        assert_eq!((back.stage, back.stage_time), (f.stage, f.stage_time));
        assert_eq!((back.dragon, back.portal), (f.dragon, f.portal));
        assert_eq!(back.gateways, f.gateways);
        assert_eq!(back.respawn_crystals, f.respawn_crystals);
    };
    check(&f);
    f.stage = None;
    f.dragon = None;
    f.killed = false;
    check(&f);
    // Пустой compound — мир ещё не осмотрен.
    assert!(parse_dragon_fight(&Compound::new()).scan);
}

/// `EnderDragonFight`: двадцать шлюзов по кольцу радиуса 96, порядок от сида.
#[test]
fn end_gateways_ring_the_island() {
    let mut order = chunkwake_worldgen::feature::end::gateway_order(1);
    assert_ne!(order, (0..20).collect::<Vec<_>>());
    order.sort_unstable();
    assert_eq!(order, (0..20).collect::<Vec<_>>());
    assert_eq!(gateway_place(0), [96, 75, 0]);
    // `sin(-PI)` чуть меньше нуля, `Mth.floor` даёт -1.
    assert_eq!(gateway_place(10), [-96, 75, -1]);
}

#[test]
fn end_crystals_sit_above_spikes() {
    let positions = end_crystal_positions(0);
    let spikes = chunkwake_worldgen::feature::end::spikes_for_seed(0);
    assert_eq!(positions.len(), 10);
    assert_eq!(spikes.len(), 10);
    for (pos, spike) in positions.iter().zip(spikes) {
        assert_eq!(pos[0], f64::from(spike.center_x) + 0.5);
        assert_eq!(pos[1], f64::from(spike.height + 1));
        assert_eq!(pos[2], f64::from(spike.center_z) + 0.5);
    }
    // Шипы стоят кольцом радиуса 42, высота 76..103.
    assert!(
        positions
            .iter()
            .all(|p| (p[0] - 0.5).hypot(p[2] - 0.5) <= 43.0)
    );
    assert!(positions.iter().all(|p| (77.0..=104.0).contains(&p[1])));
}

/// `hasClientLoaded`: таймер после входа/респауна, экран смерти и
/// снятие ожидания по `player_loaded`.
#[test]
fn client_loading_expires_and_waits_for_respawn() {
    let mut loading = ClientLoading::default();
    let uuid = Uuid::from_u128(1);
    assert!(loading.loaded(uuid, 0), "нет записи — клиент загружен");

    loading.set(uuid, 100, Some(60));
    assert!(!loading.loaded(uuid, 159));
    assert!(loading.loaded(uuid, 160));
    assert!(loading.loaded(uuid, 161), "истёкшая запись удалена");

    // Экран смерти: ждём респаун, таймер не истекает.
    loading.set(uuid, 200, Some(i64::MAX));
    assert!(!loading.loaded(uuid, i64::MAX - 1));

    // `player_loaded` снимает ожидание.
    loading.set(uuid, 200, None);
    assert!(loading.loaded(uuid, 200));

    // Выход игрока очищает состояние.
    loading.set(uuid, 300, Some(60));
    loading.remove(uuid);
    assert!(loading.loaded(uuid, 300));
}

/// Список пакетов из `ServerGamePacketListenerImpl`: изменение должно
/// быть осознанным, а не случайной правкой.
#[test]
fn load_gate_matches_vanilla_handlers() {
    assert_eq!(
        LOAD_GATED_PACKETS,
        [
            "player_action",
            "use_item_on",
            "use_item",
            "attack",
            "interact",
            "punch",
            "player_command",
            "move_vehicle",
            "move_player_pos",
            "move_player_pos_rot",
            "move_player_rot",
            "move_player_status_only",
        ]
    );
    for allowed in [
        "player_loaded",
        "accept_teleportation",
        "keep_alive",
        "client_command",
    ] {
        assert!(!LOAD_GATED_PACKETS.contains(&allowed));
    }
}

#[test]
fn change_game_mode_requires_gamemaster_and_ignores_repeats() {
    assert_eq!(game_mode_change(1, 1, 0), GameModeChange::Denied(1));
    assert_eq!(game_mode_change(1, 2, 0), GameModeChange::Change(1));
    assert_eq!(game_mode_change(1, 2, 1), GameModeChange::Unchanged);
    // `GameType.BY_ID` использует `OutOfBoundsStrategy.ZERO`.
    assert_eq!(game_mode_change(127, 2, 1), GameModeChange::Change(0));
    assert_eq!(game_mode_change(-1, 2, 0), GameModeChange::Unchanged);
}

/// Ваниль проверяет ближайшую точку коробки и строгое расстояние до неё.
#[test]
fn entity_pick_reach_uses_box_and_strict_boundary() {
    let bounds = [[5.0, 0.0, -0.5], [6.0, 2.0, 0.5]];
    assert!(within_pick_range([0.0, 1.0, 0.0], bounds, 6.0));
    assert!(!within_pick_range([-1.0, 1.0, 0.0], bounds, 6.0));
    assert!(!within_pick_range([0.0, 1.0, 0.0], bounds, 5.0));
}

/// Плоский мир: незагруженный столбец — шаблон, и свет у него тоже шаблонный.
/// Раньше свет здесь был 0, и монстры появлялись днём на поверхности.
#[test]
fn flat_world_light_falls_back_to_template() {
    let template = chunkwake_world::ChunkColumn::flat(&[(1, 4)], 24, 0, 15, 6, true);
    let mut no_sky = template.clone();
    no_sky.has_skylight = false;
    no_sky.block_light[0] = chunkwake_world::light::LightLayer::Uniform(11);
    let mut columns = FastMap::default();
    columns.insert((1, -1), (no_sky, 0));
    let view = |flat| {
        super::ViewSeed {
            columns: &columns,
            template: &template,
            min_y: -64,
            flat,
            void_platform: None,
        }
        .view()
    };
    assert_eq!(view(true).sky_light_at([5, -60, 5]), Some(15));
    assert_eq!(view(true).block_light_at([5, -60, 5]), Some(0));
    // У шумового мира незагруженный столбец — темнота, как раньше.
    assert_eq!(view(false).sky_light_at([5, -60, 5]), Some(0));
    for flat in [false, true] {
        let view = view(flat);
        for pos in [[5, -60, 5], [16, -60, -1], [16, -65, -1], [16, 320, -1]] {
            let expected = view
                .sky_light_at(pos)
                .unwrap_or(0)
                .max(view.block_light_at(pos).unwrap_or(0));
            assert_eq!(view.max_light_at(pos), expected, "{pos:?}, flat={flat}");
        }
    }
}

/// Моб перечитывает мир под собой по номеру правок: он обязан смениться от
/// правки своего и соседнего столбца и молчать о далёких.
#[test]
fn revision_follows_only_the_columns_under_the_body() {
    let template = chunkwake_world::ChunkColumn::flat(&[(1, 4)], 4, 0, 2, 0, true);
    let revision = |edits: &[((i32, i32), u64)], x: f64, width: f64| {
        let mut columns = super::Columns::default();
        for cx in -2..=2 {
            columns.insert((cx, 0), (template.clone(), 0));
        }
        for &(at, rev) in edits {
            columns.insert(at, (template.clone(), rev));
        }
        let view = super::ViewSeed {
            columns: &columns,
            template: &template,
            min_y: 0,
            flat: false,
            void_platform: None,
        }
        .view();
        view.revision([x, 5.0, 8.0], width)
    };
    let calm = revision(&[], 8.0, 0.6);
    assert_ne!(
        revision(&[((0, 0), 1)], 8.0, 0.6),
        calm,
        "правка под ногами"
    );
    assert_eq!(revision(&[((1, 0), 1)], 8.0, 0.6), calm, "чанк в стороне");
    // У границы виден и сосед: осмотр заглядывает на блок дальше тела.
    let edge = revision(&[], 15.2, 0.6);
    assert_ne!(revision(&[((1, 0), 1)], 15.2, 0.6), edge, "соседний чанк");
    assert_ne!(
        revision(&[((0, 0), 1)], 15.2, 0.6),
        revision(&[((1, 0), 1)], 15.2, 0.6),
        "правки разных столбцов не путаются"
    );
    // Широкое тело достаёт до соседа и из глубины чанка.
    assert_ne!(
        revision(&[((1, 0), 1)], 8.0, 14.5),
        revision(&[], 8.0, 14.5),
        "широкое тело"
    );
}

/// Пока волна считает свет, чанк остаётся в мире: тик читает и правит
/// блоки, правка и её ревизия не пропадают, а свет правки ждёт волну.
#[test]
fn light_wave_keeps_columns_in_the_world() {
    // 0 — воздух, 1 — камень, 2 — факел.
    let table =
        chunkwake_world::light::LightTable::new([(0, 0, true), (0, 15, false), (14, 0, true)]);
    let mut column = chunkwake_world::ChunkColumn::flat(&[(1, 4)], 4, 0, 2, 0, true);
    column.set_block(0, 8, 8, 2);
    let state = super::DimState::from_spec(
        super::DimSpec {
            dimension_type: 0,
            template: column.clone(),
            terrain: None,
            trim_idle: None,
            locate_biome: None,
            locate_structure: None,
            structures_at: None,
            structures_full_at: None,
            structure_start_at: None,
            structure_list: None,
            void_platform: None,
            min_y: 0,
            seed: 0,
        },
        true,
    );
    {
        let mut world = state.edited.write().unwrap();
        world.insert((0, 0), (column.clone(), 0));
        // Сосед с правкой игрока, которую ещё не сохранили.
        world.insert((-1, 0), (column.clone(), 57));
    }
    let (mut columns, revs) = state.lend_light(&[(0, 0)]);
    {
        let mut world = state.edited.write().unwrap();
        let (neighbour, rev) = world.get_mut(&(-1, 0)).expect("чанк на месте");
        neighbour.set_block(3, 10, 3, 1);
        *rev += 1;
        // Правка рядом с волной ждёт, далёкая — нет.
        let mut points = vec![[-13, 10, 3], [100, 10, 100]];
        state.defer_busy_light(&mut points);
        assert_eq!(points, [[100, 10, 100]]);
        assert_eq!(*state.pending_light.lock().unwrap(), [[-13, 10, 3]]);
    }
    let origins = std::iter::once((0, 0)).collect();
    let touched = chunkwake_world::light::spread_wave(&mut columns, &origins, &table);
    let resent = state.commit_light(&mut columns, &revs, &touched);
    assert_eq!(resent, [(-1, 0)]);
    let world = state.edited.read().unwrap();
    let (neighbour, rev) = &world[&(-1, 0)];
    assert_eq!(neighbour.block(3, 10, 3), 1);
    assert_eq!(*rev, 59);
    // Факел на границе светит и к соседу, и в свой чанк.
    assert_eq!(neighbour.block_light[0].get(8 * 256 + 8 * 16 + 15), 13);
    let (own, rev) = &world[&(0, 0)];
    assert_eq!(own.block_light[0].get(8 * 256 + 8 * 16), 14);
    assert_eq!(*rev, 0);
    assert!(!state.light_busy([0, 0]));
    assert!(state.dirty.lock().unwrap().contains(&(-1, 0)));
}

#[test]
fn precipitation_surface_matches_block_scan() {
    let template = chunkwake_world::ChunkColumn::flat(&[(1, 4)], 24, 0, 15, 6, true);
    let mut loaded = template.clone();
    loaded.sections[1] = chunkwake_world::Section::filled(7, 0);
    loaded.set_block(15, 35, 15, 9);
    let mut columns = FastMap::default();
    columns.insert((-1, -1), (loaded, 0));
    for (flat, void_platform) in [(false, None), (true, None), (true, Some((4, 5)))] {
        let view = super::ViewSeed {
            columns: &columns,
            template: &template,
            min_y: -64,
            flat,
            void_platform,
        }
        .view();
        for (x, z) in [(-1, -1), (-2, -1), (8, 8), (9, 8)] {
            for state in [0, 1, 4, 5, 7, 9, 99] {
                let upper = view.min_y + template.height() as i32;
                let expected = (view.min_y..upper)
                    .rev()
                    .find(|&y| view.block([x, y, z]) == Some(state))
                    .map_or(view.min_y, |y| y + 1);
                assert_eq!(view.top_matching(x, z, |s| s == state), expected);
            }
        }
    }
}

#[test]
fn new_portal_frame_and_fallback_stay_inside_border() {
    let border = super::commands::state::WorldBorder {
        from: 10.0,
        to: 10.0,
        ..Default::default()
    };
    assert!(super::portal_footprint_in_border(
        &border,
        0,
        [0, 70, 0],
        true,
        false
    ));
    assert!(!super::portal_footprint_in_border(
        &border,
        0,
        [3, 70, 0],
        true,
        false
    ));
    assert!(!super::portal_footprint_in_border(
        &border,
        0,
        [0, 70, 3],
        false,
        false
    ));

    let fallback = super::fallback_portal_origin(&border, 0, [4, 70, 0], true, 70).unwrap();
    assert!(super::portal_footprint_in_border(
        &border, 0, fallback, true, true
    ));
    assert!(fallback[0] < 3);

    let narrow = super::commands::state::WorldBorder {
        from: 3.0,
        to: 3.0,
        ..Default::default()
    };
    assert!(super::fallback_portal_origin(&narrow, 0, [0, 70, 0], true, 70).is_none());
}

#[test]
fn inventory_open_reply_applies_reordered_slots() {
    use chunkwake_protocol::inventory::Stack;
    let id = |name: &str| match name {
        "minecraft:stone" => Some(1),
        "minecraft:dirt" => Some(2),
        _ => None,
    };
    let mut slots = vec![Some(Stack::new(1, 1)), Some(Stack::new(2, 1)), None];
    let changed = apply_inventory_open_reply(
        &mut slots,
        "k\n0 minecraft:dirt 4\n2 minecraft:stone 1\n9 minecraft:stone 1\nbad\n",
        id,
    );
    assert!(changed);
    assert_eq!(slots[0], Some(Stack::new(2, 4)));
    assert_eq!(slots[1], Some(Stack::new(2, 1)));
    assert_eq!(slots[2], Some(Stack::new(1, 1)));
}

#[test]
fn inventory_open_reply_empty_and_removed_slots() {
    use chunkwake_protocol::inventory::Stack;
    let mut slots = vec![Some(Stack::new(1, 1)), Some(Stack::new(2, 1))];
    let changed = apply_inventory_open_reply(&mut slots, "k\n0 -\n1 minecraft:dirt 2", |n| {
        (n == "minecraft:dirt").then_some(2)
    });
    assert!(changed);
    assert_eq!(slots[0], None);
    assert_eq!(slots[1], Some(Stack::new(2, 2)));

    let mut untouched = vec![Some(Stack::new(1, 1))];
    assert!(!apply_inventory_open_reply(&mut untouched, "k", |_| None));
    assert_eq!(untouched[0], Some(Stack::new(1, 1)));
}

#[test]
fn lectern_buttons_select_previous_next_and_absolute_page() {
    assert_eq!(lectern_page_request(1, 3), Some(2));
    assert_eq!(lectern_page_request(2, 3), Some(4));
    assert_eq!(lectern_page_request(100, 3), Some(0));
    assert_eq!(lectern_page_request(105, 3), Some(5));
    assert_eq!(lectern_page_request(3, 3), None);
    assert_eq!(lectern_page_request(-1, 3), None);
}

#[test]
fn loom_appends_at_most_six_layers_and_keeps_components() {
    use chunkwake_protocol::components::{self, Extra};
    use chunkwake_protocol::inventory::Stack;
    let banner = Stack {
        count: 3,
        extra: components::intern(Extra {
            custom_name: Some(r#"{"text":"Flag"}"#.into()),
            banner_patterns: vec![(1, 0); 5],
            ..Default::default()
        }),
        ..Stack::new(7, 3)
    };
    let out = add_banner_pattern(banner, 4, 14).unwrap();
    assert_eq!(out.count, 1);
    let extra = components::get(out.extra);
    assert_eq!(extra.banner_patterns.len(), 6);
    assert_eq!(extra.banner_patterns[5], (4, 14));
    assert_eq!(extra.custom_name.as_deref(), Some(r#"{"text":"Flag"}"#));
    assert!(add_banner_pattern(out, 4, 14).is_none());
}

#[test]
fn hand_toggled_blocks_select_open_and_close_vibrations() {
    use crate::placement::Placement;
    let mut states = vec![Some(("minecraft:stone".to_owned(), vec![]))];
    let mut pairs = Vec::new();
    for name in ["oak_door", "oak_trapdoor", "oak_fence_gate"] {
        let closed = states.len() as u32;
        for open in [false, true] {
            states.push(Some((
                format!("minecraft:{name}"),
                vec![("open".to_owned(), open.to_string())],
            )));
        }
        pairs.push((closed, closed + 1));
    }
    let iron = states.len() as u32;
    states.push(Some((
        "minecraft:iron_door".to_owned(),
        vec![("open".to_owned(), "false".to_owned())],
    )));
    let pl = Placement::new(states.clone(), vec![0; states.len()], Default::default());
    for (closed, opened) in pairs {
        let action = super::toggle_action(&pl, closed).unwrap();
        assert_eq!(action.next, opened);
        assert!(action.opening);
        assert_eq!(action.vibration, "minecraft:block_open");
        assert_eq!(crate::redstone::vibration_frequency(action.vibration), 10);

        let action = super::toggle_action(&pl, opened).unwrap();
        assert_eq!(action.next, closed);
        assert!(!action.opening);
        assert_eq!(action.vibration, "minecraft:block_close");
        assert_eq!(crate::redstone::vibration_frequency(action.vibration), 9);
    }
    assert!(super::toggle_action(&pl, 0).is_none());
    assert!(super::toggle_action(&pl, iron).is_none());
}

#[test]
fn stonecutter_recipe_selection_and_packet_order() {
    use chunkwake_protocol::Reader;
    use chunkwake_protocol::inventory::Stack;

    let recipes = [(vec![1, 2], Stack::new(7, 2)), (vec![1], Stack::new(8, 1))];
    let packet = super::crafting::encode_stonecutter_recipes(123, &recipes);
    let mut reader = Reader::new(&packet);
    assert_eq!(
        (
            reader.var_int().unwrap(),
            reader.var_int().unwrap(),
            reader.var_int().unwrap()
        ),
        (123, 0, 2)
    );
    assert_eq!(
        (
            reader.var_int().unwrap(),
            reader.var_int().unwrap(),
            reader.var_int().unwrap()
        ),
        (3, 1, 2)
    );
    assert_eq!(
        (
            reader.var_int().unwrap(),
            reader.var_int().unwrap(),
            reader.var_int().unwrap()
        ),
        (5, 7, 2)
    );
    assert_eq!(
        (reader.var_int().unwrap(), reader.var_int().unwrap()),
        (0, 0)
    );
    assert_eq!(
        (reader.var_int().unwrap(), reader.var_int().unwrap()),
        (2, 1)
    );
    assert_eq!(
        (
            reader.var_int().unwrap(),
            reader.var_int().unwrap(),
            reader.var_int().unwrap()
        ),
        (5, 8, 1)
    );
    assert_eq!(
        (reader.var_int().unwrap(), reader.var_int().unwrap()),
        (0, 0)
    );
    assert!(reader.remaining().is_empty());
}

#[test]
fn sleep_percentage_counts_non_spectators_and_rounds_up() {
    assert_eq!(super::sleep_required(1, 100), 1);
    assert_eq!(super::sleep_required(2, 100), 2);
    assert_eq!(super::sleep_required(3, 50), 2);
    assert_eq!(super::sleep_required(4, 25), 1);
    assert_eq!(super::sleep_required(4, 0), 1);
    assert_eq!(super::sleep_voters([0, 1, 2, 3, 3]), 3);
}

#[test]
fn either_bed_half_resolves_to_head_only_when_pair_matches() {
    use std::collections::{HashMap, HashSet};
    let mut states = Vec::new();
    for facing in ["north", "south", "west", "east"] {
        for part in ["foot", "head"] {
            states.push(Some((
                "minecraft:red_bed".to_owned(),
                vec![
                    ("facing".to_owned(), facing.to_owned()),
                    ("part".to_owned(), part.to_owned()),
                    ("occupied".to_owned(), "false".to_owned()),
                ],
            )));
        }
    }
    let placement = crate::placement::Placement::new(states, vec![0; 8], HashSet::new());
    for (i, offset) in [[0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]]
        .into_iter()
        .enumerate()
    {
        let foot = [10, 64, 10];
        let head = [foot[0] + offset[0], foot[1], foot[2] + offset[2]];
        let mut blocks = HashMap::from([(foot, (i * 2) as u32), (head, (i * 2 + 1) as u32)]);
        let at = |p| blocks.get(&p).copied();
        assert_eq!(super::bed_pair_at(foot, at, &placement), Some((head, foot)));
        assert_eq!(super::bed_pair_at(head, at, &placement), Some((head, foot)));
        blocks.remove(&head);
        assert_eq!(
            super::bed_pair_at(foot, |p| blocks.get(&p).copied(), &placement),
            None
        );
        blocks.insert(head, ((i + 1) % 4 * 2 + 1) as u32);
        assert_eq!(
            super::bed_pair_at(foot, |p| blocks.get(&p).copied(), &placement),
            None
        );
    }
}

#[test]
fn bed_spawn_requires_floor_headroom_and_unoccupied_space() {
    let head = [0, 64, 0];
    let floor = [-1, 63, -1];
    let point = [-0.5, 64.0, -0.5];
    assert_eq!(
        super::find_bed_spawn(head, |_| true, |_| false, |_| false),
        None
    );
    assert_eq!(
        super::find_bed_spawn(head, |_| true, |p| p == floor, |_| false),
        Some(point)
    );
    assert_eq!(
        super::find_bed_spawn(head, |p| p != [-1, 65, -1], |p| p == floor, |_| false),
        None
    );
    assert_eq!(
        super::find_bed_spawn(head, |_| true, |p| p == floor, |p| p == point),
        None
    );
}

#[test]
fn chest_viewers_close_both_halves_and_disconnect() {
    let mut map = FastMap::default();
    let halves = [[2, 64, 3], [3, 64, 3]];
    let alice = Uuid::from_u128(1);
    let bob = Uuid::from_u128(2);
    assert_eq!(
        update_container_viewers(&mut map, alice, &halves, true),
        vec![(halves[0], 1), (halves[1], 1)]
    );
    assert_eq!(
        update_container_viewers(&mut map, bob, &halves, true),
        vec![(halves[0], 2), (halves[1], 2)]
    );
    assert_eq!(
        update_container_viewers(&mut map, alice, &halves, false),
        vec![(halves[0], 1), (halves[1], 1)]
    );
    // `release_viewer` удаляет игрока тем же путём при разрыве соединения.
    assert_eq!(
        update_container_viewers(&mut map, bob, &halves, false),
        vec![(halves[0], 0), (halves[1], 0)]
    );
    assert!(map.is_empty());
}

#[test]
fn container_revision_tracks_all_halves() {
    let mut revisions = FastMap::default();
    let halves = [[2, 64, 3], [3, 64, 3]];
    assert_eq!(container_revision_of(&revisions, &halves), 0);
    bump_container_revisions(&mut revisions, &halves[..1]);
    assert_eq!(container_revision_of(&revisions, &halves), 1);
    bump_container_revisions(&mut revisions, &halves[1..]);
    assert_eq!(container_revision_of(&revisions, &halves), 1);
    bump_container_revisions(&mut revisions, &halves);
    assert_eq!(container_revision_of(&revisions, &halves), 2);
}

#[test]
fn generated_block_entities_cover_vanilla_block_entity_types() {
    let cases = [
        ("minecraft:chest", "minecraft:chest"),
        ("minecraft:copper_chest", "minecraft:chest"),
        ("minecraft:waxed_oxidized_copper_chest", "minecraft:chest"),
        ("minecraft:trapped_chest", "minecraft:trapped_chest"),
        ("minecraft:ender_chest", "minecraft:ender_chest"),
        ("minecraft:barrel", "minecraft:barrel"),
        ("minecraft:furnace", "minecraft:furnace"),
        ("minecraft:blast_furnace", "minecraft:blast_furnace"),
        ("minecraft:smoker", "minecraft:smoker"),
        ("minecraft:hopper", "minecraft:hopper"),
        ("minecraft:dispenser", "minecraft:dispenser"),
        ("minecraft:dropper", "minecraft:dropper"),
        ("minecraft:shulker_box", "minecraft:shulker_box"),
        ("minecraft:red_shulker_box", "minecraft:shulker_box"),
        ("minecraft:brewing_stand", "minecraft:brewing_stand"),
        ("minecraft:lectern", "minecraft:lectern"),
        ("minecraft:crafter", "minecraft:crafter"),
        ("minecraft:decorated_pot", "minecraft:decorated_pot"),
        (
            "minecraft:chiseled_bookshelf",
            "minecraft:chiseled_bookshelf",
        ),
        ("minecraft:acacia_shelf", "minecraft:shelf"),
        ("minecraft:beacon", "minecraft:beacon"),
        ("minecraft:beehive", "minecraft:beehive"),
        ("minecraft:bee_nest", "minecraft:bee_nest"),
        ("minecraft:bell", "minecraft:bell"),
        ("minecraft:comparator", "minecraft:comparator"),
        ("minecraft:conduit", "minecraft:conduit"),
        ("minecraft:daylight_detector", "minecraft:daylight_detector"),
        ("minecraft:enchanting_table", "minecraft:enchanting_table"),
        ("minecraft:end_gateway", "minecraft:end_gateway"),
        ("minecraft:end_portal", "minecraft:end_portal"),
        ("minecraft:jukebox", "minecraft:jukebox"),
        ("minecraft:spawner", "minecraft:mob_spawner"),
        ("minecraft:sculk_catalyst", "minecraft:sculk_catalyst"),
        ("minecraft:sculk_sensor", "minecraft:sculk_sensor"),
        (
            "minecraft:calibrated_sculk_sensor",
            "minecraft:calibrated_sculk_sensor",
        ),
        ("minecraft:sculk_shrieker", "minecraft:sculk_shrieker"),
        ("minecraft:creaking_heart", "minecraft:creaking_heart"),
        ("minecraft:potent_sulfur", "minecraft:potent_sulfur"),
        ("minecraft:trial_spawner", "minecraft:trial_spawner"),
        ("minecraft:vault", "minecraft:vault"),
        ("minecraft:command_block", "minecraft:command_block"),
        ("minecraft:chain_command_block", "minecraft:command_block"),
        (
            "minecraft:repeating_command_block",
            "minecraft:command_block",
        ),
        ("minecraft:campfire", "minecraft:campfire"),
        ("minecraft:soul_campfire", "minecraft:campfire"),
        ("minecraft:moving_piston", "minecraft:piston"),
        ("minecraft:suspicious_sand", "minecraft:brushable_block"),
        ("minecraft:suspicious_gravel", "minecraft:brushable_block"),
        ("minecraft:white_banner", "minecraft:banner"),
        ("minecraft:red_wall_banner", "minecraft:banner"),
        ("minecraft:oak_sign", "minecraft:sign"),
        ("minecraft:oak_wall_sign", "minecraft:sign"),
        ("minecraft:oak_hanging_sign", "minecraft:hanging_sign"),
        ("minecraft:oak_wall_hanging_sign", "minecraft:hanging_sign"),
        ("minecraft:player_head", "minecraft:skull"),
        ("minecraft:dragon_wall_head", "minecraft:skull"),
        (
            "minecraft:copper_golem_statue",
            "minecraft:copper_golem_statue",
        ),
        (
            "minecraft:waxed_oxidized_copper_golem_statue",
            "minecraft:copper_golem_statue",
        ),
        ("minecraft:jigsaw", "minecraft:jigsaw"),
        ("minecraft:structure_block", "minecraft:structure_block"),
        ("minecraft:test_block", "minecraft:test_block"),
        (
            "minecraft:test_instance_block",
            "minecraft:test_instance_block",
        ),
    ];
    for (block, id) in cases {
        let be = generated_block_entity(block).unwrap_or_else(|| panic!("{block}: нет сущности"));
        assert_eq!(be.id, id, "{block}");
    }
    // Блоки без `BlockEntity`: сущность не выдумывается.
    for block in [
        "minecraft:stone",
        "minecraft:oak_planks",
        "minecraft:air",
        "minecraft:oak_stairs",
        "minecraft:bookshelf",
        "minecraft:shelf_mushroom",
    ] {
        assert!(generated_block_entity(block).is_none(), "{block}");
    }

    let sign = generated_block_entity("minecraft:oak_sign").unwrap();
    assert!(sign.nbt.contains_key("front_text"));
    assert!(sign.nbt.contains_key("back_text"));
    assert_eq!(sign.nbt.get("is_waxed"), Some(&Tag::Byte(0)));

    let campfire = generated_block_entity("minecraft:soul_campfire").unwrap();
    assert_eq!(campfire.nbt.get("Items"), Some(&Tag::List(Vec::new())));
    assert_eq!(
        campfire.nbt.get("CookingTimes"),
        Some(&Tag::IntArray(vec![0; 4]))
    );
    assert_eq!(
        campfire.nbt.get("CookingTotalTimes"),
        Some(&Tag::IntArray(vec![0; 4]))
    );
    assert_eq!(
        campfire.nbt.get("Paper.StopCooking"),
        Some(&Tag::ByteArray(vec![0; 4]))
    );

    let command = generated_block_entity("minecraft:repeating_command_block").unwrap();
    assert_eq!(
        command.nbt.get("Command"),
        Some(&Tag::String(String::new()))
    );
    assert_eq!(command.nbt.get("auto"), Some(&Tag::Byte(0)));
    let shelf = generated_block_entity("minecraft:chiseled_bookshelf").unwrap();
    assert_eq!(shelf.nbt.get("last_interacted_slot"), Some(&Tag::Int(-1)));
    assert_eq!(shelf.nbt.get("Items"), Some(&Tag::List(Vec::new())));

    for block in [
        "minecraft:chest",
        "minecraft:barrel",
        "minecraft:hopper",
        "minecraft:dispenser",
        "minecraft:crafter",
        "minecraft:acacia_shelf",
        "minecraft:brewing_stand",
    ] {
        let be = generated_block_entity(block).unwrap();
        assert_eq!(
            be.nbt.get("Items"),
            Some(&Tag::List(Vec::new())),
            "{block}: Items"
        );
    }
    let shelf = generated_block_entity("minecraft:acacia_shelf").unwrap();
    assert_eq!(shelf.nbt.get("align_items_to_bottom"), Some(&Tag::Byte(0)));
    // Пустой лектерн (`LecternBlockEntity.saveAdditional`) не пишет ни
    // `Book`, ни `Page`; `Items` у него тоже нет.
    let lectern = generated_block_entity("minecraft:lectern").unwrap();
    assert!(lectern.nbt.is_empty(), "{:?}", lectern.nbt);
    let hopper = generated_block_entity("minecraft:hopper").unwrap();
    assert_eq!(hopper.nbt.get("TransferCooldown"), Some(&Tag::Int(-1)));
    let furnace = generated_block_entity("minecraft:furnace").unwrap();
    assert_eq!(furnace.nbt.get("cooking_time_spent"), Some(&Tag::Int(0)));
    assert_eq!(furnace.nbt.get("speed_multiplier"), Some(&Tag::Float(1.0)));
    assert_eq!(
        furnace.nbt.get("RecipesUsed"),
        Some(&Tag::Compound(Compound::new()))
    );
    assert_eq!(
        furnace.nbt.get("Paper.CookSpeedMultiplier"),
        Some(&Tag::Double(1.0))
    );
    let brewing = generated_block_entity("minecraft:brewing_stand").unwrap();
    assert_eq!(brewing.nbt.get("BrewTime"), Some(&Tag::Int(0)));
    assert_eq!(brewing.nbt.get("total_brew_time"), Some(&Tag::Int(400)));
    assert_eq!(brewing.nbt.get("Fuel"), Some(&Tag::Int(0)));
    assert_eq!(brewing.nbt.get("total_fuel"), Some(&Tag::Int(20)));
    assert_eq!(brewing.nbt.get("speed_multiplier"), Some(&Tag::Float(1.0)));
    let beacon = generated_block_entity("minecraft:beacon").unwrap();
    assert_eq!(beacon.nbt.get("Levels"), Some(&Tag::Int(0)));
    assert_eq!(beacon.nbt.get("Paper.Range"), Some(&Tag::Double(-1.0)));
    let crafter = generated_block_entity("minecraft:crafter").unwrap();
    assert_eq!(
        crafter.nbt.get("crafting_ticks_remaining"),
        Some(&Tag::Int(0))
    );
    assert_eq!(
        crafter.nbt.get("disabled_slots"),
        Some(&Tag::IntArray(Vec::new()))
    );
    assert_eq!(crafter.nbt.get("triggered"), Some(&Tag::Int(0)));
    let comparator = generated_block_entity("minecraft:comparator").unwrap();
    assert_eq!(comparator.nbt.get("OutputSignal"), Some(&Tag::Int(0)));
    let hive = generated_block_entity("minecraft:beehive").unwrap();
    assert_eq!(hive.nbt.get("bees"), Some(&Tag::List(Vec::new())));
    assert_eq!(hive.nbt.get("Bukkit.MaxEntities"), Some(&Tag::Int(3)));
    let gateway = generated_block_entity("minecraft:end_gateway").unwrap();
    assert_eq!(gateway.nbt.get("Age"), Some(&Tag::Long(0)));
    let sulfur = generated_block_entity("minecraft:potent_sulfur").unwrap();
    assert_eq!(sulfur.nbt.get("countdown"), Some(&Tag::Int(-1)));
    let catalyst = generated_block_entity("minecraft:sculk_catalyst").unwrap();
    assert_eq!(catalyst.nbt.get("cursors"), Some(&Tag::List(Vec::new())));
    let sensor = generated_block_entity("minecraft:calibrated_sculk_sensor").unwrap();
    assert_eq!(
        sensor.nbt.get("last_vibration_frequency"),
        Some(&Tag::Int(0))
    );
    let shrieker = generated_block_entity("minecraft:sculk_shrieker").unwrap();
    assert_eq!(shrieker.nbt.get("warning_level"), Some(&Tag::Int(0)));
    let spawner = generated_block_entity("minecraft:spawner").unwrap();
    assert_eq!(spawner.nbt.get("Delay"), Some(&Tag::Short(20)));
    assert_eq!(spawner.nbt.get("MinSpawnDelay"), Some(&Tag::Short(200)));
    assert_eq!(spawner.nbt.get("MaxSpawnDelay"), Some(&Tag::Short(800)));
    assert_eq!(spawner.nbt.get("SpawnCount"), Some(&Tag::Short(4)));
    assert_eq!(spawner.nbt.get("SpawnRange"), Some(&Tag::Short(4)));
    assert_eq!(
        spawner.nbt.get("SpawnPotentials"),
        Some(&Tag::List(Vec::new()))
    );
    assert!(!spawner.nbt.contains_key("SpawnData"));
    assert!(!spawner.nbt.contains_key("Paper.Delay"));
    assert!(!spawner.nbt.contains_key("Paper.MinSpawnDelay"));
    assert!(!spawner.nbt.contains_key("Paper.MaxSpawnDelay"));
}

#[test]
fn copper_chests_share_container_family_and_block_entity() {
    let base = ChestState {
        trapped: false,
        copper: 1,
        facing: 0,
        kind: CHEST_SINGLE,
        waterlogged: false,
    };
    for variant in 1..=8 {
        let other = ChestState {
            copper: variant,
            ..base
        };
        assert!(base.same_family(other));
        let name = [
            "minecraft:copper_chest",
            "minecraft:exposed_copper_chest",
            "minecraft:weathered_copper_chest",
            "minecraft:oxidized_copper_chest",
            "minecraft:waxed_copper_chest",
            "minecraft:waxed_exposed_copper_chest",
            "minecraft:waxed_weathered_copper_chest",
            "minecraft:waxed_oxidized_copper_chest",
        ][variant as usize - 1];
        assert_eq!(container_entity(name), Some("minecraft:chest"));
    }
    assert!(!base.same_family(ChestState { copper: 0, ..base }));
}

#[test]
fn decorated_pot_is_a_single_slot_container() {
    assert_eq!(
        container_entity("minecraft:decorated_pot"),
        Some("minecraft:decorated_pot")
    );
    assert_eq!(container_size("minecraft:decorated_pot"), 1);
    assert_eq!(container_size("minecraft:chest"), 27);
}

#[test]
fn shattered_pot_drops_sides_in_vanilla_order() {
    let stacks = super::PlayPlan::sherd_stacks([Some(1), Some(2), None, Some(4)]);
    let items: Vec<i32> = stacks.iter().map(|s| s.item).collect();
    assert_eq!(items, vec![2, 1, 4]);
    assert!(stacks.iter().all(|s| s.count == 1));
    assert!(super::PlayPlan::sherd_stacks([None, None, None, None]).is_empty());
}

#[test]
fn chiseled_shelf_is_six_slots() {
    assert_eq!(
        container_entity("minecraft:chiseled_bookshelf"),
        Some("minecraft:chiseled_bookshelf")
    );
    assert_eq!(container_size("minecraft:chiseled_bookshelf"), 6);
}

#[test]
fn chiseled_shelf_hit_slot_matches_vanilla_grid() {
    // Север: u = 1 - x, ряд 0 — верх (v = 1).
    assert_eq!(
        chiseled_shelf_slot("north", "north", [0.9, 0.9, 0.5]),
        Some(0)
    );
    assert_eq!(
        chiseled_shelf_slot("north", "north", [0.1, 0.9, 0.5]),
        Some(2)
    );
    assert_eq!(
        chiseled_shelf_slot("north", "north", [0.9, 0.1, 0.5]),
        Some(3)
    );
    assert_eq!(
        chiseled_shelf_slot("south", "south", [0.1, 0.9, 0.5]),
        Some(0)
    );
    assert_eq!(
        chiseled_shelf_slot("west", "west", [0.5, 0.9, 0.1]),
        Some(0)
    );
    assert_eq!(
        chiseled_shelf_slot("east", "east", [0.5, 0.9, 0.1]),
        Some(2)
    );
    // `getHitSlot`: грань не совпала с `facing` — слота нет.
    assert_eq!(chiseled_shelf_slot("north", "south", [0.5, 0.5, 0.5]), None);
}

#[test]
fn shelf_is_three_slots_with_one_row() {
    assert_eq!(
        container_entity("minecraft:oak_shelf"),
        Some("minecraft:shelf")
    );
    assert_eq!(container_size("minecraft:oak_shelf"), 3);
    assert_eq!(shelf_slot("north", "north", [0.9, 0.9, 0.5]), Some(0));
    assert_eq!(shelf_slot("north", "north", [0.5, 0.1, 0.5]), Some(1));
    assert_eq!(shelf_slot("north", "north", [0.1, 0.5, 0.5]), Some(2));
    assert_eq!(shelf_slot("north", "south", [0.5, 0.5, 0.5]), None);
}

#[test]
fn command_block_and_shelf_analog_outputs() {
    assert_eq!(command_block_signal(0), 0);
    assert_eq!(command_block_signal(9), 9);
    assert_eq!(command_block_signal(40), 15);
    assert_eq!(command_block_signal(-3), 0);
    assert_eq!(shelf_analog_signal(&[None, None, None]), 0);
    let book = Some(Stack::new(1, 1));
    assert_eq!(shelf_analog_signal(&[book, None, None]), 1);
    assert_eq!(shelf_analog_signal(&[None, book, None]), 2);
    assert_eq!(shelf_analog_signal(&[book, book, book]), 7);
    // `CreakingHeartBlockEntity`: 0 без крикуна/uprooted, иначе по расстоянию.
    assert_eq!(creaking_heart_signal(None), 0);
    assert_eq!(creaking_heart_signal(Some(0.0)), 15);
    assert_eq!(creaking_heart_signal(Some(16.0)), 8);
    assert_eq!(creaking_heart_signal(Some(32.0)), 0);
    assert_eq!(creaking_heart_signal(Some(64.0)), 0);
}

/// `TypedEntityData` отделяет тип от данных (`stripId`).
#[test]
fn block_entity_data_splits_type_and_payload() {
    chunkwake_protocol::components::set_block_entity_types(vec![
        "minecraft:jukebox".into(),
        "minecraft:chest".into(),
        "minecraft:sign".into(),
    ]);
    let data = Compound::from([(
        "RecordItem".into(),
        Tag::Compound(Compound::from([
            ("id".into(), Tag::String("minecraft:music_disc_cat".into())),
            ("count".into(), Tag::Int(1)),
        ])),
    )]);
    let payload = chunkwake_protocol::components::BlockEntityData {
        kind: 0,
        tag: crate::stack_nbt::compound_to_net(&data),
    };
    let (id, back) = block_entity_data_nbt(&payload).unwrap();
    assert_eq!(id, "minecraft:jukebox");
    assert!(!back.contains_key("id"));
    assert_eq!(back.get("RecordItem"), data.get("RecordItem"));
}

/// `DaylightDetectorBlock.updateSignalStrength`: сигнал — небесный свет,
/// после полудня угол тянется к `2π` и `power` множится на косинус.
#[test]
fn daylight_detector_power_matches_vanilla() {
    let power = |sky: i32, inverted: bool, day: i64| -> i32 {
        let mut target = sky;
        if inverted {
            target = 15 - target;
        } else if target > 0 {
            let day = day.rem_euclid(24000) as f32;
            let mut angle = super::sun_angle(day) * (std::f32::consts::PI / 180.0);
            let offset = if angle < std::f32::consts::PI {
                0.0
            } else {
                std::f32::consts::PI * 2.0
            };
            angle += (offset - angle) * 0.2;
            target = (target as f32 * angle.cos()).round() as i32;
        }
        target.clamp(0, 15)
    };
    // Полдень (6000): угол солнца 0, косинус 1 — полный сигнал.
    assert_eq!(power(15, false, 6000), 15);
    // Через сутки снова полдень — снова 15: угол замкнут на 360.
    assert_eq!(power(15, false, 30000), 15);
    // Полночь (18000): угол 180°, косинус −1 — датчик погас.
    assert_eq!(power(15, false, 18000), 0);
    // Инвертированный датчик угол не учитывает.
    assert_eq!(power(0, true, 18000), 15);
    assert_eq!(power(15, true, 6000), 0);
    // Без неба сигнала нет.
    assert_eq!(power(0, false, 6000), 0);
}

/// `TargetBlock.getRedstoneStrength`: центр грани даёт 15, край — 1.
#[test]
fn target_power_matches_vanilla() {
    // Попадание по оси Y (сверху): считаются X и Z.
    assert_eq!(dominant_axis([0.0, -1.0, 0.0]), 1);
    assert_eq!(dominant_axis([1.0, 0.0, 0.0]), 0);
    assert_eq!(dominant_axis([0.0, 0.0, -1.0]), 2);
    // По оси Y сильнее всех — берём её.
    assert_eq!(dominant_axis([0.3, -0.9, 0.2]), 1);

    let power = |pos: [f64; 3], axis: usize| {
        let frac = |v: f64| (v - v.floor() - 0.5).abs();
        let (dx, dy, dz) = (frac(pos[0]), frac(pos[1]), frac(pos[2]));
        // `TargetBlock.getRedstoneStrength`: по оси Y — `max(distX, distZ)`,
        // по Z — `max(distX, distY)`, по X — `max(distY, distZ)`.
        let dist = match axis {
            1 => dx.max(dz),
            2 => dx.max(dy),
            _ => dy.max(dz),
        };
        let s = ((0.5 - dist) / 0.5).clamp(0.0, 1.0);
        (15.0 * s).ceil().max(1.0) as i32
    };
    // Точно в центр грани: 15.
    assert_eq!(power([0.5, 4.5, 0.5], 1), 15);
    // Значения ниже — из формулы ванили на тех же double: `0.7 - 0.5`
    // не ровно 0.2, поэтому `ceil` уходит на шаг вверх.
    assert_eq!(power([0.6, 4.5, 0.5], 1), 12);
    assert_eq!(power([0.7, 4.5, 0.5], 1), 10);
    assert_eq!(power([0.8, 4.5, 0.5], 1), 6);
    assert_eq!(power([0.9, 4.5, 0.5], 1), 3);
    // На самом краю: минимум 1.
    assert_eq!(power([0.99, 4.5, 0.5], 1), 1);
    // Половина клетки от центра — это край грани, тоже 1.
    assert_eq!(power([1.0, 4.5, 0.5], 1), 1);
}

/// Изменение зеркала в тесте: имя поля и как его поменять.
type LiveChange = Box<dyn Fn(&mut crate::live::Live)>;

/// Кэш снимка обязан отдавать ровно то же, что полный рендер.
///
/// Это и есть гарантия совместимости: плагин видит те же значения в те
/// же моменты, меняется только то, что повторный рендер не делается.
#[test]
fn cached_state_matches_full_render() {
    use crate::live::Live;
    use crate::survival::Effect;
    let mut live = Live {
        dimension: crate::play::Dimension::Overworld,
        health: 20.0,
        food: 20,
        saturation: 5.0,
        exhaustion: 0.0,
        game_mode: 0,
        selected: 0,
        slots: [None; crate::survival::SLOTS],
        pos: [1.5, 64.0, -2.25],
        yaw: 90.0,
        pitch: 0.0,
        effects: Vec::new(),
        xp: Default::default(),
        sneaking: false,
        sprinting: false,
        last_hurt_by: None,
        last_hurt_by_at: 0,
        last_hurt: None,
        extra: Default::default(),
    };
    // Отпечаток меняется ровно тогда, когда меняется вывод.
    let text = |l: &Live| {
        l.render(
            |id| match id {
                1 => Some("minecraft:stone"),
                _ => None,
            },
            |_| Some("minecraft:haste"),
        )
    };
    let base = live.fingerprint();
    assert_eq!(base, live.fingerprint(), "отпечаток детерминирован");

    let mut changes: Vec<(&str, LiveChange)> = vec![
        ("health", Box::new(|l: &mut Live| l.health = 13.0)),
        ("food", Box::new(|l: &mut Live| l.food = 7)),
        ("pos", Box::new(|l: &mut Live| l.pos = [2.0, 65.0, 3.0])),
        ("yaw", Box::new(|l: &mut Live| l.yaw = 45.0)),
        ("mode", Box::new(|l: &mut Live| l.game_mode = 1)),
        ("selected", Box::new(|l: &mut Live| l.selected = 3)),
        (
            "slot",
            Box::new(|l: &mut Live| {
                l.slots[36] = Some(chunkwake_protocol::inventory::Stack {
                    item: 1,
                    count: 5,
                    damage: 0,
                    extra: 0,
                })
            }),
        ),
        (
            "effect",
            Box::new(|l: &mut Live| {
                l.effects.push(Effect {
                    id: 2,
                    amplifier: 1,
                    duration: 200,
                    ambient: false,
                    particles: false,
                    show_icon: true,
                    age: 0,
                })
            }),
        ),
    ];
    for (what, change) in changes.drain(..) {
        let before = text(&live);
        let old_fp = live.fingerprint();
        change(&mut live);
        let after = text(&live);
        assert_ne!(
            before, after,
            "{what}: снимок изменился, отпечаток обязан измениться"
        );
        assert_ne!(old_fp, live.fingerprint(), "{what}: отпечаток не заметил");
    }
}

#[test]
fn player_snapshot_is_acknowledged_only_if_still_current() {
    let id = Uuid::nil();
    let old = PlayerState::default().save([1.0, 64.0, 1.0], 0.0, 0.0);
    let newer = PlayerState::default().save([2.0, 64.0, 1.0], 0.0, 0.0);
    let mut pending = std::collections::HashMap::from_iter([(id, old.clone())]);
    // A failed write must not confirm the snapshot: a newer snapshot has
    // to survive the old write finishing.
    assert_eq!(pending.get(&id), Some(&old));
    pending.insert(id, newer.clone());
    acknowledge_player_save(&mut pending, id, &old);
    assert_eq!(pending.get(&id), Some(&newer));
    acknowledge_player_save(&mut pending, id, &newer);
    assert!(!pending.contains_key(&id));
}

#[test]
fn same_mod3_group_never_shares_a_face() {
    // Пролив пишет свой чанк и четыре его грани. У двух чанков одной
    // группы по mod 3 эти пятёрки не пересекаются, иначе параллельный
    // пролив затёр бы чужую запись.
    let group = |(x, z): (i32, i32)| (x.rem_euclid(3), z.rem_euclid(3));
    let cross = |(x, z): (i32, i32)| [(x, z), (x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)];
    let ring: Vec<(i32, i32)> = (-8..=8)
        .flat_map(|x| (-8..=8).map(move |z| (x, z)))
        .collect();
    for (i, &a) in ring.iter().enumerate() {
        for &b in &ring[i + 1..] {
            if group(a) != group(b) {
                continue;
            }
            for p in cross(a) {
                assert!(!cross(b).contains(&p), "{a:?} and {b:?} both write {p:?}");
            }
        }
    }
}

#[test]
fn visibility_range() {
    let near = |c, pos, r| in_view(c, r, super::chunk_of(pos));
    assert!(near((0, 0), [15.9, 0.0, -16.0], 1));
    // Кайма в 2 чанка: при обзоре 1 видно до x = 2, но не 3.
    assert!(near((0, 0), [32.0, 0.0, 0.0], 1));
    assert!(!near((0, 0), [48.0, 0.0, 0.0], 1));
    // Круг: угол (3, 3) внутри обзора 2, (4, 4) и (4, 0) — нет.
    assert!(in_view((0, 0), 2, (3, 3)));
    assert!(!in_view((0, 0), 2, (4, 4)));
    assert!(!in_view((0, 0), 2, (4, 0)));
    assert!(!in_view((0, 0), 0, (0, 0)));
}

#[test]
fn chunk_window_shift() {
    // Числа `server.jar` (client_info_probe): 49 чанков при обзоре 2, 117 при 4.
    assert_eq!(chunks_around((0, 0), 2, None).len(), 49);
    assert_eq!(chunks_around((0, 0), 4, None).len(), 117);
    assert_eq!(chunks_around((0, 0), 2, None)[0], (0, 0));
    // Шаг на один чанк по x: одна новая колонка из 7 чанков.
    let new = chunks_around((1, 0), 2, Some(((0, 0), 2)));
    assert_eq!(new.len(), 7);
    assert!(new.iter().all(|&(x, _)| x == 4));
    let gone = chunks_around((0, 0), 2, Some(((1, 0), 2)));
    assert_eq!(gone.len(), 7);
    assert!(gone.iter().all(|&(x, _)| x == -3));
}

#[test]
fn simulation_square_covers_exactly_the_radius() {
    let mut set = super::FastSet::default();
    super::chunk_square((0, 0), 1, &mut set);
    assert_eq!(set.len(), 9, "радиус 1 — это 3×3 чанка");
    assert!(set.contains(&(1, 1)));
    assert!(!set.contains(&(2, 0)));
    // Центр со сдвигом: квадрат едет вместе с ним, без далёких чанков.
    let mut set = super::FastSet::default();
    super::chunk_square((10, -4), 2, &mut set);
    assert_eq!(set.len(), 25);
    assert!(set.contains(&(12, -2)));
    assert!(
        set.contains(&(8, -4)),
        "ровно два чанка влево — ещё в радиусе"
    );
    assert!(!set.contains(&(7, -4)), "три чанка влево — уже за радиусом");
    assert!(!set.contains(&(13, -4)));
}

#[test]
fn chunk_of_maps_negative_positions_like_the_server() {
    assert_eq!(super::chunk_of([0.5, 64.0, 0.5]), (0, 0));
    assert_eq!(super::chunk_of([-0.5, 64.0, -0.5]), (-1, -1));
    assert_eq!(super::chunk_of([-16.5, 64.0, 15.9]), (-2, 0));
}

#[test]
fn elytra_flag_is_the_high_bit() {
    assert_eq!(super::player_flags(false, false, true, false), 0x80);
    assert_eq!(
        super::player_flags(true, true, true, true),
        0x80 | 0x08 | 0x02 | 0x01
    );
    assert_eq!(super::player_flags(true, true, false, false) & 0x80, 0);
}

#[test]
fn log_text_cannot_forge_lines() {
    assert_eq!(super::log_line("hello\nop @a\r\n"), "hello\\nop @a\\n");
}

#[test]
fn relative_coordinates_and_daytime() {
    use crate::play::commands::args;
    assert_eq!(args::Coord::parse("~1.5"), Some(args::Coord::Rel(1.5)));
    assert_eq!(args::Coord::parse("64"), Some(args::Coord::Abs(64.0)));
    assert_eq!(args::Coord::parse("^1"), Some(args::Coord::Local(1.0)));
    assert_eq!(args::Coord::parse("nope"), None);
    assert_eq!(args::daytime("noon"), Some(6000));
    assert_eq!(args::daytime("night"), Some(13000));
    assert_eq!(args::daytime("24000"), Some(0));
    assert_eq!(args::daytime("1000"), Some(1000));
    assert!(args::is_coord("~"));
    assert!(!args::is_coord("Steve"));
}

#[test]
fn tick_stats_report_windows() {
    let mut ticks = chunkwake_metrics::TickStats::new();
    assert_eq!(ticks.line(), "TPS: 20.0 MSPT: 0.0 interval: 50.0 ms");
    ticks.record(5.0, 50.0);
    ticks.record(15.0, 50.0);
    assert_eq!(ticks.line(), "TPS: 20.0 MSPT: 10.0 interval: 50.0 ms");
    ticks.record(10.0, 100.0);
    assert_eq!(ticks.line(), "TPS: 15.0 MSPT: 10.0 interval: 100.0 ms");
}

/// Тики, нагоняющие отставание, не показываются как «больше 20 TPS».
#[test]
fn tick_stats_never_show_more_than_twenty() {
    let mut ticks = chunkwake_metrics::TickStats::new();
    ticks.record(1.0, 25.0);
    assert_eq!(ticks.line(), "TPS: 20.0 MSPT: 1.0 interval: 25.0 ms");
}

#[test]
fn parallel_chunk_map_matches_sequential() {
    let coords = chunks_around((5, -3), 2, None);
    let codec = chunkwake_protocol::frame::FrameCodec {
        threshold: Some(256),
    };
    let encode = |&(x, z): &(i32, i32)| {
        let mut packet = Vec::new();
        packet.extend(x.to_le_bytes());
        packet.extend(z.to_le_bytes());
        packet.extend(std::iter::repeat_n((x as u8).wrapping_add(z as u8), 3000));
        let mut out = Vec::new();
        codec.encode(&packet, &mut out);
        out
    };
    let seq: Vec<_> = coords.iter().map(encode).collect();
    let par = super::PlayPlan::map_limited(&coords, 4, encode);
    assert_eq!(par, seq);
}

#[test]
fn packet_rate_limit_windows() {
    let t0 = std::time::Instant::now();
    let mut rate = super::PacketRate::default();
    // 3500 пакетов за 7 с можно, 3501-й — нет.
    for _ in 0..3500 {
        assert!(rate.allow(t0));
    }
    assert!(!rate.allow(t0));
    // Через окно старые корзины забыты.
    let mut rate = super::PacketRate::default();
    for _ in 0..3000 {
        assert!(rate.allow(t0));
    }
    assert!(rate.allow(t0 + std::time::Duration::from_secs(8)));
    assert_eq!(rate.buckets.iter().sum::<u32>(), 1);
}

#[test]
fn bed_reach_matches_vanilla_box() {
    // `isReachableBedBlock`: 3 по горизонтали и 2 по вертикали от низа-центра.
    assert!(super::bed_in_range([3.5, 64.0, 0.5], [0, 64, 0]));
    assert!(!super::bed_in_range([3.6, 64.0, 0.5], [0, 64, 0]));
    assert!(super::bed_in_range([0.5, 66.0, 0.5], [0, 64, 0]));
    assert!(!super::bed_in_range([0.5, 66.1, 0.5], [0, 64, 0]));
}

#[test]
fn chat_illegal_characters_and_spam() {
    let mut spam = 0;
    assert!(super::chat_violation("\u{a7}cred", &mut spam, false).is_some());
    assert!(super::chat_violation("a\nb", &mut spam, false).is_some());
    assert_eq!(spam, 0);
    // `TickThrottler(20, 200)`: девять сообщений подряд можно, десятое — кик.
    for _ in 0..9 {
        assert!(super::chat_violation("hi", &mut spam, false).is_none());
    }
    assert!(super::chat_violation("hi", &mut spam, false).is_some());
    // Оператора не выкидывает.
    assert!(super::chat_violation("hi", &mut spam, true).is_none());
}

#[test]
fn reach_and_body_and_fall() {
    let eye = super::eye_of([0.5, 64.0, 0.5]);
    assert!(super::block_reach(eye, [0, 64, 0], 4.5));
    assert!(!super::block_reach(eye, [5, 64, 0], 4.5));
    assert!(super::block_reach(eye, [5, 64, 0], 5.0));
    assert!(super::player_hits_cube([0.5, 64.0, 0.5], [0, 65, 0]));
    assert!(!super::player_hits_cube([0.5, 64.0, 0.5], [2, 64, 0]));
    let hurt = |name| crate::mobs::fall_damage(13.0, 3.0, super::landing_on(name));
    assert_eq!(hurt("minecraft:hay_block"), 2.0);
    assert_eq!(hurt("minecraft:honey_block"), 2.0);
    assert_eq!(hurt("minecraft:slime_block"), 0.0);
    // Кровать делит высоту, а не урон: 6.5 − 3.
    assert_eq!(hurt("minecraft:red_bed"), 3.0);
    assert_eq!(hurt("minecraft:stone"), 10.0);
    let spawn = [8.5, 64.0, 8.5];
    assert!(super::in_spawn(spawn, 16, [8, 64, 8]));
    assert!(super::in_spawn(spawn, 16, [23, 64, 8]));
    assert!(!super::in_spawn(spawn, 16, [24, 64, 8]));
    assert!(!super::in_spawn(spawn, 0, [8, 64, 8]));
}

#[test]
fn pack_dimensions_get_stable_custom_slots() {
    let _guard = CUSTOM_SLOTS_TEST
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let key = "custom:pack_dimension_test";
    let dim = super::register_pack_dimension(key, DynamicEnvironment::Normal)
        .expect("свободный слот после WorldCreator");
    assert!(
        matches!(dim, Dimension::Custom(slot) if slot as usize >= super::CUSTOM_FIRST as usize + super::CUSTOM_SLOTS)
    );
    assert_eq!(
        super::register_pack_dimension(key, DynamicEnvironment::Normal),
        Some(dim)
    );
    assert_eq!(Dimension::from_key(key), Some(dim));
    let Dimension::Custom(slot) = dim else {
        unreachable!()
    };
    assert!(super::custom_is_pack(slot));
}

/// Тип мира с изменённым `dimension_type` берёт свои слоты, а не общие.
#[test]
fn changed_world_types_have_their_own_slots() {
    let _guard = CUSTOM_SLOTS_TEST
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let kind = super::DynamicWorldType::Amplified;
    let own = super::register_type_slots(kind);
    assert_eq!(own.len(), 8);
    assert_eq!(super::register_type_slots(kind), own);
    let slot = super::reserve_custom_slot(
        "minecraft:type_slot_test",
        DynamicEnvironment::Normal,
        kind,
        None,
    )
    .unwrap();
    assert!(own.contains(&Dimension::Custom(slot)));
    super::clear_custom_name(slot);
    let common = super::reserve_custom_slot(
        "minecraft:type_slot_common",
        DynamicEnvironment::Normal,
        super::DynamicWorldType::Normal,
        None,
    )
    .unwrap();
    assert!(!own.contains(&Dimension::Custom(common)));
    super::clear_custom_name(common);
}

/// Динамические миры получают свой генератор: разные сиды — разный рельеф,
/// выгрузка снимает генератор, слот можно занять снова.
#[test]
fn dynamic_worlds_get_their_own_generator() {
    let _guard = CUSTOM_SLOTS_TEST
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let template = chunkwake_world::ChunkColumn::flat(&[(1, 1)], 1, 0, 15, 6, true);
    let make_spec = || DimSpec {
        dimension_type: 0,
        template: template.clone(),
        // Базовый генератор слота: без своего мира слот ведёт себя как раньше.
        terrain: Some(std::sync::Arc::new(|_, _| {
            Some(chunkwake_world::ChunkColumn::flat(
                &[(7, 1)],
                1,
                0,
                15,
                6,
                true,
            ))
        })),
        trim_idle: None,
        locate_biome: None,
        locate_structure: None,
        structures_at: None,
        structures_full_at: None,
        structure_start_at: None,
        structure_list: None,
        void_platform: None,
        min_y: 0,
        seed: 42,
    };
    let first = Dimension::Custom(CUSTOM_FIRST);
    let second = Dimension::Custom(CUSTOM_FIRST + 1);
    let nether = Dimension::Custom(CUSTOM_FIRST + CUSTOM_PER_ENV[0] as u8);
    let mut dims: FastMap<Dimension, super::DimState> = FastMap::default();
    dims.insert(first, super::DimState::from_spec(make_spec(), false));
    dims.insert(second, super::DimState::from_spec(make_spec(), false));
    dims.insert(nether, super::DimState::from_spec(make_spec(), false));

    let factory: DynamicFactoryFn = std::sync::Arc::new(|spec: &DynamicSpec| {
        let state = if spec.seed == 1 { 101 } else { 202 };
        Ok(DynamicGen {
            seed: spec.seed,
            terrain: Some(std::sync::Arc::new(move |_, _| {
                Some(chunkwake_world::ChunkColumn::flat(
                    &[(state, 1)],
                    1,
                    0,
                    15,
                    6,
                    true,
                ))
            })),
            trim_idle: None,
            locate_biome: None,
            locate_structure: None,
            structures_at: None,
            structures_full_at: None,
            structure_start_at: None,
            structure_list: None,
        })
    });
    let block = |dim: Dimension| {
        dims.get(&dim)
            .expect("слот есть")
            .terrain_fn()
            .expect("генератор есть")(0, 0)
        .expect("чанк новый")
        .block(0, 0, 0)
    };
    let options =
        |name: &str, seed: Option<i64>, environment: DynamicEnvironment| DynamicWorldOptions {
            name: name.into(),
            seed,
            environment,
            ..DynamicWorldOptions::default()
        };

    let key_a = create_dynamic_world(
        &dims,
        Some(&factory),
        &options("dynamic-test-a", Some(1), DynamicEnvironment::Normal),
    )
    .expect("мир a");
    let key_b = create_dynamic_world(
        &dims,
        Some(&factory),
        &options("dynamic-test-b", Some(2), DynamicEnvironment::Normal),
    )
    .expect("мир b");
    let key_n = create_dynamic_world(
        &dims,
        Some(&factory),
        &options("dynamic-test-nether", Some(3), DynamicEnvironment::Nether),
    )
    .expect("мир nether");
    assert_eq!(Dimension::from_key(&key_a), Some(first));
    assert_eq!(Dimension::from_key(&key_b), Some(second));
    assert_eq!(Dimension::from_key(&key_n), Some(nether), "адский слот");
    assert_eq!(
        Dimension::from_key(&key_n).unwrap().environment(),
        DynamicEnvironment::Nether
    );
    assert_eq!(block(first), 101);
    assert_eq!(block(second), 202);

    // Выгрузка отпускает генератор, слот можно занять снова.
    dims.get(&first).unwrap().disable_custom();
    super::clear_custom_name(CUSTOM_FIRST);
    let key_c = create_dynamic_world(
        &dims,
        Some(&factory),
        &options("dynamic-test-c", Some(1), DynamicEnvironment::Normal),
    )
    .expect("мир c");
    assert_eq!(Dimension::from_key(&key_c), Some(first));
    assert_eq!(block(first), 101);

    // После выгрузки остаётся базовый генератор слота.
    dims.get(&first).unwrap().disable_custom();
    assert_eq!(block(first), 7);
    dims.get(&second).unwrap().disable_custom();
    dims.get(&nether).unwrap().disable_custom();
    for slot in [
        CUSTOM_FIRST,
        CUSTOM_FIRST + 1,
        CUSTOM_FIRST + CUSTOM_PER_ENV[0] as u8,
    ] {
        super::clear_custom_name(slot);
    }
}

/// `CraftServer.createWorld` после перезапуска: сам мир не поднимается, а
/// созданный заново берёт сид и тип из своего каталога, не из `WorldCreator`.
#[test]
fn dynamic_worlds_keep_their_seed_on_disk() {
    let _guard = CUSTOM_SLOTS_TEST
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let template = chunkwake_world::ChunkColumn::flat(&[(1, 1)], 1, 0, 15, 6, true);
    let make_spec = || DimSpec {
        dimension_type: 0,
        template: template.clone(),
        terrain: None,
        trim_idle: None,
        locate_biome: None,
        locate_structure: None,
        structures_at: None,
        structures_full_at: None,
        structure_start_at: None,
        structure_list: None,
        void_platform: None,
        min_y: 0,
        seed: 42,
    };
    let factory: DynamicFactoryFn = std::sync::Arc::new(|spec: &DynamicSpec| {
        Ok(DynamicGen {
            seed: spec.seed,
            terrain: None,
            trim_idle: None,
            locate_biome: None,
            locate_structure: None,
            structures_at: None,
            structures_full_at: None,
            structure_start_at: None,
            structure_list: None,
        })
    });
    let mut dims: FastMap<Dimension, super::DimState> = FastMap::default();
    dims.insert(
        Dimension::Custom(CUSTOM_FIRST),
        super::DimState::from_spec(make_spec(), false),
    );
    dims.insert(
        Dimension::Custom(CUSTOM_FIRST + 1),
        super::DimState::from_spec(make_spec(), false),
    );
    let options = DynamicWorldOptions {
        name: "restore-test-a".into(),
        seed: Some(11),
        environment: DynamicEnvironment::Normal,
        world_type: DynamicWorldType::Flat,
        generator_settings: Some("minecraft:classic_flat".into()),
    };
    let key = create_dynamic_world(&dims, Some(&factory), &options).expect("мир создан");
    assert_eq!(
        Dimension::from_key(&key),
        Some(Dimension::Custom(CUSTOM_FIRST))
    );

    // Повторный `WorldCreator` с тем же именем — тот же мир, новый слот не
    // занимается и сид не меняется.
    let repeated = DynamicWorldOptions {
        seed: Some(99),
        ..options.clone()
    };
    assert_eq!(
        create_dynamic_world(&dims, Some(&factory), &repeated),
        Some(key.clone())
    );
    assert_eq!(
        Dimension::from_key("minecraft:restore-test-b"),
        None,
        "второй слот свободен"
    );

    let dir = std::env::temp_dir().join(format!(
        "chunkwake-worlds-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    // Каталога ещё нет: слово за `WorldCreator`.
    let reload = DynamicWorldOptions {
        name: "Restore-Test-A".into(),
        seed: Some(99),
        environment: DynamicEnvironment::Nether,
        ..DynamicWorldOptions::default()
    };
    assert_eq!(super::saved_world_options(&dir, &reload).seed, Some(99));

    let state = dims.get(&Dimension::Custom(CUSTOM_FIRST)).unwrap();
    super::save_dynamic_world(&dir, &key, state);
    let saved = super::saved_world_options(&dir, &reload);
    assert_eq!(saved.seed, Some(11));
    assert_eq!(saved.world_type, DynamicWorldType::Flat);
    assert_eq!(
        saved.generator_settings.as_deref(),
        Some("minecraft:classic_flat")
    );
    assert_eq!(saved.environment, DynamicEnvironment::Nether);

    // Список прежних версий ядра читается, пока каталог мира на месте.
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(
        dir.join("data").join("chunkwake_worlds.json"),
        r#"{"worlds":[{"name":"old","seed":5,"type":"AMPLIFIED"},{"name":"gone","seed":6}]}"#,
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("dimensions/minecraft/old")).unwrap();
    let named = |name: &str| {
        super::saved_world_options(
            &dir,
            &DynamicWorldOptions {
                name: name.into(),
                seed: Some(99),
                ..DynamicWorldOptions::default()
            },
        )
    };
    assert_eq!(named("old").seed, Some(5));
    assert_eq!(named("old").world_type, DynamicWorldType::Amplified);
    assert_eq!(named("gone").seed, Some(99), "каталог удалён");

    let _ = std::fs::remove_dir_all(&dir);
    dims.get(&Dimension::Custom(CUSTOM_FIRST))
        .unwrap()
        .disable_custom();
    for slot in CUSTOM_FIRST..CUSTOM_FIRST + 2 {
        super::clear_custom_name(slot);
    }
}

/// JSON `WorldCreator` из Java-моста: имя с пробелами, окружение, тип и
/// generatorSettings доходят до фабрики без потерь.
#[test]
fn dynamic_world_json_carries_creator_options() {
    let options = super::parse_dynamic_world(
        r#"{"name":"My World","seed":42,"environment":"NETHER","type":"FLAT","generatorSettings":"{\"layers\":[]}"}"#,
    )
    .expect("JSON WorldCreator");
    assert_eq!(options.name, "My World");
    assert_eq!(options.seed, Some(42));
    assert_eq!(options.environment, DynamicEnvironment::Nether);
    assert_eq!(options.world_type, DynamicWorldType::Flat);
    assert_eq!(
        options.generator_settings.as_deref(),
        Some(r#"{"layers":[]}"#)
    );

    // Старый формат без JSON остаётся рабочим.
    let legacy = super::parse_dynamic_world("world 7").expect("старый формат");
    assert_eq!(legacy.name, "world");
    assert_eq!(legacy.seed, Some(7));
    assert_eq!(legacy.environment, DynamicEnvironment::Normal);
}

#[test]
fn dynamic_world_args_keep_the_old_single_name_form() {
    assert_eq!(dynamic_world_args("world 123"), ("world", Some(123)));
    assert_eq!(dynamic_world_args("my world"), ("my world", None));
    assert_eq!(dynamic_world_args("world"), ("world", None));
    assert_eq!(dynamic_world_args("-42"), ("-42", None));
    // Отрицательный сид — тоже сид, а не имя.
    assert_eq!(dynamic_world_args("world -42"), ("world", Some(-42)));
    assert_eq!(derived_seed("world"), derived_seed("world"));
    assert_ne!(derived_seed("world"), derived_seed("other"));
}

#[test]
fn exploration_map_search_radius_counts_chunks_from_origin() {
    // `findNearestMapStructure` ищет в квадрате `search_radius` чанков
    // вокруг чанка точки, а не в блоках от её координаты.
    let f = super::PlayPlan::map_structure_in_search_radius;
    assert!(f([0, 64, 0], [0, 64, 0], 0));
    assert!(f([0, 64, 0], [15, 64, -16], 1));
    assert!(!f([0, 64, 0], [32, 64, 0], 1));
    // Точка в конце чанка: соседний чанк в -16 блоков входит в радиус 1.
    assert!(f([15, 64, 15], [-1, 64, 0], 1));
    assert!(f([15, 64, 15], [-16, 64, 0], 1));
    assert!(f([15, 64, 15], [-32, 64, 0], 2));
    assert!(!f([15, 64, 15], [-32, 64, 0], 1));
    assert!(f([0, 64, 0], [800, 64, -800], 50));
    assert!(f([0, 64, 0], [801, 64, 0], 50));
    assert!(!f([0, 64, 0], [816, 64, 0], 50));
    assert!(!f([0, 64, 0], [0, 64, 0], -1));
}
