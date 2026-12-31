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

mod bee;
mod brawlers;
mod can_continue;
mod can_use;
mod cat;
mod context;
#[cfg(test)]
mod drills;
mod drowned;
mod errands;
mod fox;
mod kinds;
mod long_jump;
mod look;
mod muse;
mod names;
mod nether;
mod panda;
mod patrol;
mod roster;
mod selector;
mod spear;
mod spells;
mod start;
mod stop;
mod targets;
mod tick;
mod village;
mod visit;
mod water;
mod weapons;

use bee::stings;
pub use bee::{BeeGoal, BeeMind, HiveView, MAX_CROPS};
pub(crate) use bee::{bee_after, bee_step};
pub use brawlers::{Breeze, Roam};
use can_continue::*;
use can_use::*;
use cat::*;
pub use context::*;
pub(crate) use drowned::*;
use errands::boxed;
pub use errands::{Errand, LookKind};
pub use fox::{FOX_CROUCHED, FoxGoal};
pub use kinds::*;
pub use long_jump::{LongJump, Shore};
pub use look::*;
pub use muse::{Habits, Muse, Shares};
pub use names::{brained, key};
pub(crate) use nether::feel;
pub use nether::{Act, Covet, Find, Mood, PiglinLife, Saddle};
pub use panda::PandaGoal;
pub(crate) use panda::panda_tick;
use panda::{panda_bites, panda_calmed, panda_mates};
pub use patrol::*;
pub use roster::*;
pub use selector::*;
pub use spear::{Lance, Spear};
pub use spells::{Fang, Lob, Spell, SpellKind, evoker_fangs};
use start::*;
use stop::*;
pub(crate) use targets::should_panic;
pub use targets::was_hurt_recently;
use targets::*;
use tick::*;
use village::*;
pub use visit::Visit;
pub use water::*;
pub use weapons::*;
