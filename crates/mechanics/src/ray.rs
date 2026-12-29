//! Луч по форме блоков (`BlockGetter.clip`, `VoxelShape.clip`, `AABB.clip`).

/// Допуск граней (`AABB.clip`).
const EPSILON: f64 = 1.0e-7;

/// Место, где отрезок упёрся в блок.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wall {
    /// Доля пути от начала отрезка.
    pub t: f64,
    pub cell: [i32; 3],
    /// Ось задетой грани; какая из двух — видно по направлению.
    pub axis: usize,
}

/// `AABB.clip` по коробкам одной клетки: доля пути и ось грани входа.
pub fn clip_boxes(
    boxes: &[[f64; 6]],
    cell: [i32; 3],
    from: [f64; 3],
    d: [f64; 3],
) -> Option<(f64, usize)> {
    let mut best: Option<(f64, usize)> = None;
    for b in boxes {
        for axis in 0..3 {
            if d[axis].abs() <= EPSILON {
                continue;
            }
            let base = |i: usize| f64::from(cell[i]);
            let side = b[axis + 3 * usize::from(d[axis] < 0.0)];
            let t = (base(axis) + side - from[axis]) / d[axis];
            let inside = (0..3).filter(|&i| i != axis).all(|i| {
                let v = from[i] + d[i] * t;
                base(i) + b[i] - EPSILON < v && v < base(i) + b[i + 3] + EPSILON
            });
            if t > 0.0 && t < best.map_or(1.0, |b| b.0) && inside {
                best = Some((t, axis));
            }
        }
    }
    best
}

/// `BlockGetter.clip`: первая клетка на пути `from + d`, форму которой он
/// задевает. Начало внутри формы — удар сразу (`VoxelShape.clip`, 0.001 пути).
pub fn clip<S: AsRef<[[f64; 6]]>>(
    from: [f64; 3],
    d: [f64; 3],
    boxes: impl Fn([i32; 3]) -> S,
) -> Option<Wall> {
    if d.iter().map(|v| v * v).sum::<f64>() < EPSILON {
        return None;
    }
    // `BlockGetter.traverseBlocks`: клетки по порядку пути.
    let step = d.map(|v| if v > 0.0 { 1 } else { -1 });
    let mut cell = from.map(|v| v.floor() as i32);
    let end: [i32; 3] = std::array::from_fn(|i| (from[i] + d[i]).floor() as i32);
    let mut next: [f64; 3] = std::array::from_fn(|i| {
        if d[i] == 0.0 {
            return f64::INFINITY;
        }
        let face = f64::from(cell[i]) + if d[i] > 0.0 { 1.0 } else { 0.0 };
        (face - from[i]) / d[i]
    });
    let cells: i32 = (0..3).map(|i| (end[i] - cell[i]).abs()).sum();
    for _ in 0..=cells {
        let shape = boxes(cell);
        let shape = shape.as_ref();
        if !shape.is_empty() {
            let probe: [f64; 3] =
                std::array::from_fn(|i| from[i] + d[i] * 0.001 - f64::from(cell[i]));
            let within = |b: &[f64; 6]| (0..3).all(|i| b[i] <= probe[i] && probe[i] < b[i + 3]);
            if shape.iter().any(within) {
                let axis = (0..3).fold(0, |m, i| if d[i].abs() > d[m].abs() { i } else { m });
                return Some(Wall {
                    t: 0.001,
                    cell,
                    axis,
                });
            }
            if let Some((t, axis)) = clip_boxes(shape, cell, from, d) {
                return Some(Wall { t, cell, axis });
            }
        }
        let axis = (0..3).fold(0, |m, i| if next[i] < next[m] { i } else { m });
        cell[axis] += step[axis];
        next[axis] += 1.0 / d[axis].abs();
    }
    None
}

/// `CollisionGetter.noCollision` для рамки `pos ± half`: свободна ли она.
pub fn is_free<'s>(pos: [f64; 3], half: f64, boxes: impl Fn([i32; 3]) -> &'s [[f64; 6]]) -> bool {
    is_box_free(pos.map(|v| v - half), pos.map(|v| v + half), boxes)
}

/// То же для рамки с углами `lo` и `hi`.
pub fn is_box_free<'s>(
    lo: [f64; 3],
    hi: [f64; 3],
    boxes: impl Fn([i32; 3]) -> &'s [[f64; 6]],
) -> bool {
    let cell = |v: f64| v.floor() as i32;
    // Забор выше своей клетки, поэтому и клетка снизу.
    for y in cell(lo[1]) - 1..=cell(hi[1]) {
        for x in cell(lo[0])..=cell(hi[0]) {
            for z in cell(lo[2])..=cell(hi[2]) {
                let at = [f64::from(x), f64::from(y), f64::from(z)];
                let touches = |b: &[f64; 6]| {
                    (0..3).all(|i| {
                        at[i] + b[i] < hi[i] - EPSILON && at[i] + b[i + 3] > lo[i] + EPSILON
                    })
                };
                if boxes([x, y, z]).iter().any(touches) {
                    return false;
                }
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &[[f64; 6]] = &[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
    /// Закрытый люк внизу клетки.
    const FLAP: &[[f64; 6]] = &[[0.0, 0.0, 0.0, 1.0, 0.1875, 1.0]];
    const FENCE: &[[f64; 6]] = &[[0.375, 0.0, 0.375, 0.625, 1.5, 0.625]];

    fn at(cell: [i32; 3], shape: &'static [[f64; 6]]) -> impl Fn([i32; 3]) -> &'static [[f64; 6]] {
        move |c| if c == cell { shape } else { &[] }
    }

    #[test]
    fn ray_reaches_the_real_top_of_a_low_block() {
        let hit = clip([0.5, 2.0, 0.5], [0.0, -3.0, 0.0], at([0, 0, 0], FLAP)).unwrap();
        assert_eq!((hit.cell, hit.axis), ([0, 0, 0], 1));
        assert!((2.0 - 3.0 * hit.t - 0.1875).abs() < 1e-9);
        // Мимо столба забора.
        assert!(clip([0.1, 0.5, -1.0], [0.0, 0.0, 3.0], at([0, 0, 0], FENCE)).is_none());
        assert!(clip([0.5, 0.5, -1.0], [0.0, 0.0, 3.0], at([0, 0, 0], FENCE)).is_some());
    }

    #[test]
    fn ray_crosses_cells_in_order_and_stops_at_its_end() {
        let wall = |c: [i32; 3]| if c[0] >= 3 { FULL } else { &[] };
        let hit = clip([0.5, 0.5, 0.5], [5.0, 1.0, -1.0], wall).unwrap();
        assert_eq!((hit.cell[0], hit.axis), (3, 0));
        assert!((hit.t - 0.5).abs() < 1e-9);
        assert!(clip([0.5, 0.5, 0.5], [2.4, 0.0, 0.0], wall).is_none());
        assert!(clip([0.5, 0.5, 0.5], [0.0; 3], |_| FULL).is_none());
        // Начало внутри блока — удар сразу.
        assert_eq!(
            clip([3.5, 0.5, 0.5], [1.0, 0.0, 0.0], wall).unwrap().t,
            0.001
        );
    }

    #[test]
    fn free_box_sees_tall_neighbours_below() {
        assert!(!is_free([0.5, 1.4, 0.5], 0.06, at([0, 0, 0], FENCE)));
        assert!(is_free([0.5, 1.6, 0.5], 0.06, at([0, 0, 0], FENCE)));
        assert!(!is_free([0.5, 1.05, 0.5], 0.06, at([0, 0, 0], FULL)));
        assert!(is_free([0.5, 1.06, 0.5], 0.06, at([0, 0, 0], FULL)));
    }
}
