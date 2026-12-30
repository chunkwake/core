//! Звуки набора блока (`BlockSoundSet`): шаг, падение и установка.
//!
//! `Entity.applyMovementEmissionAndPlaySound`: идущий копит путь, и на каждой
//! единице пути сервер играет шаг блока под ним и шлёт `step` слушателям
//! вибраций; в воде вместо шага — `swim`. Счётчик пути и свои голоса видов —
//! в [`mb::steps`].

use super::chunks::WorldView;
use super::{AIR, PlayPlan};
use crate::mobs::{self as mb, Species, steps::StepVoice, steps::Stride};
use crate::sounds::{self, SoundSet};
use chunkwake_units::own_unit;
use uuid::Uuid;

const CLIMB: u16 = 1;
/// `#inside_step_sound_blocks`: слышен он, а не блок под ним.
const INSIDE: u16 = 1 << 1;
/// `#combination_step_sound_blocks`: слышны оба.
const COMBINED: u16 = 1 << 2;
const CRYSTAL: u16 = 1 << 3;
/// `#camel_sand_step_sound_blocks`.
const SAND: u16 = 1 << 4;
/// `#dampens_vibrations`: шаг по нему сенсоры не слышат.
const DAMPENS: u16 = 1 << 5;
const SNOW: u16 = 1 << 6;
const HONEY: u16 = 1 << 7;
const POWDER: u16 = 1 << 8;
const NOTHING: u16 = 1 << 9;
const LIQUID: u16 = 1 << 10;

/// Набор звуков и признаки шага по номеру состояния.
#[derive(Default)]
pub(super) struct StepTable {
    cells: Vec<(u8, u16)>,
    sets: Vec<SoundSet>,
    /// `Block.getExplosionResistance` по номеру состояния.
    resist: Vec<f32>,
}

#[own_unit]
impl StepTable {
    /// Из строк `reports/block_traits.csv`: `traits` — по номеру состояния,
    /// `sounds` — наборы, на которые они ссылаются.
    fn build<'a>(
        traits: &[&str],
        sounds: &[String],
        name: impl Fn(u32) -> &'a str,
        tagged: impl Fn(&str, &str) -> bool,
    ) -> Self {
        const TAGS: [(u16, &str); 6] = [
            (CLIMB, "minecraft:climbable"),
            (INSIDE, "minecraft:inside_step_sound_blocks"),
            (COMBINED, "minecraft:combination_step_sound_blocks"),
            (CRYSTAL, "minecraft:crystal_sound_blocks"),
            (SAND, "minecraft:camel_sand_step_sound_blocks"),
            (DAMPENS, "minecraft:dampens_vibrations"),
        ];
        let sets: Option<Vec<SoundSet>> = sounds.iter().map(|l| SoundSet::parse(l)).collect();
        // Номер набора — порядок строк: пропуск сдвинул бы все остальные.
        let Some(sets) = sets.filter(|s| s.len() < usize::from(u8::MAX)) else {
            tracing::warn!("block_traits.csv: наборы звуков не прочитаны");
            return Self::default();
        };
        let mut last = ("", 0);
        let cells = traits.iter().enumerate().map(|(state, line)| {
            let name = name(state as u32);
            // Состояния одного блока идут подряд: теги спрашиваются раз.
            if last.0 != name {
                let own = match name {
                    "minecraft:snow" => SNOW,
                    "minecraft:honey_block" => HONEY,
                    "minecraft:powder_snow" => POWDER | CLIMB,
                    "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column" => LIQUID,
                    _ if name.ends_with(":air") || name.ends_with("_air") => NOTHING,
                    _ => 0,
                };
                let tags = TAGS.iter().filter(|(_, tag)| tagged(tag, name));
                last = (name, tags.fold(own, |all, (flag, _)| all | flag));
            }
            let group = line.split(';').nth(5).and_then(|g| g.parse().ok());
            (group.unwrap_or(u8::MAX), last.1)
        });
        Self {
            cells: cells.collect(),
            sets,
            resist: traits
                .iter()
                .map(|line| line.split(';').nth(3).and_then(|v| v.parse().ok()))
                .map(|v| v.unwrap_or(6.0))
                .collect(),
        }
    }

    /// `Block.getExplosionResistance`.
    pub(super) fn resistance(&self, state: u32) -> f32 {
        self.resist.get(state as usize).copied().unwrap_or(6.0)
    }

    fn flags(&self, state: u32) -> u16 {
        self.cells.get(state as usize).map_or(0, |c| c.1)
    }

    /// `#climbable`: по блоку лезут, а не падают.
    pub(super) fn climbable(&self, state: u32) -> bool {
        self.flags(state) & (CLIMB | POWDER) == CLIMB
    }

    pub(super) fn set(&self, state: u32) -> Option<&SoundSet> {
        self.sets
            .get(usize::from(self.cells.get(state as usize)?.0))
    }

    /// `Entity.playStepSound`: шаг набора; `loud` — доля его громкости.
    fn block_step(&self, state: u32, loud: f32, tone: f32, out: &mut Vec<Heard>) {
        if let Some(set) = self.set(state)
            && let Some(name) = set.step.as_deref()
        {
            out.push((name.to_owned(), set.volume * loud, set.pitch * tone));
        }
    }

    /// `AbstractHorse.playStepSound`: снег сверху звучит вместо земли.
    fn hooves(
        &self,
        m: &mb::Mob,
        ridden: bool,
        stride: &mut Stride,
        state: u32,
        above: u32,
        out: &mut Vec<Heard>,
    ) {
        if self.flags(state) & LIQUID != 0 {
            return;
        }
        let snowy = self.flags(above) & SNOW != 0;
        let Some(set) = self.set(if snowy { above } else { state }) else {
            return;
        };
        let mut play = |name: &str, loud: f32| {
            out.push((
                format!("minecraft:entity.{name}"),
                set.volume * loud,
                set.pitch,
            ));
        };
        let gallops = !matches!(m.species, Species::Donkey | Species::Mule);
        let baby = m.is_baby();
        if ridden && gallops {
            stride.gallop += 1;
            if stride.gallop > 5 && stride.gallop.is_multiple_of(3) {
                play("horse.gallop", 0.15);
                if m.species == Species::Horse && rand::random::<u32>().is_multiple_of(10) {
                    let name = if baby { "baby_horse" } else { "horse" };
                    play(&format!("{name}.breathe"), 0.6);
                }
            } else if stride.gallop <= 5 {
                play("horse.step_wood", 0.15);
            }
        } else if set.wooden() {
            play("horse.step_wood", 0.15);
        } else {
            play(
                if baby {
                    "baby_horse.step"
                } else {
                    "horse.step"
                },
                0.15,
            );
        }
    }

    /// `Player.playStepSound`: ковёр и снег звучат вместе с полом, цветы и
    /// рыхлый снег — вместо него.
    fn player_step(&self, in_water: bool, state: u32, above: u32, out: &mut Vec<Heard>) {
        let over = self.flags(above);
        if in_water {
            self.block_step(state, 0.05, 0.8, out);
        } else if over & COMBINED != 0 {
            self.block_step(above, 0.15, 1.0, out);
            self.block_step(state, 0.05, 0.8, out);
        } else if over & INSIDE != 0 {
            self.block_step(above, 0.15, 1.0, out);
        } else {
            self.block_step(state, 0.15, 1.0, out);
        }
    }

    /// `LivingEntity.causeFallDamage` и `Block.fallOn`: звуки приземления на
    /// `state` с высоты `fall` и уроном `damage`; `voice` — малый и большой
    /// звук падения вида.
    pub(super) fn fall_sounds(
        &self,
        state: Option<u32>,
        fall: f64,
        damage: i32,
        voice: Option<[&str; 2]>,
    ) -> Vec<Heard> {
        let flags = state.map_or(NOTHING, |s| self.flags(s));
        let mut out = Vec::new();
        let own = |big: bool, out: &mut Vec<Heard>| {
            if let Some(voice) = voice {
                out.push((voice[usize::from(big)].to_owned(), 1.0, 1.0));
            }
        };
        if fall <= 0.0 {
            return out;
        }
        if flags & POWDER != 0 {
            if fall >= 4.0 {
                own(fall >= 7.0, &mut out);
            }
            return out;
        }
        if flags & HONEY != 0 {
            out.push(("minecraft:block.honey_block.slide".into(), 1.0, 1.0));
        }
        if damage > 0 {
            own(damage > 4, &mut out);
            if let Some(set) = state.and_then(|s| self.set(s))
                && flags & NOTHING == 0
                && let Some(name) = set.fall.as_deref()
            {
                // `HoneyBlock.fallOn` играет звук ещё раз сам.
                for _ in 0..if flags & HONEY != 0 { 2 } else { 1 } {
                    out.push((name.to_owned(), set.volume * 0.5, set.pitch * 0.75));
                }
            }
        }
        out
    }
}

/// Сдвиг тела за тик и его опора.
pub(super) struct Footing {
    pub pos: [f64; 3],
    pub moved: [f64; 3],
    pub width: f64,
    pub grounded: bool,
    pub crouching: bool,
    /// `isSwimming`: плывёт под водой.
    pub swimming: bool,
    pub in_water: bool,
    pub in_lava: bool,
}

/// Что дал пройденный путь.
#[derive(Debug, PartialEq)]
enum Tread {
    /// Шаг: клетка и блок, который звучит, и дрогнул ли пол.
    Step {
        at: [i32; 3],
        state: Option<u32>,
        shakes: bool,
    },
    Swim,
}

/// Звук шага: имя, громкость, тон.
type Heard = (String, f32, f32);

#[own_unit]
impl PlayPlan {
    pub(super) fn step_table(&self) -> &StepTable {
        self.step_cells.get_or_init(|| {
            let Some(physics) = self.survival.physics.as_deref() else {
                return StepTable::default();
            };
            StepTable::build(
                &physics.traits,
                &physics.sounds,
                |state| self.state_name(state),
                |tag, name| {
                    let set = self.survival.block_tags.get(tag);
                    set.is_some_and(|set| set.contains(name))
                },
            )
        })
    }

    /// `BlockItem.place`: звук установки из набора блока.
    pub(super) fn placed_sound(&self, skip: Option<Uuid>, state: u32, pos: [i32; 3]) {
        self.placed_sound_as(skip, state, pos, None);
    }

    /// То же со звуком предмета вместо звука блока (`getPlaceSound`).
    pub(super) fn placed_sound_as(
        &self,
        skip: Option<Uuid>,
        state: u32,
        pos: [i32; 3],
        own: Option<&str>,
    ) {
        if let Some(set) = self.step_table().set(state)
            && let Some(name) = own.or(set.place.as_deref())
        {
            self.block_sound(skip, name, pos, (set.volume + 1.0) / 2.0, set.pitch * 0.8);
        }
    }

    /// Гасит ли блок под ногами вибрацию (`#dampens_vibrations`).
    pub(super) fn muffles(&self, w: &WorldView<'_>, pos: [f64; 3], width: f64) -> bool {
        w.block(self.on_cell(w, pos, width, f64::from(1.0e-5f32)))
            .is_some_and(|s| self.step_table().flags(s) & DAMPENS != 0)
    }

    /// `applyMovementEmissionAndPlaySound` до выбора звука.
    fn tread(
        &self,
        w: &WorldView<'_>,
        stride: &mut Stride,
        f: &Footing,
        gain: Option<f32>,
    ) -> Option<Tread> {
        let table = self.step_table();
        // `getOnPosLegacy` (0.2) и `getOnPos` (1e-5).
        let under = std::cell::OnceCell::new();
        let under = || {
            *under.get_or_init(|| {
                let down = [f64::from(1.0e-5f32), f64::from(0.2f32)];
                self.on_cells(w, f.pos, f.width, down)
            })
        };
        let state = |cell| w.block(cell).unwrap_or(AIR);
        let climbing = f.moved[1] != 0.0 && table.flags(state(under()[0])) & CLIMB != 0;
        if !stride.walk(f.moved, climbing) {
            return None;
        }
        let [below, at] = under();
        let floor = state(below);
        if table.flags(floor) & NOTHING != 0 {
            return None;
        }
        let treads = |s: u32| {
            let flags = table.flags(s);
            flags & NOTHING == 0
                && !f.swimming
                && (f.grounded || flags & CLIMB != 0 || f.crouching && f.moved[1] == 0.0)
        };
        let sounding = Some(state(at)).filter(|&s| treads(s));
        let shaking = if below == at {
            sounding
        } else {
            Some(floor).filter(|&s| treads(s))
        };
        if sounding.is_some() || shaking.is_some() {
            stride.stepped(gain);
            Some(Tread::Step {
                at,
                state: sounding,
                shakes: shaking.is_some_and(|s| table.flags(s) & DAMPENS == 0),
            })
        } else if f.in_water {
            stride.stepped(gain);
            Some(Tread::Swim)
        } else {
            None
        }
    }

    /// Звон аметиста поверх шага.
    fn chime(&self, stride: &mut Stride, state: u32, now: i64, out: &mut Vec<Heard>) {
        if self.step_table().flags(state) & CRYSTAL != 0
            && let Some((volume, pitch)) = stride.chime(now, rand::random())
        {
            out.push(("minecraft:block.amethyst_block.chime".into(), volume, pitch));
        }
    }

    /// Шаг моба за тик: звуки кладёт в `out`, возвращает событие для
    /// слушателей вибраций. `near` — есть ли игрок в стольких блоках.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn mob_tread(
        &self,
        w: &WorldView<'_>,
        m: &mb::Mob,
        ridden: bool,
        stride: &mut Stride,
        f: &Footing,
        now: i64,
        near: impl Fn(f64) -> bool,
        out: &mut Vec<Heard>,
    ) -> Option<&'static str> {
        let (heard, felt) = m.step_emission();
        if !heard && !felt {
            return None;
        }
        // `Warden.dampensVibrations`: своих шагов сенсоры не слышат.
        let felt = felt && m.species != Species::Warden;
        let tread = self.tread(w, stride, f, m.step_gain())?;
        // Шаг стража громкостью 10 слышно за 160 блоков.
        let range = if m.species == Species::Warden {
            160.0
        } else {
            16.0
        };
        let heard = heard && !m.silent && near(range);
        match tread {
            Tread::Step { at, state, shakes } => {
                if let Some(state) = state.filter(|_| heard) {
                    let sand = self.step_table().flags(state) & SAND != 0;
                    match m.step_voice(sand, f.in_lava) {
                        StepVoice::Silent => {}
                        StepVoice::Own(name, volume) => out.push((name, volume, 1.0)),
                        StepVoice::Block => self.step_table().block_step(state, 0.15, 1.0, out),
                        StepVoice::Hooves => {
                            let above = w.block([at[0], at[1] + 1, at[2]]).unwrap_or(AIR);
                            self.step_table()
                                .hooves(m, ridden, stride, state, above, out);
                        }
                    }
                    self.chime(stride, state, now, out);
                }
                (felt && shakes).then_some("minecraft:step")
            }
            Tread::Swim => {
                if heard {
                    let (name, volume) = m.swim_voice(f.grounded, ridden, stride);
                    let wobble = rand::random::<f32>() - rand::random::<f32>();
                    out.push((name.to_owned(), volume, 1.0 + wobble * 0.4));
                }
                felt.then_some("minecraft:swim")
            }
        }
    }

    /// Шаг игрока: слышат остальные, свой он играет сам.
    pub(super) fn player_tread(&self, uuid: Uuid, stride: &mut Stride, f: &Footing) {
        let now = self.game_time.load(std::sync::atomic::Ordering::Relaxed);
        let mut out = Vec::new();
        let tread = self.with_world(|w| {
            let tread = self.tread(w, stride, f, None)?;
            if let Tread::Step {
                at,
                state: Some(state),
                ..
            } = tread
            {
                let above = w.block([at[0], at[1] + 1, at[2]]).unwrap_or(AIR);
                self.step_table()
                    .player_step(f.in_water, state, above, &mut out);
                self.chime(stride, state, now, &mut out);
            }
            Some(tread)
        });
        for (name, volume, pitch) in out {
            self.play_sound(Some(uuid), &name, sounds::PLAYERS, f.pos, volume, pitch);
        }
        match tread {
            Some(Tread::Step { shakes: true, .. }) => {
                self.emit_vibration_from(f.pos, "minecraft:step", uuid);
            }
            Some(Tread::Swim) => self.emit_vibration_from(f.pos, "minecraft:swim", uuid),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::Path;

    /// Таблица и имя → номер первого состояния из данных ванили.
    fn vanilla() -> Option<(StepTable, HashMap<String, u32>)> {
        let data = std::env::var_os("CHUNKWAKE_DATA")?;
        let root = Path::new(&data);
        let json = |path: &str| -> serde_json::Value {
            serde_json::from_str(&std::fs::read_to_string(root.join(path)).unwrap()).unwrap()
        };
        let physics = chunkwake_data::world::load_physics(root).unwrap();
        let mut names = vec![String::new(); physics.traits.len()];
        let mut first = HashMap::new();
        for (name, block) in json("reports/blocks.json").as_object().unwrap() {
            for state in block["states"].as_array().unwrap() {
                let id = state["id"].as_u64().unwrap() as usize;
                names[id] = name.clone();
                if state["default"] == true {
                    first.insert(name.clone(), id as u32);
                }
            }
        }
        fn tagged(json: &dyn Fn(&str) -> serde_json::Value, tag: &str, name: &str) -> bool {
            let path = tag.trim_start_matches("minecraft:");
            let tag = json(&format!("data/minecraft/tags/block/{path}.json"));
            tag["values"].as_array().unwrap().iter().any(|v| {
                let v = v.as_str().unwrap();
                v == name || v.strip_prefix('#').is_some_and(|t| tagged(json, t, name))
            })
        }
        let table = StepTable::build(
            &physics.traits,
            &physics.sounds,
            |s| &names[s as usize],
            |tag, name| tagged(&json, tag, name),
        );
        Some((table, first))
    }

    /// `Block.getExplosionResistance`: числа из отчёта ванили.
    #[test]
    fn resistance_comes_from_vanilla() {
        let Some((table, first)) = vanilla() else {
            return;
        };
        for (name, want) in [
            ("stone", 6.0),
            ("dirt", 0.5),
            ("obsidian", 1200.0),
            ("bedrock", 3_600_000.0),
            ("glass", 0.3),
        ] {
            let got = table.resistance(first[&format!("minecraft:{name}")]);
            assert_eq!(got, want, "{name}");
        }
    }

    /// Каждый набор отчёта есть в реестре `block_sound_set` слово в слово, а
    /// `#sounds_wooden` совпадает с нашим признаком.
    #[test]
    fn sets_match_the_registry() {
        let Some((table, _)) = vanilla() else { return };
        let root = std::path::PathBuf::from(std::env::var_os("CHUNKWAKE_DATA").unwrap());
        let dir = root.join("data/minecraft/block_sound_set");
        let mut registry = Vec::new();
        for file in std::fs::read_dir(dir).unwrap().flatten() {
            let text = std::fs::read_to_string(file.path()).unwrap();
            let v: serde_json::Value = serde_json::from_str(&text).unwrap();
            let sound = |k: &str| {
                let v = v[k].as_str().or(v[k]["sound_id"].as_str());
                v.map(Box::from)
            };
            let num = |k: &str| v[k].as_f64().unwrap_or(1.0) as f32;
            let set = SoundSet {
                volume: num("volume"),
                pitch: num("pitch"),
                breaking: sound("break_sound"),
                step: sound("step_sound"),
                place: sound("place_sound"),
                hit: sound("hit_sound"),
                fall: sound("fall_sound"),
            };
            let name = file
                .path()
                .file_stem()
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned();
            registry.push((format!("minecraft:{name}"), set));
        }
        let tag = root.join("data/minecraft/tags/block_sound_set/sounds_wooden.json");
        let tag = std::fs::read_to_string(tag).unwrap();
        for (name, set) in &registry {
            assert_eq!(set.wooden(), tag.contains(&format!("\"{name}\"")), "{name}");
        }
        // Пустой набор (`-` везде) — блок без записи в реестре.
        for set in table.sets.iter().filter(|s| s.breaking.is_some()) {
            assert!(registry.iter().any(|(_, r)| r == set), "{set:?}");
        }
        assert!(table.sets.len() >= 138);
    }

    #[test]
    fn steps_follow_the_block_and_its_cover() {
        let Some((table, id)) = vanilla() else { return };
        let step = |under: &str, over: &str, wet: bool| {
            let mut out = Vec::new();
            table.player_step(wet, id[under], id[over], &mut out);
            out.into_iter()
                .map(|(n, v, p)| (n.replace("minecraft:block.", ""), v, p))
                .collect::<Vec<_>>()
        };
        let sound = |n: &str, v: f32, p: f32| (format!("{n}.step"), v, p);
        let (stone, air) = ("minecraft:stone", "minecraft:air");
        assert_eq!(step(stone, air, false), [sound("stone", 0.15, 1.0)]);
        // Ковёр: он сам и глухой камень под ним.
        assert_eq!(
            step(stone, "minecraft:white_carpet", false),
            [sound("wool", 0.15, 1.0), sound("stone", 0.05, 0.8)]
        );
        assert_eq!(
            step(stone, "minecraft:lily_pad", false).len(),
            1,
            "кувшинка звучит вместо пола"
        );
        assert_eq!(step(stone, air, true), [sound("stone", 0.05, 0.8)]);
        for (name, flag) in [
            ("minecraft:ladder", CLIMB),
            ("minecraft:powder_snow", CLIMB | POWDER),
            ("minecraft:red_sand", SAND),
            ("minecraft:amethyst_block", CRYSTAL),
            ("minecraft:lime_wool", DAMPENS),
            ("minecraft:cave_air", NOTHING),
        ] {
            assert_eq!(table.flags(id[name]) & flag, flag, "{name}");
        }
    }

    #[test]
    fn landing_sounds_depend_on_the_block() {
        let Some((table, id)) = vanilla() else { return };
        let land = |block: &str, fall: f64, damage: i32| {
            let heard = table.fall_sounds(Some(id[block]), fall, damage, Some(["small", "big"]));
            heard.into_iter().map(|h| h.0).collect::<Vec<_>>()
        };
        let stone = "minecraft:block.stone.fall";
        assert_eq!(land("minecraft:stone", 7.0, 4), ["small", stone]);
        assert_eq!(land("minecraft:stone", 8.0, 5), ["big", stone]);
        assert!(land("minecraft:stone", 2.0, 0).is_empty());
        assert_eq!(land("minecraft:powder_snow", 5.0, 0), ["small"]);
        assert_eq!(land("minecraft:powder_snow", 9.0, 0), ["big"]);
        assert_eq!(
            land("minecraft:honey_block", 1.0, 0),
            ["minecraft:block.honey_block.slide"]
        );
        assert_eq!(land("minecraft:honey_block", 40.0, 7).len(), 4);
    }
}
