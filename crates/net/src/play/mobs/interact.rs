//! Правый клик по мобу.

use super::*;

pub(in crate::play) const SHEEP_COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

/// `Sheep.getRandomSheepColor`: белая 81.836%, серые/чёрная по 5%, коричневая 3%, розовая 0.164%.
/// Текст из компонента `minecraft:custom_name` (строка или `{"text": …}`).
pub(super) fn tag_name(json: &str) -> Option<String> {
    match serde_json::from_str::<serde_json::Value>(json).ok()? {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Object(o) => o
            .get("text")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        _ => None,
    }
}

pub(super) fn sheep_color(r: f64) -> u8 {
    let r = r * 100.0;
    if r < 5.0 {
        15
    } else if r < 10.0 {
        7
    } else if r < 15.0 {
        8
    } else if r < 18.0 {
        12
    } else if r < 18.164 {
        6
    } else {
        0
    }
}

/// `Animal.getSpeedUpSecondsWhenFeeding`: еда ускоряет рост детёныша на 10 %.
pub(super) fn feed_baby(age: i32) -> i32 {
    let secs = (-age / 20) as f32 * 0.1;
    (age + secs as i32 * 20).min(0)
}

/// Чем закончилось взаимодействие с мобом.
pub(in crate::play) enum MobUse {
    /// Изменились слоты инвентаря игрока.
    Slots(Vec<usize>),
    /// То же с исходом `SUCCESS_SERVER`: клиент его не предсказал.
    Served(Vec<usize>),
    /// Открыть окно верхового животного (`openHorseInventory`).
    Mount,
    /// Сесть верхом (`startRiding`).
    Ride,
}

/// `openCustomInventoryScreen`: приручённый скакун (верблюд — всегда).
fn has_mount_screen(m: &crate::mobs::Mob) -> bool {
    m.alive()
        && matches!(
            m.species,
            Species::Horse
                | Species::SkeletonHorse
                | Species::ZombieHorse
                | Species::Donkey
                | Species::Mule
                | Species::Llama
                | Species::TraderLlama
                | Species::Camel
                | Species::CamelHusk
                | Species::Nautilus
                | Species::ZombieNautilus
        )
        && (m.tamed || m.species.is_camel())
}

#[own_unit]
impl PlayPlan {
    /// Откроет ли скакун окно своему седоку.
    pub(in crate::play) fn mount_opens(&self, id: i32) -> bool {
        let mobs = self.sim().mobs.lock().unwrap();
        mobs.get(&id).is_some_and(|e| has_mount_screen(&e.mob))
    }

    /// Правый клик по мобу (`Mob.interact` → `Animal.mobInteract`): еда, ножницы, ведро.
    /// Возвращает слоты, которые надо переслать; `None` — клик ни на что не повлиял.
    /// `Cat.isFood`: тег `minecraft:cat_food` (сырая/готовая рыба).
    pub(super) fn cat_food(&self, name: &str) -> bool {
        self.survival
            .item_tags
            .get("minecraft:cat_food")
            .is_some_and(|tag| tag.contains(name))
            || matches!(name, "minecraft:cod" | "minecraft:salmon")
    }

    /// `ItemTags.CAT_COLLAR_DYES`: краситель ошейника кошки.
    pub(super) fn cat_collar_dye(&self, name: &str) -> bool {
        self.survival
            .item_tags
            .get("minecraft:cat_collar_dyes")
            .is_some_and(|tag| tag.contains(name))
    }

    /// `ItemTags.WOLF_COLLAR_DYES`: краситель ошейника волка.
    pub(super) fn wolf_collar_dye(&self, name: &str) -> bool {
        self.survival
            .item_tags
            .get("minecraft:wolf_collar_dyes")
            .is_some_and(|tag| tag.contains(name))
    }

    /// `SuspiciousEffectHolder`: цветок → эффект подозрительного супа.
    pub(super) fn suspicious_stew_effect(&self, item: &str) -> Option<(i32, i32)> {
        let (effect, duration) = match item {
            "minecraft:poppy" | "minecraft:torchflower" => ("minecraft:night_vision", 100),
            "minecraft:dandelion" | "minecraft:blue_orchid" => ("minecraft:saturation", 7),
            "minecraft:allium" => ("minecraft:fire_resistance", 80),
            "minecraft:azure_bluet" | "minecraft:closed_eyeblossom" => ("minecraft:blindness", 160),
            "minecraft:red_tulip"
            | "minecraft:orange_tulip"
            | "minecraft:white_tulip"
            | "minecraft:pink_tulip" => ("minecraft:weakness", 140),
            "minecraft:oxeye_daisy" => ("minecraft:regeneration", 160),
            "minecraft:cornflower" => ("minecraft:jump_boost", 120),
            "minecraft:lily_of_the_valley" => ("minecraft:poison", 240),
            "minecraft:wither_rose" => ("minecraft:wither", 160),
            "minecraft:open_eyeblossom" => ("minecraft:night_vision", 100),
            _ => return None,
        };
        Some((*self.survival.effects.get(effect)?, duration))
    }

    /// Седок садится и с предметом в руке: `Pig`/`Strider.mobInteract` — с
    /// любым, кроме корма; приручённая лошадь и верблюд — когда предмет им не
    /// нужен.
    fn mounts_with_item(&self, target: i32, item: Option<&str>, sneaking: bool) -> bool {
        let mobs = self.sim().mobs.lock().unwrap();
        let Some(e) = mobs.get(&target) else {
            return false;
        };
        let m = &e.mob;
        let Some(item) = item.filter(|_| !sneaking && m.alive()) else {
            return false;
        };
        let steed = matches!(
            m.species,
            Species::Pig
                | Species::Strider
                | Species::Horse
                | Species::Donkey
                | Species::Mule
                | Species::SkeletonHorse
                | Species::Llama
                | Species::TraderLlama
                | Species::Camel
        ) || m.species == Species::ZombieHorse && m.tamed;
        // `SkeletonHorse` корма не знает: с ним в руке на неё садятся.
        let food = m.species != Species::SkeletonHorse
            && (m.species.is_food(item) || m.species.is_tempted(item));
        let steers = mb::food_on_a_stick(item).is_some();
        let wears = item == "minecraft:saddle" && !m.horse_saddle
            || m.body_armor.is_none() && mb::mount_armor_acceptable(m.species, item)
            || item == "minecraft:chest" && mb::accepts_donkey_chest(m);
        steed
            && (!food || steers)
            && !wears
            && !matches!(item, "minecraft:name_tag" | "minecraft:lead")
            && !item.ends_with("_spawn_egg")
            && mb::horse_can_be_ridden(m.species, m.tamed, m.horse_saddle, m.is_baby())
            && e.player_seat(&mobs, target).is_some()
    }

    pub(in crate::play) async fn interact_mob(
        &self,
        uuid: Uuid,
        target: i32,
        hand: i32,
        inv: &mut Inventory,
        creative: bool,
        sneaking: bool,
    ) -> Option<MobUse> {
        let slot = Self::hand_index(inv, hand)?;
        let species = self.sim().mobs.lock().unwrap().get(&target)?.mob.species;
        let hand_name = if hand == 1 { "OFF_HAND" } else { "HAND" };
        let Some(named) = self.name_event(uuid, target, inv.slots[slot]) else {
            return Some(MobUse::Slots(vec![slot]));
        };
        if self
            .cancelled(Event::InteractEntity, uuid, || {
                format!("{target} {} {hand_name}", species.short())
            })
            .await
        {
            return None;
        }
        // `mobs` не должен оставаться под замком на время рассылки вибрации:
        // `dispatch_vibration` сам берёт `mobs` (поиск слушателей-стражей).
        let target_pos = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let m = &mut mobs.get_mut(&target)?.mob;
            if m.species.is_nautilus() || m.species == Species::CamelHusk {
                m.persistent = true;
            }
            m.pos
        };
        self.emit_vibration_from(target_pos, "minecraft:entity_interact", uuid);
        let held = inv.slots[slot];
        // `checkAndHandleImportantInteractions`: яйцо призыва раньше всего прочего.
        if let Some(egg) = held
            && self.egg_offspring(target, egg, uuid)
        {
            if !creative {
                inv.consume_at(slot);
            }
            return Some(MobUse::Served(vec![slot]));
        }
        if let Some(mut tool) = held.filter(|s| self.item_name(s.item) == "minecraft:shears")
            && self.shear_gear(uuid, target, creative, sneaking)
        {
            if !creative {
                inv.slots[slot] = (!self.wear_player(uuid, &mut tool, 1)).then_some(tool);
            }
            return Some(MobUse::Slots(vec![slot]));
        }
        if self.mounts_with_item(target, held.map(|s| self.item_name(s.item)), sneaking) {
            return Some(MobUse::Ride);
        }
        if species == Species::HappyGhast {
            let item = held.map(|s| self.item_name(s.item));
            if let Some(answer) = self.use_happy_ghast(target, item, sneaking) {
                return answer;
            }
        }
        // `AbstractHorse.openCustomInventoryScreen`: инвентарь открывается
        // на Shift+ПКМ ещё до обработки предмета в руке.
        {
            let mobs = self.sim().mobs.lock().unwrap();
            let m = &mobs.get(&target)?.mob;
            if has_mount_screen(m) && !m.is_baby() && sneaking {
                return Some(MobUse::Mount);
            }
        }
        if inv.slots[slot].is_none() {
            // `CopperGolem.mobInteract`: пустая рука забирает предмет из
            // главной руки и бросает его в сторону игрока.
            if species == Species::CopperGolem {
                let thrown = {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let entry = mobs.get_mut(&target)?;
                    let m = &mut entry.mob;
                    if !m.alive() {
                        return None;
                    }
                    m.equipment[0].take().map(|held| {
                        let at = [m.pos[0], m.pos[1] + m.eye_height() - 0.3, m.pos[2]];
                        (held, at, m.pos)
                    })
                };
                let (held, at, from) = thrown?;
                let feet = self.player_at(uuid).map_or(from, |(feet, _, _)| feet);
                let d = [feet[0] - from[0], feet[1] - from[1], feet[2] - from[2]];
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                let vel = if len > 0.0 {
                    [d[0] / len * 0.3, d[1] / len * 0.3, d[2] / len * 0.3]
                } else {
                    [0.0; 3]
                };
                self.drop_item(at, vel, held, items::BLOCK_DELAY);
                self.refresh_mob(target);
                return Some(MobUse::Slots(Vec::new()));
            }
            let mut mobs = self.sim().mobs.lock().unwrap();
            let free = mobs.get(&target)?.player_seat(&mobs, target).is_some();
            let entry = mobs.get_mut(&target)?;
            let rider = entry.rider;
            let m = &mut entry.mob;
            // `AbstractHorse.mobInteract`: пустая рука на дикой взрослой
            // лошади сажает игрока для приручения (`RunAroundLikeCrazy`).
            if m.alive()
                && rider.is_none()
                && !sneaking
                && !m.tamed
                && !m.is_baby()
                && crate::mobs::horse_tameable(m.species)
            {
                return Some(MobUse::Ride);
            }
            // `AbstractHorse.mobInteract` → `doPlayerRide`: пустая рука на
            // приручённой лошади с седлом сажает игрока верхом. У верблюда
            // два места (`Camel.getMaxPassengers`), поэтому занятое переднее
            // не мешает второму игроку сесть назад.
            if m.alive()
                && crate::mobs::horse_can_be_ridden(m.species, m.tamed, m.horse_saddle, m.is_baby())
                && free
            {
                return Some(MobUse::Ride);
            }
            // `Allay.mobInteract`: пустая рука забирает предмет из рук.
            if m.alive() && m.species == Species::Allay {
                let at = m.pos;
                let held = m.equipment[0].take();
                if held.is_some() {
                    // `Allay.mobInteract`: забрали предмет — забываем
                    // `LIKED_PLAYER` и блок нот, аллей снова просто гуляет.
                    m.allay_liked = None;
                    m.allay_note_block = None;
                    m.allay_throw_cooldown = 0;
                }
                drop(mobs);
                if let Some(st) = held {
                    if let Some(left) = inv.add_stack(st, st.count)
                        && let Some((feet, yaw, pitch)) = self.player_at(uuid)
                    {
                        self.throw(uuid, feet, yaw, pitch, left);
                    }
                    self.hub.send_about(
                        target,
                        play::set_equipment(self.ids.set_equipment, target, &[(0, None)]),
                    );
                    self.hub.send_about(
                        target,
                        play::swing_animation(self.ids.swing_animation, target, 0, 1, 6),
                    );
                    self.refresh_mob(target);
                    self.play_sound(
                        Some(uuid),
                        "minecraft:entity.allay.item_taken",
                        crate::sounds::NEUTRAL,
                        at,
                        2.0,
                        1.0,
                    );
                    return Some(MobUse::Slots((0..inv.slots.len()).collect()));
                }
                return None;
            }
            // `Wolf`/`Cat`/`Parrot.mobInteract`: пустая рука у владельца
            // переключает «сидеть».
            if !m.alive()
                || !matches!(m.species, Species::Wolf | Species::Cat | Species::Parrot)
                || !m.tamed
                || m.owner != Some(uuid.as_u128())
                || m.species == Species::Parrot && !m.on_ground
            {
                return None;
            }
            let pet = mob_events::Pet::of(m);
            m.sitting = !m.sitting;
            drop(mobs);
            self.pet_events(uuid, target, hand_name, None, pet);
            self.refresh_mob_meta(target);
            return Some(MobUse::Slots(Vec::new()));
        }
        let stack = inv.slots[slot]?;
        if species.is_nautilus()
            && let Some(result) = self.feed_nautilus(uuid, target, inv, slot, creative)
        {
            return Some(result);
        }
        let name = self.item_name(stack.item).to_owned();
        if name == "minecraft:shears"
            && matches!(species, Species::Sheep | Species::Bogged)
            && self
                .cancelled(Event::Shear, uuid, || format!("{target} {hand_name}"))
                .await
        {
            return None;
        }
        enum Act {
            Love(Option<(String, [f64; 3], f32, f32)>),
            Grow(Option<(String, [f64; 3], f32, f32)>),
            Shear([f64; 3], u8),
            ShearBogged([f64; 3]),
            Milk([f64; 3], &'static str),
            Dye([f64; 3]),
            Name,
            Ignite([f64; 3], bool),
            Admire([f64; 3], bool),
            Tame(bool, Species),
            Sit,
            FeedCat(String, [f64; 3]),
            FeedWolf,
            /// `AbstractHorse.fedFood`: съела, голос и полюбила ли.
            HorseFed([f64; 3], String, bool),
            /// `makeMad`: дикая лошадь на дыбах.
            HorseMad([f64; 3], String),
            FishBucket(&'static str, &'static str, [f64; 3], Stack),
            EquipBody([f64; 3]),
            RepairBody([f64; 3]),
            Wax([f64; 3]),
            Scrape([f64; 3]),
            Chest([f64; 3], &'static str),
            Cure,
            /// `MushroomCow`: миска супа (корова остаётся).
            MooshroomStew([f64; 3], Option<(i32, i32)>),
            /// `MushroomCow`: бурая корова съела цветок.
            MooshroomEat([f64; 3], bool),
            /// `MushroomCow.shear`: снять грибы и превратить в корову.
            MooshroomShear,
            /// `Armadillo.brushOffScute`: щётка снимает scute.
            Brush([f64; 3]),
            /// `Ocelot.mobInteract`: рыба до доверия (1/3) и частицы.
            OcelotTame(bool, [f64; 3]),
            /// `Panda.mobInteract`: бамбук усаживает и запускает еду.
            PandaEat([f64; 3]),
            /// `Panda.mobInteract`: встать со спины.
            PandaStand,
            /// `Allay.mobInteract`: взять предмет в руку.
            AllayGive([f64; 3]),
            /// `Allay.mobInteract`: дублирование за аметистовый осколок.
            AllayDuplicate([f64; 3]),
            /// `AbstractHorse`/`Strider`: надеть седло (`EquipmentSlot.SADDLE`).
            HorseSaddle([f64; 3], &'static str),
            /// `AbstractHorse`: надеть лошадиную броню (`EquipmentSlot.BODY`).
            HorseArmor([f64; 3]),
            /// `AgeableMob`: золотой одуванчик заморозил/разморозил рост.
            GoldenDandelion([f64; 3], bool),
            /// `Parrot.mobInteract`: печенье — яд 900 тиков и смерть.
            PoisonParrot([f64; 3]),
            /// `SnowGolem.shear`: срезать тыкву с головы.
            ShearSnowGolem([f64; 3]),
            /// `CopperGolem.shear`: цветок с антенны.
            ShearAntenna([f64; 3]),
            /// `SulfurCube.mobInteract`: огниво или огненный заряд взводит фитиль.
            SulfurPrime([f64; 3], bool),
            /// `SulfurCube.shear`: предмет тела падает, ножницы тратят прочность.
            SulfurShear([f64; 3]),
            /// `SulfurCube.equipItem`: проглотить предмет, прежний выбросить.
            SulfurSwallow([f64; 3], Option<Stack>),
            /// `Bucketable.bucketMobPickup`: ведро воды забирает куб.
            SulfurBucket([f64; 3], Option<Stack>),
            /// `IronGolem.mobInteract`: железный слиток лечит на 25 HP.
            RepairIronGolem([f64; 3]),
        }
        // `TamableAnimal.feed`: сытность предмета.
        let nutrition = crate::play::consumables::effective_food(
            (self.survival.items.get(stack.item as usize)).and_then(|i| i.food),
            stack.extra,
        )
        .map_or(1.0, |f| f.nutrition as f32);
        let in_tag = |key: &str| {
            let tag = self.survival.item_tags.get(key);
            tag.is_some_and(|t| t.contains(name.as_str()))
        };
        // Именная бирка с именем срабатывает раньше самого моба.
        let label = name == "minecraft:name_tag"
            && (named.is_some()
                || (chunkwake_protocol::components::get(stack.extra).custom_name).is_some());
        // Что было до действия: по разнице видно, о чём спросить плагины.
        let before;
        let pet;
        let mut act = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let camel_free = species == Species::CamelHusk
                && mobs.get(&target)?.player_seat(&mobs, target).is_some();
            let loaded = mobs.get(&target)?.rider.is_some()
                || mobs.values().any(|r| r.vehicle == Some(target));
            let m = &mut mobs.get_mut(&target)?.mob;
            if !m.alive() {
                return None;
            }
            before = Some(entity_events::Before::of(m));
            pet = mob_events::Pet::of(m);
            // `SkeletonHorse.mobInteract`: неприрученная лошадь-ловушка не
            // реагирует на предметы (`InteractionResult.PASS`).
            if m.species == Species::SkeletonHorse && !m.tamed && !label {
                return None;
            }
            // `AbstractChestedHorse.mobInteract`: приседание на приручённом
            // взрослом осле уходит в `AbstractHorse.mobInteract` — еда и
            // надевание сундука не срабатывают.
            if matches!(
                m.species,
                Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
            ) && m.tamed
                && !m.is_baby()
                && sneaking
            {
                return None;
            }
            if name == "minecraft:golden_dandelion"
                && (m.is_baby() || m.species == Species::Tadpole)
                && m.species.can_age_lock()
                && m.age_lock_particle_timer == 0
            {
                // `AgeableMob.mobInteract`: второй одуванчик возобновляет рост;
                // при любом переключении возраст сбрасывается на
                // `getBabyStartAge`, таймер частиц (и кулдаун) — 40 тиков;
                // заморозка ставит `PersistenceRequired` (`setPersistenceRequired`).
                m.age_locked = !m.age_locked;
                m.age = m.species.baby_start_age();
                m.age_lock_particle_timer = 40;
                if m.age_locked {
                    m.persistent = true;
                }
                Act::GoldenDandelion(m.pos, m.age_locked)
            } else if !label
                && m.species.is_horse_like()
                && !matches!(m.species, Species::SkeletonHorse | Species::CamelHusk)
                && (m.species == Species::Camel || !loaded)
                && m.species.is_food(&name)
            {
                let meal = m.horse_eat(&name)?;
                if meal.love {
                    self.love_cause.lock().unwrap().insert(target, uuid);
                }
                Act::HorseFed(m.pos, m.horse_voice("eat"), meal.love)
            } else if !label
                && !m.tamed
                && !loaded
                && matches!(
                    m.species,
                    Species::Horse
                        | Species::Donkey
                        | Species::Mule
                        | Species::ZombieHorse
                        | Species::Llama
                        | Species::TraderLlama
                )
            {
                // `makeMad`: чужой предмет злит дикую лошадь.
                let standing = m.horse_standing || m.horse_rearing > 0;
                m.horse_rear();
                let voice = if standing {
                    String::new()
                } else {
                    m.horse_voice("angry")
                };
                Act::HorseMad(m.pos, voice)
            } else if matches!(
                m.species,
                Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
            ) && name == "minecraft:chest"
                && crate::mobs::accepts_donkey_chest(m)
            {
                m.chested = true;
                let sound = dispensed::chest_sound(m.species);
                Act::Chest(m.pos, sound)
            } else if crate::mobs::mount_can_equip_saddle(m.species)
                && name == "minecraft:saddle"
                && (m.tamed
                    || matches!(
                        m.species,
                        Species::Strider
                            | Species::Pig
                            | Species::Camel
                            | Species::CamelHusk
                            | Species::ZombieHorse
                    ))
                && !m.is_baby()
                && !m.horse_saddle
            {
                m.horse_saddle = true;
                let sound = dispensed::saddle_sound(m);
                Act::HorseSaddle(m.pos, sound)
            } else if crate::mobs::mount_armor_acceptable(m.species, &name)
                && (m.tamed
                    || matches!(
                        m.species,
                        Species::Horse | Species::ZombieHorse | Species::HappyGhast
                    ))
                && !m.is_baby()
                && m.body_armor.is_none()
            {
                // `Llama.mobInteract`: ковёр занимает `body`-слот ламы.
                m.body_armor = Some(Stack { count: 1, ..stack });
                m.persistent = true;
                Act::HorseArmor(m.pos)
            } else if m.species == Species::Allay
                && name == "minecraft:amethyst_shard"
                && m.allay_dancing
                && m.allay_can_duplicate
            {
                m.allay_can_duplicate = false;
                m.allay_duplication_cooldown = 6000;
                Act::AllayDuplicate(m.pos)
            } else if m.species == Species::Allay && m.equipment[0].is_none() {
                m.equipment[0] = Some(Stack { count: 1, ..stack });
                // `Allay.setLikedPlayer` через `LIKED_PLAYER`: аллей несёт
                // собранное этому игроку, пока предмет не заберут.
                m.allay_liked = Some(uuid.as_u128());
                m.allay_note_block = None;
                Act::AllayGive(m.pos)
            } else if m.species == Species::Panda && m.panda_flag(crate::mobs::PANDA_ON_BACK) {
                m.set_panda_flag(crate::mobs::PANDA_ON_BACK, false);
                Act::PandaStand
            } else if m.species == Species::Panda && m.species.is_food(&name) {
                if m.is_baby() {
                    m.age = feed_baby(m.age);
                    m.fed();
                    Act::Grow(None)
                } else if m.can_fall_in_love() {
                    m.love = 600;
                    self.love_cause.lock().unwrap().insert(target, uuid);
                    Act::Love(None)
                } else if !m.panda_flag(crate::mobs::PANDA_SITTING)
                    && !self.standing_in_water(m.pos)
                {
                    m.set_panda_flag(crate::mobs::PANDA_SITTING, true);
                    m.panda_eat = 40;
                    Act::PandaEat(m.pos)
                } else {
                    return None;
                }
            } else if m.species == Species::Ocelot
                && !m.ocelot_trusting
                && m.species.is_food(&name)
                && m.goals
                    .running(|g| matches!(g, mb::goals::Goal::Tempt { .. }))
            {
                // `Ocelot.mobInteract`: еда до доверия тратится всегда,
                // доверие — с шансом 1/3; иначе дым без доверия.
                let trusted = rand::random::<u32>().is_multiple_of(3);
                if trusted {
                    m.ocelot_trusting = true;
                }
                Act::OcelotTame(trusted, m.pos)
            } else if m.species == Species::Parrot
                && !m.tamed
                && self
                    .survival
                    .item_tags
                    .get("minecraft:parrot_food")
                    .is_some_and(|tag| tag.contains(name.as_str()))
            {
                // `Parrot.mobInteract`: зёрна приручают с шансом `nextInt(10)==0`.
                let tamed = mb::parrot_tame_roll(rand::random());
                if tamed {
                    m.tamed = true;
                    m.owner = Some(uuid.as_u128());
                }
                Act::Tame(tamed, Species::Parrot)
            } else if m.species == Species::Parrot
                && self
                    .survival
                    .item_tags
                    .get("minecraft:parrot_poisonous_food")
                    .is_some_and(|tag| tag.contains(name.as_str()))
            {
                if let Some(&poison) = self.survival.effects.get("minecraft:poison") {
                    m.add_effect(crate::survival::Effect::plain(poison, 0, 900));
                }
                // Печенье убивает и в креативе.
                {
                    let _ = mb::hurt(
                        m,
                        f32::MAX,
                        mb::Source::at(m.pos, Some(uuid.as_u128())).kind("minecraft:player_attack"),
                        0.0,
                    );
                }
                Act::PoisonParrot(m.pos)
            } else if m.species == Species::Dolphin
                && self
                    .survival
                    .item_tags
                    .get("minecraft:fishes")
                    .is_some_and(|t| t.contains(name.as_str()))
            {
                // `Dolphin.mobInteract`: рыба растит детёныша, а взрослый
                // ведёт к сокровищу.
                if m.is_baby() {
                    m.age = feed_baby(m.age);
                    m.fed();
                } else {
                    m.got_fish = true;
                }
                Act::Grow(Some((
                    "minecraft:entity.dolphin.eat".into(),
                    m.pos,
                    1.0,
                    1.0,
                )))
            } else if m.species == Species::CamelHusk && !label {
                if !self
                    .survival
                    .item_tags
                    .get("minecraft:camel_husk_food")
                    .is_some_and(|tag| tag.contains(name.as_str()))
                {
                    return (!sneaking && camel_free).then_some(MobUse::Ride);
                }
                if m.health >= m.max_health() {
                    return None;
                }
                m.health = (m.health + 2.0).min(m.max_health());
                Act::Grow(Some((m.sound("eat"), m.pos, 1.0, 1.0)))
            } else if m.species == Species::Bee
                && let Some((effect, ticks)) = match name.as_str() {
                    // `FlowerBlock.getBeeInteractionEffect`.
                    "minecraft:wither_rose" => Some(("minecraft:wither", 40)),
                    "minecraft:open_eyeblossom" => Some(("minecraft:poison", 25)),
                    _ => None,
                }
                && let Some(&effect) = self.survival.effects.get(effect)
            {
                m.add_effect(crate::survival::Effect::plain(effect, 0, ticks));
                Act::Grow(None)
            } else if m.species.is_food(&name) && !matches!(m.species, Species::Wolf | Species::Cat)
            {
                // `Animal.playEatingSound`: у вида свой звук, громкость и pitch.
                let (sound, volume, pitch) = m.eat_sound();
                let eat = Some((sound, m.pos, volume, pitch));
                if m.is_baby() && !m.age_locked {
                    m.age = feed_baby(m.age);
                    m.fed();
                    Act::Grow(eat)
                } else if m.can_fall_in_love() {
                    m.love = 600;
                    // `Animal.setInLove(player)`: запоминаем, кто покормил.
                    self.love_cause.lock().unwrap().insert(target, uuid);
                    Act::Love(eat)
                } else {
                    return None;
                }
            } else if m.species == Species::Mooshroom
                && !m.is_baby()
                && m.mooshroom_brown
                && let Some(effect) = self.suspicious_stew_effect(&name)
            {
                // `MushroomCow.mobInteract`: бурая корова запоминает цветок.
                let fresh = m.mooshroom_stew_effect.is_none();
                if fresh {
                    m.mooshroom_stew_effect = Some(effect);
                }
                Act::MooshroomEat(m.pos, fresh)
            } else if m.species == Species::Mooshroom && !m.is_baby() && name == "minecraft:bowl" {
                // `MushroomCow.mobInteract`: миска → тушёные грибы или
                // подозрительный суп, корова остаётся.
                let effect = m.mooshroom_stew_effect.take();
                Act::MooshroomStew(m.pos, effect)
            } else if m.species == Species::Mooshroom && !m.is_baby() && name == "minecraft:shears"
            {
                Act::MooshroomShear
            } else if m.species == Species::Armadillo && !m.is_baby() && name == "minecraft:brush" {
                Act::Brush(m.pos)
            } else if name == "minecraft:shears" && m.species == Species::SnowGolem && m.has_pumpkin
            {
                m.has_pumpkin = false;
                Act::ShearSnowGolem(m.pos)
            } else if name == "minecraft:shears"
                && m.species == Species::CopperGolem
                && self.antenna_sheared(m)
            {
                Act::ShearAntenna(m.pos)
            } else if m.species == Species::IronGolem
                && name == "minecraft:iron_ingot"
                && m.health < m.max_health()
            {
                m.health = (m.health + 25.0).min(m.max_health());
                Act::RepairIronGolem(m.pos)
            } else if name == "minecraft:shears"
                && m.species == Species::Sheep
                && !m.sheared
                && !m.is_baby()
            {
                m.sheared = true;
                Act::Shear(m.pos, m.color)
            } else if name == "minecraft:shears"
                && m.species == Species::Bogged
                && !m.sheared
                && !m.is_baby()
            {
                m.sheared = true;
                Act::ShearBogged(m.pos)
            } else if name == "minecraft:bucket" && m.species == Species::Goat && !m.is_baby() {
                Act::Milk(
                    m.pos,
                    if m.goat_screaming {
                        "minecraft:entity.goat.screaming.milk"
                    } else {
                        "minecraft:entity.goat.milk"
                    },
                )
            } else if name == "minecraft:bucket" && m.species == Species::Cow && !m.is_baby() {
                Act::Milk(m.pos, "minecraft:entity.cow.milk")
            } else if m.species == Species::Sheep
                && !m.sheared
                && let Some(color) = name
                    .strip_prefix("minecraft:")
                    .and_then(|n| n.strip_suffix("_dye"))
                    .and_then(|c| {
                        chunkwake_protocol::components::DYE_COLORS
                            .iter()
                            .position(|d| *d == c)
                    })
            {
                let color = color as u8;
                if color == m.color {
                    return None;
                }
                m.color = color;
                Act::Dye(m.pos)
            } else if name == "minecraft:name_tag" {
                let extra = chunkwake_protocol::components::get(stack.extra);
                let json = named
                    .as_ref()
                    .map(|n| n.1.as_str())
                    .or(extra.custom_name.as_deref())?;
                let text = tag_name(json);
                if text.is_none() && named.is_none() {
                    return None;
                }
                m.custom_name = text;
                if m.species == Species::Vindicator && m.custom_name.as_deref() == Some("Johnny") {
                    m.vindicator_johnny = true;
                }
                m.persistent = named.as_ref().is_none_or(|n| n.0);
                Act::Name
            } else if m.species == Species::SulfurCube && m.sulfur.primed() {
                // `mobInteract`: взведённый куб не берёт предметы и не стрижётся.
                return None;
            } else if m.species == Species::SulfurCube
                && m.sulfur.can_explode(true)
                && matches!(
                    name.as_str(),
                    "minecraft:flint_and_steel" | "minecraft:fire_charge"
                )
            {
                if mb::sulfur::prime_time(m, false, 0.0) {
                    m.out.retain(|o| !matches!(o, mb::goals::Out::SulfurPrime));
                }
                Act::SulfurPrime(m.pos, name == "minecraft:fire_charge")
            } else if name == "minecraft:water_bucket" && m.species == Species::SulfurCube {
                Act::SulfurBucket(m.pos, self.sulfur_bucket_stack(m))
            } else if m.species == Species::SulfurCube
                && name == "minecraft:shears"
                && m.body_armor.is_some()
            {
                Act::SulfurShear(m.pos)
            } else if m.species == Species::SulfurCube
                && !m.is_baby()
                && mb::sulfur::can_swallow(&name, &self.survival.item_tags)
            {
                if m.body_armor.is_some_and(|b| self.item_name(b.item) == name) {
                    return None;
                }
                let old = m.body_armor.take();
                m.body_armor = Some(Stack { count: 1, ..stack });
                self.sulfur_refresh(m, Some(&name));
                Act::SulfurSwallow(m.pos, old)
            } else if m.species == Species::Creeper
                && matches!(
                    name.as_str(),
                    "minecraft:flint_and_steel" | "minecraft:fire_charge"
                )
            {
                // `Creeper.mobInteract`: `#creeper_igniters` поджигают.
                m.ignited = true;
                Act::Ignite(m.pos, name == "minecraft:fire_charge")
            } else if name == "minecraft:water_bucket"
                && let Some((bucket, sound)) = bucket_of(m.species)
            {
                // `Bucketable.bucketMobPickup`: ведро воды превращается в ведро
                // с мобом, сам моб исчезает.
                Act::FishBucket(bucket, sound, m.pos, self.bucket_stack(m, bucket)?)
            } else if m.species == Species::Wolf
                && m.tamed
                && m.owner == Some(uuid.as_u128())
                && !m.is_baby()
                && name == "minecraft:wolf_armor"
                && m.body_armor.is_none()
            {
                // `Wolf.mobInteract`: надеть броню на приручённого волка.
                m.body_armor = Some(Stack { count: 1, ..stack });
                Act::EquipBody(m.pos)
            } else if m.species == Species::Wolf
                && m.tamed
                && m.sitting
                && name == "minecraft:armadillo_scute"
                && let Some(armor) = m.body_armor.as_mut()
                && armor.damage > 0
            {
                // `Wolf.mobInteract`: починка на `maxDamage * 0.125` за щиток.
                let max = self.stack_max_damage(armor);
                let unit = (max as f32 * 0.125) as i32;
                armor.damage = (armor.damage - unit).max(0);
                Act::RepairBody(m.pos)
            } else if m.species == Species::Wolf
                && m.tamed
                && m.owner == Some(uuid.as_u128())
                && self.wolf_collar_dye(&name)
                && !name.ends_with(&format!(
                    ":{}_dye",
                    chunkwake_protocol::components::DYE_COLORS[usize::from(m.wolf_collar & 15)]
                ))
            {
                // `Wolf.mobInteract`: краситель меняет ошейник владельца.
                let color = name
                    .strip_prefix("minecraft:")
                    .and_then(|n| n.strip_suffix("_dye"))
                    .and_then(|c| {
                        chunkwake_protocol::components::DYE_COLORS
                            .iter()
                            .position(|d| *d == c)
                    })
                    .map(|c| c as u8);
                let color = color?;
                if color == m.wolf_collar {
                    return None;
                }
                m.wolf_collar = color;
                m.persistent = true;
                Act::Dye(m.pos)
            } else if m.species == Species::Wolf && !m.tamed && name == "minecraft:bone" {
                // `Wolf.mobInteract` → `tryToTame`: кость тратится всегда,
                // приручение - с шансом 1/3.
                if m.anger_time > 0 {
                    return None;
                }
                let tamed = rand::random::<u32>().is_multiple_of(3);
                if tamed {
                    m.set_tame(true);
                    m.owner = Some(uuid.as_u128());
                    m.sitting = true;
                }
                Act::Tame(tamed, Species::Wolf)
            } else if m.species == Species::Wolf
                && in_tag("minecraft:wolf_food")
                && (!m.tamed
                    || m.owner != Some(uuid.as_u128())
                    || m.health < m.max_health()
                    || m.is_baby()
                    || m.can_fall_in_love())
            {
                if m.tamed && m.health < m.max_health() {
                    m.health = (m.health + 2.0 * nutrition).min(m.max_health());
                    Act::FeedWolf
                } else if m.is_baby() {
                    m.age = feed_baby(m.age);
                    m.fed();
                    Act::Grow(None)
                } else if m.can_fall_in_love() {
                    m.love = 600;
                    self.love_cause.lock().unwrap().insert(target, uuid);
                    Act::Love(None)
                } else {
                    return None;
                }
            } else if m.species == Species::Cat && self.cat_food(&name) {
                // `Cat.mobInteract`: приручение `#minecraft:cat_food` с шансом
                // 1/3; владелец лечит кошку, а сытую — кормит как всех.
                if m.tamed {
                    let own = m.owner == Some(uuid.as_u128());
                    if own && m.health < m.max_health() {
                        m.health = (m.health + nutrition).min(m.max_health());
                        let eat = m.sound("eat");
                        Act::FeedCat(eat, m.pos)
                    } else if m.is_baby() && !m.age_locked {
                        m.age = feed_baby(m.age);
                        m.fed();
                        Act::Grow(Some((m.sound("eat"), m.pos, 1.0, 1.0)))
                    } else if m.can_fall_in_love() {
                        m.love = 600;
                        self.love_cause.lock().unwrap().insert(target, uuid);
                        Act::Love(Some((m.sound("eat"), m.pos, 1.0, 1.0)))
                    } else if !own {
                        return None;
                    } else {
                        m.sitting = !m.sitting;
                        Act::Sit
                    }
                } else {
                    let tamed = rand::random::<u32>().is_multiple_of(3);
                    if tamed {
                        m.tamed = true;
                        m.owner = Some(uuid.as_u128());
                        m.sitting = true;
                    }
                    m.persistent = true;
                    Act::Tame(tamed, Species::Cat)
                }
            } else if m.species == Species::Cat
                && m.tamed
                && m.owner == Some(uuid.as_u128())
                && self.cat_collar_dye(&name)
                && !name.ends_with(&format!(
                    ":{}_dye",
                    chunkwake_protocol::components::DYE_COLORS[usize::from(m.cat_collar & 15)]
                ))
            {
                let color = name
                    .strip_prefix("minecraft:")
                    .and_then(|n| n.strip_suffix("_dye"))
                    .and_then(|c| {
                        chunkwake_protocol::components::DYE_COLORS
                            .iter()
                            .position(|d| *d == c)
                    })
                    .map(|c| c as u8);
                let color = color?;
                if color == m.cat_collar {
                    return None;
                }
                m.cat_collar = color;
                m.persistent = true;
                Act::Dye(m.pos)
            } else if m.tamed
                && m.owner == Some(uuid.as_u128())
                && (matches!(m.species, Species::Cat | Species::Wolf)
                    || m.species == Species::Parrot && m.on_ground)
            {
                // `Cat`/`Wolf`/`Parrot.mobInteract`: любой другой предмет у
                // владельца переключает посадку.
                m.sitting = !m.sitting;
                Act::Sit
            } else if m.species == Species::CopperGolem
                && name == "minecraft:honeycomb"
                && m.next_weather_age != -2
            {
                // `CopperGolem.mobInteract`: воск останавливает окисление.
                m.next_weather_age = -2;
                Act::Wax(m.pos)
            } else if m.species == Species::CopperGolem
                && m.next_weather_age == -2
                && self
                    .survival
                    .item_tags
                    .get("minecraft:axes")
                    .is_some_and(|tag| tag.contains(name.as_str()))
            {
                // Топор снимает воск (`#minecraft:axes`).
                m.next_weather_age = -1;
                Act::Scrape(m.pos)
            } else if m.species == Species::ZombieVillager
                && name == "minecraft:golden_apple"
                && self
                    .survival
                    .effects
                    .get("minecraft:weakness")
                    .is_some_and(|weakness| m.effects.iter().any(|e| e.id == *weakness))
            {
                // `ZombieVillager.mobInteract`: золотое яблоко при слабости
                // запускает обращение; время 3600..6000 тиков.
                let time = zombie_villager_conversion_time(rand::random());
                m.conversion_time = time;
                m.conversion_starter = Some(uuid.as_u128());
                if let Some(weakness) = self.survival.effects.get("minecraft:weakness") {
                    m.effects.retain(|e| e.id != *weakness);
                }
                if let Some(strength) = self.survival.effects.get("minecraft:strength") {
                    // `min(сложность - 1, 0)`: сила всегда первого уровня.
                    m.effects
                        .push(crate::survival::Effect::plain(*strength, 0, time));
                }
                Act::Cure
            } else if m.species == Species::Piglin
                && !m.is_baby()
                && name == "minecraft:gold_ingot"
                && m.piglin_admiring == 0
                && m.piglin_admiring_disabled == 0
                && m.item(1).is_none()
            {
                // `PiglinAi.mobInteract` → `canAdmire`: взрослый пиглин
                // берёт золото в левую руку и любуется им (`ADMIRING_ITEM`),
                // через 119 тиков — бартер.
                m.piglin_admiring = crate::mobs::PIGLIN_ADMIRE_TICKS;
                m.set_item(1, Some(Stack { count: 1, ..stack }));
                m.nav.stop();
                m.target = None;
                Act::Admire(m.pos, !m.no_ai)
            } else if m.species.is_nautilus()
                && m.tamed
                && !m.is_baby()
                && !sneaking
                && !self
                    .survival
                    .item_tags
                    .get("minecraft:nautilus_food")
                    .is_some_and(|tag| tag.contains(name.as_str()))
            {
                return Some(MobUse::Ride);
            } else {
                return None;
            }
        };
        if self.pet_events(uuid, target, hand_name, Some(stack), pet) {
            return None;
        }
        if let Act::SulfurSwallow(_, old) = &act
            && !self.swallow_allowed(uuid, target, stack, *old)
        {
            return None;
        }
        if matches!(act, Act::SulfurPrime(..)) && !self.sulfur_ignited(target) {
            return None;
        }
        if let Some(before) = before {
            match &mut act {
                Act::FishBucket(bucket, ..) => {
                    if !self.bucket_entity_allowed(uuid, target, hand_name, stack, bucket) {
                        return None;
                    }
                }
                _ => match self.check_interaction(uuid, target, before) {
                    entity_events::Interaction::Cancel => return None,
                    entity_events::Interaction::TameFailed => {
                        if let Act::Tame(tamed, _) | Act::OcelotTame(tamed, _) = &mut act {
                            *tamed = false;
                        }
                    }
                    entity_events::Interaction::Keep => {}
                },
            }
        }
        let served = match &act {
            Act::Love(_)
            | Act::PandaEat(_)
            | Act::Cure
            | Act::Shear(..)
            | Act::Wax(_)
            | Act::Scrape(_)
            | Act::SulfurPrime(..)
            | Act::SulfurSwallow(..)
            | Act::HorseFed(..)
            | Act::Tame(_, Species::Wolf) => true,
            // `Panda.mobInteract`.
            Act::Grow(_) => species == Species::Panda || species == Species::CamelHusk,
            _ => false,
        };
        let mut slots = vec![slot];
        let mut remove = None;
        match act {
            Act::Love(eat) => {
                self.use_mob_food(uuid, species, inv, slot, creative, &mut slots);
                self.hub
                    .send_about(target, inv::entity_event(self.ids.entity_event, target, 18));
                if let Some(eat) = eat {
                    self.eat_voice(target, species, eat);
                }
            }
            Act::HorseFed(pos, sound, love) => {
                if !creative {
                    inv.consume_at(slot);
                }
                if love {
                    self.hub
                        .send_about(target, inv::entity_event(self.ids.entity_event, target, 18));
                }
                let pitch = 1.0 + (rand::random::<f32>() - rand::random::<f32>()) * 0.2;
                self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 1.0, pitch);
                self.emit_vibration(pos, "minecraft:eat");
                self.refresh_mob_meta(target);
            }
            Act::HorseMad(pos, sound) => {
                let baby = sound.contains(":entity.baby_");
                let pitch = super::meta::mob_pitch(&sound, baby);
                self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 0.8, pitch);
                self.refresh_mob_meta(target);
            }
            Act::Grow(eat) => {
                self.use_mob_food(uuid, species, inv, slot, creative, &mut slots);
                if let Some(eat) = eat {
                    self.eat_voice(target, species, eat);
                }
                if species == Species::CamelHusk {
                    self.refresh_mob(target);
                }
            }
            Act::PandaEat(pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.play_sound(
                    None,
                    "minecraft:entity.panda.eat",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                self.refresh_mob_meta(target);
            }
            Act::PandaStand => self.refresh_mob_meta(target),
            Act::AllayGive(pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.play_sound(
                    Some(uuid),
                    "minecraft:entity.allay.item_given",
                    crate::sounds::NEUTRAL,
                    pos,
                    2.0,
                    1.0,
                );
                let held = Some(Stack { count: 1, ..stack });
                self.hub.send_about(
                    target,
                    play::set_equipment(self.ids.set_equipment, target, &[(0, held)]),
                );
                self.refresh_mob(target);
            }
            Act::AllayDuplicate(pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.spawn_mob(Species::Allay, pos, 0.0, false, None);
                self.hub
                    .send_about(target, inv::entity_event(self.ids.entity_event, target, 18));
                self.play_sound(
                    Some(uuid),
                    "minecraft:block.amethyst_block.chime",
                    crate::sounds::NEUTRAL,
                    pos,
                    2.0,
                    1.0,
                );
                self.refresh_mob_meta(target);
            }
            Act::Shear(pos, color) => {
                self.shear_drops(target, pos, color, crate::sounds::PLAYERS);
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = (!self.wear_player(uuid, &mut s, 1)).then_some(s);
                }
            }
            Act::ShearBogged(pos) => {
                self.shear_bogged(target, pos, crate::sounds::PLAYERS);
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = (!self.wear_player(uuid, &mut s, 1)).then_some(s);
                }
            }
            Act::SulfurPrime(pos, charge) => {
                self.play_sound(
                    None,
                    "minecraft:entity.tnt.primed",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                self.emit_vibration(pos, "minecraft:prime_fuse");
                let tool = if charge {
                    "minecraft:item.firecharge.use"
                } else {
                    "minecraft:item.flintandsteel.use"
                };
                self.play_sound(
                    None,
                    tool,
                    crate::sounds::BLOCKS,
                    pos,
                    1.0,
                    rand::random::<f32>() * 0.4 + 0.8,
                );
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = if charge {
                        (s.count > 1).then(|| Stack {
                            count: s.count - 1,
                            ..s
                        })
                    } else {
                        (!self.wear_player(uuid, &mut s, 1)).then_some(s)
                    };
                }
                self.refresh_mob_meta(target);
            }
            Act::SulfurShear(pos) => {
                self.shear_cube(target);
                self.emit_vibration_from(pos, "minecraft:shear", uuid);
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = (!self.wear_player(uuid, &mut s, 1)).then_some(s);
                }
            }
            Act::SulfurSwallow(pos, old) => {
                if let Some(old) = old {
                    self.drop_item(pos, [0.0; 3], old, items::BLOCK_DELAY);
                }
                self.play_sound(
                    None,
                    mb::sulfur::SULFUR_SOUND_ABSORB,
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                self.emit_vibration(pos, "minecraft:entity_interact");
                if !creative {
                    inv.consume_at(slot);
                }
                self.sulfur_sync_body(target);
            }
            Act::SulfurBucket(pos, filled) => {
                let bucket = "minecraft:sulfur_cube_bucket";
                let fish_stack = filled?;
                self.play_sound(
                    None,
                    "minecraft:item.bucket.fill_sulfur_cube",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                if creative || stack.count > 1 {
                    if !creative {
                        inv.consume_at(slot);
                    }
                    if let Some(i) = inv.slots.iter().position(Option::is_none) {
                        inv.slots[i] = Some(fish_stack);
                        slots = vec![slot, i];
                    } else if let Some((feet, yaw, pitch)) = self.player_at(uuid) {
                        slots = vec![slot];
                        self.throw(uuid, feet, yaw, pitch, fish_stack);
                    }
                } else {
                    inv.slots[slot] = Some(fish_stack);
                }
                self.advancement_filled_bucket(uuid, bucket);
                remove = Some(target);
            }
            Act::ShearSnowGolem(pos) | Act::ShearAntenna(pos) => {
                if matches!(act, Act::ShearAntenna(_)) {
                    self.shear_antenna(target, crate::sounds::PLAYERS);
                } else {
                    self.shear_snow_golem(target, crate::sounds::PLAYERS);
                }
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = (!self.wear_player(uuid, &mut s, 1)).then_some(s);
                }
                self.emit_vibration_from(pos, "minecraft:shear", uuid);
            }
            Act::RepairIronGolem(pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                let pitch = 1.0 + (rand::random::<f32>() - rand::random::<f32>()) * 0.2;
                self.play_sound(
                    None,
                    "minecraft:entity.iron_golem.repair",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    pitch,
                );
                self.refresh_mob(target);
            }
            Act::Ignite(pos, charge) => {
                let sound = if charge {
                    "minecraft:item.firecharge.use"
                } else {
                    "minecraft:item.flintandsteel.use"
                };
                let pitch = rand::random::<f32>() * 0.4 + 0.8;
                // Себе щелчок клиент играет сам (`playSound(player, …)`).
                self.play_sound(Some(uuid), sound, crate::sounds::HOSTILE, pos, 1.0, pitch);
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = if charge {
                        (s.count > 1).then(|| Stack {
                            count: s.count - 1,
                            ..s
                        })
                    } else {
                        (!self.wear_player(uuid, &mut s, 1)).then_some(s)
                    };
                }
            }
            Act::FishBucket(bucket, sound, pos, fish) => {
                self.play_sound(None, sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                // `ItemUtils.createFilledResult(.., false)`: в креативе ведро
                // воды не тратится, а ведро с мобом всё равно кладётся.
                if creative || stack.count > 1 {
                    if !creative {
                        inv.consume_at(slot);
                    }
                    // `Inventory.getFreeSlot`: сначала пояс, затем рюкзак.
                    let free = (survival::HOTBAR..survival::HOTBAR + 9)
                        .chain(9..survival::HOTBAR)
                        .find(|&i| inv.slots[i].is_none());
                    if let Some(i) = free {
                        inv.slots[i] = Some(fish);
                        slots = vec![slot, i];
                    } else if let Some((feet, yaw, pitch)) = self.player_at(uuid) {
                        self.throw(uuid, feet, yaw, pitch, fish);
                    }
                } else {
                    inv.slots[slot] = Some(fish);
                }
                self.advancement_filled_bucket(uuid, bucket);
                remove = Some(target);
            }
            Act::EquipBody(pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                let sound = "minecraft:item.armor.equip_wolf";
                self.play_sound(None, sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                let armor = Some(Stack { count: 1, ..stack });
                self.hub.send_about(
                    target,
                    play::set_equipment(self.ids.set_equipment, target, &[(6, armor)]),
                );
                self.refresh_mob_attributes(target);
                self.refresh_mob(target);
            }
            Act::HorseSaddle(pos, sound) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.play_sound(None, sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                if let Some(saddle) = self.item_id("minecraft:saddle") {
                    self.hub.send_about(
                        target,
                        play::set_equipment(
                            self.ids.set_equipment,
                            target,
                            &[(7, Some(Stack::new(saddle, 1)))],
                        ),
                    );
                }
                self.refresh_mob(target);
            }
            Act::HorseArmor(pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                // `LivingEntity.onEquipItem`: звук `equippable`.
                if let Some(sound) = self.equip_sound(stack.item, stack.extra) {
                    self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                }
                if let Some(armor) = self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .get(&target)
                    .and_then(|e| e.mob.body_armor)
                {
                    self.hub.send_about(
                        target,
                        play::set_equipment(self.ids.set_equipment, target, &[(6, Some(armor))]),
                    );
                }
                self.refresh_mob(target);
            }
            Act::GoldenDandelion(pos, locked) => {
                if !creative {
                    inv.consume_at(slot);
                }
                let sound_pos = [
                    pos[0].floor() + 0.5,
                    pos[1].floor() + 0.5,
                    pos[2].floor() + 0.5,
                ];
                self.play_sound(
                    None,
                    if locked {
                        "minecraft:item.golden_dandelion.use"
                    } else {
                        "minecraft:item.golden_dandelion.unuse"
                    },
                    crate::sounds::PLAYERS,
                    sound_pos,
                    1.0,
                    1.0,
                );
                self.refresh_mob_meta(target);
            }
            Act::Chest(pos, sound) => {
                let pitch = 1.0 + (rand::random::<f32>() - rand::random::<f32>()) * 0.2;
                self.play_sound(None, sound, crate::sounds::NEUTRAL, pos, 1.0, pitch);
                if !creative {
                    inv.consume_at(slot);
                }
                self.refresh_mob(target);
            }
            Act::Cure => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.hub
                    .send_about(target, inv::entity_event(self.ids.entity_event, target, 16));
                // Звук лечения клиент играет сам, получив событие 16.
                self.refresh_mob(target);
            }
            Act::Wax(pos) => {
                self.play_sound(
                    None,
                    "minecraft:item.honeycomb.wax_on",
                    crate::sounds::BLOCKS,
                    pos,
                    1.0,
                    1.0,
                );
                self.hub.send(
                    None,
                    play::level_event(
                        self.ids.level_event,
                        3003,
                        [
                            pos[0].floor() as i32,
                            pos[1].floor() as i32,
                            pos[2].floor() as i32,
                        ],
                        0,
                        false,
                    ),
                );
                if !creative {
                    inv.consume_at(slot);
                }
            }
            Act::Scrape(pos) => {
                self.play_sound(
                    None,
                    "minecraft:item.axe.scrape",
                    crate::sounds::PLAYERS,
                    pos,
                    1.0,
                    1.0,
                );
                self.hub.send(
                    None,
                    play::level_event(
                        self.ids.level_event,
                        3004,
                        [
                            pos[0].floor() as i32,
                            pos[1].floor() as i32,
                            pos[2].floor() as i32,
                        ],
                        0,
                        false,
                    ),
                );
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = (!self.wear_player(uuid, &mut s, 1)).then_some(s);
                }
            }
            Act::RepairBody(pos) => {
                // `Player.interactOn` возвращает творческому и `shrink(1)`.
                if !creative {
                    inv.consume_at(slot);
                }
                self.play_sound(
                    None,
                    "minecraft:item.wolf_armor.repair",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                self.refresh_mob(target);
            }
            Act::Tame(tamed, species) => {
                if !creative {
                    inv.consume_at(slot);
                }
                // `EntityEvent`: 7 - сердечки (приручён), 6 - дым (не вышло).
                self.hub.send_about(
                    target,
                    inv::entity_event(self.ids.entity_event, target, if tamed { 7 } else { 6 }),
                );
                let bite = {
                    let mobs = self.sim().mobs.lock().unwrap();
                    mobs.get(&target).map(|e| (e.mob.pos, e.mob.sound("eat")))
                };
                if let Some((pos, sound)) = bite
                    && matches!(species, Species::Cat | Species::Parrot)
                {
                    // `Parrot.mobInteract`: высота случайна, у кошки ровная.
                    let spread = f32::from(u8::from(species == Species::Parrot)) * 0.2;
                    let pitch = 1.0 + (rand::random::<f32>() - rand::random::<f32>()) * spread;
                    self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 1.0, pitch);
                }
                if tamed {
                    self.advancement_tame_animal(
                        uuid,
                        species.name(),
                        false,
                        &inv.slots,
                        inv.selected,
                    );
                }
                self.refresh_mob_meta(target);
                if tamed && species == Species::Wolf {
                    self.refresh_mob(target);
                    self.refresh_mob_attributes(target);
                }
            }
            Act::PoisonParrot(_pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.refresh_mob_effects(target);
            }
            Act::OcelotTame(trusted, pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                // `Ocelot.spawnTrustingParticles`: 7 сердечек или дыма около
                // центра моба, `gaussian * 0.02` скорости.
                if let Some(particle) = self.particle_id(if trusted {
                    "minecraft:heart"
                } else {
                    "minecraft:smoke"
                }) {
                    for _ in 0..7 {
                        let gaussian = || {
                            let u = rand::random::<f64>() + rand::random::<f64>() - 1.0;
                            let v = rand::random::<f64>() + rand::random::<f64>() - 1.0;
                            u * 1.732_050_807_568_877 + v * 0.5
                        };
                        let at = [
                            pos[0] + (rand::random::<f64>() - 0.5) * 0.6,
                            pos[1] + rand::random::<f64>() * 0.7 + 0.5,
                            pos[2] + (rand::random::<f64>() - 0.5) * 0.6,
                        ];
                        self.hub.send(
                            None,
                            play::level_particles(
                                self.ids.level_particles,
                                particle,
                                false,
                                at,
                                [
                                    (gaussian() * 0.02) as f32,
                                    (gaussian() * 0.02) as f32,
                                    (gaussian() * 0.02) as f32,
                                ],
                                0.0,
                                1,
                            ),
                        );
                    }
                }
                // `EntityEvent`: 41 — доверие, 40 — дым (не вышло).
                self.hub.send_about(
                    target,
                    inv::entity_event(self.ids.entity_event, target, if trusted { 41 } else { 40 }),
                );
                self.refresh_mob_meta(target);
            }
            Act::Sit => {
                self.refresh_mob_meta(target);
            }
            Act::FeedCat(sound, pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                self.refresh_mob_meta(target);
            }
            Act::FeedWolf => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.refresh_mob(target);
            }
            Act::Admire(pos, thinks) => {
                if !creative {
                    inv.consume_at(slot);
                }
                // `PiglinAi.updateActivity`: звук при смене занятия.
                if thinks {
                    let sound = "minecraft:entity.piglin.admiring_item";
                    let pitch = super::meta::mob_pitch(sound, false);
                    self.play_sound(None, sound, crate::sounds::HOSTILE, pos, 1.0, pitch);
                }
                if let Some(gold) = self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .get(&target)
                    .and_then(|e| e.mob.item(1))
                {
                    self.hub.send_about(
                        target,
                        play::set_equipment(self.ids.set_equipment, target, &[(5, Some(gold))]),
                    );
                }
                self.refresh_mob(target);
            }
            Act::MooshroomStew(pos, effect) => {
                self.play_sound(
                    None,
                    if effect.is_some() {
                        "minecraft:entity.mooshroom.suspicious_milk"
                    } else {
                        "minecraft:entity.mooshroom.milk"
                    },
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                let stew = if let Some((effect, duration)) = effect {
                    let extra = chunkwake_protocol::components::intern(
                        chunkwake_protocol::components::Extra {
                            suspicious: vec![chunkwake_protocol::components::PotionEffect {
                                effect,
                                amplifier: 0,
                                duration,
                                ambient: false,
                                show_particles: true,
                                show_icon: true,
                            }],
                            ..Default::default()
                        },
                    );
                    Stack {
                        item: self.item_id("minecraft:suspicious_stew")?,
                        count: 1,
                        damage: 0,
                        extra,
                    }
                } else {
                    Stack::new(self.item_id("minecraft:mushroom_stew")?, 1)
                };
                // `ItemUtils.createFilledResult`: миска заменяется супом, в
                // креативе остаётся в руке.
                if creative || stack.count > 1 {
                    if !creative {
                        inv.consume_at(slot);
                    }
                    if !(creative && inv.slots.iter().flatten().any(|s| s.item == stew.item))
                        && let Some(left) = inv.add_stack(stew, 1)
                        && let Some((feet, yaw, pitch)) = self.player_at(uuid)
                    {
                        self.throw(uuid, feet, yaw, pitch, left);
                    }
                    slots = (0..inv.slots.len()).collect();
                } else {
                    inv.slots[slot] = Some(stew);
                }
            }
            Act::MooshroomEat(pos, fresh) => {
                // `MushroomCow.mobInteract`: уже запомненный эффект — только
                // дым и без расхода; иначе предмет съедается, эффект
                // запоминается, зелье-частицы и `mooshroom.eat`.
                if fresh && !creative {
                    inv.consume_at(slot);
                }
                if fresh {
                    if let Some(particle) = self.particle_id("minecraft:effect") {
                        let mut body = chunkwake_protocol::Writer::new();
                        body.i32(-1).f32(1.0);
                        self.hub.send(
                            None,
                            play::level_particles_with(
                                self.ids.level_particles,
                                particle,
                                Some(&body.buf),
                                false,
                                [pos[0], pos[1] + 0.5, pos[2]],
                                [0.5, 0.0, 0.5],
                                0.0,
                                4,
                            ),
                        );
                    }
                    self.play_sound(
                        None,
                        "minecraft:entity.mooshroom.eat",
                        crate::sounds::NEUTRAL,
                        pos,
                        2.0,
                        1.0,
                    );
                } else if let Some(particle) = self.particle_id("minecraft:smoke") {
                    self.hub.send(
                        None,
                        play::level_particles(
                            self.ids.level_particles,
                            particle,
                            false,
                            [pos[0], pos[1] + 0.5, pos[2]],
                            [0.5, 0.0, 0.5],
                            0.0,
                            2,
                        ),
                    );
                }
                self.refresh_mob_meta(target);
            }
            Act::MooshroomShear => {
                self.shear_mooshroom(target, crate::sounds::PLAYERS);
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = (!self.wear_player(uuid, &mut s, 1)).then_some(s);
                }
            }
            Act::Brush(pos) => {
                self.play_sound(
                    None,
                    "minecraft:entity.armadillo.brush",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                if let Some(scute) = self.item_id("minecraft:armadillo_scute") {
                    let vel = [
                        (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                        rand::random::<f64>() * 0.05,
                        (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                    ];
                    self.drop_item(
                        [pos[0], pos[1] + 0.5, pos[2]],
                        vel,
                        Stack::new(scute, 1),
                        items::BLOCK_DELAY,
                    );
                }
                if !creative {
                    let max = self.stack_max_damage(&stack);
                    let unbreaking = chunkwake_protocol::components::stack_level(
                        stack.extra,
                        "minecraft:unbreaking",
                    );
                    let mut s = stack;
                    if unbreaking == 0
                        || rand::random::<u32>().is_multiple_of(unbreaking as u32 + 1)
                    {
                        s.damage += 16;
                    }
                    inv.slots[slot] = (max > 0 && s.damage < max).then_some(s);
                }
            }
            Act::Milk(pos, sound) => {
                // `player.playSound`: дояр слышит свой клиент.
                self.play_sound(Some(uuid), sound, crate::sounds::PLAYERS, pos, 1.0, 1.0);
                let milk = Stack::new(self.item_id("minecraft:milk_bucket")?, 1);
                // `ItemUtils.createFilledResult`: в креативе ведро остаётся, молоко — если его нет.
                if creative || stack.count > 1 {
                    if !creative {
                        inv.consume_at(slot);
                    }
                    if !(creative && inv.slots.iter().flatten().any(|s| s.item == milk.item))
                        && let Some(left) = inv.add_stack(milk, 1)
                        && let Some((feet, yaw, pitch)) = self.player_at(uuid)
                    {
                        self.throw(uuid, feet, yaw, pitch, left);
                    }
                    slots = (0..inv.slots.len()).collect();
                } else {
                    inv.slots[slot] = Some(milk);
                }
            }
            Act::Dye(pos) => {
                self.refresh_mob(target);
                self.play_sound(
                    Some(uuid),
                    "minecraft:item.dye.use",
                    crate::sounds::PLAYERS,
                    pos,
                    1.0,
                    1.0,
                );
                if !creative {
                    inv.consume_at(slot);
                }
            }
            Act::Name => {
                self.refresh_mob(target);
                if !creative {
                    inv.consume_at(slot);
                }
            }
        }
        if let Some(id) = remove {
            self.remove_entity(id);
        }
        Some(if served {
            MobUse::Served(slots)
        } else {
            MobUse::Slots(slots)
        })
    }

    /// `Animal.usePlayerItem`; `Axolotl` возвращает ведро воды из-под рыбы.
    fn use_mob_food(
        &self,
        uuid: Uuid,
        species: Species,
        inv: &mut Inventory,
        slot: usize,
        creative: bool,
        changed: &mut Vec<usize>,
    ) {
        if species != Species::Axolotl {
            if !creative {
                inv.consume_at(slot);
            }
            return;
        }
        let water = self.item_id("minecraft:water_bucket");
        if let Some(left) = super::nautilus::use_food(inv, slot, creative, water, changed)
            && let Some((feet, yaw, pitch)) = self.player_at(uuid)
        {
            self.throw(uuid, feet, yaw, pitch, left);
        }
    }

    /// `playEatingSound`; козу `mobInteract` заставляет чавкнуть дважды.
    fn eat_voice(&self, id: i32, species: Species, eat: (String, [f64; 3], f32, f32)) {
        let (sound, pos, volume, pitch) = eat;
        let source = crate::sounds::NEUTRAL;
        if matches!(species, Species::Frog | Species::Sniffer | Species::Goat) {
            self.play_entity_sound(id, &sound, source, volume, pitch);
            if species == Species::Goat {
                let again = 0.8 + rand::random::<f32>() * 0.4;
                self.play_entity_sound(id, &sound, source, volume, again);
            }
        } else {
            self.play_sound(None, &sound, source, pos, volume, pitch);
        }
    }

    /// `Sheep.shear`: звук, 1–3 шерсти своего цвета, новые метаданные.
    pub(super) fn shear_drops(&self, id: i32, pos: [f64; 3], color: u8, source: i32) {
        self.play_entity_sound(id, "minecraft:entity.sheep.shear", source, 1.0, 1.0);
        let wool = format!("minecraft:{}_wool", SHEEP_COLORS[color as usize % 16]);
        if let Some(wool) = self.item_id(&wool) {
            for _ in 0..1 + rand::random::<u32>() % 3 {
                let mut vel = items::pop_velocity(rand::random(), rand::random());
                vel[0] += (rand::random::<f64>() - rand::random::<f64>()) * 0.1;
                vel[1] += rand::random::<f64>() * 0.05;
                vel[2] += (rand::random::<f64>() - rand::random::<f64>()) * 0.1;
                let at = [pos[0], pos[1] + 1.0, pos[2]];
                self.drop_item(at, vel, Stack::new(wool, 1), items::BLOCK_DELAY);
            }
        }
        self.refresh_mob(id);
    }

    /// `MushroomCow.shear` → `convertTo(COW)`: имя, постоянство, `NoAI`,
    /// возраст и эффекты переходят, старый лут не выпадает.
    pub(super) fn mooshroom_to_cow(&self, id: i32) {
        let Some(old) = self.sim().mobs.lock().unwrap().remove(&id) else {
            return;
        };
        let old = old.mob;
        self.hub.remove_tracked(&[id]);
        self.spawn_mob_final(
            Species::Cow,
            old.pos,
            old.yaw,
            old.age < 0,
            Some("CONVERSION"),
            false,
            |m| copy_conversion(&old, m),
        );
    }

    /// `Bogged.shear`: два гриба (бурый или красный каждый), звук стрижки.
    pub(super) fn shear_bogged(&self, id: i32, pos: [f64; 3], source: i32) {
        self.play_entity_sound(id, "minecraft:entity.bogged.shear", source, 1.0, 1.0);
        for _ in 0..2 {
            let name = if rand::random::<bool>() {
                "minecraft:brown_mushroom"
            } else {
                "minecraft:red_mushroom"
            };
            if let Some(item) = self.item_id(name) {
                let height = Species::Bogged.size().1;
                self.spill([pos[0], pos[1] + height, pos[2]], Stack::new(item, 1));
            }
        }
        self.refresh_mob(id);
    }

    /// Архетип тела серного куба и пакет слота `body`.
    pub(super) fn sulfur_bucket_stack(&self, m: &mb::Mob) -> Option<Stack> {
        let mut stack = self.bucket_stack(m, "minecraft:sulfur_cube_bucket")?;
        if let Some(body) = m.body_armor {
            let mut extra = (*chunkwake_protocol::components::get(stack.extra)).clone();
            extra.sulfur_content = Some(Stack { count: 1, ..body });
            stack.extra = chunkwake_protocol::components::intern(extra);
        }
        Some(stack)
    }

    pub(super) fn sulfur_bucket_load(&self, extra_id: u32) -> mb::sulfur::BucketLoad {
        let extra = chunkwake_protocol::components::get(extra_id);
        let tag = extra
            .bucket_entity
            .as_deref()
            .and_then(crate::stack_nbt::net_to_compound);
        let age = tag
            .as_ref()
            .and_then(|c| c.get("age"))
            .and_then(Tag::as_i64)
            .unwrap_or(0) as i32;
        let age_locked = tag
            .as_ref()
            .and_then(|c| c.get("age_locked"))
            .and_then(Tag::as_i64)
            .unwrap_or(0)
            != 0;
        let body = extra.sulfur_content;
        let body_name = body.map(|s| self.item_name(s.item).to_owned());
        mb::sulfur::BucketLoad {
            age,
            age_locked,
            body,
            body_name,
        }
    }

    /// Вылить `sulfur_cube_bucket`: куб с возрастом и предметом тела.
    pub(crate) fn spawn_sulfur_from_bucket(
        &self,
        pos: [f64; 3],
        yaw: f32,
        st: Stack,
    ) -> Option<i32> {
        let load = self.sulfur_bucket_load(st.extra);
        let mut nbt = self.item_entity_nbt(st, Species::SulfurCube.name());
        let extra = chunkwake_protocol::components::get(st.extra);
        let kept = extra.bucket_entity.as_deref();
        nbt.extend(
            kept.and_then(crate::stack_nbt::net_to_compound)
                .unwrap_or_default(),
        );
        let tags = self.survival.item_tags.clone();
        let dir = self.survival.data_dir.clone();
        self.spawn_mob_with(
            Species::SulfurCube,
            pos,
            yaw,
            false,
            Some("BUCKET"),
            move |m| {
                let arches = mb::sulfur::ensure_archetypes(&dir);
                mb::sulfur::apply_bucket(m, &load, &tags, arches);
                self.apply_mob_nbt(m, &nbt);
            },
        )
    }

    pub(in crate::play) fn sulfur_refresh(&self, m: &mut mb::Mob, item: Option<&str>) {
        let list = mb::sulfur::ensure_archetypes(&self.survival.data_dir);
        mb::sulfur::refresh_equipment(m, item, &self.survival.item_tags, list);
    }

    pub(super) fn sulfur_sync_body(&self, id: i32) {
        let armor = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .and_then(|e| e.mob.body_armor);
        self.hub.send_about(
            id,
            play::set_equipment(self.ids.set_equipment, id, &[(6, armor)]),
        );
        self.refresh_mob(id);
    }
}
