//! Предметы над особыми блоками — общее для игрока и раздатчика:
//! мёд и соты из полного улья (`BeehiveBlock.useItemOn`, `dropHoneycomb`,
//! `resetHoneyLevel`), заряд якоря возрождения светокаменем
//! (`RespawnAnchorBlock.charge`), бутылка воды по земле — грязь
//! (`PotionItem.useOn`).

use super::*;

/// `BeehiveBlock.MAX_HONEY_LEVELS`.
const HONEY_FULL: &str = "5";
/// `RespawnAnchorBlock.MAX_CHARGES`.
const ANCHOR_MAX: u8 = 4;
const ANCHOR: &str = "minecraft:respawn_anchor";

/// `BeehiveBlockEntity`: число жильцов в `bees` (26.3) или старом `Bees`,
/// не больше трёх (`isFull`).
fn hive_occupants(nbt: &Compound) -> usize {
    nbt.get("bees")
        .or_else(|| nbt.get("Bees"))
        .and_then(Tag::as_list)
        .map_or(0, |l| l.len().min(3))
}

/// `CampfireBlock.isLitCampfire`: костёр/душевой костёр и `lit` не `false`.
fn is_lit_campfire(name: &str, lit: Option<&str>) -> bool {
    matches!(name, "minecraft:campfire" | "minecraft:soul_campfire") && lit != Some("false")
}

#[own_unit]
impl PlayPlan {
    /// Полный улей или гнездо (`BlockTags.BEEHIVES`, `honey_level` 5).
    pub(super) fn full_hive(&self, pos: [i32; 3]) -> Option<u32> {
        let s = self.block(pos)?;
        let hives = self.survival.block_tags.get("minecraft:beehives")?;
        (hives.contains(self.state_name(s))
            && self.survival.placement.prop(s, "honey_level") == Some(HONEY_FULL))
        .then_some(s)
    }

    /// `BeehiveBlock.resetHoneyLevel`: `setBlockAndUpdate` с `honey_level` 0.
    fn reset_honey(&self, pos: [i32; 3], s: u32) {
        if let Some(empty) = self.survival.placement.with_prop(s, "honey_level", "0") {
            self.set_block(pos, empty);
            self.wake_near(pos);
        }
    }

    /// Улей или гнездо (`BlockTags.BEEHIVES`).
    fn is_hive(&self, s: u32) -> bool {
        self.survival
            .block_tags
            .get("minecraft:beehives")
            .is_some_and(|h| h.contains(self.state_name(s)))
    }

    /// `BeehiveBlockEntity`: жильцы в `bees` (26.3) или старом `Bees`.
    fn hive_bee_count(&self, pos: [i32; 3]) -> usize {
        let Some(be) = self.block_entity(pos) else {
            return 0;
        };
        hive_occupants(&be.nbt)
    }

    /// `CampfireBlock.isSmokeyPos`: горящий костёр на 1..=5 блоков ниже.
    pub(super) fn smoked_hive(&self, pos: [i32; 3]) -> bool {
        (1..=5).any(|i| {
            let p = [pos[0], pos[1] - i, pos[2]];
            let Some(s) = self.block(p) else {
                return false;
            };
            is_lit_campfire(self.state_name(s), self.survival.placement.prop(s, "lit"))
        })
    }

    /// `BeehiveBlockEntity.emptyAllLivingFromHive` при поломке, ножницах или
    /// бутылке: выпускает до трёх пчёл; дым костра под ульем не злит их.
    pub(super) fn release_hive_bees(&self, pos: [i32; 3], old: u32, player: Option<Uuid>) -> usize {
        if !self.is_hive(old) {
            return 0;
        }
        let count = self.hive_bee_count(pos);
        if count == 0 {
            return 0;
        }
        let smoked = self.smoked_hive(pos);
        let target = player.and_then(|u| self.player_at(u).map(|_| u.as_u128()));
        for _ in 0..count {
            let at = [
                pos[0] as f64 + 0.5 + rand::random::<f64>() * 0.5 - 0.25,
                pos[1] as f64 + 0.5 + rand::random::<f64>() * 0.5 - 0.25,
                pos[2] as f64 + 0.5 + rand::random::<f64>() * 0.5 - 0.25,
            ];
            self.spawn_mob_with(
                crate::mobs::Species::Bee,
                at,
                rand::random::<f32>() * 360.0,
                false,
                None,
                |m| {
                    m.persistent = false;
                    m.hive_pos = Some(pos);
                    m.anger_time = if smoked { 0 } else { 400 };
                    m.target = if smoked { None } else { target };
                },
            );
        }
        if let Some(mut be) = self.block_entity(pos) {
            let had = be.nbt.remove("bees").is_some() || be.nbt.remove("Bees").is_some();
            if had {
                self.set_block_entity(pos, Some(be));
            }
        }
        // `BeehiveBlock.angerNearbyBees`: уже вылетевшие пчёлы в 8×6×8.
        if !smoked && let Some(uuid) = player {
            let player_pos = self.player_at(uuid).map(|(p, _, _)| p);
            if let Some(pp) = player_pos {
                let mut mobs = self.sim().mobs.lock().unwrap();
                for e in mobs.values_mut() {
                    if e.mob.species != crate::mobs::Species::Bee || e.mob.target.is_some() {
                        continue;
                    }
                    let dx = e.mob.pos[0] - pp[0];
                    let dy = e.mob.pos[1] - pp[1];
                    let dz = e.mob.pos[2] - pp[2];
                    if dx.abs() <= 8.0 + 0.7 && dy.abs() <= 6.0 + 0.6 && dz.abs() <= 8.0 + 0.7 {
                        e.mob.target = Some(uuid.as_u128());
                        e.mob.anger_time = 400;
                    }
                }
            }
        }
        count
    }

    /// `Block.popResource`.
    pub(super) fn pop_resource(&self, pos: [i32; 3], stack: Stack) {
        let at = items::pop_point(pos, rand::random());
        let vel = items::pop_velocity(rand::random(), rand::random());
        self.drop_item(at, vel, stack, items::BLOCK_DELAY);
    }

    /// Ножницы по полному улью: соты из `harvest/beehive`, звук `shear`
    /// в `sound_at` (у игрока — в его ногах, у раздатчика — в улье).
    pub(super) fn shear_hive(&self, pos: [i32; 3], sound_at: [f64; 3], by: Option<Uuid>) -> bool {
        let Some(s) = self.full_hive(pos) else {
            return false;
        };
        self.play_sound(
            None,
            "minecraft:block.beehive.shear",
            crate::sounds::BLOCKS,
            sound_at,
            1.0,
            1.0,
        );
        let none = |_: &str| None;
        let level = |_: &str| 0;
        let ctx = crate::loot::Ctx {
            prop: &none,
            table: "minecraft:harvest/beehive",
            block: "minecraft:beehive",
            tool: Some("minecraft:shears"),
            level: &level,
            entity: None,
            killed_by_player: false,
            smelt: &|_| None,
            tagged: &|_| false,
            location: &|_| false,
        };
        for drop in self.roll_with_modifiers(&ctx, None, None, &mut rand::thread_rng()) {
            for stack in self.drop_stacks(&drop, Some(pos)) {
                self.pop_resource(pos, stack);
            }
        }
        self.reset_honey(pos, s);
        self.release_hive_bees(pos, s, by);
        if let Some(by) = by {
            self.emit_vibration_from(pos.map(|v| v as f64 + 0.5), "minecraft:shear", by);
        } else {
            self.emit_vibration(pos.map(|v| v as f64 + 0.5), "minecraft:shear");
        }
        true
    }

    /// `BottleItem.use` по воде: луч `SOURCE_ONLY` на дальность взаимодействия
    /// упирается в блок или источник; если в клетке вода — звук `bottle.fill`
    /// всем, кроме игрока, и вибрация `fluid_pickup`. `true` — наполнено.
    pub(super) fn bottle_from_water(&self, uuid: Uuid, reach: f64) -> bool {
        use crate::fluids as fl;
        let Some((feet, yaw, pitch)) = self.player_at(uuid) else {
            return false;
        };
        let (y, p) = (yaw.to_radians() as f64, pitch.to_radians() as f64);
        let dir = [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()];
        let eye = [feet[0], feet[1] + super::EYE_HEIGHT, feet[2]];
        let pl = &self.survival.placement;
        let fluid = |q: [i32; 3]| fl::state_fluid(pl, self.block(q).unwrap_or(super::AIR));
        let solid = |q: [i32; 3]| {
            let n = self.state_name(self.block(q).unwrap_or(super::AIR));
            !matches!(
                n,
                "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air" | ""
            ) && fl::fluid_of(n, None).is_none()
        };
        let Some((at, _)) = fl::trace(eye, dir, reach, |q| {
            solid(q) || fluid(q).is_some_and(|f| f.source)
        }) else {
            return false;
        };
        if self.spawn_blocked(uuid, at) || !fluid(at).is_some_and(|f| f.kind == fl::Kind::Water) {
            return false;
        }
        self.play_sound(
            Some(uuid),
            "minecraft:item.bottle.fill",
            crate::sounds::NEUTRAL,
            feet,
            1.0,
            1.0,
        );
        self.emit_vibration_from(at.map(|v| v as f64 + 0.5), "minecraft:fluid_pickup", uuid);
        true
    }

    /// Бутылка по полному улью: мёд сброшен. Звук наполнения — только от
    /// игрока (`playSound(player, …)`: ему самому не шлётся), раздатчик
    /// набирает молча.
    pub(super) fn bottle_hive(&self, pos: [i32; 3], by: Option<(Uuid, [f64; 3])>) -> bool {
        let Some(s) = self.full_hive(pos) else {
            return false;
        };
        if let Some((uuid, at)) = by {
            self.play_sound(
                Some(uuid),
                "minecraft:item.bottle.fill",
                crate::sounds::BLOCKS,
                at,
                1.0,
                1.0,
            );
        }
        self.reset_honey(pos, s);
        self.release_hive_bees(pos, s, by.map(|(uuid, _)| uuid));
        true
    }

    /// Якорь возрождения в `pos` и его заряд.
    pub(super) fn anchor_charge(&self, pos: [i32; 3]) -> Option<(u32, u8)> {
        let s = self.block(pos)?;
        if self.state_name(s) != ANCHOR {
            return None;
        }
        let c = self.survival.placement.prop(s, "charges")?.parse().ok()?;
        Some((s, c))
    }

    /// `RespawnAnchorBlock.charge`: +1 заряд, звук в центре блока.
    pub(super) fn charge_anchor(&self, pos: [i32; 3]) -> bool {
        let Some((s, c)) = self.anchor_charge(pos).filter(|(_, c)| *c < ANCHOR_MAX) else {
            return false;
        };
        let Some(next) = self
            .survival
            .placement
            .with_prop(s, "charges", &(c + 1).to_string())
        else {
            return false;
        };
        self.set_block(pos, next);
        self.wake_near(pos);
        let center = pos.map(|v| v as f64 + 0.5);
        self.emit_vibration(center, "minecraft:block_change");
        self.play_sound(
            None,
            "minecraft:block.respawn_anchor.charge",
            crate::sounds::BLOCKS,
            center,
            1.0,
            1.0,
        );
        true
    }

    /// Бутылка воды (`potion_contents` с `minecraft:water`).
    pub(super) fn is_water_bottle(&self, st: Stack) -> bool {
        if self.item_name(st.item) != "minecraft:potion" {
            return false;
        }
        let water = self
            .survival
            .potions
            .iter()
            .position(|n| n == "minecraft:water");
        let extra = chunkwake_protocol::components::get(st.extra);
        let potion =
            crate::potions::contents(&extra, self.survival.potion_component).and_then(|c| c.potion);
        water.is_some_and(|w| potion == Some(w as i32))
    }

    pub(super) fn water_bottle(&self) -> Option<Stack> {
        let item = self.item_id("minecraft:potion")?;
        let water = self
            .survival
            .potions
            .iter()
            .position(|n| n == "minecraft:water")?;
        Some(brewed_stack(item, water as i32))
    }

    /// Земля под водой из бутылки (`BlockTags.CONVERTIBLE_TO_MUD`) → грязь:
    /// пять брызг над блоком, звук опустошения в `sound_at` (раздатчик
    /// звучит у себя, `BlockSource.pos`). У игрока ещё и всплеск — его
    /// слышат все, и он сам (`playSound(null, …)`).
    pub(super) fn soak_to_mud(&self, pos: [i32; 3], sound_at: [i32; 3], player: bool) -> bool {
        let Some(s) = self.block(pos) else {
            return false;
        };
        let convertible = self
            .survival
            .block_tags
            .get("minecraft:convertible_to_mud")
            .is_some_and(|t| t.contains(self.state_name(s)));
        let Some(&mud) = self.survival.block_defaults.get("minecraft:mud") else {
            return false;
        };
        if !convertible {
            return false;
        }
        if player {
            self.block_sound(None, "minecraft:entity.generic.splash", pos, 1.0, 1.0);
        }
        // Раздатчик брызжет над собой, игрок — над землёй.
        let over = if player { pos } else { sound_at };
        if let Some(splash) = self.particle_id("minecraft:splash") {
            for _ in 0..5 {
                let r: [f64; 2] = rand::random();
                let at = [
                    over[0] as f64 + r[0],
                    (over[1] + 1) as f64,
                    over[2] as f64 + r[1],
                ];
                self.hub.send(
                    None,
                    play::level_particles(
                        self.ids.level_particles,
                        splash,
                        false,
                        at,
                        [0.0; 3],
                        1.0,
                        1,
                    ),
                );
            }
        }
        self.block_sound(None, "minecraft:item.bottle.empty", sound_at, 1.0, 1.0);
        self.emit_vibration(pos.map(|v| v as f64 + 0.5), "minecraft:fluid_place");
        self.set_block(pos, mud);
        self.wake_near(pos);
        true
    }
}

/// `MobBucketItem`: имя моба, звук пустого ведра (`playEmptySound`) и
/// ставит ли ведро воду (`BucketItem.emptyContents`). У серного куба
/// содержимое `Fluids.EMPTY`, поэтому вода не ставится.
pub(super) fn mob_bucket(item: &str) -> Option<(&'static str, &'static str, bool)> {
    Some(match item {
        "minecraft:cod_bucket" => ("minecraft:cod", "minecraft:item.bucket.empty_fish", true),
        "minecraft:salmon_bucket" => ("minecraft:salmon", "minecraft:item.bucket.empty_fish", true),
        "minecraft:pufferfish_bucket" => (
            "minecraft:pufferfish",
            "minecraft:item.bucket.empty_fish",
            true,
        ),
        "minecraft:tropical_fish_bucket" => (
            "minecraft:tropical_fish",
            "minecraft:item.bucket.empty_fish",
            true,
        ),
        "minecraft:axolotl_bucket" => (
            "minecraft:axolotl",
            "minecraft:item.bucket.empty_axolotl",
            true,
        ),
        "minecraft:tadpole_bucket" => (
            "minecraft:tadpole",
            "minecraft:item.bucket.empty_tadpole",
            true,
        ),
        "minecraft:sulfur_cube_bucket" => (
            "minecraft:sulfur_cube",
            "minecraft:item.bucket.empty_sulfur_cube",
            false,
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `MobBucketItem`: рыба ставит воду, серный куб — нет.
    #[test]
    fn mob_bucket_contents_match_vanilla() {
        assert_eq!(
            mob_bucket("minecraft:cod_bucket"),
            Some(("minecraft:cod", "minecraft:item.bucket.empty_fish", true))
        );
        assert_eq!(
            mob_bucket("minecraft:axolotl_bucket"),
            Some((
                "minecraft:axolotl",
                "minecraft:item.bucket.empty_axolotl",
                true
            ))
        );
        assert_eq!(
            mob_bucket("minecraft:sulfur_cube_bucket"),
            Some((
                "minecraft:sulfur_cube",
                "minecraft:item.bucket.empty_sulfur_cube",
                false
            ))
        );
        assert_eq!(mob_bucket("minecraft:water_bucket"), None);
    }

    /// `bees` из 26.3 и старый `Bees`; больше трёх не бывает.
    #[test]
    fn hive_reads_bees_list_and_caps_at_three() {
        let mut nbt = Compound::new();
        nbt.insert(
            "bees".into(),
            Tag::List(vec![Tag::Compound(Compound::new()); 2]),
        );
        assert_eq!(hive_occupants(&nbt), 2);
        nbt.insert(
            "Bees".into(),
            Tag::List(vec![Tag::Compound(Compound::new()); 5]),
        );
        assert_eq!(hive_occupants(&nbt), 2, "новый ключ старше");
        nbt.remove("bees");
        assert_eq!(hive_occupants(&nbt), 3);
        assert_eq!(hive_occupants(&Compound::new()), 0);
    }

    /// `CampfireBlock.isSmokeyPos`: только горящий костёр; потушенный не дымит.
    #[test]
    fn campfire_smoke_requires_lit_fire() {
        assert!(is_lit_campfire("minecraft:campfire", None));
        assert!(is_lit_campfire("minecraft:soul_campfire", Some("true")));
        assert!(!is_lit_campfire("minecraft:campfire", Some("false")));
        assert!(!is_lit_campfire("minecraft:furnace", None));
    }
}
