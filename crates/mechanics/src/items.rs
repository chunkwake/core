//! Предметы-сущности на земле: физика падения (как `ItemEntity.tick`) и
//! дальность подбора. Состояние мира и рассылка — в `play`.

use chunkwake_protocol::inventory::Stack;
use std::time::Duration;

/// Предмет-сущность. Физику ведёт сервер каждый тик (как ванила), клиенту
/// шлёт скорость и позицию при толчках и раз в секунду в полёте.
#[derive(Clone, Copy, Debug)]
pub struct Dropped {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub on_ground: bool,
    pub stack: Stack,
    /// `ItemEntity.pickupDelay`: тиков до подбора, убывает каждый тик.
    pub pickup_delay: u32,
    /// `ItemEntity.age`: тиков с появления; на 6000 предмет исчезает. Стоит
    /// вместе с чанком вне симуляции, как у ванили.
    pub age: u32,
    /// `ItemEntity.getOwner()`: игрок, выбросивший предмет (UUID как u128).
    pub owner: Option<u128>,
    /// `ItemEntity.target`: поднять может только этот игрок.
    pub target: Option<u128>,
    /// `Item.setCanMobPickup`.
    pub mob_pickup: bool,
    /// `Entity.isNoGravity`: висит, где оставили.
    pub no_gravity: bool,
    /// `ItemEntity.health`: на нуле предмет сгорает.
    pub health: i16,
    /// `Entity.remainingFireTicks`.
    pub fire: u32,
    /// Место, скорость и опора, которые клиенты уже знают (`ServerEntity`).
    sent: ([f64; 3], [f64; 3], bool),
}

#[chunkwake_units::own_unit]
impl Dropped {
    pub fn new(pos: [f64; 3], vel: [f64; 3], stack: Stack, delay: Duration) -> Self {
        Self {
            pos,
            vel,
            on_ground: false,
            stack,
            pickup_delay: delay.as_millis().div_ceil(50).min(u128::from(u32::MAX)) as u32,
            age: 0,
            owner: None,
            target: None,
            mob_pickup: true,
            no_gravity: false,
            health: HEALTH,
            fire: 0,
            sent: (pos, vel, false),
        }
    }

    /// `ServerEntity.sendChanges`: что изменилось для клиентов — место и
    /// скорость. Прижатый к стене предмет стоит, и слать о нём нечего.
    pub fn news(&mut self) -> (bool, bool) {
        let gap = |a: [f64; 3], b: [f64; 3]| -> f64 { (0..3).map(|i| (a[i] - b[i]).powi(2)).sum() };
        let (pos, vel, ground) = self.sent;
        let moved = gap(pos, self.pos) >= f64::from(7.6293945E-6f32) || ground != self.on_ground;
        let diff = gap(vel, self.vel);
        let sped = diff > 1.0e-7 || diff > 0.0 && self.vel == [0.0; 3];
        if moved {
            (self.sent.0, self.sent.2) = (self.pos, self.on_ground);
        }
        if sped {
            self.sent.1 = self.vel;
        }
        (moved, sped)
    }

    /// `ItemEntity.hurtServer`: здоровье целое, дробь урона теряется.
    /// `true` — предмет уничтожен.
    pub fn hurt(&mut self, amount: f32) -> bool {
        self.health = (f32::from(self.health) - amount) as i16;
        self.health <= 0
    }

    /// Поднимет ли сейчас моб.
    pub fn free_for_mobs(&self) -> bool {
        self.pickup_delay == 0 && self.mob_pickup
    }

    /// Поднимет ли сейчас этот игрок (`ItemEntity.playerTouch`).
    pub fn free_for(&self, player: u128) -> bool {
        self.pickup_delay == 0 && self.target.is_none_or(|t| t == player)
    }

    /// `age >= 6000`: пора исчезнуть.
    pub fn expired(&self) -> bool {
        self.age as i32 >= LIFETIME_TICKS as i32
    }

    /// Лежит неподвижно: тикать не нужно, пока под ним есть блок.
    pub fn resting(&self) -> bool {
        self.on_ground && self.vel[0].abs() < REST && self.vel[2].abs() < REST
    }
}

/// Задержка подбора: выброшенный игроком (40 тиков) и выпавший из блока (10).
pub const THROW_DELAY: Duration = Duration::from_millis(2000);
pub const BLOCK_DELAY: Duration = Duration::from_millis(500);
/// Предмет исчезает через 6000 тиков своего возраста (5 минут при 20 TPS).
pub const LIFETIME_TICKS: u32 = 6000;
/// Здоровье нового предмета.
pub const HEALTH: i16 = 5;
/// `INFINITE_LIFETIME`: возраст −32768 стоит, предмет не исчезает.
pub const NO_AGE: u32 = -32768i32 as u32;
/// `ItemEntity.INFINITE_PICKUP_DELAY`: поднять нельзя никогда.
pub const NEVER_PICK_UP: u32 = 32767;
/// Глаза игрока над ногами и высота выброса под ними.
pub const EYE_HEIGHT: f64 = 1.62;
const THROW_BELOW_EYES: f64 = 0.3;
/// Ниже `min_y` на столько — предмет исчезает (урон пустоты у ванилы).
pub const VOID_DEPTH: f64 = 64.0;
/// Синхронизация летящего предмета (`EntityType.ITEM.updateInterval` = 20).
pub const SYNC_TICKS: u32 = 20;

pub const GRAVITY: f64 = 0.04;
/// `getAirDrag`: число одинарной точности, как у ванили.
pub const DRAG: f64 = 0.98f32 as f64;
/// Трение о землю (`Block.friction` 0.6 у обычных блоков).
const GROUND_FRICTION: f64 = 0.6;
const REST: f64 = 1e-3;

/// Один тик физики (`ItemEntity.tick`): гравитация, движение со столкновениями,
/// трение. `true` — скорость сменилась скачком (упал, упёрся): клиенту нужна
/// синхронизация.
pub fn step(d: &mut Dropped, solid: impl Fn([i32; 3]) -> bool) -> bool {
    let block = |p: [f64; 3]| p.map(|c| c.floor() as i32);
    let was_on_ground = d.on_ground;
    let mut hit = false;
    if !d.no_gravity {
        d.vel[1] -= GRAVITY;
    }
    // Горизонталь: упёрся в блок — скорость по оси гасится.
    for axis in [0, 2] {
        let mut next = d.pos;
        next[axis] += d.vel[axis];
        if solid(block(next)) {
            hit |= d.vel[axis].abs() > REST;
            d.vel[axis] = 0.0;
        } else {
            d.pos = next;
        }
    }
    let mut next = d.pos;
    next[1] += d.vel[1];
    d.on_ground = false;
    if d.vel[1] < 0.0 && solid(block(next)) {
        d.pos[1] = next[1].floor() + 1.0;
        d.vel[1] = 0.0;
        d.on_ground = true;
    } else if d.vel[1] > 0.0 && solid(block(next)) {
        d.vel[1] = 0.0;
        hit = true;
    } else {
        d.pos = next;
    }
    let friction = if d.on_ground {
        GROUND_FRICTION * DRAG
    } else {
        DRAG
    };
    d.vel = [d.vel[0] * friction, d.vel[1] * DRAG, d.vel[2] * friction];
    if d.resting() {
        d.vel = [0.0; 3];
    }
    if d.age != NO_AGE {
        d.age = d.age.wrapping_add(1);
    }
    hit || d.on_ground != was_on_ground
}

/// Где остановится предмет (прогон `step` до покоя); `None` — упал в пустоту.
pub fn settle(
    pos: [f64; 3],
    vel: [f64; 3],
    min_y: f64,
    solid: impl Fn([i32; 3]) -> bool,
) -> Option<[f64; 3]> {
    let mut d = Dropped::new(
        pos,
        vel,
        Stack {
            item: 0,
            count: 1,
            damage: 0,
            extra: 0,
        },
        Duration::ZERO,
    );
    for _ in 0..600 {
        step(&mut d, &solid);
        if d.resting() {
            break;
        }
        if d.pos[1] < min_y - VOID_DEPTH {
            return None;
        }
    }
    Some(d.pos)
}

/// Сливаются ли два предмета на земле (`ItemEntity.mergeWithNeighbours`):
/// тот же предмет, влезает в одну стопку, хитбоксы 0.25 касаются с запасом
/// 0.5 по горизонтали.
pub fn can_merge(a: &Dropped, b: &Dropped, max_stack: i32) -> bool {
    // `ItemEntity.isMergable`: бесконечная задержка и возраст не сливаются.
    let free = |d: &Dropped| !d.expired() && d.age != NO_AGE && d.pickup_delay != NEVER_PICK_UP;
    free(a)
        && free(b)
        && a.stack.same_kind(&b.stack)
        && a.stack.count + b.stack.count <= max_stack
        && (a.pos[0] - b.pos[0]).abs() < 0.75
        && (a.pos[2] - b.pos[2]).abs() < 0.75
        && (a.pos[1] - b.pos[1]).abs() < 0.25
}

/// Скорость выброшенного игроком предмета (`Player.drop`). `r` — три
/// случайных числа из [0, 1) для разброса; нули — без разброса.
pub fn throw_velocity(yaw: f32, pitch: f32, r: [f64; 3]) -> [f64; 3] {
    let (yaw, pitch) = ((yaw as f64).to_radians(), (pitch as f64).to_radians());
    let (angle, power) = (r[0] * std::f64::consts::TAU, 0.02 * r[1]);
    [
        -yaw.sin() * pitch.cos() * 0.3 + angle.cos() * power,
        -pitch.sin() * 0.3 + 0.1 + (r[2] - r[1]) * 0.1,
        yaw.cos() * pitch.cos() * 0.3 + angle.sin() * power,
    ]
}

/// Откуда вылетает выброшенный предмет: чуть ниже глаз.
pub fn throw_origin(feet: [f64; 3]) -> [f64; 3] {
    [feet[0], feet[1] + EYE_HEIGHT - THROW_BELOW_EYES, feet[2]]
}

/// Скорость предмета при смерти (`Player.drop(stack, true)`): во все стороны.
/// `angle` и `power` — случайные числа из [0, 1).
pub fn scatter_velocity(angle: f64, power: f64) -> [f64; 3] {
    let (a, f) = (angle * std::f64::consts::TAU, power * 0.5);
    [-a.sin() * f, 0.2, a.cos() * f]
}

/// Где появляется предмет, выпавший из блока (`Block.popResource`): до 0.25
/// от центра по осям, ниже на половину своей высоты.
pub fn pop_point(block: [i32; 3], r: [f64; 3]) -> [f64; 3] {
    let at = |i: usize| f64::from(block[i]) + 0.25 + r[i] * 0.5;
    [at(0), at(1) - 0.125, at(2)]
}

/// Скорость предмета, выпавшего из блока (`Block.popResource`).
pub fn pop_velocity(rx: f64, rz: f64) -> [f64; 3] {
    [rx * 0.2 - 0.1, 0.2, rz * 0.2 - 0.1]
}

/// Дотянется ли сущность с ногами в `feet` (хитбокс `width`×`height`,
/// расширенный на `reach`) до предмета 0.25×0.25 (`Mob.aiStep`).
pub fn in_reach_with(
    feet: [f64; 3],
    width: f64,
    height: f64,
    reach: [f64; 3],
    item: [f64; 3],
) -> bool {
    let half = width / 2.0;
    (item[0] - feet[0]).abs() <= half + reach[0] + 0.125
        && (item[2] - feet[2]).abs() <= half + reach[2] + 0.125
        && item[1] + 0.25 >= feet[1] - reach[1]
        && item[1] <= feet[1] + height + reach[1]
}

/// Дотянется ли игрок с ногами в `feet`: его хитбокс 0.6×1.8, расширенный
/// на (1, 0.5, 1), против хитбокса предмета 0.25×0.25.
pub fn in_reach(feet: [f64; 3], item: [f64; 3]) -> bool {
    in_reach_with(feet, 0.6, 1.8, [1.0, 0.5, 1.0], item)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Плоский мир: всё ниже y = 0 твёрдое.
    fn floor(p: [i32; 3]) -> bool {
        p[1] < 0
    }

    #[test]
    fn falls_onto_floor() {
        let p = settle([0.5, 10.0, 0.5], [0.0; 3], -64.0, floor).unwrap();
        assert_eq!(p, [0.5, 0.0, 0.5]);
    }

    #[test]
    fn thrown_forward_lands_ahead() {
        // Взгляд на юг (+z), горизонтально.
        let v = throw_velocity(0.0, 0.0, [0.0; 3]);
        let p = settle(throw_origin([0.5, 0.0, 0.5]), v, -64.0, floor).unwrap();
        assert_eq!(p[1], 0.0);
        assert!(p[2] > 1.5 && p[2] < 4.0, "{p:?}");
        assert!((p[0] - 0.5).abs() < 1e-9);
    }

    #[test]
    fn stops_at_wall_and_void() {
        let wall = |p: [i32; 3]| p[1] < 0 || p[2] >= 2;
        let p = settle([0.5, 1.0, 0.5], [0.0, 0.0, 1.0], -64.0, wall).unwrap();
        assert!(p[2] < 2.0);
        assert_eq!(settle([0.5, 1.0, 0.5], [0.0; 3], 0.0, |_| false), None);
    }

    #[test]
    fn plugin_rules_decide_who_picks_up_and_when_it_expires() {
        let mut d = Dropped::new([0.5, 0.0, 0.5], [0.0; 3], Stack::new(1, 1), Duration::ZERO);
        assert!(d.free_for(1) && d.free_for_mobs());
        d.target = Some(2);
        d.mob_pickup = false;
        assert!(d.free_for(2) && !d.free_for(1) && !d.free_for_mobs());
        d.pickup_delay = 1;
        assert!(!d.free_for(2));
        // `INFINITE_LIFETIME`: возраст стоит и к сроку не приближается.
        d.age = NO_AGE;
        d.vel = [0.1, 0.0, 0.0];
        step(&mut d, floor);
        assert_eq!(d.age, NO_AGE);
        assert!(!d.expired());
        d.age = LIFETIME_TICKS;
        assert!(d.expired());
    }

    #[test]
    fn reach() {
        let feet = [0.0, 64.0, 0.0];
        assert!(in_reach(feet, [1.0, 64.0, -1.0]));
        assert!(in_reach(feet, [0.0, 63.3, 0.0]));
        assert!(!in_reach(feet, [2.0, 64.0, 0.0]));
        assert!(!in_reach(feet, [0.0, 67.0, 0.0]));
    }

    /// Прижатый к стене предмет не шлёт ничего, а сдвиг и скорость — порознь.
    #[test]
    fn only_changes_are_news() {
        let stack = Stack {
            item: 1,
            count: 1,
            damage: 0,
            extra: 0,
        };
        let mut d = Dropped::new([0.0; 3], [0.1, 0.0, 0.0], stack, BLOCK_DELAY);
        assert_eq!(d.news(), (false, false));
        d.pos[0] = 0.002;
        assert_eq!(d.news(), (false, false), "меньше порога");
        d.pos[0] = 0.003;
        assert_eq!(d.news(), (true, false));
        assert_eq!(d.news(), (false, false));
        d.vel = [0.0; 3];
        assert_eq!(d.news(), (false, true));
        d.on_ground = true;
        assert_eq!(d.news(), (true, false));
    }

    #[test]
    fn delays_are_ticks() {
        let stack = Stack {
            item: 1,
            count: 1,
            damage: 0,
            extra: 0,
        };
        let thrown = Dropped::new([0.0; 3], [0.0; 3], stack, THROW_DELAY);
        let mined = Dropped::new([0.0; 3], [0.0; 3], stack, BLOCK_DELAY);
        assert_eq!((thrown.pickup_delay, mined.pickup_delay), (40, 10));
        let mut old = thrown;
        old.age = LIFETIME_TICKS - 1;
        assert!(!old.expired());
        old.age += 1;
        assert!(old.expired());
    }

    #[test]
    fn merging() {
        let at = |x: f64, item, count| {
            Dropped::new(
                [x, 64.0, 0.0],
                [0.0; 3],
                Stack {
                    item,
                    count,
                    damage: 0,
                    extra: 0,
                },
                Duration::ZERO,
            )
        };
        assert!(can_merge(&at(0.0, 1, 10), &at(0.5, 1, 20), 64));
        assert!(!can_merge(&at(0.0, 1, 10), &at(1.0, 1, 20), 64));
        assert!(!can_merge(&at(0.0, 1, 10), &at(0.5, 2, 20), 64));
        assert!(!can_merge(&at(0.0, 1, 40), &at(0.5, 1, 30), 64));
    }

    #[test]
    fn step_lands_and_rests() {
        let mut d = Dropped::new(
            [0.5, 2.0, 0.5],
            [0.0; 3],
            Stack {
                item: 1,
                count: 1,
                damage: 0,
                extra: 0,
            },
            Duration::ZERO,
        );
        let mut synced = 0;
        for _ in 0..40 {
            synced += step(&mut d, floor) as u32;
        }
        assert!(d.resting());
        assert_eq!(d.pos[1], 0.0);
        // Одна синхронизация — при приземлении.
        assert_eq!(synced, 1);
    }

    #[test]
    fn popped_items_start_inside_the_block() {
        assert_eq!(pop_point([1, 2, 3], [0.0; 3]), [1.25, 2.125, 3.25]);
        assert_eq!(pop_point([1, 2, 3], [1.0; 3]), [1.75, 2.625, 3.75]);
    }
}
