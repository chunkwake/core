//! Живые мобы в `PlayPlan`: появление у клиентов, тик, удар игрока, смерть с лутом.
//! Логика самих мобов — в [`crate::mobs`].

use super::entity_events;
use super::*;
use crate::mobs::{self as mb, Mob, Species};
mod nautilus;
#[cfg(test)]
mod tests;

mod abilities;
pub(in crate::play) use abilities::clear_way;
pub(in crate::play) use happy_ghast::player_seat_pos;
mod plugin_extra;
pub(in crate::play) use plugin_extra::{read_mob_extra, write_mob_extra};
mod blows;
mod bucket;
mod chunk_mobs;
mod combat;
mod conversions;
mod copper_transport;
mod creaking;
mod dispensed;
mod enderman;
mod entry;
pub(in crate::play) mod golem_watch;
mod happy_ghast;
pub(in crate::play) mod hives;
mod interact;
mod loot;
mod menus;
mod meta;
mod mounts;
pub(in crate::play) mod natural_spawn;
mod nbt;
mod nbt_merge;
mod outs;
mod piglin;
mod requests;
mod spawn;
mod spells;
mod strikes;
mod surroundings;
mod tick;

use blows::Aftermath;
pub(in crate::play) use combat::*;
use conversions::{drowns, freezes_over};
pub(in crate::play) use entry::*;
pub(in crate::play) use interact::*;
use menus::{Menus, VillagerPoint};
pub(super) use meta::sound_source;
use meta::*;
use natural_spawn::*;
pub(in crate::play) use nbt::*;
use surroundings::*;
pub(in crate::play) use tick::SNOW_CATCH;
