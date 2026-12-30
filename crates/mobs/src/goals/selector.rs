//! `GoalSelector`: выбор и смена целей.

use super::*;

/// Общее у `TargetGoal`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetState {
    /// `targetMob`.
    pub target_mob: Option<u128>,
    pub unseen: i32,
    pub unseen_memory: i32,
}

impl Default for TargetState {
    fn default() -> Self {
        Self {
            target_mob: None,
            unseen: 0,
            unseen_memory: 60,
        }
    }
}

/// `WrappedGoal`.
#[derive(Clone, Debug, PartialEq)]
pub struct Wrapped {
    pub priority: u8,
    pub running: bool,
    /// Цель снял плагин (`MobGoals.removeGoal`).
    pub removed: bool,
    pub goal: Goal,
}

/// `GoalSelector`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selector {
    pub goals: Vec<Wrapped>,
    /// `lockedFlags` по битам флагов.
    pub(super) locked: [Option<usize>; 4],
}

#[chunkwake_units::own_unit]
impl Selector {
    pub fn new(goals: Vec<(u8, Goal)>) -> Self {
        Self {
            goals: goals
                .into_iter()
                .map(|(priority, goal)| Wrapped {
                    priority,
                    running: false,
                    removed: false,
                    goal,
                })
                .collect(),
            locked: [None; 4],
        }
    }

    pub fn running(&self, f: impl Fn(&Goal) -> bool) -> bool {
        self.goals.iter().any(|g| g.running && f(&g.goal))
    }

    pub(super) fn stop(&mut self, i: usize, m: &mut Mob, c: &mut Ctx) {
        if self.goals[i].running {
            self.goals[i].running = false;
            stop(&mut self.goals[i].goal, m, c);
        }
    }

    /// Остановить всё, что идёт: моба ведёт плагин.
    pub fn stop_all(&mut self, m: &mut Mob, c: &mut Ctx) {
        for i in 0..self.goals.len() {
            self.stop(i, m, c);
        }
        self.locked = [None; 4];
    }

    /// `GoalSelector.tick`: снять отпавшие, запустить подходящие, тикнуть.
    pub fn tick(&mut self, m: &mut Mob, c: &mut Ctx) {
        for i in 0..self.goals.len() {
            if self.goals[i].running
                && (self.goals[i].removed || !can_continue(&mut self.goals[i].goal, m, c))
            {
                self.stop(i, m, c);
            }
        }
        for slot in &mut self.locked {
            if slot.is_some_and(|i| !self.goals[i].running) {
                *slot = None;
            }
        }
        for i in 0..self.goals.len() {
            if self.goals[i].running || self.goals[i].removed {
                continue;
            }
            let flags = self.goals[i].goal.flags();
            let priority = self.goals[i].priority;
            // `goalCanBeReplacedForAllFlags`.
            let free = (0..4).filter(|b| flags & (1 << b) != 0).all(|b| {
                self.locked[b].is_none_or(|j| {
                    let held = &self.goals[j];
                    held.goal.interruptable() && priority < held.priority
                })
            });
            if !free || !can_use(&mut self.goals[i].goal, m, c) {
                continue;
            }
            for b in 0..4 {
                if flags & (1 << b) != 0 {
                    if let Some(j) = self.locked[b] {
                        self.stop(j, m, c);
                    }
                    self.locked[b] = Some(i);
                }
            }
            self.goals[i].running = true;
            start(&mut self.goals[i].goal, m, c);
        }
        self.tick_running(true, m, c);
    }

    /// `tickRunningGoals`.
    pub fn tick_running(&mut self, all: bool, m: &mut Mob, c: &mut Ctx) {
        for g in &mut self.goals {
            if g.running && !g.removed && (all || g.goal.every_tick()) {
                tick(&mut g.goal, m, c);
            }
        }
    }
}
