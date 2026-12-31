//! Кадры сущностей и доставка рассылки.

use super::*;

/// Кадр появления по квантованной позиции: id, позиция, поворот, элитра.
pub(super) type SpawnFrameCache = FastMap<
    (
        i32,
        [i64; 3],
        u32,
        u32,
        bool,
        bool,
        Option<[i32; 3]>,
        [u8; 2],
        u8,
        u8,
    ),
    Frame,
>;

/// Точка звука в пакете `globalLevelEvent` для одного игрока.
///
/// В том же измерении ближе 32 блоков до центра блока — сам центр. Дальше —
/// точка в 32 блоках от ног в сторону центра. В другом измерении — блок под ногами.
pub(super) fn global_sound_block(event: [i32; 3], feet: [f64; 3], same_level: bool) -> [i32; 3] {
    if !same_level {
        return feet.map(|v| v.floor() as i32);
    }
    let center = [
        event[0] as f64 + 0.5,
        event[1] as f64 + 0.5,
        event[2] as f64 + 0.5,
    ];
    let delta = [
        center[0] - feet[0],
        center[1] - feet[1],
        center[2] - feet[2],
    ];
    let len2 = delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2];
    if len2 < 32.0 * 32.0 {
        return center.map(|v| v.floor() as i32);
    }
    let len = len2.sqrt();
    [
        feet[0] + delta[0] / len * 32.0,
        feet[1] + delta[1] / len * 32.0,
        feet[2] + delta[2] / len * 32.0,
    ]
    .map(|v| v.floor() as i32)
}

/// `levelEvent` слышен строже чем в 64 блоках от целых координат блока.
pub(super) fn hears_local_level_event(block: [i32; 3], feet: [f64; 3]) -> bool {
    let d = [
        block[0] as f64 - feet[0],
        block[1] as f64 - feet[1],
        block[2] as f64 - feet[2],
    ];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < 64.0 * 64.0
}

#[own_unit]
impl PlayPlan {
    /// Clientbound-мост для конкретного игрока.
    pub(super) fn frame_for(&self, me: Uuid, packet: &[u8]) -> Option<Vec<u8>> {
        if let Some(hooks) = self.hooks()
            && hooks.packet_events()
            && let Some(id) = packet_id(packet)
            && let Some(name) = self.packet_names.get(&id)
        {
            return hooks
                .packet(me, name, packet)
                .map(|data| self.hub.frame(&data));
        }
        Some(self.hub.frame(packet))
    }

    pub(super) fn spawn_frame(&self, e: &EntityRef, me: Uuid) -> Vec<u8> {
        let key = (
            e.entity_id,
            play::quantize(e.pos),
            e.yaw.to_bits(),
            e.pitch.to_bits(),
            e.gliding,
            e.burning,
            e.sleeping,
            e.model,
            e.plugin_flags | e.shown,
            e.pose,
        );
        // Кадр со стрелами в теле свой у каждого момента: мимо запаса.
        let intercept = self.hooks().is_some_and(|h| h.packet_events())
            || self.bodies.stuck_in(e.entity_id)
            || self.shoulders.lock().unwrap().contains_key(&e.uuid);
        let gear = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&e.uuid)
            .map(|p| p.gear)
            .unwrap_or_default();
        let gear = self.gear_packets(e.entity_id, &Outfit::default(), &gear);
        if !intercept && let Some(hit) = self.spawn_frames.lock().unwrap().get(&key) {
            let mut out = hit.as_ref().clone();
            for packet in &gear {
                out.extend(self.hub.frame(packet));
            }
            return out;
        }
        let mut packets: Vec<Vec<u8>> = vec![play::add_entity(
            self.ids.add_entity,
            e.entity_id,
            e.uuid,
            self.player_type,
            e.pos,
            e.yaw,
            e.pitch,
            0,
        )];
        let flags = player_flags(false, false, e.gliding, e.burning) | e.plugin_flags | e.shown;
        if flags != 0 {
            packets.push(chunkwake_protocol::inventory::set_entity_flags(
                self.ids.set_entity_data,
                e.entity_id,
                flags,
            ));
        }
        if e.pose != 0 && e.sleeping.is_none() {
            packets.push(chunkwake_protocol::inventory::set_entity_pose(
                self.ids.set_entity_data,
                e.entity_id,
                e.pose,
            ));
        }
        if let Some(head) = e.sleeping {
            packets.push(chunkwake_protocol::inventory::set_entity_sleeping(
                self.ids.set_entity_data,
                e.entity_id,
                Some(head),
            ));
        }
        let d = ClientInfo::DEFAULT;
        let hand = (e.model[0] != d.main_hand).then_some(e.model[0]);
        let skin = (e.model[1] != d.skin_parts).then_some(e.model[1]);
        if hand.is_some() || skin.is_some() {
            packets.push(chunkwake_protocol::inventory::set_player_model(
                self.ids.set_entity_data,
                e.entity_id,
                hand,
                skin,
            ));
        }
        packets.extend(self.body_spawn(e.entity_id));
        packets.extend(self.shoulder_packet(e.uuid, e.entity_id));
        let mut out = Vec::new();
        for packet in &packets {
            if intercept {
                if let Some(frame) = self.frame_for(me, packet) {
                    out.extend(frame);
                }
            } else {
                out.extend(self.hub.frame(packet));
            }
        }
        if !intercept {
            let mut cache = self.spawn_frames.lock().unwrap();
            if cache.len() >= SPAWN_CACHE_LIMIT {
                cache.clear();
            }
            cache.insert(key, Arc::new(out.clone()));
        }
        for packet in &gear {
            if !intercept {
                out.extend(self.hub.frame(packet));
            } else if let Some(frame) = self.frame_for(me, packet) {
                out.extend(frame);
            }
        }
        out
    }

    /// `LivingEntity.handleEquipmentChanges` и флаги использования предмета:
    /// что изменилось в виде игрока между `old` и `now`.
    pub(super) fn gear_packets(&self, id: i32, old: &Outfit, now: &Outfit) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let slots: Vec<_> = (0u8..)
            .zip(old.slots.iter().zip(&now.slots))
            .filter(|(_, (was, is))| was != is)
            .map(|(slot, (_, is))| (slot, *is))
            .collect();
        if !slots.is_empty() {
            out.push(play::set_equipment(self.ids.set_equipment, id, &slots));
        }
        if old.using != now.using {
            out.push(play::entity_meta(
                self.ids.set_entity_data,
                id,
                &[(8, play::Meta::Byte(now.using))],
            ));
        }
        out
    }

    pub(super) fn remove_frame(&self, entity_id: i32) -> Vec<u8> {
        {
            let cache = self.remove_frames.lock().unwrap();
            if let Some(hit) = cache.get(&entity_id) {
                return hit.as_ref().clone();
            }
        }
        let frame = self.hub.frame(&play::remove_entities(
            self.ids.remove_entities,
            &[entity_id],
        ));
        let mut cache = self.remove_frames.lock().unwrap();
        if cache.len() >= SPAWN_CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(entity_id, Arc::new(frame.clone()));
        frame
    }

    /// Кладёт в `out` то, что этот получатель должен увидеть из рассылки `b`.
    pub(super) fn deliver(
        &self,
        me: Uuid,
        b: &Broadcast,
        view: &mut stream::ChunkStream,
        visible: &mut FastSet<i32>,
        out: &mut Vec<u8>,
    ) {
        if let Some(EntityEvent::Info(id)) = b.entity {
            view.introduced.insert(id);
        }
        if let Some(batch) = &b.blocks {
            let dim = self.active_dim();
            let intercept = self.hooks().is_some_and(|h| h.packet_events());
            for item in batch.iter().filter(|i| i.dim == dim) {
                let (x, z) = item.chunk;
                if !view.tracks((x, z)) {
                    continue;
                }
                if intercept {
                    if let Some(frame) = self.frame_for(me, &item.raw) {
                        out.extend(frame);
                    }
                } else {
                    out.extend_from_slice(&item.frame);
                }
            }
            return;
        }
        if let Some(batch) = &b.moves {
            for m in batch.iter().filter(|m| m.e.uuid != me) {
                self.track(me, &m.e, &m.frame, view, visible, out);
            }
            return;
        }
        match &b.entity {
            Some(EntityEvent::Near(at, range)) if !view.hears(*at, *range) => {}
            None | Some(EntityEvent::Near(..) | EntityEvent::Info(_)) => {
                let mut changed = None;
                if let (Some(raw), Some(hooks)) = (&b.raw, self.hooks())
                    && hooks.packet_events()
                    && let Some(id) = packet_id(raw)
                    && let Some(name) = self.packet_names.get(&id)
                {
                    match hooks.packet(me, name, raw) {
                        None => return,
                        Some(data) if data.as_slice() == raw.as_slice() => {}
                        Some(data) => changed = Some(data),
                    }
                }
                let data = changed.as_ref().or(b.raw.as_deref());
                if let Some(data) = data
                    && packet_id(data) == Some(self.ids.player_chat)
                    && let Ok(chat) = play::number_chat(data, view.chat_index)
                {
                    view.chat_index = view.chat_index.wrapping_add(1);
                    out.extend(self.hub.frame(&chat));
                    return;
                }
                match changed {
                    Some(data) => out.extend(self.hub.frame(&data)),
                    None => out.extend_from_slice(&b.packet),
                }
            }
            Some(EntityEvent::Gone(id)) => {
                if visible.remove(id) {
                    out.extend_from_slice(&b.packet);
                    self.untracked(me, *id);
                }
            }
            Some(EntityEvent::At(e)) => self.track(me, e, &b.packet, view, visible, out),
            Some(EntityEvent::GoneAll(ids)) => {
                for id in ids.iter() {
                    if visible.remove(id) {
                        out.extend(self.remove_frame(*id));
                        self.untracked(me, *id);
                    }
                }
            }
            Some(EntityEvent::Of(id)) => {
                if visible.contains(id) {
                    out.extend_from_slice(&b.packet);
                }
            }
            Some(EntityEvent::Many(parts)) => {
                for (id, range) in parts.iter() {
                    if visible.contains(id) {
                        out.extend_from_slice(&b.packet[range.clone()]);
                    }
                }
            }
            Some(EntityEvent::Spawn(t)) => {
                if !visible.contains(&t.id)
                    && view.sees(t.pos, t.range)
                    && !self.hub.hides(me, t.id)
                {
                    if self.track_vetoed(me, t.id) {
                        // Как в Paper: сущность считается увиденной, клиенту о ней не говорят.
                    } else if let (Some(raws), Some(hooks)) = (&b.raw_spawn, self.hooks())
                        && hooks.packet_events()
                    {
                        for raw in raws.iter() {
                            if let Some(frame) = self.frame_for(me, raw) {
                                out.extend(frame);
                            }
                        }
                    } else {
                        out.extend_from_slice(&b.packet);
                    }
                    visible.insert(t.id);
                }
            }
        }
    }

    /// Видимость одной сущности у получателя: дельта, спавн, удаление или ничего.
    pub(super) fn track(
        &self,
        me: Uuid,
        e: &EntityRef,
        frame: &[u8],
        view: &stream::ChunkStream,
        visible: &mut FastSet<i32>,
        out: &mut Vec<u8>,
    ) {
        let here = e.dim == self.active_dim()
            && view.introduced.contains(&e.entity_id)
            && view.sees(e.pos, PLAYER_TRACKING_RANGE)
            && !self.hub.hides(me, e.entity_id);
        match (here, visible.contains(&e.entity_id)) {
            (true, true) => out.extend_from_slice(frame),
            (true, false) => {
                if !self.track_vetoed(me, e.entity_id) {
                    out.extend(self.spawn_frame(e, me));
                }
                visible.insert(e.entity_id);
            }
            (false, true) => {
                // Кадр удаления одной сущности не меняется между получателями:
                // берём его из кэша вместо кодирования и сжатия на каждого,
                // кто её видел (при уходе в чащу это все игроки разом).
                out.extend(self.remove_frame(e.entity_id));
                visible.remove(&e.entity_id);
                self.untracked(me, e.entity_id);
            }
            (false, false) => {}
        }
    }
}
