//! Механики без сервера: блоки, предметы, контейнеры, выживание, редстоун.
//!
//! Здесь нет ни сессий, ни `PlayPlan`: крейт знает только данные ванилы и
//! состояние, которое ему передали. Поэтому правка игрового цикла
//! (`chunkwake-net`) его не пересобирает.

pub mod abilities;
pub mod anvil;
pub mod arrows;
pub mod attributes;
pub mod border;
pub mod brewing;
pub mod campfire;
pub mod cause;
pub mod click;
pub mod clone_item;
pub mod component_wire;
pub mod dimension;
pub mod dispense;
pub mod enchanting;
pub mod environment;
pub mod fire;
pub mod fluids;
pub mod furnace;
pub mod grindstone;
pub mod hoppers;
pub mod items;
pub mod leash;
pub mod live;
pub mod loot;
pub mod maps;
pub mod minecart;
pub mod mth;
pub mod nbt_path;
pub mod orbs;
pub mod par;
pub mod payload;
pub mod pistons;
pub mod placement;
pub mod plants;
pub mod player_nbt;
pub mod potions;
pub mod ray;
pub mod redstone;
pub mod side_chain;
pub mod smithing;
pub mod snbt;
pub mod soil;
pub mod sounds;
pub mod stack_nbt;
pub mod support;
pub mod survival;
pub mod swing;
pub mod tags;
pub mod team;
pub mod ticks;
pub mod tnt;
pub mod transform;
pub mod weather;
pub mod xp;
