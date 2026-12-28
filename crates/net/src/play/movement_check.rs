//! Проверка шага игрока сервером (`handlePlayerPositionChange`).

use super::*;

/// `AABB.deflate(1.0E-5F)`.
const SLACK: f64 = 1.0e-5;

/// Высота, на которую игрок поднимается без прыжка (`step_height`).
const STEP: f64 = 0.6;

/// Почему шаг не принят (`PlayerFailMoveEvent.FailReason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// Прошёл сквозь препятствие: место, куда привело бы движение, другое.
    Wrongly,
    /// Новая рамка задела блок, которого прежняя не касалась.
    Clipped,
}

impl Refusal {
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::Wrongly => "MOVED_WRONGLY",
            Self::Clipped => "CLIPPED_INTO_BLOCK",
        }
    }
}

/// Рамка по точке опоры, ширине и высоте, сжатая на [`SLACK`].
fn frame(at: [f64; 3], (width, height): (f64, f64)) -> [f64; 6] {
    let half = width / 2.0 - SLACK;
    [
        at[0] - half,
        at[1] + SLACK,
        at[2] - half,
        at[0] + half,
        at[1] + height - SLACK,
        at[2] + half,
    ]
}

fn overlap(a: &[f64; 6], b: &[f64; 6]) -> bool {
    (0..3).all(|i| a[i] < b[i + 3] && b[i] < a[i + 3])
}

/// `isEntityCollidingWithAnythingNew`: есть ли среди коробок у новой рамки
/// такая, которой прежняя не касалась. Кто уже стоит в блоке, тот из него
/// выходит свободно.
fn hits_new(old: &[f64; 6], new: &[f64; 6], shapes: &[Vec<[f64; 6]>]) -> bool {
    shapes.iter().any(|shape| {
        shape.iter().any(|b| overlap(b, new)) && !shape.iter().any(|b| overlap(b, old))
    })
}

#[own_unit]
impl PlayPlan {
    /// Принимает ли сервер шаг `from → to`. Ваниль двигает игрока сама и
    /// сравнивает; без этого падение сквозь ещё не загруженный пол оставалось
    /// падением, хотя блоки на сервере были.
    pub(super) fn refuse_step(
        &self,
        uuid: Uuid,
        from: [f64; 3],
        to: [f64; 3],
        pushed: bool,
    ) -> Option<Refusal> {
        if from == to {
            return None;
        }
        let (pose, mode) = {
            let players = self.hub.players.lock().unwrap();
            let p = players.get(&uuid)?;
            if p.sleeping.is_some() {
                return None;
            }
            (p.pose, p.entry.game_mode)
        };
        if mode == 3 {
            return None;
        }
        let scale = self.player_attribute(uuid, "minecraft:scale");
        let (width, height, _) = pose_size(pose);
        let size = (width * scale, height * scale);
        let (old, new) = (frame(from, size), frame(to, size));
        self.with_world(|w| {
            if hits_new(&old, &new, &self.step_shapes(w, &new)) {
                return Some(Refusal::Clipped);
            }
            // Творческому режиму и только что подброшенному ваниль верит.
            if mode == 1 || pushed {
                return None;
            }
            let way: [f64; 3] = std::array::from_fn(|i| to[i] - from[i]);
            if way[0].powi(2) + way[2].powi(2) <= 0.0625 {
                return None;
            }
            let off =
                |got: [f64; 3]| (way[0] - got[0]).powi(2) + (way[2] - got[2]).powi(2) > 0.0625;
            let sweep = |at: [f64; 3], mv: [f64; 3]| self.sweep_box(at, size.0, size.1, mv, w);
            if !off(sweep(from, way)) {
                return None;
            }
            let up = sweep(from, [0.0, STEP * scale, 0.0])[1];
            let raised = [from[0], from[1] + up, from[2]];
            if !off(sweep(raised, [way[0], 0.0, way[2]])) {
                return None;
            }
            let stuck = self
                .step_shapes(w, &old)
                .iter()
                .flatten()
                .any(|b| overlap(b, &old));
            // Блоки, чья рамка зависит от идущего, движению не судья.
            let vague = self.vague_between(w, &old, &new);
            (!stuck && !vague).then_some(Refusal::Wrongly)
        })
    }

    /// Коробки блоков у рамки, по блоку. Леса, рыхлый снег, поршень и ящик
    /// шалкера зависят от того, кто и как стоит, — их не судим.
    fn step_shapes(&self, w: &WorldView<'_>, near: &[f64; 6]) -> Vec<Vec<[f64; 6]>> {
        let mut out = Vec::new();
        self.step_cells(near, |cell| {
            let Some(state) = w.block(cell).filter(|&s| s != AIR) else {
                return;
            };
            let boxes = self.shape_at(Some(state), cell);
            if boxes.is_empty() || self.vague_shape(state) {
                return;
            }
            out.push(
                boxes
                    .iter()
                    .map(|b| std::array::from_fn(|i| b[i] + f64::from(cell[i % 3])))
                    .collect(),
            );
        });
        out
    }

    fn vague_between(&self, w: &WorldView<'_>, a: &[f64; 6], b: &[f64; 6]) -> bool {
        let all = std::array::from_fn(|i| {
            if i < 3 {
                a[i].min(b[i])
            } else {
                a[i].max(b[i])
            }
        });
        let mut found = false;
        self.step_cells(&all, |cell| {
            found |= w
                .block(cell)
                .is_some_and(|s| s != AIR && self.vague_shape(s));
        });
        found
    }

    fn vague_shape(&self, state: u32) -> bool {
        let name = self.state_name(state);
        matches!(
            name,
            "minecraft:scaffolding" | "minecraft:powder_snow" | "minecraft:moving_piston"
        ) || name.ends_with("shulker_box")
    }

    /// Клетки рамки и ряд под ней: забор выше своей клетки.
    fn step_cells(&self, near: &[f64; 6], mut visit: impl FnMut([i32; 3])) {
        let low: [i32; 3] = std::array::from_fn(|i| near[i].floor() as i32);
        let high: [i32; 3] = std::array::from_fn(|i| near[i + 3].floor() as i32);
        for x in low[0]..=high[0] {
            for y in low[1] - 1..=high[1] {
                for z in low[2]..=high[2] {
                    visit([x, y, z]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f64, f64) = (0.6, 1.8);

    fn cube(x: f64, y: f64, z: f64) -> Vec<[f64; 6]> {
        vec![[x, y, z, x + 1.0, y + 1.0, z + 1.0]]
    }

    #[test]
    fn sinking_into_the_floor_is_new_contact() {
        let (old, new) = (
            frame([0.5, 101.0, 0.5], SIZE),
            frame([0.5, 100.9, 0.5], SIZE),
        );
        assert!(hits_new(&old, &new, &[cube(0.0, 100.0, 0.0)]));
    }

    #[test]
    fn standing_on_the_floor_or_leaving_a_block_is_fine() {
        let floor = [cube(0.0, 100.0, 0.0), cube(1.0, 100.0, 0.0)];
        let (old, new) = (
            frame([0.5, 101.0, 0.5], SIZE),
            frame([0.9, 101.0, 0.5], SIZE),
        );
        assert!(!hits_new(&old, &new, &floor));
        // Песок упал на игрока: он внутри блока и имеет право выйти.
        let (old, new) = (
            frame([0.5, 101.0, 0.5], SIZE),
            frame([0.7, 101.0, 0.5], SIZE),
        );
        assert!(!hits_new(&old, &new, &[cube(0.0, 101.0, 0.0)]));
    }
}
