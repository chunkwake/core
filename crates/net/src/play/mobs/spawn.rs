//! Появление моба: экипировка, наездники, `finalizeSpawn`.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `Mob.populateDefaultEquipmentSlots` + `Zombie`/`AbstractSkeleton`:
    /// броня по `special_multiplier`, оружие с шансом от сложности. Затем
    /// `populateDefaultEquipmentEnchantments`: чары из `mob_spawn_equipment`.
    pub(super) fn populate_equipment(&self, m: &mut Mob) {
        let difficulty = self.difficulty().id();
        let special = self.special_multiplier();
        let mut rng = || rand::random::<f32>();
        let mut gear = mb::random_equipment(m.species, difficulty, special, &mut rng);
        match m.species {
            // `Pillager.populateDefaultEquipmentSlots`: арбалет.
            Species::Pillager => gear.push((0, "minecraft:crossbow")),
            // `Illusioner.finalizeSpawn`: лук в главной руке.
            Species::Illusioner => gear.push((0, "minecraft:bow")),
            // `Vindicator.populateDefaultEquipmentSlots`: железный топор.
            Species::Vindicator => gear.push((0, "minecraft:iron_axe")),
            // `Piglin.finalizeSpawn`/`populateDefaultEquipmentSlots`: взрослому
            // арбалет (½) или золотое копьё (1/10 остального) / меч, и каждая
            // золотая броня с шансом 0.1.
            Species::Piglin if !m.is_baby() => {
                let weapon = if rng() < 0.5 {
                    "minecraft:crossbow"
                } else if (rng() * 10.0) as u32 == 0 {
                    "minecraft:golden_spear"
                } else {
                    "minecraft:golden_sword"
                };
                gear.push((0, weapon));
                for (slot, name) in [
                    (5, "minecraft:golden_helmet"),
                    (4, "minecraft:golden_chestplate"),
                    (3, "minecraft:golden_leggings"),
                    (2, "minecraft:golden_boots"),
                ] {
                    if rng() < 0.1 {
                        gear.push((slot, name));
                    }
                }
            }
            _ => {}
        }
        for (slot, name) in gear {
            if slot >= 2 && m.item(slot).is_some() {
                continue;
            }
            if let Some(item) = self.item_id(name) {
                m.set_item(slot, Some(Stack::new(item, 1)));
            }
        }
        // `populateDefaultEquipmentEnchantments` зовут не все.
        if matches!(
            m.species,
            Species::Illusioner | Species::Fox | Species::PiglinBrute | Species::WitherSkeleton
        ) {
            return;
        }
        // `Mob.enchantSpawnedEquipment`: оружие — `0.25 × special`, броня —
        // `0.5 × special`; стоимость `EnchantmentsByCostWithDifficulty`
        // (`min_cost 5`, `max_cost_span 17`) и чары тега
        // `#minecraft:on_mob_spawn_equipment`.
        let mut r = crate::enchanting::JavaRandom::new(rand::random::<i64>());
        let span = (special * 17.0) as i32;
        for (slot, chance) in [(0usize, 0.25f32), (2, 0.5), (3, 0.5), (4, 0.5), (5, 0.5)] {
            let Some(stack) = m.item(slot) else { continue };
            if r.next_float() >= chance * special {
                continue;
            }
            let cost = 5 + r.below(span + 1);
            let list = crate::enchanting::mob_spawn_enchantments(
                &self.survival.enchanting,
                self.item_name(stack.item),
                cost,
                &mut r,
            );
            if list.is_empty() {
                continue;
            }
            let mut extra = (*chunkwake_protocol::components::get(stack.extra)).clone();
            extra.enchantments = list;
            m.set_item(
                slot,
                Some(Stack {
                    extra: chunkwake_protocol::components::intern(extra),
                    ..stack
                }),
            );
        }
    }

    /// `getCurrentDifficultyAt(pos).getSpecialMultiplier()`.
    pub(super) fn special_multiplier(&self) -> f32 {
        mb::cube::special_multiplier(self.difficulty().id(), self.day_time())
    }

    /// Случайное из `finalizeSpawn`, что не требует места в мире: прибавки к
    /// атрибутам, «левша», возраст, вариант, подбор предметов.
    fn finalize_common(&self, m: &mut Mob, reason: Option<&str>) {
        use rand::Rng;
        let mut r = rand::thread_rng();
        let special = self.special_multiplier();
        // `Mob.finalizeSpawn`: `triangle(0, 0.11485)`. Кристалл и манекен — не
        // `Mob`. `CaveSpider.finalizeSpawn` родителя не зовёт.
        if !matches!(
            m.species,
            Species::EndCrystal | Species::CaveSpider | Species::Mannequin
        ) {
            m.follow_bonus = 0.114_850_000_000_000_01 * (r.r#gen::<f64>() - r.r#gen::<f64>());
            m.left_handed = r.r#gen::<f32>() < 0.05;
        }
        let tag = |name: &str| self.spawn_biome_tag(m.pos, name);
        match m.species {
            Species::Hoglin | Species::Zoglin if r.r#gen::<f32>() < 0.2 => m.age = mb::BABY_AGE,
            Species::Piglin if reason != Some("STRUCTURE") && r.r#gen::<f32>() < 0.2 => {
                m.age = mb::BABY_AGE;
            }
            Species::Rabbit => {
                m.rabbit_variant = mb::rabbit_variant_for_spawn(
                    r.gen_range(0..100),
                    tag("minecraft:spawns_white_rabbits"),
                    tag("minecraft:spawns_gold_rabbits"),
                );
            }
            // `Fox.Variant.byBiome`.
            Species::Fox => {
                m.fox_variant = if tag("minecraft:spawns_snow_foxes") {
                    mb::FOX_SNOW
                } else {
                    mb::FOX_RED
                };
            }
            // `ZombieHorse.randomizeAttributes`.
            Species::ZombieHorse => {
                let mut three = || r.r#gen::<f64>() + r.r#gen::<f64>() + r.r#gen::<f64>();
                m.horse_jump = 0.5 + three() / 15.0;
                m.horse_speed = (9.0 + three()) / f64::from(42.16f32);
            }
            // `Axolotl`: четыре обычных цвета; из ведра цвет хранит ведро.
            Species::Axolotl if reason != Some("BUCKET") => {
                m.axolotl_variant = r.gen_range(0..4);
            }
            Species::Salmon => m.salmon_size = mb::salmon_size_for_spawn(r.gen_range(0..95)),
            Species::Turtle => m.turtle_home = Some(m.pos.map(|v| v.floor() as i32)),
            // `/summon` читает `BatFlags` из пустого NBT: мышь не висит.
            Species::Bat if reason == Some("COMMAND") => m.bat_resting = false,
            // `initializeZombieVillagerData`: любая профессия реестра;
            // `finalizeVillagerType`: вид по биому.
            Species::ZombieVillager if m.villager_profession == "minecraft:none" => {
                m.villager_kind = self.villager_type_at(m.pos).into();
                let all = &self.survival.villager_professions;
                if let Some(name) = all.keys().nth(r.gen_range(0..all.len().max(1))) {
                    m.villager_profession.clone_from(name);
                }
            }
            s if s.is_skeleton_like() => {
                m.can_pick_up_loot = r.r#gen::<f32>() < 0.55 * special;
            }
            _ => {}
        }
        if !m.species.is_zombie_like() {
            return;
        }
        // `Zombie.handleAttributes`.
        // `randomizeReinforcementsChance`: свинозомби подмогу так не зовёт.
        if m.species == Species::ZombifiedPiglin {
            m.edit_attr("minecraft:spawn_reinforcements", |s| s.base = Some(0.0));
        } else {
            m.reinforcement_chance = r.r#gen::<f64>() * f64::from(0.1f32);
        }
        m.knock_bonus = r.r#gen::<f64>() * f64::from(0.05f32);
        let far = r.r#gen::<f64>() * 1.5 * f64::from(special);
        let modifier = |id: &str, amount: f64, op: i32| crate::attributes::AttrMod {
            id: id.into(),
            amount,
            op,
            transient: false,
        };
        if far > 1.0 {
            let bonus = modifier("minecraft:zombie_random_spawn_bonus", far, 2);
            m.edit_attr("minecraft:follow_range", |s| s.modifiers.push(bonus));
        }
        if r.r#gen::<f32>() < special * 0.05 {
            const LEADER: &str = "minecraft:leader_zombie_bonus";
            let more = modifier(LEADER, r.r#gen::<f64>() * 0.25 + 0.5, 0);
            m.edit_attr("minecraft:spawn_reinforcements", |s| s.modifiers.push(more));
            let health = modifier(LEADER, r.r#gen::<f64>() * 3.0 + 1.0, 2);
            m.edit_attr("minecraft:max_health", |s| s.modifiers.push(health));
            m.health = m.max_health();
            m.can_break_doors = true;
        }
    }

    /// Новый моб в мире; возвращает ID сущности. `reason` — причина для
    /// `CreatureSpawnEvent` (`None` — без события: спавн по запросу плагина).
    pub(crate) fn spawn_mob(
        &self,
        species: Species,
        pos: [f64; 3],
        yaw: f32,
        baby: bool,
        reason: Option<&str>,
    ) -> Option<i32> {
        self.spawn_mob_with(species, pos, yaw, baby, reason, |_| {})
    }

    /// [`Self::spawn_mob`] с правкой моба до рассылки (`setup`: размер детей
    /// слизня, имя и постоянство от родителя) и `finalizeSpawn`.
    pub(crate) fn spawn_mob_with(
        &self,
        species: Species,
        pos: [f64; 3],
        yaw: f32,
        baby: bool,
        reason: Option<&str>,
        setup: impl FnOnce(&mut Mob),
    ) -> Option<i32> {
        self.spawn_mob_final(species, pos, yaw, baby, reason, true, setup)
    }

    /// `/summon <entity> <pos> <nbt>`: в ванили с NBT `finalize = false`,
    /// поэтому случайного снаряжения нет — только то, что в NBT.
    pub(crate) fn spawn_mob_nbt(
        &self,
        species: Species,
        pos: [f64; 3],
        yaw: f32,
        nbt: &Compound,
    ) -> Option<i32> {
        self.spawn_mob_final_saved(
            species,
            pos,
            yaw,
            false,
            Some("COMMAND"),
            false,
            Some(nbt),
            |m| {
                self.apply_mob_nbt(m, nbt);
            },
        )
    }

    /// `Zombie.finalizeSpawn` -> `Chicken`-наездник (`setChickenJockey`).
    /// Отдельный не-обобщённый метод: вызов `spawn_mob_with` из обобщённого
    /// `spawn_mob_final` иначе рекурсивно разворачивает замыкания на этапе
    /// компиляции.
    pub(super) fn spawn_chicken_jockey(&self, pos: [f64; 3], yaw: f32) -> Option<i32> {
        let setup: fn(&mut Mob) = |c| c.chicken_jockey = true;
        self.spawn_mob_final(
            Species::Chicken,
            pos,
            yaw,
            false,
            Some("JOCKEY"),
            true,
            setup,
        )
    }

    /// `EntityType.loadEntityRecursive`: пассажир из NBT. Отдельный
    /// метод разрывает рекурсивную мономорфизацию `spawn_mob_final_saved`.
    pub(super) fn spawn_saved_rider(
        &self,
        kind: Species,
        pos: [f64; 3],
        yaw: f32,
        reason: Option<&str>,
        tag: &Compound,
    ) -> Option<i32> {
        self.spawn_mob_final_saved(kind, pos, yaw, false, reason, false, Some(tag), |m| {
            self.apply_mob_nbt(m, tag);
        })
    }

    /// `ServerPlayer.respawnEntityOnShoulder`: `setOwner(player)` и место у головы.
    pub(in crate::play) fn spawn_shoulder_mob(
        &self,
        kind: Species,
        pos: [f64; 3],
        owner: Uuid,
        tag: &Compound,
    ) -> Option<i32> {
        let reason = Some("SHOULDER_ENTITY");
        self.spawn_mob_final_saved(kind, pos, 0.0, false, reason, false, Some(tag), |m| {
            self.apply_mob_nbt(m, tag);
            m.owner = Some(owner.as_u128());
            m.pos = pos;
        })
    }

    pub(super) fn spawn_biome_tag(&self, pos: [f64; 3], tag: &str) -> bool {
        self.biome_name_at(pos.map(|v| v.floor() as i32))
            .is_some_and(|name| {
                self.survival
                    .biome_tags
                    .get(tag)
                    .is_some_and(|set| set.contains(name.as_str()))
            })
    }

    pub(super) fn finalize_zombie_nautilus(&self, m: &mut Mob, reason: Option<&str>) {
        m.persistent |= reason == Some("STRUCTURE");
        m.nautilus_warm =
            self.spawn_biome_tag(m.pos, "minecraft:spawns_coral_variant_zombie_nautilus");
        mb::nautilus_init_memories(m);
    }

    // `create(JOCKEY)` и `finalizeSpawn` имеют разные причины. Как и у
    // курицы, отдельный метод разрывает рекурсивную мономорфизацию.
    pub(super) fn spawn_nautilus_jockey_at(
        &self,
        pos: [f64; 3],
        yaw: f32,
        reason: Option<&str>,
    ) -> Option<i32> {
        self.spawn_mob_final(
            Species::ZombieNautilus,
            pos,
            yaw,
            false,
            Some("JOCKEY"),
            false,
            |mount| self.finalize_zombie_nautilus(mount, reason),
        )
    }

    /// `BaseSpawner`: `finalizeSpawn` — только если в NBT сущности один `id`,
    /// затем снаряжение из `equipment`.
    pub(crate) fn spawn_mob_spawner(
        &self,
        species: Species,
        pos: [f64; 3],
        nbt: &Compound,
        equipment: Vec<(usize, Stack, Option<f32>)>,
    ) -> Option<i32> {
        let finalize = nbt.len() == 1;
        self.spawn_mob_final_saved(
            species,
            pos,
            rand::random::<f32>() * 360.0,
            false,
            Some("SPAWNER"),
            finalize,
            (!finalize).then_some(nbt),
            |m| {
                if !finalize {
                    self.apply_mob_nbt(m, nbt);
                }
                for (slot, stack, chance) in equipment {
                    m.equipment[slot] = Some(stack);
                    if let Some(c) = chance {
                        m.drop_chances[slot] = c;
                    }
                }
            },
        )
    }

    /// `TrialSpawner.spawnMob`: как спавнер, но `finalizeSpawn` — только если
    /// в NBT сущности один `id`.
    pub(in crate::play) fn spawn_trial_entity(
        &self,
        species: Species,
        pos: [f64; 3],
        nbt: &Compound,
        setup: impl FnOnce(&mut Mob),
    ) -> Option<i32> {
        let finalize = nbt.len() == 1;
        self.spawn_mob_final_saved(
            species,
            pos,
            rand::random::<f32>() * 360.0,
            false,
            Some("TRIAL_SPAWNER"),
            finalize,
            (!finalize).then_some(nbt),
            |m| {
                if !finalize {
                    self.apply_mob_nbt(m, nbt);
                }
                setup(m);
            },
        )
    }

    /// Общий путь спавна: `finalize` включает `finalizeSpawn` (случайное
    /// снаряжение и размер слизня), `setup` правит моба из NBT.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn spawn_mob_final(
        &self,
        species: Species,
        pos: [f64; 3],
        yaw: f32,
        baby: bool,
        reason: Option<&str>,
        finalize: bool,
        setup: impl FnOnce(&mut Mob),
    ) -> Option<i32> {
        self.spawn_mob_final_saved(species, pos, yaw, baby, reason, finalize, None, setup)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn spawn_mob_final_saved(
        &self,
        species: Species,
        pos: [f64; 3],
        yaw: f32,
        baby: bool,
        reason: Option<&str>,
        finalize: bool,
        saved: Option<&Compound>,
        setup: impl FnOnce(&mut Mob),
    ) -> Option<i32> {
        if reason == Some("NATURAL")
            && self.entity_cancelled(crate::live::Event::PreCreatureSpawn, || {
                format!(
                    "{} {} {} {} NATURAL",
                    species.name().trim_start_matches("minecraft:"),
                    pos[0],
                    pos[1],
                    pos[2]
                )
            })
        {
            return None;
        }
        let id = self.new_mob_id(species);
        let mut m = Mob::new(species, pos, rand::random());
        (m.yaw, m.head_yaw) = (yaw, yaw);
        // `/summon` всегда проходит через чтение NBT: отметки злости нет.
        if reason == Some("COMMAND") {
            m.anger_end = -1;
        }
        // `Zombie.finalizeSpawn`: `setCanPickUpLoot` до выбора детёныша,
        // `ZombieGroupData` с `getSpawnAsBabyOdds` (5%). Для `NATURAL` группу
        // считает вызывающий (`NaturalSpawner` делит детёныша на всю группу).
        let zombie_finalize = finalize && species.is_zombie_like() && reason != Some("CONVERSION");
        let zombie_special = zombie_finalize.then(|| self.special_multiplier());
        let mut baby_now = baby;
        if zombie_finalize {
            if reason != Some("NATURAL") && zombie_spawn_baby(rand::random::<f32>()) {
                baby_now = true;
            }
            if let Some(special) = zombie_special {
                m.can_pick_up_loot = zombie_spawn_can_pick_up_loot(rand::random::<f32>(), special);
            }
        }
        if baby_now && !matches!(species, Species::ZombieNautilus | Species::CamelHusk) {
            m.age = mb::BABY_AGE;
        }
        if species == Species::Sheep {
            m.color = sheep_color(rand::random());
        }
        // `Slime.finalizeSpawn`: случайный размер 1, 2 или 4.
        if finalize && species.is_cube() {
            let special = self.special_multiplier();
            // `SulfurCube.setSpawnSize`: взрослый всегда 2, детёныш 1.
            let size = if species == Species::SulfurCube {
                2 - i32::from(m.is_baby())
            } else {
                mb::cube::spawn_size(rand::random(), rand::random(), special)
            };
            m.set_size(size, true);
        }
        if finalize {
            self.finalize_common(&mut m, reason);
        }
        // `Goat.finalizeSpawn`: 2% крикливых, каждый десятый взрослый — с одним
        // рогом.
        if finalize && species == Species::Goat {
            m.goat_screaming = rand::random::<f64>() < 0.02;
            if !m.is_baby() && rand::random::<f32>() < 0.1 {
                if rand::random::<bool>() {
                    m.goat_left_horn = false;
                } else {
                    m.goat_right_horn = false;
                }
            }
        }
        // `Panda.finalizeSpawn`: случайные основной и скрытый гены.
        if finalize && species == Species::Panda {
            m.panda_main_gene = mb::panda_random_gene(rand::random::<u8>());
            m.panda_hidden_gene = mb::panda_random_gene(rand::random::<u8>());
            m.health = m.health.min(m.max_health());
        }
        if finalize && species == Species::TropicalFish {
            m.tropical_variant = mb::tropical_for_spawn(rand::random(), rand::random()).0;
        }
        // `Cat.finalizeSpawn`: вариант по структуре/луне и случайный
        // звуковой вариант (`classic`/`royal`).
        if finalize && species == Species::Cat {
            let at = [
                pos[0].floor() as i32,
                pos[1].floor() as i32,
                pos[2].floor() as i32,
            ];
            let black_structure = self.structures_full_at_fn().is_some_and(|full| {
                full(at)
                    .iter()
                    .any(|name| name == "minecraft:swamp_hut" || name == "swamp_hut")
            });
            m.cat_variant = mb::cat_variant_for_spawn(
                rand::random(),
                mb::cat_moon_bright(self.day_time()),
                black_structure,
            );
            m.cat_sound_variant = mb::cat_random_sound_variant(rand::random());
        }
        // `Wolf.finalizeSpawn`: вариант по биому и случайный звуковой вариант.
        if finalize && species == Species::Wolf {
            let at = [
                pos[0].floor() as i32,
                pos[1].floor() as i32,
                pos[2].floor() as i32,
            ];
            let biome = self.biome_name_at(at);
            let tag = |name: &str| {
                biome.as_ref().is_some_and(|b| {
                    self.survival
                        .biome_tags
                        .get(name)
                        .is_some_and(|set| set.contains(b.as_str()))
                })
            };
            m.wolf_variant = mb::wolf_variant_for_spawn(
                biome.as_deref(),
                tag("minecraft:is_jungle"),
                tag("minecraft:is_savanna"),
                tag("minecraft:is_badlands"),
            );
            m.wolf_sound_variant = mb::wolf_random_sound_variant(rand::random());
        }
        // `Frog.finalizeSpawn`: вариант по биому.
        if finalize && species == Species::Frog {
            m.frog_variant = self.frog_variant_at(pos);
        }
        // `Parrot.finalizeSpawn`: случайный цвет 0..=4.
        if finalize && species == Species::Parrot {
            m.parrot_variant = mb::parrot_random_variant(rand::random());
        }
        // `Phantom.finalizeSpawn`: якорь на 5 блоков выше позиции, размер 0.
        if finalize && species == Species::Phantom {
            let b = m.pos.map(|v| v.floor() as i32);
            m.phantom_anchor = Some([b[0], b[1] + 5, b[2]]);
            m.set_phantom_size(0);
        }
        // `Cow`/`Pig`/`Chicken.finalizeSpawn`: вариант по тегам биома и
        // случайный звуковой вариант.
        if finalize && matches!(species, Species::Cow | Species::Pig | Species::Chicken) {
            let at = [
                pos[0].floor() as i32,
                pos[1].floor() as i32,
                pos[2].floor() as i32,
            ];
            let biome = self.biome_name_at(at);
            let tag = |name: &str| {
                biome.as_ref().is_some_and(|b| {
                    self.survival
                        .biome_tags
                        .get(name)
                        .is_some_and(|set| set.contains(b.as_str()))
                })
            };
            let variant = mb::farm_variant_for_biome(
                tag("minecraft:spawns_cold_variant_farm_animals"),
                tag("minecraft:spawns_warm_variant_farm_animals"),
            );
            match species {
                Species::Cow => {
                    m.cow_variant = variant;
                    m.cow_sound_variant = mb::cow_random_sound_variant(rand::random());
                }
                Species::Pig => {
                    m.pig_variant = variant;
                    m.pig_sound_variant = mb::pig_random_sound_variant(rand::random());
                }
                _ => {
                    m.chicken_variant = variant;
                    m.chicken_sound_variant = mb::chicken_random_sound_variant(rand::random());
                }
            }
        }
        // `Zombie.finalizeSpawn`: шанс ломать двери `specialMultiplier × 0.1`.
        if let Some(special) = zombie_special {
            m.can_break_doors |= zombie_spawn_can_break_doors(rand::random::<f32>(), special);
        }
        // Внеочередная экипировка мобов (`finalizeSpawn`): броня по сложности,
        // у зомби — случайное оружие, у скелета — лук.
        if finalize && reason != Some("CONVERSION") {
            self.populate_equipment(&mut m);
        }
        // `persistenceRequired` в ванили ставит не причина спавна, а отдельные
        // места: испытательный спавнер, конструкторы
        // древнего стража и медного голема, бирка, подбор предмета. Моб с яйца,
        // из `/summon`, спавнера и плагина вдали исчезает и идёт в лимит мобов.
        m.persistent = reason == Some("TRIAL_SPAWNER")
            // `/summon` читает моба из NBT, и флаг конструктора сбрасывается.
            || (matches!(species, Species::ElderGuardian | Species::CopperGolem)
                && reason != Some("COMMAND"));
        if reason == Some("BUCKET") {
            m.from_bucket = true;
        }
        if species == Species::SulfurCube && reason == Some("BUCKET") {
            m.sulfur.from_bucket = true;
        }
        // `PatrollingMonster.finalizeSpawn`: вне патруля, рейда и структуры
        // разбойник с шансом 6% становится капитаном; спавн `PATROL` ставит
        // `patrolling`. Капитан носит зловещее знамя (шанс дропа 2.0).
        if finalize && species.is_raider() {
            // `Raider.finalizeSpawn`: ведьма из обычного спавна в рейд не идёт.
            m.raider_can_join = species != Species::Witch || reason != Some("NATURAL");
            if !matches!(reason, Some("PATROL" | "RAID" | "STRUCTURE"))
                && mb::can_be_patrol_leader(species)
                && rand::random::<f32>() < 0.06
            {
                m.patrol_leader = true;
            }
            if reason == Some("PATROL") {
                m.patrolling = true;
            }
        }
        if finalize && species == Species::Nautilus {
            mb::nautilus_init_memories(&mut m);
        }
        if finalize && species == Species::ZombieNautilus {
            self.finalize_zombie_nautilus(&mut m, reason);
        }
        if finalize && species.is_camel() {
            m.camel_last_pose_tick = (self.game_time.load(Ordering::Relaxed) - 53).max(0);
        }
        // `EntityType.loadEntityRecursive`: с NBT моб читается целиком, как из
        // файла мира; `finalizeSpawn` поверх него не зовут.
        if let Some(tag) = saved.filter(|_| !finalize) {
            let mut full = tag.clone();
            full.insert("id".into(), Tag::String(species.name().to_owned()));
            full.insert("Pos".into(), Tag::List(pos.map(Tag::Double).to_vec()));
            if let Some(mut loaded) = mob_from_nbt_with_blocks(
                &full,
                &self.survival.effects,
                &self.survival.item_ids,
                &self.survival.block_defaults,
            ) {
                loaded.persistent |= reason == Some("TRIAL_SPAWNER");
                // Черепаха из `/summon` читается ещё до переноса на место.
                if species == Species::Turtle && !tag.contains_key("home_pos") {
                    loaded.turtle_home = Some([0; 3]);
                }
                if !tag.contains_key("Rotation") {
                    (loaded.yaw, loaded.head_yaw) = (yaw, yaw);
                }
                m = loaded;
            }
        }
        setup(&mut m);
        // `Zombie.finalizeSpawn`: детёныш-зомби с шансом 5% едет на курице
        // (`Chicken` + `setChickenJockey`, причина `JOCKEY`): сначала пробует
        // занять уже стоящую рядом курицу без наездников, иначе (при другой
        // проверке 5%) создаёт новую курицу и садится на неё.
        let mut jockey_vehicle: Option<(i32, bool)> = None;
        if zombie_finalize && m.is_baby() && !m.passenger {
            if chicken_jockey_existing_roll(rand::random::<f32>()) {
                let existing = {
                    let mobs = self.sim().mobs.lock().unwrap();
                    let occupied: std::collections::HashSet<i32> =
                        mobs.values().filter_map(|e| e.vehicle).collect();
                    let size = m.size();
                    mobs.iter()
                        .filter_map(|(&cid, e)| {
                            let c = &e.mob;
                            (c.species == Species::Chicken
                                && c.alive()
                                && e.vehicle.is_none()
                                && !occupied.contains(&cid)
                                && zombie_reaches_chicken(m.pos, size, c.pos, c.size()))
                            .then_some(cid)
                        })
                        .min()
                };
                if let Some(cid) = existing {
                    jockey_vehicle = Some((cid, true));
                }
            } else if chicken_jockey_new_roll(rand::random::<f32>())
                && let Some(cid) = self.spawn_chicken_jockey(m.pos, m.yaw)
            {
                jockey_vehicle = Some((cid, false));
            }
        }
        let (rider_pos, rider_yaw) = (m.pos, m.yaw);
        let nautilus_jockey = finalize
            && species == Species::Drowned
            && finalize_drowned(
                &mut m,
                reason,
                |name| self.item_id(name),
                rand::random,
                || self.spawn_biome_tag(rider_pos, FREQUENT_DROWNED),
            );
        // `Piglin.finalizeSpawn` -> `PiglinAi.initMemories`: ближайшая охота
        // на хоглина не раньше 30–120 секунд.
        if finalize && species == Species::Piglin {
            m.piglin_hunted_recently = 600 + rand::random::<u32>() % 1801;
        }
        // `Spider.finalizeSpawn`: на сложной сложности шанс
        // `0.1 × specialMultiplier` даёт один эффект навсегда.
        if finalize
            && species == Species::Spider
            && self.difficulty() == Difficulty::Hard
            && rand::random::<f32>() < 0.1 * self.special_multiplier()
            && let Some(effect) = self
                .survival
                .effects
                .get(spider_effect(rand::random()))
                .copied()
        {
            m.add_effect(crate::survival::Effect::plain(effect, 0, -1));
        }
        if finalize && m.patrol_leader && species.is_raider() && m.equipment[5].is_none() {
            m.equipment[5] = self.ominous_banner();
            m.drop_chances[5] = 2.0;
        }
        let mut packets = self.mob_packets(id, &m);
        let tracked = self.mob_tracked(id, &m);
        let mut entry = match saved {
            Some(tag) => MobEntry::saved(m, tag),
            None => MobEntry::new(m),
        };
        if let Some(reason) = reason {
            let reason = bukkit_reason(species, reason).unwrap_or("CHUNK_GEN");
            entry.spawn_reason = Some(reason.into());
        }
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            if saved.is_some_and(|tag| tag.contains_key("UUID"))
                && mobs.values().any(|e| e.mob.uuid == entry.mob.uuid)
            {
                return None;
            }
            mobs.insert(id, entry);
        }
        self.mark_work();
        let init = SPAWN_INIT.take();
        if init != 0 {
            self.sync_event(Event::SpawnInit, || {
                format!("{init} {id} {}", species.short())
            });
            // Плагин мог сменить облик: клиенту уходит уже настроенный моб.
            let mobs = self.sim().mobs.lock().unwrap();
            if let Some(e) = mobs.get(&id) {
                packets = self.mob_packets(id, &e.mob);
            }
        }
        // Моб уже в мире (плагин может спросить о нём), но клиентам — только после события.
        if let Some(reason) = reason.and_then(|r| bukkit_reason(species, r))
            && self
                .sync_event(Event::CreatureSpawn, || {
                    format!(
                        "{id} {} {} {} {} {reason}",
                        species.short(),
                        pos[0],
                        pos[1],
                        pos[2]
                    )
                })
                .is_some_and(|r| r.trim() == "c")
        {
            self.sim().mobs.lock().unwrap().remove(&id);
            return None;
        }
        if !self.sim().mobs.lock().unwrap().contains_key(&id) {
            return None;
        }
        if matches!(reason, Some("COMMAND" | "SPAWNER")) {
            self.emit_vibration(pos, "minecraft:entity_place");
        }
        // Три пакета спавна — одной рассылкой: одно сжатие и одно
        // пробуждение получателей вместо трёх.
        self.hub.spawn_tracked(tracked, packets);
        // Имя и свечение из `/summon` или от плагина в событии.
        if self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .is_some_and(|e| e.shared.is_some())
        {
            self.send_shared(id);
        }
        // После CreatureSpawn: отмена появления утопленника не оставит пустого маунта.
        if nautilus_jockey
            && let Some(mount) = self.spawn_nautilus_jockey_at(rider_pos, rider_yaw, reason)
        {
            jockey_vehicle = Some((mount, false));
        }
        // Курица-наездник: флаг `Chicken.setChickenJockey` (не синхронизируется,
        // только NBT/поведение) и посадка зомби (`startRiding`).
        if let Some((vehicle, is_existing)) = jockey_vehicle {
            {
                let mut mobs = self.sim().mobs.lock().unwrap();
                if is_existing && let Some(c) = mobs.get_mut(&vehicle) {
                    c.mob.chicken_jockey = true;
                }
                if let Some(z) = mobs.get_mut(&id) {
                    z.set_vehicle(Some(vehicle));
                }
            }
            self.hub.send_about(
                vehicle,
                play::set_passengers(self.ids.set_passengers, vehicle, &[id]),
            );
        }
        // `Spider.finalizeSpawn`: с шансом 1/100 сверху появляется скелет
        // (`EntitySpawnReason.JOCKEY`) и сразу садится на паука.
        if finalize
            && species == Species::Spider
            && spider_jockey(rand::random())
            && let Some(jockey) = self.spawn_mob(Species::Skeleton, pos, yaw, false, Some("JOCKEY"))
        {
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&jockey) {
                e.set_vehicle(Some(id));
            }
            self.hub.send_about(
                id,
                play::set_passengers(self.ids.set_passengers, id, &[jockey]),
            );
        }
        if finalize
            && let Some(rider) = self.spawn_finalized_rider(id, species, baby, pos, yaw, reason)
        {
            self.seat_riders(id, &[rider]);
        }
        if let Some(list) = saved
            .and_then(|tag| tag.get("Passengers"))
            .and_then(Tag::as_list)
        {
            let mut riders = Vec::new();
            let mut rest = Vec::new();
            for item in list {
                let Some(tag) = item.as_compound() else {
                    continue;
                };
                let kind = tag.get("id").and_then(Tag::as_str);
                let kind = kind.and_then(Species::from_name);
                if let Some(kind) = kind.filter(|_| riders.len() < mob_seats(species)) {
                    riders.extend(self.spawn_saved_rider(kind, pos, yaw, reason, tag));
                } else {
                    rest.push(item.clone());
                }
            }
            self.seat_riders(id, &riders);
            // Предметам, дисплеям и лишним мобам своих мест на мобе нет.
            if !rest.is_empty() {
                let mut c = Compound::from([("Passengers".into(), Tag::List(rest))]);
                c.insert("Pos".into(), Tag::List(pos.map(Tag::Double).to_vec()));
                self.board_summoned(id, &c);
            }
        }
        Some(id)
    }

    /// Наездник из `finalizeSpawn` страйдера и лошади-зомби. Отдельный метод
    /// разрывает рекурсивную мономорфизацию, как у курицы.
    fn spawn_finalized_rider(
        &self,
        mount: i32,
        species: Species,
        baby: bool,
        pos: [f64; 3],
        yaw: f32,
        reason: Option<&str>,
    ) -> Option<i32> {
        let armed = |kind: Species, baby: bool, item: &'static str| {
            let item = self.item_id(item).map(|id| Stack::new(id, 1));
            let setup: Box<dyn FnOnce(&mut Mob)> = Box::new(move |m| {
                m.equipment[0] = item;
                // Место под седоком занято: курица-наездник не нужна.
                m.passenger = true;
            });
            self.spawn_mob_with(kind, pos, yaw, baby, Some("JOCKEY"), setup)
        };
        match species {
            Species::ZombieHorse if reason == Some("NATURAL") => {
                armed(Species::Zombie, false, "minecraft:iron_spear")
            }
            Species::Strider if !baby => {
                if rand::random::<u32>().is_multiple_of(30) && self.rule_flag("spawn_monsters") {
                    if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&mount) {
                        e.mob.horse_saddle = true;
                    }
                    self.refresh_mob(mount);
                    return armed(
                        Species::ZombifiedPiglin,
                        false,
                        "minecraft:warped_fungus_on_a_stick",
                    );
                }
                rand::random::<u32>()
                    .is_multiple_of(10)
                    .then(|| {
                        let setup: fn(&mut Mob) = |_| {};
                        self.spawn_mob_with(Species::Strider, pos, yaw, true, Some("JOCKEY"), setup)
                    })
                    .flatten()
            }
            _ => None,
        }
    }

    pub(super) fn seat_riders(&self, mount: i32, riders: &[i32]) {
        let ids = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get(&mount) else { return };
            let seats = mob_seats(e.mob.species);
            let mut seat = e.players().count();
            for &id in riders {
                if seat >= seats {
                    break;
                }
                if let Some(r) = mobs.get_mut(&id)
                    && r.vehicle.is_none()
                    && r.mob.alive()
                {
                    r.set_vehicle(Some(mount));
                    r.vehicle_seat = seat as u8;
                    seat += 1;
                }
            }
            reseat(&mut mobs, mount)
        };
        if !ids.is_empty() {
            self.hub.send_about(
                mount,
                play::set_passengers(self.ids.set_passengers, mount, &ids),
            );
        }
    }
}

/// `CreatureSpawnEvent.SpawnReason` как его ставит Paper; `None` — события нет:
/// мобы генерации и структур попадают в чанк мимо `addFreshEntity`.
pub(super) fn bukkit_reason(species: Species, reason: &str) -> Option<&str> {
    use Species::*;
    Some(match reason {
        "STRUCTURE" | "CHUNK_GEN" => return None,
        "TRIGGERED" => match species {
            SnowGolem => "BUILD_SNOWMAN",
            IronGolem => "BUILD_IRONGOLEM",
            CopperGolem => "BUILD_COPPERGOLEM",
            Wither => "BUILD_WITHER",
            _ => "DEFAULT",
        },
        "CONVERSION" => match species {
            Drowned | Zombie => "DROWNED",
            ZombieVillager => "INFECTION",
            Stray | Frostbite => "FROZEN",
            ZombifiedPiglin | Zoglin => "PIGLIN_ZOMBIFIED",
            Frog => "METAMORPHOSIS",
            Cow => "SHEARED",
            _ => "DEFAULT",
        },
        "MOB_SUMMONED" => "VILLAGE_DEFENSE",
        "EVENT" => "NATURAL",
        "REINFORCEMENT" => "REINFORCEMENTS",
        "SILVERFISH_WAKE" => "SILVERFISH_BLOCK",
        same => same,
    })
}
