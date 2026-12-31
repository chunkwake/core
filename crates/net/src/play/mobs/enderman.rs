//! Эндермен в мире: взгляды игроков, телепорт и блок в руках.

use super::*;

/// Игрок глазами эндермена: UUID, ноги, рыскание, наклон, маска на голове.
type Looker = (u128, [f64; 3], f32, f32, bool);

/// Событие сущности: частицы телепорта (`LivingEntity.randomTeleport`).
const TELEPORT_PARTICLES: u8 = 46;
/// `levelEvent 2018`: след частиц от старого места к новому.
const TELEPORT_TRAIL: i32 = 2018;

#[own_unit]
impl PlayPlan {
    /// `Enderman.isBeingStaredBy` для всех игроков рядом.
    pub(super) fn enderman_watch(&self, m: &mut Mob, lookers: &[Looker], w: &WorldView<'_>) {
        m.enderman_watched.clear();
        let range = m.follow_range();
        for &(uuid, feet, yaw, pitch, masked) in lookers {
            if masked || mb::dist2(feet, m.pos) > range * range {
                continue;
            }
            let eye = [feet[0], feet[1] + mb::PLAYER_EYE, feet[2]];
            let look = crate::arrows::aim(f64::from(yaw), f64::from(pitch), 0.0);
            if m.meets_gaze(eye, look) && self.clear_line(w, eye, m.eye()) {
                m.enderman_watched.push(uuid);
            }
        }
        // Прощённый взгляд снова злит только после того, как игрок отвернётся.
        if let Some(spared) = m.enderman_spared {
            let before = m.enderman_watched.len();
            m.enderman_watched.retain(|&u| u != spared);
            if m.enderman_watched.len() == before {
                m.enderman_spared = None;
            }
        }
    }

    /// Заказанный телепорт. Возвращает прежнее место, если моб перенёсся.
    pub(super) fn enderman_teleport(&self, m: &mut Mob, w: &WorldView<'_>) -> Option<[f64; 3]> {
        if !std::mem::take(&mut m.enderman_teleport) {
            return None;
        }
        let attempts = std::mem::take(&mut m.enderman_teleport_attempts).max(1);
        if !m.alive() || m.passenger {
            return None;
        }
        let tag = |name: &str| self.survival.block_tags.get(name);
        let (ground, forbidden) = (
            tag("minecraft:entities_can_teleport_to"),
            tag("minecraft:enderman_does_not_teleport_to"),
        );
        let fluid = |q: [i32; 3]| {
            w.block(q)
                .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
        };
        let world = mb::TeleportWorld {
            min_y: self.min_y(),
            ground: &|q| {
                w.block(q)
                    .map(|s| ground.is_some_and(|t| t.contains(self.state_name(s))))
            },
            forbidden: &|q| {
                w.block(q)
                    .is_some_and(|s| forbidden.is_some_and(|t| t.contains(self.state_name(s))))
            },
            liquid: &|q| fluid(q).is_some(),
            wet: &|q| self.water_at(w.block(q)),
            boxes: &|q| self.shape_at(w.block(q), q),
        };
        let spot = (0..attempts).find_map(|_| {
            let to = m.enderman_goal(&mut rand::random);
            m.landing_spot(to, &world)
        })?;
        let from = std::mem::replace(&mut m.pos, spot);
        m.nav.stop();
        if m.enderman_toward.take().is_some() {
            m.enderman_chase = 0;
        }
        Some(from)
    }

    /// Частицы телепорта для тех, кто видит моба.
    pub(super) fn enderman_trail(
        &self,
        id: i32,
        from: [f64; 3],
        to: [f64; 3],
        silent: bool,
    ) -> Vec<(i32, Vec<u8>)> {
        let [old, new] = [from, to].map(|p| p.map(|v| v.floor() as i32));
        let mut out = vec![(
            id,
            inv::entity_event(self.ids.entity_event, id, TELEPORT_PARTICLES),
        )];
        if !silent {
            let packed = mb::pack_difference(old, new);
            out.push((
                id,
                play::level_event(self.ids.level_event, TELEPORT_TRAIL, old, packed, false),
            ));
        }
        out
    }

    /// `EndermanTakeBlockGoal.tick` и `EndermanLeaveBlockGoal.tick`: какой блок
    /// мира сменить. Цель уже сработала.
    pub(super) fn enderman_hands(
        &self,
        m: &mut Mob,
        players: &[mb::Prey],
        w: &WorldView<'_>,
    ) -> Option<([i32; 3], u32)> {
        if !std::mem::take(&mut m.enderman_hands) || !m.alive() {
            return None;
        }
        // Ставит в шаге от себя, берёт в двух.
        let (side, up) = if m.carried_block.is_some() {
            (1.0, 2.0)
        } else {
            (2.0, 3.0)
        };
        let near = |v: f64| (v - side + rand::random::<f64>() * side * 2.0).floor() as i32;
        let (x, z) = (near(m.pos[0]), near(m.pos[2]));
        let y = (m.pos[1] + rand::random::<f64>() * up).floor() as i32;
        let p = [x, y, z];
        let state = w.block(p)?;
        let Some(carried) = m.carried_block else {
            let holdable = self
                .survival
                .block_tags
                .get("minecraft:enderman_holdable")?;
            let name = self.state_name(state);
            if !holdable.contains(name) {
                return None;
            }
            let level = f64::from(y) + 0.5;
            let from = [m.pos[0].floor() + 0.5, level, m.pos[2].floor() + 0.5];
            let to = [f64::from(x) + 0.5, level, f64::from(z) + 0.5];
            let reachable = clear_way(from, to, |q| {
                if q == p {
                    &[]
                } else {
                    self.shape_at(w.block(q), q)
                }
            });
            let default = *self.survival.block_defaults.get(name)?;
            return reachable.then(|| {
                m.carried_block = Some(default as i32);
                (p, AIR)
            });
        };
        let carried = carried as u32;
        let floor = [x, y - 1, z];
        let below = w.block(floor)?;
        let pl = &self.survival.placement;
        let at = |q: [i32; 3]| w.block(q).unwrap_or(0);
        let free = players.iter().all(|h| {
            let gap = |i: usize| {
                h.pos[i] + 0.3 <= f64::from(p[i]) || h.pos[i] - 0.3 >= f64::from(p[i]) + 1.0
            };
            gap(0) || gap(2) || h.pos[1] >= f64::from(y) + 1.0 || h.pos[1] + 1.8 <= f64::from(y)
        });
        let fits = self.state_name(state).ends_with("air")
            && self.state_name(below) != "minecraft:bedrock"
            && self.shape_at(Some(below), floor) == mb::FULL
            && (!pl.support.picky(carried) || pl.support.holds(pl, carried, p, &at));
        (free && fits).then(|| {
            m.carried_block = None;
            (p, carried)
        })
    }

    /// `Enderman.dropCustomDeathLoot`: блок выпадает как от топора с шёлковым
    /// касанием.
    pub(super) fn enderman_block_loot(&self, m: &Mob) -> Vec<Stack> {
        let (Some(state), Some(axe)) = (m.carried_block, self.item_id("minecraft:diamond_axe"))
        else {
            return Vec::new();
        };
        let mut axe = Stack::new(axe, 1);
        if let Some(silk) = chunkwake_protocol::components::enchantment_id("minecraft:silk_touch") {
            axe.extra =
                chunkwake_protocol::components::intern(chunkwake_protocol::components::Extra {
                    enchantments: vec![(silk, 1)],
                    ..Default::default()
                });
        }
        self.block_loot_at(state as u32, Some(axe), None, None, false)
    }
}
