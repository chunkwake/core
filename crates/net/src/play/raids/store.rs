//! `data/minecraft/raids.dat` каждого мира (`Raids.CODEC`): рейды переживают
//! перезапуск, а разбойники находят свой по `RaidId`.

use super::*;
use chunkwake_world::nbt::{Compound, Tag, read_gzip_file, write_gzip_file};

fn path(world_dir: &std::path::Path, dim: Dimension) -> std::path::PathBuf {
    let key = dim.key();
    let (space, name) = key.split_once(':').unwrap_or(("minecraft", key));
    world_dir
        .join("dimensions")
        .join(space)
        .join(name)
        .join("data/minecraft/raids.dat")
}

#[chunkwake_units::own_unit]
impl Raid {
    fn to_nbt(&self) -> Compound {
        let status = match self.status {
            Status::Ongoing => "ongoing",
            Status::Victory => "victory",
            Status::Loss => "loss",
            Status::Stopped => "stopped",
        };
        let heroes = self
            .heroes
            .iter()
            .map(|u| {
                let v = u.as_u128();
                Tag::IntArray((0..4).map(|i| (v >> (96 - 32 * i)) as i32).collect())
            })
            .collect();
        Compound::from([
            ("id".into(), Tag::Int(self.id)),
            ("started".into(), Tag::Byte(self.started.into())),
            ("active".into(), Tag::Byte(self.active.into())),
            ("ticks_active".into(), Tag::Long(self.ticks)),
            ("raid_omen_level".into(), Tag::Int(self.omen_level)),
            ("groups_spawned".into(), Tag::Int(self.groups)),
            ("cooldown_ticks".into(), Tag::Int(self.cooldown)),
            ("post_raid_ticks".into(), Tag::Int(self.post_raid)),
            ("total_health".into(), Tag::Float(self.total_health)),
            ("group_count".into(), Tag::Int(self.num_groups)),
            ("status".into(), Tag::String(status.into())),
            ("center".into(), Tag::IntArray(self.center.to_vec())),
            ("heroes_of_the_village".into(), Tag::List(heroes)),
        ])
    }

    fn from_nbt(tag: &Compound, dim: Dimension, packet: i32) -> Option<Self> {
        let int = |key: &str| match tag.get(key)? {
            Tag::Int(v) => Some(*v),
            _ => None,
        };
        let flag = |key: &str| matches!(tag.get(key), Some(Tag::Byte(v)) if *v != 0);
        let Some(Tag::IntArray(center)) = tag.get("center") else {
            return None;
        };
        let center = <[i32; 3]>::try_from(center.as_slice()).ok()?;
        let mut raid = Raid::new(int("id")?, dim, center, int("group_count")?, packet);
        raid.started = flag("started");
        raid.active = flag("active");
        raid.ticks = match tag.get("ticks_active") {
            Some(Tag::Long(v)) => *v,
            _ => return None,
        };
        raid.omen_level = int("raid_omen_level")?;
        raid.groups = int("groups_spawned")?;
        raid.cooldown = int("cooldown_ticks")?;
        raid.post_raid = int("post_raid_ticks")?;
        raid.total_health = match tag.get("total_health") {
            Some(Tag::Float(v)) => *v,
            _ => return None,
        };
        raid.status = match tag.get("status") {
            Some(Tag::String(s)) => match s.as_str() {
                "ongoing" => Status::Ongoing,
                "victory" => Status::Victory,
                "loss" => Status::Loss,
                "stopped" => Status::Stopped,
                _ => return None,
            },
            _ => return None,
        };
        if let Some(Tag::List(heroes)) = tag.get("heroes_of_the_village") {
            for hero in heroes {
                if let Tag::IntArray(v) = hero
                    && v.len() == 4
                {
                    raid.heroes.insert(Uuid::from_u128(
                        v.iter().fold(0, |all, &n| all << 32 | u128::from(n as u32)),
                    ));
                }
            }
        }
        raid.restored = true;
        Some(raid)
    }
}

pub(super) fn raids_nbt<'a>(
    raids: impl Iterator<Item = &'a Raid>,
    clock: RaidClock,
    data_version: i32,
) -> Compound {
    let list: Vec<Tag> = raids.map(|r| Tag::Compound(r.to_nbt())).collect();
    let mut data = Compound::from([
        ("next_id".into(), Tag::Int(clock.next_id)),
        ("tick".into(), Tag::Int(clock.tick)),
    ]);
    if !list.is_empty() {
        data.insert("raids".into(), Tag::List(list));
    }
    Compound::from([
        ("data".into(), Tag::Compound(data)),
        ("DataVersion".into(), Tag::Int(data_version)),
    ])
}

pub(super) fn parse_raids(root: &Compound, dim: Dimension, packet: i32) -> (Vec<Raid>, RaidClock) {
    let mut clock = RaidClock::default();
    let mut raids = Vec::new();
    if let Some(Tag::Compound(data)) = root.get("data") {
        if let Some(Tag::Int(id)) = data.get("next_id") {
            clock.next_id = *id;
        }
        if let Some(Tag::Int(tick)) = data.get("tick") {
            clock.tick = *tick;
        }
        if let Some(Tag::List(list)) = data.get("raids") {
            for item in list {
                if let Tag::Compound(tag) = item {
                    raids.extend(Raid::from_nbt(tag, dim, packet));
                }
            }
        }
    }
    (raids, clock)
}

#[own_unit]
impl PlayPlan {
    pub(in crate::play) fn load_raids(&self, world_dir: &std::path::Path) {
        for &dim in self.dims.keys() {
            let file = path(world_dir, dim);
            match read_gzip_file(&file) {
                Ok(Some(root)) => {
                    let (raids, clock) = parse_raids(&root, dim, self.ids.boss_event);
                    self.raid_clocks.lock().unwrap().insert(dim, clock);
                    self.raids.lock().unwrap().extend(raids);
                }
                Ok(None) => {}
                Err(error) => tracing::warn!("raids {}: {error}", file.display()),
            }
        }
    }

    /// Записать рейды миров, где они были хоть раз.
    pub fn save_raids(&self, data_version: i32) -> Result<(), String> {
        let Some(dir) = self.world_dir.as_deref() else {
            return Ok(());
        };
        let clocks = self.raid_clocks.lock().unwrap().clone();
        for (dim, clock) in clocks {
            let root = {
                let raids = self.raids.lock().unwrap();
                raids_nbt(raids.iter().filter(|r| r.dim == dim), clock, data_version)
            };
            let file = path(dir, dim);
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            write_gzip_file(&file, &root)?;
        }
        Ok(())
    }
}
