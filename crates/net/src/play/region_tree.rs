//! `LimitedRegion.generateTree`: дерево в чанках, которых в мире ещё нет.
//!
//! Блоки области держит Java (`PopulatorRegion`), поэтому запрос приносит их
//! с собой, а ответ — список изменённых клеток. К миру он не обращается:
//! чанк в этот момент ещё генерируется, и ожидание его заперло бы поток.

use super::*;
use chunkwake_worldgen::feature::{Heightmap, Level};
use std::fmt::Write as _;

/// Коробка блоков из запроса и правки поверх неё.
struct Region {
    from: [i32; 3],
    size: [i32; 3],
    min_y: i32,
    height: i32,
    /// `y`, затем `z`, затем `x`.
    blocks: Vec<u16>,
    changed: FastMap<[i32; 3], u32>,
    /// Порядок первых правок: в нём состояния видит плагин.
    order: Vec<[i32; 3]>,
    air: u32,
}

#[own_unit]
impl Region {
    /// `x0 y0 z0 dx dy dz низ высота|число состояние …`.
    fn parse(head: &[i32], runs: &str, air: u32) -> Option<Self> {
        let &[x0, y0, z0, dx, dy, dz, min_y, height] = head else {
            return None;
        };
        // 48×48 — вся область популятора.
        if !(1..=48).contains(&dx) || !(1..=48).contains(&dz) || !(1..=4096).contains(&dy) {
            return None;
        }
        let total = (dx * dy * dz) as usize;
        let mut blocks = Vec::with_capacity(total);
        let mut runs = runs.split_ascii_whitespace();
        while let Some(count) = runs.next() {
            let count: usize = count.parse().ok()?;
            let state: u16 = runs.next()?.parse().ok()?;
            if count > total - blocks.len() {
                return None;
            }
            blocks.resize(blocks.len() + count, state);
        }
        (blocks.len() == total).then_some(Self {
            from: [x0, y0, z0],
            size: [dx, dy, dz],
            min_y,
            height,
            blocks,
            changed: FastMap::default(),
            order: Vec::new(),
            air,
        })
    }
}

impl Level for Region {
    fn min_y(&self) -> i32 {
        self.min_y
    }
    fn height(&self) -> i32 {
        self.height
    }
    fn get(&self, x: i32, y: i32, z: i32) -> u32 {
        if let Some(&state) = self.changed.get(&[x, y, z]) {
            return state;
        }
        let [dx, dy, dz] = [x - self.from[0], y - self.from[1], z - self.from[2]];
        let [sx, sy, sz] = self.size;
        if !(0..sx).contains(&dx) || !(0..sy).contains(&dy) || !(0..sz).contains(&dz) {
            return self.air;
        }
        u32::from(self.blocks[((dy * sz + dz) * sx + dx) as usize])
    }
    fn set(&mut self, x: i32, y: i32, z: i32, state: u32) {
        if self.can_write(x, z)
            && (self.min_y..self.min_y + self.height).contains(&y)
            && self.changed.insert([x, y, z], state).is_none()
        {
            self.order.push([x, y, z]);
        }
    }
    fn can_write(&self, x: i32, z: i32) -> bool {
        (0..self.size[0]).contains(&(x - self.from[0]))
            && (0..self.size[2]).contains(&(z - self.from[2]))
    }
    fn surface(&self, _kind: Heightmap, x: i32, z: i32) -> i32 {
        let (low, high) = (self.min_y, self.min_y + self.height);
        (low..high)
            .rev()
            .find(|&y| self.get(x, y, z) != self.air)
            .map_or(low, |y| y + 1)
    }
    fn sea_level(&self) -> i32 {
        63
    }
    fn biome(&self, _x: i32, _y: i32, _z: i32) -> u32 {
        0
    }
}

/// Правки списком `x y z состояние …` в порядке `cells`.
pub(super) fn listing(cells: impl Iterator<Item = ([i32; 3], u32)>) -> String {
    let mut out = String::from("1");
    for ([x, y, z], state) in cells {
        let _ = write!(out, " {x} {y} {z} {state}");
    }
    out
}

/// `<фича> <сид> <x> <y> <z> <коробка>|<блоки>` → `1 x y z состояние …` или `0`.
pub(super) fn grow(plan: &PlayPlan, line: &str) -> String {
    let parsed = || {
        let (head, runs) = line.split_once('|')?;
        let mut head = head.split_ascii_whitespace();
        let name = head.next()?;
        let seed: i64 = head.next()?.parse().ok()?;
        let numbers: Vec<i32> = head.map(str::parse).collect::<Result<_, _>>().ok()?;
        let (origin, area) = numbers.split_first_chunk::<3>()?;
        let air = plan.survival.placement.default_state("minecraft:air")?;
        Some((name, seed, *origin, Region::parse(area, runs, air)?))
    };
    let Some((name, seed, origin, mut region)) = parsed() else {
        super::plugin_requests::unknown_request("regiontree", line);
        return "0".into();
    };
    if !super::commands::place_cmd::grow_into(plan, name, &mut region, origin, seed) {
        return "0".into();
    }
    listing(region.order.iter().map(|at| (*at, region.changed[at])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_reads_runs_and_keeps_edits_inside() {
        let area = [-16, 60, -16, 48, 2, 48, 0, 128];
        let mut r = Region::parse(&area, "2304 7 2303 0 1 9", 0).unwrap();
        assert_eq!(r.get(-16, 60, -16), 7);
        assert_eq!(r.get(31, 60, 31), 7);
        assert_eq!(r.get(-16, 61, -16), 0);
        assert_eq!(r.get(31, 61, 31), 9);
        // Мимо коробки по высоте — воздух, но писать туда можно.
        assert_eq!(r.get(0, 90, 0), 0);
        r.set(0, 90, 0, 5);
        r.set(0, 60, 0, 6);
        r.set(0, 90, 0, 8);
        // За областью и за высотой мира запись пропадает.
        r.set(32, 61, 0, 5);
        r.set(0, 128, 0, 5);
        assert_eq!(r.get(32, 61, 0), 0);
        assert_eq!(r.surface(Heightmap::WorldSurface, 0, 0), 91);
        let list = listing(r.order.iter().map(|at| (*at, r.changed[at])));
        assert_eq!(list, "1 0 90 0 8 0 60 0 6");
        // Неполная или лишняя лента — не коробка.
        assert!(Region::parse(&area, "2304 7", 0).is_none());
        assert!(Region::parse(&area, "9999 7", 0).is_none());
    }
}
