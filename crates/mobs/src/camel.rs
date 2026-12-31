//! Поза верблюда (`Camel`): сидит, стоит или меняет позу.
//!
//! `LAST_POSE_CHANGE_TICK` — игровое время мира, а у сидящего оно со знаком
//! минус. По нему же клиент проигрывает движение, поэтому возраст моба сюда
//! не годится.

use super::*;

/// `Camel.STANDUP_DURATION_TICKS`.
const STAND_UP: i64 = 52;
/// `Camel.SITDOWN_DURATION_TICKS`.
const SIT_DOWN: i64 = 40;

#[chunkwake_units::own_unit]
impl Mob {
    /// `Camel.isCamelSitting`.
    pub fn camel_sits(&self) -> bool {
        self.camel_last_pose_tick < 0
    }

    /// `Camel.getPoseTime`.
    pub fn camel_pose_time(&self) -> i64 {
        self.level_now - self.camel_last_pose_tick.saturating_abs()
    }

    fn camel_shifts(&self) -> bool {
        self.camel_pose_time()
            < if self.camel_sits() {
                SIT_DOWN
            } else {
                STAND_UP
            }
    }

    /// `Camel.refuseToMove`: сидит или ещё не закончил вставать.
    pub fn camel_stays(&self) -> bool {
        self.species.is_camel() && (self.camel_sits() || self.camel_shifts())
    }

    /// `Camel.sitDown`/`standUp`.
    pub(crate) fn camel_flip(&mut self) {
        let (now, sound) = if self.camel_sits() {
            (self.level_now, "stand")
        } else {
            (-self.level_now, "sit")
        };
        self.camel_last_pose_tick = now;
        self.out.push(Out::CamelPose(sound));
    }

    /// `Camel.standUpInstantly`: сразу во весь рост, без движения.
    pub fn camel_stand_now(&mut self) {
        self.camel_last_pose_tick = (self.level_now - STAND_UP - 1).max(0);
    }
}

/// `Camel.canCamelChangePose`: в новой позе верблюд ни во что не упрётся.
fn can_change_pose(m: &mut Mob, w: &World) -> bool {
    let pose = m.camel_last_pose_tick;
    m.camel_last_pose_tick = if m.camel_sits() { 0 } else { -1 };
    let (width, height) = m.size();
    m.camel_last_pose_tick = pose;
    box_free(m.pos, width, height, w.shape)
}

/// `Camel.tick`: в воде не сидят; с седоком, который идёт вперёд, встаёт.
pub(crate) fn tick(m: &mut Mob, w: &World) {
    if !m.camel_sits() {
        return;
    }
    if in_water(m, w) {
        m.camel_stand_now();
    } else if m.ridden && m.rider_forward && !m.camel_shifts() {
        m.camel_flip();
    }
}

/// `CamelMoveControl.tick`: позвали — сначала встанет.
pub(crate) fn before_move(m: &mut Mob, w: &World) {
    if m.move_ctl.op == path::MoveOp::MoveTo
        && m.leash.is_none()
        && m.camel_sits()
        && !m.camel_shifts()
        && can_change_pose(m, w)
    {
        m.camel_flip();
    }
}

/// `CamelAi.RandomSitting`: раз в 20 секунд позы может сесть или встать.
pub(crate) fn may_shift(m: &mut Mob, w: &World) -> bool {
    m.species.is_camel()
        && !in_water(m, w)
        && m.camel_pose_time() >= 400
        && m.leash.is_none()
        && m.on_ground
        && !m.ridden
        && can_change_pose(m, w)
}
