//! Статические display/interaction-сущности: место, поворот и вид.

use super::*;

/// `Display`/`Interaction`: без физики и ИИ, данные компонентов пока не
/// синхронизируются — сущность нужна плагинам для spawn/list/get/remove.
#[derive(Clone, Copy, Debug)]
pub struct DisplayEntity {
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// Ключ вида (`minecraft:item_display`).
    pub kind: &'static str,
}

impl PlayPlan {
    pub(super) fn summon_display(
        &self,
        kind: &'static str,
        pos: [f64; 3],
        yaw: f32,
    ) -> Option<i32> {
        let entity_type = *self.survival.entity_types.get(kind)?;
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let display = display::DisplayEntity {
            pos,
            yaw,
            pitch: 0.0,
            kind,
        };
        let range = self.tracking_range(entity_type);
        self.sim().displays.lock().unwrap().insert(id, display);
        self.hub.spawn_tracked(
            Tracked { id, pos, range },
            vec![play::add_entity_moving(
                self.ids.add_entity,
                id,
                Uuid::from_u128(id as u128),
                entity_type,
                pos,
                [0.0; 3],
                yaw,
                0.0,
                0,
            )],
        );
        Some(id)
    }

    pub(super) fn display_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let displays = self.sim().displays.lock().unwrap();
        let d = displays.get(&id)?;
        let entity_type = *self.survival.entity_types.get(d.kind)?;
        Some(vec![play::add_entity_moving(
            self.ids.add_entity,
            id,
            Uuid::from_u128(id as u128),
            entity_type,
            d.pos,
            [0.0; 3],
            d.yaw,
            d.pitch,
            0,
        )])
    }

    pub(super) fn track_displays(&self, out: &mut Vec<Tracked>) {
        let displays = self.sim().displays.lock().unwrap();
        for (&id, d) in displays.iter() {
            let Some(&entity_type) = self.survival.entity_types.get(d.kind) else {
                continue;
            };
            out.push(Tracked {
                id,
                pos: d.pos,
                range: self.tracking_range(entity_type),
            });
        }
    }

    pub(super) fn plugin_displays(&self) -> Vec<(i32, &'static str, [f64; 3], f32, f32)> {
        self.sim()
            .displays
            .lock()
            .unwrap()
            .iter()
            .map(|(&id, d)| (id, d.kind, d.pos, d.yaw, d.pitch))
            .collect()
    }

    pub(super) fn plugin_display(&self, id: i32) -> Option<(&'static str, [f64; 3], f32, f32)> {
        self.sim()
            .displays
            .lock()
            .unwrap()
            .get(&id)
            .map(|d| (d.kind, d.pos, d.yaw, d.pitch))
    }
}
