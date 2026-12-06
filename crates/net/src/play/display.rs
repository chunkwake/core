//! Display/interaction-сущности: место, поворот, компоненты и хитбокс.
//!
//! Индексы `SynchedEntityData` посчитаны от конца полей `Entity` (0..=7):
//! у `Display` 8..=22, у `ItemDisplay` 23/24, у `BlockDisplay` 23, у
//! `TextDisplay` 23..=27, у `Interaction` 8..=10.

use super::*;

const ITEM_DISPLAY_ITEM: u8 = 23;
const ITEM_DISPLAY_TRANSFORM: u8 = 24;
const BLOCK_DISPLAY_BLOCK: u8 = 23;
const TEXT_DISPLAY_TEXT: u8 = 23;
const TEXT_DISPLAY_LINE_WIDTH: u8 = 24;
const TEXT_DISPLAY_BACKGROUND: u8 = 25;
const TEXT_DISPLAY_OPACITY: u8 = 26;
const TEXT_DISPLAY_FLAGS: u8 = 27;
const INTERACTION_WIDTH: u8 = 8;
const INTERACTION_HEIGHT: u8 = 9;
const INTERACTION_RESPONSIVE: u8 = 10;

/// `TextDisplay`: бит прозрачности фона по умолчанию.
const TEXT_DEFAULT_BACKGROUND: i32 = 1 << 30;
/// `TextDisplay.INITIAL_LINE_WIDTH`.
const TEXT_LINE_WIDTH: i32 = 200;
/// `TextDisplay.INITIAL_TEXT_OPACITY`.
const TEXT_OPACITY: i8 = -1;

/// `Display`/`Interaction`: без физики и ИИ. Компоненты хранятся, чтобы
/// плагины могли читать их обратно и чтобы клиенты получали изменения.
#[derive(Clone, Debug)]
pub struct DisplayEntity {
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// Ключ вида (`minecraft:item_display`).
    pub kind: &'static str,
    item: Slot,
    item_transform: u8,
    block: i32,
    text: serde_json::Value,
    line_width: i32,
    background: i32,
    opacity: i8,
    flags: u8,
    interaction_width: f32,
    interaction_height: f32,
    responsive: bool,
    interpolation_duration: i32,
    interpolation_delay: i32,
    teleport_duration: i32,
    translation: [f32; 3],
    scale: [f32; 3],
    left_rotation: [f32; 4],
    right_rotation: [f32; 4],
    billboard: u8,
    brightness: i32,
    view_range: f32,
    shadow_radius: f32,
    shadow_strength: f32,
    display_width: f32,
    display_height: f32,
    glow: i32,
}

impl DisplayEntity {
    fn new(kind: &'static str, pos: [f64; 3], yaw: f32, air: i32) -> Self {
        Self {
            pos,
            yaw,
            pitch: 0.0,
            kind,
            item: None,
            item_transform: 0,
            block: air,
            text: serde_json::json!({"text": ""}),
            line_width: TEXT_LINE_WIDTH,
            background: TEXT_DEFAULT_BACKGROUND,
            opacity: TEXT_OPACITY,
            flags: 0,
            interaction_width: 1.0,
            interaction_height: 1.0,
            responsive: true,
            interpolation_duration: 0,
            interpolation_delay: 0,
            teleport_duration: 0,
            translation: [0.0; 3],
            scale: [1.0; 3],
            left_rotation: [0.0, 0.0, 0.0, 1.0],
            right_rotation: [0.0, 0.0, 0.0, 1.0],
            billboard: 0,
            brightness: -1,
            view_range: 1.0,
            shadow_radius: 0.0,
            shadow_strength: 1.0,
            display_width: 0.0,
            display_height: 0.0,
            glow: -1,
        }
    }

    fn is_interaction(&self) -> bool {
        self.kind == "minecraft:interaction"
    }

    /// Все поля `SynchedEntityData` для спавна и полной пересылки.
    fn fields(&self) -> Vec<(u8, play::Meta)> {
        if self.is_interaction() {
            return vec![
                (INTERACTION_WIDTH, play::Meta::Float(self.interaction_width)),
                (
                    INTERACTION_HEIGHT,
                    play::Meta::Float(self.interaction_height),
                ),
                (INTERACTION_RESPONSIVE, play::Meta::Bool(self.responsive)),
            ];
        }
        let mut out = vec![
            (8, play::Meta::Int(self.interpolation_delay)),
            (9, play::Meta::Int(self.interpolation_duration)),
            (10, play::Meta::Int(self.teleport_duration)),
            (11, play::Meta::Vector3(self.translation)),
            (12, play::Meta::Vector3(self.scale)),
            (13, play::Meta::Quaternion(self.left_rotation)),
            (14, play::Meta::Quaternion(self.right_rotation)),
            (15, play::Meta::Byte(self.billboard)),
            (16, play::Meta::Int(self.brightness)),
            (17, play::Meta::Float(self.view_range)),
            (18, play::Meta::Float(self.shadow_radius)),
            (19, play::Meta::Float(self.shadow_strength)),
            (20, play::Meta::Float(self.display_width)),
            (21, play::Meta::Float(self.display_height)),
            (22, play::Meta::Int(self.glow)),
        ];
        match self.kind {
            "minecraft:item_display" => {
                out.push((ITEM_DISPLAY_ITEM, play::Meta::Slot(self.item)));
                out.push((
                    ITEM_DISPLAY_TRANSFORM,
                    play::Meta::Byte(self.item_transform),
                ));
            }
            "minecraft:block_display" => {
                out.push((BLOCK_DISPLAY_BLOCK, play::Meta::Int(self.block)));
            }
            "minecraft:text_display" => {
                out.push((TEXT_DISPLAY_TEXT, play::Meta::Component(self.text.clone())));
                out.push((TEXT_DISPLAY_LINE_WIDTH, play::Meta::Int(self.line_width)));
                out.push((TEXT_DISPLAY_BACKGROUND, play::Meta::Int(self.background)));
                out.push((TEXT_DISPLAY_OPACITY, play::Meta::Byte(self.opacity as u8)));
                out.push((TEXT_DISPLAY_FLAGS, play::Meta::Byte(self.flags)));
            }
            _ => {}
        }
        out
    }

    fn transformation(&self) -> [f32; 14] {
        let mut out = [0.0; 14];
        out[..3].copy_from_slice(&self.translation);
        out[3..6].copy_from_slice(&self.scale);
        out[6..10].copy_from_slice(&self.left_rotation);
        out[10..].copy_from_slice(&self.right_rotation);
        out
    }
}

fn float_line(values: &[f32]) -> String {
    values
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join(" ")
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
        let air = self
            .survival
            .block_defaults
            .get("minecraft:air")
            .copied()
            .unwrap_or(0) as i32;
        let display = display::DisplayEntity::new(kind, pos, yaw, air);
        let range = self.tracking_range(entity_type);
        self.sim().displays.lock().unwrap().insert(id, display);
        let packets = self.display_spawn(id)?;
        self.hub.spawn_tracked(Tracked { id, pos, range }, packets);
        Some(id)
    }

    pub(super) fn display_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let displays = self.sim().displays.lock().unwrap();
        let d = displays.get(&id)?;
        let entity_type = *self.survival.entity_types.get(d.kind)?;
        Some(vec![
            play::add_entity_moving(
                self.ids.add_entity,
                id,
                Uuid::from_u128(id as u128),
                entity_type,
                d.pos,
                [0.0; 3],
                d.yaw,
                d.pitch,
                0,
            ),
            play::entity_meta(self.ids.set_entity_data, id, &d.fields()),
        ])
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

    /// `entity display <id> <field> [value…]`: чтение или запись компонента.
    pub(super) fn display_request(&self, f: &[&str]) -> String {
        let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
            return String::new();
        };
        let Some(field) = f.get(2).copied() else {
            return String::new();
        };
        let value = f.get(3..).map_or_else(String::new, |rest| rest.join(" "));
        if value.is_empty() {
            self.display_get(id, field)
        } else {
            u8::from(self.display_set(id, field, &value)).to_string()
        }
    }

    fn display_get(&self, id: i32, field: &str) -> String {
        let displays = self.sim().displays.lock().unwrap();
        let Some(d) = displays.get(&id) else {
            return String::new();
        };
        match field {
            "item" if d.kind == "minecraft:item_display" => d.item.map_or_else(String::new, |s| {
                crate::stack_nbt::to_line(s, self.item_name(s.item))
            }),
            "itemtransform" if d.kind == "minecraft:item_display" => d.item_transform.to_string(),
            "block" if d.kind == "minecraft:block_display" => d.block.to_string(),
            "text" if d.kind == "minecraft:text_display" => d.text.to_string(),
            "linewidth" if d.kind == "minecraft:text_display" => d.line_width.to_string(),
            "background" if d.kind == "minecraft:text_display" => d.background.to_string(),
            "opacity" if d.kind == "minecraft:text_display" => i32::from(d.opacity).to_string(),
            "flags" if d.kind == "minecraft:text_display" => d.flags.to_string(),
            "iwidth" if d.is_interaction() => d.interaction_width.to_string(),
            "iheight" if d.is_interaction() => d.interaction_height.to_string(),
            "responsive" if d.is_interaction() => u8::from(d.responsive).to_string(),
            "intduration" if !d.is_interaction() => d.interpolation_duration.to_string(),
            "intdelay" if !d.is_interaction() => d.interpolation_delay.to_string(),
            "teleport" if !d.is_interaction() => d.teleport_duration.to_string(),
            "transformation" if !d.is_interaction() => float_line(&d.transformation()),
            "billboard" if !d.is_interaction() => d.billboard.to_string(),
            "brightness" if !d.is_interaction() => d.brightness.to_string(),
            "viewrange" if !d.is_interaction() => d.view_range.to_string(),
            "shadowradius" if !d.is_interaction() => d.shadow_radius.to_string(),
            "shadowstrength" if !d.is_interaction() => d.shadow_strength.to_string(),
            "dwidth" if !d.is_interaction() => d.display_width.to_string(),
            "dheight" if !d.is_interaction() => d.display_height.to_string(),
            "glow" if !d.is_interaction() => d.glow.to_string(),
            _ => String::new(),
        }
    }

    fn display_set(&self, id: i32, field: &str, value: &str) -> bool {
        let mut displays = self.sim().displays.lock().unwrap();
        let Some(d) = displays.get_mut(&id) else {
            return false;
        };
        let update: Option<Vec<(u8, play::Meta)>> = if d.is_interaction() {
            match field {
                "iwidth" => value.parse().ok().map(|v| {
                    d.interaction_width = v;
                    vec![(INTERACTION_WIDTH, play::Meta::Float(v))]
                }),
                "iheight" => value.parse().ok().map(|v| {
                    d.interaction_height = v;
                    vec![(INTERACTION_HEIGHT, play::Meta::Float(v))]
                }),
                "responsive" => {
                    let on = value != "0";
                    d.responsive = on;
                    Some(vec![(INTERACTION_RESPONSIVE, play::Meta::Bool(on))])
                }
                _ => None,
            }
        } else {
            match field {
                "intduration" => value.parse().ok().map(|v| {
                    d.interpolation_duration = v;
                    vec![(9, play::Meta::Int(v))]
                }),
                "intdelay" => value.parse().ok().map(|v| {
                    d.interpolation_delay = v;
                    vec![(8, play::Meta::Int(v))]
                }),
                "teleport" => value.parse().ok().map(|v| {
                    d.teleport_duration = v;
                    vec![(10, play::Meta::Int(v))]
                }),
                "transformation" => parse_floats(value, 14).map(|v| {
                    d.translation.copy_from_slice(&v[..3]);
                    d.scale.copy_from_slice(&v[3..6]);
                    d.left_rotation.copy_from_slice(&v[6..10]);
                    d.right_rotation.copy_from_slice(&v[10..]);
                    vec![
                        (11, play::Meta::Vector3(d.translation)),
                        (12, play::Meta::Vector3(d.scale)),
                        (13, play::Meta::Quaternion(d.left_rotation)),
                        (14, play::Meta::Quaternion(d.right_rotation)),
                    ]
                }),
                "billboard" => value.parse().ok().map(|v| {
                    d.billboard = v;
                    vec![(15, play::Meta::Byte(v))]
                }),
                "brightness" => value.parse().ok().map(|v| {
                    d.brightness = v;
                    vec![(16, play::Meta::Int(v))]
                }),
                "viewrange" => value.parse().ok().map(|v| {
                    d.view_range = v;
                    vec![(17, play::Meta::Float(v))]
                }),
                "shadowradius" => value.parse().ok().map(|v| {
                    d.shadow_radius = v;
                    vec![(18, play::Meta::Float(v))]
                }),
                "shadowstrength" => value.parse().ok().map(|v| {
                    d.shadow_strength = v;
                    vec![(19, play::Meta::Float(v))]
                }),
                "dwidth" => value.parse().ok().map(|v| {
                    d.display_width = v;
                    vec![(20, play::Meta::Float(v))]
                }),
                "dheight" => value.parse().ok().map(|v| {
                    d.display_height = v;
                    vec![(21, play::Meta::Float(v))]
                }),
                "glow" => value.parse().ok().map(|v| {
                    d.glow = v;
                    vec![(22, play::Meta::Int(v))]
                }),
                "item" if d.kind == "minecraft:item_display" => {
                    let slot = if value == "-" {
                        None
                    } else {
                        crate::stack_nbt::from_line(value, |name| self.item_id(name))
                    };
                    d.item = slot;
                    Some(vec![(ITEM_DISPLAY_ITEM, play::Meta::Slot(slot))])
                }
                "itemtransform" if d.kind == "minecraft:item_display" => {
                    value.parse().ok().map(|v| {
                        d.item_transform = v;
                        vec![(ITEM_DISPLAY_TRANSFORM, play::Meta::Byte(v))]
                    })
                }
                "block" if d.kind == "minecraft:block_display" => value.parse().ok().map(|v| {
                    d.block = v;
                    vec![(BLOCK_DISPLAY_BLOCK, play::Meta::Int(v))]
                }),
                "text" if d.kind == "minecraft:text_display" => {
                    let text = serde_json::from_str(value)
                        .unwrap_or_else(|_| serde_json::json!({"text": value}));
                    d.text = text;
                    Some(vec![(
                        TEXT_DISPLAY_TEXT,
                        play::Meta::Component(d.text.clone()),
                    )])
                }
                "linewidth" if d.kind == "minecraft:text_display" => value.parse().ok().map(|v| {
                    d.line_width = v;
                    vec![(TEXT_DISPLAY_LINE_WIDTH, play::Meta::Int(v))]
                }),
                "background" if d.kind == "minecraft:text_display" => value.parse().ok().map(|v| {
                    d.background = v;
                    vec![(TEXT_DISPLAY_BACKGROUND, play::Meta::Int(v))]
                }),
                "opacity" if d.kind == "minecraft:text_display" => value.parse().ok().map(|v| {
                    d.opacity = v;
                    vec![(TEXT_DISPLAY_OPACITY, play::Meta::Byte(v as u8))]
                }),
                "flags" if d.kind == "minecraft:text_display" => value.parse().ok().map(|v| {
                    d.flags = v;
                    vec![(TEXT_DISPLAY_FLAGS, play::Meta::Byte(v))]
                }),
                _ => None,
            }
        };
        drop(displays);
        let Some(fields) = update else {
            return false;
        };
        self.hub
            .send_about(id, play::entity_meta(self.ids.set_entity_data, id, &fields));
        true
    }
}

fn parse_floats(value: &str, count: usize) -> Option<Vec<f32>> {
    let out: Option<Vec<f32>> = value
        .split_whitespace()
        .map(|v| v.parse::<f32>().ok())
        .collect();
    out.filter(|v| v.len() == count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_transformation_is_identity() {
        let d = DisplayEntity::new("minecraft:item_display", [0.0; 3], 0.0, 0);
        assert_eq!(
            d.transformation(),
            [
                0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0
            ]
        );
    }

    #[test]
    fn text_defaults_match_vanilla() {
        let d = DisplayEntity::new("minecraft:text_display", [0.0; 3], 0.0, 0);
        assert_eq!(d.line_width, 200);
        assert_eq!(d.background, 0x4000_0000);
        assert_eq!(d.opacity, -1);
        assert_eq!(d.flags, 0);
    }

    #[test]
    fn interaction_default_hitbox_is_one_cube() {
        let d = DisplayEntity::new("minecraft:interaction", [0.0; 3], 0.0, 0);
        assert_eq!(d.interaction_width, 1.0);
        assert_eq!(d.interaction_height, 1.0);
        assert!(d.responsive);
    }

    #[test]
    fn display_indices_do_not_collide() {
        let item = DisplayEntity::new("minecraft:item_display", [0.0; 3], 0.0, 0);
        let block = DisplayEntity::new("minecraft:block_display", [0.0; 3], 0.0, 0);
        let text = DisplayEntity::new("minecraft:text_display", [0.0; 3], 0.0, 0);
        assert_eq!(item.fields().len(), 17);
        assert_eq!(block.fields().len(), 16);
        assert_eq!(text.fields().len(), 20);
    }
}
