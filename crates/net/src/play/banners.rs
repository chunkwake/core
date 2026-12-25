//! Знамёна: блок-сущность (`BannerBlockEntity`) с узорами и именем из
//! предмета, обратно в предмет при поломке (`copy_components` таблицы
//! лута) и метки на картах (`MapItem.useOn` → `toggleBanner`,
//! `checkBanners` при перерисовке). Слоёв не больше 20
//! (`BannerBlockEntity.MAX_PATTERNS`); стоячее знамя держится на твёрдом
//! блоке снизу, настенное — на блоке за `facing`, без опоры ломается с
//! дропом (`canSurvive`/`updateShape`).

use super::*;
use crate::maps::{MapBanner, MapData};
use crate::placement::Placement;

const BANNER: &str = "minecraft:banner";

/// `BannerBlockEntity.MAX_PATTERNS`: лишние слои отбрасываются.
pub(super) const MAX_PATTERNS: usize = 20;

/// `BannerBlockEntity.setPatterns`: не больше 20 слоёв.
pub(super) fn clamp_patterns(layers: &mut Vec<(i32, i32)>) {
    layers.truncate(MAX_PATTERNS);
}

/// `BannerBlock.canSurvive` / `WallBannerBlock.canSurvive`: стоячее знамя
/// опирается на твёрдый блок снизу, настенное — на твёрдый блок за `facing`.
pub(super) fn can_survive(
    pl: &Placement,
    state: u32,
    pos: [i32; 3],
    at: impl Fn([i32; 3]) -> Option<u32>,
) -> bool {
    let Some(name) = pl.name(state) else {
        return true;
    };
    if name.ends_with("_wall_banner") {
        let Some(facing) = pl.prop(state, "facing") else {
            return false;
        };
        return at(crate::redstone::attached(pos, "wall", facing)).is_some_and(|s| pl.solid(s));
    }
    at([pos[0], pos[1] - 1, pos[2]]).is_some_and(|s| pl.solid(s))
}

/// `BannerBlock.updateShape`/`WallBannerBlock.updateShape`: после смены
/// блока `changed` на `new_state` знамёна без опоры ломаются
/// (`destroyBlock(pos, true)`).
pub(super) fn unsupported_after(
    pl: &Placement,
    changed: [i32; 3],
    new_state: u32,
    at: impl Fn([i32; 3]) -> Option<u32>,
) -> Vec<([i32; 3], u32)> {
    let mut broken = Vec::new();
    if pl.solid(new_state) {
        return broken;
    }
    let above = [changed[0], changed[1] + 1, changed[2]];
    if let Some(s) = at(above)
        && let Some(name) = pl.name(s)
        && banner_color(name).is_some()
        && !name.ends_with("_wall_banner")
    {
        broken.push((above, s));
    }
    for (d, facing) in [(2, "north"), (3, "south"), (4, "west"), (5, "east")] {
        let pos = crate::redstone::add(changed, crate::redstone::NEIGHBORS[d]);
        if let Some(s) = at(pos)
            && let Some(name) = pl.name(s)
            && name.ends_with("_wall_banner")
            && pl.prop(s, "facing") == Some(facing)
        {
            broken.push((pos, s));
        }
    }
    broken
}

/// Цвет знамени (номер `DyeColor`) по имени блока: `*_banner`, `*_wall_banner`.
pub(super) fn banner_color(block: &str) -> Option<u8> {
    let base = block.strip_prefix("minecraft:")?;
    let color = base
        .strip_suffix("_wall_banner")
        .or_else(|| base.strip_suffix("_banner"))?;
    chunkwake_protocol::components::DYE_COLORS
        .iter()
        .position(|&c| c == color)
        .map(|i| i as u8)
}

#[own_unit]
impl PlayPlan {
    /// `BannerBlockEntity` с компонентами предмета (`applyImplicitComponents`):
    /// `patterns` и `CustomName`; клиентам — `block_entity_data`
    /// (`getUpdatePacket` знамени есть всегда).
    pub(super) fn place_banner(&self, pos: [i32; 3], item: Slot) {
        // `components` пишется всегда (`saveWithoutMetadata`), пустой — тоже.
        let mut nbt = Compound::from([("components".into(), Tag::Compound(Compound::new()))]);
        if let Some(s) = item {
            let e = chunkwake_protocol::components::get(s.extra);
            let mut patterns = e.banner_patterns.clone();
            clamp_patterns(&mut patterns);
            if !patterns.is_empty() {
                nbt.insert(
                    "patterns".into(),
                    crate::stack_nbt::banner_layers_to_tag(&patterns),
                );
            }
            if let Some(n) = &e.custom_name {
                nbt.insert(
                    "CustomName".into(),
                    crate::stack_nbt::json_to_tag(&crate::stack_nbt::text_json(n)),
                );
            }
            // `applyImplicitComponents` кладёт в `components` ещё имя
            // предмета и настройки подсказки.
            let mut comps = Compound::new();
            if let Some(name) = &e.item_name {
                comps.insert(
                    "minecraft:item_name".into(),
                    crate::stack_nbt::json_to_tag(&crate::stack_nbt::text_json(name)),
                );
            }
            if e.hide_tooltip {
                comps.insert(
                    "minecraft:tooltip_display".into(),
                    Tag::Compound(Compound::from([
                        ("hide_tooltip".into(), Tag::Byte(1)),
                        ("hidden_components".into(), Tag::List(Vec::new())),
                    ])),
                );
            }
            if let Some(rarity) = e.rarity
                && let Some(name) =
                    chunkwake_protocol::components::RARITY_NAMES.get(rarity as usize)
            {
                comps.insert("minecraft:rarity".into(), Tag::String((*name).to_owned()));
            }
            if !comps.is_empty() {
                nbt.insert("components".into(), Tag::Compound(comps));
            }
        }
        self.set_block_entity(
            pos,
            Some(BlockEntity {
                id: BANNER.into(),
                nbt: nbt.clone(),
            }),
        );
        if let Some(&kind) = chunkwake_world::BLOCK_ENTITY_TYPES
            .get()
            .and_then(|t| t.get(BANNER))
        {
            let bytes = chunkwake_world::nbt::write_network(&nbt);
            self.hub.send(
                None,
                play::block_entity_data(self.ids.block_entity_data, pos, kind, &bytes),
            );
        }
    }

    /// `updateShape` без опоры: `destroyBlock(pos, true)` — знамя выпадает
    /// с узорами и именем (`copy_components`).
    pub(super) fn pop_banner(&self, pos: [i32; 3]) {
        self.break_drops(pos);
        self.set_block(pos, AIR);
    }

    /// `copy_components` из таблицы лута знамени: узоры и имя блок-сущности
    /// ложатся на выпавшее знамя.
    pub(crate) fn dress_banner_loot(
        &self,
        be: Option<&BlockEntity>,
        loot: Vec<Stack>,
    ) -> Vec<Stack> {
        let Some(be) = be.filter(|b| b.id == BANNER) else {
            return loot;
        };
        let mut patterns = be
            .nbt
            .get("patterns")
            .map(crate::stack_nbt::banner_layers_from_tag)
            .unwrap_or_default();
        // `loadAdditional`/`setPatterns` обрезают лишние слои у блок-сущности.
        clamp_patterns(&mut patterns);
        let name = be
            .nbt
            .get("CustomName")
            .map(|t| crate::stack_nbt::tag_to_json(t).to_string());
        let components = be.nbt.get("components").and_then(Tag::as_compound);
        let item_name = components
            .and_then(|c| c.get("minecraft:item_name"))
            .map(|t| crate::stack_nbt::tag_to_json(t).to_string());
        let tooltip = components
            .and_then(|c| c.get("minecraft:tooltip_display"))
            .and_then(Tag::as_compound)
            .and_then(|c| c.get("hide_tooltip"))
            .and_then(Tag::as_i64)
            .is_some_and(|v| v != 0);
        let rarity = components
            .and_then(|c| c.get("minecraft:rarity"))
            .and_then(Tag::as_str)
            .and_then(|name| {
                chunkwake_protocol::components::RARITY_NAMES
                    .iter()
                    .position(|&n| n == name)
            })
            .map(|i| i as u8);
        if patterns.is_empty()
            && name.is_none()
            && item_name.is_none()
            && !tooltip
            && rarity.is_none()
        {
            return loot;
        }
        loot.into_iter()
            .map(|mut s| {
                if self.item_name(s.item).ends_with("_banner") {
                    let mut e = (*chunkwake_protocol::components::get(s.extra)).clone();
                    e.banner_patterns = patterns.clone();
                    if name.is_some() {
                        e.custom_name = name.clone();
                    }
                    if item_name.is_some() {
                        e.item_name = item_name.clone();
                    }
                    if tooltip {
                        e.hide_tooltip = true;
                    }
                    if rarity.is_some() {
                        e.rarity = rarity;
                    }
                    s.extra = chunkwake_protocol::components::intern(e);
                }
                s
            })
            .collect()
    }

    /// `MapBanner.fromWorld`: знамя с блок-сущностью в этом месте.
    pub(super) fn map_banner_at(&self, pos: [i32; 3]) -> Option<MapBanner> {
        let color = banner_color(self.state_name(self.block(pos)?))?;
        let be = self.block_entity(pos).filter(|b| b.id == BANNER)?;
        let name = be
            .nbt
            .get("CustomName")
            .map(|t| crate::stack_nbt::tag_to_json(t).to_string());
        Some(MapBanner { pos, color, name })
    }

    /// `checkBanners` для перерисованных столбцов: метка без своего знамени
    /// снимается. Зовётся без блокировки мира.
    pub(super) fn check_map_banners(&self, map: &mut MapData, corners: &[(i32, i32)]) {
        for b in map.banners_in(corners) {
            if self.map_banner_at(b.pos).as_ref() != Some(&b) {
                map.remove_banner(&b);
            }
        }
    }

    /// `MapItem.useOn` по знамени: метка ставится или снимается. `false` —
    /// `InteractionResult.FAIL` (знамя вне карты, предел значков).
    pub(super) fn use_map_on_banner(&self, map: Stack, pos: [i32; 3]) -> bool {
        let Some(id) = self.map_id_of(map) else {
            return true;
        };
        let Some(banner) = self.map_banner_at(pos) else {
            // Знамя без блок-сущности: `fromWorld` → `null`, отказ.
            return self.toggle_map_banner(id, None);
        };
        self.toggle_map_banner(id, Some(banner))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Воздух (0), камень и два знамени: стоячее и настенное лицом на север.
    fn table() -> (Placement, u32, u32, u32) {
        let mut states = vec![Some(("minecraft:air".to_owned(), Vec::new()))];
        let stone = states.len() as u32;
        states.push(Some(("minecraft:stone".to_owned(), Vec::new())));
        let banner = states.len() as u32;
        states.push(Some((
            "minecraft:white_banner".to_owned(),
            vec![("rotation".to_owned(), "0".to_owned())],
        )));
        let wall = states.len() as u32;
        states.push(Some((
            "minecraft:white_wall_banner".to_owned(),
            vec![("facing".to_owned(), "north".to_owned())],
        )));
        // Бит 6 — `BlockState.isSolid` (`SolidDebugger`/`light.csv`).
        let mut sturdy = vec![0u8; states.len()];
        sturdy[stone as usize] = 63 | 1 << 6;
        (
            Placement::new(states, sturdy, Default::default()),
            stone,
            banner,
            wall,
        )
    }

    #[test]
    fn banners_need_solid_support() {
        let (pl, stone, banner, wall) = table();
        assert!(can_survive(&pl, banner, [0, 1, 0], |p| {
            (p == [0, 0, 0]).then_some(stone)
        }));
        assert!(!can_survive(&pl, banner, [0, 1, 0], |_| Some(0)));
        // Настенное лицом на север опирается на блок с юга (`z + 1`).
        assert!(can_survive(&pl, wall, [0, 0, 0], |p| {
            (p == [0, 0, 1]).then_some(stone)
        }));
        assert!(!can_survive(&pl, wall, [0, 0, 0], |p| {
            (p == [0, 0, -1]).then_some(stone)
        }));
    }

    #[test]
    fn losing_support_breaks_standing_and_wall_banners() {
        let (pl, _stone, banner, wall) = table();
        let at = |p: [i32; 3]| match p {
            [0, 1, 0] => Some(banner),
            [0, 0, -1] => Some(wall),
            _ => Some(0),
        };
        let broken = unsupported_after(&pl, [0, 0, 0], 0, at);
        assert_eq!(broken, vec![([0, 1, 0], banner), ([0, 0, -1], wall)]);
        // Твёрдая замена опоры ничего не ломает.
        assert!(unsupported_after(&pl, [0, 0, 0], 1, at).is_empty());
    }

    #[test]
    fn banner_layers_are_capped_at_twenty() {
        let mut layers: Vec<(i32, i32)> = (0..25).map(|i| (i, i % 16)).collect();
        clamp_patterns(&mut layers);
        assert_eq!(layers.len(), MAX_PATTERNS);
        assert_eq!(layers[19], (19, 3));
    }
}
