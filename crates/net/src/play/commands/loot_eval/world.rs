//! Факты о сущности и мире из состояния сервера для [`super::entity`].

use super::entity::{PlayerFacts, Relation, View, World};
use super::{EvalError, Scene, bare, range_holds};
use crate::play::PlayPlan;
use crate::play::commands::args;
use chunkwake_protocol::inventory::Stack;
use chunkwake_world::nbt::{Compound, Tag};
use serde_json::Value;
use uuid::Uuid;

/// Окна инвентаря игрока и имена `SlotRange`.
fn player_slot_names(selected: usize) -> Vec<(usize, String)> {
    let mut out = vec![
        (36 + selected, "weapon.mainhand".to_owned()),
        (45, "weapon.offhand".to_owned()),
        (5, "armor.head".to_owned()),
        (6, "armor.chest".to_owned()),
        (7, "armor.legs".to_owned()),
        (8, "armor.feet".to_owned()),
    ];
    out.extend((0..9).map(|i| (36 + i, format!("hotbar.{i}"))));
    out.extend((0..27).map(|i| (9 + i, format!("inventory.{i}"))));
    out.extend((0..9).map(|i| (36 + i, format!("container.{i}"))));
    out.extend((0..27).map(|i| (9 + i, format!("container.{}", i + 9))));
    out
}

pub(super) struct Server<'a, 'b> {
    pub scene: &'a Scene<'b>,
    pub plan: &'a PlayPlan,
}

#[chunkwake_units::own_unit]
impl PlayPlan {
    /// Сущность контекста предиката; `None` — такой нет.
    pub(super) fn predicate_view(&self, uuid: Uuid) -> Option<View> {
        let target = self.command_target(uuid)?;
        let name = if target.game_mode.is_some() {
            "minecraft:player".to_owned()
        } else {
            target.name.clone()
        };
        let mut view = View {
            uuid: target.uuid.as_u128(),
            kind: name,
            pos: target.pos,
            nbt: self.entity_nbt(&target),
            tags: target.tags.clone(),
            ticks: self.game_time(),
            team: {
                let member = match target.game_mode {
                    Some(_) => target.name.clone(),
                    None => target.uuid.to_string(),
                };
                self.teams.lock().unwrap().team_of(&member)
            },
            ..View::default()
        };
        let in_water = |pos: [f64; 3]| {
            self.block_name_at(pos.map(|v| v.floor() as i32))
                .is_some_and(|n| n == "minecraft:water")
        };
        if target.game_mode.is_some() {
            let input = self.input_of(target.uuid);
            let live = self.live.lock().unwrap().get(&target.uuid).map(|l| {
                (
                    PlayerFacts {
                        level: l.xp.level,
                        food: l.food,
                        saturation: l.saturation,
                        gamemode: l.game_mode,
                        input,
                    },
                    l.selected,
                    [l.sneaking, l.sprinting, l.extra.gliding, l.extra.on_ground],
                    l.extra.fire_ticks > 0,
                    l.extra.flags & crate::live::FLYING_FLAG != 0,
                    f64::from(l.extra.fall),
                    l.effects.clone(),
                    l.pos,
                )
            });
            if let Some((
                facts,
                selected,
                [sneak, sprint, glide, ground],
                fire,
                flying,
                fall,
                effects,
                pos,
            )) = live
            {
                view.pos = pos;
                view.fall = fall;
                let water = in_water(pos);
                let flags = [
                    ("is_on_ground", ground),
                    ("is_on_fire", fire),
                    ("is_sneaking", sneak),
                    ("is_sprinting", sprint),
                    ("is_swimming", sprint && water),
                    ("is_flying", flying || glide),
                    ("is_in_water", water),
                    ("is_fall_flying", glide),
                ];
                view.flags = flags.iter().filter(|f| f.1).map(|f| f.0).collect();
                let list = effects
                    .iter()
                    .filter_map(|e| {
                        let name = args::resource_name(self.effect_name(e.id)?);
                        Some(Tag::Compound(Compound::from([
                            ("id".into(), Tag::String(name)),
                            ("amplifier".into(), Tag::Byte(e.amplifier as i8)),
                            ("duration".into(), Tag::Int(e.duration)),
                            ("ambient".into(), Tag::Byte(i8::from(e.ambient))),
                            ("show_particles".into(), Tag::Byte(i8::from(e.particles))),
                        ])))
                    })
                    .collect();
                view.nbt.insert("active_effects".into(), Tag::List(list));
                let names = player_slot_names(selected);
                let windows: Vec<usize> = names.iter().map(|n| n.0).collect();
                let stacks = self.player_windows(target.uuid, &windows);
                view.slots = names
                    .into_iter()
                    .zip(stacks)
                    .filter_map(|((_, name), stack)| Some((name, stack?)))
                    .collect();
                view.player = Some(facts);
            }
            return Some(view);
        }
        let mob = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&target.entity_id)
            .map(|e| {
                (
                    crate::play::mobs::mob_to_nbt(&e.mob, &self.survival.effects, &self.item_names),
                    e.mob.pos,
                    e.mob.vel,
                    e.mob.on_ground,
                    e.mob.age < 0,
                    e.mob.tick_count,
                )
            });
        if let Some((mut nbt, pos, vel, ground, baby, ticks)) = mob {
            // Поля, записанные командой или плагином поверх моба, сохраняются.
            for (key, value) in std::mem::take(&mut view.nbt) {
                nbt.entry(key).or_insert(value);
            }
            view.pos = pos;
            view.motion = Some(vel);
            view.fall = match nbt.get("fall_distance").or_else(|| nbt.get("FallDistance")) {
                Some(Tag::Float(f)) => f64::from(*f),
                Some(Tag::Double(d)) => *d,
                _ => 0.0,
            };
            view.ticks = i64::from(ticks);
            let water = in_water(pos);
            let fire = nbt.get("Fire").and_then(Tag::as_i64).is_some_and(|v| v > 0);
            let flags = [
                ("is_on_ground", ground),
                ("is_on_fire", fire),
                ("is_baby", baby),
                ("is_in_water", water),
            ];
            view.flags = flags.iter().filter(|f| f.1).map(|f| f.0).collect();
            view.nbt = nbt;
        } else {
            let flag = |k: &str| view.nbt.get(k).and_then(Tag::as_i64).is_some_and(|v| v > 0);
            view.flags = [
                ("is_on_ground", flag("OnGround")),
                ("is_on_fire", flag("Fire")),
            ]
            .iter()
            .filter(|f| f.1)
            .map(|f| f.0)
            .collect();
        }
        view.slots = equipment_of(&view.nbt, |name| self.item_id(name));
        Some(view)
    }
}

/// `equipment` из NBT сущности в имена слотов.
fn equipment_of(nbt: &Compound, item: impl Fn(&str) -> Option<i32> + Copy) -> Vec<(String, Stack)> {
    let Some(eq) = nbt.get("equipment").and_then(Tag::as_compound) else {
        return Vec::new();
    };
    eq.iter()
        .filter_map(|(slot, tag)| {
            let name = match slot.as_str() {
                "mainhand" | "offhand" => format!("weapon.{slot}"),
                _ => format!("armor.{slot}"),
            };
            Some((name, crate::stack_nbt::from_nbt(tag.as_compound()?, item)?))
        })
        .collect()
}

impl World for Server<'_, '_> {
    fn location(&self, at: [f64; 3], predicate: &Value) -> Result<bool, EvalError> {
        super::location_at(self.plan, at.map(|v| v.floor() as i32), predicate)
    }

    fn type_in_tag(&self, tag: &str, kind: &str) -> bool {
        self.plan
            .survival
            .entity_type_tags
            .get(tag)
            .is_some_and(|set| set.contains(kind))
    }

    fn item(&self, stack: Stack, predicate: &Value) -> Result<bool, EvalError> {
        super::item_ok(self.scene, stack, predicate)
    }

    fn related(&self, view: &View, relation: Relation) -> Vec<View> {
        let uuid = Uuid::from_u128(view.uuid);
        let others = match relation {
            Relation::Vehicle => self.plan.vehicle_of(uuid).into_iter().collect(),
            Relation::Passengers => self.plan.passengers_of(uuid),
            Relation::Gaze => {
                let seen = self.plan.looking_at_entity(uuid);
                seen.map(|s| Uuid::from_u128(s.1)).into_iter().collect()
            }
            // Цель есть только у мобов.
            Relation::Target => {
                let id = self.plan.command_target(uuid).map(|t| t.entity_id);
                id.and_then(|id| self.plan.sim().mobs.lock().unwrap().get(&id)?.mob.target)
                    .map(Uuid::from_u128)
                    .into_iter()
                    .collect()
            }
        };
        others
            .into_iter()
            .filter_map(|u| self.plan.predicate_view(u))
            .collect()
    }

    fn stat(&self, view: &View, category: &str, name: &str) -> i32 {
        let stats = self.plan.stats.lock().unwrap();
        stats
            .get(&Uuid::from_u128(view.uuid))
            .and_then(|s| s.get(&(category.to_owned(), name.to_owned())))
            .copied()
            .unwrap_or(0)
    }

    fn has_recipe(&self, view: &View, id: &str) -> bool {
        self.plan
            .recipe_books
            .lock()
            .unwrap()
            .get(&Uuid::from_u128(view.uuid))
            .is_some_and(|book| book.known.contains(id))
    }

    fn advancement(&self, view: &View, id: &str, criterion: Option<&str>) -> bool {
        let all = self.plan.advancement_progress.lock().unwrap();
        let progress = all.get(&Uuid::from_u128(view.uuid)).and_then(|p| p.get(id));
        let done = |name: &str| progress.and_then(|p| p.get(name)).is_some_and(|&at| at > 0);
        match criterion {
            Some(name) => done(name),
            None => self
                .plan
                .survival
                .advancements
                .index(id)
                .and_then(|i| self.plan.survival.advancements.get(i))
                .is_some_and(|def| {
                    !def.requirements.is_empty()
                        && def.requirements.iter().all(|g| g.iter().any(|n| done(n)))
                }),
        }
    }
}

/// Части `LocationPredicate` сверх биома, измерения, блока и позиции.
pub(super) fn location_extra(
    plan: &PlayPlan,
    at: [i32; 3],
    key: &str,
    value: &Value,
) -> Result<bool, EvalError> {
    Ok(match bare(key) {
        "smokey" => value.as_bool() == Some(plan.smoked_hive(at)),
        "can_see_sky" => value.as_bool() == Some(plan.can_see_sky(at.map(f64::from))),
        "light" => {
            let range = value.get("light").ok_or(EvalError::Syntax)?;
            match plan.raw_brightness_at(at) {
                Some(level) => range_holds(f64::from(level), range)?,
                None => false,
            }
        }
        "structures" => {
            let here = plan.structures_at_fn().map(|f| f(at)).unwrap_or_default();
            let listed = match value {
                Value::String(s) => vec![s.as_str()],
                Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                _ => return Err(EvalError::Syntax),
            };
            listed
                .iter()
                .any(|s| here.contains(&args::resource_name(s)))
        }
        // `fluid`: вода, лава или водность блока.
        _ => {
            let Some(name) = plan.block_name_at(at) else {
                return Ok(false);
            };
            let water = plan
                .block_state_at(at)
                .is_some_and(|s| plan.survival.placement.prop(s, "waterlogged") == Some("true"));
            let fluid = match name.as_str() {
                "minecraft:water" => "minecraft:water",
                "minecraft:lava" => "minecraft:lava",
                _ if water => "minecraft:water",
                _ => "minecraft:empty",
            };
            let want = value.get("fluids").ok_or(EvalError::Syntax)?;
            match want {
                Value::String(s) if s.starts_with('#') => {
                    fluid.trim_start_matches("minecraft:")
                        == args::resource_name(s.trim_start_matches('#'))
                            .trim_start_matches("minecraft:")
                }
                Value::String(s) => args::resource_name(s) == fluid,
                Value::Array(a) => a
                    .iter()
                    .any(|s| s.as_str().is_some_and(|s| args::resource_name(s) == fluid)),
                _ => return Err(EvalError::Syntax),
            }
        }
    })
}
