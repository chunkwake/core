//! Осада деревни зомби (`VillageSiege`).

use super::*;
use crate::mobs::Species;

/// Метка часов `minecraft:roll_village_siege`.
const ROLL: i64 = 18_000;

#[derive(Default)]
pub(in crate::play) struct SiegeState {
    /// `SIEGE_TONIGHT`.
    tonight: bool,
    /// `hasSetupSiege`.
    ready: bool,
    center: [i32; 3],
    zombies: i32,
    next: i32,
}

#[own_unit]
impl PlayPlan {
    /// `VillageSiege.tick`: в полночь бросок 1/10, затем 20 зомби у деревни
    /// по одному раз в 3 тика.
    pub(in crate::play) fn siege_tick(&self) {
        let mut siege = self.siege.lock().unwrap();
        if self.bright_outside() || !self.monsters_spawn() {
            siege.tonight = false;
            siege.ready = false;
            return;
        }
        if self.day_time.load(Ordering::Relaxed).rem_euclid(24_000) == ROLL {
            siege.tonight = below(10) == 0;
        }
        if !siege.tonight {
            return;
        }
        let village = self.village();
        if !siege.ready {
            if !self.siege_setup(&mut siege, &village) {
                return;
            }
            siege.ready = true;
        }
        if siege.next > 0 {
            siege.next -= 1;
            return;
        }
        siege.next = 2;
        if siege.zombies <= 0 {
            siege.tonight = false;
            return;
        }
        siege.zombies -= 1;
        let center = siege.center;
        // Появление моба вызывает события плагинов: замок уже не нужен.
        drop(siege);
        if let Some([x, y, z]) = self.siege_spot(center, &village) {
            self.spawn_mob(
                Species::Zombie,
                [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
                rand::random::<f32>() * 360.0,
                false,
                Some("VILLAGE_INVASION"),
            );
        }
    }

    /// `VillageSiege.tryToSetupSiege`.
    fn siege_setup(&self, siege: &mut SiegeState, village: &Village) -> bool {
        let players: Vec<[i32; 3]> = self
            .live
            .lock()
            .unwrap()
            .values()
            .filter(|l| l.dimension == self.active_dim() && l.game_mode != 3)
            .map(|l| block_pos(l.pos))
            .collect();
        for pos in players {
            // Тег биомов `#minecraft:without_zombie_sieges`.
            if !village.has(pos)
                || self.biome_name_at(pos).as_deref() == Some("minecraft:mushroom_fields")
            {
                continue;
            }
            for _ in 0..10 {
                let angle = rand::random::<f32>() * std::f32::consts::TAU;
                siege.center = [
                    pos[0] + (angle.cos() * 32.0).floor() as i32,
                    pos[1],
                    pos[2] + (angle.sin() * 32.0).floor() as i32,
                ];
                if self.siege_spot(siege.center, village).is_some() {
                    siege.next = 0;
                    siege.zombies = 20;
                    break;
                }
            }
            return true;
        }
        false
    }

    /// `VillageSiege.findRandomSpawnPos`.
    fn siege_spot(&self, center: [i32; 3], village: &Village) -> Option<[i32; 3]> {
        (0..10).find_map(|_| {
            let (x, z) = (center[0] + below(16) - 8, center[2] + below(16) - 8);
            let y = self.with_world(|w| self.surface_y(w, x, z))? + 1;
            let pos = [x, y, z];
            (village.has(pos)
                && self.place_fits(Species::Zombie, pos)
                && self.dark_for_monsters(pos))
            .then_some(pos)
        })
    }
}
