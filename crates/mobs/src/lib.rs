//! Мобы 26.3: мирные (`Cow`, `Pig`, `Sheep`, `Chicken`) и враждебные (`Zombie`).
//! Физика `LivingEntity.travel`, коллизия с блоками, `Mob.serverAiStep` с
//! селекторами целей ([`goals`]) и поиском пути ([`path`]), урон с
//! отбрасыванием и смерть.
//!
//! Здесь же правила естественного спавна (`NaturalSpawner`), света для
//! монстров, горения на солнце и исчезновения (`Mob.checkDespawn`): они не
//! трогают мир напрямую, а получают его через замыкания и проверяются тестами.

pub mod cube;
pub mod ghast;
pub mod goals;
mod nautilus;
pub mod path;
pub mod riding;
pub mod sulfur;
use chunkwake_protocol::inventory::Stack;
use chunkwake_world::nbt::Tag;
use goals::{CellInfo, Kin, LookControl, Out, Selector};
use path::{MoveControl, Navigation};
#[cfg(test)]
mod tests;

mod anger;
mod camel;
mod damage;
mod dragon;
mod effects;
mod enderman;
mod equipment;
mod genes;
mod golem;
mod horse;
mod horse_food;
mod light;
mod mannequin;
mod mob;
mod physics;
mod rules;
mod spawning;
mod species;
mod species_ticks;
pub mod squid;
pub mod steps;
mod tick;
mod variants;
mod wither;
mod world;

pub use anger::*;
pub use damage::*;
pub use dragon::*;
pub use effects::*;
pub use enderman::*;
pub use equipment::*;
pub use genes::*;
pub use golem::*;
pub use horse::*;
pub use horse_food::*;
pub use light::*;
pub use mannequin::*;
pub use mob::*;
pub use physics::*;
pub use rules::*;
pub use spawning::*;
pub use species::*;
pub use species_ticks::*;
pub use tick::*;
pub use variants::*;
pub use wither::*;
pub use world::*;
