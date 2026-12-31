//! Мелкие механики ванили и их события Paper (`SmallEventTable.java`):
//! летучая мышь, копия шалкера, эндермен, водяное зелье, драконий шар.
//!
//! Плагинов под замком `mobs` не зовём: всё спрашивается вне тика ИИ.

use super::entity_events::mob_token;
use super::*;
use crate::mobs::goals::Out;
use crate::mobs::{Mob, Species};

/// За чем из этих событий следит снимок тика мобов.
pub(super) const TICK_EVENTS: [Event; 3] = [
    Event::BatToggleSleep,
    Event::EndermanAttackPlayer,
    Event::EndermanEscape,
];

/// `AbstractThrownPotion.affectEntitiesAround`: цель водяного зелья ближе 4.
const SPLASH_SQ: f64 = 16.0;

/// Коробка сущности задевает коробку бутылки, раздутую на `4, 2, 4`.
pub(super) fn in_splash_box(potion: [f64; 3], feet: [f64; 3], (width, height): (f64, f64)) -> bool {
    let reach = 4.0 + 0.125 + width / 2.0;
    (feet[0] - potion[0]).abs() < reach
        && (feet[2] - potion[2]).abs() < reach
        && feet[1] < potion[1] + 0.25 + 2.0
        && feet[1] + height > potion[1] - 2.0
}

/// `Shulker.hitByShulkerBullet`: чем больше шалкеров рядом, тем реже копия.
pub(super) fn shulker_splits(near: usize, roll: f32) -> bool {
    roll >= (near as f32 - 1.0) / 5.0
}

/// Клетки, которые гасит водяное зелье (`AbstractThrownPotion.onHitBlock`):
/// клетка у грани, сам блок и четыре соседа по горизонтали.
pub(super) fn douse_cells(hit: [i32; 3], front: [i32; 3]) -> [[i32; 3]; 6] {
    let [x, y, z] = front;
    [
        front,
        hit,
        [x - 1, y, z],
        [x + 1, y, z],
        [x, y, z - 1],
        [x, y, z + 1],
    ]
}

/// Что водяное зелье сделает с сущностями; токен — как в событии.
#[derive(Default)]
struct Wet {
    hurt: Vec<String>,
    extinguish: Vec<String>,
    rehydrate: Vec<String>,
}

#[own_unit]
impl PlayPlan {
    /// Зелье из тега `#douses_fire` и прочих водяных тегов — это только вода.
    pub(super) fn is_water_potion(&self, extra: u32) -> bool {
        let patch = chunkwake_protocol::components::get(extra);
        crate::potions::contents(&patch, self.survival.potion_component)
            .and_then(|c| c.potion)
            .and_then(|id| self.survival.potions.get(id as usize))
            .is_some_and(|name| name == "minecraft:water")
    }

    /// `onHitAsWater` (`WaterBottleSplashEvent`): урон чувствительным к воде,
    /// тушение, увлажнение аксолотлей и тушение огня у блока попадания.
    pub(super) fn water_splash(
        &self,
        extra: u32,
        pos: [f64; 3],
        direct: Option<Uuid>,
        block: Option<[i32; 3]>,
        owner: Option<Uuid>,
    ) {
        let near = |feet: [f64; 3]| (0..3).map(|i| (feet[i] - pos[i]).powi(2)).sum::<f64>();
        let mut wet = Wet::default();
        for p in self.hub.players.lock().unwrap().values() {
            if p.collects
                && p.burning
                && in_splash_box(pos, p.pos, crate::mobs::PLAYER_SIZE)
                && near(p.pos) < SPLASH_SQ
            {
                wet.extinguish.push(format!("P:{}", p.entry.uuid));
            }
        }
        for (&id, e) in self.sim().mobs.lock().unwrap().iter() {
            let m = &e.mob;
            if !m.alive() || !in_splash_box(pos, m.pos, m.size()) {
                continue;
            }
            let token = mob_token(id, m.species);
            if m.species == Species::Axolotl {
                wet.rehydrate.push(token.clone());
            }
            if near(m.pos) < SPLASH_SQ {
                if m.species.sensitive_to_water() {
                    wet.hurt.push(token.clone());
                }
                if e.environment.burning > 0 {
                    wet.extinguish.push(token);
                }
            }
        }
        // Попадание в блок: клетка `block` и пустая клетка перед ней.
        let front = pos.map(|c| c.floor() as i32);
        if self.wants(Event::WaterBottleSplash) {
            let reply = self.sync_event(Event::WaterBottleSplash, || {
                let hit = direct.map_or_else(|| "-".into(), |u| self.token_of(u.as_u128()));
                let at = block.map_or_else(
                    || "- - - -".into(),
                    |b| format!("{} {}", world_events::xyz(b), face_towards(b, front)),
                );
                format!(
                    "{} {hit} {at}\n{}\n{}\n{}\n{}",
                    point(pos),
                    self.splash_item_line(extra),
                    wet.hurt.join(";"),
                    wet.extinguish.join(";"),
                    wet.rehydrate.join(";")
                )
            });
            match reply.as_deref() {
                Some("c") => return,
                Some(r) if !r.is_empty() => {
                    let mut lines = r.split('\n');
                    let mut list = || -> Vec<String> {
                        lines
                            .next()
                            .unwrap_or("")
                            .split(';')
                            .filter(|t| !t.is_empty())
                            .map(str::to_owned)
                            .collect()
                    };
                    wet = Wet {
                        hurt: list(),
                        extinguish: list(),
                        rehydrate: list(),
                    };
                }
                _ => {}
            }
        }
        if let Some(hit) = block {
            for cell in douse_cells(hit, front) {
                self.douse_fire(cell, owner);
            }
        }
        for token in &wet.hurt {
            if let Some(id) = mob_id(token) {
                let src = crate::mobs::Source::at(pos, owner.map(|o| o.as_u128()))
                    .kind("minecraft:indirect_magic");
                self.hurt_mob_by(id, 1.0, src);
                // `Enderman.hurtServer`: от зелья уходит и раненым, и целым.
                if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id)
                    && e.mob.species == Species::Enderman
                {
                    e.mob.enderman_flee(64, "INDIRECT");
                }
            }
        }
        for token in &wet.extinguish {
            if let Some(uuid) = token.strip_prefix("P:").and_then(|u| u.parse().ok()) {
                self.push_control(uuid, Control::Var(crate::live::Var::Fire, 0.0));
            } else if let Some(id) = mob_id(token) {
                self.extinguish_mob(id);
            }
        }
        let mut mobs = self.sim().mobs.lock().unwrap();
        for id in wet.rehydrate.iter().filter_map(|t| mob_id(t)) {
            if let Some(e) = mobs.get_mut(&id)
                && e.mob.species == Species::Axolotl
            {
                // `Axolotl.rehydrate`.
                e.mob.axolotl_air = (e.mob.axolotl_air + 1800).min(6000);
            }
        }
    }

    fn splash_item_line(&self, extra: u32) -> String {
        self.item_id("minecraft:splash_potion").map_or_else(
            || "-".into(),
            |item| {
                let mut stack = Stack::new(item, 1);
                stack.extra = extra;
                crate::stack_nbt::to_line(stack, "minecraft:splash_potion")
            },
        )
    }

    fn extinguish_mob(&self, id: i32) {
        let flags = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else {
                return;
            };
            e.environment.burning = 0;
            e.mob.on_fire = false;
            e.shared_bits()
        };
        self.hub.send_about(
            id,
            chunkwake_protocol::inventory::set_entity_flags(self.ids.set_entity_data, id, flags),
        );
    }

    /// `AbstractThrownPotion.douseFire`: огонь, свечи и костры.
    fn douse_fire(&self, pos: [i32; 3], owner: Option<Uuid>) {
        let Some(state) = self.block(pos) else {
            return;
        };
        let name = self.state_name(state);
        let fire = matches!(name, "minecraft:fire" | "minecraft:soul_fire");
        let candle =
            name.contains("candle") && self.survival.placement.prop(state, "lit") == Some("true");
        let campfire = name.ends_with("campfire")
            && self.survival.placement.prop(state, "lit") == Some("true");
        if !(fire || candle || campfire) {
            return;
        }
        let next = if fire {
            Some(AIR)
        } else {
            self.survival.placement.with_prop(state, "lit", "false")
        };
        let Some(next) = next else {
            return;
        };
        if let Some(by) = owner
            && self.wants(Event::EntityChangeBlock)
            && self.entity_cancelled(Event::EntityChangeBlock, || {
                format!(
                    "{} {}\n{}",
                    self.token_of(by.as_u128()),
                    world_events::xyz(pos),
                    self.state_string(next)
                )
            })
        {
            return;
        }
        if campfire {
            self.douse_campfire(owner, pos, false);
            return;
        }
        let sound = if fire {
            "minecraft:block.fire.extinguish"
        } else {
            "minecraft:block.candle.extinguish"
        };
        self.block_sound(None, sound, pos, 1.0, 1.0);
        self.set_block(pos, next);
        self.wake_near(pos);
    }

    /// Спросить про отложенные телепорты эндерменов до тика
    /// (`EndermanEscapeEvent`): отменённый не случится.
    pub(super) fn veto_enderman_escapes(&self) {
        if !self.wants(Event::EndermanEscape) {
            return;
        }
        let asked: Vec<(i32, &'static str)> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| e.mob.enderman_teleport && !e.mob.enderman_escape.is_empty())
            .map(|(&id, e)| (id, e.mob.enderman_escape))
            .collect();
        for (id, reason) in asked {
            let cancelled = self.entity_cancelled(Event::EndermanEscape, || {
                format!("{} {reason}", mob_token(id, Species::Enderman))
            });
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
                e.mob.enderman_escape = "";
                if cancelled {
                    e.mob.enderman_teleport = false;
                    e.mob.enderman_teleport_attempts = 0;
                }
            }
        }
    }

    /// `EntityEffectTickEvent` мобов: пульс, который случится в этом тике,
    /// спрашивается до него (под замком `mobs` плагинов не звать).
    pub(super) fn veto_mob_effects(&self) {
        if !self.wants(Event::EntityEffectTick) {
            return;
        }
        let kinds = self.effect_kinds();
        let due: Vec<(i32, Species, u8, i32, u8)> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| e.mob.alive() && !e.mob.effects.is_empty())
            .flat_map(|(&id, e)| {
                e.mob.effects.iter().filter_map(move |f| {
                    due_pulse(kinds, f).map(|bit| (id, e.mob.species, bit, f.id, f.amplifier))
                })
            })
            .collect();
        for (id, species, bit, effect, amplifier) in due {
            let Some(name) = self.effect_name(effect) else {
                continue;
            };
            if self.entity_cancelled(Event::EntityEffectTick, || {
                format!("{} {name} {amplifier}", mob_token(id, species))
            }) && let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id)
            {
                e.mob.effect_veto |= bit;
            }
        }
    }

    /// После тика ИИ: `BatToggleSleepEvent` и `EndermanAttackPlayerEvent` с
    /// откатом. `true` — мобa показать заново.
    pub(super) fn small_mob_checks(
        &self,
        id: i32,
        was_resting: bool,
        outs: &mut Vec<(i32, Out)>,
    ) -> bool {
        let Some((species, resting, stare)) =
            self.sim().mobs.lock().unwrap().get_mut(&id).map(|e| {
                (
                    e.mob.species,
                    e.mob.bat_resting,
                    e.mob.enderman_stare.take(),
                )
            })
        else {
            return false;
        };
        let edit = |f: &dyn Fn(&mut Mob)| {
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
                f(&mut e.mob);
            }
        };
        let mut resync = false;
        if species == Species::Bat
            && resting != was_resting
            && self.wants(Event::BatToggleSleep)
            && self.entity_cancelled(Event::BatToggleSleep, || {
                format!("{} {}", mob_token(id, species), u8::from(!resting))
            })
        {
            edit(&|m| m.bat_resting = was_resting);
            outs.retain(|(i, o)| *i != id || *o != Out::BatTakeoff);
            resync = true;
        }
        if let Some(player) = stare
            && self.wants(Event::EndermanAttackPlayer)
            && self.entity_cancelled(Event::EndermanAttackPlayer, || {
                format!("{} P:{}", mob_token(id, species), Uuid::from_u128(player))
            })
        {
            edit(&|m| {
                m.enderman_spared = Some(player);
                if m.target == Some(player) {
                    m.target = None;
                    m.angry_at = None;
                }
            });
            resync = true;
        }
        resync
    }

    /// `TamableAnimal.die`: хозяину в сети — сообщение о смерти питомца
    /// (`TameableDeathMessageEvent`).
    pub(super) fn pet_death_message(&self, id: i32, m: &Mob) {
        let Some(owner) = m.owner.filter(|_| m.tamed).map(Uuid::from_u128) else {
            return;
        };
        if !self.rule_flag("show_death_messages")
            || !self.hub.players.lock().unwrap().contains_key(&owner)
        {
            return;
        }
        let victim = m.custom_name.as_ref().map_or_else(
            || serde_json::json!({"translate": format!("entity.minecraft.{}", m.species.short())}),
            |name| serde_json::json!(name),
        );
        let attacker = m
            .last_hurt_by
            .and_then(|(by, _)| self.fighter(by).map(|(name, _)| (by, name)));
        let by_player = attacker.as_ref().is_some_and(|(by, _)| {
            self.hub
                .players
                .lock()
                .unwrap()
                .contains_key(&Uuid::from_u128(*by))
        });
        let mut message = pet_message(m.last_damage_kind, by_player, victim, attacker.map(|a| a.1));
        if self.wants(Event::TameableDeathMessage) {
            let reply = self.sync_event(Event::TameableDeathMessage, || {
                format!("{}\n{message}", mob_token(id, m.species))
            });
            match reply.as_deref() {
                Some("c") => return,
                Some(r) if !r.is_empty() => {
                    message = serde_json::from_str(r).unwrap_or(message);
                }
                _ => {}
            }
        }
        self.send_to(
            owner,
            text::system_chat_json(self.ids.system_chat, &message.to_string(), false),
        );
    }

    /// `Bat` сорвалась с потолка: `levelEvent 1025`.
    pub(super) fn bat_takeoff(&self, id: i32) {
        let Some(pos) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .filter(|e| !e.mob.silent)
            .map(|e| e.mob.pos.map(|c| c.floor() as i32))
        else {
            return;
        };
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 1025, pos, 0, false),
        );
    }

    /// `Shulker.hitByShulkerBullet`: копия на прежнем месте
    /// (`ShulkerDuplicateEvent`).
    pub(super) fn shulker_split(&self, parent: i32, at: [f64; 3]) {
        let (color, near) = {
            let mobs = self.sim().mobs.lock().unwrap();
            let Some(color) = mobs.get(&parent).map(|e| e.mob.shulker_color) else {
                return;
            };
            // Шалкеры в коробке родителя, раздутой на 8 (с ним самим).
            let near = mobs
                .values()
                .filter(|e| e.mob.species == Species::Shulker && e.mob.alive())
                .filter(|e| (0..3).all(|i| (e.mob.pos[i] - at[i]).abs() < 9.0))
                .count();
            (color, near)
        };
        if !shulker_splits(near, rand::random()) {
            return;
        }
        let Some(id) =
            self.spawn_mob_with(Species::Shulker, at, 0.0, false, Some("BREEDING"), |m| {
                m.shulker_color = color
            })
        else {
            return;
        };
        if self.wants(Event::ShulkerDuplicate)
            && self.entity_cancelled(Event::ShulkerDuplicate, || {
                format!(
                    "{} {}",
                    mob_token(id, Species::Shulker),
                    mob_token(parent, Species::Shulker)
                )
            })
        {
            self.sim().mobs.lock().unwrap().remove(&id);
            self.hub.remove_tracked(&[id]);
        }
    }

    /// `DragonStrafePlayerPhase`: выстрел драконьим шаром из пасти
    /// (`EnderDragonShootFireballEvent`).
    pub(super) fn mob_dragon_fireball(&self, id: i32, target: Uuid) {
        let Some((from, uuid, pos, silent)) = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
            let m = &e.mob;
            (crate::mobs::dragon_mouth(m), m.uuid, m.pos, m.silent)
        }) else {
            return;
        };
        let Some(feet) = self.hub.players.lock().unwrap().get(&target).map(|p| p.pos) else {
            return;
        };
        let d = [
            feet[0] - from[0],
            feet[1] + crate::mobs::PLAYER_SIZE.1 / 2.0 - from[1],
            feet[2] - from[2],
        ];
        let len = d.iter().map(|v| v * v).sum::<f64>().max(1e-9).sqrt();
        let mut arrow = crate::arrows::Arrow::flight(from, d.map(|v| v / len * 0.1), false);
        arrow.thrown_kind = Some(crate::arrows::ThrownKind::DragonFireball);
        arrow.owner = Some(Uuid::from_u128(uuid));
        arrow.creative_only = true;
        let ty = self
            .survival
            .entity_types
            .get("minecraft:dragon_fireball")
            .copied()
            .unwrap_or(self.survival.arrow_entity_type);
        let shot = self.hold_shot(arrow);
        if self.wants(Event::DragonShootFireball)
            && self.entity_cancelled(Event::DragonShootFireball, || {
                format!("{} {}", self.event_entity(id), self.shot_token(shot))
            })
        {
            self.drop_shot(shot);
            return;
        }
        self.release_shot(shot, ty);
        if silent {
            return;
        }
        self.hub.send(
            None,
            play::level_event(
                self.ids.level_event,
                1017,
                pos.map(|c| c.floor() as i32),
                0,
                false,
            ),
        );
    }

    /// `DragonFireball.onHit`: облако дыхания (`EnderDragonFireballHitEvent`).
    pub(super) fn dragon_fireball_hit(&self, shot: i32, pos: [f64; 3]) {
        // Игроки собираются до захвата мобов: тик мобов берёт эти замки
        // в обратном порядке.
        let players: Vec<_> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.collects)
            .map(|p| {
                (
                    format!("P:{}", p.entry.uuid),
                    p.pos,
                    crate::mobs::PLAYER_SIZE,
                )
            })
            .collect();
        // Облако садится на первую живую цель ближе 4 блоков.
        let targets: Vec<(String, [f64; 3])> = players
            .into_iter()
            .chain(
                self.sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(_, e)| e.mob.alive() && e.mob.species != Species::EnderDragon)
                    .map(|(&id, e)| (mob_token(id, e.mob.species), e.mob.pos, e.mob.size())),
            )
            .filter(|(_, feet, size)| in_splash_box(pos, *feet, *size))
            .map(|(token, feet, _)| (token, feet))
            .collect();
        let at = targets
            .iter()
            .find(|(_, feet)| (0..3).map(|i| (feet[i] - pos[i]).powi(2)).sum::<f64>() < SPLASH_SQ)
            .map_or(pos, |t| t.1);
        let cloud = self.spawn_fireball_cloud(at);
        if self.wants(Event::DragonFireballHit)
            && self.entity_cancelled(Event::DragonFireballHit, || {
                let list: Vec<&str> = targets.iter().map(|t| t.0.as_str()).collect();
                format!(
                    "{} {}\n{}",
                    self.object_token(shot, "minecraft:dragon_fireball"),
                    self.object_token(cloud, "minecraft:area_effect_cloud"),
                    list.join(";")
                )
            })
        {
            self.drop_cloud(cloud);
            return;
        }
        self.hub.send(
            None,
            play::level_event(
                self.ids.level_event,
                2006,
                pos.map(|c| c.floor() as i32),
                1,
                false,
            ),
        );
    }
}

fn point([x, y, z]: [f64; 3]) -> String {
    format!("{x} {y} {z}")
}

/// Бит [`Mob::effect_veto`] эффекта, чей пульс выпадает на этот тик.
fn due_pulse(kinds: crate::survival::EffectKinds, f: &crate::survival::Effect) -> Option<u8> {
    [
        (kinds.regeneration, 50, 1),
        (kinds.poison, 25, 2),
        (kinds.wither, 40, 4),
    ]
    .into_iter()
    .find(|&(kind, every, _)| {
        kind == Some(f.id)
            && chunkwake_mechanics::survival::effect_due(f.duration, f.age, every, f.amplifier)
    })
    .map(|(_, _, bit)| bit)
}

/// `CombatTracker.getDeathMessage` для питомца: ключ по типу урона и
/// последнему обидчику.
fn pet_message(
    kind: &str,
    by_player: bool,
    victim: serde_json::Value,
    attacker: Option<serde_json::Value>,
) -> serde_json::Value {
    let key = if kind.is_empty() && attacker.is_some() {
        if by_player {
            "death.attack.player".to_owned()
        } else {
            "death.attack.mob".to_owned()
        }
    } else {
        let kind = if kind.is_empty() {
            "minecraft:generic"
        } else {
            kind
        };
        Cause::from_damage_type(kind).death_key().to_string()
    };
    let mut with = vec![victim];
    with.extend(attacker.filter(|_| key.ends_with(".mob") || key.ends_with(".player")));
    serde_json::json!({"translate": key, "with": with})
}

/// Id моба из токена `M:<id>:<вид>`.
fn mob_id(token: &str) -> Option<i32> {
    token.strip_prefix("M:")?.split(':').next()?.parse().ok()
}

/// Грань блока `block`, перед которой лежит клетка `front` (имя `BlockFace`).
fn face_towards(block: [i32; 3], front: [i32; 3]) -> &'static str {
    let d = [0, 1, 2].map(|i| front[i] - block[i]);
    let axis = (0..3).max_by_key(|&i| d[i].abs()).unwrap_or(1);
    match (axis, d[axis] < 0) {
        (0, false) => "EAST",
        (0, true) => "WEST",
        (2, false) => "SOUTH",
        (2, true) => "NORTH",
        (_, true) => "DOWN",
        _ => "UP",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_splash_box_and_sensitivity() {
        let size = (0.6, 1.8);
        assert!(in_splash_box([0.0, 64.0, 0.0], [3.9, 64.0, 0.0], size));
        assert!(!in_splash_box([0.0, 64.0, 0.0], [4.5, 64.0, 0.0], size));
        assert!(!in_splash_box([0.0, 64.0, 0.0], [0.0, 67.0, 0.0], size));
        assert!(Species::Blaze.sensitive_to_water() && Species::Strider.sensitive_to_water());
        assert!(!Species::Zombie.sensitive_to_water());
    }

    #[test]
    fn shulker_split_gets_rarer_in_a_crowd() {
        assert!(shulker_splits(1, 0.0));
        assert!(!shulker_splits(3, 0.39) && shulker_splits(3, 0.41));
        assert!(!shulker_splits(6, 0.999));
    }

    #[test]
    fn water_douses_around_the_hit_face() {
        let cells = douse_cells([0, 63, 0], [0, 64, 0]);
        assert_eq!(cells[0], [0, 64, 0]);
        assert_eq!(cells[1], [0, 63, 0]);
        assert!(cells.contains(&[1, 64, 0]) && cells.contains(&[0, 64, -1]));
        assert_eq!(face_towards([0, 63, 0], [0, 64, 0]), "UP");
        assert_eq!(face_towards([5, 64, 0], [4, 64, 0]), "WEST");
    }

    #[test]
    fn pet_death_message_keys() {
        let m = pet_message("", false, "Rex".into(), Some("Zombie".into()));
        assert_eq!(m["translate"], "death.attack.mob");
        assert_eq!(m["with"].as_array().unwrap().len(), 2);
        let m = pet_message("minecraft:lava", false, "Rex".into(), None);
        assert_eq!(m["translate"], "death.attack.lava");
    }

    #[test]
    fn hits_wake_bats_and_split_open_shulkers() {
        let mut bat = Mob::new(Species::Bat, [0.5, 64.0, 0.5], 1);
        assert!(bat.bat_resting);
        crate::mobs::hurt(&mut bat, 1.0, crate::mobs::Source::at([0.0; 3], None), 0.0);
        assert!(bat.bat_disturbed);
        let mut shulker = Mob::new(Species::Shulker, [0.5, 64.0, 0.5], 2);
        shulker.shulker_peek = 100;
        let bullet = crate::mobs::Source::at([0.0; 3], None)
            .kind("minecraft:mob_projectile")
            .via(Some((7, "minecraft:shulker_bullet")));
        crate::mobs::hurt(&mut shulker, 4.0, bullet, 0.0);
        assert!(shulker.shulker_hit);
    }

    #[test]
    fn mob_tokens_give_ids() {
        assert_eq!(mob_id("M:42:blaze"), Some(42));
        assert_eq!(mob_id("P:00000000-0000-0000-0000-000000000000"), None);
    }
}
