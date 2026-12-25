//! Визер (`WitherBoss`): босс-бар `entity.minecraft.wither`, полёт и черепа.
//!
//! Босс-бар видят игроки в 48 блоках, прогресс — `health / 300`; при смерти
//! визера бар снимается. Череп (`minecraft:wither_skull`) летит со скоростью
//! 0.4 без гравитации, при попадании в блок/сущность взрывается (сила 1,
//! `mobGriefing`) и наносит 8 урона прямой цели.

use super::*;
use crate::mobs::dist2;
use std::collections::HashSet;

/// `WitherBoss` — максимальное здоровье.
const WITHER_HEALTH: f32 = 300.0;
/// `EnderDragon` — максимальное здоровье.
const DRAGON_HEALTH: f32 = 200.0;
/// Дальность, на которой виден босс-бар.
const BAR_RANGE: f64 = 48.0;
pub(crate) struct WitherBar {
    bar: Uuid,
    players: HashSet<Uuid>,
    progress: f32,
}

#[own_unit]
impl PlayPlan {
    /// Тик боссов: босс-бары визера и дракона, черепа визера.
    pub(super) fn tick_bosses(&self) {
        self.tick_wither_bars();
        self.tick_dragon_bars();
    }

    /// Общий список живых боссов нужного вида.
    fn boss_list(&self, species: crate::mobs::Species) -> Vec<(u128, [f64; 3], f32)> {
        self.sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .filter(|e| e.mob.species == species && e.mob.alive())
            .map(|e| (e.mob.uuid, e.mob.pos, e.mob.health))
            .collect()
    }

    /// `ServerBossEvent`: ADD/UPDATE_PROGRESS/REMOVE по игрокам в радиусе.
    fn tick_boss_bars(
        &self,
        bars: &Mutex<FastMap<u128, WitherBar>>,
        mobs: &[(u128, [f64; 3], f32)],
        max_health: f32,
        color: i32,
        name: &str,
        range: f64,
    ) {
        let dim = self.active_dim();
        let players: Vec<(Uuid, [f64; 3])> = self
            .live
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, l)| l.dimension == dim && l.health > 0.0)
            .map(|(&uuid, l)| (uuid, l.pos))
            .collect();
        let mut packets: Vec<(Uuid, Vec<u8>)> = Vec::new();
        let mut bars = bars.lock().unwrap();
        for (uuid, pos, health) in mobs {
            let bar = bars.entry(*uuid).or_insert_with(|| WitherBar {
                bar: Uuid::from_u128(*uuid ^ 0x424f_5353_0000_0000_0000_0000_0000_0000),
                players: HashSet::new(),
                progress: -1.0,
            });
            let progress = (health / max_health).clamp(0.0, 1.0);
            let near: HashSet<Uuid> = players
                .iter()
                .filter(|(_, p)| dist2(*p, *pos) <= range * range)
                .map(|(u, _)| *u)
                .collect();
            let lost: Vec<Uuid> = bar.players.difference(&near).copied().collect();
            for player in lost {
                bar.players.remove(&player);
                packets.push((
                    player,
                    chunkwake_protocol::play::boss_event_remove(self.ids.boss_event, bar.bar),
                ));
            }
            for player in near {
                if bar.players.insert(player) {
                    packets.push((
                        player,
                        chunkwake_protocol::play::boss_event_add(
                            self.ids.boss_event,
                            bar.bar,
                            &serde_json::json!({"translate": name}),
                            progress,
                            color,
                            0,
                            // `WitherBoss`: `setDarkenScreen(true)`.
                            1,
                        ),
                    ));
                }
            }
            if (progress - bar.progress).abs() > 0.001 {
                bar.progress = progress;
                for player in &bar.players {
                    packets.push((
                        *player,
                        chunkwake_protocol::play::boss_event_progress(
                            self.ids.boss_event,
                            bar.bar,
                            progress,
                        ),
                    ));
                }
            }
        }
        let alive: HashSet<u128> = mobs.iter().map(|w| w.0).collect();
        let gone: Vec<u128> = bars
            .keys()
            .filter(|u| !alive.contains(u))
            .copied()
            .collect();
        for uuid in gone {
            if let Some(bar) = bars.remove(&uuid) {
                for player in bar.players {
                    packets.push((
                        player,
                        chunkwake_protocol::play::boss_event_remove(self.ids.boss_event, bar.bar),
                    ));
                }
            }
        }
        drop(bars);
        for (player, packet) in packets {
            self.send_to(player, packet);
        }
    }

    fn tick_wither_bars(&self) {
        let mobs = self.boss_list(crate::mobs::Species::Wither);
        self.tick_boss_bars(
            &self.sim().wither_bars,
            &mobs,
            WITHER_HEALTH,
            5,
            "entity.minecraft.wither",
            BAR_RANGE,
        );
    }

    fn tick_dragon_bars(&self) {
        let mobs = self.boss_list(crate::mobs::Species::EnderDragon);
        self.tick_boss_bars(
            &self.sim().dragon_bars,
            &mobs,
            DRAGON_HEALTH,
            0,
            "entity.minecraft.ender_dragon",
            128.0,
        );
    }

    /// `WitherBoss.performRangedAttack`: череп из глаз визера в цель.
    pub(super) fn mob_shoot_skull(&self, owner: i32, target: Uuid) {
        let Some((uuid, eye)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&owner)
            .map(|e| (e.mob.uuid, e.mob.eye()))
        else {
            return;
        };
        let Some(feet) = self.hub.players.lock().unwrap().get(&target).map(|p| p.pos) else {
            return;
        };
        let to = [feet[0], feet[1] + crate::mobs::PLAYER_SIZE.1 * 0.6, feet[2]];
        let Some(&ty) = self.survival.entity_types.get("minecraft:wither_skull") else {
            return;
        };
        let d: [f64; 3] = std::array::from_fn(|i| to[i] - eye[i]);
        let len = d.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-6);
        let kind = crate::arrows::ThrownKind::WitherSkull;
        let mut skull =
            self.thrown_shot(eye, d.map(|v| v / len * crate::arrows::ACCEL), kind, None);
        skull.owner = Some(Uuid::from_u128(uuid));
        self.launch(ty, skull);
        self.hub.send(
            None,
            play::level_event(
                self.ids.level_event,
                1024,
                eye.map(|c| c.floor() as i32),
                0,
                false,
            ),
        );
    }

    /// `WitherSkull.onHitEntity`: 8 урона от визера (убил — лечится на 5),
    /// без хозяина 5 магией; выжившему — иссушение II по сложности.
    pub(super) fn wither_skull_hit(
        &self,
        target: u128,
        player: Option<Uuid>,
        owner: Option<Uuid>,
        from: impl Fn([f64; 3]) -> [f64; 3],
        blame: survival::Blame,
    ) {
        let kind = if owner.is_some() {
            "minecraft:wither_skull"
        } else {
            "minecraft:magic"
        };
        let amount = if owner.is_some() { 8.0 } else { 5.0 };
        let ticks = match self.difficulty().id() {
            2 => 200,
            3 => 800,
            _ => 0,
        };
        let wither = self
            .survival
            .effects
            .get("minecraft:wither")
            .filter(|_| ticks > 0)
            .map(|&id| crate::survival::Effect::plain(id, 1, ticks));
        if let Some(uuid) = player {
            self.push_control(
                uuid,
                Control::Hurt(amount, Cause::Typed(kind), None, 0.0, 0, blame),
            );
            if let Some(effect) = wither {
                self.push_control(
                    uuid,
                    Control::Effect {
                        effect,
                        force: false,
                        command: false,
                    },
                );
            }
            return;
        }
        let mut struck = None;
        let mut rose = None;
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            if let Some((&id, e)) = mobs.iter_mut().find(|(_, e)| e.mob.uuid == target) {
                let source = match owner {
                    Some(o) => crate::mobs::Source::at(from(e.mob.pos), Some(o.as_u128()))
                        .kind(kind)
                        .via(blame.direct),
                    None => crate::mobs::Source::of(kind),
                };
                if let Some(died) = crate::mobs::hurt(&mut e.mob, amount, source, 0.4f32.into()) {
                    struck = Some((id, died));
                    if died {
                        rose = Some(e.mob.pos);
                    } else if let Some(effect) = wither {
                        e.mob.add_effect(effect);
                    }
                }
            }
            let boss = owner.and_then(|o| mobs.values_mut().find(|e| e.mob.uuid == o.as_u128()));
            match boss {
                Some(e) if rose.is_some() => {
                    e.mob.health = (e.mob.health + 5.0).min(e.mob.max_health());
                    if e.mob.species != crate::mobs::Species::Wither {
                        rose = None;
                    }
                }
                _ => rose = None,
            }
        }
        if let Some((id, died)) = struck {
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
            if died {
                self.hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, 3));
            }
            self.refresh_mob(id);
        }
        if let Some(at) = rose {
            self.create_wither_rose(at);
        }
    }

    /// `LivingEntity.createWitherRose`: посадить розу на блок из
    /// `#supports_wither_rose` или выронить её, если поставить некуда
    /// или выключен `mob_griefing`.
    fn create_wither_rose(&self, at: [f64; 3]) {
        let pos = [
            at[0].floor() as i32,
            at[1].floor() as i32,
            at[2].floor() as i32,
        ];
        let placed = if self.vars.flag("mob_griefing")
            && self
                .block(pos)
                .is_some_and(|s| self.state_name(s).ends_with(":air"))
            && self.block([pos[0], pos[1] - 1, pos[2]]).is_some_and(|s| {
                self.survival
                    .block_tags
                    .get("minecraft:supports_wither_rose")
                    .is_some_and(|set| set.contains(self.state_name(s)))
            })
            && let Some(&rose) = self.survival.block_defaults.get("minecraft:wither_rose")
        {
            self.set_block(pos, rose);
            true
        } else {
            false
        };
        if !placed && let Some(item) = self.item_id("minecraft:wither_rose") {
            self.drop_item(at, [0.0; 3], Stack::new(item, 1), Duration::ZERO);
        }
    }
}
