//! Действия раздатчика над сущностями: снаряжение, сундук, серный куб,
//! стрижка, щётка, стойка и яйцо призыва. Список действий предмета разбирает
//! [`crate::dispense`], сам выстрел — `dispensers.rs`.

use super::*;
use crate::dispense::Equip;

/// `new AABB(cell)` задевает моба.
fn in_cell(m: &Mob, cell: [i32; 3]) -> bool {
    let ((w, h), p) = (m.size(), m.pos);
    let lo = cell.map(f64::from);
    p[0] + w / 2.0 > lo[0]
        && p[0] - w / 2.0 < lo[0] + 1.0
        && p[2] + w / 2.0 > lo[2]
        && p[2] - w / 2.0 < lo[2] + 1.0
        && p[1] + h > lo[1]
        && p[1] < lo[1] + 1.0
}

/// Место слота в [`mb::EQUIPMENT_SLOTS`]; у `body` и `saddle` свои поля.
fn slot_index(slot: &str) -> Option<usize> {
    mb::EQUIPMENT_SLOTS
        .iter()
        .position(|(name, _)| *name == slot)
}

/// `LivingEntity.canEquipWithDispenser` без проверки предмета:
/// `canUseSlot`, пустой слот и `canDispenserEquipIntoSlot` вида.
pub(super) fn takes_from_dispenser(m: &Mob, slot: &str) -> bool {
    use Species::*;
    let (body, saddle) = (slot == "body", slot == "saddle");
    let grown = !m.is_baby();
    let camel = matches!(m.species, Camel | CamelHusk);
    let usable = match m.species {
        Donkey | Mule | Camel | CamelHusk if saddle => grown && (m.tamed || camel),
        HappyGhast | SulfurCube if body => grown,
        Nautilus | ZombieNautilus if body || saddle => grown && m.tamed,
        Pig | Strider if saddle => grown,
        _ => true,
    };
    let wanted = match m.species {
        Allay => false,
        Dolphin | Fox | Panda => slot == "mainhand",
        Horse | SkeletonHorse | ZombieHorse | Donkey | Mule | Llama | TraderLlama | Camel
        | CamelHusk => (body || saddle) && (m.tamed || camel) || m.can_pick_up_loot,
        HappyGhast | SulfurCube => body,
        Nautilus | ZombieNautilus => body || saddle || m.can_pick_up_loot,
        Pig | Strider => saddle || m.can_pick_up_loot,
        Pillager => true,
        _ => m.can_pick_up_loot,
    };
    let empty = match slot {
        "body" => m.body_armor.is_none(),
        "saddle" => !m.horse_saddle && m.antenna.is_none(),
        _ => slot_index(slot).is_some_and(|i| m.item(i).is_none()),
    };
    m.alive() && usable && wanted && empty
}

/// `getEquipSound` слота `SADDLE`: у каждого вида свой.
pub(super) fn saddle_sound(m: &Mob) -> &'static str {
    match m.species {
        Species::Pig => "minecraft:entity.pig.saddle",
        Species::Strider => "minecraft:entity.strider.saddle",
        Species::Camel => "minecraft:entity.camel.saddle",
        Species::CamelHusk => "minecraft:entity.camel_husk.saddle",
        Species::Nautilus | Species::ZombieNautilus if m.eye_in_water => {
            "minecraft:item.nautilus_saddle_underwater_equip"
        }
        Species::Nautilus | Species::ZombieNautilus => "minecraft:item.nautilus_saddle_equip",
        _ => "minecraft:entity.horse.saddle",
    }
}

/// `AbstractChestedHorse.getChestEquipSound`.
pub(super) fn chest_sound(species: Species) -> &'static str {
    match species {
        Species::Mule => "minecraft:entity.mule.chest",
        Species::Llama | Species::TraderLlama => "minecraft:entity.llama.chest",
        _ => "minecraft:entity.donkey.chest",
    }
}

/// `Entity.getSoundSource`.
fn voice(species: Species) -> i32 {
    if species.category() == mb::Category::Monster {
        crate::sounds::HOSTILE
    } else {
        crate::sounds::NEUTRAL
    }
}

/// Кого и как стрижёт раздатчик (`Shearable`).
enum Fleece {
    Sheep(u8),
    Bogged,
    Mooshroom,
    SnowGolem,
    Antenna,
    Cube,
}

#[own_unit]
impl PlayPlan {
    /// Мобы, чей бокс задевает клетку перед раздатчиком.
    fn mobs_in_cell(&self, cell: [i32; 3]) -> Vec<i32> {
        let mut out: Vec<i32> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| in_cell(&e.mob, cell))
            .map(|(&id, _)| id)
            .collect();
        out.sort_unstable();
        out
    }

    /// `ItemEntity` без толчка: скорость по умолчанию из конструктора.
    pub(super) fn spill(&self, at: [f64; 3], stack: Stack) {
        self.drop_item(
            at,
            items::pop_velocity(rand::random(), rand::random()),
            stack,
            items::BLOCK_DELAY,
        );
    }

    /// `Equippable` стопки: свой компонент или описание предмета.
    fn equippable(&self, st: Stack) -> Option<Equip> {
        use chunkwake_protocol::components as c;
        match &c::get(st.extra).equippable {
            Some(eq) => Some(Equip {
                slot: c::equipment_slot_name(eq.slot)?.to_owned(),
                allowed: eq.allowed.as_ref().map(|set| match set {
                    c::BlockSet::Tag(tag) => vec![format!("#{}", tag.trim_start_matches('#'))],
                    c::BlockSet::Blocks(list) => list.iter().map(|b| b.0.clone()).collect(),
                }),
                dispensable: eq.dispensable,
            }),
            None => self
                .survival
                .dispense
                .equip(self.item_name(st.item))
                .cloned(),
        }
    }

    /// `Equippable.canBeEquippedBy`.
    fn equips(&self, eq: &Equip, kind: &str) -> bool {
        let Some(allowed) = &eq.allowed else {
            return true;
        };
        allowed.iter().any(|want| match want.strip_prefix('#') {
            Some(tag) => {
                let tag = if tag.contains(':') {
                    tag.to_owned()
                } else {
                    format!("minecraft:{tag}")
                };
                let tags = &self.survival.entity_type_tags;
                tags.get(&tag).is_some_and(|set| set.contains(kind))
            }
            None => {
                let bare = |name: &str| name.trim_start_matches("minecraft:").to_owned();
                bare(want) == bare(kind)
            }
        })
    }

    /// `EquipDispenseBehavior`: первый в клетке, кому предмет подходит.
    /// `None` — некому, `Some(false)` — отменил плагин, предмет остаётся.
    pub(in crate::play) fn dispense_equip(
        &self,
        dispenser: [i32; 3],
        front: [i32; 3],
        st: Stack,
    ) -> Option<bool> {
        let eq = self.equippable(st).filter(|eq| eq.dispensable)?;
        let one = Stack { count: 1, ..st };
        let vetoed = |token: &str| {
            self.wants(Event::DispenseArmor)
                && self.world_cancelled(Event::DispenseArmor, || {
                    format!(
                        "{} {token}\n{}",
                        world_events::xyz(dispenser),
                        self.slot_line(Some(one))
                    )
                })
        };
        if self.equips(&eq, "minecraft:player")
            && let Some((uuid, slot, feet)) = self.player_for_gear(front, &eq.slot)
        {
            if vetoed(&format!("P:{uuid}")) {
                return Some(false);
            }
            if let Some(l) = self.live.lock().unwrap().get_mut(&uuid) {
                l.slots[slot] = Some(one);
            }
            self.push_control(uuid, Control::Slot(slot, Some(one)));
            if let Some(sound) = self.equip_sound(st.item, st.extra) {
                self.play_sound(None, &sound, crate::sounds::PLAYERS, feet, 1.0, 1.0);
            }
            self.emit_vibration_from(feet, "minecraft:equip", uuid);
            return Some(true);
        }
        let target = {
            let mobs = self.sim().mobs.lock().unwrap();
            let mut fit: Vec<i32> = mobs
                .iter()
                .filter(|(_, e)| {
                    in_cell(&e.mob, front)
                        && self.equips(&eq, e.mob.species.name())
                        && takes_from_dispenser(&e.mob, &eq.slot)
                })
                .map(|(&id, _)| id)
                .collect();
            fit.sort_unstable();
            fit.first().copied()
        };
        let Some(id) = target else {
            let fits = self.equips(&eq, "minecraft:armor_stand");
            return (fits && self.dispense_equip_stand(front, one)).then_some(true);
        };
        if vetoed(&self.event_entity(id)) {
            return Some(false);
        }
        self.gear_mob(id, &eq.slot, one);
        Some(true)
    }

    /// Живой игрок в клетке с пустым слотом: UUID, место в инвентаре, ноги.
    fn player_for_gear(&self, cell: [i32; 3], slot: &str) -> Option<(Uuid, usize, [f64; 3])> {
        let near: Vec<(Uuid, [f64; 3])> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.collects && p.dimension == self.active_dim())
            .filter(|p| crate::arrows::in_cell(p.pos, cell))
            .map(|p| (p.entry.uuid, p.pos))
            .collect();
        let live = self.live.lock().unwrap();
        near.into_iter().find_map(|(uuid, feet)| {
            let l = live.get(&uuid).filter(|l| l.health > 0.0)?;
            let at = match slot {
                "head" => survival::HEAD,
                "chest" => survival::CHEST,
                "legs" => survival::LEGS,
                "feet" => survival::FEET,
                "offhand" => survival::OFFHAND,
                "mainhand" => 36 + l.selected,
                _ => return None,
            };
            l.slots[at].is_none().then_some((uuid, at, feet))
        })
    }

    /// `setItemSlot` + `setGuaranteedDrop` + `setPersistenceRequired`.
    fn gear_mob(&self, id: i32, slot: &str, one: Stack) {
        let (pos, source, sound) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else { return };
            let m = &mut e.mob;
            m.persistent = true;
            match slot {
                "body" => {
                    m.body_armor = Some(one);
                    if m.species == Species::SulfurCube {
                        self.sulfur_refresh(m, Some(self.item_name(one.item)));
                    }
                }
                "saddle" => m.horse_saddle = true,
                _ => {
                    if let Some(i) = slot_index(slot) {
                        m.set_item(i, Some(one));
                        m.drop_chances[i] = 2.0;
                    }
                }
            }
            let sound = if slot == "saddle" {
                Some(saddle_sound(m).to_owned())
            } else {
                self.equip_sound(one.item, one.extra)
            };
            (m.pos, voice(m.species), sound)
        };
        if let Some(net) = chunkwake_protocol::components::equipment_slot_id(slot) {
            self.hub.send_about(
                id,
                play::set_equipment(self.ids.set_equipment, id, &[(net, Some(one))]),
            );
        }
        if let Some(sound) = sound {
            self.play_sound(None, &sound, source, pos, 1.0, 1.0);
        }
        self.emit_vibration(pos, "minecraft:equip");
        self.refresh_mob(id);
    }

    /// `EquipChestBehavior`: сундук приручённому ослу, мулу или ламе.
    pub(in crate::play) fn dispense_chest(&self, front: [i32; 3]) -> bool {
        let found = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            mobs.iter_mut().find_map(|(&id, e)| {
                let m = &mut e.mob;
                (in_cell(m, front) && mb::accepts_donkey_chest(m)).then(|| {
                    m.chested = true;
                    (id, chest_sound(m.species))
                })
            })
        };
        let Some((id, sound)) = found else {
            return false;
        };
        let pitch = (rand::random::<f32>() - rand::random::<f32>()) * 0.2 + 1.0;
        self.block_sound(None, sound, front, 1.0, pitch);
        self.refresh_mob(id);
        true
    }

    /// `EquipSulfurCubeDispenseBehavior`: куб глотает предмет, прежний
    /// выпадает сверху.
    pub(in crate::play) fn dispense_swallow(&self, front: [i32; 3], st: Stack) -> bool {
        let name = self.item_name(st.item).to_owned();
        if !mb::sulfur::can_swallow(&name, &self.survival.item_tags) {
            return false;
        }
        let eaten = self.mobs_in_cell(front).into_iter().find_map(|id| {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let m = &mut mobs.get_mut(&id)?.mob;
            let fits = m.species == Species::SulfurCube
                && !m.sulfur.primed()
                && mb::sulfur::can_equip(m, &name, st.item);
            if !fits {
                return None;
            }
            let old = m.body_armor.replace(Stack { count: 1, ..st });
            self.sulfur_refresh(m, Some(&name));
            Some((id, m.pos, mb::riding::seat(m).0, old))
        });
        let Some((id, pos, up, old)) = eaten else {
            return false;
        };
        if let Some(old) = old {
            self.spill([pos[0], pos[1] + up, pos[2]], old);
        }
        self.play_sound(
            None,
            mb::sulfur::SULFUR_SOUND_ABSORB,
            crate::sounds::NEUTRAL,
            pos,
            1.0,
            1.0,
        );
        self.sulfur_sync_body(id);
        true
    }

    /// `IgniteDispenseBehavior.tryIgniteExplosiveEntities`: звук и событие
    /// плагинов — в `Out::SulfurPrime`.
    pub(in crate::play) fn dispense_prime_cube(&self, front: [i32; 3]) -> bool {
        if !self.vars.flag("tnt_explodes") {
            return false;
        }
        self.sim()
            .mobs
            .lock()
            .unwrap()
            .values_mut()
            .map(|e| &mut e.mob)
            .find(|m| {
                m.species == Species::SulfurCube
                    && in_cell(m, front)
                    && m.sulfur.can_explode(m.alive())
            })
            .is_some_and(|m| mb::sulfur::prime_time(m, false, 0.0))
    }

    /// `BrushArmadilloDispenseBehavior`.
    pub(in crate::play) fn dispense_brush(&self, front: [i32; 3]) -> bool {
        let pos = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.values().map(|e| &e.mob).find_map(|m| {
                let fits = m.species == Species::Armadillo
                    && m.alive()
                    && !m.is_baby()
                    && in_cell(m, front);
                fits.then_some(m.pos)
            })
        };
        let Some(pos) = pos else { return false };
        self.play_sound(
            None,
            "minecraft:entity.armadillo.brush",
            crate::sounds::NEUTRAL,
            pos,
            1.0,
            1.0,
        );
        if let Some(scute) = self.item_id("minecraft:armadillo_scute") {
            self.spill(pos, Stack::new(scute, 1));
        }
        self.emit_vibration(pos, "minecraft:entity_interact");
        true
    }

    /// `ShearDispenseBehavior.tryShearEntity`: у каждого по очереди сначала
    /// поводки, потом шерсть.
    pub(in crate::play) fn dispense_shear(
        &self,
        dispenser: [i32; 3],
        front: [i32; 3],
        tool: Stack,
    ) -> bool {
        let blocks = crate::sounds::BLOCKS;
        for id in self.mobs_in_cell(front) {
            if self.shear_leashes(None, id) {
                return true;
            }
            let ready = {
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.get(&id)
                    .and_then(|e| Some((self.fleece(&e.mob)?, e.mob.species)))
            };
            let Some((fleece, species)) = ready else {
                continue;
            };
            // `BlockShearEntityEvent`: отмена — очередь следующего.
            if self.wants(Event::BlockShearEntity)
                && self.entity_cancelled(Event::BlockShearEntity, || {
                    format!(
                        "{} {}\n{}",
                        world_events::xyz(dispenser),
                        entity_events::mob_token(id, species),
                        crate::stack_nbt::to_line(tool, self.item_name(tool.item))
                    )
                })
            {
                continue;
            }
            // Обработчик мог убрать моба.
            let Some(pos) = self.sim().mobs.lock().unwrap().get_mut(&id).map(|e| {
                match fleece {
                    Fleece::Sheep(_) | Fleece::Bogged => e.mob.sheared = true,
                    Fleece::SnowGolem => e.mob.has_pumpkin = false,
                    _ => {}
                }
                e.mob.pos
            }) else {
                continue;
            };
            match fleece {
                Fleece::Sheep(color) => self.shear_drops(id, pos, color, blocks),
                Fleece::Bogged => self.shear_bogged(id, pos, blocks),
                Fleece::Mooshroom => self.shear_mooshroom(id, blocks),
                Fleece::SnowGolem => self.shear_snow_golem(id, blocks),
                Fleece::Antenna => self.shear_antenna(id, blocks),
                Fleece::Cube => self.shear_cube(id),
            }
            self.emit_vibration(front.map(|v| f64::from(v) + 0.5), "minecraft:shear");
            return true;
        }
        false
    }

    /// `Shearable.readyForShearing`.
    fn fleece(&self, m: &Mob) -> Option<Fleece> {
        if !m.alive() {
            return None;
        }
        match m.species {
            Species::Sheep => (!m.sheared && !m.is_baby()).then_some(Fleece::Sheep(m.color)),
            Species::Bogged => (!m.sheared).then_some(Fleece::Bogged),
            Species::Mooshroom => (!m.is_baby()).then_some(Fleece::Mooshroom),
            Species::SnowGolem => m.has_pumpkin.then_some(Fleece::SnowGolem),
            Species::CopperGolem => self.antenna_sheared(m).then_some(Fleece::Antenna),
            Species::SulfurCube => {
                (m.body_armor.is_some() && !m.sulfur.primed()).then_some(Fleece::Cube)
            }
            _ => None,
        }
    }

    /// `#shearable_from_copper_golem`: мак на голове медного голема.
    pub(super) fn antenna_sheared(&self, m: &Mob) -> bool {
        let tag = "minecraft:shearable_from_copper_golem";
        m.antenna.is_some_and(|s| {
            let set = self.survival.item_tags.get(tag);
            set.is_some_and(|set| set.contains(self.item_name(s.item)))
        })
    }

    /// `MushroomCow.shear`: корова вместо грибной, пять грибов её цвета.
    pub(super) fn shear_mooshroom(&self, id: i32, source: i32) {
        let seen = {
            let mobs = self.sim().mobs.lock().unwrap();
            let m = mobs.get(&id).map(|e| &e.mob);
            m.map(|m| (m.pos, m.size().1, m.mooshroom_brown))
        };
        let Some((pos, height, brown)) = seen else {
            return;
        };
        let sound = "minecraft:entity.mooshroom.shear";
        self.play_sound(None, sound, source, pos, 1.0, 1.0);
        self.mooshroom_to_cow(id);
        if let Some(particle) = self.particle_id("minecraft:explosion") {
            self.hub.send(
                None,
                play::level_particles(
                    self.ids.level_particles,
                    particle,
                    false,
                    [pos[0], pos[1] + height / 2.0, pos[2]],
                    [0.0; 3],
                    0.0,
                    1,
                ),
            );
        }
        let mushroom = if brown {
            "minecraft:brown_mushroom"
        } else {
            "minecraft:red_mushroom"
        };
        if let Some(item) = self.item_id(mushroom) {
            for _ in 0..5 {
                // `new ItemEntity(…)` без задержки: подобрать можно сразу.
                self.drop_item(
                    [pos[0], pos[1] + height, pos[2]],
                    items::pop_velocity(rand::random(), rand::random()),
                    Stack::new(item, 1),
                    std::time::Duration::ZERO,
                );
            }
        }
    }

    /// `SnowGolem.shear`: тыква с головы.
    pub(super) fn shear_snow_golem(&self, id: i32, source: i32) {
        let eye = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&id).map(|e| (e.mob.pos, e.mob.eye()))
        };
        let Some((pos, eye)) = eye else { return };
        let sound = "minecraft:entity.snow_golem.shear";
        self.play_sound(None, sound, source, pos, 1.0, 1.0);
        if let Some(item) = self.item_id("minecraft:carved_pumpkin") {
            self.spill(eye, Stack::new(item, 1));
        }
        self.refresh_mob_meta(id);
    }

    /// `CopperGolem.shear`: цветок с антенны.
    pub(super) fn shear_antenna(&self, id: i32, source: i32) {
        let taken = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            mobs.get_mut(&id)
                .and_then(|e| Some((e.mob.antenna.take()?, e.mob.pos)))
        };
        let Some((flower, pos)) = taken else { return };
        let sound = "minecraft:entity.copper_golem.shear";
        self.play_sound(None, sound, source, pos, 1.0, 1.0);
        self.spill([pos[0], pos[1] + 1.5, pos[2]], flower);
        self.hub.send_about(
            id,
            play::set_equipment(self.ids.set_equipment, id, &[(7, None)]),
        );
    }

    /// `SulfurCube.shear`: предмет из тела; звук куба, а не ножниц.
    pub(super) fn shear_cube(&self, id: i32) {
        let taken = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            mobs.get_mut(&id).and_then(|e| {
                let body = mb::sulfur::eject_body(&mut e.mob)?;
                self.sulfur_refresh(&mut e.mob, None);
                Some((body, e.mob.pos, mb::riding::seat(&e.mob).0))
            })
        };
        let Some((body, pos, up)) = taken else { return };
        self.spill([pos[0], pos[1] + up, pos[2]], body);
        self.play_sound(
            None,
            mb::sulfur::SULFUR_SOUND_EJECT,
            crate::sounds::NEUTRAL,
            pos,
            1.0,
            1.0,
        );
        self.sulfur_sync_body(id);
    }

    /// `EntityType.appendDefaultStackConfig`: имя стопки и `entity_data`, если
    /// он записан для этого же вида.
    pub(in crate::play) fn item_entity_nbt(&self, st: Stack, kind: &str) -> Compound {
        let e = chunkwake_protocol::components::get(st.extra);
        let mut nbt = Compound::new();
        if let Some(name) = &e.custom_name {
            let text = crate::stack_nbt::text_json(name);
            nbt.insert("CustomName".into(), crate::stack_nbt::json_to_tag(&text));
        }
        nbt.extend(bucket::variant_nbt(&e.other, kind));
        // `EntityType.onlyOpCanSetNbt`.
        let guarded = matches!(
            kind,
            "minecraft:falling_block"
                | "minecraft:command_block_minecart"
                | "minecraft:spawner_minecart"
        );
        if let Some(data) = e.entity_data.as_ref().filter(|_| !guarded)
            && chunkwake_protocol::components::entity_type_name(data.kind) == Some(kind)
            && let Some(tag) = crate::stack_nbt::net_to_compound(&data.tag)
        {
            nbt.extend(tag);
        }
        nbt
    }

    /// `PlaceArmorStandDispenseBehavior`: тесноту не проверяет.
    pub(in crate::play) fn dispense_armor_stand(&self, front: [i32; 3], yaw: f32, st: Stack) {
        let kind = "minecraft:armor_stand";
        let [x, y, z] = front.map(f64::from);
        let pos = [x + 0.5, y, z + 0.5];
        let mut nbt = self.item_entity_nbt(st, kind);
        nbt.entry("Rotation".into())
            .or_insert_with(|| Tag::List(vec![Tag::Float(yaw), Tag::Float(0.0)]));
        self.summon_object(kind, pos, yaw, Some(&nbt));
        self.play_sound(
            None,
            "minecraft:entity.armor_stand.place",
            crate::sounds::BLOCKS,
            pos,
            0.75,
            0.8,
        );
    }

    /// `EntityType.getYOffset`: моб встаёт на то, что занимает его клетку, а
    /// с поднятой точкой (`up`) — и на блок ниже неё.
    fn spawn_height(&self, cell: [i32; 3], width: f64, up: bool) -> f64 {
        let (lo, hi) = (0.5 - width / 2.0, 0.5 + width / 2.0);
        let reach = |v: f64| v.floor() as i32;
        let mut best = if up { -1.0 } else { 0.0 };
        for dx in reach(lo)..=reach(hi - 1e-7) {
            for dz in reach(lo)..=reach(hi - 1e-7) {
                for dy in -1..=0 {
                    let p = [cell[0] + dx, cell[1] + dy, cell[2] + dz];
                    for b in self.shape_at(self.block(p), p) {
                        let across =
                            |a: f64, z: f64, d: i32| a + f64::from(d) < hi && z + f64::from(d) > lo;
                        let top = b[4] + f64::from(dy);
                        if across(b[0], b[3], dx) && across(b[2], b[5], dz) && top <= 1.0 {
                            best = f64::max(best, top);
                        }
                    }
                }
            }
        }
        best
    }

    /// `TypedEntityData.getType` яйца призыва: `entity_data` или имя предмета.
    pub(super) fn egg_kind(&self, st: Stack) -> Option<String> {
        let e = chunkwake_protocol::components::get(st.extra);
        let own = e.entity_data.as_ref();
        if let Some(name) =
            own.and_then(|d| chunkwake_protocol::components::entity_type_name(d.kind))
        {
            return Some(name.to_owned());
        }
        self.item_name(st.item)
            .strip_suffix("_spawn_egg")
            .map(str::to_owned)
    }

    /// `EntityType.spawn` яйцом призыва в клетку: случайный поворот, имя и
    /// `entity_data` стопки. `settle` — опустить на опору, `up` — с блоком ниже.
    pub(in crate::play) fn spawn_from_egg(
        &self,
        st: Stack,
        cell: [i32; 3],
        settle: bool,
        up: bool,
        reason: &str,
    ) -> bool {
        let Some(kind) = self.egg_kind(st) else {
            return false;
        };
        let nbt = self.item_entity_nbt(st, &kind);
        let species = Species::from_name(&kind);
        let width = species.map_or(0.6, |s| s.size().0);
        let lift = if settle {
            self.spawn_height(cell, width, up)
        } else {
            0.0
        };
        let [x, y, z] = cell.map(f64::from);
        let pos = [x + 0.5, y + lift, z + 0.5];
        let nbt = (!nbt.is_empty()).then_some(nbt);
        let yaw = rand::random::<f32>() * 360.0 - 180.0;
        let id = match (species, kind.as_str()) {
            (Some(species), _) => {
                self.spawn_mob_with(species, pos, yaw, false, Some(reason), |m| {
                    if let Some(nbt) = &nbt {
                        self.apply_mob_nbt(m, nbt);
                    }
                })
            }
            (None, "minecraft:villager") => self.summon_villager(pos, nbt.as_ref()),
            (None, "minecraft:wandering_trader") => self.summon_wandering_trader(pos, nbt.as_ref()),
            (None, other) => self.summon_object(other, pos, yaw, nbt.as_ref()),
        };
        id.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mob(species: Species) -> Mob {
        Mob::new(species, [0.5, 64.0, 0.5], 1)
    }

    /// `canUseSlot` и `canDispenserEquipIntoSlot` из классов 26.4.1.
    #[test]
    fn dispenser_gear_follows_species_rules() {
        let mut horse = mob(Species::Horse);
        assert!(!takes_from_dispenser(&horse, "saddle"));
        horse.tamed = true;
        assert!(takes_from_dispenser(&horse, "saddle"));
        assert!(takes_from_dispenser(&horse, "body"));
        assert!(!takes_from_dispenser(&horse, "head"));
        horse.horse_saddle = true;
        assert!(!takes_from_dispenser(&horse, "saddle"));
        // Жеребёнок: у лошади слот открыт всегда, у осла — только взрослому.
        let mut donkey = mob(Species::Donkey);
        donkey.tamed = true;
        assert!(takes_from_dispenser(&donkey, "saddle"));
        donkey.age = mb::BABY_AGE;
        assert!(!takes_from_dispenser(&donkey, "saddle"));
        // Верблюд приручён от рождения.
        assert!(takes_from_dispenser(&mob(Species::Camel), "saddle"));
        assert!(takes_from_dispenser(&mob(Species::Pig), "saddle"));
        assert!(!takes_from_dispenser(&mob(Species::Cow), "head"));
        let mut zombie = mob(Species::Zombie);
        zombie.can_pick_up_loot = false;
        assert!(!takes_from_dispenser(&zombie, "head"));
        zombie.can_pick_up_loot = true;
        assert!(takes_from_dispenser(&zombie, "head"));
        zombie.set_item(5, Some(Stack::new(1, 1)));
        assert!(!takes_from_dispenser(&zombie, "head"));
        assert!(takes_from_dispenser(&zombie, "chest"));
    }

    #[test]
    fn cell_touches_wide_mobs_only_by_overlap() {
        let m = mob(Species::Cow);
        assert!(in_cell(&m, [0, 64, 0]));
        assert!(in_cell(&m, [0, 65, 0]));
        assert!(!in_cell(&m, [1, 64, 0]));
        assert!(!in_cell(&m, [0, 66, 0]));
    }
}
