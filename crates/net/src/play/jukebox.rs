//! Проигрыватель (`JukeboxBlock`, `JukeboxBlockEntity`, `JukeboxSongPlayer`,
//! `JukeboxPlayable`).
//!
//! Пластинка лежит в блок-сущности (`RecordItem`), свойство `has_record`
//! блока — есть ли она. Играющая песня (`JukeboxSongPlayer`) живёт в памяти
//! измерения: тик считает время и раз в 20 тиков пускает ноту, а через
//! `lengthInTicks + 20` тиков останавливается. `ticks_since_song_started`
//! вписывается в копию столбца при сохранении ([`stamp_ticks`]), как
//! `saveAdditional` у ванили, — без правки чанка каждый тик. Пока играет — слабый сигнал 15 во все стороны;
//! компаратор читает `comparator_output` пластинки, даже когда песня кончилась.
//! Воронка кладёт пластинку в пустой проигрыватель и забирает её, если у
//! неё самой есть пустой слот.
//!
//! Одиночный сундук сверху (`#jukebox_containers`) — плейлист: свойство
//! `playlist_mode`, по концу песни пластинка меняется местами со следующей из
//! сундука (`playlist_position`), а без пластинок играет по кругу.

use super::*;
use chunkwake_data::world::JukeboxSong;

pub(super) const JUKEBOX: &str = "minecraft:jukebox";
/// `LevelEvent.SOUND_PLAY_JUKEBOX_SONG`.
const EVENT_PLAY: i32 = 1010;
/// `LevelEvent.SOUND_STOP_JUKEBOX_SONG`.
const EVENT_STOP: i32 = 1011;
/// `JukeboxSongPlayer.shouldEmitJukeboxPlayingEvent`: нота раз в 20 тиков.
const NOTE_PERIOD: i64 = 20;
/// `JukeboxSong.hasFinished`: песня держится ещё 20 тиков после конца.
const TAIL: i64 = 20;

/// `JukeboxSongPlayer`: песня и тики от её начала.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Playing {
    song: JukeboxSong,
    ticks: i64,
}

#[chunkwake_units::own_unit]
impl Playing {
    fn finished(&self) -> bool {
        self.ticks >= self.song.ticks + TAIL
    }
}

/// Слот следующей пластинки после `from` по кругу
/// (`JukeboxBlockEntity.findNextPlaylistPosition`).
pub(super) fn next_disc(discs: &[bool], from: i32) -> Option<usize> {
    let n = discs.len();
    let start = from.clamp(-1, n as i32);
    (1..=n as i32)
        .map(|k| (start + k) as usize % n)
        .find(|&slot| discs[slot])
}

/// Окно сундука над проигрывателем (`JukeboxMenu`): отметка в `Window.data`.
pub(super) const PLAYLIST_WINDOW: usize = 3;

#[own_unit]
impl PlayPlan {
    /// `JukeboxBlockEntity.isInPlaylistMode`: сверху одиночный сундук.
    pub(super) fn playlist_mode(&self, pos: [i32; 3]) -> bool {
        let Some(above) = self.block([pos[0], pos[1] + 1, pos[2]]) else {
            return false;
        };
        self.survival
            .block_tags
            .get("minecraft:jukebox_containers")
            .is_some_and(|tag| tag.contains(self.state_name(above)))
            && self.survival.placement.prop(above, "type") == Some("single")
    }

    /// `JukeboxBlock.withUpdatedPlaylistMode`; включённый режим ставит блок на
    /// тик без пластинки.
    pub(super) fn jukebox_refreshed(&self, pos: [i32; 3], state: u32) -> u32 {
        let on = self.playlist_mode(pos);
        if on {
            self.sim().playlists.lock().unwrap().insert(pos);
        }
        self.survival
            .placement
            .with_prop(state, "playlist_mode", if on { "true" } else { "false" })
            .unwrap_or(state)
    }

    /// `playlist_position` блок-сущности; −1 — перебор ещё не начат.
    pub(super) fn playlist_position(&self, pos: [i32; 3]) -> i32 {
        self.block_entity(pos)
            .filter(|b| b.id == JUKEBOX)
            .and_then(|b| b.nbt.get("playlist_position").and_then(Tag::as_i64))
            .map_or(-1, |v| v as i32)
    }

    fn set_playlist_position(&self, pos: [i32; 3], slot: Option<usize>) {
        if self.playlist_position(pos) == slot.map_or(-1, |s| s as i32) {
            return;
        }
        let mut be = self
            .block_entity(pos)
            .filter(|b| b.id == JUKEBOX)
            .unwrap_or_else(|| BlockEntity {
                id: JUKEBOX.into(),
                nbt: Default::default(),
            });
        match slot {
            Some(s) => {
                be.nbt
                    .insert("playlist_position".into(), Tag::Int(s as i32));
            }
            None => {
                be.nbt.remove("playlist_position");
            }
        }
        self.set_block_entity(pos, Some(be));
        // `JukeboxMenu`: позиция — свойство окна сундука.
        let above = [pos[0], pos[1] + 1, pos[2]];
        for tx in self.controls.lock().unwrap().values() {
            let _ = tx.send(Control::ContainerChanged(above));
        }
    }

    /// `tryToAdvancePlaylist`: пластинка меняется местами со следующей из
    /// контейнера сверху; если её нет и `replay` — та же играет сначала.
    fn advance_playlist(&self, pos: [i32; 3], replay: bool) {
        let above = [pos[0], pos[1] + 1, pos[2]];
        let Some(mut chest) = self.block_cont(above) else {
            return;
        };
        let discs: Vec<bool> = chest
            .slots
            .iter()
            .map(|&s| self.is_jukebox_disc(s))
            .collect();
        let next = next_disc(&discs, self.playlist_position(pos));
        self.set_playlist_position(pos, next);
        let old = self.jukebox_record(pos);
        match next {
            Some(slot) => {
                let disc = std::mem::replace(&mut chest.slots[slot], old);
                self.cont_put(&chest);
                self.jukebox_set_item(pos, disc);
            }
            None if replay => self.jukebox_set_item(pos, old),
            None => {}
        }
    }

    /// Проигрыватели в режиме плейлиста, которые сейчас молчат:
    /// `tickWithRecord` начинает перебор, `tickWithoutRecord` ищет пластинку.
    fn tick_playlists(&self) {
        let list: Vec<[i32; 3]> = {
            let set = self.sim().playlists.lock().unwrap();
            if set.is_empty() {
                return;
            }
            set.iter().copied().collect()
        };
        let simulated = self.simulated_set();
        for pos in list {
            if !simulated.is_empty() && !simulated.contains(&(pos[0] >> 4, pos[2] >> 4)) {
                continue;
            }
            if self.jukebox_at(pos).is_none() || !self.playlist_mode(pos) {
                self.sim().playlists.lock().unwrap().remove(&pos);
                continue;
            }
            if !self.jukebox_playing(pos) {
                self.advance_playlist(pos, self.is_jukebox_disc(self.jukebox_record(pos)));
            }
        }
    }

    fn song_of(&self, item: Slot) -> Option<JukeboxSong> {
        item.and_then(|s| self.survival.jukebox_songs.get(&s.item).copied())
    }

    pub(super) fn is_jukebox_disc(&self, item: Slot) -> bool {
        self.song_of(item).is_some()
    }

    fn jukebox_at(&self, pos: [i32; 3]) -> Option<u32> {
        self.block(pos).filter(|&s| self.state_name(s) == JUKEBOX)
    }

    /// Пластинка из блок-сущности (`RecordItem`).
    pub(super) fn jukebox_record(&self, pos: [i32; 3]) -> Slot {
        let be = self.block_entity(pos).filter(|b| b.id == JUKEBOX)?;
        let item = be.nbt.get("RecordItem")?.as_compound()?;
        crate::stack_nbt::from_nbt(item, |name| self.item_id(name))
    }

    /// Играет ли проигрыватель: его слабый сигнал (`ownSignal`).
    pub(super) fn jukebox_playing(&self, pos: [i32; 3]) -> bool {
        self.sim().jukeboxes.lock().unwrap().contains_key(&pos)
    }

    /// `JukeboxBlock.getAnalogOutputSignal`: `comparator_output` пластинки.
    pub(super) fn jukebox_analog(&self, pos: [i32; 3]) -> i32 {
        self.song_of(self.jukebox_record(pos))
            .map_or(0, |s| s.comparator)
    }

    /// `JukeboxBlockEntity.setTheItem`: пластинка в блок-сущность, `has_record`
    /// по ней, песня — играть или стоп.
    pub(super) fn jukebox_set_item(&self, pos: [i32; 3], item: Slot) {
        let Some(state) = self.jukebox_at(pos) else {
            return;
        };
        let mut be = self
            .block_entity(pos)
            .filter(|b| b.id == JUKEBOX)
            .unwrap_or_else(|| BlockEntity {
                id: JUKEBOX.into(),
                nbt: Default::default(),
            });
        be.nbt.remove("ticks_since_song_started");
        match item.and_then(|s| crate::stack_nbt::to_nbt(s, self.item_name(s.item))) {
            Some(c) => {
                be.nbt.insert("RecordItem".into(), Tag::Compound(c));
            }
            None => {
                be.nbt.remove("RecordItem");
            }
        }
        self.set_block_entity(pos, Some(be));
        // `notifyItemChangedInJukebox`: свойство блока, если изменилось.
        let flag = if item.is_some() { "true" } else { "false" };
        if let Some(next) = self.survival.placement.with_prop(state, "has_record", flag)
            && next != state
        {
            self.set_block(pos, next);
        }
        // `JukeboxBlockEntity.notifyItemChangedInJukebox`: и при ручном
        // действии, и при переносе пластинки воронкой.
        // Смена пластинки самим плейлистом датчику не слышна.
        if item.is_none() || !self.playlist_mode(pos) {
            self.emit_vibration(
                [
                    pos[0] as f64 + 0.5,
                    pos[1] as f64 + 0.5,
                    pos[2] as f64 + 0.5,
                ],
                "minecraft:block_change",
            );
        }
        match (item.is_some(), self.song_of(item)) {
            (true, Some(song)) => self.jukebox_play(pos, song),
            _ => self.jukebox_stop(pos),
        }
    }

    /// `JukeboxSongPlayer.play`: событие 1010 с номером песни.
    fn jukebox_play(&self, pos: [i32; 3], song: JukeboxSong) {
        self.sim()
            .jukeboxes
            .lock()
            .unwrap()
            .insert(pos, Playing { song, ticks: 0 });
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, EVENT_PLAY, pos, song.id, false),
        );
        self.contents_changed(pos);
        self.mark_work();
    }

    /// `Jukebox.startPlaying`: есть пластинка с песней и она не играет.
    pub(super) fn jukebox_start(&self, pos: [i32; 3]) -> bool {
        if self.jukebox_playing(pos) {
            return false;
        }
        let Some(song) = self.song_of(self.jukebox_record(pos)) else {
            return false;
        };
        self.jukebox_play(pos, song);
        true
    }

    /// `Jukebox.eject`: пластинка вылетает.
    pub(super) fn jukebox_eject(&self, pos: [i32; 3]) -> bool {
        let had = self.jukebox_record(pos).is_some();
        self.jukebox_pop(pos);
        had
    }

    /// `JukeboxSongPlayer.stop`: только если песня шла; событие 1011 и
    /// `GameEvent.JUKEBOX_STOP_PLAY`.
    pub(super) fn jukebox_stop(&self, pos: [i32; 3]) {
        if self.sim().jukeboxes.lock().unwrap().remove(&pos).is_none() {
            return;
        }
        if let Some(mut be) = self.block_entity(pos).filter(|b| b.id == JUKEBOX)
            && be.nbt.remove("ticks_since_song_started").is_some()
        {
            self.set_block_entity(pos, Some(be));
        }
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, EVENT_STOP, pos, 0, false),
        );
        self.emit_game_event(
            [
                pos[0] as f64 + 0.5,
                pos[1] as f64 + 0.5,
                pos[2] as f64 + 0.5,
            ],
            "minecraft:jukebox_stop_play",
        );
        self.contents_changed(pos);
    }

    /// `popOutTheItem`: пластинка вылетает из верха блока
    /// (`atLowerCornerWithOffset(0.5, 1.01, 0.5).offsetRandomXZ(0.7)`).
    fn jukebox_pop(&self, pos: [i32; 3]) {
        let Some(record) = self.jukebox_record(pos) else {
            return;
        };
        self.jukebox_set_item(pos, None);
        self.drop_record(pos, record);
    }

    /// Пластинка над блоком: `atLowerCornerWithOffset(0.5, 1.01, 0.5)`, сдвиг
    /// по x и z до ±0.35, скорость и задержка подбора — как у `ItemEntity`.
    /// Из-под сундука она вылетает над ним.
    fn drop_record(&self, pos: [i32; 3], record: Stack) {
        let r: [f32; 2] = rand::random();
        let (x, y, z) = (pos[0] as f64, pos[1] as f64, pos[2] as f64);
        let at = if self.playlist_mode(pos) {
            [x + 0.5, y + f64::from(2.2f32), z + 0.5]
        } else {
            [
                x + 0.5 + ((r[0] - 0.5) * 0.7) as f64,
                y + 1.01,
                z + 0.5 + ((r[1] - 0.5) * 0.7) as f64,
            ]
        };
        let vel = items::pop_velocity(rand::random(), rand::random());
        self.drop_item(at, vel, record, items::BLOCK_DELAY);
    }

    /// Клик по проигрывателю рукой `hand` с предметом `held`
    /// (`JukeboxBlock.useItemOn` → `useWithoutItem`). `Some(true)` — пластинка
    /// вставлена (рука тратит одну), `Some(false)` — вынута, `None` — мимо.
    pub(super) fn use_jukebox(&self, pos: [i32; 3], hand: i32, held: Slot) -> Option<bool> {
        let state = self.jukebox_at(pos)?;
        let has = self.survival.placement.prop(state, "has_record") == Some("true");
        if !has && let Some(s) = held.filter(|_| self.is_jukebox_disc(held)) {
            // `JukeboxPlayable.tryInsertIntoJukebox`.
            self.jukebox_set_item(pos, Some(Stack { count: 1, ..s }));
            return Some(true);
        }
        // `TRY_WITH_EMPTY_HAND`: пустая рука — только у основной.
        if has && hand == 0 {
            self.jukebox_pop(pos);
            return Some(false);
        }
        None
    }

    /// Блок сломан (`preRemoveSideEffects` + `setRemoved`): пластинка
    /// выпадает, клиенты глушат песню.
    pub(super) fn jukebox_removed(&self, pos: [i32; 3], old: u32) {
        if self.state_name(old) != JUKEBOX {
            return;
        }
        self.sim().jukeboxes.lock().unwrap().remove(&pos);
        self.sim().playlists.lock().unwrap().remove(&pos);
        if let Some(record) = self.jukebox_record(pos) {
            self.drop_record(pos, record);
        }
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, EVENT_STOP, pos, 0, false),
        );
    }

    /// Проигрыватель с диска: песня продолжается с сохранённого места
    /// (`loadAdditional` → `setSongWithoutPlaying`), событие 1010 не шлётся.
    pub(super) fn adopt_jukebox(&self, pos: [i32; 3]) {
        let Some(state) = self.jukebox_at(pos) else {
            return;
        };
        if self.survival.placement.prop(state, "playlist_mode") == Some("true") {
            self.sim().playlists.lock().unwrap().insert(pos);
        }
        let Some(be) = self.block_entity(pos).filter(|b| b.id == JUKEBOX) else {
            return;
        };
        let Some(ticks) = be.nbt.get("ticks_since_song_started").and_then(Tag::as_i64) else {
            return;
        };
        let Some(song) = self.song_of(self.jukebox_record(pos)) else {
            return;
        };
        let p = Playing { song, ticks };
        if !p.finished() {
            self.sim().jukeboxes.lock().unwrap().insert(pos, p);
        }
    }

    /// `JukeboxBlockEntity.tick` → `JukeboxSongPlayer.tick`.
    pub(super) fn tick_jukeboxes(&self) {
        let pending = std::mem::take(&mut *self.sim().pending_jukeboxes.lock().unwrap());
        for pos in pending {
            self.adopt_jukebox(pos);
        }
        self.tick_playlists();
        let simulated = self.simulated_set();
        let mut finished = Vec::new();
        let mut notes: Vec<([i32; 3], i64)> = Vec::new();
        {
            let mut map = self.sim().jukeboxes.lock().unwrap();
            if map.is_empty() {
                return;
            }
            for (&pos, p) in map.iter_mut() {
                if !simulated.is_empty() && !simulated.contains(&(pos[0] >> 4, pos[2] >> 4)) {
                    continue;
                }
                if p.finished() {
                    finished.push(pos);
                    continue;
                }
                if p.ticks % NOTE_PERIOD == 0 {
                    notes.push((pos, p.ticks));
                }
                p.ticks += 1;
            }
        }
        for pos in finished {
            if self.jukebox_at(pos).is_some() {
                self.jukebox_stop(pos);
                // `onSongChanged`: плейлист переходит дальше тем же тиком.
                if self.playlist_mode(pos) && self.is_jukebox_disc(self.jukebox_record(pos)) {
                    self.advance_playlist(pos, true);
                }
            } else {
                self.sim().jukeboxes.lock().unwrap().remove(&pos);
            }
        }
        let note = self.particle_id("minecraft:note");
        for (pos, _) in notes {
            // Блок пропал без поломки (`/setblock`): песня молча кончается.
            if self.jukebox_at(pos).is_none() {
                self.sim().jukeboxes.lock().unwrap().remove(&pos);
                continue;
            }
            self.emit_game_event(pos.map(|v| f64::from(v) + 0.5), "minecraft:jukebox_play");
            // `spawnMusicParticles`: `count` 0 — `xDist` задаёт цвет ноты; под
            // сундуком нота выше на блок.
            let lift = if self.playlist_mode(pos) { 1.0 } else { 0.0 };
            if let Some(id) = note {
                let color = rand::Rng::gen_range(&mut rand::thread_rng(), 0..4) as f32 / 24.0;
                self.hub.send(
                    None,
                    play::level_particles(
                        self.ids.level_particles,
                        id,
                        false,
                        [
                            pos[0] as f64 + 0.5,
                            pos[1] as f64 + 1.2 + lift,
                            pos[2] as f64 + 0.5,
                        ],
                        [color, 0.0, 0.0],
                        1.0,
                        0,
                    ),
                );
            }
        }
    }
}

/// `saveAdditional`: место в песне играющих проигрывателей — в копию
/// столбца, которая уходит на диск.
pub(super) fn stamp_ticks(column: &mut ChunkColumn, playing: &FastMap<[i32; 3], Playing>) {
    for (pos, be) in column.block_entities.iter_mut() {
        if be.id != JUKEBOX {
            continue;
        }
        if let Some(p) = playing.get(pos) {
            be.nbt
                .insert("ticks_since_song_started".into(), Tag::Long(p.ticks));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(ticks: i64) -> JukeboxSong {
        JukeboxSong {
            id: 5,
            comparator: 2,
            ticks,
        }
    }

    /// `hasFinished`: песня держится ещё 20 тиков после `lengthInTicks`.
    #[test]
    fn playlist_walks_discs_in_a_circle() {
        let mut discs = [false; 27];
        assert_eq!(next_disc(&discs, -1), None);
        discs[0] = true;
        discs[5] = true;
        assert_eq!(next_disc(&discs, -1), Some(0));
        assert_eq!(next_disc(&discs, 0), Some(5));
        assert_eq!(next_disc(&discs, 5), Some(0));
        // Единственная пластинка возвращается через полный круг.
        discs[0] = false;
        assert_eq!(next_disc(&discs, 5), Some(5));
        // Позиция из чужого NBT зажимается в границы.
        assert_eq!(next_disc(&discs, 99), Some(5));
    }

    #[test]
    fn song_finishes_twenty_ticks_after_its_length() {
        let p = Playing {
            song: song(3700),
            ticks: 3719,
        };
        assert!(!p.finished());
        assert!(Playing { ticks: 3720, ..p }.finished());
    }

    /// При сохранении место в песне попадает только к играющим.
    #[test]
    fn save_stamps_ticks_of_playing_jukeboxes_only() {
        let mut column = ChunkColumn::flat(&[], 1, 0, 15, 6, false);
        for pos in [[1, 64, 1], [2, 64, 2]] {
            column.block_entities.insert(
                pos,
                BlockEntity {
                    id: JUKEBOX.into(),
                    nbt: Default::default(),
                },
            );
        }
        let mut playing = FastMap::default();
        playing.insert(
            [1, 64, 1],
            Playing {
                song: song(100),
                ticks: 42,
            },
        );
        stamp_ticks(&mut column, &playing);
        let ticks = |p: [i32; 3]| {
            column.block_entities[&p]
                .nbt
                .get("ticks_since_song_started")
                .and_then(Tag::as_i64)
        };
        assert_eq!(ticks([1, 64, 1]), Some(42));
        assert_eq!(ticks([2, 64, 2]), None);
    }
}
