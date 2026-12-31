//! Добыча с мобов.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `LivingEntity.lastHurtByPlayer`: удар игрока (или его волка) засчитывается
    /// ещё 100 тиков, даже если добили падение, огонь или другой моб.
    pub(in crate::play) fn kill_credit(&self, e: &MobEntry) -> Option<(Uuid, i32)> {
        e.killer.or_else(|| {
            let (who, _) = e.mob.last_hurt_by?;
            let is_player = |u: u128| {
                self.hub
                    .players
                    .lock()
                    .unwrap()
                    .contains_key(&Uuid::from_u128(u))
            };
            if is_player(who) {
                return Some((Uuid::from_u128(who), -1));
            }
            let owner = {
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.values()
                    .find(|o| o.mob.uuid == who)
                    .filter(|o| o.mob.species == Species::Wolf && o.mob.tamed)
                    .and_then(|o| o.mob.owner)?
            };
            is_player(owner).then(|| (Uuid::from_u128(owner), -1))
        })
    }

    /// Добыча и опыт (`LivingEntity.dropAllDeathLoot`). `Some(здоровье)` —
    /// плагин отменил смерть.
    pub(in crate::play) fn mob_loot(&self, id: i32, e: &MobEntry) -> Option<f32> {
        // Моб умер в режиме размножения: его запись в `love_cause` больше
        // никому не нужна. ID не переиспользуются, без этого каждая смерть
        // оставляла в карте запись навсегда.
        self.love_cause.lock().unwrap().remove(&id);
        let m = &e.mob;
        self.piglins_rejoice(m.uuid, m.species == Species::Hoglin, m.pos);
        let killer = self.kill_credit(e);
        let killer_damage = match e.killer {
            Some(_) => e.killer_damage,
            None => Some("minecraft:generic"),
        };
        // `CopperGolem` antenna: `setGuaranteedDrop` — выпадает всегда.
        let drops_on = self.rule_flag("mob_drops");
        if let Some(antenna) = m.antenna.filter(|_| drops_on) {
            self.drop_item(m.pos, [0.0; 3], antenna, items::BLOCK_DELAY);
        }
        // `Raider.die`: из рейда выходят раньше всего остального.
        self.raid_death(id, m, killer.map(|(uuid, _)| uuid));
        let captain = m.patrol_leader && m.equipment[5].as_ref().is_some_and(ominous_banner_stack);
        let raid = m.species.is_raider() && self.raid_near(m.pos);
        // Детёныши животных ничего не роняют; детёныш зомби — как взрослый.
        if let Some((uuid, _)) = killer {
            self.award_stat(uuid, "minecraft:killed", m.species.name(), 1);
            self.award_stat(uuid, "minecraft:custom", "minecraft:mob_kills", 1);
            let killer_pos = self.live.lock().unwrap().get(&uuid).map(|l| l.pos);
            self.advancement_player_killed_entity(
                uuid,
                m.species.name(),
                m.pos,
                killer_pos,
                killer_damage,
                m.equipment[5].as_ref().is_some_and(ominous_banner_stack),
            );
        }
        // `shouldDropLoot`/`shouldDropExperience`: событие смерти приходит и
        // для детёныша, но с пустым списком.
        let barren = m.is_baby() && m.species.is_animal();
        let weapon = killer.and_then(|(_, slot)| (slot >= 0).then_some(slot));
        let held: Slot = killer.and_then(|(uuid, _)| {
            let live = self.live.lock().unwrap();
            let l = live.get(&uuid)?;
            weapon.and_then(|s| l.slots[s as usize])
        });
        let level = |n: &str| {
            held.map_or(0, |s| {
                chunkwake_protocol::components::stack_level(s.extra, n)
            })
        };
        let tool = held.map(|s| self.item_name(s.item));
        let color = SHEEP_COLORS[m.color as usize % 16];
        let sheared = m.sheared;
        let on_fire = e.environment.burning > 0;
        let size = m.cube_size;
        // `DamageSource` последнего удара: лягушке слизни отдают жабий свет.
        let blow = m.killing.unwrap_or_default();
        let (source, frog) = blow.attacker.map_or((None, None), |by| {
            let mobs = self.sim().mobs.lock().unwrap();
            let foe = mobs.values().map(|e| &e.mob).find(|m| m.uuid == by);
            foe.map_or((Some("minecraft:player"), None), |m| {
                let frog = (m.species == Species::Frog)
                    .then(|| format!("minecraft:{}", mb::frog_variant_name(m.frog_variant)));
                (Some(m.species.name()), frog)
            })
        });
        let direct = blow.direct.map(|d| d.1).or(source);
        let damage_tags = &self.survival.damage_tags;
        let props = move |k: &str| match k {
            "source" => source.map(str::to_owned),
            "source:minecraft:frog/variant" => frog.clone(),
            "direct" => direct.map(str::to_owned),
            "color" => Some(color.to_owned()),
            "sheared" => Some(sheared.to_string()),
            "on_fire" => Some(on_fire.to_string()),
            "size" => Some(size.to_string()),
            "captain" => Some(captain.to_string()),
            "raid" => Some(raid.to_string()),
            _ => {
                let set = damage_tags.get(k.strip_prefix("damage:")?);
                Some(set.is_some_and(|s| s.contains(blow.kind)).to_string())
            }
        };
        let smelt = |name: &str| {
            let item = self.item_id(name)?;
            let c = self.cook_recipe(0, &Stack::new(item, 1))?;
            Some(self.item_name(c.result.item).to_owned())
        };
        let no_prop = |_: &str| None;
        let origin = m.pos.map(|v| v.floor() as i32);
        let ctx = crate::loot::Ctx {
            prop: &no_prop,
            table: m.loot_table.as_deref().unwrap_or(m.species.loot()),
            block: "",
            tool,
            level: &level,
            entity: Some(&props),
            killed_by_player: killer.is_some(),
            smelt: &smelt,
            tagged: &|_| false,
            location: &|c| super::super::commands::loot_eval::location_holds(self, origin, c),
        };
        // `shouldDropLoot`: при `mob_drops false` нет ни добычи, ни опыта,
        // а содержимое вьюков (`dropEquipment`) падает всегда.
        let mut drops: Vec<Stack> = (!barren && drops_on)
            .then(|| self.roll_with_modifiers(&ctx, None, None, &mut rand::thread_rng()))
            .into_iter()
            .flatten()
            .flat_map(|drop| self.drop_stacks(&drop, Some(origin)))
            .collect();
        let mut xp = if killer.is_some() && !barren && drops_on {
            m.xp_reward(&mut rand::random)
        } else {
            0
        };
        // `Mob.dropCustomDeathLoot`: экипировка по `drop_chances` (с бонусом
        // Добычи 0.01 за уровень); без убийцы — только «сохраняемые» (> 1).
        let killed_by_player = killer.is_some();
        let looting = level("minecraft:looting");
        for (slot, _) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
            // Своё снаряжение роняет `Mob`; манекен — нет.
            let Some(stack) = m.item(slot).filter(|_| m.mannequin.is_none()) else {
                continue;
            };
            // `Allay.dropEquipment`: ноша падает целиком и всегда.
            if m.species == Species::Allay && slot == 0 {
                if !self.vanishes(&stack) {
                    drops.push(stack);
                }
                continue;
            }
            let mut chance = m.drop_chance(slot);
            if !drops_on || chance == 0.0 || self.vanishes(&stack) {
                continue;
            }
            let preserve = chance > 1.0;
            if !killed_by_player && !preserve {
                continue;
            }
            chance += 0.01 * looting as f32;
            if rand::random::<f32>() >= chance {
                continue;
            }
            let mut stack = stack;
            if !preserve {
                let max_damage = self
                    .survival
                    .items
                    .get(stack.item as usize)
                    .map_or(0, |i| i.max_damage);
                if max_damage > 0 {
                    let span = (max_damage - 3).max(1) as u32;
                    let inner = rand::random::<u32>() % span;
                    let back = rand::random::<u32>() % (1 + inner);
                    stack.damage = max_damage - back as i32;
                }
            }
            drops.push(stack);
        }
        if drops_on {
            drops.extend(self.enderman_block_loot(m));
        }
        // `AbstractChestedHorse.dropEquipment`: сундук выпадает вместе с ослом/мулом.
        if matches!(
            m.species,
            Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
        ) && m.chested
            && let Some(chest) = self.item_id("minecraft:chest")
        {
            drops.push(Stack::new(chest, 1));
            // `AbstractHorse.dropEquipment`: всё содержимое инвентаря.
            drops.extend(m.chest_items.iter().flatten().copied());
        }
        // `Piglin.dropCustomDeathLoot`: инвентарь.
        if m.species == Species::Piglin {
            drops.extend(m.chest_items.iter().flatten().copied());
        }
        // `AbstractHorse.dropEquipment`: седло и броня лежат в инвентаре
        // и выпадают всегда.
        if crate::mobs::mount_can_equip_saddle(m.species)
            && m.horse_saddle
            && let Some(saddle) = self.item_id("minecraft:saddle")
        {
            drops.push(Stack::new(saddle, 1));
        }
        if crate::mobs::mount_supports_body_armor(m.species)
            && let Some(armor) = m.body_armor
        {
            drops.push(armor);
        }
        // `WitherBoss.dropCustomDeathLoot`: звезда падает мимо таблицы.
        let star = (m.species == Species::Wither && drops_on)
            .then(|| self.item_id("minecraft:nether_star"))
            .flatten();
        drops.extend(star.map(|id| Stack::new(id, 1)));
        // `Creeper.killedEntity`: заряженный крипер выбивает голову первого
        // убитого вида из `charged_creeper/*`, если включён `mob_drops`.
        if e.charged_creeper_kill
            && drops_on
            && let Some(head) = mb::charged_creeper_head(m.species)
            && let Some(item) = self.item_id(head)
        {
            drops.push(Stack::new(item, 1));
        }
        // `EntityDeathEvent`: плагин меняет дроп и опыт.
        if let Some(reply) = self.sync_event(Event::MobDeath, || {
            let mut arg = format!(
                "{} {} {} {} {xp} {}",
                entity_events::mob_token(id, m.species),
                m.pos[0],
                m.pos[1],
                m.pos[2],
                killer.map_or_else(|| "-".to_owned(), |(u, _)| u.to_string()),
            );
            for s in &drops {
                arg.push('\n');
                arg.push_str(&crate::stack_nbt::to_line(*s, self.item_name(s.item)));
            }
            arg
        }) && !reply.trim().is_empty()
        {
            if let Some(health) = reply.strip_prefix("c ") {
                return Some(health.trim().parse().unwrap_or(1.0));
            }
            let mut lines = reply.lines();
            xp = lines
                .next()
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(xp);
            drops = live::parse_stacks(lines, |n| self.item_id(n));
        }
        for stack in drops {
            let vel = items::pop_velocity(rand::random(), rand::random());
            // `Entity.spawnAtLocation`: у ног, без подъёма.
            let item = self.drop_item(m.pos, vel, stack, items::BLOCK_DELAY);
            // `ItemEntity.setExtendedLifetime`: звезда лежит вдвое дольше.
            if star == Some(stack.item)
                && let Some(d) = self.sim().dropped.lock().unwrap().get_mut(&item)
            {
                d.age = -6000i32 as u32;
            }
        }
        if xp > 0 {
            self.spawn_orbs_with(
                m.pos,
                xp,
                crate::orbs::REASON_ENTITY_DEATH,
                Some(Uuid::from_u128(m.uuid)),
                killer.map(|(uuid, _)| uuid),
            );
        }
        if barren {
            return None;
        }
        // `SculkCatalystBlockEntity`: смерть моба рядом со скалк-катализатором.
        let charge = m.xp_reward(&mut rand::random).max(1);
        self.sculk_catalyst_death(m.pos, charge);
        None
    }

    /// `Creeper.readAdditionalSaveData`: только `powered`, `Fuse`,
    /// `ExplosionRadius` и `ignited`; отсутствующие ключи не сбрасывают поля
    /// (`/data merge`).
    pub(super) fn creeper_from_nbt(m: &mut Mob, c: &Compound) {
        if let Some(Tag::Byte(b)) = c.get("powered") {
            m.powered = *b != 0;
        }
        if let Some(Tag::Short(f)) = c.get("Fuse") {
            m.max_swell = i32::from(*f);
        }
        if let Some(Tag::Byte(r)) = c.get("ExplosionRadius") {
            m.explosion_radius = i32::from(*r);
        }
        if let Some(Tag::Byte(b)) = c.get("ignited") {
            m.ignited = *b != 0;
        }
    }
}
