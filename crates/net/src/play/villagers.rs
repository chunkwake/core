//! Жители и торговля (`Villager`, `MerchantMenu`, `MerchantOffer`).
//!
//! Житель — сущность `minecraft:villager` со своей профессией, уровнем,
//! опытом и списком сделок. ПКМ без приседа открывает `merchant`: слоты 0-1
//! под покупку, 2 — результат, 3-38 — инвентарь. `select_trade` выбирает
//! сделку, `container_click` по слоту 2 проводит обмен: забирает цену,
//! кладёт товар в курсор и увеличивает `uses`/`Xp` жителя; при достижении
//! порога (10/70/150/250 опыта) растёт уровень 1-5.

use super::*;
use rand::Rng;
use std::collections::BTreeMap;
#[cfg(test)]
mod tests;

mod brain;
mod breeding;
mod children;
mod doors;
mod entry;
mod farm;
mod goals;
mod golems;
mod harm;
mod job;
mod movement;
mod nbt;
mod raid;
mod rest;
mod rules;
mod social;
mod tick;
mod trader;
mod trades;
mod village_poi;

pub use entry::*;
pub use goals::*;
use nbt::*;
pub use rules::*;
