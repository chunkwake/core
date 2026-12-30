//! Цели мобов: `GoalSelector`, `LookControl` и цели из `ai.goal`, перенос 26.3.
//!
//! У моба два селектора, как в `Mob`: `goalSelector` (движение, взгляд,
//! прыжок) и `targetSelector` (выбор цели). Полный проход селекторов —
//! на нечётных тиках `(tickCount + id) % 2` и на первом; в остальные тики
//! работают только цели с `requiresUpdateEveryTick` (`Mob.serverAiStep`).
//! Поэтому задержки целей без него делятся пополам (`reducedTickDelay`).
//!
//! Случайные числа идут из `Senses::rand` в том же порядке вызовов, что и
//! `RandomSource` в ванили; сами значения, понятно, другие.

use super::path;
use super::{Mob, Prey, PreyKind, Senses, Species, Temper, World, can_mate, dist2};
#[cfg(test)]
mod tests;

mod can_continue;
mod can_use;
mod cat;
mod context;
mod drowned;
mod kinds;
mod long_jump;
mod look;
mod names;
mod patrol;
mod roster;
mod selector;
mod start;
mod stop;
mod targets;
mod tick;
mod village;
mod water;
mod weapons;

use can_continue::*;
use can_use::*;
use cat::*;
pub use context::*;
pub(crate) use drowned::*;
pub use kinds::*;
pub use long_jump::{LongJump, Shore};
pub use look::*;
pub use names::{brained, key};
pub use patrol::*;
pub use roster::*;
pub use selector::*;
use start::*;
use stop::*;
pub(crate) use targets::should_panic;
use targets::*;
use tick::*;
use village::*;
pub use water::*;
pub use weapons::*;
