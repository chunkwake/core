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
        let killer = self.kill_credit(e);
        let killer_damage = match e.killer {
            Some(_) => e.killer_damage,
            None => Some("minecraft:generic"),
        };
        // `CopperGolem` antenna: `setGuaranteedDrop` — выпадает всегда.
        let drops_on = self.vars.flag("mob_drops");
        if let Some(antenna) = m.antenna.filter(|_| drops_on) {
            self.drop_item(m.pos, [0.0; 3], antenna, items::BLOCK_DELAY);
        }
        // `WitherBoss.die`: взрыв силой 7 (`ExplosionInteraction.MOB`).
        if m.species == Species::Wither {
            let token = self.blast_token(|| entity_events::mob_token(id, Species::Wither));
            if let Some((power, fire)) = self.prime_explosion(&token, 7.0, false) {
                entity_events::as_exploder(token, fire, || {
                    self.explode_mob(
                        [m.pos[0], m.pos[1] + m.size().1 / 2.0, m.pos[2]],
                        power,
                        "minecraft:wither",
                    );
                });
            }
        }
        // Детёныши животных ничего не роняют; детёныш зомби — как взрослый.
        if let Some((uuid, _)) = killer {
            // Убийство капитана рейда (`Raider.isCaptain`): Bad Omen I на
            // 100 минут, затем у деревни он станет Raid Omen.
            if m.raid_leader
                && let Some(&bad_omen) = self.survival.effects.get("minecraft:bad_omen")
            {
                self.push_control(
                    uuid,
                    Control::Effect {
                        effect: survival::Effect::plain(bad_omen, 0, 120_000),
                        force: false,
                        command: false,
                    },
                );
            }
            // `Raider.die` → `Raid.addHeroOfTheVillage`.
            self.raid_hero(uuid, m.uuid);
            self.award_stat(uuid, "minecraft:killed", m.species.name(), 1);
            self.award_stat(uuid, "minecraft:custom", "minecraft:mob_kills", 1);
            let killer_pos = self.live.lock().unwrap().get(&uuid).map(|l| l.pos);
            self.advancement_player_killed_entity(
                uuid,
                m.species.name(),
                m.pos,
                killer_pos,
                killer_damage,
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
        let props = move |k: &str| match k {
            "color" => Some(color.to_owned()),
            "sheared" => Some(sheared.to_string()),
            "on_fire" => Some(on_fire.to_string()),
            "size" => Some(size.to_string()),
            _ => None,
        };
        let smelt = |name: &str| {
            let item = self.item_id(name)?;
            let c = self.cook_recipe(0, &Stack::new(item, 1))?;
            Some(self.item_name(c.result.item).to_owned())
        };
        let no_prop = |_: &str| None;
        let ctx = crate::loot::Ctx {
            prop: &no_prop,
            table: m.species.loot(),
            block: "",
            tool,
            level: &level,
            entity: Some(&props),
            killed_by_player: killer.is_some(),
            smelt: &smelt,
        };
        let center = [m.pos[0], m.pos[1] + m.size().1 / 2.0, m.pos[2]];
        let origin = m.pos.map(|v| v.floor() as i32);
        // `shouldDropLoot`: при `mob_drops false` нет ни добычи, ни опыта,
        // а содержимое вьюков (`dropEquipment`) падает всегда.
        let mut drops: Vec<Stack> = (!barren && drops_on)
            .then(|| crate::loot::roll(&self.survival.loot, &ctx, &mut rand::thread_rng()))
            .into_iter()
            .flatten()
            .filter_map(|drop| {
                let item = self.item_id(&drop.name)?;
                let extra = self.loot_extra(&drop, Some(origin))?;
                let mut stack = Stack::new(item, drop.count.min(self.max_stack(item).max(1)));
                stack.extra = extra;
                Some(stack)
            })
            .collect();
        let mut xp = if killer.is_some() && !barren && drops_on {
            m.xp(rand::random())
        } else {
            0
        };
        // `Mob.dropCustomDeathLoot`: экипировка по `drop_chances` (с бонусом
        // Добычи 0.01 за уровень); без убийцы — только «сохраняемые» (> 1).
        let killed_by_player = killer.is_some();
        let looting = level("minecraft:looting");
        for (slot, _) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
            let Some(stack) = m.item(slot) else { continue };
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
            self.drop_item(center, vel, stack, items::BLOCK_DELAY);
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
        let charge = m.xp(rand::random()).max(1);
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
