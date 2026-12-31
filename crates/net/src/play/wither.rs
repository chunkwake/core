//! Визер (`WitherBoss`): босс-бар `entity.minecraft.wither`, полёт и черепа.
//!
//! Босс-бар видят игроки, которым виден визер, прогресс — доля здоровья; при смерти
//! визера бар снимается. Череп (`minecraft:wither_skull`) летит со скоростью
//! 0.4 без гравитации, при попадании в блок/сущность взрывается (сила 1,
//! `mobGriefing`) и наносит 8 урона прямой цели.

use super::dragon::Sweep;
use super::*;
use std::collections::HashSet;

/// `EntityTypes.WITHER.clientTrackingRange(10)`: бар видит тот, кому виден визер.
const BAR_RANGE: f64 = 160.0;

/// Имя на полосе: своё у босса или перевод `key`.
pub(super) fn bar_name(custom: Option<&str>, key: &str) -> serde_json::Value {
    match custom {
        Some(name) => {
            serde_json::from_str(name).unwrap_or_else(|_| serde_json::Value::String(name.into()))
        }
        None => serde_json::json!({ "translate": key }),
    }
}

/// Визер для полосы: UUID, место, доля здоровья и своё имя.
type Boss = (u128, [f64; 3], f32, Option<String>);

pub(crate) struct WitherBar {
    bar: Uuid,
    players: HashSet<Uuid>,
    progress: f32,
    name: Option<String>,
}

#[own_unit]
impl PlayPlan {
    /// Тик боссов: босс-бары визера и дракона, черепа визера.
    pub(super) fn tick_bosses(&self) {
        self.tick_wither_bars();
        self.tick_boss_walls();
    }

    /// `WitherBoss.customServerAiStep` и `EnderDragon.checkWalls`: визер через
    /// секунду после удара ломает всё вокруг себя с дропом, дракон на лету
    /// стирает блоки, которых касаются голова, шея и туловище.
    fn tick_boss_walls(&self) {
        use crate::mobs::Species;
        let griefing = self.rule_flag("mob_griefing");
        let mut withers = Vec::new();
        let mut bursts = Vec::new();
        let mut dragons = Vec::new();
        let mut dying = Vec::new();
        let mut heads = Vec::new();
        for (&id, e) in self.sim().mobs.lock().unwrap().iter_mut() {
            let m = &mut e.mob;
            if m.species == Species::EnderDragon && m.death_time > 0 {
                dying.push((m.uuid, m.pos, m.death_time, m.silent));
            }
            if !matches!(m.species, Species::Wither | Species::EnderDragon) || !m.alive() || m.no_ai
            {
                continue;
            }
            if let Some(h) = &m.wither_heads {
                heads.push((id, h.targets));
            }
            if m.species == Species::EnderDragon {
                // `wasHurtRecently`: только что раненный никого не задевает.
                let calm = m.invulnerable <= m.invulnerable_duration / 2;
                dragons.push((id, Sweep::of(m, calm)));
            } else if std::mem::take(&mut m.wither_burst) {
                bursts.push((id, m.uuid, m.pos, m.eye(), m.silent));
            } else if m.wither_invul == 0 && m.wither_break > 0 {
                m.wither_break -= 1;
                if m.wither_break == 0 && griefing {
                    withers.push((id, m.uuid, m.pos.map(|v| v.floor() as i32), m.silent));
                }
            }
        }
        self.wither_gaze(heads);
        for (id, uuid, pos, eye, silent) in bursts {
            let token = self.blast_token(|| entity_events::mob_token(id, Species::Wither));
            if let Some((power, fire)) = self.prime_explosion(&token, 7.0, false) {
                entity_events::as_exploder(token, fire, || {
                    // Сам визер — источник: свой взрыв его не ранит.
                    self.explode_self(eye, power, "minecraft:wither", uuid, false);
                });
            }
            if silent {
                continue;
            }
            // `globalLevelEvent`: рёв появления слышен всем.
            let at = pos.map(|v| v.floor() as i32);
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 1023, at, 0, true),
            );
        }
        for (id, uuid, at, silent) in withers {
            self.wither_break_around(id, uuid, at, silent);
        }
        for (uuid, pos, time, silent) in dying {
            self.dragon_throes(uuid, pos, time as i32, silent);
        }
        for (id, sweep) in dragons {
            if sweep.calm {
                self.dragon_sweep(&sweep);
            }
            let in_wall = self.dragon_break(id, sweep.pos, &sweep.walls(), griefing);
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
                e.mob.dragon_in_wall = in_wall;
            }
        }
    }

    pub(super) fn state_tagged(&self, tag: &str, state: u32) -> bool {
        self.survival
            .block_tags
            .get(tag)
            .is_some_and(|set| set.contains(self.state_name(state)))
    }

    fn wither_break_around(&self, id: i32, uuid: u128, at: [i32; 3], silent: bool) {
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
        if broke && !silent {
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

    /// `ServerBossEvent` визера: ADD/UPDATE/REMOVE по игрокам, которым он виден.
    fn tick_wither_bars(&self) {
        let bosses: Vec<Boss> = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.values()
                .map(|e| &e.mob)
                .filter(|m| m.species == crate::mobs::Species::Wither && m.alive())
                .map(|m| {
                    // Пока визер неуязвим, полоса показывает, сколько ещё ждать.
                    let shown = if m.wither_invul > 0 {
                        1.0 - m.wither_invul as f32 / crate::mobs::WITHER_SPAWN_TICKS as f32
                    } else {
                        m.health / m.max_health()
                    };
                    let name = m.custom_name.clone();
                    (m.uuid, m.pos, shown.clamp(0.0, 1.0), name)
                })
                .collect()
        };
        let mut bars = self.sim().wither_bars.lock().unwrap();
        if bosses.is_empty() && bars.is_empty() {
            return;
        }
        let view = f64::from(self.view_radius.load(Ordering::Relaxed) * 16);
        let range = BAR_RANGE.min(view);
        let dim = self.active_dim();
        let players: Vec<(Uuid, [f64; 3])> = self
            .live
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, l)| l.dimension == dim)
            .map(|(&uuid, l)| (uuid, l.pos))
            .collect();
        let id = self.ids.boss_event;
        let key = "entity.minecraft.wither";
        let mut packets: Vec<(Uuid, Vec<u8>)> = Vec::new();
        for (uuid, pos, progress, name) in &bosses {
            let bar = bars.entry(*uuid).or_insert_with(|| WitherBar {
                bar: Uuid::from_u128(*uuid ^ 0x424f_5353_0000_0000_0000_0000_0000_0000),
                players: HashSet::new(),
                progress: *progress,
                name: name.clone(),
            });
            let near: HashSet<Uuid> = players
                .iter()
                .filter(|(_, p)| (p[0] - pos[0]).hypot(p[2] - pos[2]) <= range)
                .map(|(u, _)| *u)
                .collect();
            let renamed = bar.name != *name;
            let moved = (progress - bar.progress).abs() > 0.001;
            if renamed {
                bar.name.clone_from(name);
            }
            if moved {
                bar.progress = *progress;
            }
            let title = bar_name(name.as_deref(), key);
            for &player in bar.players.difference(&near) {
                packets.push((player, play::boss_event_remove(id, bar.bar)));
            }
            for &player in &near {
                if !bar.players.contains(&player) {
                    // `setDarkenScreen(true)`, фиолетовая.
                    let add = play::boss_event_add(id, bar.bar, &title, *progress, 5, 0, 1);
                    packets.push((player, add));
                    continue;
                }
                if moved {
                    packets.push((player, play::boss_event_progress(id, bar.bar, *progress)));
                }
                if renamed {
                    packets.push((player, play::boss_event_name(id, bar.bar, &title)));
                }
            }
            bar.players = near;
        }
        bars.retain(|uuid, bar| {
            let alive = bosses.iter().any(|b| b.0 == *uuid);
            if !alive {
                for &player in &bar.players {
                    packets.push((player, play::boss_event_remove(id, bar.bar)));
                }
            }
            alive
        });
        drop(bars);
        for (player, packet) in packets {
            self.send_to(player, packet);
        }
    }

    /// `WitherBoss.performRangedAttack(head, target)`: в середину цели; средняя
    /// голова изредка (1 к 1000) плюётся синим черепом.
    pub(super) fn wither_shoot(&self, id: i32, head: usize, target: Uuid) {
        let who = target.as_u128();
        let player = self.hub.players.lock().unwrap().get(&target).map(|p| {
            let [x, y, z] = p.pos;
            [x, y + crate::mobs::PLAYER_EYE * 0.5, z]
        });
        let Some(to) = player.or_else(|| self.middle_of(who)) else {
            return;
        };
        let blue = head == 0 && rand::random::<f32>() < 0.001;
        self.wither_skull_at(id, head, to, blue);
    }

    /// Точка на половине высоты глаз моба или жителя.
    fn middle_of(&self, uuid: u128) -> Option<[f64; 3]> {
        if let Some(id) = self.villager_by_uuid(uuid) {
            let v = self.sim().villagers.lock().unwrap().get(&id)?.pos;
            return Some([v[0], v[1] + 0.81, v[2]]);
        }
        let mobs = self.sim().mobs.lock().unwrap();
        let m = &mobs.values().find(|e| e.mob.uuid == uuid)?.mob;
        Some([m.pos[0], m.pos[1] + m.eye_height() * 0.5, m.pos[2]])
    }

    /// Череп из головы `head` в точку; `blue` — `setDangerous`.
    pub(super) fn wither_skull_at(&self, id: i32, head: usize, to: [f64; 3], blue: bool) {
        let mobs = self.sim().mobs.lock().unwrap();
        let Some(m) = mobs.get(&id).map(|e| &e.mob) else {
            return;
        };
        let (uuid, from, feet, silent) = (m.uuid, m.wither_head(head), m.pos, m.silent);
        drop(mobs);
        let Some(&ty) = self.survival.entity_types.get("minecraft:wither_skull") else {
            return;
        };
        let d: [f64; 3] = std::array::from_fn(|i| to[i] - from[i]);
        let len = d.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-6);
        let kind = crate::arrows::ThrownKind::WitherSkull;
        let vel = d.map(|v| v / len * crate::arrows::ACCEL);
        let mut skull = self.thrown_shot(from, vel, kind, None);
        skull.owner = Some(Uuid::from_u128(uuid));
        skull.dangerous = blue;
        self.launch(ty, skull);
        if !silent {
            let at = feet.map(|c| c.floor() as i32);
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 1024, at, 0, false),
            );
        }
    }

    /// Номера сущностей, на которые смотрят головы: клиент крутит их сам.
    fn wither_gaze(&self, heads: Vec<(i32, [Option<u128>; 3])>) {
        for (id, targets) in heads {
            let ids = targets.map(|t| {
                t.and_then(|t| {
                    let player = {
                        let players = self.hub.players.lock().unwrap();
                        players.get(&Uuid::from_u128(t)).map(|p| p.entity_id)
                    };
                    player.or_else(|| self.villager_by_uuid(t)).or_else(|| {
                        let mobs = self.sim().mobs.lock().unwrap();
                        mobs.iter().find(|(_, e)| e.mob.uuid == t).map(|(&i, _)| i)
                    })
                })
                .unwrap_or(0)
            });
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
                e.mob.wither_target_ids = ids;
            }
        }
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
        if let Some((id, _)) = struck {
            self.show_hurt(id);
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
        let placed = if self.rule_flag("mob_griefing")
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
