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
/// Голова, шея и туловище дракона (`EnderDragonPart`): ими он ломает блоки.
fn dragon_boxes(pos: [f64; 3], yaw: f32) -> [([f64; 3], [f64; 3]); 3] {
    let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
    [(6.5, 1.0, 1.0), (5.5, 3.0, 3.0), (0.5, 5.0, 3.0)].map(|(ahead, width, height)| {
        let (x, z) = (pos[0] - sin * ahead, pos[2] + cos * ahead);
        let half = width / 2.0;
        (
            [x - half, pos[1], z - half],
            [x + half, pos[1] + height, z + half],
        )
    })
}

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
        self.tick_boss_walls();
    }

    /// `WitherBoss.customServerAiStep` и `EnderDragon.checkWalls`: визер через
    /// секунду после удара ломает всё вокруг себя с дропом, дракон на лету
    /// стирает блоки, которых касаются голова, шея и туловище.
    fn tick_boss_walls(&self) {
        use crate::mobs::Species;
        let griefing = self.vars.flag("mob_griefing");
        let mut withers = Vec::new();
        let mut bursts = Vec::new();
        let mut dragons = Vec::new();
        for (&id, e) in self.sim().mobs.lock().unwrap().iter_mut() {
            let m = &mut e.mob;
            if !matches!(m.species, Species::Wither | Species::EnderDragon) || !m.alive() || m.no_ai
            {
                continue;
            }
            if m.species == Species::EnderDragon {
                dragons.push((id, m.pos, dragon_boxes(m.pos, m.yaw)));
            } else if std::mem::take(&mut m.wither_burst) {
                bursts.push((id, m.pos, m.eye()));
            } else if m.wither_invul == 0 && m.wither_break > 0 {
                m.wither_break -= 1;
                if m.wither_break == 0 && griefing {
                    withers.push((id, m.uuid, m.pos.map(|v| v.floor() as i32)));
                }
            }
        }
        for (id, pos, eye) in bursts {
            let token = self.blast_token(|| entity_events::mob_token(id, Species::Wither));
            if let Some((power, fire)) = self.prime_explosion(&token, 7.0, false) {
                entity_events::as_exploder(token, fire, || {
                    let mob = Some("minecraft:wither");
                    self.explode_full(
                        eye, power, false, fire, None, mob, None, true, None, None, None,
                    );
                });
            }
            // `globalLevelEvent`: рёв появления слышен всем.
            let at = pos.map(|v| v.floor() as i32);
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 1023, at, 0, true),
            );
        }
        for (id, uuid, at) in withers {
            self.wither_break_around(id, uuid, at);
        }
        for (id, at, boxes) in dragons {
            let in_wall = self.dragon_break(id, at, &boxes, griefing);
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
                e.mob.dragon_in_wall = in_wall;
            }
        }
    }

    fn state_tagged(&self, tag: &str, state: u32) -> bool {
        self.survival
            .block_tags
            .get(tag)
            .is_some_and(|set| set.contains(self.state_name(state)))
    }

    fn wither_break_around(&self, id: i32, uuid: u128, at: [i32; 3]) {
        let uuid = Uuid::from_u128(uuid);
        let mut broke = false;
        for x in -1..=1 {
            for y in 0..=3 {
                for z in -1..=1 {
                    let pos = [at[0] + x, at[1] + y, at[2] + z];
                    let Some(state) = self.block(pos).filter(|&s| {
                        let name = self.state_name(s);
                        !name.ends_with(":air")
                            && !matches!(name, "minecraft:water" | "minecraft:lava")
                            && !self.state_tagged("minecraft:wither_immune", s)
                    }) else {
                        continue;
                    };
                    // `destroyBlock`: на месте затопленного блока остаётся вода.
                    let left = (self.survival.placement.prop(state, "waterlogged") == Some("true"))
                        .then(|| self.survival.block_defaults.get("minecraft:water").copied())
                        .flatten()
                        .unwrap_or(AIR);
                    if self.wants(Event::EntityChangeBlock)
                        && self.entity_cancelled(Event::EntityChangeBlock, || {
                            format!(
                                "{} {}\n{}",
                                entity_events::mob_token(id, crate::mobs::Species::Wither),
                                super::world_events::xyz(pos),
                                self.state_string(left)
                            )
                        })
                    {
                        continue;
                    }
                    self.break_drops(pos);
                    self.set_block(pos, left);
                    let center = pos.map(|v| f64::from(v) + 0.5);
                    self.emit_vibration_from(center, "minecraft:block_destroy", uuid);
                    broke = true;
                }
            }
        }
        if broke {
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 1022, at, 0, false),
            );
        }
    }

    /// Ломает блоки в `boxes`; `true` — задел несокрушимое (`inWall`).
    fn dragon_break(
        &self,
        id: i32,
        center: [f64; 3],
        boxes: &[([f64; 3], [f64; 3])],
        griefing: bool,
    ) -> bool {
        let mut in_wall = false;
        for (min, max) in boxes {
            let (lo, hi) = (min.map(|v| v.floor() as i32), max.map(|v| v.floor() as i32));
            let mut broken = Vec::new();
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        let pos = [x, y, z];
                        let Some(state) = self.block(pos).filter(|&s| {
                            !self.state_name(s).ends_with(":air")
                                && !self.state_tagged("minecraft:dragon_transparent", s)
                        }) else {
                            continue;
                        };
                        if griefing && !self.state_tagged("minecraft:dragon_immune", state) {
                            broken.push(pos);
                        } else {
                            in_wall = true;
                        }
                    }
                }
            }
            if broken.is_empty() {
                continue;
            }
            // Paper: `EntityExplodeEvent` с нулевым `yield` — без дропа.
            let mut drop = 0.0;
            if self.wants(Event::EntityExplode) {
                let token = entity_events::mob_token(id, crate::mobs::Species::EnderDragon);
                let (cancelled, rate, left) = self.entity_explode(&token, center, 0.0, broken);
                if cancelled {
                    continue;
                }
                (drop, broken) = (rate, left);
            }
            for pos in broken {
                if drop > 0.0 {
                    self.break_drops(pos);
                }
                self.set_block(pos, AIR);
            }
            let at = std::array::from_fn(|i| {
                lo[i] + (rand::random::<u32>() % (hi[i] - lo[i] + 1) as u32) as i32
            });
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 2008, at, 0, false),
            );
        }
        in_wall
    }

    /// Общий список живых боссов нужного вида.
    fn boss_list(&self, species: crate::mobs::Species) -> Vec<(u128, [f64; 3], f32)> {
        self.sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .filter(|e| e.mob.species == species && e.mob.alive())
            .map(|e| {
                let m = &e.mob;
                // Пока визер неуязвим, полоса показывает, сколько ещё ждать.
                let shown = if m.wither_invul > 0 {
                    let left = m.wither_invul as f32 / crate::mobs::WITHER_SPAWN_TICKS as f32;
                    m.max_health() * (1.0 - left)
                } else {
                    m.health
                };
                (m.uuid, m.pos, shown)
            })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragon_parts_lie_ahead_of_the_body() {
        // Курс 0 — на юг (+Z): голова впереди туловища.
        let [head, neck, body] = dragon_boxes([0.0, 80.0, 0.0], 0.0);
        assert_eq!(head, ([-0.5, 80.0, 6.0], [0.5, 81.0, 7.0]));
        assert_eq!(neck, ([-1.5, 80.0, 4.0], [1.5, 83.0, 7.0]));
        assert_eq!(body, ([-2.5, 80.0, -2.0], [2.5, 83.0, 3.0]));
        // Курс 90 — на запад.
        let [head, ..] = dragon_boxes([0.0, 80.0, 0.0], 90.0);
        assert!((head.0[0] + 7.0).abs() < 1e-9 && (head.0[2] + 0.5).abs() < 1e-9);
    }
}
