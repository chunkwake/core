//! Командные блоки: `CommandBlockEntity`, `BaseCommandBlock` и
//! `CommandBlock` 26.3.
//!
//! Блок-сущность хранит NBT как в ванили (`Command`, `SuccessCount`,
//! `CustomName`, `TrackOutput`, `LastOutput`, `UpdateLastExecution`,
//! `LastExecution`, `powered`, `conditionMet`, `auto`). Редактор открывается
//! gamemaster'у (творческий режим и права 2) пакетом `block_entity_data` с
//! типом `command_block`; правка приходит `set_command_block`. Тик идёт по
//! расписанию: импульсный блок запускается фронтом сигнала, повторяющий —
//! каждый тик, пока включён `auto` или есть сигнал; цепочка выполняется сразу
//! из `executeChain` с ограничением `max_command_sequence_length`.

use super::*;
use chunkwake_world::nbt::{Compound, Tag};

pub(super) const COMMAND_BLOCK: &str = "minecraft:command_block";
pub(super) const CHAIN_COMMAND_BLOCK: &str = "minecraft:chain_command_block";
pub(super) const REPEATING_COMMAND_BLOCK: &str = "minecraft:repeating_command_block";
pub(super) const ENTITY_ID: &str = "minecraft:command_block";

pub(super) fn is_command_block(name: &str) -> bool {
    matches!(
        name,
        COMMAND_BLOCK | CHAIN_COMMAND_BLOCK | REPEATING_COMMAND_BLOCK
    )
}

/// `CommandBlockEntity.Mode`: порядок как у ванильного enum в пакете
/// `set_command_block` — `SEQUENCE` (0), `AUTO` (1), `REDSTONE` (2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Sequence,
    Auto,
    Redstone,
}

#[chunkwake_units::own_unit]
impl Mode {
    fn of(name: &str) -> Option<Self> {
        match name {
            CHAIN_COMMAND_BLOCK => Some(Self::Sequence),
            REPEATING_COMMAND_BLOCK => Some(Self::Auto),
            COMMAND_BLOCK => Some(Self::Redstone),
            _ => None,
        }
    }

    fn block_name(self) -> &'static str {
        match self {
            Self::Sequence => CHAIN_COMMAND_BLOCK,
            Self::Auto => REPEATING_COMMAND_BLOCK,
            Self::Redstone => COMMAND_BLOCK,
        }
    }
}

/// `CommandBlock(automatic)`: `auto` по умолчанию истинно только у цепного
/// блока (`Blocks`: `new CommandBlock(true, …)`).
fn default_auto(name: &str) -> bool {
    name == CHAIN_COMMAND_BLOCK
}

/// `Direction.toYRot()`: взгляд командного блока — вдоль `facing`.
fn facing_yaw(pl: &crate::placement::Placement, state: u32) -> f32 {
    match pl.prop(state, "facing") {
        Some("south") => 0.0,
        Some("west") => 90.0,
        Some("north") => 180.0,
        Some("east") => 270.0,
        _ => 0.0,
    }
}

#[derive(Clone, Debug)]
struct CommandBlockData {
    command: String,
    success_count: i32,
    custom_name: Option<Tag>,
    track_output: bool,
    last_output: Option<Tag>,
    update_last_execution: bool,
    last_execution: i64,
    powered: bool,
    condition_met: bool,
    auto: bool,
}

#[chunkwake_units::own_unit]
impl CommandBlockData {
    fn nbt_bool(nbt: &Compound, key: &str, default: bool) -> bool {
        nbt.get(key)
            .and_then(Tag::as_i64)
            .map_or(default, |v| v != 0)
    }

    fn load(nbt: &Compound, auto_default: bool) -> Self {
        let command = nbt
            .get("Command")
            .and_then(Tag::as_str)
            .unwrap_or("")
            .to_owned();
        let success_count = nbt.get("SuccessCount").and_then(Tag::as_i64).unwrap_or(0) as i32;
        let track_output = Self::nbt_bool(nbt, "TrackOutput", true);
        // `BaseCommandBlock.load`: вывод читается, только пока он включён.
        let last_output = if track_output {
            nbt.get("LastOutput").cloned()
        } else {
            None
        };
        let update_last_execution = Self::nbt_bool(nbt, "UpdateLastExecution", true);
        let last_execution = if update_last_execution {
            nbt.get("LastExecution").and_then(Tag::as_i64).unwrap_or(-1)
        } else {
            -1
        };
        Self {
            command,
            success_count,
            custom_name: nbt.get("CustomName").cloned(),
            track_output,
            last_output,
            update_last_execution,
            last_execution,
            powered: Self::nbt_bool(nbt, "powered", false),
            condition_met: Self::nbt_bool(nbt, "conditionMet", false),
            auto: Self::nbt_bool(nbt, "auto", auto_default),
        }
    }

    fn save(&self, nbt: &mut Compound) {
        nbt.insert("Command".into(), Tag::String(self.command.clone()));
        nbt.insert("SuccessCount".into(), Tag::Int(self.success_count));
        match &self.custom_name {
            Some(name) => {
                nbt.insert("CustomName".into(), name.clone());
            }
            None => {
                nbt.remove("CustomName");
            }
        }
        nbt.insert("TrackOutput".into(), Tag::Byte(i8::from(self.track_output)));
        if self.track_output {
            match &self.last_output {
                Some(out) => {
                    nbt.insert("LastOutput".into(), out.clone());
                }
                None => {
                    nbt.remove("LastOutput");
                }
            }
        } else {
            nbt.remove("LastOutput");
        }
        nbt.insert(
            "UpdateLastExecution".into(),
            Tag::Byte(i8::from(self.update_last_execution)),
        );
        if self.update_last_execution && self.last_execution != -1 {
            nbt.insert("LastExecution".into(), Tag::Long(self.last_execution));
        } else {
            nbt.remove("LastExecution");
        }
        nbt.insert("powered".into(), Tag::Byte(i8::from(self.powered)));
        nbt.insert(
            "conditionMet".into(),
            Tag::Byte(i8::from(self.condition_met)),
        );
        nbt.insert("auto".into(), Tag::Byte(i8::from(self.auto)));
    }
}

/// NBT новой блок-сущности командного блока (`newBlockEntity`).
pub(super) fn default_nbt(name: &str) -> Compound {
    let mut nbt = Compound::new();
    nbt.insert("Command".into(), Tag::String(String::new()));
    nbt.insert("SuccessCount".into(), Tag::Int(0));
    nbt.insert("TrackOutput".into(), Tag::Byte(1));
    nbt.insert("UpdateLastExecution".into(), Tag::Byte(1));
    nbt.insert("powered".into(), Tag::Byte(0));
    nbt.insert("conditionMet".into(), Tag::Byte(0));
    nbt.insert("auto".into(), Tag::Byte(i8::from(default_auto(name))));
    nbt
}

/// NBT при установке предметом: `BlockItem.updateBlockEntityComponents` +
/// `CommandBlock.setPlacedBy`. Без `block_entity_data` вывод включается по
/// правилу `send_command_feedback`, `auto` — по типу блока. С компонентом
/// поля берутся из него, `auto` по умолчанию выключается, как при
/// `loadAdditional`; уже посчитанный соседний сигнал сохраняется.
pub(super) fn placed_nbt(
    name: &str,
    existing: Option<Compound>,
    component: Option<Compound>,
    send_feedback: bool,
) -> Compound {
    let mut nbt = match component {
        Some(mut data) => {
            if !data.contains_key("auto") {
                data.insert("auto".into(), Tag::Byte(0));
            }
            if let Some(old) = &existing {
                for key in ["powered", "conditionMet"] {
                    if let Some(value) = old.get(key) {
                        data.insert(key.into(), value.clone());
                    }
                }
            }
            data
        }
        None => {
            let mut nbt = existing.unwrap_or_else(|| default_nbt(name));
            nbt.insert("TrackOutput".into(), Tag::Byte(i8::from(send_feedback)));
            nbt
        }
    };
    // `setPlacedBy` создаёт блок-сущность с `auto` типа блока, если
    // `block_entity_data` не пришёл; в существующей она уже стоит.
    if !nbt.contains_key("auto") {
        nbt.insert("auto".into(), Tag::Byte(i8::from(default_auto(name))));
    }
    nbt
}

/// Время в `LastOutput` (`CloseableCommandBlockSource`: `HH:mm:ss `).
fn timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!(
        "{:02}:{:02}:{:02}",
        (secs / 3600) % 24,
        (secs / 60) % 60,
        secs % 60
    )
}

/// `canUseGameMasterBlocks`: творческий режим (`instabuild`) и права
/// gamemaster (уровень 2).
pub(super) fn can_use_game_master_blocks(plan: &PlayPlan, uuid: Uuid, game_mode: u8) -> bool {
    game_mode == 1 && plan.op_level(uuid) >= 2
}

#[own_unit]
impl PlayPlan {
    /// `CommandBlockEntity.isConditional`: свойство состояния блока.
    fn is_conditional(&self, state: u32) -> bool {
        self.survival.placement.prop(state, "conditional") == Some("true")
    }

    fn sync_command_block(&self, pos: [i32; 3], nbt: &Compound) {
        let Some(&kind) = chunkwake_world::BLOCK_ENTITY_TYPES
            .get()
            .and_then(|types| types.get(ENTITY_ID))
        else {
            return;
        };
        let bytes = chunkwake_world::nbt::write_network(nbt);
        let packet = play::block_entity_data(self.ids.block_entity_data, pos, kind, &bytes);
        self.hub.send_dim_except(self.active_dim(), None, packet);
    }

    /// Пакет открытия редактора для игрока (`ServerPlayer.openCommandBlock` —
    /// `block_entity_data` типа `command_block` с `saveCustomOnly`).
    pub(super) fn command_block_open_packet(&self, pos: [i32; 3]) -> Option<Vec<u8>> {
        let state = self.block(pos)?;
        let name = self.state_name(state).to_owned();
        if !is_command_block(&name) {
            return None;
        }
        let be = self.command_block_entity(pos, &name);
        let &kind = chunkwake_world::BLOCK_ENTITY_TYPES.get()?.get(ENTITY_ID)?;
        let bytes = chunkwake_world::nbt::write_network(&be.nbt);
        Some(play::block_entity_data(
            self.ids.block_entity_data,
            pos,
            kind,
            &bytes,
        ))
    }

    fn command_block_entity(&self, pos: [i32; 3], name: &str) -> BlockEntity {
        if let Some(be) = self.block_entity(pos).filter(|be| be.id == ENTITY_ID) {
            return be;
        }
        let be = BlockEntity {
            id: ENTITY_ID.into(),
            nbt: default_nbt(name),
        };
        self.set_block_entity(pos, Some(be.clone()));
        be
    }

    fn store_command_block(&self, pos: [i32; 3], cb: &CommandBlockData) -> BlockEntity {
        let mut be = self
            .block_entity(pos)
            .filter(|be| be.id == ENTITY_ID)
            .unwrap_or_else(|| BlockEntity {
                id: ENTITY_ID.into(),
                nbt: Compound::new(),
            });
        cb.save(&mut be.nbt);
        self.set_block_entity(pos, Some(be.clone()));
        be
    }

    /// `CommandBlockEntity.markConditionMet`: безусловный блок всегда готов;
    /// условный смотрит `SuccessCount > 0` у командного блока позади
    /// (против `facing`).
    fn command_block_condition_met(&self, pos: [i32; 3], state: u32) -> bool {
        if !self.is_conditional(state) {
            return true;
        }
        let Some(facing) = self.survival.placement.prop(state, "facing") else {
            return false;
        };
        let Some(dir) = crate::redstone::DIRS.iter().position(|d| *d == facing) else {
            return false;
        };
        let prev = crate::redstone::step(pos, crate::redstone::opposite(dir));
        let Some(prev_state) = self.block(prev) else {
            return false;
        };
        if !is_command_block(self.state_name(prev_state)) {
            return false;
        }
        self.block_entity(prev)
            .filter(|be| be.id == ENTITY_ID)
            .and_then(|be| be.nbt.get("SuccessCount").and_then(Tag::as_i64))
            .is_some_and(|success| success > 0)
    }

    /// `CommandBlock.neighborChanged`/`setPoweredAndUpdate`: обновить
    /// `powered`, на фронте запустить импульсный (и цепной не запускается), а
    /// повторяющийся с `auto` или питанием держать в очереди тиков.
    pub(super) fn command_block_update(&self, pos: [i32; 3], world: &crate::redstone::World<'_>) {
        let Some(state) = self.block(pos) else {
            return;
        };
        let name = self.state_name(state).to_owned();
        let Some(mode) = Mode::of(&name) else {
            return;
        };
        let be = self.command_block_entity(pos, &name);
        let mut cb = CommandBlockData::load(&be.nbt, default_auto(&name));
        let mut changed = false;
        let signal = world.powered(pos);
        if signal != cb.powered {
            cb.powered = signal;
            changed = true;
            if signal && !(cb.auto || mode == Mode::Sequence) {
                cb.condition_met = self.command_block_condition_met(pos, state);
                self.schedule(pos, 1);
            }
        }
        // `CommandBlockEntity.setAutomatic`: повторяющийся блок с `auto`
        // тикает сам, даже без сигнала (и после снятия сигнала продолжает).
        if mode == Mode::Auto && (cb.auto || cb.powered) {
            let ticking = self.sim().redstone_ticks.lock().unwrap().contains(pos);
            if !ticking {
                cb.condition_met = self.command_block_condition_met(pos, state);
                self.schedule(pos, 1);
                changed = true;
            }
        }
        if changed {
            self.store_command_block(pos, &cb);
        }
    }

    /// `CommandBlock.tick` из очереди отложенных тиков.
    pub(super) fn command_block_tick(
        &self,
        pos: [i32; 3],
        state: u32,
        _world: &crate::redstone::World<'_>,
    ) {
        let name = self.state_name(state).to_owned();
        let Some(mode) = Mode::of(&name) else {
            return;
        };
        let be = self.command_block_entity(pos, &name);
        let mut cb = CommandBlockData::load(&be.nbt, default_auto(&name));
        let old_condition = cb.condition_met;
        if mode == Mode::Auto {
            cb.condition_met = self.command_block_condition_met(pos, state);
            if old_condition {
                self.command_block_execute(pos, state, &mut cb);
            } else if self.is_conditional(state) {
                cb.success_count = 0;
            }
            if cb.powered || cb.auto {
                self.schedule(pos, 1);
            }
        } else if mode == Mode::Redstone {
            if old_condition {
                self.command_block_execute(pos, state, &mut cb);
            } else if self.is_conditional(state) {
                cb.success_count = 0;
            }
        } else {
            // Цепной блок не получает собственных отложенных тиков.
            return;
        }
        self.store_command_block(pos, &cb);
        self.notify_command_block_output(pos);
    }

    /// `CommandBlock.execute`: команда (если задана), затем цепочка по
    /// `facing`.
    fn command_block_execute(&self, pos: [i32; 3], state: u32, cb: &mut CommandBlockData) {
        if !cb.command.is_empty() {
            self.command_block_perform(pos, state, cb);
        } else {
            cb.success_count = 0;
        }
        let facing = self
            .survival
            .placement
            .prop(state, "facing")
            .and_then(|f| crate::redstone::DIRS.iter().position(|d| *d == f));
        if let Some(dir) = facing {
            self.command_block_execute_chain(pos, dir);
        }
    }

    /// `BaseCommandBlock.performCommand`: обновляет `SuccessCount`,
    /// `LastOutput` и `LastExecution`; `false` — тот же игровой тик
    /// (`gameTime == lastExecution`), цепочка дальше не идёт.
    fn command_block_perform(&self, pos: [i32; 3], state: u32, cb: &mut CommandBlockData) -> bool {
        let now = self.game_time.load(Ordering::Relaxed);
        if now == cb.last_execution {
            return false;
        }
        // Пасхалка `BaseCommandBlock.performCommand` (без обновления
        // `lastExecution`, как в байткоде).
        if cb.command.eq_ignore_ascii_case("Searge") {
            cb.last_output = Some(Tag::String("#itzlipofutzli".into()));
            cb.success_count = 1;
            return true;
        }
        cb.success_count = 0;
        let mut output = false;
        if self.rule_flag("command_blocks_work") && !cb.command.is_empty() {
            cb.last_output = None;
            // Команда может читать этот же блок (`/data get block`), поэтому
            // обнулённый счётчик и пустой вывод сохраняем до запуска.
            self.store_command_block(pos, cb);
            let line = cb.command.trim().trim_start_matches('/').to_owned();
            let name = cb
                .custom_name
                .as_ref()
                .map(|tag| self.command_block_component_text(tag))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "@".into());
            let inform = cb.track_output && self.rule_flag("command_block_output");
            let accept_success = cb.track_output && self.rule_flag("send_command_feedback");
            let source = commands::dispatch::Source {
                uuid: None,
                name,
                level: 2,
                inform_admins: inform,
            };
            let at = [
                pos[0] as f64 + 0.5,
                pos[1] as f64 + 0.5,
                pos[2] as f64 + 0.5,
            ];
            let yaw = facing_yaw(&self.survival.placement, state);
            let outcome = self.run_command_at(&source, &line, at, yaw, 0.0);
            let (text, success) = match &outcome {
                Some(commands::dispatch::Outcome::Feedback(value))
                | Some(commands::dispatch::Outcome::Broadcast(value)) => {
                    let failed = command_error(value);
                    let show = if failed {
                        cb.track_output
                    } else {
                        accept_success
                    };
                    (show.then(|| self.command_text(value)), i32::from(!failed))
                }
                Some(commands::dispatch::Outcome::Silent) => (None, 1),
                None => (
                    cb.track_output.then(|| format!("Unknown command: {line}")),
                    0,
                ),
            };
            cb.success_count = cb.success_count.wrapping_add(success);
            if let Some(text) = text {
                cb.last_output = Some(Tag::String(format!("{} {text}", timestamp())));
                output = true;
            }
        }
        if cb.update_last_execution {
            cb.last_execution = now;
        } else {
            cb.last_execution = -1;
        }
        let be = self.store_command_block(pos, cb);
        // `CloseableCommandBlockSource.sendSystemMessage` → `onUpdated`:
        // клиенту сразу уходит новый `LastOutput`.
        if output {
            self.sync_command_block(pos, &be.nbt);
        }
        true
    }

    /// `CommandBlock.executeChain`: идёт по цепным блокам вдоль `facing`
    /// предыдущего, не дольше `max_command_sequence_length` шагов.
    fn command_block_execute_chain(&self, pos: [i32; 3], dir: usize) {
        let mut remaining = self.rule_number("max_command_sequence_length");
        let mut at = pos;
        let mut direction = dir;
        loop {
            if remaining <= 0 {
                let max = self.rule_number("max_command_sequence_length").max(0);
                tracing::warn!("Command Block chain tried to execute more than {max} steps!");
                return;
            }
            remaining -= 1;
            at = crate::redstone::step(at, direction);
            let Some(state) = self.block(at) else {
                return;
            };
            let name = self.state_name(state).to_owned();
            if name != CHAIN_COMMAND_BLOCK {
                return;
            }
            let Some(mut be) = self.block_entity(at).filter(|be| be.id == ENTITY_ID) else {
                return;
            };
            let mut cb = CommandBlockData::load(&be.nbt, default_auto(&name));
            if !(cb.powered || cb.auto) {
                return;
            }
            // `CommandBlockEntity.getMode() == SEQUENCE` гарантирован именем
            // блока; проверка как в `executeChain`.
            let condition = self.command_block_condition_met(at, state);
            cb.condition_met = condition;
            if condition {
                if !self.command_block_perform(at, state, &mut cb) {
                    cb.save(&mut be.nbt);
                    self.set_block_entity(at, Some(be));
                    return;
                }
                self.notify_command_block_output(at);
            } else {
                if self.is_conditional(state) {
                    cb.success_count = 0;
                }
                cb.save(&mut be.nbt);
                self.set_block_entity(at, Some(be));
            }
            let Some(next) = self
                .survival
                .placement
                .prop(state, "facing")
                .and_then(|f| crate::redstone::DIRS.iter().position(|d| *d == f))
            else {
                return;
            };
            direction = next;
        }
    }

    /// `BaseCommandBlock.getName()`: компонент имени в строку.
    fn command_block_component_text(&self, tag: &Tag) -> String {
        match tag {
            Tag::String(text) => {
                let trimmed = text.trim_start();
                let looks_like_json = trimmed.starts_with('{')
                    || trimmed.starts_with('[')
                    || trimmed.starts_with('"');
                if looks_like_json
                    && let Ok(value) = serde_json::from_str::<serde_json::Value>(text)
                {
                    return self.command_text(&value);
                }
                text.clone()
            }
            other => {
                let value = crate::stack_nbt::tag_to_json(other);
                self.command_text(&value)
            }
        }
    }

    /// `CommandBlockEntity.setAutomatic`: включён ли сам собой блок, которому
    /// от этого полагается тик; `None` — не командный блок, цепной или уже
    /// под сигналом.
    pub(super) fn command_block_auto(&self, pos: [i32; 3]) -> Option<bool> {
        let name = self.state_name(self.block(pos)?);
        if !is_command_block(name) || name == "minecraft:chain_command_block" {
            return None;
        }
        let cb = CommandBlockData::load(&self.block_entity(pos)?.nbt, default_auto(name));
        (!cb.powered).then_some(cb.auto)
    }

    /// `CommandBlockEntity.scheduleTick` после включения `auto` данными.
    pub(super) fn command_block_enabled(&self, pos: [i32; 3]) {
        let Some(state) = self.block(pos) else { return };
        let name = self.state_name(state).to_owned();
        let be = self.command_block_entity(pos, &name);
        let mut cb = CommandBlockData::load(&be.nbt, default_auto(&name));
        cb.condition_met = self.command_block_condition_met(pos, state);
        self.store_command_block(pos, &cb);
        self.schedule(pos, 1);
    }

    /// `ServerLevel.updateNeighbourForOutputSignal`: достаточно пересчитать
    /// компараторов-соседей, читающих `SuccessCount`.
    fn notify_command_block_output(&self, pos: [i32; 3]) {
        self.contents_changed(pos);
    }

    /// `ServerGamePacketListenerImpl.handleSetCommandBlock`: смена режима,
    /// `conditional`, команды и вывода из пакета клиента.
    pub(super) fn apply_set_command_block(
        &self,
        pos: [i32; 3],
        command: &str,
        track_output: bool,
        conditional: bool,
        automatic: bool,
        mode_ordinal: i32,
    ) -> bool {
        let Some(old_state) = self.block(pos) else {
            return false;
        };
        let old_name = self.state_name(old_state).to_owned();
        let Some(old_mode) = Mode::of(&old_name) else {
            return false;
        };
        let new_mode = match mode_ordinal {
            0 => Mode::Sequence,
            1 => Mode::Auto,
            _ => Mode::Redstone,
        };
        let new_name = new_mode.block_name();
        let Some(facing) = self
            .survival
            .placement
            .prop(old_state, "facing")
            .map(str::to_owned)
        else {
            return false;
        };
        let Some(default_state) = self.survival.placement.default_state(new_name) else {
            return false;
        };
        let Some(new_state) = self
            .survival
            .placement
            .with_prop(default_state, "facing", &facing)
            .and_then(|s| {
                self.survival.placement.with_prop(
                    s,
                    "conditional",
                    if conditional { "true" } else { "false" },
                )
            })
        else {
            return false;
        };
        let mut be = self.command_block_entity(pos, &old_name);
        let mut cb = CommandBlockData::load(&be.nbt, default_auto(&old_name));
        let old_auto = cb.auto;
        cb.command = command.to_owned();
        cb.success_count = 0;
        cb.track_output = track_output;
        if !track_output {
            cb.last_output = None;
        }
        cb.auto = automatic;
        if new_state != old_state {
            // `set_block` уносит старую блок-сущность при смене типа блока;
            // ванила при флаге 2 оставляет её на месте.
            self.set_block(pos, new_state);
        }
        cb.save(&mut be.nbt);
        self.set_block_entity(pos, Some(be.clone()));
        // `setAutomatic`: включение auto у не-цепного блока без питания
        // планирует тик. `onModeSwitch`: переключение на повторяющийся при
        // `auto` или питании тоже планирует тик.
        let mut schedule = !old_auto && automatic && !cb.powered && new_mode != Mode::Sequence;
        if old_mode != new_mode && new_mode == Mode::Auto && (cb.powered || cb.auto) {
            schedule = true;
        }
        if schedule {
            cb.condition_met = self.command_block_condition_met(pos, new_state);
            cb.save(&mut be.nbt);
            self.set_block_entity(pos, Some(be.clone()));
            self.schedule(pos, 1);
        }
        self.sync_command_block(pos, &be.nbt);
        true
    }
}
