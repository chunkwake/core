//! Раздатчики и выбрасыватели: `DispenserBlock.dispenseFrom` и действия
//! реестра `dispense_behavior` (26.4) над блоками. Действия над сущностями —
//! в [`mobs`], таблица действий — в [`crate::dispense`].

use super::*;
use crate::dispense::{Behavior, Shoot, Transformer};
use crate::hoppers as hp;

/// `LevelEvent.PARTICLES_DESTROY_BLOCK`.
const EVENT_DESTROY: i32 = 2001;
/// `LevelEvent.PARTICLES_AND_SOUND_PLANT_GROWTH`.
const EVENT_GROWTH: i32 = 1505;

/// `DispenseBehavior.DispenseResult`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Outcome {
    /// Сделано; что осталось в слоте.
    Success(Slot),
    /// Не вышло: ход следующему действию списка.
    Failure,
    /// Не вышло, и список на этом кончается.
    Stop,
}

/// `BlockSource`: откуда и куда выбрасывают.
#[derive(Clone, Copy)]
pub(super) struct Source {
    pub(super) pos: [i32; 3],
    /// Клетка перед раздатчиком.
    pub(super) front: [i32; 3],
    /// Номер `Direction`.
    pub(super) facing: usize,
    pub(super) dir: [i32; 3],
    /// Скорость, которую задал плагин в `BlockDispenseEvent`.
    vel: Option<[f64; 3]>,
}

impl Source {
    fn center(&self) -> [f64; 3] {
        self.pos.map(|v| f64::from(v) + 0.5)
    }

    /// Середина грани, где звучат выстрел и наполнение бутылки.
    fn muzzle(&self) -> [f64; 3] {
        crate::dispense::position(self.pos, self.dir, 0.5, [0.0; 3])
    }
}

/// Один предмет ушёл из стопки.
pub(super) fn spent(st: Stack) -> Slot {
    (st.count > 1).then(|| Stack {
        count: st.count - 1,
        ..st
    })
}

/// `Direction.toYRot`.
pub(super) fn facing_yaw(facing: usize) -> f32 {
    [0.0, 0.0, 180.0, 0.0, 90.0, 270.0][facing.min(5)]
}

/// Ответ плагина на `BlockDispenseEvent`.
struct Edited {
    vel: [f64; 3],
    item: Stack,
}

#[own_unit]
impl PlayPlan {
    fn dispenser_event(&self, event: i32, src: &Source, data: i32) {
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, event, src.pos, data, false),
        );
    }

    /// Выбрасыватель и раздатчик (`DispenserBlock.dispenseFrom`): случайный
    /// непустой слот и действия его предмета по порядку.
    pub(super) fn dispense(&self, pos: [i32; 3]) {
        let Some(s) = self.block(pos) else { return };
        let Some(mut me) = self.cont_get(pos) else {
            return;
        };
        let facing = self
            .survival
            .placement
            .prop(s, "facing")
            .and_then(|v| crate::redstone::DIRS.iter().position(|d| *d == v))
            .unwrap_or(2);
        let mut src = Source {
            pos,
            front: crate::redstone::step(pos, facing),
            facing,
            dir: crate::placement::step(facing),
            vel: None,
        };
        let full: Vec<usize> = (0..me.slots.len())
            .filter(|&i| me.slots[i].is_some())
            .collect();
        if full.is_empty() {
            if self.wants(Event::FailedDispense)
                && self.world_cancelled(Event::FailedDispense, || world_events::xyz(pos))
            {
                return;
            }
            self.dispenser_event(hp::EVENT_FAIL, &src, 0);
            self.emit_vibration(src.center(), "minecraft:block_activate");
            return;
        }
        let i = full[rand::Rng::gen_range(&mut rand::thread_rng(), 0..full.len())];
        let Some(st) = me.slots[i] else { return };
        let one = Stack { count: 1, ..st };
        // `BlockPreDispenseEvent`: раньше любого действия выбрасывателя и раздатчика.
        if self.wants(Event::PreDispense)
            && self.world_cancelled(Event::PreDispense, || {
                format!(
                    "{} {i}\n{}",
                    world_events::xyz(pos),
                    self.slot_line(Some(one))
                )
            })
        {
            return;
        }
        let table = &self.survival.dispense;
        let dropper = me.name == "minecraft:dropper";
        let mut list = if dropper {
            table.set(crate::dispense::DROPPER)
        } else {
            table.for_stack(self.item_name(st.item), st.extra)
        };
        // Выбрасыватель сначала пробует контейнер — у этого шага своё событие
        // (`InventoryMoveItemEvent`), `BlockDispenseEvent` спрашивают после.
        let head = list
            .iter()
            .take_while(|b| **b == Behavior::InsertIntoContainer)
            .count();
        for _ in 0..head {
            match self.insert_into_container(&mut me, i, one, &src) {
                Outcome::Failure => {}
                _ => return,
            }
        }
        let mut held = st;
        let mut own = true;
        if self.wants(Event::Dispense) {
            let vel = match list.get(head) {
                Some(Behavior::ShootProjectile(_)) => src.dir.map(f64::from),
                _ => hp::dispense_motion(pos, src.dir, rand::random()).1,
            };
            let Some(edit) = self.dispense_event(&src, one, vel) else {
                return;
            };
            if edit.vel != vel {
                src.vel = Some(edit.vel);
            }
            if edit.item != one {
                held = Stack {
                    count: 1,
                    ..edit.item
                };
                if !dropper {
                    let next = table.for_stack(self.item_name(held.item), held.extra);
                    // Paper: у нового предмета своё действие — исходный остаётся.
                    own = next == list;
                    list = next;
                }
            }
        }
        for b in list.iter().skip(if dropper { head } else { 0 }) {
            let out = self.behave(b, &mut me, held, &src);
            if out == Outcome::Failure {
                continue;
            }
            // `playAnimation` идёт раньше звука.
            self.dispenser_event(hp::EVENT_SMOKE, &src, src.facing as i32);
            if let Outcome::Success(left) = out {
                self.dispense_sound(b, &src);
                if held == st {
                    me.slots[i] = left;
                    self.cont_put(&me);
                } else if own {
                    hp::take_one(&mut me.slots, i);
                    self.cont_put(&me);
                }
            } else {
                self.dispenser_event(hp::EVENT_FAIL, &src, 0);
            }
            return;
        }
        self.dispenser_event(hp::EVENT_SMOKE, &src, src.facing as i32);
        self.dispenser_event(hp::EVENT_FAIL, &src, 0);
    }

    /// `BlockDispenseEvent`; `None` — отменено.
    fn dispense_event(&self, src: &Source, one: Stack, vel: [f64; 3]) -> Option<Edited> {
        let same = Edited { vel, item: one };
        let reply = self.sync_event(Event::Dispense, || {
            format!(
                "{} {} {} {} {}",
                world_events::xyz(src.pos),
                vel[0],
                vel[1],
                vel[2],
                crate::stack_nbt::to_line(one, self.item_name(one.item))
            )
        });
        let Some(reply) = reply else {
            return Some(same);
        };
        if reply.trim() == "c" {
            return None;
        }
        Some(self.edited_dispense(&reply).unwrap_or(same))
    }

    /// `x y z` и строка предмета из ответа плагина.
    fn edited_dispense(&self, reply: &str) -> Option<Edited> {
        let (vel, line) = reply.split_once('\n')?;
        let v: Vec<f64> = vel.split(' ').filter_map(|v| v.parse().ok()).collect();
        Some(Edited {
            vel: v.try_into().ok()?,
            item: crate::stack_nbt::from_line(line, |n| self.item_id(n))?,
        })
    }

    /// `playSuccessSound`: у выстрела, бутылки и огнива свой звук.
    fn dispense_sound(&self, b: &Behavior, src: &Source) {
        let blocks = crate::sounds::BLOCKS;
        match b {
            Behavior::ShootProjectile(shot) => self.play_sound(
                None,
                &shot.sound,
                blocks,
                src.muzzle(),
                shot.volume.sample(rand::random()),
                shot.pitch.sample(rand::random()),
            ),
            Behavior::FillBottle => self.play_sound(
                None,
                "minecraft:item.bottle.fill",
                blocks,
                src.muzzle(),
                1.0,
                1.0,
            ),
            Behavior::Ignite => self.block_sound(
                None,
                "minecraft:item.flintandsteel.use",
                src.front,
                1.0,
                rand::random::<f32>() * 0.4 + 0.8,
            ),
            _ => self.dispenser_event(hp::EVENT_DISPENSE, src, 0),
        }
    }

    /// Одно действие списка (`DispenseBehavior.execute`).
    fn behave(&self, b: &Behavior, me: &mut Cont, st: Stack, src: &Source) -> Outcome {
        let done = |ok: bool| {
            if ok {
                Outcome::Success(spent(st))
            } else {
                Outcome::Failure
            }
        };
        // `None` — не вышло, `Some(false)` — плагин отменил, предмет на месте.
        let kept = |out: Option<bool>| match out {
            Some(true) => Outcome::Success(spent(st)),
            Some(false) => Outcome::Success(Some(st)),
            None => Outcome::Failure,
        };
        let worn = |ok: bool, amount: i32| {
            let mut s = st;
            match ok {
                true => Outcome::Success((!self.wear_many(&mut s, amount)).then_some(s)),
                false => Outcome::Failure,
            }
        };
        match b {
            // Стоит в начале списка выбрасывателя и уже отработало.
            Behavior::InsertIntoContainer => Outcome::Failure,
            Behavior::DropItem => {
                let (at, vel) = hp::dispense_motion(src.pos, src.dir, rand::random());
                self.drop_item(
                    at,
                    src.vel.unwrap_or(vel),
                    Stack { count: 1, ..st },
                    std::time::Duration::ZERO,
                );
                done(true)
            }
            Behavior::ShootProjectile(shot) => done(self.dispense_shot(shot, st, src)),
            Behavior::EmptyBucket => self.dispense_full_bucket(me, st, src),
            Behavior::FillBucket => self.dispense_empty_bucket(me, st, src),
            Behavior::FillBottle => self.dispense_bottle(me, st, src),
            Behavior::ConvertToMud => {
                if !self.is_water_bottle(st) || !self.soak_to_mud(src.front, src.pos, false) {
                    return Outcome::Failure;
                }
                self.dispense_remainder(me, st, self.plain_stack("minecraft:glass_bottle"), src)
            }
            Behavior::GrowPlant => {
                let grown = world_events::bonemealing(Uuid::nil(), || {
                    self.bonemeal_at(src.front) || self.bonemeal_water(src.front, None)
                });
                if grown {
                    self.hub.send(
                        None,
                        play::level_event(self.ids.level_event, EVENT_GROWTH, src.front, 15, false),
                    );
                }
                done(grown)
            }
            Behavior::ChargeRespawnAnchor => match self.anchor_charge(src.front) {
                None => Outcome::Failure,
                Some(_) if self.charge_anchor(src.front) => done(true),
                Some(_) => Outcome::Stop,
            },
            Behavior::TransformBlock(t) => self.dispense_transform(t, st, src),
            Behavior::Ignite => worn(self.dispense_ignite(src), 1),
            Behavior::Shear => {
                let at = src.front.map(|v| f64::from(v) + 0.5);
                worn(
                    self.shear_hive(src.front, at, None)
                        || self.dispense_shear(src.pos, src.front, st),
                    1,
                )
            }
            Behavior::BrushArmadillo => worn(self.dispense_brush(src.front), 16),
            Behavior::Equip => kept(self.dispense_equip(src.pos, src.front, st)),
            Behavior::EquipChest => done(self.dispense_chest(src.front)),
            Behavior::EquipSulfurCube => done(self.dispense_swallow(src.front, st)),
            Behavior::PlaceArmorStand => {
                self.dispense_armor_stand(src.front, facing_yaw(src.facing), st);
                done(true)
            }
            Behavior::PlaceBlock => done(self.dispense_block(st, src)),
            Behavior::PlaceBoat => kept(self.dispense_boat(st, src.pos, src.facing)),
            Behavior::PlaceMinecart => kept(self.dispense_minecart(st, src.pos, src.facing)),
            Behavior::SpawnMob => {
                // Вверх — вплотную к раздатчику, иначе на опору в клетке.
                let settle = src.facing != 1;
                if !self.spawn_from_egg(st, src.front, settle, false, "DISPENSE_EGG") {
                    return Outcome::Failure;
                }
                self.emit_vibration(src.center(), "minecraft:entity_place");
                done(true)
            }
            Behavior::SpawnTnt => {
                if !self.vars.flag("tnt_explodes") {
                    return Outcome::Failure;
                }
                let [x, y, z] = src.front.map(f64::from);
                self.spawn_primed_tnt([x + 0.5, y, z + 0.5], crate::tnt::FUSE, None);
                self.emit_vibration(
                    src.front.map(|v| f64::from(v) + 0.5),
                    "minecraft:entity_place",
                );
                done(true)
            }
            Behavior::SpawnGolem => {
                if !self.empty_cell(src.front) || !self.can_spawn_golem(src.front) {
                    return Outcome::Failure;
                }
                // `set_block` → `after_block_change` сам зовёт `try_spawn_golem`.
                done(self.put_ritual(src.front, "minecraft:carved_pumpkin", None))
            }
            Behavior::SpawnWither => {
                if !self.empty_cell(src.front) || !self.can_spawn_wither(src.front) {
                    return Outcome::Failure;
                }
                let rotation = skull_rotation(src.facing);
                let put =
                    self.put_ritual(src.front, "minecraft:wither_skeleton_skull", Some(rotation));
                if put {
                    self.try_spawn_wither(src.front);
                }
                done(put)
            }
        }
    }

    /// `Level.isEmptyBlock`.
    fn empty_cell(&self, pos: [i32; 3]) -> bool {
        self.block(pos)
            .is_some_and(|s| self.state_name(s).ends_with("air"))
    }

    fn plain_stack(&self, name: &str) -> Slot {
        self.item_id(name).map(|id| Stack::new(id, 1))
    }

    /// Блок, завершающий ритуал голема или визера.
    fn put_ritual(&self, pos: [i32; 3], name: &str, rotation: Option<i32>) -> bool {
        let Some(&base) = self.survival.block_defaults.get(name) else {
            return false;
        };
        let state = rotation
            .and_then(|r| {
                self.survival
                    .placement
                    .with_prop(base, "rotation", &r.to_string())
            })
            .unwrap_or(base);
        self.set_block(pos, state);
        self.emit_vibration(pos.map(|v| f64::from(v) + 0.5), "minecraft:block_place");
        true
    }

    /// `InsertIntoContainerDispenseBehavior`: без звука и дыма при любом исходе.
    fn insert_into_container(&self, me: &mut Cont, i: usize, one: Stack, src: &Source) -> Outcome {
        let Some(mut t) = self.cont_get(src.front) else {
            return Outcome::Failure;
        };
        let (allowed, cap) = self.insert_target(&t, one, src.facing ^ 1);
        let mut trial = t.slots.clone();
        if !hp::insert_one(&mut trial, &allowed, one, |_| cap)
            || self.move_event(me, &t, true, one).is_none()
        {
            return Outcome::Stop;
        }
        // `tryMoveInItem`: пустая воронка после подачи ждёт 8 тиков.
        let rest = t.name == "minecraft:hopper" && t.slots.iter().all(Option::is_none);
        t.slots = trial;
        hp::take_one(&mut me.slots, i);
        self.cont_put(&t);
        if rest {
            let now = self.server_ticks.load(Ordering::Relaxed);
            let due = now + u64::from(hp::COOLDOWN) - 1;
            let mut queue = self.sim().hopper_ticks.lock().unwrap();
            queue.schedule(src.front, due, true);
            drop(queue);
            self.mark_work();
        }
        self.cont_put(me);
        Outcome::Success(me.slots[i])
    }

    /// `DispenseBehavior.consumeWithRemainder`: последний предмет стопки
    /// сменяется остатком, иначе остаток кладётся в раздатчик, а не влезший
    /// вылетает со своим щелчком и дымом.
    fn dispense_remainder(&self, me: &mut Cont, st: Stack, rest: Slot, src: &Source) -> Outcome {
        let left = spent(st);
        let (Some(_), Some(rest)) = (left, rest) else {
            return Outcome::Success(left.or(rest));
        };
        let max = self.max_stack(rest.item);
        if hp::insert_all(&mut me.slots, rest, |_| max) > 0 {
            let (at, vel) = hp::dispense_motion(src.pos, src.dir, rand::random());
            self.drop_item(at, vel, rest, std::time::Duration::ZERO);
            self.dispenser_event(hp::EVENT_DISPENSE, src, 0);
            self.dispenser_event(hp::EVENT_SMOKE, src, src.facing as i32);
        }
        Outcome::Success(left)
    }

    /// `ShootProjectileDispenseBehavior.execute`: летит только `ProjectileItem`.
    fn dispense_shot(&self, shoot: &Shoot, st: Stack, src: &Source) -> bool {
        let at = crate::dispense::position(src.pos, src.dir, shoot.scale, shoot.offset);
        let aim = src.vel.unwrap_or(src.dir.map(f64::from));
        let vel = crate::arrows::shoot(aim, shoot.power, shoot.uncertainty, rand::random());
        let Some(shot) = self.item_shot(st, at, vel) else {
            return false;
        };
        self.launch(self.shot_type(shot.entity_name()), shot);
        true
    }

    /// `DispensibleContainerItem`: ведро с жидкостью, снегом или мобом.
    fn dispense_full_bucket(&self, me: &mut Cont, st: Stack, src: &Source) -> Outcome {
        use crate::fluids as fl;
        let front = src.front;
        let Some(here) = self.block(front) else {
            return Outcome::Failure;
        };
        let name = self.item_name(st.item);
        let mob = block_items::mob_bucket(name);
        let (kind, sound) = match name {
            "minecraft:water_bucket" => (Some(fl::Kind::Water), "minecraft:item.bucket.empty"),
            "minecraft:lava_bucket" => (Some(fl::Kind::Lava), "minecraft:item.bucket.empty_lava"),
            // `SolidBucketItem.emptyContents`: только в пустоту.
            "minecraft:powder_snow_bucket" => {
                let snow = self.survival.block_defaults.get("minecraft:powder_snow");
                let Some(&snow) = snow.filter(|_| self.empty_cell(front)) else {
                    return Outcome::Failure;
                };
                self.set_block(front, snow);
                (None, "minecraft:item.bucket.empty_powder_snow")
            }
            _ => match mob {
                Some((_, sound, water)) => (water.then_some(fl::Kind::Water), sound),
                None => return Outcome::Failure,
            },
        };
        let center = front.map(|v| f64::from(v) + 0.5);
        if let Some(kind) = kind {
            // `BucketItem.emptyContents`: воздух, жидкость, заменяемый или
            // заводняемый блок. Свой же источник ведро тоже принимает.
            let open = self.empty_cell(front)
                || fl::fluid_of(self.state_name(here), None).is_some()
                || self.fluid_replaceable_of(here)
                || kind == fl::Kind::Water && self.waterloggable(front);
            if !open {
                return Outcome::Failure;
            }
            self.pour(front, kind);
        }
        let source = if mob.is_some() {
            crate::sounds::NEUTRAL
        } else {
            crate::sounds::BLOCKS
        };
        self.play_sound(None, sound, source, center, 1.0, 1.0);
        self.emit_vibration(center, "minecraft:fluid_place");
        if let Some((mob, ..)) = mob
            && let Some(species) = crate::mobs::Species::from_name(mob)
        {
            let at = [center[0], f64::from(front[1]), center[2]];
            if species == crate::mobs::Species::SulfurCube {
                self.spawn_sulfur_from_bucket(at, st.extra);
            } else {
                self.spawn_mob(species, at, 0.0, false, Some("BUCKET"));
            }
            self.emit_vibration(center, "minecraft:entity_place");
        }
        self.dispense_remainder(me, st, self.plain_stack("minecraft:bucket"), src)
    }

    /// `BucketPickup.pickupBlock`: источник, вода из заводнённого блока,
    /// рыхлый снег. Звук наполнения раздатчик играет сам.
    fn dispense_empty_bucket(&self, me: &mut Cont, st: Stack, src: &Source) -> Outcome {
        use crate::fluids as fl;
        let front = src.front;
        let Some(here) = self.block(front) else {
            return Outcome::Failure;
        };
        let (filled, sound) = if self.state_name(here) == "minecraft:powder_snow" {
            self.set_block(front, AIR);
            self.hub.send(
                None,
                play::level_event(
                    self.ids.level_event,
                    EVENT_DESTROY,
                    front,
                    here as i32,
                    false,
                ),
            );
            (
                "minecraft:powder_snow_bucket",
                "minecraft:item.bucket.fill_powder_snow",
            )
        } else {
            let fluid = fl::state_fluid(&self.survival.placement, here);
            let Some(f) = fluid.filter(|f| f.source) else {
                return Outcome::Failure;
            };
            self.drain(front);
            match f.kind {
                fl::Kind::Water => ("minecraft:water_bucket", "minecraft:item.bucket.fill"),
                fl::Kind::Lava => ("minecraft:lava_bucket", "minecraft:item.bucket.fill_lava"),
            }
        };
        self.block_sound(None, sound, front, 1.0, 1.0);
        self.emit_vibration(front.map(|v| f64::from(v) + 0.5), "minecraft:fluid_pickup");
        self.dispense_remainder(me, st, self.plain_stack(filled), src)
    }

    /// `FillBottleDispenseBehavior`: мёд из полного улья, иначе любая вода.
    fn dispense_bottle(&self, me: &mut Cont, st: Stack, src: &Source) -> Outcome {
        let rest = if self.bottle_hive(src.front, None) {
            self.plain_stack("minecraft:honey_bottle")
        } else if self
            .block(src.front)
            .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
            .is_some_and(|f| f.kind == crate::fluids::Kind::Water)
        {
            self.water_bottle()
        } else {
            return Outcome::Failure;
        };
        self.emit_vibration(src.center(), "minecraft:fluid_pickup");
        self.dispense_remainder(me, st, rest, src)
    }

    /// `TransformBlockDispenseBehavior`: грань — та, что смотрит на раздатчик.
    fn dispense_transform(&self, t: &Transformer, st: Stack, src: &Source) -> Outcome {
        let inline;
        let list = match t {
            Transformer::Key(key) => self.survival.transforms.set(key),
            Transformer::Inline(v) => {
                inline = crate::transform::parse_list(v, &self.survival.block_tags);
                inline.as_deref().ok()
            }
        };
        let name = self.item_name(st.item);
        let face = (src.facing ^ 1) as u8;
        let hit = list.and_then(|l| self.apply_transforms(None, name, l, src.front, face));
        let Some((consume, damage)) = hit else {
            return Outcome::Failure;
        };
        if self.max_stack(st.item) > 1 {
            return Outcome::Success(if consume { spent(st) } else { Some(st) });
        }
        let mut s = st;
        Outcome::Success((!self.wear_many(&mut s, damage)).then_some(s))
    }

    /// `IgniteDispenseBehavior.tryIgnite`: серный куб, огонь, костёр со
    /// свечой, динамит.
    fn dispense_ignite(&self, src: &Source) -> bool {
        let front = src.front;
        if self.dispense_prime_cube(front) {
            return true;
        }
        let Some(here) = self.block(front) else {
            return false;
        };
        let center = front.map(|v| f64::from(v) + 0.5);
        if self.state_name(here) == "minecraft:tnt" {
            let from = Some(src.pos);
            if !self.prime_tnt(front, crate::tnt::FUSE, "DISPENSER", None, from) {
                return false;
            }
            self.wake_near(front);
            return true;
        }
        if !self.ignite_at(front, 0) {
            return false;
        }
        let event = if self.state_name(here).ends_with("air") {
            "minecraft:block_place"
        } else {
            "minecraft:block_change"
        };
        self.emit_vibration(center, event);
        true
    }

    /// `PlaceBlockDispenseBehavior`: `BlockItem.place` с `DirectionalPlaceContext`.
    /// Под клеткой пусто — блок «кликнут» со стороны раздатчика, иначе сверху.
    fn dispense_block(&self, st: Stack, src: &Source) -> bool {
        let item = self.item_name(st.item).to_owned();
        let pl = &self.survival.placement;
        let target = src.front;
        let (Some(&base), Some(here)) =
            (self.survival.block_defaults.get(&item), self.block(target))
        else {
            return false;
        };
        let at = |p: [i32; 3]| self.block(p).unwrap_or(AIR);
        let wall = self.empty_cell([target[0], target[1] - 1, target[2]]);
        let ctx = crate::placement::Ctx {
            face: if wall { src.facing } else { 1 },
            // `getHorizontalDirection`: у раздатчика вверх и вниз — север.
            yaw: if src.facing < 2 {
                180.0
            } else {
                facing_yaw(src.facing)
            },
            pitch: [90.0, -90.0][..].get(src.facing).copied().unwrap_or(0.0),
            cursor_x: 0.5,
            cursor_y: 0.0,
            cursor_z: 0.5,
            near: [[0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]].map(|d| {
                let p = [target[0] + d[0], target[1], target[2] + d[2]];
                [at(p), at([p[0], p[1] + 1, p[2]])]
            }),
        };
        if here != AIR && !pl.support.replaceable(pl, here) && !self.fluid_replaceable_of(here) {
            return false;
        }
        let parts = if pl.support.is_empty() {
            pl.place(base, &ctx)
        } else {
            match pl.support.place(pl, base, &ctx, false, false, target, &at) {
                Some(parts) => parts,
                None => return false,
            }
        };
        let cells: Vec<([i32; 3], u32)> = parts
            .iter()
            .map(|(o, s)| (std::array::from_fn(|i| target[i] + o[i]), *s))
            .collect();
        if cells[1..]
            .iter()
            .any(|(p, _)| at(*p) != AIR && !pl.support.replaceable(pl, at(*p)))
        {
            return false;
        }
        for (p, state) in &cells {
            let wet = crate::fluids::state_fluid(pl, at(*p))
                .is_some_and(|f| f.source && f.kind == crate::fluids::Kind::Water);
            let state = pl
                .with_prop(*state, "waterlogged", if wet { "true" } else { "false" })
                .unwrap_or(*state);
            self.set_block(*p, state);
        }
        self.wake_near(target);
        self.redstone_update(&[target]);
        self.update_connections(target);
        if let Some(id) = container_entity(&item) {
            let e = chunkwake_protocol::components::get(st.extra);
            let mut nbt = Compound::new();
            if let Some((kind, data)) = e.block_entity_data.as_ref().and_then(block_entity_data_nbt)
                && kind == id
            {
                nbt.extend(data);
            }
            let contents = apply_container_components(&e, &item, &mut nbt);
            self.set_block_entity(target, Some(BlockEntity { id: id.into(), nbt }));
            if let Some(contents) = contents {
                self.set_container_slots(target, &contents);
            }
        }
        let sound = crate::sounds::place_sound(&item, |s| self.survival.sounds.contains_key(s));
        self.block_sound(None, &sound, target, 1.0, 0.8);
        self.emit_vibration(target.map(|v| f64::from(v) + 0.5), "minecraft:block_place");
        true
    }
}
