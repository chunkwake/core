//! Нотный блок, колокол, кафедра.

use super::*;

pub(super) fn lectern_page_request(button: i32, current: i32) -> Option<i32> {
    match button {
        1 => Some(current.saturating_sub(1)),
        2 => Some(current.saturating_add(1)),
        100.. => Some(button - 100),
        _ => None,
    }
}

/// Боковая грань колокола, в которую пришёлся удар: точка `hit` (в долях
/// клетки) лежит на одной из вертикальных плоскостей его формы.
fn bell_side(hit: [f64; 3], vel: [f64; 3]) -> Option<u8> {
    const PLANES: [f64; 8] = [0.0, 3.0, 4.0, 5.0, 11.0, 12.0, 13.0, 16.0];
    let on_plane = |v: f64| PLANES.iter().any(|p| (v - p / 16.0).abs() < 1.0e-4);
    [(0, 4, 5), (2, 2, 3)]
        .into_iter()
        .find(|&(axis, ..)| vel[axis] != 0.0 && on_plane(hit[axis]))
        .map(|(axis, low, high)| if vel[axis] > 0.0 { low } else { high })
}

#[own_unit]
impl PlayPlan {
    /// `NoteBlock.setInstrument`: инструмент от блока над, иначе от блока под.
    ///
    /// Инструмент считается по `BlockBehaviour.instrument()` соседа, поэтому
    /// нужен именно **состояние** соседа, а не его имя: у камня и дерева
    /// разные инструменты при одинаковом поведении.
    pub(super) fn note_instrument_state(
        &self,
        state: u32,
    ) -> chunkwake_data::world::NoteInstrument {
        self.survival.instruments.of(self.state_name(state))
    }

    /// Состояние нотного блока с инструментом по соседям (`setInstrument`).
    pub(super) fn note_instrument_at(&self, pos: [i32; 3], state: u32) -> u32 {
        let above = self.block([pos[0], pos[1] + 1, pos[2]]);
        let below = self.block([pos[0], pos[1] - 1, pos[2]]);
        let kind = crate::redstone::instrument_for(
            above.map(|s| self.note_instrument_state(s)),
            below.map(|s| self.note_instrument_state(s)),
        );
        self.survival
            .placement
            .with_prop(state, "instrument", kind.name())
            .unwrap_or(state)
    }

    /// `BellBlock.attemptToRing`: звук `block.bell.use` слышат все, и сам
    /// звонивший, — клиент удар не предсказывает. Без стороны колокол
    /// качается вдоль `facing`.
    pub(super) fn ring_bell(&self, by: Option<Uuid>, pos: [i32; 3], face: Option<u8>) -> bool {
        let face = face.unwrap_or_else(|| {
            let facing = self
                .block(pos)
                .and_then(|s| self.survival.placement.prop(s, "facing"))
                .and_then(crate::redstone::dir_index);
            facing.unwrap_or(2) as u8
        });
        let uuid = by.unwrap_or_default();
        if self.wants(Event::BellRing)
            && self
                .sync_player_event(Event::BellRing, uuid, || {
                    let side = FACES.get(face as usize).copied().unwrap_or("UP");
                    format!("{} {side} P:{uuid}", world_events::xyz(pos))
                })
                .is_some_and(|r| r == "c")
        {
            return false;
        }
        let at = [
            pos[0] as f64 + 0.5,
            pos[1] as f64 + 0.5,
            pos[2] as f64 + 0.5,
        ];
        self.play_sound(
            None,
            "minecraft:block.bell.use",
            crate::sounds::BLOCKS,
            at,
            2.0,
            1.0,
        );
        self.hub.send(
            None,
            play::block_event(
                self.ids.block_event,
                pos,
                1,
                face.min(5),
                self.survival
                    .block_types
                    .get("minecraft:bell")
                    .copied()
                    .unwrap_or(0),
            ),
        );
        if let Some(uuid) = by {
            self.award_stat(uuid, "minecraft:custom", "minecraft:bell_ring", 1);
        }
        match by {
            Some(uuid) => self.emit_vibration_from(at, "minecraft:block_change", uuid),
            None => self.emit_vibration(at, "minecraft:block_change"),
        }
        self.start_bell(pos);
        true
    }

    /// `BellBlock.neighborChanged`: колокол звонит, когда сигнал появился.
    pub(super) fn bell_signal(&self, pos: [i32; 3], state: u32, signal: bool) {
        let pl = &self.survival.placement;
        if (pl.prop(state, "powered") == Some("true")) == signal {
            return;
        }
        if signal {
            self.ring_bell(None, pos, None);
        }
        let powered = if signal { "true" } else { "false" };
        if let Some(next) = pl.with_prop(state, "powered", powered) {
            self.set_block(pos, next);
        }
    }

    /// `AmethystSoundUtils.onProjectileHit`: аметист и друзы звенят от снаряда.
    pub(super) fn amethyst_shot(&self, pos: [i32; 3]) {
        let Some(state) = self.block(pos) else { return };
        let name = self.state_name(state);
        // `BigDripleafBlock.onProjectileHit`.
        if name == "minecraft:big_dripleaf" {
            self.tilt_dripleaf(pos, state, "full", Some("tilt_down"), None);
            return;
        }
        if matches!(
            name,
            "minecraft:amethyst_block"
                | "minecraft:budding_amethyst"
                | "minecraft:amethyst_cluster"
                | "minecraft:large_amethyst_bud"
                | "minecraft:medium_amethyst_bud"
                | "minecraft:small_amethyst_bud"
        ) {
            let pitch = 0.5 + rand::random::<f32>() * 1.2;
            self.block_sound(
                None,
                "minecraft:block.amethyst_block.chime",
                pos,
                1.0,
                pitch,
            );
        }
    }

    /// `BellBlock.onProjectileHit`: снаряд звонит, если попал в нужный бок.
    pub(super) fn bell_shot(
        &self,
        pos: [i32; 3],
        hit: [f64; 3],
        vel: [f64; 3],
        owner: Option<Uuid>,
    ) {
        let Some(state) = self.block(pos) else { return };
        if self.state_name(state) != "minecraft:bell" {
            return;
        }
        let pl = &self.survival.placement;
        let local: [f64; 3] = std::array::from_fn(|i| hit[i] - f64::from(pos[i]));
        let rings = bell_side(local, vel).filter(|&face| {
            super::block_use::bell_hit(
                face.into(),
                pl.prop(state, "facing").unwrap_or("north"),
                pl.prop(state, "attachment").unwrap_or("floor"),
                local[1] as f32,
            )
        });
        if let Some(face) = rings {
            let owner = owner.filter(|u| self.hub.players.lock().unwrap().contains_key(u));
            self.ring_bell(owner, pos, Some(face));
        }
    }

    /// `NoteBlock.playNote`: сыграть ноту, если инструмент «над блоком» или
    /// сверху воздух. Возвращает `true`, если звук отправлен.
    ///
    /// Звук — `playSeededSound(…, SoundSource.RECORDS, NOTE_VOLUME, pitch, seed)`,
    /// где pitch для настраиваемых инструментов считается из `note`, а у
    /// голов всегда 1. Частицу ноты рисует сам клиент по `block_event`
    /// (`NoteBlock.triggerEvent`).
    pub(super) fn play_note(&self, pos: [i32; 3]) -> bool {
        let pl = &self.survival.placement;
        let Some(mut state) = self.block(pos) else {
            return false;
        };
        if !crate::redstone::is_note_block(self.state_name(state)) {
            return false;
        }
        // Инструмент берётся из свойства **состояния** (`instrument=…`):
        // это и есть звук. Свойство блока (`instrument()` у камня) лишь
        // выбирает его при установке и на смене соседа.
        let kind = pl
            .prop(state, "instrument")
            .and_then(chunkwake_data::world::NoteInstrument::parse)
            .unwrap_or(chunkwake_data::world::NoteInstrument::Harp);
        let above = self.block([pos[0], pos[1] + 1, pos[2]]).unwrap_or(AIR);
        let above_air = chunkwake_world::has_flag(above, chunkwake_world::flags::AIR);
        if !crate::redstone::note_sounds(kind.works_above(), above_air) {
            return false;
        }
        let mut kind = kind;
        if self.wants(Event::NotePlay) {
            let instrument = pl.prop(state, "instrument").unwrap_or("harp");
            let note = pl
                .prop(state, "note")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let Some((instrument, note)) = self.note_event(pos, instrument, note) else {
                return false;
            };
            // Подмена действует только на звук: состояние блока не меняется.
            if let Some(k) = chunkwake_data::world::NoteInstrument::parse(&instrument) {
                kind = k;
            }
            state = pl
                .with_prop(state, "note", &note.to_string())
                .unwrap_or(state);
        }
        // `NoteBlock.playNote`: событие возникает вместе с `blockEvent`,
        // в том числе если у пользовательской головы не нашёлся звук.
        self.emit_vibration(
            [
                pos[0] as f64 + 0.5,
                pos[1] as f64 + 0.5,
                pos[2] as f64 + 0.5,
            ],
            "minecraft:note_block_play",
        );
        let note: i32 = pl
            .prop(state, "note")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let pitch = if kind.tunable() {
            crate::redstone::note_pitch(note)
        } else {
            1.0
        };
        // Голова игрока: звук берётся из блок-сущности над нотным блоком.
        // Из голов в сервере есть только скелет и прочие мобы-черепа из
        // шаблонов; их `note_block_sound` не пишется, поэтому `custom_head`
        // молчит, как у ванили без звука в блок-сущности.
        let custom = self.note_custom_sound(pos);
        if kind.custom_sound() && custom.is_none() {
            return false;
        }
        let sound = custom.unwrap_or_else(|| kind.sound().to_owned());
        let block = self.survival.block_types.get("minecraft:note_block");
        self.hub.send(
            None,
            play::block_event(self.ids.block_event, pos, 0, 0, block.copied().unwrap_or(0)),
        );
        let center = crate::redstone::note_sound_pos(pos);
        self.play_sound(
            None,
            &sound,
            crate::sounds::RECORDS,
            center,
            crate::redstone::NOTE_VOLUME,
            pitch,
        );
        self.alert_allays_note(pos);
        true
    }

    /// `Allay.VibrationUser`: аллей с `LIKED_PLAYER`, услышавший блок нот
    /// ближе `MAX_NOTEBLOCK_DISTANCE`, несёт собранное к этому блоку 30 с.
    /// Пока фокус активен, другие блоки нот его не перебивают.
    pub(super) fn alert_allays_note(&self, pos: [i32; 3]) {
        let center = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]) + 0.5,
            f64::from(pos[2]) + 0.5,
        ];
        let mut mobs = self.sim().mobs.lock().unwrap();
        for e in mobs.values_mut() {
            let m = &mut e.mob;
            if m.species != crate::mobs::Species::Allay
                || !m.alive()
                || m.allay_dancing
                || m.allay_liked.is_none()
            {
                continue;
            }
            if m.allay_note_block.is_some_and(|b| b != pos)
                && i64::from(m.tick_count) < i64::from(m.allay_note_block_until)
            {
                continue;
            }
            let dx = m.pos[0] - center[0];
            let dy = m.pos[1] - center[1];
            let dz = m.pos[2] - center[2];
            if dx * dx + dy * dy + dz * dz > crate::mobs::ALLAY_NOTE_DISTANCE_SQ {
                continue;
            }
            m.allay_note_block = Some(pos);
            m.allay_note_block_until = m.tick_count.wrapping_add(crate::mobs::ALLAY_NOTE_TICKS);
        }
    }

    /// `SkullBlockEntity.getNoteBlockSound()` у блока над нотным блоком.
    pub(super) fn note_custom_sound(&self, pos: [i32; 3]) -> Option<String> {
        let above = [pos[0], pos[1] + 1, pos[2]];
        let be = self.block_entity(above)?;
        if be.id != "minecraft:skull" {
            return None;
        }
        let chunkwake_world::nbt::Tag::String(sound) = be.nbt.get("note_block_sound")? else {
            return None;
        };
        Some(sound.clone())
    }

    /// `NoteBlock.neighborChanged`: звук на фронте сигнала.
    pub(super) fn note_signal_update(&self, pos: [i32; 3]) {
        let pl = &self.survival.placement;
        let Some(state) = self.block(pos) else { return };
        let at = |p: [i32; 3]| self.block(p).unwrap_or(AIR);
        let w = crate::redstone::World {
            pl,
            at: &at,
            output: &|p| self.redstone_output(p),
            analog: &|p, d| self.analog_at(p, d),
            frame: &|q, d| self.item_frame_signal(q, d),
        };
        let signal = w.powered(pos);
        let powered = pl.prop(state, "powered") == Some("true");
        match crate::redstone::note_signal(signal, powered) {
            crate::redstone::NoteAction::Nothing => {}
            crate::redstone::NoteAction::Play => {
                self.play_note(pos);
                if let Some(next) = pl.with_prop(state, "powered", "true") {
                    self.set_block(pos, next);
                }
            }
            crate::redstone::NoteAction::UpdateOnly => {
                if let Some(next) = pl.with_prop(state, "powered", "false") {
                    self.set_block(pos, next);
                }
            }
        }
    }

    /// `NoteBlock.tick`: смена ноты по сигналу кликом — `cycle(NOTE)`.
    pub(super) fn note_next(&self, pos: [i32; 3]) -> Option<u32> {
        let pl = &self.survival.placement;
        let state = self.block(pos)?;
        let note: i32 = pl
            .prop(state, "note")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let next = (note + 1) % 25;
        pl.with_prop(state, "note", &next.to_string())
    }

    /// `PlayerLecternPageChangeEvent`: страница из события, `None` — отменено.
    /// Прыжок на страницу по номеру (`button >= 100`) события не вызывает.
    pub(super) fn lectern_page_event(
        &self,
        uuid: Uuid,
        pos: [i32; 3],
        button: i32,
        page: i32,
    ) -> Option<i32> {
        if button >= 100 {
            return Some(page);
        }
        let reply = self.sync_player_event(Event::LecternPageChange, uuid, || {
            let [x, y, z] = pos;
            let side = if button == 1 { "LEFT" } else { "RIGHT" };
            format!(
                "{x} {y} {z} {side} {} {page}",
                self.lectern_page_state(pos).1
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some(r) => Some(r.parse().unwrap_or(page)),
            None => Some(page),
        }
    }

    /// `PlayerInsertLecternBookEvent`: книга из события, `None` — отменено.
    pub(super) fn lectern_insert_event(
        &self,
        uuid: Uuid,
        pos: [i32; 3],
        held: Stack,
    ) -> Option<Stack> {
        if !self.wants(Event::InsertLecternBook)
            || !self
                .block(pos)
                .is_some_and(|s| crate::redstone::is_lectern(self.state_name(s)))
            || self.lectern_page_state(pos).0
            || !crate::redstone::is_lectern_book(self.item_name(held.item))
        {
            return Some(held);
        }
        let [x, y, z] = pos;
        let reply = self.sync_player_event(Event::InsertLecternBook, uuid, || {
            format!(
                "{x} {y} {z}\n{}",
                crate::stack_nbt::to_line(Stack { count: 1, ..held }, self.item_name(held.item))
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            None | Some("") => Some(held),
            Some(line) => crate::stack_nbt::from_line(line, |n| self.item_id(n)),
        }
    }

    /// `LecternBlock.tryPlaceBook`: положить книгу на лектор.
    ///
    /// Возвращает `false`, если книга уже есть или предмет — не книга. Номер
    /// страницы и сама книга живут в блок-сущности (`Page`, `Book`), как в
    /// ванили, поэтому переживают перезапуск.
    pub(super) fn lectern_place_book(&self, pos: [i32; 3], book: Stack) -> bool {
        let pl = &self.survival.placement;
        let Some(state) = self.block(pos) else {
            return false;
        };
        if !crate::redstone::is_lectern(self.state_name(state)) {
            return false;
        }
        if pl.prop(state, "has_book") == Some("true") {
            return false;
        }
        let name = self.item_name(book.item);
        if !crate::redstone::is_lectern_book(name) {
            return false;
        }
        let mut nbt = self.block_entity(pos).map(|b| b.nbt).unwrap_or_default();
        nbt.insert("Page".into(), Tag::Int(0));
        if let Some(book) = crate::stack_nbt::to_nbt(book, name) {
            nbt.insert("Book".into(), Tag::Compound(book));
        }
        self.set_block_entity(
            pos,
            Some(BlockEntity {
                id: "minecraft:lectern".into(),
                nbt,
            }),
        );
        self.lectern_set_book_state(pos, state, true);
        self.notify_lectern(pos);
        self.block_sound(None, "minecraft:item.book.put", pos, 1.0, 1.0);
        true
    }

    pub(super) fn lectern_book(&self, pos: [i32; 3]) -> Slot {
        let be = self.block_entity(pos)?;
        let book = be.nbt.get("Book")?.as_compound()?;
        crate::stack_nbt::from_nbt(book, |name| self.item_id(name))
    }

    pub(super) fn notify_lectern(&self, pos: [i32; 3]) {
        for tx in self.controls.lock().unwrap().values() {
            let _ = tx.send(Control::ContainerChanged(pos));
        }
    }

    pub(super) fn lectern_set_page(&self, pos: [i32; 3], page: i32) -> Option<i32> {
        let state = self.block(pos)?;
        if self.survival.placement.prop(state, "has_book") != Some("true") {
            return None;
        }
        let mut be = self.block_entity(pos)?;
        let pages = be
            .nbt
            .get("Book")
            .and_then(Tag::as_compound)
            .map(crate::redstone::book_pages)?;
        let page = page.clamp(0, pages.saturating_sub(1));
        let old = be.nbt.get("Page").and_then(Tag::as_i64).unwrap_or(0) as i32;
        if page != old {
            be.nbt.insert("Page".into(), Tag::Int(page));
            self.set_block_entity(pos, Some(be));
            self.notify_lectern(pos);
            if let Some(on) = self.survival.placement.with_prop(state, "powered", "true") {
                self.set_block(pos, on);
                self.wake_near(pos);
            }
            self.schedule(pos, crate::redstone::LECTERN_PAGE_IMPULSE_TICKS);
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 1043, pos, 0, false),
            );
        }
        Some(page)
    }

    pub(super) fn lectern_take_book(&self, pos: [i32; 3]) -> Slot {
        let state = self.block(pos)?;
        if self.survival.placement.prop(state, "has_book") != Some("true") {
            return None;
        }
        let mut be = self.block_entity(pos)?;
        let book = be.nbt.get("Book")?.as_compound()?.clone();
        let stack = crate::stack_nbt::from_nbt(&book, |name| self.item_id(name))?;
        be.nbt.remove("Book");
        be.nbt.insert("Page".into(), Tag::Int(0));
        self.set_block_entity(pos, Some(be));
        self.lectern_set_book_state(pos, state, false);
        self.wake_near(pos);
        self.notify_lectern(pos);
        Some(stack)
    }

    /// `LecternBlock.resetBookState`: выставить `has_book` и снять `powered`,
    /// затем обновить блок под лектором.
    pub(super) fn lectern_set_book_state(&self, pos: [i32; 3], state: u32, has_book: bool) {
        let pl = &self.survival.placement;
        let Some(next) = pl
            .with_prop(state, "powered", "false")
            .and_then(|s| pl.with_prop(s, "has_book", if has_book { "true" } else { "false" }))
        else {
            return;
        };
        self.set_block(pos, next);
        self.wake_near(pos);
    }

    /// Страница и число страниц лектора: для компаратора.
    pub(super) fn lectern_page_state(&self, pos: [i32; 3]) -> (bool, i32, i32) {
        let pl = &self.survival.placement;
        let Some(state) = self.block(pos) else {
            return (false, 0, 0);
        };
        let has_book = pl.prop(state, "has_book") == Some("true");
        let Some(nbt) = self
            .block_entity(pos)
            .filter(|b| b.id == "minecraft:lectern")
            .map(|b| b.nbt)
        else {
            return (has_book, 0, 0);
        };
        let page = nbt.get("Page").and_then(|t| t.as_i64()).unwrap_or(0) as i32;
        let pages = nbt
            .get("Book")
            .and_then(|t| t.as_compound())
            .map_or(0, crate::redstone::book_pages);
        (has_book, page, pages)
    }
}

#[cfg(test)]
mod tests {
    use super::bell_side;

    #[test]
    fn a_shot_strikes_the_side_it_came_from() {
        let east = [1.0, -0.1, 0.2];
        assert_eq!(bell_side([5.0 / 16.0, 0.5, 0.5], east), Some(4));
        let north = [0.1, -0.1, -1.0];
        assert_eq!(bell_side([0.45, 0.5, 11.0 / 16.0], north), Some(3));
        // Сверху — ни одна боковая плоскость не задета.
        assert_eq!(bell_side([0.45, 13.0 / 16.0, 0.52], [0.0, -1.0, 0.0]), None);
    }
}
