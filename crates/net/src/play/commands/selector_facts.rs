//! Ответы мира на условия селектора ([`Facts`]) и подпись цели в сообщениях.

use super::selector::{Facts, Target};
use super::{Context, dispatch::Source};
use crate::play::PlayPlan;
use chunkwake_world::nbt::Compound;
use serde_json::{Value, json};

pub(super) struct WorldFacts<'a> {
    pub(super) ctx: &'a Context<'a>,
}

/// `EntityType.getDimensions` не-мобов: у мобов и игроков рамка живая.
/// Высота сущности вида `kind` — точка, где сидит пассажир.
pub(in crate::play) fn kind_height(kind: &str) -> f64 {
    kind_size(kind).1
}

/// Глаза не-мобов (`EntityType.Builder.eyeHeight`), иначе 0,85 высоты.
pub(super) fn kind_eyes(kind: &str) -> f64 {
    // `EntityDimensions` хранит высоты во `float`.
    let eyes: f32 = match kind.strip_prefix("minecraft:").unwrap_or(kind) {
        "arrow" | "spectral_arrow" | "trident" => 0.13,
        "tnt" => 0.15,
        "armor_stand" => 1.7775,
        "item_frame" | "glow_item_frame" => 0.0,
        "leash_knot" => 0.0625,
        _ => kind_size(kind).1 as f32 * 0.85,
    };
    eyes.into()
}

pub(in crate::play) fn kind_size(kind: &str) -> (f64, f64) {
    match kind.strip_prefix("minecraft:").unwrap_or(kind) {
        "item" | "snowball" | "ice_ball" | "egg" | "ender_pearl" | "eye_of_ender"
        | "experience_bottle" | "splash_potion" | "lingering_potion" | "firework_rocket"
        | "fishing_bobber" | "llama_spit" => (0.25, 0.25),
        "small_fireball" | "wind_charge" | "breeze_wind_charge" | "shulker_bullet" => {
            (0.3125, 0.3125)
        }
        "fireball" | "dragon_fireball" => (1.0, 1.0),
        "arrow" | "spectral_arrow" | "trident" | "experience_orb" | "item_frame"
        | "glow_item_frame" | "painting" => (0.5, 0.5),
        "falling_block" | "tnt" => (0.98, 0.98),
        "armor_stand" => (0.5, 1.975),
        "area_effect_cloud" => (6.0, 0.5),
        "end_crystal" => (2.0, 2.0),
        "leash_knot" => (0.375, 0.5),
        "cushion" => (1.0, 0.25),
        "ominous_item_spawner" => (0.25, 0.25),
        "lightning_bolt" | "marker" | "block_display" | "item_display" | "text_display" => {
            (0.0, 0.0)
        }
        "interaction" => (1.0, 1.0),
        "villager" | "wandering_trader" => (0.6, 1.95),
        name if name.ends_with("minecart") => (0.98, 0.7),
        name if name.ends_with("boat") || name.ends_with("raft") => (1.375, 0.5625),
        _ => (0.6, 1.8),
    }
}

impl PlayPlan {
    /// `Scoreboard`-имя цели: имя игрока либо UUID сущности.
    pub(crate) fn holder_of(&self, target: &Target) -> String {
        let _there = self.enter(target);
        if target.game_mode.is_some() {
            target.name.clone()
        } else {
            self.native_uuid_of(target).to_string()
        }
    }

    /// Бирка сущности как компонент.
    fn target_label(&self, target: &Target) -> Option<Value> {
        let Some(name) = self.shared_of(target.entity_id).name else {
            return self.item_label(target);
        };
        Some(chunkwake_mechanics::stack_nbt::tag_to_json(&name))
    }

    /// Имя не по виду: предмет зовётся как стопка, житель — по профессии.
    fn item_label(&self, target: &Target) -> Option<Value> {
        if target.name == "minecraft:falling_block" {
            // `FallingBlockEntity.getTypeName`: «Падающий блок: песок».
            let blocks = self.sim().falling_blocks.lock().unwrap();
            let state = blocks.get(&target.entity_id)?.state;
            let block = self.state_name(state);
            let key = format!("block.minecraft.{}", block.trim_start_matches("minecraft:"));
            return Some(json!({
                "translate": "entity.minecraft.falling_block_type",
                "with": [{ "translate": key }],
            }));
        }
        if target.name == "minecraft:villager" {
            // `Villager.getTypeName`: житель зовётся по профессии.
            let villagers = self.sim().villagers.lock().unwrap();
            let villager = villagers.get(&target.entity_id)?;
            let key = self.villager_named(villager.trader, &villager.profession);
            return Some(json!({ "translate": key }));
        }
        if target.name != "minecraft:item" {
            return None;
        }
        let dropped = self.sim().dropped.lock().unwrap();
        let stack = dropped.get(&target.entity_id)?.stack;
        drop(dropped);
        Some(self.stack_title(stack))
    }

    /// `Entity.getDisplayName`: команда, бирка либо вид, наведение и вставка.
    pub(crate) fn target_component(&self, target: &Target) -> Value {
        let _there = self.enter(target);
        if target.game_mode.is_some() {
            return self.player_component(target.uuid, &target.name);
        }
        let kind = target.name.as_str();
        let label = self.target_label(target);
        let mut out = label.clone().unwrap_or_else(|| kind_name(kind));
        if let Value::String(text) = out {
            out = json!({ "text": text });
        }
        let uuid = self.native_uuid_of(target);
        let mut hover = json!({
            "action": "show_entity",
            "id": kind,
            "uuid": uuid.to_string(),
        });
        hover["name"] = label.unwrap_or_else(|| kind_name(kind));
        if let Some(map) = out.as_object_mut() {
            map.entry("insertion")
                .or_insert_with(|| json!(uuid.to_string()));
            map.entry("hover_event").or_insert(hover);
        }
        out
    }

    /// Заголовок окна сущности — `getDisplayName`: с наведением и вставкой.
    pub(crate) fn hover_title(&self, uuid: uuid::Uuid, kind: &str, title: Value) -> Value {
        let mut out = title.clone();
        if let Value::String(text) = out {
            out = json!({ "text": text });
        }
        if let Some(map) = out.as_object_mut() {
            map.entry("insertion")
                .or_insert_with(|| json!(uuid.to_string()));
            map.entry("hover_event").or_insert_with(|| {
                let uuid = uuid.to_string();
                json!({ "action": "show_entity", "id": kind, "uuid": uuid, "name": title })
            });
        }
        out
    }

    /// UUID, под которым сущность сохраняется.
    fn native_uuid_of(&self, target: &Target) -> uuid::Uuid {
        self.mob_uuid(target.entity_id)
            .map_or_else(|| self.native_uuid(target.entity_id), uuid::Uuid::from_u128)
    }
}

/// Название вида: `entity.minecraft.cow`.
pub(super) fn kind_name(kind: &str) -> Value {
    json!({"translate": format!("entity.{}", kind.replacen(':', ".", 1))})
}

impl Facts for WorldFacts<'_> {
    fn plain_name(&self, target: &Target) -> String {
        if target.game_mode.is_some() {
            return target.name.clone();
        }
        let _there = self.ctx.plan.enter(target);
        if let Some(name) = self.ctx.plan.shared_of(target.entity_id).name {
            return crate::play::signs::plain(&name);
        }
        let label = self.ctx.plan.item_label(target);
        let own = label
            .as_ref()
            .filter(|_| target.name == "minecraft:villager");
        let own = own.and_then(|label| label["translate"].as_str());
        let key = own.map_or_else(
            || format!("entity.{}", target.name.replacen(':', ".", 1)),
            str::to_owned,
        );
        let lang = self.ctx.plan.command_lang.lock().unwrap();
        lang.get(&key).cloned().unwrap_or(key)
    }

    fn size(&self, target: &Target) -> (f64, f64) {
        let plan = self.ctx.plan;
        if target.game_mode.is_some() {
            let sneaking = plan.sneaking(target.uuid);
            return if sneaking { (0.6, 1.5) } else { (0.6, 1.8) };
        }
        let _there = plan.enter(target);
        if let Some(e) = plan.sim().mobs.lock().unwrap().get(&target.entity_id) {
            return e.mob.size();
        }
        kind_size(&target.name)
    }

    fn same_world(&self, target: &Target) -> bool {
        target.game_mode.is_none()
            || self.ctx.plan.player_dim(target.uuid) == self.ctx.plan.active_dim()
    }

    fn level(&self, target: &Target) -> i32 {
        self.ctx
            .plan
            .xp_of(target.uuid)
            .map_or(0, |(level, _)| level)
    }

    fn team(&self, target: &Target) -> Option<String> {
        let plan = self.ctx.plan;
        plan.teams.lock().unwrap().team_of(&plan.holder_of(target))
    }

    fn score(&self, target: &Target, objective: &str) -> Option<i32> {
        let plan = self.ctx.plan;
        plan.score(&plan.holder_of(target), objective)
    }

    fn nbt(&self, target: &Target) -> Compound {
        let _there = self.ctx.plan.enter(target);
        let mut nbt = self.ctx.plan.entity_nbt(target);
        nbt.remove("id");
        nbt
    }

    fn type_tag(&self, kind: &str, tag: &str) -> bool {
        self.ctx
            .plan
            .survival
            .entity_type_tags
            .get(tag)
            .is_some_and(|set| set.contains(kind))
    }

    fn advancement(&self, target: &Target, id: &str, criterion: Option<&str>) -> Option<bool> {
        self.ctx.plan.advancement_state(target.uuid, id, criterion)
    }

    fn predicate(&self, target: &Target, id: &str) -> bool {
        use super::loot_eval;
        let roots = super::item_modifier::roots(self.ctx.plan);
        let Ok(value) = loot_eval::load(id, &roots) else {
            return false;
        };
        let source = Source::player(target.uuid, target.name.clone(), 4);
        let _there = self.ctx.plan.enter(target);
        let at = super::Context::at(self.ctx.plan, target.pos, target.yaw, target.pitch);
        let mut scene = loot_eval::Scene::command(&at, &source);
        loot_eval::test(&mut scene, &value, &roots).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_names_of_kinds() {
        assert_eq!(kind_size("minecraft:item"), (0.25, 0.25));
        assert_eq!(kind_size("minecraft:chest_minecart"), (0.98, 0.7));
        assert_eq!(kind_size("minecraft:oak_chest_boat"), (1.375, 0.5625));
        assert_eq!(
            kind_name("minecraft:cow"),
            json!({"translate": "entity.minecraft.cow"})
        );
        assert_eq!(
            kind_name("minecraft:item"),
            json!({"translate": "entity.minecraft.item"})
        );
    }
}
