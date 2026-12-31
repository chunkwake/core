//! Живая проба редакторов блоков: `set_jigsaw_block`, `set_test_block`,
//! `set_structure_block` (данные, сохранение/загрузка/скан) и открытие
//! редактора по ПКМ (`use_item_on` → `block_entity_data`).
//!
//! `block_editors_probe <addr> <packets.json>`

use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::play::{pack_block_pos, unpack_block_pos};
use chunkwake_protocol::{Reader, Writer};
use std::time::Duration;

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

struct Probe {
    c: Client,
    sb_command: i32,
    sb_use_item_on: i32,
    sb_set_jigsaw_block: i32,
    sb_jigsaw_generate: i32,
    sb_set_structure_block: i32,
    sb_set_test_block: i32,
    sb_test_instance_action: i32,
    block_update: i32,
    section_blocks_update: i32,
    be_data: i32,
    test_status: i32,
    system_chat: i32,
    player_chat: i32,
    sequence: i32,
}

impl Probe {
    fn packet(&self, id: i32) -> Writer {
        let mut w = Writer::new();
        w.var_int(id);
        w
    }

    async fn send(&mut self, w: &Writer) {
        self.c.send_raw(&w.buf).await.unwrap();
    }

    async fn pump(&mut self, ms: u64) -> Vec<(i32, Vec<u8>)> {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        loop {
            match tokio::time::timeout_at(deadline, self.c.next_event()).await {
                Ok(Ok(_)) => {}
                Ok(Err(error)) => panic!("connection closed: {error}"),
                Err(_) => break,
            }
        }
        std::mem::take(&mut self.c.captured_by)
    }

    async fn command_no_wait(&mut self, line: &str) {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.send(&w).await;
    }

    async fn wait_transcript(&mut self, needle: &str, ms: u64) -> (bool, Vec<(i32, Vec<u8>)>) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        let mut collected = Vec::new();
        loop {
            let left = deadline
                .saturating_duration_since(tokio::time::Instant::now())
                .as_millis() as u64;
            if left == 0 {
                break;
            }
            let mut chunk = self.pump(left.min(150)).await;
            collected.append(&mut chunk);
            if self.transcript(&collected, needle) {
                return (true, collected);
            }
        }
        (false, collected)
    }

    async fn cmd(&mut self, line: &str) -> Vec<(i32, Vec<u8>)> {
        let mut w = self.packet(self.sb_command);
        w.string(line);
        self.send(&w).await;
        self.pump(250).await
    }

    async fn use_block(&mut self, pos: [i32; 3]) -> Vec<(i32, Vec<u8>)> {
        // Встаём на сам блок, чтобы попасть в дальность взаимодействия.
        let line = format!("tp @s {} {} {} 0 0", pos[0], pos[1] + 1, pos[2]);
        self.cmd(&line).await;
        self.c.captured_by.clear();
        self.sequence += 1;
        let mut w = self.packet(self.sb_use_item_on);
        w.var_int(0)
            .i64(pack_block_pos(pos))
            .var_int(1)
            .f32(0.5)
            .f32(0.5)
            .f32(0.5)
            .u8(0)
            .u8(0)
            .var_int(self.sequence);
        self.send(&w).await;
        self.pump(350).await
    }

    fn be_for(packets: &[(i32, Vec<u8>)], id: i32, pos: [i32; 3]) -> Option<Vec<u8>> {
        packets.iter().find_map(|(pid, body)| {
            if *pid != id {
                return None;
            }
            let mut r = Reader::new(body);
            let p = unpack_block_pos(r.i64().ok()?);
            let _kind = r.var_int().ok()?;
            (p == pos).then(|| r.remaining().to_vec())
        })
    }

    fn any_contains(packets: &[(i32, Vec<u8>)], ids: &[i32], needle: &str) -> bool {
        packets
            .iter()
            .filter(|(id, _)| ids.contains(id))
            .any(|(_, body)| contains(body, needle.as_bytes()))
    }

    fn transcript(&self, packets: &[(i32, Vec<u8>)], needle: &str) -> bool {
        Self::any_contains(packets, &[self.system_chat, self.player_chat], needle)
    }

    fn structure_packet(
        &self,
        pos: [i32; 3],
        update_type: i32,
        mode: i32,
        name: &str,
        size: [i8; 3],
    ) -> Writer {
        let mut w = self.packet(self.sb_set_structure_block);
        w.i64(pack_block_pos(pos))
            .var_int(update_type)
            .var_int(mode)
            .string(name)
            .u8(1)
            .u8(0)
            .u8(0)
            .u8(size[0] as u8)
            .u8(size[1] as u8)
            .u8(size[2] as u8)
            .var_int(0)
            .var_int(0)
            .string("meta")
            .f32(1.0)
            .var_long(0)
            .u8(1 | 4);
        w
    }

    #[allow(clippy::too_many_arguments)]
    fn test_instance_packet(
        &self,
        pos: [i32; 3],
        action: i32,
        test: Option<&str>,
        size: [i32; 3],
        rotation: i32,
        ignore_entities: bool,
        status: i32,
    ) -> Writer {
        let mut w = self.packet(self.sb_test_instance_action);
        w.i64(pack_block_pos(pos)).var_int(action);
        match test {
            Some(id) => w.bool(true).string(id),
            None => w.bool(false),
        };
        w.var_int(size[0])
            .var_int(size[1])
            .var_int(size[2])
            .var_int(rotation)
            .bool(ignore_entities)
            .var_int(status)
            .bool(false);
        w
    }

    fn parse_status(body: &[u8]) -> Option<(serde_json::Value, Option<[i32; 3]>)> {
        let mut r = Reader::new(body);
        let component = chunkwake_protocol::text::read_component(&mut r).ok()?;
        let has_size = r.bool().ok()?;
        let size = if has_size {
            Some([r.var_int().ok()?, r.var_int().ok()?, r.var_int().ok()?])
        } else {
            None
        };
        Some((component, size))
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: block_editors_probe <addr> <packets.json>");
        std::process::exit(2);
    }
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb = |name| table.id(State::Play, Direction::Serverbound, name).unwrap();
    let cb = |name| table.id(State::Play, Direction::Clientbound, name).unwrap();
    let be_data = cb("block_entity_data");
    let system_chat = cb("system_chat");
    let player_chat = cb("player_chat");
    let block_update = cb("block_update");
    let section_blocks_update = cb("section_blocks_update");
    let test_status = cb("test_instance_block_status");

    let mut c = Client::connect(
        &a[1],
        "Ada",
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    c.capture_also = vec![
        be_data,
        system_chat,
        player_chat,
        block_update,
        section_blocks_update,
        test_status,
    ];
    loop {
        if let Event::Position(_) = c.next_event().await.unwrap() {
            break;
        }
    }
    let mut p = Probe {
        c,
        sb_command: sb("chat_command"),
        sb_use_item_on: sb("use_item_on"),
        sb_set_jigsaw_block: sb("set_jigsaw_block"),
        sb_jigsaw_generate: sb("jigsaw_generate"),
        sb_set_structure_block: sb("set_structure_block"),
        sb_set_test_block: sb("set_test_block"),
        sb_test_instance_action: sb("test_instance_block_action"),
        block_update,
        section_blocks_update,
        be_data,
        test_status,
        system_chat,
        player_chat,
        sequence: 0,
    };
    p.pump(300).await;
    p.cmd("gamemode creative @s").await;

    let mut bad = 0usize;

    // --- блок-загадка ---
    let jig_pos = [8, 70, 8];
    p.cmd("setblock 8 70 8 minecraft:jigsaw[orientation=north_up]")
        .await;
    let mut w = p.packet(p.sb_set_jigsaw_block);
    w.i64(pack_block_pos(jig_pos))
        .string("minecraft:building")
        .string("minecraft:corner")
        .string("minecraft:empty")
        .string("minecraft:oak_planks")
        .string("rollable")
        .var_int(5)
        .var_int(9);
    p.send(&w).await;
    let packets = p.pump(350).await;
    let jig_ok = Probe::be_for(&packets, p.be_data, jig_pos).is_some_and(|nbt| {
        contains(&nbt, b"minecraft:building")
            && contains(&nbt, b"minecraft:corner")
            && contains(&nbt, b"oak_planks")
            && contains(&nbt, b"rollable")
    });
    let opened = p.use_block(jig_pos).await;
    let jig_open = Probe::be_for(&opened, p.be_data, jig_pos)
        .is_some_and(|nbt| contains(&nbt, b"minecraft:building"));
    if !(jig_ok && jig_open) {
        eprintln!("jigsaw update={jig_ok} open={jig_open}");
        bad += 1;
    }

    // --- тестовый блок ---
    let test_pos = [10, 70, 8];
    p.cmd("setblock 10 70 8 minecraft:test_block").await;
    let mut w = p.packet(p.sb_set_test_block);
    w.i64(pack_block_pos(test_pos))
        .var_int(3)
        .string("probe message");
    p.send(&w).await;
    let packets = p.pump(350).await;
    let test_ok = Probe::be_for(&packets, p.be_data, test_pos)
        .is_some_and(|nbt| contains(&nbt, b"accept") && contains(&nbt, b"probe message"));
    let mode_cmd = p
        .cmd("execute if block 10 70 8 minecraft:test_block[mode=accept] run tellraw @s \"PROBE_TEST_MODE\"")
        .await;
    let test_mode = p.transcript(&mode_cmd, "PROBE_TEST_MODE");
    let opened = p.use_block(test_pos).await;
    let test_open = Probe::be_for(&opened, p.be_data, test_pos)
        .is_some_and(|nbt| contains(&nbt, b"probe message"));
    if !(test_ok && test_mode && test_open) {
        eprintln!("test_block update={test_ok} mode={test_mode} open={test_open}");
        bad += 1;
    }

    // Блок управления стоит на (11,70,8), смещение (1,0,0) — область
    // 2×2×2 начинается с (12,70,8) и сам контроллер не задевает.
    let st_pos = [11, 70, 8];
    p.cmd("setblock 11 70 8 minecraft:structure_block[mode=save]")
        .await;
    p.cmd("setblock 12 70 8 minecraft:stone").await;
    p.cmd("setblock 13 70 8 minecraft:oak_planks").await;
    let save_pkt = p.structure_packet(st_pos, 0, 0, "minecraft:probe", [2, 2, 2]);
    p.send(&save_pkt).await;
    let packets = p.pump(350).await;
    let st_fields = Probe::be_for(&packets, p.be_data, st_pos)
        .is_some_and(|nbt| contains(&nbt, b"minecraft:probe") && contains(&nbt, b"meta"));
    let save_pkt = p.structure_packet(st_pos, 1, 0, "minecraft:probe", [2, 2, 2]);
    p.send(&save_pkt).await;
    let packets = p.pump(500).await;
    let saved = p.transcript(&packets, "structure_block.save_success");
    p.cmd("setblock 12 70 8 minecraft:air").await;
    p.cmd("setblock 13 70 8 minecraft:air").await;
    let load_pkt = p.structure_packet(st_pos, 2, 1, "minecraft:probe", [2, 2, 2]);
    p.send(&load_pkt).await;
    let packets = p.pump(600).await;
    let loaded = p.transcript(&packets, "structure_block.load_success");
    let restored = p
        .cmd("execute if block 12 70 8 minecraft:stone run tellraw @s \"PROBE_STONE_BACK\"")
        .await;
    let restored = p.transcript(&restored, "PROBE_STONE_BACK");
    let mismatch = p.structure_packet(st_pos, 2, 1, "minecraft:probe", [3, 3, 3]);
    p.send(&mismatch).await;
    let packets = p.pump(400).await;
    let prepare = p.transcript(&packets, "structure_block.load_prepare");
    let mismatch = p.structure_packet(st_pos, 2, 1, "minecraft:not_there", [2, 2, 2]);
    p.send(&mismatch).await;
    let packets = p.pump(400).await;
    let missing = p.transcript(&packets, "structure_block.load_not_found");
    let opened = p.use_block(st_pos).await;
    let st_open = Probe::be_for(&opened, p.be_data, st_pos)
        .is_some_and(|nbt| contains(&nbt, b"sizeX") && contains(&nbt, b"showboundingbox"));
    if !(st_fields && saved && loaded && restored && prepare && missing && st_open) {
        eprintln!(
            "structure fields={st_fields} saved={saved} loaded={loaded} restored={restored} prepare={prepare} missing={missing} open={st_open}"
        );
        bad += 1;
    }

    // --- блок структур: скан углов ---
    let scan_pos = [21, 70, 8];
    p.cmd("setblock 20 70 8 minecraft:structure_block[mode=corner]")
        .await;
    p.cmd("setblock 23 72 10 minecraft:structure_block[mode=corner]")
        .await;
    p.cmd("setblock 21 70 8 minecraft:structure_block[mode=save]")
        .await;
    for (pos, ty, mode) in [([20, 70, 8], 0, 2), ([23, 72, 10], 0, 2), (scan_pos, 0, 0)] {
        let w = p.structure_packet(pos, ty, mode, "minecraft:scanprobe", [1, 1, 1]);
        p.send(&w).await;
        p.pump(150).await;
    }
    let w = p.structure_packet(scan_pos, 3, 0, "minecraft:scanprobe", [1, 1, 1]);
    p.send(&w).await;
    let packets = p.pump(450).await;
    let scanned = p.transcript(&packets, "structure_block.size_success");
    if !scanned {
        eprintln!("structure scan=false");
        bad += 1;
    }

    // --- генерация jigsaw: keepJigsaws ---
    let mut generated_ok = true;
    for (pos, keep) in [([-24, 70, -24], true), ([24, 70, 24], false)] {
        p.cmd(&format!(
            "setblock {} 70 {} minecraft:jigsaw[orientation=north_up]",
            pos[0], pos[2]
        ))
        .await;
        let mut w = p.packet(p.sb_set_jigsaw_block);
        w.i64(pack_block_pos(pos))
            .string("minecraft:building")
            .string("minecraft:city_anchor")
            .string("minecraft:ancient_city/city_center")
            .string("minecraft:air")
            .string("rollable")
            .var_int(0)
            .var_int(0);
        p.send(&w).await;
        let setup = p.pump(250).await;
        let fields_ok = Probe::be_for(&setup, p.be_data, pos).is_some_and(|nbt| {
            contains(&nbt, b"ancient_city/city_center") && contains(&nbt, b"city_anchor")
        });
        p.c.captured_by.clear();
        let mut w = p.packet(p.sb_jigsaw_generate);
        w.i64(pack_block_pos(pos)).var_int(0).bool(keep);
        p.send(&w).await;
        let at = [pos[0], 70, pos[2] - 1];
        let line = if keep {
            format!(
                "execute if block {} 70 {} minecraft:jigsaw run tellraw @s \"PROBE_KEEP_TRUE\"",
                at[0], at[2]
            )
        } else {
            format!(
                "execute unless block {} 70 {} minecraft:jigsaw run tellraw @s \"PROBE_KEEP_FALSE\"",
                at[0], at[2]
            )
        };
        p.command_no_wait(&line).await;
        let needle = if keep {
            "PROBE_KEEP_TRUE"
        } else {
            "PROBE_KEEP_FALSE"
        };
        let (ok, packets) = p.wait_transcript(needle, 5000).await;
        let updates = packets
            .iter()
            .any(|(id, _)| *id == p.block_update || *id == p.section_blocks_update);
        if !fields_ok || !ok || (!keep && !updates) {
            eprintln!("jigsaw_generate keep={keep} fields={fields_ok} ok={ok} updates={updates}");
            generated_ok = false;
        }
    }
    if !generated_ok {
        bad += 1;
    }

    // --- блок тестовых экземпляров ---
    let ti_pos = [14, 70, 8];
    p.cmd("setblock 14 70 8 minecraft:test_instance_block")
        .await;
    let check_status =
        |packets: &[(i32, Vec<u8>)], id: i32| -> Option<(String, Option<[i32; 3]>)> {
            packets.iter().find_map(|(pid, body)| {
                (*pid == id)
                    .then(|| Probe::parse_status(body))
                    .flatten()
                    .map(|(c, s)| (c.to_string(), s))
            })
        };
    p.c.captured_by.clear();
    let w = p.test_instance_packet(
        ti_pos,
        1,
        Some("minecraft:always_pass"),
        [1, 1, 1],
        0,
        false,
        0,
    );
    p.send(&w).await;
    let packets = p.pump(500).await;
    let query = check_status(&packets, p.test_status).is_some_and(|(text, _)| {
        text.contains("test_instance.description.type")
            && text.contains("test_instance.type.function")
            && text.contains("minecraft:always_pass")
    });
    p.c.captured_by.clear();
    let w = p.test_instance_packet(
        ti_pos,
        1,
        Some("minecraft:no_such_test"),
        [1, 1, 1],
        0,
        false,
        0,
    );
    p.send(&w).await;
    let packets = p.pump(400).await;
    let query_missing = check_status(&packets, p.test_status)
        .is_some_and(|(text, _)| text.contains("test_instance.description.no_test"));
    p.c.captured_by.clear();
    let w = p.test_instance_packet(
        ti_pos,
        0,
        Some("minecraft:always_pass"),
        [1, 1, 1],
        0,
        false,
        0,
    );
    p.send(&w).await;
    let packets = p.pump(400).await;
    let init = check_status(&packets, p.test_status).is_some_and(|(text, size)| {
        size.is_none()
            && text.contains("test_instance.description.type")
            && text.contains("test_instance.type.function")
    });
    p.c.captured_by.clear();
    let w = p.test_instance_packet(
        ti_pos,
        2,
        Some("minecraft:always_pass"),
        [2, 3, 4],
        1,
        true,
        0,
    );
    p.send(&w).await;
    let packets = p.pump(500).await;
    let set = Probe::be_for(&packets, p.be_data, ti_pos).is_some_and(|nbt| {
        contains(&nbt, b"minecraft:always_pass") && contains(&nbt, b"ignore_entities")
    });
    let opened = p.use_block(ti_pos).await;
    let open = Probe::be_for(&opened, p.be_data, ti_pos)
        .is_some_and(|nbt| contains(&nbt, b"minecraft:always_pass"));
    p.c.captured_by.clear();
    let w = p.test_instance_packet(
        ti_pos,
        3,
        Some("minecraft:always_pass"),
        [2, 3, 4],
        1,
        true,
        0,
    );
    p.send(&w).await;
    let packets = p.pump(700).await;
    let reset = p.transcript(&packets, "test_instance_block.reset_success");
    p.c.captured_by.clear();
    let w = p.test_instance_packet(
        ti_pos,
        6,
        Some("minecraft:always_pass"),
        [2, 3, 4],
        1,
        true,
        0,
    );
    p.send(&w).await;
    let packets = p.pump(800).await;
    let run = p.transcript(&packets, "test_instance_block.starting");
    p.c.captured_by.clear();
    let w = p.test_instance_packet(
        ti_pos,
        6,
        Some("minecraft:no_such_test"),
        [2, 3, 4],
        1,
        false,
        0,
    );
    p.send(&w).await;
    let packets = p.pump(400).await;
    let run_missing = p.transcript(&packets, "test_instance_block.error.no_test");
    p.c.captured_by.clear();
    let w = p.test_instance_packet(
        ti_pos,
        4,
        Some("minecraft:always_pass"),
        [2, 3, 4],
        1,
        false,
        0,
    );
    p.send(&w).await;
    let packets = p.pump(600).await;
    let saved = !p.transcript(&packets, "test_instance_block.error.unable_to_save");
    p.c.captured_by.clear();
    let w = p.test_instance_packet(
        ti_pos,
        5,
        Some("minecraft:always_pass"),
        [2, 3, 4],
        1,
        false,
        0,
    );
    p.send(&w).await;
    let packets = p.pump(600).await;
    let exported = p.transcript(&packets, "Test structure exporting is disabled");
    if !(query
        && query_missing
        && init
        && set
        && open
        && reset
        && run
        && run_missing
        && saved
        && exported)
    {
        eprintln!(
            "test_instance query={query} missing={query_missing} init={init} set={set} open={open} reset={reset} run={run} run_missing={run_missing} saved={saved} export={exported}"
        );
        bad += 1;
    }

    println!(
        "BLOCK_EDITORS_PROBE jigsaw={jig_ok}/{jig_open} test={test_ok}/{test_mode}/{test_open} structure={st_fields}/{saved}/{loaded}/{restored}/{prepare}/{missing}/{st_open} scan={scanned} gen={generated_ok} instance={query}/{query_missing}/{init}/{set}/{open}/{reset}/{run}/{run_missing}/{saved}/{exported} bad={bad}"
    );
    if bad > 0 {
        std::process::exit(1);
    }
}
