//! `EntityInsideBlockEvent` для игроков и мобов.
//!
//! Отменённая клетка на этот тик считается воздухом для пробы окружения:
//! огонь, лава, кактус, ягоды, рыхлый снег и костёр не действуют.

use super::*;

/// Клетки, которые задевает рамка сущности (как в `environment::probe`).
fn box_cells(pos: [f64; 3], width: f64, height: f64) -> impl Iterator<Item = [i32; 3]> {
    let half = width / 2.0;
    let low = |v: f64| v.floor() as i32;
    let high = |v: f64| (v - 1e-6).floor() as i32;
    let (y0, y1) = (low(pos[1]), high(pos[1] + height));
    let (z0, z1) = (low(pos[2] - half), high(pos[2] + half));
    (low(pos[0] - half)..=high(pos[0] + half))
        .flat_map(move |x| (y0..=y1).flat_map(move |y| (z0..=z1).map(move |z| [x, y, z])))
}

/// Блоки, у которых есть `entityInside`.
fn has_contact(name: &str) -> bool {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(
        name,
        "fire"
            | "soul_fire"
            | "lava"
            | "cactus"
            | "cobweb"
            | "sweet_berry_bush"
            | "powder_snow"
            | "nether_portal"
            | "end_portal"
            | "end_gateway"
            | "campfire"
            | "soul_campfire"
            | "wither_rose"
            | "honey_block"
            | "bubble_column"
            | "tripwire"
            | "water_cauldron"
            | "lava_cauldron"
            | "powder_snow_cauldron"
    ) || name.ends_with("_pressure_plate")
}

#[own_unit]
impl PlayPlan {
    /// Событие на каждую задетую клетку; возвращает отменённые.
    pub(super) fn inside_block_events(
        &self,
        token: &str,
        pos: [f64; 3],
        width: f64,
        height: f64,
    ) -> Vec<[i32; 3]> {
        box_cells(pos, width, height)
            .filter(|&cell| {
                self.block(cell)
                    .is_some_and(|s| has_contact(self.state_name(s)))
                    && self.entity_cancelled(Event::EntityInsideBlock, || {
                        format!("{token} {} {} {}", cell[0], cell[1], cell[2])
                    })
            })
            .collect()
    }

    /// Рамка задевает розу иссушения.
    pub(super) fn in_wither_rose(
        &self,
        w: &WorldView<'_>,
        pos: [f64; 3],
        (width, height): (f64, f64),
    ) -> bool {
        box_cells(pos, width, height).any(|c| {
            w.block(c)
                .is_some_and(|s| self.state_name(s) == "minecraft:wither_rose")
        })
    }

    /// То же для всех живых мобов: до тика и вне замка мобов.
    pub(super) fn mob_inside_blocks(&self) -> HashMap<i32, Vec<[i32; 3]>> {
        if !self.wants(Event::EntityInsideBlock) {
            return HashMap::new();
        }
        let mobs: Vec<_> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| e.mob.alive())
            .map(|(&id, e)| (id, e.mob.species, e.mob.pos, e.mob.size()))
            .collect();
        mobs.into_iter()
            .filter_map(|(id, species, pos, (width, height))| {
                let token = entity_events::mob_token(id, species);
                let cells = self.inside_block_events(&token, pos, width, height);
                (!cells.is_empty()).then_some((id, cells))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_cells_cover_the_entity() {
        let cells: Vec<_> = box_cells([0.5, 1.0, 0.5], 0.6, 1.8).collect();
        assert_eq!(cells, vec![[0, 1, 0], [0, 2, 0]]);
        assert_eq!(box_cells([1.0, 0.0, 0.5], 0.6, 0.5).count(), 2);
    }

    #[test]
    fn only_contact_blocks_fire() {
        assert!(has_contact("minecraft:cactus"));
        assert!(has_contact("minecraft:oak_pressure_plate"));
        assert!(!has_contact("minecraft:stone"));
    }
}
