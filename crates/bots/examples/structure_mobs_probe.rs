//! Живая проба мобов структур: `/place structure <id> 0 64 0` и `add_entity`
//! пакеты о появлении сущностей. `structure_mobs_probe <addr> <packets.json> <structure>...`
use chunkwake_bots::{Client, Event, Ids};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use std::collections::HashMap;
use std::time::{Duration, Instant};

struct Probe {
    c: Client,
    sb_command: i32,
    names: HashMap<i32, String>,
    spawned: Vec<(String, [f64; 3])>,
}

impl Probe {
    async fn send_command(&mut self, line: &str) {
        let mut w = Writer::new();
        w.var_int(self.sb_command).string(line);
        self.c.send_raw(&w.buf).await.unwrap();
    }

    async fn pump(&mut self, ms: u64) {
        let deadline = Instant::now() + Duration::from_millis(ms);
        while let Ok(Ok(ev)) = tokio::time::timeout_at(deadline.into(), self.c.next_event()).await {
            if let Event::EntitySpawned {
                entity_id: _,
                kind,
                pos,
            } = ev
            {
                let name = self
                    .names
                    .get(&kind)
                    .cloned()
                    .unwrap_or_else(|| format!("kind#{kind}"));
                self.spawned.push((name, pos));
            }
        }
    }

    async fn command(&mut self, line: &str, ms: u64) {
        self.send_command(line).await;
        self.pump(ms).await;
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let ids = Ids::load(&table).unwrap();
    let sb_command = table
        .id(State::Play, Direction::Serverbound, "chat_command")
        .unwrap();
    let reg_path = std::path::Path::new(&a[2]).with_file_name("registries.json");
    let reg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(reg_path).unwrap()).unwrap();
    let mut names = HashMap::new();
    if let Some(obj) = reg["minecraft:entity_type"]["entries"].as_object() {
        for (name, v) in obj {
            if let Some(id) = v["protocol_id"].as_i64() {
                names.insert(id as i32, name.clone());
            }
        }
    }
    let mut cases = Vec::new();
    let mut observe = false;
    let mut keep = false;
    for raw in &a[3..] {
        match raw.as_str() {
            "--observe" => observe = true,
            "--keep" => keep = true,
            _ => cases.push(raw.as_str()),
        }
    }
    let bot_name = std::env::var("PROBE_NAME").unwrap_or_else(|_| "Ada".into());
    let c = Client::connect(
        &a[1],
        &bot_name,
        ids,
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let mut p = Probe {
        c,
        sb_command,
        names,
        spawned: Vec::new(),
    };
    loop {
        if let Event::Position(_) = p.c.next_event().await.unwrap() {
            break;
        }
    }
    p.pump(1200).await;
    if observe {
        p.pump(3500).await;
        let mut counts: HashMap<String, usize> = HashMap::new();
        for (name, _) in &p.spawned {
            *counts.entry(name.clone()).or_default() += 1;
        }
        let mut list: Vec<String> = counts
            .iter()
            .map(|(name, n)| format!("{name}={n}"))
            .collect();
        list.sort();
        println!("OBSERVE total={} [{}]", p.spawned.len(), list.join(", "));
        p.command("stop", 200).await;
        return;
    }
    for raw in cases {
        let (structure, x, z) = match raw.split_once('@') {
            Some((name, at)) => {
                let (x, z) = at.split_once(',').unwrap_or((at, "0"));
                (
                    name,
                    x.parse::<i32>().unwrap_or(0),
                    z.parse::<i32>().unwrap_or(0),
                )
            }
            None => (raw, 0, 0),
        };
        if !keep {
            p.command("kill @e[type=!minecraft:player]", 500).await;
        }
        p.spawned.clear();
        let msg = format!("place structure {structure} {x} 64 {z}");
        p.send_command(&msg).await;
        p.pump(2500).await;
        let mut counts: HashMap<String, usize> = HashMap::new();
        for (name, _) in &p.spawned {
            *counts.entry(name.clone()).or_default() += 1;
        }
        let mut list: Vec<String> = counts
            .iter()
            .map(|(name, n)| format!("{name}={n}"))
            .collect();
        list.sort();
        println!(
            "CASE {structure} total={} [{}]",
            p.spawned.len(),
            list.join(", ")
        );
        for (name, pos) in p.spawned.iter().take(6) {
            println!("  {name} {:.2} {:.2} {:.2}", pos[0], pos[1], pos[2]);
        }
    }
    p.command("stop", 200).await;
}
