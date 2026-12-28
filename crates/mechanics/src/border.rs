//! Граница мира (`WorldBorder`).

/// Диаметр ванильной границы: `WorldBorder.MAX_SIZE`.
pub const BORDER_MAX_SIZE: f64 = 5.9999968e7;

/// Край мира, за который центр и кромка границы не выходят.
pub const BORDER_MAX_CENTER: f64 = 2.9999984e7;

/// Граница мира. Поля анимации живут только в памяти: на диск пишется итог.
#[derive(Clone, Debug)]
pub struct WorldBorder {
    pub center_x: f64,
    pub center_z: f64,
    /// Диаметр в начале сдвига.
    pub from: f64,
    /// Диаметр в конце сдвига. Без анимации равен `from`.
    pub to: f64,
    /// Игровое время начала сдвига. `lerp_ticks == 0` — граница стоит.
    pub lerp_start: i64,
    pub lerp_ticks: i64,
    pub damage: f32,
    pub buffer: f32,
    pub warning_blocks: i32,
    /// В тиках (с 26.x), 15 секунд.
    pub warning_time: i32,
}

impl Default for WorldBorder {
    fn default() -> Self {
        Self {
            center_x: 0.0,
            center_z: 0.0,
            from: BORDER_MAX_SIZE,
            to: BORDER_MAX_SIZE,
            lerp_start: 0,
            lerp_ticks: 0,
            damage: 0.2,
            buffer: 5.0,
            warning_blocks: 5,
            warning_time: 300,
        }
    }
}

#[chunkwake_units::own_unit]
impl WorldBorder {
    /// Диаметр в момент `now`.
    pub fn size_at(&self, now: i64) -> f64 {
        if self.lerp_ticks <= 0 {
            return self.to;
        }
        let elapsed = (now - self.lerp_start).clamp(0, self.lerp_ticks);
        let t = elapsed as f64 / self.lerp_ticks as f64;
        self.from + (self.to - self.from) * t
    }

    /// Урон `LivingEntity.baseTick` в точке `(x, z)`.
    ///
    /// `dist` — расстояние до кромки плюс `safeZone`. Снаружи и при ненулевом
    /// уроне за блок это `max(1, floor(-dist * damage))`, иначе `0`.
    pub fn outside_damage(&self, now: i64, x: f64, z: f64) -> f32 {
        let per_block = f64::from(self.damage);
        if per_block <= 0.0 {
            return 0.0;
        }
        let dist = self.distance_to(now, x, z) + f64::from(self.buffer);
        if dist >= 0.0 {
            return 0.0;
        }
        ((-dist) * per_block).floor().max(1.0) as f32
    }

    /// `WorldBorder.getDistanceToBorder(x, z)`: расстояние до ближайшей
    /// кромки. Отрицательное снаружи, положительное внутри.
    pub fn distance_to(&self, now: i64, x: f64, z: f64) -> f64 {
        let half = self.size_at(now) / 2.0;
        let (min_x, max_x) = (self.center_x - half, self.center_x + half);
        let (min_z, max_z) = (self.center_z - half, self.center_z + half);
        let from_west = x - min_x;
        let from_east = max_x - x;
        let from_north = z - min_z;
        let from_south = max_z - z;
        from_west.min(from_east).min(from_north).min(from_south)
    }

    /// `WorldBorder.isWithinBounds(x, z, margin)`.
    pub fn is_within(&self, now: i64, x: f64, z: f64, margin: f64) -> bool {
        let half = self.size_at(now) / 2.0;
        x >= self.center_x - half - margin
            && x < self.center_x + half + margin
            && z >= self.center_z - half - margin
            && z < self.center_z + half + margin
    }

    /// `WorldBorder.clampToBounds`: блок для поиска портала после
    /// масштабирования координат между измерениями.
    pub fn clamp_to_bounds(&self, now: i64, pos: [f64; 3]) -> [i32; 3] {
        let half = self.size_at(now) / 2.0;
        let clamp = |value: f64, center: f64| {
            let min = (center - half).max(-BORDER_MAX_CENTER).floor() as i32;
            let max = (center + half).min(BORDER_MAX_CENTER).ceil() as i32 - 1;
            (value.floor() as i32).clamp(min, max.max(min))
        };
        [
            clamp(pos[0], self.center_x),
            pos[1].floor() as i32,
            clamp(pos[2], self.center_z),
        ]
    }

    /// `WorldBorder.isWithinBounds(BlockPos)`: блок может пересекать
    /// границу даже тогда, когда его центр уже снаружи.
    pub fn contains_block(&self, now: i64, pos: [i32; 3]) -> bool {
        let half = self.size_at(now) / 2.0;
        let min_x = (self.center_x - half).max(-BORDER_MAX_CENTER);
        let max_x = (self.center_x + half).min(BORDER_MAX_CENTER);
        let min_z = (self.center_z - half).max(-BORDER_MAX_CENTER);
        let max_z = (self.center_z + half).min(BORDER_MAX_CENTER);
        pos[0] as f64 + 1.0 > min_x
            && (pos[0] as f64) < max_x
            && pos[2] as f64 + 1.0 > min_z
            && (pos[2] as f64) < max_z
    }

    /// Прямоугольник целых блоков целиком внутри границы. `max` включён.
    pub fn contains_box(&self, now: i64, min: [i32; 2], max: [i32; 2]) -> bool {
        let half = self.size_at(now) / 2.0;
        (min[0] as f64) >= (self.center_x - half).max(-BORDER_MAX_CENTER)
            && (max[0] as f64 + 1.0) <= (self.center_x + half).min(BORDER_MAX_CENTER)
            && (min[1] as f64) >= (self.center_z - half).max(-BORDER_MAX_CENTER)
            && (max[1] as f64 + 1.0) <= (self.center_z + half).min(BORDER_MAX_CENTER)
    }

    /// Останавливает горизонтальное движение коробки у кромки. Если коробка
    /// уже оказалась снаружи (например, граница сжалась), путь обратно открыт.
    pub fn clip_movement(
        &self,
        now: i64,
        from: [f64; 3],
        mut to: [f64; 3],
        width: f64,
    ) -> [f64; 3] {
        let half = self.size_at(now) / 2.0;
        let radius = width / 2.0;
        let min_x = (self.center_x - half).max(-BORDER_MAX_CENTER) + radius;
        let max_x = (self.center_x + half).min(BORDER_MAX_CENTER) - radius;
        let min_z = (self.center_z - half).max(-BORDER_MAX_CENTER) + radius;
        let max_z = (self.center_z + half).min(BORDER_MAX_CENTER) - radius;
        if min_x <= max_x
            && min_z <= max_z
            && (min_x..=max_x).contains(&from[0])
            && (min_z..=max_z).contains(&from[2])
        {
            to[0] = to[0].clamp(min_x, max_x);
            to[2] = to[2].clamp(min_z, max_z);
        }
        to
    }

    /// `CollisionGetter.clipIncludingBorder`: для луча снаряда учитывается
    /// точка, а не ширина сущности. Верхнюю кромку `clampVec3ToBound` сдвигает
    /// внутрь на float `1e-5`.
    pub fn clip_projectile(&self, now: i64, from: [f64; 3], mut to: [f64; 3]) -> [f64; 3] {
        if self.is_within(now, from[0], from[2], 0.0) && !self.is_within(now, to[0], to[2], 0.0) {
            let half = self.size_at(now) / 2.0;
            let epsilon = 1e-5_f32 as f64;
            to[0] = to[0].clamp(
                (self.center_x - half).max(-BORDER_MAX_CENTER),
                (self.center_x + half).min(BORDER_MAX_CENTER) - epsilon,
            );
            to[2] = to[2].clamp(
                (self.center_z - half).max(-BORDER_MAX_CENTER),
                (self.center_z + half).min(BORDER_MAX_CENTER) - epsilon,
            );
        }
        to
    }

    /// Снимок для `initialize_border`: старый и новый диаметр и остаток анимации.
    pub fn login(&self, now: i64) -> chunkwake_protocol::play::BorderState {
        let left = if self.lerp_ticks <= 0 {
            0
        } else {
            (self.lerp_ticks - (now - self.lerp_start)).clamp(0, self.lerp_ticks)
        };
        let settled = left == 0;
        chunkwake_protocol::play::BorderState {
            center_x: self.center_x,
            center_z: self.center_z,
            old_size: if settled { self.to } else { self.size_at(now) },
            new_size: self.to,
            lerp_ticks: left,
            warning_blocks: self.warning_blocks,
            warning_time: self.warning_time,
        }
    }
}
