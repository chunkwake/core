//! Страж: тьма вокруг (260 тиков, радиус 20) и звуковой удар
//! (`sonic_boom`: 10 урона в обход брони, отбрасывание, частицы).
//!
//! `warden_sonic_probe <addr> <packets.json> <registries.json>`
use chunkwake_bots::{Client, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::{Reader, Writer};
use std::time::Duration;

const X: i32 = 2432;
const Z: i32 = 8;
const Y: i32 = 100;

struct Probe {
    c: Client,
    sb_command: i32,
    sb_select: i32,
    sb_use_on: i32,
    seq: i32,
    cb_effect: i32,
    cb_particles: i32,
    cb_sound: i32,
    cb_health: i32,
    cb_motion: i32,
    cb_damage: i32,
    cb_meta: i32,
    cb_add: i32,
    warden_type: i32,
    warden_id: Option<i32>,
    anger: Option<i32>,
    max_anger: i32,
    darkness_id: i32,
    particle_id: i32,
    boomsound_id: i32,
    tendril_sound_id: i32,
    listening_sound_id: i32,
    listening_angry_sound_id: i32,
    roar_sound_id: i32,
    tendril: bool,
    tendrils: usize,
    listening: bool,
    listenings: usize,
    roar: bool,
    anger_updates: usize,
    darkness: Option<(i32, i32)>,
    particles: i32,
    sound: bool,
    health: f32,
    min_health: f32,
    motion: bool,
    damage: bool,
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    fn drain(&mut self) {
        for (id, body) in std::mem::take(&mut self.c.captured_by) {
            let mut r = Reader::new(&body);
            if id == self.cb_effect {
                let (Ok(_), Ok(effect)) = (r.var_int(), r.var_int()) else {
                    continue;
                };
                if effect == self.darkness_id
                    && let (Ok(amplifier), Ok(duration)) = (r.var_int(), r.var_int())
                {
                    self.darkness = Some((amplifier, duration));
                }
            } else if id == self.cb_particles {
                if r.var_int().ok() == Some(self.particle_id) {
                    self.particles += 1;
                }
            } else if id == self.cb_sound {
                if let Ok(s) = r.var_int() {
                    match s {
                        s if s == self.boomsound_id + 1 => self.sound = true,
                        s if s == self.tendril_sound_id + 1 => {
                            self.tendril = true;
                            self.tendrils += 1;
                        }
                        s if s == self.listening_sound_id + 1
                            || s == self.listening_angry_sound_id + 1 =>
                        {
                            self.listening = true;
                            self.listenings += 1;
                        }
                        s if s == self.roar_sound_id + 1 => self.roar = true,
                        _ => {}
                    }
                }
            } else if id == self.cb_health {
                if let Ok(health) = r.f32() {
                    self.health = health;
                    self.min_health = self.min_health.min(health);
                }
            } else if id == self.cb_motion {
                if r.var_int().is_err() {
                    continue;
                }
                if let Ok(v) = chunkwake_protocol::play::read_lp_vec3(&mut r)
                    && (v[0].abs() > 1e-6 || v[2].abs() > 1e-6)
                {
                    self.motion = true;
                }
            } else if id == self.cb_damage {
                self.damage = true;
            } else if id == self.cb_add {
                let Ok(entity_id) = r.var_int() else {
                    continue;
                };
                if r.bytes(16).is_err() {
                    continue;
                }
                if r.var_int().ok() == Some(self.warden_type) {
                    self.warden_id = Some(entity_id);
                }
            } else if id == self.cb_meta {
                let Ok(entity_id) = r.var_int() else {
                    continue;
                };
                if Some(entity_id) != self.warden_id {
                    continue;
                }
                let Ok(n) = r.var_int() else { continue };
                for _ in 0..n {
                    let (Ok(idx), Ok(ty)) = (r.var_int(), r.var_int()) else {
                        break;
                    };
                    match ty {
                        0 => {
                            if r.u8().is_err() {
                                break;
                            }
                        }
                        1 => {
                            let Ok(v) = r.var_int() else { break };
                            if idx == 16 {
                                if self.anger != Some(v) {
                                    self.anger_updates += 1;
                                }
                                self.anger = Some(v);
                                self.max_anger = self.max_anger.max(v);
                            }
                        }
                        3 => {
                            if r.f32().is_err() {
                                break;
                            }
                        }
                        8 => {
                            if r.bool().is_err() {
                                break;
                            }
                        }
                        // Pose (id 20): VarInt.
                        20 => {
                            if r.var_int().is_err() {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
            }
        }
    }

    async fn pump(&mut self, ms: u64) {
        self.pump_capped(ms, usize::MAX).await;
    }

    /// То же, но не более `max_events` пакетов и с проверкой дедлайна после
    /// каждого: при догоняющем «бурсте» тиков сервера один `pump` не должен
    /// проглатывать десятки обновлений злости разом (иначе ожидание
    /// «следующих 3 синков» проскакивает на десятки тиков затухания).
    async fn pump_capped(&mut self, ms: u64, max_events: usize) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        let mut events = 0usize;
        while events < max_events && tokio::time::Instant::now() < deadline {
            match tokio::time::timeout_at(deadline, self.c.next_event()).await {
                Ok(Ok(_)) => events += 1,
                Ok(Err(e)) => {
                    eprintln!("event error: {e}");
                    break;
                }
                Err(_) => break,
            }
        }
        self.drain();
    }

    /// Держит стража на месте (`tp` раз в ~120 мс), пока не выполнится
    /// условие или не истечёт таймаут. Между маленькими порциями чтения
    /// проверяет условие, чтобы не пропустить нужный синк/звук в бурсте.
    async fn pin_wait(&mut self, ms: u64, mut done: impl FnMut(&Self) -> bool) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        let line = format!("tp @e[type=minecraft:warden] {}.5 {Y} {}.5", X + 10, Z);
        loop {
            if done(self) {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return done(self);
            }
            self.cmd_raw(&line).await;
            let slice_end =
                (tokio::time::Instant::now() + Duration::from_millis(120)).min(deadline);
            while tokio::time::Instant::now() < slice_end {
                self.pump_capped(20, 4).await;
                if done(self) {
                    return true;
                }
            }
        }
    }

    async fn cmd(&mut self, line: &str) {
        self.cmd_raw(line).await;
        self.pump(200).await;
    }

    /// Отправляет команду без ожидания: пара телепортов должна успеть
    /// выполниться за один короткий тик, пока страж не дошёл до игрока.
    async fn cmd_raw(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.c.send_raw(&w.buf).await.unwrap();
    }

    async fn select(&mut self, slot: u16) {
        let mut w = self.packet(self.sb_select);
        w.u16(slot);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(100).await;
    }

    async fn use_on(&mut self, pos: [i32; 3]) {
        self.seq += 1;
        let mut w = self.packet(self.sb_use_on);
        w.var_int(0)
            .i64(chunkwake_protocol::play::pack_block_pos(pos))
            .var_int(1)
            .f32(0.5)
            .f32(0.5)
            .f32(0.5)
            .u8(0)
            .u8(0)
            .var_int(self.seq);
        self.c.send_raw(&w.buf).await.unwrap();
        self.pump(250).await;
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let reg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::path::Path::new(&a[2]).with_file_name("registries.json"))
            .unwrap(),
    )
    .unwrap();
    let pid = |reg_name: &str, name: &str| {
        reg[reg_name]["entries"][name]["protocol_id"]
            .as_i64()
            .unwrap() as i32
    };
    let ids = Ids::load(&table).unwrap();
    let sb = |n| table.id(State::Play, Direction::Serverbound, n).unwrap();
    let cb = |n| table.id(State::Play, Direction::Clientbound, n).unwrap();
    let cb_effect = cb("update_mob_effect");
    let cb_particles = cb("level_particles");
    let cb_sound = cb("sound");
    let cb_health = cb("set_health");
    let cb_motion = cb("set_entity_motion");
    let cb_damage = cb("damage_event");
    let cb_meta = cb("set_entity_data");
    let cb_add = cb("add_entity");
    let warden_type = pid("minecraft:entity_type", "minecraft:warden");
    let mut c = Client::connect(
        &a[1],
        "boater",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also = vec![
        cb_effect,
        cb_particles,
        cb_sound,
        cb_health,
        cb_motion,
        cb_damage,
        cb_meta,
        cb_add,
    ];
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_select: sb("set_carried_item"),
        sb_use_on: sb("use_item_on"),
        seq: 0,
        cb_effect,
        cb_particles,
        cb_sound,
        cb_health,
        cb_motion,
        cb_damage,
        cb_meta,
        cb_add,
        warden_type,
        warden_id: None,
        anger: None,
        max_anger: 0,
        darkness_id: pid("minecraft:mob_effect", "minecraft:darkness"),
        particle_id: pid("minecraft:particle_type", "minecraft:sonic_boom"),
        boomsound_id: pid(
            "minecraft:sound_event",
            "minecraft:entity.warden.sonic_boom",
        ),
        tendril_sound_id: pid(
            "minecraft:sound_event",
            "minecraft:entity.warden.tendril_clicks",
        ),
        listening_sound_id: pid("minecraft:sound_event", "minecraft:entity.warden.listening"),
        listening_angry_sound_id: pid(
            "minecraft:sound_event",
            "minecraft:entity.warden.listening_angry",
        ),
        roar_sound_id: pid("minecraft:sound_event", "minecraft:entity.warden.roar"),
        tendril: false,
        tendrils: 0,
        listening: false,
        listenings: 0,
        roar: false,
        anger_updates: 0,
        darkness: None,
        particles: 0,
        sound: false,
        health: 20.0,
        min_health: 20.0,
        motion: false,
        damage: false,
    };
    p.pump(2000).await;

    // Сначала переносим игрока на площадку, подтверждаем загрузку клиента и
    // ждём, пока сервер догрузит чанки с сохранёнными мобами. Мир между
    // прогонами сохраняется: старые стражи с накопленной злостью иначе
    // загружаются позже и убивают игрока.
    p.cmd(&format!(
        "execute in minecraft:overworld run tp @s {X}.5 {Y} {Z}.5 180 20"
    ))
    .await;
    p.c.confirm_loaded().await.unwrap();
    p.pump(4500).await;
    p.c.captured_by.clear();
    for line in [
        "difficulty hard".to_string(),
        "gamemode survival".to_string(),
        "effect clear @s".to_string(),
        format!(
            "fill {} 99 {} {} 99 {} minecraft:stone",
            X - 16,
            Z - 16,
            X + 48,
            Z + 24
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X - 16,
            Z - 16,
            X + 48,
            112,
            Z + 24
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X + 2,
            Z - 4,
            X + 4,
            Y + 2,
            Z + 4
        ),
        format!("tp @s {X}.5 {Y} {Z}.5 180 20"),
        // Загон для стража: 1x1 колодец вокруг точки призыва X+10, Z,
        // высотой 3 блока — страж не может выйти и не подходит к игроку.
        format!(
            "fill {} {Y} {} {} {} {} minecraft:stone",
            X + 9,
            Z - 1,
            X + 9,
            Y + 2,
            Z + 1
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:stone",
            X + 11,
            Z - 1,
            X + 11,
            Y + 2,
            Z + 1
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:stone",
            X + 9,
            Z - 1,
            X + 11,
            Y + 2,
            Z - 1
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:stone",
            X + 9,
            Z + 1,
            X + 11,
            Y + 2,
            Z + 1
        ),
        format!(
            "fill {} {Y} {} {} {} {} minecraft:air",
            X + 10,
            Z,
            X + 10,
            Y + 2,
            Z
        ),
        // Башня игрока для проверки sonic boom: 1x1 клетка на 10 блоков
        // выше стража (вне ближнего боя, но в радиусе тьмы 20 и sonic boom
        // <=15 по горизонтали / <=20 по вертикали). Стены не дают
        // отбрасыванию сбросить игрока с башни.
        format!("setblock {} {} {} minecraft:stone", X + 24, Y + 9, Z),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X + 23,
            Y + 10,
            Z - 1,
            X + 23,
            Y + 12,
            Z + 1
        ),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X + 25,
            Y + 10,
            Z - 1,
            X + 25,
            Y + 12,
            Z + 1
        ),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X + 23,
            Y + 10,
            Z - 1,
            X + 25,
            Y + 12,
            Z - 1
        ),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            X + 23,
            Y + 10,
            Z + 1,
            X + 25,
            Y + 12,
            Z + 1
        ),
        format!(
            "fill {} {} {} {} {} {} minecraft:air",
            X + 24,
            Y + 10,
            Z,
            X + 24,
            Y + 12,
            Z
        ),
        "effect give @s minecraft:instant_health 1 10".to_string(),
        "item replace entity @s armor.head with minecraft:diamond_helmet".to_string(),
        "item replace entity @s armor.chest with minecraft:diamond_chestplate".to_string(),
        "item replace entity @s armor.legs with minecraft:diamond_leggings".to_string(),
        "item replace entity @s armor.feet with minecraft:diamond_boots".to_string(),
        "item replace entity @s hotbar.0 with minecraft:stone 64".to_string(),
    ] {
        p.cmd(&line).await;
    }
    // Добиваем оставшихся стражей (и прочих мобов рядом) до призыва нового.
    for _ in 0..10 {
        p.cmd("kill @e[type=minecraft:warden]").await;
        p.cmd("kill @e[type=!minecraft:player,distance=..96]").await;
        p.pump(250).await;
    }
    p.cmd(&format!(
        "summon minecraft:warden {}.5 {Y} {}.5 {{PersistenceRequired:1b}}",
        X + 10,
        Z
    ))
    .await;
    p.select(0).await;
    p.pump(600).await;
    p.c.confirm_loaded().await.unwrap();
    p.pump(1200).await;
    // Старый страж (сохранённый в мире с прошлых прогонов) уже убит, поэтому
    // накопленные им звуки/метаданные больше не должны влиять на проверки.
    p.anger = None;
    p.max_anger = 0;
    p.tendril = false;
    p.tendrils = 0;
    p.listening = false;
    p.listenings = 0;
    p.roar = false;
    p.anger_updates = 0;
    p.health = 20.0;
    p.min_health = 20.0;

    // Три установки блока игроком в 7 блоках от стража: каждая даёт
    // `block_place` с источником-игроком, +35 злости (затухание раз в 20
    // тиков, кулдаун слушателя 40 тиков), клики усиков и звук слушания.
    // После третьей (ANGRY, >= 80) страж рычит (`Pose.ROARING`, 84 тика,
    // звук на 25-м тике) и по окончании ставит игрока целью.
    //
    // Сервер в этом окружении периодически уходит в «slow tick» и догоняет
    // отставание пачкой тиков, поэтому ждём события (звук слушания и
    // синхронизацию CLIENT_ANGER_LEVEL), а не фиксированное время.
    //
    // Призванный страж сам слышит `entity_place` и уходит на 40 тиков в
    // `warden_vibration_cooldown`, поэтому первая вибрация игрока может быть
    // отброшена: пробуем новые позиции, пока не услышим три звука слушания.
    let mut heard_hits = 0usize;
    for dz in [0, -1, 1, -2, 2, -3, 3] {
        if heard_hits >= 3 {
            break;
        }
        let z = Z + dz;
        p.cmd(&format!(
            "tp @e[type=minecraft:warden,limit=1] {}.5 {Y} {}.5",
            X + 10,
            Z
        ))
        .await;
        p.c.confirm_loaded().await.unwrap();
        p.pump(100).await;
        let before_listen = p.listenings;
        p.use_on([X + 3, 99, z]).await;
        // Звук слушания играет только когда вибрация реально принята
        // стражем с источником-игроком (значит, +35 злости применено).
        let heard = p.pin_wait(8_000, |p| p.listenings > before_listen).await;
        if !heard {
            continue;
        }
        heard_hits += 1;
        if heard_hits < 3 {
            // Кулдаун слушателя 40 тиков: каждый синк CLIENT_ANGER_LEVEL —
            // это тик 20 (затухание злости), трёх обновлений достаточно,
            // чтобы кулдаун истёк независимо от скорости сервера.
            let target = p.anger_updates + 3;
            let synced = p.pin_wait(60_000, |p| p.anger_updates >= target).await;
            assert!(
                synced,
                "страж не прислал CLIENT_ANGER_LEVEL между установками ({heard_hits})"
            );
        }
    }
    assert_eq!(
        heard_hits, 3,
        "не удалось передать стражу три вибрации: {heard_hits}"
    );
    // Пока идёт рык и ждём синхронизации злости, страж должен оставаться
    // на месте: иначе он доходит до игрока и бьёт ближним боем.
    let roared = p.pin_wait(120_000, |p| p.roar && p.max_anger >= 80).await;
    assert!(roared, "страж не зарычал при злости >= 80");
    assert!(p.tendril, "страж не услышал вибрацию (нет tendril_clicks)");
    assert!(p.listening, "нет звука listening/listening_angry");
    assert!(p.roar, "страж не зарычал при злости >= 80");
    assert!(
        p.max_anger >= 80,
        "CLIENT_ANGER_LEVEL не достиг ANGRY: max={} last={:?}",
        p.max_anger,
        p.anger
    );
    println!("warden anger/vibration/roar ok");

    // Сброс последствий проверки рыка (возможный ближний удар стража и
    // старая тьма) и перевод игрока на башню (Y+10) в 14 блоках по
    // горизонтали от стража в загоне: вне ближнего боя, но в радиусе тьмы
    // (<=20) и sonic boom (<=15 по горизонтали, <=20 по вертикали).
    p.cmd_raw(&format!("tp @s {}.5 {} {}.5", X + 24, Y + 10, Z))
        .await;
    p.cmd_raw(&format!(
        "tp @e[type=minecraft:warden,limit=1] {}.5 {Y} {}.5",
        X + 10,
        Z
    ))
    .await;
    p.pump(150).await;
    p.cmd("effect give @s minecraft:instant_health 1 10 true")
        .await;
    p.cmd("effect clear @s minecraft:darkness").await;
    p.c.confirm_loaded().await.unwrap();
    p.pump(200).await;
    p.damage = false;
    p.darkness = None;
    p.particles = 0;
    p.sound = false;
    p.motion = false;
    p.health = 20.0;
    p.min_health = 20.0;

    // Тьма накладывается в первые 120 тиков, sonic boom — после 200 тиков
    // кулдауна и 34 тиков зарядки. Страж заперт в загоне, игрок на башне,
    // поэтому клиентские паузы не приводят к гибели от ближнего боя.
    let boom_deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    while tokio::time::Instant::now() < boom_deadline {
        p.pump(200).await;
        if p.damage && p.sound && p.particles > 0 {
            break;
        }
        assert!(p.health > 0.0, "игрок погиб до sonic boom");
    }
    let (amplifier, duration) = p.darkness.expect("страж не наложил тьму на игрока рядом");
    assert_eq!(amplifier, 0, "усиление тьмы должно быть 0");
    assert!(
        duration >= 250,
        "длительность тьмы не 260 тиков: {duration}"
    );
    println!("warden darkness ok (duration {duration})");

    assert!(p.damage, "не пришёл damage_event от звукового удара");
    assert!(p.particles > 0, "нет частиц sonic_boom");
    assert!(p.sound, "нет звука entity.warden.sonic_boom");
    assert!(p.motion, "нет отбрасывания игрока");
    // Алмазная броня не должна уменьшать 10 урона sonic boom.
    assert!(
        (p.min_health - 10.0).abs() < 0.01,
        "урон sonic boom не 10 в обход брони: здоровье {}",
        p.min_health
    );
    println!(
        "warden sonic boom ok (health {:.1}, particles {}, sound {}, knockback {})",
        p.min_health, p.particles, p.sound, p.motion
    );
    p.cmd("kill @e[type=minecraft:warden]").await;
    println!("warden_sonic_probe: ok");
}
