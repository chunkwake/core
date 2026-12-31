//! Точки посадки (`EntityAttachments`): куда садится наездник и насколько он
//! сам опущен относительно этой точки.

use super::*;

/// `EntityAttachment.PASSENGER` первого места: высота и сдвиг вперёд по
/// взгляду скакуна. Без своей точки наездник сидит на макушке.
pub fn seat(m: &Mob) -> (f64, f64) {
    use Species::*;
    // `Camel.getPassengerAttachmentPoint`: седло ниже макушки, у лежачего
    // верблюда — над самой землёй.
    if m.species.is_camel() {
        let low = if m.is_baby() { 0.09375 } else { 0.375 };
        let lying = if m.camel_last_pose_tick < 0 { 0.2 } else { 0.0 };
        return (m.size().1 - low + lying, 0.5);
    }
    let (y, z): (f32, f32) = if m.is_baby() {
        match m.species {
            Hoglin | Zoglin => (0.875, 0.0),
            Pig => (0.5, 0.0),
            Cow => (0.75, 0.0),
            Sheep => (0.5625, 0.0),
            Chicken => (0.375, 0.0),
            Wolf => (0.4375, 0.0),
            Cat => (0.3125, 0.0),
            Goat => (0.53125, 0.0),
            Fox => (0.375, 0.0),
            Panda => (0.5625, 0.0),
            PolarBear => (0.625, 0.0),
            Strider => (0.65625, 0.0),
            _ => return (m.size().1, 0.0),
        }
    } else {
        match m.species {
            Cat => (0.5125, 0.0),
            Chicken => (0.7, -0.1),
            Cow | Mooshroom => (1.36875, 0.0),
            Donkey | Goat => (1.1125, 0.0),
            Drowned | Piglin | PiglinBrute | Zombie => (2.0125, 0.0),
            ElderGuardian => (2.350625, 0.0),
            EnderDragon => (3.0, 0.0),
            Enderman => (2.80625, 0.0),
            Endermite | Silverfish => (0.2375, 0.0),
            Evoker | Illusioner | Pillager | Vindicator | ZombifiedPiglin => (2.0, 0.0),
            Fox => (0.6375, -0.25),
            Frog => (0.375, -0.25),
            Ghast => (4.0625, 0.0),
            Guardian => (0.975, 0.0),
            HappyGhast => (4.0, 1.7),
            Hoglin | Zoglin => (1.49375, 0.0),
            Horse => (1.44375, 0.0),
            Husk => (2.075, 0.0),
            Frostbite => (2.0125, 0.0),
            Llama | TraderLlama => (1.37, -0.3),
            Mule => (1.2125, 0.0),
            Nautilus | ZombieNautilus => (1.1375, 0.0),
            Ocelot => (0.6375, 0.0),
            Parrot => (0.4625, 0.0),
            Pig => (0.86875, 0.0),
            Ravager => (2.2625, -0.0625),
            Sheep => (1.2375, 0.0),
            SkeletonHorse | ZombieHorse => (1.31875, 0.0),
            Sniffer => (2.09375, 0.0),
            Spider => (0.765, 0.0),
            Turtle => (0.55625, -0.25),
            Vex => (0.7375, 0.0),
            Warden => (3.15, 0.0),
            Witch => (2.2625, 0.0),
            Wolf => (0.81875, -0.0625),
            ZombieVillager => (2.125, 0.0),
            // Призрак растёт целиком, вместе с точкой посадки.
            Phantom => return (f64::from(0.3375f32) * m.size().1 / 0.5, 0.0),
            _ => return (m.size().1, 0.0),
        }
    };
    (f64::from(y), f64::from(z))
}

/// Заднее место верблюда: сдвиг вперёд по взгляду.
pub const CAMEL_REAR: f64 = -0.7;

/// Точка посадки `place` в мире: у счастливого гаста седоки сидят по кругу —
/// спереди, справа, сзади и слева.
pub fn seat_pos(m: &Mob, place: usize) -> [f64; 3] {
    let (up, ahead) = seat(m);
    let (x, z) = match (m.species, place) {
        (Species::HappyGhast, 1) => (-ahead, 0.0),
        (Species::HappyGhast, 2) => (0.0, -ahead),
        (Species::HappyGhast, 3) => (ahead, 0.0),
        (Species::Camel | Species::CamelHusk, 1) => (0.0, CAMEL_REAR),
        _ => (0.0, ahead),
    };
    let (sin, cos) = f64::from(m.yaw).to_radians().sin_cos();
    [
        m.pos[0] + x * cos - z * sin,
        m.pos[1] + up,
        m.pos[2] + x * sin + z * cos,
    ]
}

/// `Entity.getVehicleAttachmentPoint`: насколько наездник ниже точки
/// посадки. `mount` — ширина скакуна.
pub fn sink(m: &Mob, mount: Option<f64>) -> f64 {
    use Species::*;
    let y: f32 = if m.is_baby() {
        match m.species {
            Zombie | Husk | Frostbite | Drowned | Piglin | ZombifiedPiglin => 0.1875,
            ZombieVillager => 0.125,
            _ => 0.0,
        }
    } else {
        match m.species {
            Allay | Vex => -0.04,
            Bogged | Drowned | Frostbite | Husk | Parched | Piglin | PiglinBrute | Skeleton
            | Stray | Zombie | ZombieVillager | ZombifiedPiglin => 0.7,
            WitherSkeleton => 0.875,
            Evoker | Illusioner | Pillager | Vindicator => 0.6,
            Ghast | HappyGhast => -0.5,
            Phantom => return f64::from(0.125f32) * m.size().1 / 0.5,
            // `Spider`: на скакуне не шире себя.
            Spider | CaveSpider if mount.is_some_and(|w| w <= m.size().0) => 0.3125,
            _ => 0.0,
        }
    };
    f64::from(y)
}

/// Скакун глазами всадника-моба.
#[derive(Clone, Debug, PartialEq)]
pub struct Steed {
    pub walker: path::Walker,
    /// Куда всадник поворачивает скакуна (`vehicle.lookAt(target, 30, 30)`).
    pub look: Option<[f64; 3]>,
    pub species: Species,
}

/// Правит ли первый седок-моб скакуном (`Mob.getControllingPassenger`).
///
/// Рейдер на разорителе не мешает ему думать (`Ravager.updateControlFlags`),
/// а мозг наутилуса ходит сам.
pub fn holds_reins(rider: &Mob, mount: &Mob) -> bool {
    let raid = mount.species == Species::Ravager && rider.species.is_raider();
    rider.alive()
        && mount.alive()
        && !mount.no_ai
        && !raid
        && !mount.species.is_nautilus()
        && !matches!(
            mount.species,
            Species::Hoglin | Species::Zoglin | Species::Piglin
        )
        && !rider.species.is_cube()
}

/// Перед тиком: навигация скакуна переходит всаднику (`Mob.getNavigation`
/// и `getMoveControl` у всадника — скакуновы).
pub fn take_reins(rider: &mut Mob, mount: &mut Mob, min_y: i32, difficulty: u8) {
    let wet = mount.wet.map_or(mount.in_water, |(water, _)| water);
    let walker = own_walker(mount, min_y, difficulty, wet);
    std::mem::swap(&mut rider.nav, &mut mount.nav);
    rider.move_ctl = MoveControl::default();
    rider.steed = Some(Box::new(Steed {
        walker,
        look: None,
        species: mount.species,
    }));
    mount.led = true;
}

/// После тика: навигация возвращается, а приказ всадника скакун исполнит
/// своим следующим шагом.
pub fn drop_reins(rider: &mut Mob, mount: &mut Mob) {
    let Some(steed) = rider.steed.take() else {
        return;
    };
    std::mem::swap(&mut rider.nav, &mut mount.nav);
    if rider.move_ctl.op != path::MoveOp::Wait {
        mount.move_ctl = std::mem::take(&mut rider.move_ctl);
    }
    if let Some(at) = steed.look {
        let (dx, dz) = (at[0] - mount.pos[0], at[2] - mount.pos[2]);
        let yaw = (path::atan2(dz, dx) * 57.295_776) as f32 - 90.0;
        mount.yaw = path::rotlerp(mount.yaw, yaw, 30.0);
    }
}
