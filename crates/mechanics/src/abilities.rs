//! Способности игрока (`Abilities`): скорости и полёт.

/// `Abilities.walkingSpeed` и `flyingSpeed` ванилы.
pub const WALK_SPEED: f32 = 0.1;

pub const FLY_SPEED: f32 = 0.05;

/// `Abilities`: то, что переживает выход (`abilities` в файле игрока).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Abilities {
    pub walk: f32,
    pub fly: f32,
    pub may_fly: bool,
    pub flying: bool,
}

impl Default for Abilities {
    fn default() -> Self {
        Self {
            walk: WALK_SPEED,
            fly: FLY_SPEED,
            may_fly: false,
            flying: false,
        }
    }
}

#[chunkwake_units::own_unit]
impl Abilities {
    /// `GameType.updatePlayerAbilities`: креатив разрешает полёт и не
    /// прерывает его, наблюдатель летает всегда, остальные — нет.
    pub fn set_mode(&mut self, mode: u8) {
        self.may_fly = matches!(mode, 1 | 3);
        self.flying = match mode {
            1 => self.flying,
            3 => true,
            _ => false,
        };
    }
}

#[chunkwake_units::own_unit]
impl Abilities {
    pub fn flight_bits(&self) -> u8 {
        (u8::from(self.may_fly) * crate::live::MAY_FLY_FLAG)
            | (u8::from(self.flying) * crate::live::FLYING_FLAG)
    }
}
