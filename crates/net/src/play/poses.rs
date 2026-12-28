//! Поза, элитры и метаданные игрока.

use super::*;

/// `Entity.FLAG_SWIMMING` (4) в `DATA_SHARED_FLAGS`.
pub(super) const SWIMMING_FLAG: u8 = 0x10;

/// `Entity.FLAG_INVISIBLE` (5) там же.
const INVISIBLE_FLAG: u8 = 0x20;

pub(super) const POSE_STANDING: u8 = 0;

pub(super) const POSE_GLIDING: u8 = 1;

pub(super) const POSE_SLEEPING: u8 = 2;

pub(super) const POSE_SWIMMING: u8 = 3;

pub(super) const POSE_SPINNING: u8 = 4;

pub(super) const POSE_CROUCHING: u8 = 5;

/// `Avatar.POSES`: ширина, высота и глаза игрока в позе.
pub(super) fn pose_size(pose: u8) -> (f64, f64, f64) {
    match pose {
        POSE_GLIDING | POSE_SWIMMING | POSE_SPINNING => (0.6, 0.6, 0.4),
        POSE_SLEEPING => (0.2, 0.2, 0.2),
        POSE_CROUCHING => (0.6, 1.5, 1.27),
        _ => (0.6, 1.8, EYE_HEIGHT),
    }
}

/// Что знает сессия для [`PlayPlan::update_pose`].
#[derive(Clone, Copy)]
pub(super) struct PoseInput {
    pub(super) sneaking: bool,
    pub(super) sprinting: bool,
    pub(super) gliding: bool,
    pub(super) burning: bool,
    pub(super) flying: bool,
    pub(super) riding: bool,
    pub(super) spinning: bool,
    /// Поза, закреплённая плагином.
    pub(super) fixed: Option<u8>,
    /// Наблюдатель: блоки его не держат.
    pub(super) free: bool,
    pub(super) in_water: bool,
    pub(super) under_water: bool,
}

#[own_unit]
impl PlayPlan {
    /// `LivingEntity.canGlideUsing`: элитры в нагруднике и следующий износ
    /// их не сломает (`nextDamageWillBreak`) — на последней единице прочности
    /// полёт гаснет, а сами элитры остаются целыми.
    pub(super) fn wearing_elytra(&self, inv: &Inventory) -> bool {
        inv.slots[survival::CHEST].is_some_and(|s| {
            let max = self
                .survival
                .items
                .get(s.item as usize)
                .map_or(0, |i| i.max_damage);
            self.item_name(s.item) == "minecraft:elytra" && (max <= 0 || s.damage < max - 1)
        })
    }

    pub(super) fn mark_gliding(&self, uuid: Uuid, gliding: bool) {
        if let Some(p) = self.hub.players.lock().unwrap().get_mut(&uuid) {
            p.gliding = gliding;
        }
    }

    pub(super) fn mark_burning(&self, uuid: Uuid, burning: bool) {
        if let Some(p) = self.hub.players.lock().unwrap().get_mut(&uuid) {
            p.burning = burning;
        }
    }

    pub(super) async fn send_pose(
        &self,
        conn: &mut Connection,
        me: &Online,
        flags: u8,
    ) -> Result<(), NetError> {
        // Плавание ведёт `update_pose`, остальные биты известны сессии.
        let flags = {
            let mut players = self.hub.players.lock().unwrap();
            let Some(p) = players.get_mut(&me.entry.uuid) else {
                return Ok(());
            };
            p.shown = flags & !SWIMMING_FLAG | p.shown & SWIMMING_FLAG;
            p.shown | p.plugin_flags
        };
        let packet = chunkwake_protocol::inventory::set_entity_flags(
            self.ids.set_entity_data,
            me.entity_id,
            flags,
        );
        conn.send(&packet).await?;
        self.hub.send(Some(me.entry.uuid), packet);
        Ok(())
    }

    /// `Entity.updateSwimming` и `Player.updatePlayerPose`: флаги и поза
    /// уходят всем, когда изменились. Возвращает высоту глаз.
    pub(super) async fn update_pose(
        &self,
        conn: &mut Connection,
        me: &Online,
        now: PoseInput,
    ) -> Result<f64, NetError> {
        let uuid = me.entry.uuid;
        let (feet, shown, old, sleeping) = {
            let players = self.hub.players.lock().unwrap();
            let Some(p) = players.get(&uuid) else {
                return Ok(EYE_HEIGHT);
            };
            (p.pos, p.shown, p.pose, p.sleeping.is_some())
        };
        let was = shown & SWIMMING_FLAG != 0;
        let mut swimming = now.sprinting
            && !now.flying
            && !now.riding
            && if was {
                now.in_water
            } else {
                now.under_water
                    && self
                        .fluid_kind(feet.map(|v| v.floor() as i32))
                        .is_some_and(|kind| kind == crate::fluids::Kind::Water)
            };
        if swimming != was
            && self.veto(Event::EntityToggleSwim, uuid, || {
                u8::from(swimming).to_string()
            })
        {
            swimming = was;
        }
        let flags = player_flags(now.sneaking, now.sprinting, now.gliding, now.burning)
            | if swimming { SWIMMING_FLAG } else { 0 }
            // `ServerPlayer.updateInvisibilityStatus`: наблюдатель невидим.
            | if now.free { INVISIBLE_FLAG } else { 0 };
        let wanted = if sleeping {
            POSE_SLEEPING
        } else if swimming {
            POSE_SWIMMING
        } else if now.gliding {
            POSE_GLIDING
        } else if now.spinning {
            POSE_SPINNING
        } else if now.sneaking && !now.flying {
            POSE_CROUCHING
        } else {
            POSE_STANDING
        };
        let fits = |pose: u8| {
            let (width, height, _) = pose_size(pose);
            crate::mobs::box_free(feet, width, height, &|c| self.shape_at(self.block(c), c))
        };
        let pose = if let Some(fixed) = now.fixed {
            fixed
        } else if now.free || now.riding || fits(wanted) {
            wanted
        } else if !fits(POSE_SWIMMING) {
            old
        } else if fits(POSE_CROUCHING) {
            POSE_CROUCHING
        } else {
            POSE_SWIMMING
        };
        if flags != shown {
            if let Some(p) = self.hub.players.lock().unwrap().get_mut(&uuid) {
                p.shown = flags;
            }
            self.send_pose(conn, me, flags).await?;
        }
        if pose != old {
            if self.event_listens(Event::EntityPoseChange) {
                self.sync_player_event(Event::EntityPoseChange, uuid, || pose.to_string());
            }
            if let Some(p) = self.hub.players.lock().unwrap().get_mut(&uuid) {
                p.pose = pose;
            }
            // Сон рассылает `set_entity_sleeping` вместе с местом кровати.
            if !sleeping {
                let packet = chunkwake_protocol::inventory::set_entity_pose(
                    self.ids.set_entity_data,
                    me.entity_id,
                    pose,
                );
                conn.send(&packet).await?;
                self.hub.send(Some(uuid), packet);
            }
        }
        Ok(pose_size(pose).2)
    }

    /// Душит ли блок голову, и до какой высоты: `BlockState.isSuffocating`.
    pub(crate) fn suffocating(&self, state: Option<u32>, cell: [i32; 3]) -> Option<f64> {
        if self.environment_kind(state) & crate::environment::WALL == 0 {
            return None;
        }
        self.shape_at(state, cell)
            .iter()
            .map(|b| b[4])
            .reduce(f64::max)
    }

    /// Гасит элитры, если их сняли, игрок на земле, мёртв или включил креативный полёт.
    pub(super) async fn refresh_glide(
        &self,
        conn: &mut Connection,
        me: &Online,
        state: &PlayerState,
        sneaking: bool,
        flying: bool,
        gliding: &mut bool,
    ) -> Result<(), NetError> {
        if !*gliding {
            return Ok(());
        }
        let ground = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&me.entry.uuid)
            .is_some_and(|p| p.on_ground);
        if state.vitals.dead || ground || flying || !self.wearing_elytra(&state.inv) {
            if self.veto(Event::EntityToggleGlide, me.entry.uuid, || "0".into()) {
                return Ok(());
            }
            *gliding = false;
            self.mark_gliding(me.entry.uuid, false);
            let burning = self
                .hub
                .players
                .lock()
                .unwrap()
                .get(&me.entry.uuid)
                .is_some_and(|p| p.burning);
            self.send_pose(
                conn,
                me,
                player_flags(sneaking, state.vitals.sprinting, false, burning),
            )
            .await?;
        }
        Ok(())
    }
}
