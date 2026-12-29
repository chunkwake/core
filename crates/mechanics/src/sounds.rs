//! Звуки, которые в ванили играет сервер (`Level.playSound`, `levelEvent`):
//! категории и звук установки блока по его типу звука (`SoundType`).

/// `SoundSource`: категория громкости у клиента.
pub const BLOCKS: i32 = 4;
/// `SoundSource.HOSTILE`: звуки монстров.
pub const HOSTILE: i32 = 5;
pub const NEUTRAL: i32 = 6;
pub const PLAYERS: i32 = 7;
/// `SoundSource.AMBIENT`: запуск ракеты, окружение.
pub const AMBIENT: i32 = 8;
/// `SoundSource.RECORDS`: ноты и пластинки (порядковый номер 2; 10 — это `UI`).
pub const RECORDS: i32 = 2;

/// `LevelEvent.PARTICLES_DESTROY_BLOCK`: частицы и звук ломки (клиент берёт звук блока сам).
pub const DESTROY_BLOCK: i32 = 2001;

/// `BlockSoundSet`: громкость, тон и звуки блока.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundSet {
    pub volume: f32,
    pub pitch: f32,
    pub breaking: Option<Box<str>>,
    pub step: Option<Box<str>>,
    pub place: Option<Box<str>>,
    pub hit: Option<Box<str>>,
    pub fall: Option<Box<str>>,
}

impl SoundSet {
    /// Строка `reports/block_traits.csv` без метки `S`: громкость, тон и
    /// звуки ломки, шага, установки, удара и падения (`-` — звука нет).
    pub fn parse(line: &str) -> Option<Self> {
        let mut it = line.split(' ');
        let mut num = || it.next()?.parse::<f32>().ok();
        let (volume, pitch) = (num()?, num()?);
        let mut name = || match it.next()? {
            // `{` — след старого кэша: звук был записан объектом.
            "-" | "{" => Some(None),
            name => Some(Some(Box::from(name))),
        };
        Some(Self {
            volume,
            pitch,
            breaking: name()?,
            step: name()?,
            place: name()?,
            hit: name()?,
            fall: name()?,
        })
    }

    /// `#sounds_wooden`: копыта по такому блоку стучат по дереву. Звук шага
    /// бывает общим с твёрдыми культурами, звук установки — только свой.
    pub fn wooden(&self) -> bool {
        matches!(
            self.place.as_deref(),
            Some(
                "minecraft:block.wood.place"
                    | "minecraft:block.nether_wood.place"
                    | "minecraft:block.stem.place"
                    | "minecraft:block.cherry_wood.place"
                    | "minecraft:block.bamboo_wood.place"
            )
        )
    }
}

/// Открывается ли рукой и каким звуком (`BlockSetType`/`WoodType`): двери, люки,
/// калитки; железные — только сигналом (`None`).
pub fn toggle_sound(block: &str, open: bool) -> Option<String> {
    if block.contains("iron_") {
        return None;
    }
    door_sound(block, open)
}

/// Звук двери, люка или калитки любого типа, в т. ч. железных (открытых сигналом).
pub fn door_sound(block: &str, open: bool) -> Option<String> {
    let path = block.strip_prefix("minecraft:").unwrap_or(block);
    let kind = if path.ends_with("_trapdoor") {
        "trapdoor"
    } else if path.ends_with("_door") {
        "door"
    } else if path.ends_with("_fence_gate") {
        "fence_gate"
    } else {
        return None;
    };
    let set = if path.starts_with("iron_") {
        "iron"
    } else if path.contains("copper") {
        "copper"
    } else if path.starts_with("cherry") {
        "cherry_wood"
    } else if path.starts_with("bamboo") {
        "bamboo_wood"
    } else if path.starts_with("crimson") || path.starts_with("warped") {
        "nether_wood"
    } else if kind == "fence_gate" {
        ""
    } else {
        "wooden"
    };
    let sep = if set.is_empty() { "" } else { "_" };
    let action = if open { "open" } else { "close" };
    Some(format!("minecraft:block.{set}{sep}{kind}.{action}"))
}

/// `LivingEntity.getVoicePitch`.
pub fn pitch_voice(baby: bool) -> f32 {
    let base = if baby { 1.5 } else { 1.0 };
    (rand::random::<f32>() - rand::random::<f32>()) * 0.2 + base
}

/// Бросок снаряда: `0.4 / (random · 0.4 + 0.8)`.
pub fn pitch_throw() -> f32 {
    0.4 / (rand::random::<f32>() * 0.4 + 0.8)
}

/// Ванильный разброс высоты: `random.nextFloat() * 0.1 + 0.9`.
pub fn pitch_09() -> f32 {
    rand::random::<f32>() * 0.1 + 0.9
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_sets_are_read_from_the_report() {
        let set = SoundSet::parse(
            "0.3 1.5 minecraft:block.a.break - minecraft:block.wood.place - minecraft:block.a.fall",
        )
        .unwrap();
        assert_eq!((set.volume, set.pitch), (0.3, 1.5));
        assert_eq!((set.step.as_deref(), set.hit.as_deref()), (None, None));
        assert_eq!(set.fall.as_deref(), Some("minecraft:block.a.fall"));
        assert!(set.wooden());
        assert_eq!(SoundSet::parse("1.0 1.0 a b c d"), None);
    }

    #[test]
    fn doors_sound_by_their_wood() {
        assert_eq!(
            toggle_sound("minecraft:oak_door", true).as_deref(),
            Some("minecraft:block.wooden_door.open")
        );
        assert_eq!(
            toggle_sound("minecraft:oak_fence_gate", false).as_deref(),
            Some("minecraft:block.fence_gate.close")
        );
        assert_eq!(
            toggle_sound("minecraft:waxed_oxidized_copper_trapdoor", true).as_deref(),
            Some("minecraft:block.copper_trapdoor.open")
        );
        assert_eq!(toggle_sound("minecraft:iron_door", true), None);
    }
}
