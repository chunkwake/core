//! `Player.hideEntity`/`showEntity` и `Entity.setVisibleByDefault`
//! (`CraftPlayer.invertedVisibilityEntities`): кому какая сущность не видна.
//!
//! Решение принимает слежение: скрытая сущность «вне дальности», поэтому её
//! нет ни сразу после `hideEntity`, ни когда игрок отошёл и вернулся.
use super::{Hub, PlayPlan};
use crate::live::Control;
use chunkwake_units::own_unit;
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Visibility {
    /// Без единого скрытия слежение не берёт замок.
    any: AtomicBool,
    state: RwLock<State>,
}

#[derive(Default)]
struct State {
    /// `setVisibleByDefault(false)`.
    hidden: FxHashSet<i32>,
    /// Игрок → сущность → (видимость обратна обычной, номер решения).
    flipped: FxHashMap<Uuid, FxHashMap<i32, (bool, u64)>>,
    last: u64,
}

#[chunkwake_units::own_unit]
impl State {
    fn hides(&self, viewer: Uuid, id: i32) -> bool {
        let flipped = self
            .flipped
            .get(&viewer)
            .and_then(|f| f.get(&id))
            .is_some_and(|f| f.0);
        self.hidden.contains(&id) ^ flipped
    }
}

#[chunkwake_units::own_unit]
impl Visibility {
    pub(super) fn hides(&self, viewer: Uuid, id: i32) -> bool {
        self.any.load(Ordering::Relaxed) && self.state.read().unwrap().hides(viewer, id)
    }

    pub(super) fn set_default(&self, id: i32, visible: bool) {
        let mut s = self.state.write().unwrap();
        if visible {
            s.hidden.remove(&id);
        } else {
            s.hidden.insert(id);
            self.any.store(true, Ordering::Relaxed);
        }
        for f in s.flipped.values_mut() {
            f.remove(&id);
        }
    }

    /// Перевернуть видимость. Скрытие действует сразу, показ — когда его
    /// применит сеанс: сначала запись таб-листа, потом сущность.
    fn flip(&self, viewer: Uuid, id: i32, on: bool) -> (u64, bool) {
        let mut s = self.state.write().unwrap();
        s.last += 1;
        let seq = s.last;
        let hide = s.hidden.contains(&id) ^ on;
        if hide {
            s.flipped.entry(viewer).or_default().insert(id, (on, seq));
            self.any.store(true, Ordering::Relaxed);
        }
        (seq, hide)
    }

    /// Показ дошёл до сеанса; `false` — после него было другое решение.
    fn settle(&self, viewer: Uuid, id: i32, on: bool, seq: u64) -> bool {
        let mut s = self.state.write().unwrap();
        let entry = s.flipped.entry(viewer).or_default().entry(id);
        let slot = entry.or_insert((on, seq));
        if slot.1 > seq {
            return false;
        }
        *slot = (on, seq);
        true
    }

    /// Игрок вышел: его решения и решения о нём.
    pub(super) fn forget(&self, viewer: Uuid, id: i32) {
        if !self.any.load(Ordering::Relaxed) {
            return;
        }
        let mut s = self.state.write().unwrap();
        s.flipped.remove(&viewer);
        s.hidden.remove(&id);
        for f in s.flipped.values_mut() {
            f.remove(&id);
        }
    }

    /// Сущности, о которых есть решения: номера не повторяются, и без
    /// чистки мёртвые копились бы.
    fn prune(&self, alive: impl Fn(i32) -> bool) {
        let ids: Vec<i32> = {
            let s = self.state.read().unwrap();
            let all = s.flipped.values().flat_map(|f| f.keys().copied());
            all.chain(s.hidden.iter().copied()).collect()
        };
        let dead: FxHashSet<i32> = ids.into_iter().filter(|&id| !alive(id)).collect();
        let mut s = self.state.write().unwrap();
        s.hidden.retain(|id| !dead.contains(id));
        for f in s.flipped.values_mut() {
            f.retain(|id, _| !dead.contains(id));
        }
    }
}

#[chunkwake_units::own_unit]
impl Hub {
    pub(super) fn hides(&self, viewer: Uuid, id: i32) -> bool {
        self.visibility.hides(viewer, id)
    }
}

#[own_unit]
impl PlayPlan {
    /// `flip <сущность> <0|1>` от плагина.
    pub(super) fn flip_visibility(&self, viewer: Uuid, rest: &str) -> Option<String> {
        let (id, on) = rest.trim().split_once(' ')?;
        let id: i32 = id.parse().ok()?;
        let (seq, hide) = self.hub.visibility.flip(viewer, id, on == "1");
        if seq % 4096 == 0 {
            self.hub.visibility.prune(|id| self.event_entity(id) != "-");
        }
        let who = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .find(|p| p.entity_id == id)
            .map(|p| p.entry.uuid);
        let control = Control::Visibility {
            id,
            on: on == "1",
            hide,
            seq,
            player: who,
        };
        if let Some(tx) = self.controls.lock().unwrap().get(&viewer) {
            let _ = tx.send(control);
        }
        Some("1".into())
    }

    /// Очередь сеанса дошла до [`Control::Visibility`]: пакет таб-листа, если
    /// сущность — игрок и решение ещё в силе.
    pub(super) fn settle_visibility(
        &self,
        viewer: Uuid,
        id: i32,
        on: bool,
        hide: bool,
        seq: u64,
        player: Option<Uuid>,
    ) -> Option<Vec<u8>> {
        if !hide && !self.hub.visibility.settle(viewer, id, on, seq) {
            return None;
        }
        let target = player?;
        if hide {
            return Some(chunkwake_protocol::play::player_info_remove(
                self.ids.player_info_remove,
                &[target],
            ));
        }
        let entry = self.hub.players.lock().unwrap().get(&target)?.entry.clone();
        Some(chunkwake_protocol::play::player_info_add(
            self.ids.player_info_update,
            &[entry],
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hide_beats_older_show() {
        let v = Visibility::default();
        let me = Uuid::from_u128(1);
        assert!(!v.hides(me, 5));
        let (_, hide) = v.flip(me, 5, true);
        assert!(hide && v.hides(me, 5));
        let (shown, hide) = v.flip(me, 5, false);
        // Показ ждёт сеанса.
        assert!(!hide && v.hides(me, 5));
        let (_, hide) = v.flip(me, 5, true);
        assert!(hide);
        assert!(!v.settle(me, 5, false, shown), "скрыли снова раньше показа");
        assert!(v.hides(me, 5));
        let (shown, _) = v.flip(me, 5, false);
        assert!(v.settle(me, 5, false, shown));
        assert!(!v.hides(me, 5));
    }

    #[test]
    fn hidden_by_default_is_shown_to_one() {
        let v = Visibility::default();
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        v.set_default(7, false);
        assert!(v.hides(a, 7) && v.hides(b, 7));
        let (seq, hide) = v.flip(a, 7, true);
        assert!(!hide && v.settle(a, 7, true, seq));
        assert!(!v.hides(a, 7) && v.hides(b, 7));
        // Смена обычной видимости сбрасывает решения игроков.
        v.set_default(7, true);
        assert!(!v.hides(a, 7) && !v.hides(b, 7));
        v.flip(b, 7, true);
        v.prune(|_| false);
        assert!(!v.hides(b, 7));
        v.flip(b, 9, true);
        v.forget(a, 9);
        assert!(!v.hides(b, 9));
    }
}
