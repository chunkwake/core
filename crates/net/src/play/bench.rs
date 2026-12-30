//! Точки входа для бенчей.

use super::*;

/// Загружает столбцы для бенчмарка и включает их симуляцию.
pub fn force_loaded(plan: &PlayPlan, coords: &[(i32, i32)]) {
    for &(x, z) in coords {
        assert!(plan.load_chunk(x, z, true), "chunk {x},{z}");
    }
    plan.sim()
        .forced
        .lock()
        .unwrap()
        .extend(coords.iter().copied());
    plan.refresh_simulated();
    plan.mark_work();
}

/// Живые мобы и предметы в мире: бенч проверяет, что мерит не пустоту.
pub fn counts(plan: &PlayPlan) -> (usize, usize) {
    (
        plan.sim().mobs.lock().unwrap().len(),
        plan.sim().dropped.lock().unwrap().len(),
    )
}

/// Держит предметы живыми в долгом бенче: ванильный срок — 6000 тиков,
/// а criterion гоняет миллионы. Возраст за 5000 отматывается на 4800 —
/// кратно всем периодам тика предмета (2, 4, 20, 40), фазы не сбиваются.
pub fn keep_items(plan: &PlayPlan) {
    for d in plan.sim().dropped.lock().unwrap().values_mut() {
        if d.age > 5000 {
            d.age -= 4800;
        }
    }
}

/// Ставит `count` коров вокруг точки `center` и добавляет `items` предметов.
/// Возвращает число действительно созданных мобов.
pub fn populate(plan: &PlayPlan, center: [f64; 3], count: usize, items: usize) -> usize {
    let mut made = 0;
    for i in 0..count {
        let a = i as f64 * 0.7;
        let r = 8.0 + (i % 7) as f64;
        let pos = [center[0] + r * a.cos(), center[1], center[2] + r * a.sin()];
        if plan
            .spawn_mob(crate::mobs::Species::Cow, pos, 0.0, false, Some("BENCH"))
            .is_some()
        {
            made += 1;
        }
    }
    for i in 0..items {
        let a = i as f64 * 0.9;
        let r = 4.0 + (i % 5) as f64;
        let pos = [center[0] + r * a.cos(), center[1], center[2] + r * a.sin()];
        plan.drop_item(
            pos,
            [0.0, 0.0, 0.0],
            Stack::new(1, 1),
            std::time::Duration::ZERO,
        );
    }
    made
}

/// Сетка `side × side` коров с шагом в блок вокруг `center`, как профиль
/// `cows` в `chunkwake-lab` (`summon cow x.5 y z.5`). Число появившихся.
pub fn populate_grid(plan: &PlayPlan, center: [f64; 3], side: usize) -> usize {
    let half = (side / 2) as f64;
    let mut made = 0;
    for i in 0..side * side {
        let x = center[0] + (i % side) as f64 - half + 0.5;
        let z = center[2] + (i / side) as f64 - half + 0.5;
        if plan
            .spawn_mob(
                crate::mobs::Species::Cow,
                [x, center[1], z],
                0.0,
                false,
                Some("BENCH"),
            )
            .is_some()
        {
            made += 1;
        }
    }
    made
}

/// Ставит `side × side` блоков с именем `block` вокруг `origin` (мировые
/// координаты). Меряет путь записи блока целиком: `set_block`, свет,
/// индексы, очередь рассылки.
pub fn place(plan: &PlayPlan, origin: [i32; 3], side: i32, block: &str) -> usize {
    let Some(state) = plan.survival.block_defaults.get(block).copied() else {
        return 0;
    };
    let mut placed = 0;
    for dx in 0..side {
        for dz in 0..side {
            let pos = [origin[0] + dx, origin[1], origin[2] + dz];
            if plan.set_block(pos, state).is_some() {
                placed += 1;
            }
        }
    }
    placed
}

/// Числовое правило игры (`random_tick_speed`): как `/gamerule`.
pub fn set_rule(plan: &PlayPlan, name: &str, value: i64) -> bool {
    plan.vars
        .set_rule(
            Dimension::Overworld,
            name,
            commands::state::RuleValue::Int(value),
        )
        .is_some()
}

/// Булево правило для фиксированного сценария бенчмарка.
pub fn set_flag(plan: &PlayPlan, name: &str, value: bool) -> bool {
    plan.vars
        .set_rule(
            Dimension::Overworld,
            name,
            commands::state::RuleValue::Bool(value),
        )
        .is_some()
}

/// Только случайные тики (`tick_random_blocks`) в оверворлде: без мобов и
/// прочих фаз, чтобы бенч мерил ровно их.
pub fn random_ticks(plan: &PlayPlan) {
    with_dim(Dimension::Overworld, || plan.tick_random_blocks());
}

/// Состояние блока по умолчанию (`minecraft:stone` → ID состояния).
pub fn state(plan: &PlayPlan, block: &str) -> Option<u32> {
    plan.survival.block_defaults.get(block).copied()
}

/// `/fill from to state replace`: путь команды целиком. Число сменённых блоков.
pub fn fill(plan: &PlayPlan, from: [i32; 3], to: [i32; 3], state: u32) -> i64 {
    plan.fill_region(from, to, state, commands::world::FillMode::Replace, None)
}

/// Записывает один блок: полный путь `set_block` (свет, индексы, рассылка).
pub fn write(plan: &PlayPlan, pos: [i32; 3], state: u32) -> Option<u32> {
    plan.set_block(pos, state)
}

/// Сумма состояний `count` блоков подряд от `origin`: цена одного чтения
/// блока из мира (замок, поиск столбца, палитра секции).
pub fn read(plan: &PlayPlan, origin: [i32; 3], count: i32) -> u32 {
    let mut sum = 0u32;
    for dx in 0..count {
        let pos = [origin[0] + dx, origin[1], origin[2]];
        sum = sum.wrapping_add(plan.block(pos).unwrap_or(0));
    }
    sum
}

/// Урон и толчок взрыва по целям; `None` — не задело.
pub type Hits = Vec<Option<(f32, [f64; 3])>>;

/// Видимость целей из центра взрыва: по одной и общим расчётом.
pub fn exposures(plan: &PlayPlan, center: [f64; 3], power: f32, feet: &[[f64; 3]]) -> [Hits; 2] {
    let size = (0.98, 0.98);
    let single = |&p: &[f64; 3]| plan.blast_hit(center, power, p, size, 0.0);
    [
        feet.iter().map(single).collect(),
        plan.blast_hits(center, power, feet, size, 0.0),
    ]
}

/// Пускает ли сервер игрока из `from` в `to` (`handlePlayerPositionChange`).
pub fn step_allowed(plan: &PlayPlan, uuid: Uuid, from: [f64; 3], to: [f64; 3]) -> bool {
    plan.refuse_step(uuid, from, to, false).is_none()
}

/// Шаг игрока, как из пакета движения.
pub fn walk(plan: &PlayPlan, uuid: Uuid, pos: [f64; 3]) {
    plan.moved(
        uuid,
        Move {
            pos: Some(pos),
            rot: None,
            on_ground: true,
        },
    );
}

/// Рецепт, который сработает для сетки 3×3 с предметами `items`, и сколько
/// предметов выйдет.
pub fn crafted(plan: &PlayPlan, items: &[&str]) -> Option<(String, i32)> {
    let mut grid = [None; 9];
    for (slot, name) in grid.iter_mut().zip(items) {
        *slot = Some(Stack::new(plan.item_id(name)?, 1));
    }
    let (id, out) = plan.craft_with_id(&grid, 3, None)?;
    Some((id, out.count))
}

/// Опыт, накопленный печью на месте `pos`.
pub fn furnace_experience(plan: &PlayPlan, pos: [i32; 3]) -> Option<f32> {
    plan.with_furnace(pos, |entry| entry.f.xp)
}

/// Выполняет `f` и отдаёт сообщения, ушедшие за это время в чат всем игрокам:
/// `[имя] текст`.
pub fn said<R>(plan: &PlayPlan, f: impl FnOnce() -> R) -> (R, Vec<String>) {
    let mut chat = plan.hub.tx.subscribe();
    let out = f();
    let mut lines = Vec::new();
    while let Ok(sent) = chat.try_recv() {
        let Some(raw) = &sent.raw else { continue };
        let mut r = chunkwake_protocol::Reader::new(raw);
        if r.var_int().ok() != Some(plan.ids.disguised_chat) {
            continue;
        }
        let mut text = || chunkwake_protocol::text::read_component(&mut r).ok();
        let plain = |v: serde_json::Value| match v {
            serde_json::Value::String(s) => s,
            v => v["text"].as_str().unwrap_or_default().to_owned(),
        };
        let message = text().map(plain).unwrap_or_default();
        lines.push(message);
    }
    (out, lines)
}

/// Кладёт жителя в кровать `bed`. Возвращает, что ушло игрокам рядом и что
/// получит тот, кто увидит спящего позже. `None` в кровати — житель не лёг.
pub fn put_to_bed(plan: &PlayPlan, id: i32, bed: [i32; 3]) -> [Vec<Vec<u8>>; 2] {
    let mut hub = plan.hub.tx.subscribe();
    let nbt = Compound::from([("cw.sleep".to_owned(), Tag::IntArray(bed.to_vec()))]);
    plan.store_villager_nbt(id, &nbt);
    let mut near = Vec::new();
    while let Ok(sent) = hub.try_recv() {
        near.extend(sent.raw.as_deref().map(|raw| raw.to_vec()));
    }
    let villagers = plan.sim().villagers.lock().unwrap();
    let later = villagers
        .get(&id)
        .and_then(|v| plan.villager_packets(id, v))
        .unwrap_or_default();
    [near, later]
}

/// Номера живых жителей.
pub fn villagers(plan: &PlayPlan) -> Vec<i32> {
    plan.sim()
        .villagers
        .lock()
        .unwrap()
        .keys()
        .copied()
        .collect()
}

/// ID пакета `set_entity_data`.
pub fn entity_data_id(plan: &PlayPlan) -> i32 {
    plan.ids.set_entity_data
}
