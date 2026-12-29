//! Слежение за сущностями (`ChunkMap.TrackedEntity`): кто какую сущность видит.
//!
//! Ванила держит у каждой сущности `seenBy` и раз в тик решает для игроков
//! (`updatePlayer`): видна, если по горизонтали не дальше
//! `min(обзор × 16, clientTrackingRange × 16)` и чанк сущности уже у клиента
//! (`isChunkTracked`). Появилась — `sendPairingData` (спавн и данные), ушла —
//! `remove_entities` на неё одну. Пакеты о сущности (`ServerEntity.broadcast`)
//! получают только видящие.
//!
//! Здесь мир после тика публикует снимок сущностей ([`Tracked`]) по
//! измерению, а сессия раз в тик сверяет его со своим набором `visible`.
//! Новая сущность приходит видящим сразу (`EntityEvent::Spawn`), пакеты о
//! ней — с её ID (`EntityEvent::Of`, `Many`), удаление — `GoneAll`.

use super::*;

#[derive(Default)]
pub(super) struct Snapshot {
    entities: Vec<Tracked>,
    jockeys: Vec<Jockey>,
}

/// Метаданные стрелы, которых нет у новой: критическая (8), пронзание (9), в
/// блоке (10), у трезубца — Верность (11) и блеск (12).
fn arrow_marks(a: &crate::arrows::Arrow) -> Vec<(u8, play::Meta)> {
    let mut marks = Vec::new();
    if a.thrown || a.special() || a.firework {
        return marks;
    }
    if a.crit {
        marks.push((8, play::Meta::Byte(1)));
    }
    if a.pierce > 0 {
        marks.push((9, play::Meta::Byte(a.pierce as u8)));
    }
    if a.stuck {
        marks.push((10, play::Meta::Bool(true)));
    }
    if let Some(stack) = a.trident_item.filter(|_| a.trident) {
        if a.loyalty > 0 {
            marks.push((11, play::Meta::Byte(a.loyalty)));
        }
        let extra = chunkwake_protocol::components::get(stack.extra);
        if extra
            .glint_override
            .unwrap_or(!extra.enchantments.is_empty())
        {
            marks.push((12, play::Meta::Bool(true)));
        }
    }
    marks
}

#[derive(Clone, Copy)]
pub(super) struct Jockey {
    pub vehicle: i32,
    pub rider: i32,
    pub seat: u8,
    // Игроки приходят через список игроков, а не через `Snapshot.entities`.
    pub player: bool,
}

#[chunkwake_units::own_unit]
impl Jockey {
    /// `Entity.addPassenger`: игрок вставляется перед мобами, места — по порядку.
    pub(super) fn order(&self) -> (bool, u8, i32) {
        (!self.player, self.seat, self.rider)
    }
}

#[own_unit]
impl PlayPlan {
    /// Дальность слежения типа в блоках (`clientTrackingRange` × 16).
    pub(super) fn tracking_range(&self, entity_type: i32) -> i32 {
        self.survival
            .tracking_ranges
            .get(&entity_type)
            .copied()
            .unwrap_or(DEFAULT_TRACKING_RANGE)
    }

    /// Снимок сущностей измерения после тика.
    pub(super) fn publish_tracked(&self) {
        let mut out = Vec::new();
        let mut jockeys = Vec::new();
        self.track_mobs(&mut out, &mut jockeys);
        self.track_drops(&mut out);
        self.track_orbs(&mut out);
        self.track_boats(&mut out);
        self.track_fish(&mut out);
        self.track_villagers(&mut out);
        self.track_knots(&mut out);
        self.track_minecarts(&mut out);
        self.track_item_frames(&mut out);
        self.track_paintings(&mut out);
        self.track_armor_stands(&mut out);
        self.track_falling(&mut out);
        self.track_displays(&mut out);
        self.track_props(&mut out);
        self.track_arrows(&mut out);
        self.track_tnt(&mut out);
        self.track_eyes(&mut out);
        self.track_lightning(&mut out);
        *self.dim_state().tracked.lock().unwrap() = Arc::new(Snapshot {
            entities: out,
            jockeys,
        });
    }

    /// Снаряды (`AbstractArrow` и метательные): тип и дальность — из реестра.
    fn track_arrows(&self, out: &mut Vec<Tracked>) {
        out.extend(
            self.sim()
                .arrows
                .lock()
                .unwrap()
                .iter()
                .filter_map(|(&id, a)| {
                    let ty = *self.survival.entity_types.get(a.entity_name())?;
                    Some(Tracked {
                        id,
                        pos: a.pos,
                        range: self.tracking_range(ty),
                    })
                }),
        );
    }

    fn track_tnt(&self, out: &mut Vec<Tracked>) {
        let range = self.tracking_range(self.survival.tnt_entity_type);
        out.extend(
            self.sim()
                .tnt
                .lock()
                .unwrap()
                .iter()
                .map(|(&id, t)| Tracked {
                    id,
                    pos: t.pos,
                    range,
                }),
        );
    }

    fn track_falling(&self, out: &mut Vec<Tracked>) {
        let range = self.tracking_range(
            self.survival
                .entity_types
                .get("minecraft:falling_block")
                .copied()
                .unwrap_or_default(),
        );
        out.extend(
            self.sim()
                .falling_blocks
                .lock()
                .unwrap()
                .iter()
                .map(|(&id, fb)| Tracked {
                    id,
                    pos: fb.pos,
                    range,
                }),
        );
    }

    fn track_eyes(&self, out: &mut Vec<Tracked>) {
        let range = self.tracking_range(self.survival.eye_entity_type);
        out.extend(
            self.sim()
                .eyes
                .lock()
                .unwrap()
                .iter()
                .map(|(&id, e)| Tracked {
                    id,
                    pos: e.pos,
                    range,
                }),
        );
    }

    fn track_lightning(&self, out: &mut Vec<Tracked>) {
        let range = self.tracking_range(self.survival.lightning_entity_type);
        out.extend(
            self.sim()
                .lightning
                .lock()
                .unwrap()
                .iter()
                .map(|&super::lightning::Bolt { id, pos, .. }| Tracked { id, pos, range }),
        );
    }

    /// Пакеты спавна сущности для нового зрителя.
    pub(super) fn tracked_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let mut packets = self.kind_spawn(id)?;
        packets.extend(self.shared_spawn(id));
        packets.extend(self.body_spawn(id));
        Some(packets)
    }

    fn kind_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        self.mob_spawn(id)
            .or_else(|| self.drop_spawn(id))
            .or_else(|| self.orb_spawn(id))
            .or_else(|| self.boat_spawn(id))
            .or_else(|| self.fish_spawn(id))
            .or_else(|| self.villager_spawn(id))
            .or_else(|| self.knot_spawn(id))
            .or_else(|| self.minecart_spawn(id))
            .or_else(|| self.item_frame_spawn(id))
            .or_else(|| self.painting_spawn(id))
            .or_else(|| self.armor_stand_spawn(id))
            .or_else(|| self.falling_spawn(id))
            .or_else(|| self.display_spawn(id))
            .or_else(|| self.prop_spawn(id))
            .or_else(|| self.arrow_spawn(id))
            .or_else(|| self.tnt_spawn(id))
            .or_else(|| self.eye_spawn(id))
            .or_else(|| self.lightning_spawn(id))
    }

    /// `ServerEntity.sendPairingData` снаряда: `add_entity` и данные ракеты.
    pub(super) fn arrow_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let (pos, motion, name, item, tipped, on_fire, attached, marks, owner) = {
            let arrows = self.sim().arrows.lock().unwrap();
            let a = arrows.get(&id).filter(|a| !a.held)?;
            (
                a.pos,
                (a.vel, a.facing()),
                a.entity_name(),
                // `ThrowableItemProjectile.DATA_ITEM_STACK`: зелье, цветное яйцо.
                a.firework_item.or(a.pickup_item.filter(|_| a.thrown)),
                (a.plugin_kind() == "minecraft:tipped_arrow")
                    .then(|| a.pickup_item.map_or(0, |s| s.extra)),
                // `AbstractHurtingProjectile.shouldBurn`: огненный шар горит.
                a.on_fire()
                    || matches!(
                        a.thrown_kind,
                        Some(
                            crate::arrows::ThrownKind::SmallFireball
                                | crate::arrows::ThrownKind::LargeFireball
                        )
                    ),
                a.attached,
                arrow_marks(a),
                a.owner,
            )
        };
        let attached = attached.and_then(|uuid| {
            let players = self.hub.players.lock().unwrap();
            players.get(&uuid).map(|p| p.entity_id)
        });
        // `Projectile.getAddEntityPacket`: по номеру хозяина клиент не сталкивает
        // снаряд со стрелком.
        let owner = owner.and_then(|uuid| {
            let player = {
                let players = self.hub.players.lock().unwrap();
                players.get(&uuid).map(|p| p.entity_id)
            };
            // Только мобы: сюда приходят и из-под замка жителей, а они не стреляют.
            player.or_else(|| {
                let mobs = self.sim().mobs.lock().unwrap();
                let mut all = mobs.iter();
                all.find(|(_, e)| e.mob.uuid == uuid.as_u128())
                    .map(|(&id, _)| id)
            })
        });
        let owner = owner.unwrap_or(0);
        // У зельевой стрелы нет своего вида сущности: это `arrow` с цветом зелья.
        let ty = *self.survival.entity_types.get(name)?;
        let (vel, (yaw, pitch)) = motion;
        let mut packets = vec![play::add_entity_moving(
            self.ids.add_entity,
            id,
            entity_uuid(id),
            ty,
            pos,
            vel,
            yaw,
            pitch,
            owner,
        )];
        // `DATA_ATTACHED_TO_TARGET`: по нему клиент разгоняет игрока на элитрах.
        if let Some(entity_id) = attached {
            packets.push(chunkwake_protocol::inventory::set_firework_attached(
                self.ids.set_entity_data,
                id,
                entity_id,
            ));
        }
        if !marks.is_empty() {
            packets.push(play::entity_meta(self.ids.set_entity_data, id, &marks));
        }
        if let Some(extra) = tipped {
            packets.push(chunkwake_protocol::inventory::set_arrow_effect_color(
                self.ids.set_entity_data,
                id,
                self.potion_color(extra),
            ));
        }
        if on_fire {
            packets.push(chunkwake_protocol::inventory::set_entity_flags(
                self.ids.set_entity_data,
                id,
                1,
            ));
        }
        if let Some(stack) = item {
            packets.push(chunkwake_protocol::inventory::set_entity_item(
                self.ids.set_entity_data,
                id,
                Some(stack),
            ));
        }
        Some(packets)
    }

    pub(super) fn tnt_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let tnt = *self.sim().tnt.lock().unwrap().get(&id)?;
        Some(vec![
            play::add_entity_moving(
                self.ids.add_entity,
                id,
                entity_uuid(id),
                self.survival.tnt_entity_type,
                tnt.pos,
                tnt.vel,
                0.0,
                0.0,
                0,
            ),
            chunkwake_protocol::inventory::set_tnt_fuse(self.ids.set_entity_data, id, tnt.fuse),
        ])
    }

    pub(super) fn eye_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let (pos, vel, stack) = {
            let eyes = self.sim().eyes.lock().unwrap();
            let e = eyes.get(&id)?;
            (e.pos, e.vel, e.stack)
        };
        Some(vec![
            play::add_entity_moving(
                self.ids.add_entity,
                id,
                entity_uuid(id),
                self.survival.eye_entity_type,
                pos,
                vel,
                0.0,
                0.0,
                0,
            ),
            play::entity_meta(
                self.ids.set_entity_data,
                id,
                &[(EYE_ITEM_META, play::Meta::Slot(Some(stack)))],
            ),
        ])
    }

    pub(super) fn lightning_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let pos = self
            .sim()
            .lightning
            .lock()
            .unwrap()
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.pos)?;
        Some(vec![play::add_entity_moving(
            self.ids.add_entity,
            id,
            entity_uuid(id),
            self.survival.lightning_entity_type,
            pos,
            [0.0; 3],
            0.0,
            0.0,
            0,
        )])
    }

    /// Тик слежения одного игрока (`TrackedEntity.updatePlayer` по всем
    /// сущностям его мира): спавн вошедших в дальность, удаление вышедших.
    pub(super) fn update_tracking(
        &self,
        viewer: Uuid,
        view: &stream::ChunkStream,
        visible: &mut FastSet<i32>,
        out: &mut Vec<u8>,
    ) {
        let snapshot = self.dim_state().tracked.lock().unwrap().clone();
        let mut added = FastSet::default();
        for t in &snapshot.entities {
            let see = view.sees(t.pos, t.range) && !self.hub.hides(viewer, t.id);
            match (see, visible.contains(&t.id)) {
                (true, false) => {
                    if let Some(packets) = self.tracked_spawn(t.id) {
                        // Как в Paper: отменённая сущность считается увиденной,
                        // но клиенту о ней не говорят.
                        if self.track_vetoed(viewer, t.id) {
                            visible.insert(t.id);
                            continue;
                        }
                        for p in packets {
                            out.extend(self.hub.frame(&p));
                        }
                        // Моб-пассажир: вместе с ним — пассажиры его лодки
                        // (`ServerEntity.sendPairingData`).
                        if let Some(p) = self.mob_vehicle_passengers(t.id) {
                            out.extend(self.hub.frame(&p));
                        }
                        // Поводок (`ServerEntity.sendPairingData`).
                        if let Some(p) = self.entity_leash_link(t.id) {
                            out.extend(self.hub.frame(&p));
                        }
                        visible.insert(t.id);
                        if !snapshot.jockeys.is_empty() {
                            added.insert(t.id);
                        }
                    }
                }
                (false, true) => {
                    out.extend(self.remove_frame(t.id));
                    visible.remove(&t.id);
                    self.untracked(viewer, t.id);
                }
                _ => {}
            }
        }
        // Связь наездника с мобом — после обоих `add_entity`.
        if !added.is_empty() {
            let links = newly_visible_jockeys(snapshot.jockeys.iter().copied(), visible, &added);
            for (vehicle, riders) in links {
                let packet = play::set_passengers(self.ids.set_passengers, vehicle, &riders);
                out.extend(self.hub.frame(&packet));
            }
        }
    }
}

fn newly_visible_jockeys(
    pairs: impl Iterator<Item = Jockey>,
    visible: &FastSet<i32>,
    added: &FastSet<i32>,
) -> FastMap<i32, Vec<i32>> {
    let mut links = FastMap::<i32, Vec<i32>>::default();
    for Jockey {
        vehicle,
        rider,
        player,
        ..
    } in pairs
    {
        if visible.contains(&vehicle) && (player || visible.contains(&rider)) {
            links.entry(vehicle).or_default().push(rider);
        }
    }
    links.retain(|vehicle, riders| {
        added.contains(vehicle) || riders.iter().any(|id| added.contains(id))
    });
    links
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jockey_pairing_waits_for_both_entities_and_replays_on_reentry() {
        let pair = |visible: &[i32], added: &[i32]| {
            newly_visible_jockeys(
                [(7, 3), (9, 8)].into_iter().map(|(vehicle, rider)| Jockey {
                    vehicle,
                    rider,
                    seat: 0,
                    player: false,
                }),
                &visible.iter().copied().collect(),
                &added.iter().copied().collect(),
            )
        };
        assert!(pair(&[3], &[3]).is_empty());
        assert!(pair(&[7], &[7]).is_empty());
        assert!(pair(&[7, 3, 5], &[5]).is_empty());
        for added in [&[7, 3][..], &[3, 7], &[3], &[7]] {
            let links = pair(&[3, 7, 8, 9], added);
            assert_eq!(links.len(), 1);
            assert_eq!(links[&7], [3]);
        }
    }

    #[test]
    fn camel_husk_pairing_replays_both_seats_in_wire_order() {
        let pair = |visible: &[i32], added: i32, player| {
            let mut links = [
                Jockey {
                    vehicle: 7,
                    rider: 3,
                    seat: 1,
                    player: false,
                },
                Jockey {
                    vehicle: 7,
                    rider: 130,
                    seat: 0,
                    player,
                },
            ];
            links.sort_unstable_by_key(Jockey::order);
            newly_visible_jockeys(
                links.into_iter(),
                &visible.iter().copied().collect(),
                &[added].into_iter().collect(),
            )
        };
        assert!(pair(&[3, 130], 3, false).is_empty());
        assert_eq!(pair(&[7, 130], 7, false)[&7], [130]);
        for added in [7, 3, 130] {
            let ids = &pair(&[3, 7, 130], added, false)[&7];
            assert_eq!(play::set_passengers(42, 7, ids), [42, 7, 2, 0x82, 1, 3]);
        }
        assert_eq!(pair(&[7, 3], 3, true)[&7], [130, 3]);
        assert!(pair(&[7, 3, 130], 55, false).is_empty());
    }
}
