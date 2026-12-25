//! `VaultBlockEntity$Server`, `VaultState`, `VaultServerData` и
//! `VaultSharedData`: автомат хранилища без привязки к серверу.

use super::trial_spawners::{put_or_remove, uuid_list, uuid_tag};
use chunkwake_protocol::inventory::Stack;
use chunkwake_world::nbt::{Compound, Tag};

/// `MAX_REWARD_PLAYERS`.
const MAX_REWARDED: usize = 128;
/// `UNLOCKING_DELAY_TICKS`.
const UNLOCKING_DELAY: i64 = 14;
/// `INSERT_FAIL_SOUND_BUFFER_TICKS`.
const FAIL_SOUND_BUFFER: i64 = 15;
/// `UPDATE_CONNECTED_PLAYERS_TICK_RATE`, паузы между выбросами и после них.
const STEP: i64 = 20;
/// `DISPLAY_CYCLE_TICK_RATE`.
const DISPLAY_PERIOD: i64 = 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum State {
    #[default]
    Inactive,
    Active,
    Unlocking,
    Ejecting,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Inactive => "inactive",
            Self::Active => "active",
            Self::Unlocking => "unlocking",
            Self::Ejecting => "ejecting",
        }
    }

    pub fn from_name(name: &str) -> Self {
        [Self::Active, Self::Unlocking, Self::Ejecting]
            .into_iter()
            .find(|s| s.name() == name)
            .unwrap_or_default()
    }
}

/// `VaultConfig`.
#[derive(Clone, Debug)]
pub(super) struct VaultConfig {
    pub loot_table: String,
    pub activation_range: f64,
    pub deactivation_range: f64,
    /// `None` — пустой ключ: хранилище не выдаёт добычу.
    pub key: Option<Stack>,
    pub display_table: Option<String>,
}

/// `VaultServerData` и `VaultSharedData`; стопки — уже разобранные.
#[derive(Clone, Debug, Default)]
pub(super) struct VaultData {
    /// В порядке добавления: лишние вытесняются с начала.
    pub rewarded: Vec<u128>,
    pub resumes_at: i64,
    /// Выбрасываются с конца.
    pub to_eject: Vec<Stack>,
    pub total_ejections: i32,
    pub display: Option<Stack>,
    pub connected: Vec<u128>,
    pub connected_range: f64,
    /// Не сохраняется.
    pub last_fail: i64,
}

impl VaultData {
    pub fn load(nbt: &Compound, stack: impl Fn(&Compound) -> Option<Stack>) -> Self {
        let empty = Compound::new();
        let part = |k: &str| nbt.get(k).and_then(Tag::as_compound).unwrap_or(&empty);
        let (server, shared) = (part("server_data"), part("shared_data"));
        let items = match server.get("items_to_eject") {
            Some(Tag::List(l)) => l
                .iter()
                .filter_map(Tag::as_compound)
                .filter_map(&stack)
                .collect(),
            _ => Vec::new(),
        };
        Self {
            rewarded: uuid_list(server, "rewarded_players"),
            resumes_at: server
                .get("state_updating_resumes_at")
                .and_then(Tag::as_i64)
                .unwrap_or(0),
            to_eject: items,
            total_ejections: server
                .get("total_ejections_needed")
                .and_then(Tag::as_i64)
                .unwrap_or(0) as i32,
            display: shared
                .get("display_item")
                .and_then(Tag::as_compound)
                .and_then(&stack),
            connected: uuid_list(shared, "connected_players"),
            connected_range: match shared.get("connected_particles_range") {
                Some(Tag::Double(d)) => *d,
                _ => 4.5,
            },
            last_fail: 0,
        }
    }

    pub fn store(&self, nbt: &mut Compound, stack: impl Fn(Stack) -> Option<Compound>) {
        let uuids = |v: &[u128]| {
            (!v.is_empty()).then(|| Tag::List(v.iter().map(|&u| uuid_tag(u)).collect()))
        };
        let mut server = Compound::new();
        put_or_remove(&mut server, "rewarded_players", uuids(&self.rewarded));
        put_or_remove(
            &mut server,
            "state_updating_resumes_at",
            (self.resumes_at != 0).then_some(Tag::Long(self.resumes_at)),
        );
        let items: Vec<Tag> = self
            .to_eject
            .iter()
            .filter_map(|&s| stack(s).map(Tag::Compound))
            .collect();
        put_or_remove(
            &mut server,
            "items_to_eject",
            (!items.is_empty()).then_some(Tag::List(items)),
        );
        put_or_remove(
            &mut server,
            "total_ejections_needed",
            (self.total_ejections != 0).then_some(Tag::Int(self.total_ejections)),
        );
        let mut shared = Compound::new();
        put_or_remove(
            &mut shared,
            "display_item",
            self.display.and_then(&stack).map(Tag::Compound),
        );
        put_or_remove(&mut shared, "connected_players", uuids(&self.connected));
        shared.insert(
            "connected_particles_range".into(),
            Tag::Double(self.connected_range),
        );
        nbt.insert("server_data".into(), Tag::Compound(server));
        nbt.insert("shared_data".into(), Tag::Compound(shared));
    }
}

/// Всё, что хранилищу нужно от мира.
pub(super) trait VaultEnv {
    fn now(&self) -> i64;
    /// `PlayerDetector.INCLUDING_CREATIVE_PLAYERS` без проверки взгляда.
    fn detect(&mut self, range: f64) -> Vec<u128>;
    /// Добыча таблицы для игрока; `None` — отмена `BlockDispenseLootEvent`.
    fn resolve_loot(&mut self, table: &str, player: u128) -> Option<Vec<Stack>>;
    /// Новый предмет витрины; `None` — отмена `VaultDisplayItemEvent`.
    fn display_item(&mut self, table: &str) -> Option<Option<Stack>>;
    /// Смена свойства блока; `false` — отменено `VaultChangeStateEvent`.
    fn change_state(&mut self, from: State, to: State, player: Option<u128>) -> bool;
    fn level_event(&mut self, event: i32, data: i32);
    fn sound(&mut self, name: &str, pitch: f32);
    fn eject(&mut self, item: Stack);
}

#[derive(Clone, Debug)]
pub(super) struct Vault {
    pub data: VaultData,
    pub config: VaultConfig,
    pub state: State,
    pub ominous: bool,
    /// `server_data.isDirty`: записать NBT.
    pub dirty: bool,
    /// `shared_data.isDirty`: записать и разослать.
    pub shared_dirty: bool,
}

impl Vault {
    pub fn new(data: VaultData, config: VaultConfig, state: State, ominous: bool) -> Self {
        Self {
            data,
            config,
            state,
            ominous,
            dirty: false,
            shared_dirty: false,
        }
    }

    fn pause_until(&mut self, at: i64) {
        self.data.resumes_at = at;
        self.dirty = true;
    }

    fn set_display(&mut self, item: Option<Stack>) {
        if self.data.display != item {
            self.data.display = item;
            self.shared_dirty = true;
        }
    }

    /// `cycleDisplayItemFromLootTable`.
    fn cycle_display(&mut self, state: State, env: &mut dyn VaultEnv) {
        if self.config.key.is_none() || state == State::Inactive {
            self.set_display(None);
            return;
        }
        let table = self
            .config
            .display_table
            .as_ref()
            .unwrap_or(&self.config.loot_table);
        if let Some(item) = env.display_item(table) {
            self.set_display(item);
        }
    }

    /// `updateConnectedPlayersWithinRange`.
    fn update_connected(&mut self, range: f64, env: &mut dyn VaultEnv) {
        let mut found = env.detect(range);
        found.retain(|p| !self.data.rewarded.contains(p));
        let same = found.len() == self.data.connected.len()
            && found.iter().all(|p| self.data.connected.contains(p));
        if !same {
            self.data.connected = found;
            self.shared_dirty = true;
        }
    }

    fn connected_state(&mut self, range: f64, env: &mut dyn VaultEnv) -> State {
        self.update_connected(range, env);
        self.pause_until(env.now() + STEP);
        if self.data.connected.is_empty() {
            State::Inactive
        } else {
            State::Active
        }
    }

    /// `setVaultState` с `onExit`/`onEnter`.
    fn set_state(&mut self, to: State, player: Option<u128>, env: &mut dyn VaultEnv) {
        let from = self.state;
        if !env.change_state(from, to, player) {
            return;
        }
        self.state = to;
        if from == State::Ejecting {
            env.sound("minecraft:block.vault.close_shutter", 1.0);
        }
        let flag = i32::from(self.ominous);
        match to {
            State::Inactive => {
                self.set_display(None);
                env.level_event(3016, flag);
            }
            State::Active => {
                if self.data.display.is_none() {
                    self.cycle_display(State::Active, env);
                }
                env.level_event(3015, flag);
            }
            State::Unlocking => env.sound("minecraft:block.vault.insert_item", 1.0),
            State::Ejecting => env.sound("minecraft:block.vault.open_shutter", 1.0),
        }
    }

    /// `tickAndGetNext`.
    fn next_state(&mut self, env: &mut dyn VaultEnv) -> State {
        match self.state {
            State::Inactive => self.connected_state(self.config.activation_range, env),
            State::Active => self.connected_state(self.config.deactivation_range, env),
            State::Unlocking => {
                self.pause_until(env.now() + STEP);
                State::Ejecting
            }
            State::Ejecting => {
                let Some(item) = self.data.to_eject.pop() else {
                    self.data.total_ejections = 0;
                    self.dirty = true;
                    return self.connected_state(self.config.deactivation_range, env);
                };
                // `ejectionProgress` считается до извлечения предмета.
                let progress = ejection_progress(
                    self.data.to_eject.len() + 1,
                    self.data.total_ejections.max(0) as usize,
                );
                env.eject(item);
                env.level_event(3017, 0);
                env.sound("minecraft:block.vault.eject_item", 0.8 + 0.4 * progress);
                self.set_display(self.data.to_eject.last().copied());
                self.pause_until(env.now() + STEP);
                State::Ejecting
            }
        }
    }

    /// `VaultBlockEntity$Server.tick`.
    pub fn tick(&mut self, env: &mut dyn VaultEnv) {
        if env.now() % DISPLAY_PERIOD == 0 && self.state == State::Active {
            self.cycle_display(State::Active, env);
        }
        if env.now() >= self.data.resumes_at {
            let next = self.next_state(env);
            if next != self.state {
                self.set_state(next, None, env);
            }
        }
    }

    /// Подходит ли стопка в руке (`isValidToInsert`).
    pub fn fits(&self, held: Stack) -> bool {
        self.config.key.is_some_and(|k| {
            held.item == k.item
                && held.extra == k.extra
                && held.damage == k.damage
                && held.count >= k.count
        })
    }

    /// `tryInsertKey`. Возвращает, сколько ключей забрать из руки.
    pub fn try_insert_key(&mut self, player: u128, held: Stack, env: &mut dyn VaultEnv) -> i32 {
        let Some(key) = self.config.key else { return 0 };
        if self.state == State::Inactive {
            return 0;
        }
        let fail = if !self.fits(held) {
            Some("minecraft:block.vault.insert_item_fail")
        } else if self.data.rewarded.contains(&player) {
            Some("minecraft:block.vault.reject_rewarded_player")
        } else {
            None
        };
        if let Some(sound) = fail {
            if env.now() >= self.data.last_fail + FAIL_SOUND_BUFFER {
                env.sound(sound, 1.0);
                self.data.last_fail = env.now();
            }
            return 0;
        }
        // Paper: ключ уже забран, когда `BlockDispenseLootEvent` отменяет выдачу.
        let Some(items) = env.resolve_loot(&self.config.loot_table, player) else {
            return key.count;
        };
        if items.is_empty() {
            return 0;
        }
        // `unlock`.
        self.data.total_ejections = items.len() as i32;
        self.data.to_eject = items;
        self.set_display(self.data.to_eject.last().copied());
        self.pause_until(env.now() + UNLOCKING_DELAY);
        self.set_state(State::Unlocking, Some(player), env);
        self.add_rewarded(player);
        self.update_connected(self.config.deactivation_range, env);
        key.count
    }

    /// `addToRewardedPlayers`.
    pub fn add_rewarded(&mut self, player: u128) {
        if self.data.rewarded.contains(&player) {
            return;
        }
        self.data.rewarded.push(player);
        if self.data.rewarded.len() > MAX_REWARDED {
            self.data.rewarded.remove(0);
        }
        self.dirty = true;
    }
}

/// `VaultServerData.ejectionProgress`: `left` — предметов перед выбросом.
fn ejection_progress(left: usize, total: usize) -> f32 {
    if total <= 1 {
        return 1.0;
    }
    1.0 - (left as f32 - 1.0) / (total as f32 - 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct World {
        now: i64,
        near: Vec<u128>,
        ejected: Vec<i32>,
        states: Vec<State>,
        cancel_loot: bool,
        fails: u32,
    }

    impl VaultEnv for World {
        fn now(&self) -> i64 {
            self.now
        }
        fn detect(&mut self, _: f64) -> Vec<u128> {
            self.near.clone()
        }
        fn resolve_loot(&mut self, _: &str, _: u128) -> Option<Vec<Stack>> {
            (!self.cancel_loot).then(|| vec![Stack::new(1, 1), Stack::new(2, 1)])
        }
        fn display_item(&mut self, _: &str) -> Option<Option<Stack>> {
            Some(Some(Stack::new(9, 1)))
        }
        fn change_state(&mut self, _: State, to: State, _: Option<u128>) -> bool {
            self.states.push(to);
            true
        }
        fn level_event(&mut self, _: i32, _: i32) {}
        fn sound(&mut self, name: &str, _: f32) {
            self.fails += u32::from(name.ends_with("_fail") || name.ends_with("_player"));
        }
        fn eject(&mut self, item: Stack) {
            self.ejected.push(item.item);
        }
    }

    const KEY: i32 = 50;

    fn vault() -> Vault {
        let config = VaultConfig {
            loot_table: "minecraft:chests/trial_chambers/reward".into(),
            activation_range: 4.0,
            deactivation_range: 4.5,
            key: Some(Stack::new(KEY, 1)),
            display_table: None,
        };
        Vault::new(VaultData::default(), config, State::Inactive, false)
    }

    fn run(v: &mut Vault, w: &mut World, ticks: i64) {
        for _ in 0..ticks {
            w.now += 1;
            v.tick(w);
        }
    }

    #[test]
    fn unlock_ejects_from_the_end_and_remembers_the_player() {
        let (mut v, mut w) = (vault(), World::default());
        run(&mut v, &mut w, 20);
        assert_eq!(v.state, State::Inactive);
        w.near = vec![5];
        run(&mut v, &mut w, 21);
        assert_eq!(v.state, State::Active);
        assert_eq!(v.data.connected, vec![5]);
        assert!(v.data.display.is_some());
        assert_eq!(v.try_insert_key(5, Stack::new(KEY, 3), &mut w), 1);
        assert_eq!(v.state, State::Unlocking);
        assert!(v.data.connected.is_empty());
        run(&mut v, &mut w, 100);
        assert_eq!(w.ejected, vec![2, 1]);
        assert_eq!(v.state, State::Inactive);
        assert_eq!(
            w.states,
            vec![
                State::Active,
                State::Unlocking,
                State::Ejecting,
                State::Inactive
            ]
        );
    }

    #[test]
    fn wrong_key_and_rewarded_player_are_refused() {
        let (mut v, mut w) = (vault(), World::default());
        w.now = 100;
        v.state = State::Active;
        assert_eq!(v.try_insert_key(5, Stack::new(KEY + 1, 1), &mut w), 0);
        v.add_rewarded(5);
        w.now += 20;
        assert_eq!(v.try_insert_key(5, Stack::new(KEY, 1), &mut w), 0);
        assert_eq!(w.fails, 2);
        assert_eq!(v.state, State::Active);
    }

    #[test]
    fn cancelled_loot_still_takes_the_key() {
        let (mut v, mut w) = (vault(), World::default());
        v.state = State::Active;
        w.cancel_loot = true;
        assert_eq!(v.try_insert_key(5, Stack::new(KEY, 1), &mut w), 1);
        assert_eq!(v.state, State::Active);
        assert!(v.data.rewarded.is_empty());
    }

    #[test]
    fn rewarded_list_is_capped_at_128() {
        let mut v = vault();
        for p in 0..200 {
            v.add_rewarded(p);
        }
        assert_eq!(v.data.rewarded.len(), 128);
        assert_eq!((v.data.rewarded[0], v.data.rewarded[127]), (72, 199));
    }

    #[test]
    fn data_roundtrips_through_nbt() {
        let mut data = VaultData {
            rewarded: vec![1, 2],
            resumes_at: 30,
            to_eject: vec![Stack::new(3, 2)],
            total_ejections: 2,
            display: Some(Stack::new(4, 1)),
            connected: vec![9],
            connected_range: 4.5,
            last_fail: 0,
        };
        let mut nbt = Compound::new();
        data.store(&mut nbt, |s| {
            Some(Compound::from([
                ("item".to_owned(), Tag::Int(s.item)),
                ("count".to_owned(), Tag::Int(s.count)),
            ]))
        });
        let back = VaultData::load(&nbt, |c| {
            let n = |k: &str| c.get(k).and_then(Tag::as_i64).map(|v| v as i32);
            Some(Stack::new(n("item")?, n("count")?))
        });
        assert_eq!(back.rewarded, data.rewarded);
        assert_eq!(back.to_eject, data.to_eject);
        assert_eq!(back.display, data.display);
        assert_eq!(back.connected, data.connected);
        data.rewarded.clear();
        assert_eq!((back.resumes_at, back.total_ejections), (30, 2));
    }
}
