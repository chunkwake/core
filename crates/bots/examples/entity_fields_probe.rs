//! Призывает все сущности игры по одной и следит, что клиент ванили не
//! отключился бы: номера и типы полей `set_entity_data` проверяет сам
//! `Client` (`entity_fields`).
//!
//! `entity_fields_probe <addr> <packets.json> <registries.json>`
use chunkwake_bots::{Client, Event, Ids, entity_fields};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::Writer;
use std::collections::BTreeMap;
use std::time::Duration;

/// Сущности, для которых важно непустое состояние: оно идёт отдельными полями.
const SPECIAL: [(&str, &str); 26] = [
    (
        "villager",
        "{VillagerData:{profession:\"minecraft:farmer\",level:3,type:\"minecraft:desert\"}}",
    ),
    ("villager", "{Age:-20000}"),
    (
        "zombie_villager",
        "{VillagerData:{profession:\"minecraft:cleric\",level:2,type:\"minecraft:snow\"},ConversionTime:2000}",
    ),
    ("zombie", "{IsBaby:1b,DrownedConversionTime:300}"),
    (
        "enderman",
        "{carriedBlockState:{Name:\"minecraft:grass_block\",Properties:{snowy:\"false\"}}}",
    ),
    ("sheep", "{Color:5b,Sheared:1b}"),
    ("horse", "{Variant:769,Tame:1b}"),
    ("donkey", "{ChestedHorse:1b,Tame:1b}"),
    ("llama", "{Strength:4,Variant:2,ChestedHorse:1b}"),
    ("fox", "{Type:\"snow\",Sleeping:1b}"),
    ("panda", "{MainGene:\"lazy\",HiddenGene:\"worried\"}"),
    ("shulker", "{AttachFace:2b,Peek:30b,Color:4b}"),
    ("slime", "{Size:3}"),
    ("creeper", "{powered:1b,ignited:0b,Fuse:3000s}"),
    ("tropical_fish", "{Variant:65536}"),
    ("axolotl", "{Variant:3}"),
    ("cat", "{CollarColor:3b,Owner:[I;1,2,3,4]}"),
    ("wolf", "{CollarColor:3b,AngerTime:200}"),
    (
        "minecart",
        "{DisplayState:{Name:\"minecraft:stone\"},DisplayOffset:8}",
    ),
    ("command_block_minecart", "{Command:\"say 1\"}"),
    (
        "armor_stand",
        "{ShowArms:1b,Small:1b,Pose:{Head:[10f,20f,30f]}}",
    ),
    ("item", "{Item:{id:\"minecraft:stone\",count:3}}"),
    ("text_display", "{text:\"проба\",background:255}"),
    ("block_display", "{block_state:{Name:\"minecraft:stone\"}}"),
    ("item_display", "{item:{id:\"minecraft:stone\",count:1}}"),
    (
        "cow",
        "{CustomName:\"Бурёнка\",CustomNameVisible:1b,NoGravity:1b,Silent:1b,Glowing:1b}",
    ),
];

struct Probe {
    c: Client,
    command: i32,
    /// Сколько каких сущностей показал сервер.
    seen: BTreeMap<i32, u32>,
}

impl Probe {
    async fn pump(&mut self, ms: u64) -> Result<(), String> {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(event) = tokio::time::timeout_at(deadline, self.c.next_event()).await {
            if let Event::EntitySpawned { kind, .. } = event?
                && kind >= 0
            {
                *self.seen.entry(kind).or_default() += 1;
            }
        }
        Ok(())
    }

    async fn cmd(&mut self, line: &str, ms: u64) -> Result<(), String> {
        let mut w = Writer::new();
        w.var_int(self.command).string(line);
        self.c.send_raw(&w.buf).await?;
        self.pump(ms).await
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let table = PacketTable::load(a[2].as_ref()).unwrap();
    let command = table
        .id(State::Play, Direction::Serverbound, "chat_command")
        .unwrap();
    let c = Client::connect(
        &a[1],
        "probe",
        Ids::load(&table).unwrap(),
        chunkwake_protocol::PROTOCOL_VERSION,
        chunkwake_protocol::MC_VERSION,
    )
    .await
    .unwrap();
    let mut p = Probe {
        c,
        command,
        seen: BTreeMap::new(),
    };
    p.c.field_errors = Some(Vec::new());
    p.pump(2500).await.unwrap();
    for line in [
        "gamemode creative",
        "gamerule spawn_mobs false",
        "tp @s 0.5 200 0.5",
        "fill -6 199 -6 6 199 6 minecraft:barrier",
        "kill @e[type=!player]",
    ] {
        p.cmd(line, 150).await.unwrap();
    }
    p.pump(1000).await.unwrap();

    let all: Vec<(String, String)> = (0..)
        .map_while(entity_fields::type_name)
        .map(|name| (name.to_owned(), String::from("{}")))
        .chain(
            SPECIAL
                .iter()
                .map(|(name, nbt)| (format!("minecraft:{name}"), (*nbt).to_owned())),
        )
        // Игрока и поплавок командой не призвать; молния и взрывчатка бьют
        // остальных, поэтому живут последними не дольше шага.
        .filter(|(name, _)| {
            !matches!(
                name.as_str(),
                "minecraft:player" | "minecraft:fishing_bobber"
            )
        })
        .collect();
    let mut missing = Vec::new();
    for (name, nbt) in &all {
        let kind = entity_fields::type_id(name).unwrap();
        let before = p.seen.get(&kind).copied().unwrap_or(0);
        if let Err(wrong) = p
            .cmd(&format!("summon {name} 2.5 200 2.5 {nbt}"), 220)
            .await
        {
            panic!("{name} {nbt}: {wrong}");
        }
        if p.seen.get(&kind).copied().unwrap_or(0) == before {
            missing.push(name.as_str());
        }
        if let Err(wrong) = p.cmd("kill @e[type=!player]", 30).await {
            panic!("после {name}: {wrong}");
        }
    }
    println!("summoned {} of {}", all.len() - missing.len(), all.len());
    println!("not shown: {missing:?}");
    p.pump(500).await.unwrap();
    assert!(missing.len() < 12, "сервер показал не всех");
    let mut wrong = p.c.field_errors.take().unwrap();
    wrong.sort();
    wrong.dedup();
    assert!(wrong.is_empty(), "клиент отключился бы: {wrong:#?}");
    println!("entity_fields_probe: ok");
}
