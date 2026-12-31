//! Пиглины и хоглины в мире: подбор вещей, инвентарь, бартер, бегство и
//! праздник (`PiglinAi`, `HoglinAi`).

use super::*;
use crate::mobs::goals::Find;

/// `Piglin.inventory`: `SimpleContainer(8)` в начале `Mob::chest_items`.
const BAG: usize = 8;

/// `SimpleContainer.canAddItem`.
fn fits(bag: &[Slot], stack: &Stack, limit: i32) -> bool {
    bag.iter()
        .any(|s| s.is_none_or(|s| s.same_kind(stack) && s.count < limit))
}

/// `SimpleContainer.addItem`: что не влезло.
fn put(bag: &mut [Slot], mut stack: Stack, limit: i32) -> Slot {
    for slot in bag.iter_mut().flatten() {
        if slot.same_kind(&stack) {
            let moved = (limit - slot.count).clamp(0, stack.count);
            slot.count += moved;
            stack.count -= moved;
        }
    }
    if stack.count == 0 {
        return None;
    }
    match bag.iter_mut().find(|s| s.is_none()) {
        Some(slot) => {
            *slot = Some(stack);
            None
        }
        None => Some(stack),
    }
}

#[own_unit]
impl PlayPlan {
    pub(super) fn has_item_tag(&self, tag: &str, item: i32) -> bool {
        self.survival
            .item_tags
            .get(tag)
            .is_some_and(|t| t.contains(self.item_name(item)))
    }

    /// `#piglin_loved` по номеру предмета.
    pub(super) fn piglin_loves(&self) -> &[bool] {
        self.piglin_loved.get_or_init(|| {
            (0..self.item_names.len())
                .map(|i| self.has_item_tag("minecraft:piglin_loved", i as i32))
                .collect()
        })
    }

    fn loved(&self, stack: &Stack) -> bool {
        self.piglin_loves()
            .get(stack.item as usize)
            .is_some_and(|&yes| yes)
    }

    fn piglin_find(&self, stack: &Stack) -> Find {
        let name = self.item_name(stack.item);
        let tagged = |tag| self.has_item_tag(tag, stack.item);
        Find {
            repels: tagged("minecraft:piglin_repellents"),
            for_adults: tagged("minecraft:ignored_by_piglin_babies"),
            currency: name == "minecraft:gold_ingot",
            loved: self.loved(stack),
            nugget: name == "minecraft:gold_nugget",
            food: tagged("minecraft:piglin_food"),
        }
    }

    /// `PiglinAi.pickUpItem`.
    pub(super) fn piglin_pickup(&self, id: i32, item_id: i32, stack: Stack) {
        let find = self.piglin_find(&stack);
        let limit = self.max_stack(stack.item).max(1);
        let wanted = self.sim().mobs.lock().unwrap().get(&id).is_some_and(|e| {
            let m = &e.mob;
            m.alive()
                && m.piglin_wants(
                    find,
                    m.item(1).is_some_and(|s| self.loved(&s)),
                    fits(&m.chest_items[..BAG], &stack, limit),
                    self.gear_slot(m, &stack, false).is_some(),
                )
        });
        if !wanted || !self.rule_flag("mob_griefing") {
            return;
        }
        // Самородки берёт все разом, остальное — по одному.
        let count = if find.nugget { stack.count } else { 1 };
        if self.mob_pickup_cancelled(id, item_id, stack.count - count) {
            return;
        }
        let owner = {
            let mut dropped = self.sim().dropped.lock().unwrap();
            let Some(d) = dropped.get_mut(&item_id).filter(|d| d.free_for_mobs()) else {
                return;
            };
            d.stack.count -= count;
            let (rest, owner) = (d.stack, d.owner);
            if rest.count <= 0 {
                dropped.remove(&item_id);
            } else {
                self.hub.send_about(
                    item_id,
                    chunkwake_protocol::inventory::set_entity_item(
                        self.ids.set_entity_data,
                        item_id,
                        Some(rest),
                    ),
                );
            }
            owner
        };
        self.hub.send_about(
            item_id,
            chunkwake_protocol::inventory::take_item_entity(
                self.ids.take_item_entity,
                item_id,
                id,
                count,
            ),
        );
        if count == stack.count {
            self.hub.remove_tracked(&[item_id]);
        }
        let taken = Stack { count, ..stack };
        if find.loved {
            self.piglin_admire(id, taken);
        } else if !(find.food && self.piglin_eats(id)) {
            self.piglin_keep(id, taken);
        }
        self.mark_drops_dirty();
        self.mark_work();
        if let Some(owner) = owner {
            let name = self.item_name(stack.item).to_owned();
            self.advancement_thrown_item_picked_up_by_entity(
                Uuid::from_u128(owner),
                "minecraft:piglin",
                false,
                Some(&name),
            );
        }
    }

    fn piglin_eats(&self, id: i32) -> bool {
        let mut mobs = self.sim().mobs.lock().unwrap();
        mobs.get_mut(&id).is_some_and(|e| {
            let hungry = e.mob.tick_count >= e.mob.mood.fed;
            if hungry {
                e.mob.mood.fed = e.mob.tick_count + 200;
                e.mob.nav.stop();
            }
            hungry
        })
    }

    /// `holdInOffhand` и `admireGoldItem`.
    fn piglin_admire(&self, id: i32, gold: Stack) {
        let old = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else {
                return;
            };
            let m = &mut e.mob;
            m.nav.stop();
            m.piglin_admiring = mb::PIGLIN_ADMIRE_TICKS;
            let old = m.item(1).map(|s| (s, m.pos));
            m.set_item(1, Some(gold));
            m.drop_chances[1] = 2.0;
            m.persistent |= self.item_name(gold.item) != "minecraft:gold_ingot";
            old
        };
        if let Some((old, pos)) = old {
            self.drop_item(pos, popped(), old, items::BLOCK_DELAY);
        }
        self.show_offhand(id, Some(gold));
        self.refresh_mob(id);
    }

    fn show_offhand(&self, id: i32, item: Slot) {
        self.hub.send_about(
            id,
            play::set_equipment(self.ids.set_equipment, id, &[(5, item)]),
        );
    }

    /// `equipItemIfPossible`, а если не лучше надетого — в инвентарь.
    fn piglin_keep(&self, id: i32, stack: Stack) {
        let slot = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&id)
                .and_then(|e| self.gear_slot(&e.mob, &stack, true))
        };
        if let Some(slot) = slot {
            self.mob_wear(id, slot, stack);
        } else {
            self.piglin_stow(id, stack);
        }
    }

    /// `PiglinAi.putInInventory`.
    fn piglin_stow(&self, id: i32, stack: Stack) {
        let limit = self.max_stack(stack.item).max(1);
        let rest = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else {
                return;
            };
            put(&mut e.mob.chest_items[..BAG], stack, limit)
        };
        if let Some(rest) = rest {
            self.piglin_throw(id, vec![rest], false);
        }
    }

    /// `PiglinAi.throwItems`: ближайшему игроку или куда попало.
    fn piglin_throw(&self, id: i32, stacks: Vec<Stack>, to_player: bool) {
        let Some((pos, eye)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.pos, e.mob.eye()))
        else {
            return;
        };
        if stacks.is_empty() {
            return;
        }
        self.hub.send_about(
            id,
            play::swing_animation(self.ids.swing_animation, id, 1, 1, 6),
        );
        let player = to_player
            .then(|| {
                let dim = self.active_dim();
                let players = self.hub.players.lock().unwrap();
                players
                    .values()
                    .filter(|p| p.collects && p.dimension == dim)
                    .map(|p| ([p.pos[0], p.pos[1] + 1.0, p.pos[2]], mb::dist2(p.pos, pos)))
                    .filter(|(_, d)| *d <= 256.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(at, _)| at)
            })
            .flatten();
        // `LandRandomPos.getPos(body, 4, 2)`: одна точка на все предметы.
        let side = || f64::from(rand::random::<u32>() % 9) - 4.0;
        let target = player.unwrap_or_else(|| [pos[0] + side(), pos[1] + 1.0, pos[2] + side()]);
        for stack in stacks {
            let d = [target[0] - pos[0], target[1] - pos[1], target[2] - pos[2]];
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-4);
            self.drop_item(
                [pos[0], eye[1] - 0.3, pos[2]],
                d.map(|v| v / len * 0.3),
                stack,
                items::BLOCK_DELAY,
            );
        }
    }

    /// `PiglinAi.stopHoldingOffHandItem`: взрослый меняет слиток на добычу
    /// `gameplay/piglin_bartering`, прочее надевает или прячет. Прерванному
    /// ударом (`barter == false`) слиток не возвращается.
    pub(super) fn mob_piglin_barter(&self, id: i32, barter: bool) {
        let held = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            mobs.get_mut(&id).and_then(|e| {
                let m = &mut e.mob;
                // Щит он держит, а не разглядывает.
                let held = m
                    .item(1)
                    .filter(|s| self.item_name(s.item) != "minecraft:shield")?;
                m.set_item(1, None);
                Some((held, m.is_baby(), m.equipment[0]))
            })
        };
        let Some((held, baby, main)) = held else {
            return;
        };
        self.show_offhand(id, None);
        let currency = self.item_name(held.item) == "minecraft:gold_ingot";
        if !baby {
            if !currency {
                self.piglin_keep(id, held);
            } else if barter {
                self.piglin_barter_loot(id, held);
            }
            return;
        }
        // Детёныш перекладывает находку в правую руку.
        let slot = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&id)
                .and_then(|e| self.gear_slot(&e.mob, &held, true))
        };
        if let Some(slot) = slot {
            self.mob_wear(id, slot, held);
            return;
        }
        if let Some(main) = main {
            if self.loved(&main) {
                self.piglin_stow(id, main);
            } else {
                self.piglin_throw(id, vec![main], true);
            }
        }
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.mob.equipment[0] = None;
        }
        self.mob_wear(id, 0, held);
    }

    fn piglin_barter_loot(&self, id: i32, gold: Stack) {
        let Some(pos) = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos) else {
            return;
        };
        let no_prop = |_: &str| None;
        let ctx = crate::loot::Ctx {
            prop: &no_prop,
            table: "minecraft:gameplay/piglin_bartering",
            block: "",
            tool: None,
            level: &|_| 0,
            entity: None,
            killed_by_player: false,
            smelt: &|_| None,
            tagged: &|_| false,
            location: &|_| false,
        };
        let drops = self.roll_with_modifiers(&ctx, None, None, &mut rand::thread_rng());
        let origin = pos.map(|v| v.floor() as i32);
        let mut stacks: Vec<Stack> = drops
            .into_iter()
            .flat_map(|drop| self.drop_stacks(&drop, Some(origin)))
            .collect();
        if self.barter_event(id, Some(gold), &mut stacks) {
            self.piglin_throw(id, stacks, true);
        }
    }

    /// `PiglinAi.broadcastAngerTarget`: взрослые пиглины в 16 блоках тоже
    /// получают цель, а на хоглина ещё и пауза между охотами.
    pub(super) fn mob_piglin_hunt(&self, id: i32, target: u128) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        let Some((pos, caller)) = mobs.get(&id).map(|e| (e.mob.pos, e.mob.uuid)) else {
            return;
        };
        let prey = mobs
            .values()
            .find(|e| e.mob.uuid == target)
            .filter(|e| e.mob.species == Species::Hoglin)
            .map(|e| e.mob.hoglin_cannot_be_hunted);
        let places: Vec<(u128, [f64; 3])> =
            mobs.values().map(|e| (e.mob.uuid, e.mob.pos)).collect();
        for e in mobs.values_mut() {
            let m = &mut e.mob;
            let kin = m.species == Species::Piglin || m.species == Species::PiglinBrute;
            if !m.alive()
                || !kin
                || m.is_baby()
                || m.uuid == caller
                || m.mood.fear.is_some()
                || mb::dist2(m.pos, pos) > 256.0
            {
                continue;
            }
            if let Some(spared) = prey {
                let hunts = m.species == Species::Piglin && !m.piglin_cannot_hunt;
                if spared || !hunts {
                    continue;
                }
                m.piglin_hunted_recently = 600 + rand::random::<u32>() % 1801;
            }
            let held = m
                .target
                .filter(|_| m.mood.grudge.is_some())
                .and_then(|t| self.foe_pos(&places, t))
                .zip(self.foe_pos(&places, target));
            if held.is_none_or(|(old, new)| mb::dist2(new, m.pos) < mb::dist2(old, m.pos)) {
                m.hold_grudge(target);
            }
        }
    }

    /// Где стоит моб или игрок с этим UUID.
    fn foe_pos(&self, mobs: &[(u128, [f64; 3])], who: u128) -> Option<[f64; 3]> {
        mobs.iter()
            .find(|e| e.0 == who)
            .map(|e| e.1)
            .or_else(|| self.player_at(Uuid::from_u128(who)).map(|p| p.0))
    }

    /// `PiglinAi.angerNearbyPiglins`: праздные пиглины в 16 блоках от игрока,
    /// открывшего хранилище (`seen` — лишь те, кто его видит) или сломавшего
    /// `#guarded_by_piglins`.
    pub(in crate::play) fn anger_piglins(&self, player: Uuid, seen: bool) {
        let Some(at) = self.player_at(player).map(|p| p.0) else {
            return;
        };
        let near: Vec<(i32, [f64; 3])> = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.iter()
                .filter(|(_, e)| {
                    let (m, w) = (&e.mob, e.mob.size().0 / 2.0 + 0.3 + 16.0);
                    m.species == Species::Piglin
                        && m.alive()
                        && !m.is_baby()
                        && m.mood.act == crate::mobs::goals::Act::Idle
                        && (m.pos[0] - at[0]).abs() < w
                        && (m.pos[2] - at[2]).abs() < w
                        && m.pos[1] < at[1] + 17.8
                        && m.pos[1] + m.size().1 > at[1] - 16.0
                })
                .map(|(&id, e)| (id, e.mob.eye()))
                .collect()
        };
        if near.is_empty() || !self.player_collects(player) {
            return;
        }
        let eye = [at[0], at[1] + 1.62, at[2]];
        let angry: Vec<i32> = self.with_world(|w| {
            near.into_iter()
                .filter(|(_, from)| !seen || self.clear_line(w, *from, eye))
                .map(|(id, _)| id)
                .collect()
        });
        let mut mobs = self.sim().mobs.lock().unwrap();
        for id in angry {
            if let Some(e) = mobs.get_mut(&id) {
                e.mob.hold_grudge(player.as_u128());
            }
        }
    }

    /// Можно ли бить этого игрока: не творческий и не зритель.
    fn player_collects(&self, player: Uuid) -> bool {
        self.hub
            .players
            .lock()
            .unwrap()
            .values()
            .any(|p| p.entry.uuid == player && p.collects)
    }

    /// `broadcastRetreat`: взрослые сородичи рядом бегут от того же врага.
    pub(super) fn mob_rout(&self, id: i32, from: u128) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        let Some((pos, species)) = mobs.get(&id).map(|e| (e.mob.pos, e.mob.species)) else {
            return;
        };
        for (&other, e) in mobs.iter_mut() {
            let m = &mut e.mob;
            let near = m.alive() && (0..3).all(|i| (m.pos[i] - pos[i]).abs() <= 17.0);
            if other != id && near && m.species == species && !m.is_baby() {
                m.take_fright(from, rand::random(), rand::random());
            }
        }
    }

    /// `HoglinAi.broadcastAttackTarget`.
    pub(super) fn hoglin_herd(&self, id: i32, foe: u128) {
        let at = |mobs: &FastMap<i32, MobEntry>, who: u128| {
            mobs.values()
                .find(|e| e.mob.uuid == who)
                .map(|e| e.mob.pos)
                .or_else(|| self.player_at(Uuid::from_u128(who)).map(|p| p.0))
        };
        let mut mobs = self.sim().mobs.lock().unwrap();
        let (Some(pos), Some(new)) = (mobs.get(&id).map(|e| e.mob.pos), at(&mobs, foe)) else {
            return;
        };
        let herd: Vec<i32> = mobs
            .iter()
            .filter(|&(&other, e)| {
                let m = &e.mob;
                other != id
                    && m.species == Species::Hoglin
                    && m.alive()
                    && !m.is_baby()
                    && (0..3).all(|i| (m.pos[i] - pos[i]).abs() <= 17.0)
                    && !m.stays_calm()
            })
            .map(|(&other, _)| other)
            .collect();
        for other in herd {
            let (own, target) = (mobs[&other].mob.pos, mobs[&other].mob.target);
            let nearer = target
                .filter(|&t| at(&mobs, t).is_some_and(|p| mb::dist2(p, own) < mb::dist2(new, own)))
                .unwrap_or(foe);
            if let Some(e) = mobs.get_mut(&other) {
                e.mob.hold_grudge(nearer);
            }
        }
    }

    /// `Piglin.startRiding`: третьим — на второго, а не на самого хоглина.
    pub(super) fn piglin_climb(&self, id: i32, pony: Uuid) {
        let top = {
            let mobs = self.sim().mobs.lock().unwrap();
            let Some((&pony, _)) = mobs.iter().find(|(_, e)| e.mob.uuid == pony.as_u128()) else {
                return;
            };
            let mut top = pony;
            for _ in 0..2 {
                let rider = mobs
                    .iter()
                    .filter(|(_, e)| e.vehicle == Some(top))
                    .min_by_key(|(id, e)| (e.vehicle_seat, **id));
                let Some((&rider, _)) = rider else { break };
                top = rider;
            }
            top
        };
        if top == id {
            return;
        }
        if let (Some(rider), Some(mount)) = (
            self.command_target(entity_uuid(id)),
            self.command_target(entity_uuid(top)),
        ) {
            self.start_riding(&rider, &mount);
        }
    }

    /// `StartCelebratingIfTargetDead`: чьей целью был погибший.
    pub(in crate::play) fn piglins_rejoice(&self, dead: u128, hoglin: bool, at: [f64; 3]) {
        let now = self.game_time();
        for e in self.sim().mobs.lock().unwrap().values_mut() {
            if e.mob.species == Species::Piglin && e.mob.target == Some(dead) {
                e.mob.rejoice(at, hoglin, now);
            }
        }
    }

    /// Ближайший по шагам отпугивающий блок в 8 блоках вбок и 4 по высоте:
    /// `#piglin_repellents` или `#hoglin_repellents`.
    pub(super) fn nearest_repellent(
        &self,
        w: &WorldView<'_>,
        species: Species,
        pos: [f64; 3],
    ) -> Option<[f64; 3]> {
        let blocks = &self.survival.block_tags;
        let piglin = blocks.get("minecraft:piglin_repellents")?;
        let hoglin = blocks.get("minecraft:hoglin_repellents")?;
        let ours = if species == Species::Hoglin {
            hoglin
        } else {
            piglin
        };
        let any = |s: u32| {
            let name = self.state_name(s);
            piglin.contains(name) || hoglin.contains(name)
        };
        let b = pos.map(|v| v.floor() as i32);
        let mut best: Option<(i32, [i32; 3])> = None;
        for cx in (b[0] - 8) >> 4..=(b[0] + 8) >> 4 {
            for cz in (b[2] - 8) >> 4..=(b[2] + 8) >> 4 {
                let Some(column) = w.column(cx, cz) else {
                    continue;
                };
                for i in column.sections_with(chunkwake_world::Mark::Repellent, any) {
                    let base = w.min_y + i as i32 * 16;
                    for y in base.max(b[1] - 4)..=(base + 15).min(b[1] + 4) {
                        for z in (cz * 16).max(b[2] - 8)..=(cz * 16 + 15).min(b[2] + 8) {
                            for x in (cx * 16).max(b[0] - 8)..=(cx * 16 + 15).min(b[0] + 8) {
                                let d = (x - b[0]).abs() + (y - b[1]).abs() + (z - b[2]).abs();
                                if best.is_some_and(|(far, _)| far <= d) {
                                    continue;
                                }
                                let Some(s) = w.block([x, y, z]) else {
                                    continue;
                                };
                                // Погасший костёр душ не пугает.
                                if ours.contains(self.state_name(s))
                                    && self.survival.placement.prop(s, "lit") != Some("false")
                                {
                                    best = Some((d, [x, y, z]));
                                }
                            }
                        }
                    }
                }
            }
        }
        // `Vec3.atBottomCenterOf`.
        best.map(|(_, p)| {
            [
                f64::from(p[0]) + 0.5,
                f64::from(p[1]),
                f64::from(p[2]) + 0.5,
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bag_merges_first_and_returns_what_did_not_fit() {
        let mut bag: [Slot; 2] = [Some(Stack::new(1, 60)), None];
        assert_eq!(put(&mut bag, Stack::new(1, 10), 64), None);
        assert_eq!(bag, [Some(Stack::new(1, 64)), Some(Stack::new(1, 6))]);
        assert!(fits(&bag, &Stack::new(1, 1), 64));
        assert!(!fits(&bag, &Stack::new(2, 1), 64));
        assert_eq!(put(&mut bag, Stack::new(1, 60), 64), Some(Stack::new(1, 2)));
        assert_eq!(put(&mut bag, Stack::new(2, 3), 64), Some(Stack::new(2, 3)));
    }
}
