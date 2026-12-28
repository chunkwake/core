//! Бот, который ходит сам: физика [`Body`] поверх соединения.
//!
//! За тик он делает то же, что `LocalPlayer`: считает движение по клавишам и
//! шлёт ровно те пакеты, которые послал бы клиент (`sendChanges`), а
//! присланное сервером — телепорты, толчки, эффекты, блоки — меняет его тело и
//! мир.

use crate::body::{Attribute, Body, Keys};
use crate::terrain::{BlockBook, Terrain};
use crate::{Client, Event, err};
use chunkwake_data::packets::{Direction, PacketTable, State};
use chunkwake_protocol::play::{START_SPRINTING, STOP_SPRINTING, read_lp_vec3};
use chunkwake_protocol::{Reader, Writer};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// Реестры и номера пакетов: одни на всех ботов.
pub struct Rules {
    pub blocks: Arc<BlockBook>,
    attributes: Vec<String>,
    effects: Vec<String>,
    ids: PlayIds,
}

macro_rules! play_ids {
    ($($dir:ident { $($field:ident = $name:literal),* $(,)? })*) => {
        struct PlayIds { $($($field: i32,)*)* }

                impl PlayIds {
            fn load(t: &PacketTable) -> Result<Self, String> {
                Ok(Self {
                    $($($field: t
                        .id(State::Play, Direction::$dir, $name)
                        .map_err(|e| e.to_string())?,)*)*
                })
            }
        }
    };
}

play_ids! {
    Clientbound {
        level_chunk = "level_chunk_with_light",
        forget_chunk = "forget_level_chunk",
        login = "login",
        respawn = "respawn",
        position = "player_position",
        rotation = "player_rotation",
        set_motion = "set_entity_motion",
        add_motion = "add_entity_motion",
        abilities = "player_abilities",
        attributes = "update_attributes",
        effect = "update_mob_effect",
        remove_effect = "remove_mob_effect",
        health = "set_health",
    }
    Serverbound {
        sb_accept = "accept_teleportation",
        sb_input = "player_input",
        sb_command = "player_command",
        sb_abilities = "player_abilities",
        sb_pos = "move_player_pos",
        sb_pos_rot = "move_player_pos_rot",
        sb_rot = "move_player_rot",
        sb_status = "move_player_status_only",
        sb_tick_end = "client_tick_end",
    }
}

impl Rules {
    /// `root` — каталог данных ванили.
    pub fn load(root: &Path) -> Result<Arc<Self>, String> {
        let table =
            PacketTable::load(&root.join("reports/packets.json")).map_err(|e| e.to_string())?;
        let text =
            std::fs::read(root.join("reports/registries.json")).map_err(|e| e.to_string())?;
        let registries: serde_json::Value =
            serde_json::from_slice(&text).map_err(|e| e.to_string())?;
        let names = |registry: &str| -> Result<Vec<String>, String> {
            let entries = registries[registry]["entries"]
                .as_object()
                .ok_or_else(|| format!("нет реестра {registry}"))?;
            let mut names = vec![String::new(); entries.len()];
            for (name, entry) in entries {
                let id = entry["protocol_id"].as_u64().unwrap_or(u64::MAX) as usize;
                *names.get_mut(id).ok_or("номер вне реестра")? = name.clone();
            }
            Ok(names)
        };
        Ok(Arc::new(Self {
            blocks: BlockBook::load(root)?,
            attributes: names("minecraft:attribute")?,
            effects: names("minecraft:mob_effect")?,
            ids: PlayIds::load(&table)?,
        }))
    }
}

/// Что из состояния игрока сервер уже знает.
#[derive(Clone, Copy, Default)]
struct Sent {
    keys: u8,
    sprinting: bool,
    pos: [f64; 3],
    look: [f32; 2],
    on_ground: bool,
    collision: bool,
    /// Тиков без пакета с местом: на двадцатом он уходит и без движения.
    quiet: u8,
}

/// Биты `Relative` в `player_position`.
const ROTATE_DELTA: i32 = 1 << 8;

pub struct Player {
    pub client: Client,
    pub body: Body,
    pub terrain: Terrain,
    /// Сколько раз сервер переставил игрока (`player_position`).
    pub teleports: u32,
    rules: Arc<Rules>,
    sent: Sent,
    /// `hasClientLoaded`: до этого клиент не двигается.
    loaded: bool,
    placed: bool,
}

impl Player {
    pub fn new(mut client: Client, rules: Arc<Rules>) -> Self {
        client.auto_player_loaded = false;
        client.accept_teleports = false;
        Self {
            client,
            body: Body::new([0.0; 3]),
            terrain: Terrain::new(Arc::clone(&rules.blocks)),
            teleports: 0,
            rules,
            sent: Sent::default(),
            loaded: false,
            placed: false,
        }
    }

    /// Мир под ногами загружен, игрок двигается.
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Следующий пакет сервера, уже применённый к телу и миру.
    pub async fn next_event(&mut self) -> Result<Event, String> {
        let packet = self.client.read().await?;
        self.receive(&packet).await
    }

    async fn receive(&mut self, packet: &[u8]) -> Result<Event, String> {
        let event = self.client.receive(packet).await?;
        let set = |world: &mut Terrain, at: [i32; 3], state: i32| {
            world.set(at, u32::try_from(state).unwrap_or(0));
        };
        match &event {
            Event::BlockUpdate(at, state) => set(&mut self.terrain, *at, *state),
            Event::BlockUpdates(all) => {
                for (at, state) in all {
                    set(&mut self.terrain, *at, *state);
                }
            }
            _ => {}
        }
        self.apply(packet).await?;
        Ok(event)
    }

    async fn apply(&mut self, packet: &[u8]) -> Result<(), String> {
        let rules = Arc::clone(&self.rules);
        let ids = &rules.ids;
        let mut r = Reader::new(packet);
        let id = r.var_int().map_err(err)?;
        if id == ids.level_chunk {
            self.terrain.load(r.remaining())?;
        } else if id == ids.forget_chunk {
            let at = r.i64().map_err(err)?;
            self.terrain.forget(at as i32, (at >> 32) as i32);
        } else if id == ids.login || id == ids.respawn {
            // Новый мир: тело и чанки клиент создаёт заново.
            self.terrain.clear();
            let old = std::mem::replace(&mut self.body, Body::new([0.0; 3]));
            self.body.abilities = old.abilities;
            self.sent = Sent::default();
            (self.loaded, self.placed) = (false, false);
        } else if id == ids.position {
            self.teleported(&mut r).await?;
        } else if id == ids.rotation {
            let yaw = r.f32().map_err(err)?;
            let yaw_added = r.bool().map_err(err)?;
            let pitch = r.f32().map_err(err)?;
            let pitch_added = r.bool().map_err(err)?;
            let body = &mut self.body;
            body.yaw = yaw + if yaw_added { body.yaw } else { 0.0 };
            body.pitch = (pitch + if pitch_added { body.pitch } else { 0.0 }).clamp(-90.0, 90.0);
            let mut w = Writer::new();
            w.var_int(ids.sb_rot).f32(body.yaw).f32(body.pitch).u8(0);
            self.client.send_raw(&w.buf).await?;
        } else if id == ids.set_motion || id == ids.add_motion {
            if r.var_int().map_err(err)? == self.client.entity_id {
                let by = read_lp_vec3(&mut r).map_err(err)?;
                let was = if id == ids.add_motion {
                    self.body.vel
                } else {
                    [0.0; 3]
                };
                self.body.vel = std::array::from_fn(|i| was[i] + by[i]);
            }
        } else if id == ids.abilities {
            let flags = r.u8().map_err(err)?;
            self.body.abilities.flying = flags & 2 != 0;
            self.body.abilities.may_fly = flags & 4 != 0;
            self.body.abilities.fly_speed = r.f32().map_err(err)?;
        } else if id == ids.attributes {
            if r.var_int().map_err(err)? == self.client.entity_id {
                self.set_attributes(&mut r)?;
            }
        } else if id == ids.effect || id == ids.remove_effect {
            if r.var_int().map_err(err)? == self.client.entity_id {
                let effect = r.var_int().map_err(err)?;
                let name = usize::try_from(effect)
                    .ok()
                    .and_then(|i| rules.effects.get(i))
                    .ok_or_else(|| format!("нет эффекта {effect}"))?;
                if id == ids.effect {
                    let level = r.var_int().map_err(err)?;
                    self.body.effects.insert(name.clone(), level);
                } else {
                    self.body.effects.remove(name);
                }
            }
        } else if id == ids.health {
            r.f32().map_err(err)?;
            self.body.food = r.var_int().map_err(err)?;
        }
        Ok(())
    }

    fn set_attributes(&mut self, r: &mut Reader<'_>) -> Result<(), String> {
        for _ in 0..r.var_int().map_err(err)? {
            let id = r.var_int().map_err(err)?;
            let base = r.f64().map_err(err)?;
            let mut modifiers = Vec::new();
            for _ in 0..r.var_int().map_err(err)? {
                let name = r.string(32767).map_err(err)?.to_owned();
                modifiers.push((name, r.f64().map_err(err)?, r.var_int().map_err(err)?));
            }
            let name = usize::try_from(id)
                .ok()
                .and_then(|i| self.rules.attributes.get(i))
                .ok_or_else(|| format!("нет атрибута {id}"))?;
            self.body
                .attributes
                .insert(name.clone(), Attribute { base, modifiers });
        }
        Ok(())
    }

    /// `setValuesFromPositionPacket` и ответ клиента.
    async fn teleported(&mut self, r: &mut Reader<'_>) -> Result<(), String> {
        let teleport = r.var_int().map_err(err)?;
        let mut v = [0.0; 6];
        for v in &mut v {
            *v = r.f64().map_err(err)?;
        }
        let look = [r.f32().map_err(err)?, r.f32().map_err(err)?];
        let flags = r.i32().map_err(err)?;
        let body = &mut self.body;
        let added = |bit: i32| flags >> bit & 1 == 1;
        let from = |bit: i32, was: f32| if added(bit) { was } else { 0.0 };
        let yaw = from(3, body.yaw) + look[0];
        let pitch = (from(4, body.pitch) + look[1]).clamp(-90.0, 90.0);
        if flags & ROTATE_DELTA != 0 {
            body.turn_motion(body.pitch - pitch, body.yaw - yaw);
        }
        let place = |bit: i32, was: f64, new: f64| if added(bit) { was + new } else { new };
        body.pos = std::array::from_fn(|i| place(i as i32, body.pos[i], v[i]));
        body.vel = std::array::from_fn(|i| place(i as i32 + 5, body.vel[i], v[i + 3]));
        (body.yaw, body.pitch) = (yaw, pitch);
        self.teleports += 1;
        self.placed = true;
        let mut w = Writer::new();
        w.var_int(self.rules.ids.sb_accept).var_int(teleport);
        for v in self.body.pos {
            w.f64(v);
        }
        w.f32(yaw).f32(pitch);
        self.client.send_raw(&w.buf).await
    }

    /// Тик клиента: движение и пакеты о нём.
    pub async fn tick(&mut self, keys: Keys) -> Result<(), String> {
        if !self.loaded {
            let at = self.body.pos.map(|c| c.floor() as i32 >> 4);
            if self.placed && self.terrain.has_chunk(at[0], at[2]) {
                self.client.confirm_loaded().await?;
                self.loaded = true;
            }
        }
        let mut packets = Vec::new();
        if self.loaded {
            self.body.tick(&self.terrain, keys);
            self.changes(keys, &mut packets);
        }
        let mut end = Writer::new();
        end.var_int(self.rules.ids.sb_tick_end);
        packets.push(end.buf);
        for packet in packets {
            self.client.send_raw(&packet).await?;
        }
        Ok(())
    }

    /// `LocalPlayer.sendChanges`.
    fn changes(&mut self, keys: Keys, out: &mut Vec<Vec<u8>>) {
        let (ids, body, sent) = (&self.rules.ids, &mut self.body, &mut self.sent);
        let mut send = |id: i32, fill: &dyn Fn(&mut Writer)| {
            let mut w = Writer::new();
            w.var_int(id);
            fill(&mut w);
            out.push(w.buf);
        };
        if std::mem::take(&mut body.abilities_changed) {
            let flying = u8::from(body.abilities.flying) << 1;
            send(ids.sb_abilities, &|w| {
                w.u8(flying);
            });
        }
        if sent.keys != keys.bits() {
            sent.keys = keys.bits();
            send(ids.sb_input, &|w| {
                w.u8(keys.bits());
            });
        }
        if sent.sprinting != body.sprinting {
            sent.sprinting = body.sprinting;
            let entity = self.client.entity_id;
            let action = if body.sprinting {
                START_SPRINTING
            } else {
                STOP_SPRINTING
            };
            send(ids.sb_command, &|w| {
                w.var_int(entity).var_int(action).var_int(0);
            });
        }
        sent.quiet += 1;
        let away: f64 = (0..3).map(|i| (body.pos[i] - sent.pos[i]).powi(2)).sum();
        let moved = away > 2.0e-4 * 2.0e-4 || sent.quiet >= 20;
        let look = [body.yaw, body.pitch];
        let turned = look != sent.look;
        let flags = u8::from(body.on_ground) | u8::from(body.horizontal_collision) << 1;
        let place = |w: &mut Writer| {
            for v in body.pos {
                w.f64(v);
            }
        };
        match (moved, turned) {
            (true, true) => send(ids.sb_pos_rot, &|w| {
                place(w);
                w.f32(look[0]).f32(look[1]).u8(flags);
            }),
            (true, false) => send(ids.sb_pos, &|w| {
                place(w);
                w.u8(flags);
            }),
            (false, true) => send(ids.sb_rot, &|w| {
                w.f32(look[0]).f32(look[1]).u8(flags);
            }),
            (false, false)
                if (sent.on_ground, sent.collision)
                    != (body.on_ground, body.horizontal_collision) =>
            {
                send(ids.sb_status, &|w| {
                    w.u8(flags);
                });
            }
            _ => {}
        }
        if moved {
            (sent.pos, sent.quiet) = (body.pos, 0);
        }
        sent.look = look;
        (sent.on_ground, sent.collision) = (body.on_ground, body.horizontal_collision);
    }

    /// `ticks` тиков по 50 мс с одними клавишами; пакеты сервера
    /// применяются между тиками, события отдаются `see`.
    pub async fn hold(
        &mut self,
        keys: Keys,
        ticks: u32,
        mut see: impl FnMut(&Event),
    ) -> Result<(), String> {
        let mut clock = tokio::time::interval(Duration::from_millis(50));
        clock.tick().await;
        let mut left = ticks;
        while left > 0 {
            tokio::select! {
                _ = clock.tick() => {
                    self.tick(keys).await?;
                    left -= 1;
                }
                // Бросить можно только чтение: ответ серверу должен уйти целиком.
                packet = self.client.read() => {
                    let event = self.receive(&packet?).await?;
                    see(&event);
                }
            }
        }
        Ok(())
    }
}
