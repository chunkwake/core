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

#[chunkwake_units::own_unit]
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
            responsive: false,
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
                out.push((BLOCK_DISPLAY_BLOCK, play::Meta::BlockState(self.block)));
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

#[own_unit]
impl PlayPlan {
    pub(super) fn summon_display(
        &self,
        kind: &'static str,
        pos: [f64; 3],
        yaw: f32,
    ) -> Option<i32> {
        self.add_display(self.blank_display(kind, pos, yaw), None)
    }

    pub(super) fn display_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let displays = self.sim().displays.lock().unwrap();
        let d = displays.get(&id)?;
        let entity_type = *self.survival.entity_types.get(d.kind)?;
        Some(vec![
            play::add_entity_moving(
                self.ids.add_entity,
                id,
                self.native_uuid(id),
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
                    vec![(BLOCK_DISPLAY_BLOCK, play::Meta::BlockState(v))]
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

const BILLBOARDS: [&str; 4] = ["fixed", "vertical", "horizontal", "center"];
/// `ItemDisplayContext` по номеру.
const ITEM_CONTEXTS: [&str; 10] = [
    "none",
    "thirdperson_lefthand",
    "thirdperson_righthand",
    "firstperson_lefthand",
    "firstperson_righthand",
    "head",
    "gui",
    "ground",
    "fixed",
    "on_shelf",
];
/// `TextDisplay.FLAG_*`: ключ NBT и бит.
const TEXT_FLAGS: [(&str, u8); 3] = [("shadow", 1), ("see_through", 2), ("default_background", 4)];
const ALIGN_LEFT: u8 = 8;
const ALIGN_RIGHT: u8 = 16;

fn floats(values: &[f32]) -> Tag {
    Tag::List(values.iter().map(|v| Tag::Float(*v)).collect())
}

/// Список чисел любого вида длиной ровно `N`.
fn read_floats<const N: usize>(tag: Option<&Tag>) -> Option<[f32; N]> {
    let list = tag?.as_list()?;
    let values: Vec<f32> = list
        .iter()
        .filter_map(commands::snbt::number)
        .map(|v| v as f32)
        .collect();
    values.try_into().ok()
}

/// `ExtraCodecs.QUATERNIONF`: четыре числа или `{angle, axis}`.
fn read_quaternion(tag: Option<&Tag>) -> Option<[f32; 4]> {
    if let Some(Tag::Compound(c)) = tag {
        let angle = c.get("angle").and_then(commands::snbt::number)? as f32;
        let axis = read_floats::<3>(c.get("axis"))?;
        let len = axis.iter().map(|v| v * v).sum::<f32>().sqrt();
        if len == 0.0 {
            return None;
        }
        let (sin, cos) = (angle / 2.0).sin_cos();
        let k = sin / len;
        return Some([axis[0] * k, axis[1] * k, axis[2] * k, cos]);
    }
    read_floats::<4>(tag)
}

type Mat3 = [[f64; 3]; 3];

/// Собственные векторы симметричной матрицы (вращения Якоби), столбцами.
fn eigenvectors(mut a: Mat3) -> Mat3 {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..16 {
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if a[p][q].abs() < 1e-14 {
                continue;
            }
            let theta = 0.5 * (2.0 * a[p][q]).atan2(a[q][q] - a[p][p]);
            let (s, c) = theta.sin_cos();
            for row in &mut a {
                let (x, y) = (row[p], row[q]);
                row[p] = c * x - s * y;
                row[q] = s * x + c * y;
            }
            #[allow(clippy::needless_range_loop)]
            for k in 0..3 {
                let (x, y) = (a[p][k], a[q][k]);
                a[p][k] = c * x - s * y;
                a[q][k] = s * x + c * y;
            }
            for row in &mut v {
                let (x, y) = (row[p], row[q]);
                row[p] = c * x - s * y;
                row[q] = s * x + c * y;
            }
        }
    }
    v
}

fn det(m: &Mat3) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// Кватернион матрицы поворота.
fn quaternion(m: &Mat3) -> [f32; 4] {
    let trace = m[0][0] + m[1][1] + m[2][2];
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [
            (m[2][1] - m[1][2]) / s,
            (m[0][2] - m[2][0]) / s,
            (m[1][0] - m[0][1]) / s,
            s / 4.0,
        ]
    } else {
        // Наибольший диагональный элемент: делить на малое нельзя.
        let i = (0..3).fold(0, |b, i| if m[i][i] > m[b][b] { i } else { b });
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        let s = (1.0 + m[i][i] - m[j][j] - m[k][k]).max(0.0).sqrt() * 2.0;
        let mut q = [0.0; 4];
        q[i] = s / 4.0;
        q[j] = (m[j][i] + m[i][j]) / s;
        q[k] = (m[k][i] + m[i][k]) / s;
        q[3] = (m[k][j] - m[j][k]) / s;
        q
    };
    q.map(|v| v as f32)
}

/// Смещение, левый поворот, масштаб, правый поворот.
type Transform = ([f32; 3], [f32; 4], [f32; 3], [f32; 4]);

/// `Transformation(Matrix4f)`: матрица 4×4 построчно раскладывается (SVD) на
/// смещение, поворот, масштаб и второй поворот.
fn decompose(m: &[f32; 16]) -> Transform {
    let w = if m[15] == 0.0 { 1.0 } else { f64::from(m[15]) };
    let at = |r: usize, c: usize| f64::from(m[r * 4 + c]) / w;
    let a: Mat3 = std::array::from_fn(|r| std::array::from_fn(|c| at(r, c)));
    // AᵀA = V·S²·Vᵀ, столбцы A·V — направления левого поворота.
    let ata: Mat3 =
        std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[k][r] * a[k][c]).sum()));
    let mut v = eigenvectors(ata);
    if det(&v) < 0.0 {
        v.iter_mut().for_each(|row| row[2] = -row[2]);
    }
    let av: Mat3 =
        std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * v[k][c]).sum()));
    let mut scale: [f64; 3] =
        std::array::from_fn(|c| (0..3).map(|r| av[r][c] * av[r][c]).sum::<f64>().sqrt());
    // Сплющенная ось направления не имеет: её достраивает перпендикуляр.
    let mut axes: Vec<[f64; 3]> = Vec::with_capacity(3);
    let mut u = [[0.0; 3]; 3];
    let mut order = [0, 1, 2];
    order.sort_by(|a, b| scale[*b].total_cmp(&scale[*a]));
    for c in order {
        let axis = if scale[c] > 1e-9 {
            std::array::from_fn(|r| av[r][c] / scale[c])
        } else {
            perpendicular(&axes)
        };
        for r in 0..3 {
            u[r][c] = axis[r];
        }
        axes.push(axis);
    }
    // Отражение уходит в знак масштаба: поворот обязан остаться поворотом.
    if det(&u) < 0.0 {
        u.iter_mut().for_each(|row| row[2] = -row[2]);
        scale[2] = -scale[2];
    }
    let vt: Mat3 = std::array::from_fn(|r| std::array::from_fn(|c| v[c][r]));
    (
        std::array::from_fn(|r| at(r, 3) as f32),
        quaternion(&u),
        scale.map(|v| v as f32),
        quaternion(&vt),
    )
}

/// Единичный вектор, перпендикулярный уже найденным осям.
fn perpendicular(axes: &[[f64; 3]]) -> [f64; 3] {
    let mut best = ([0.0; 3], 0.0);
    for i in 0..3 {
        let mut e = [0.0; 3];
        e[i] = 1.0;
        for axis in axes {
            let dot: f64 = (0..3).map(|k| e[k] * axis[k]).sum();
            (0..3).for_each(|k| e[k] -= dot * axis[k]);
        }
        let len = e.iter().map(|v| v * v).sum::<f64>().sqrt();
        if len > best.1 {
            best = (e.map(|v| v / len), len);
        }
    }
    best.0
}

#[own_unit]
impl PlayPlan {
    /// `Display.addAdditionalSaveData` и `Interaction.addAdditionalSaveData`.
    pub(super) fn display_nbt(&self, id: i32, d: &DisplayEntity) -> Compound {
        let mut c = shared::entity_head(
            d.kind,
            self.native_uuid(id),
            d.pos,
            [0.0; 3],
            (d.yaw, d.pitch),
        );
        let mut put = |key: &str, tag: Tag| {
            c.insert(key.into(), tag);
        };
        if d.is_interaction() {
            put("width", Tag::Float(d.interaction_width));
            put("height", Tag::Float(d.interaction_height));
            put("response", Tag::Byte(i8::from(d.responsive)));
            return c;
        }
        let mut transformation = Compound::new();
        transformation.insert("translation".into(), floats(&d.translation));
        transformation.insert("left_rotation".into(), floats(&d.left_rotation));
        transformation.insert("scale".into(), floats(&d.scale));
        transformation.insert("right_rotation".into(), floats(&d.right_rotation));
        put("transformation", Tag::Compound(transformation));
        let billboard = BILLBOARDS
            .get(d.billboard as usize)
            .unwrap_or(&BILLBOARDS[0]);
        put("billboard", Tag::String((*billboard).to_owned()));
        put("interpolation_duration", Tag::Int(d.interpolation_duration));
        put("teleport_duration", Tag::Int(d.teleport_duration));
        put("view_range", Tag::Float(d.view_range));
        put("shadow_radius", Tag::Float(d.shadow_radius));
        put("shadow_strength", Tag::Float(d.shadow_strength));
        put("width", Tag::Float(d.display_width));
        put("height", Tag::Float(d.display_height));
        put("glow_color_override", Tag::Int(d.glow));
        if d.brightness != -1 {
            // `Brightness.pack`: блок в битах 4–7, небо в 20–23.
            let mut brightness = Compound::new();
            brightness.insert("block".into(), Tag::Int(d.brightness >> 4 & 15));
            brightness.insert("sky".into(), Tag::Int(d.brightness >> 20 & 15));
            put("brightness", Tag::Compound(brightness));
        }
        match d.kind {
            "minecraft:item_display" => {
                if let Some(s) = d.item
                    && let Some(item) = crate::stack_nbt::to_nbt(s, self.item_name(s.item))
                {
                    put("item", Tag::Compound(item));
                }
                let context = ITEM_CONTEXTS
                    .get(d.item_transform as usize)
                    .unwrap_or(&ITEM_CONTEXTS[0]);
                put("item_display", Tag::String((*context).to_owned()));
            }
            "minecraft:block_display" => {
                let state = d.block as u32;
                let mut block = Compound::new();
                block.insert(
                    "Name".into(),
                    Tag::String(self.state_name(state).to_owned()),
                );
                let props = self.survival.placement.props(state);
                if !props.is_empty() {
                    let props = props
                        .iter()
                        .map(|(k, v)| (k.to_string(), Tag::String(v.to_string())))
                        .collect();
                    block.insert("Properties".into(), Tag::Compound(props));
                }
                put("block_state", Tag::Compound(block));
            }
            _ => {
                put("text", crate::stack_nbt::json_to_tag(&d.text));
                put("line_width", Tag::Int(d.line_width));
                put("background", Tag::Int(d.background));
                put("text_opacity", Tag::Byte(d.opacity));
                for (key, bit) in TEXT_FLAGS {
                    put(key, Tag::Byte(i8::from(d.flags & bit != 0)));
                }
                let align = match d.flags & (ALIGN_LEFT | ALIGN_RIGHT) {
                    ALIGN_LEFT => "left",
                    ALIGN_RIGHT => "right",
                    _ => "center",
                };
                put("alignment", Tag::String(align.into()));
            }
        }
        c
    }

    /// `Display.readAdditionalSaveData`: чего нет в NBT — по умолчанию.
    fn read_display(&self, d: &mut DisplayEntity, c: &Compound) {
        let float = |key: &str, default: f32| {
            c.get(key)
                .and_then(commands::snbt::number)
                .map_or(default, |v| v as f32)
        };
        let int = |key: &str, default: i32| {
            c.get(key)
                .and_then(commands::snbt::number)
                .map_or(default, |v| v as i64 as i32)
        };
        let text = |key: &str| c.get(key).and_then(Tag::as_str);
        if let Some(rot) = read_floats::<2>(c.get("Rotation")) {
            (d.yaw, d.pitch) = (rot[0], rot[1]);
        }
        if d.is_interaction() {
            d.interaction_width = float("width", 1.0);
            d.interaction_height = float("height", 1.0);
            d.responsive = int("response", 0) != 0;
            return;
        }
        (d.translation, d.left_rotation, d.scale, d.right_rotation) = match c.get("transformation")
        {
            Some(Tag::Compound(t)) => {
                let parts = (
                    read_floats::<3>(t.get("translation")),
                    read_quaternion(t.get("left_rotation")),
                    read_floats::<3>(t.get("scale")),
                    read_quaternion(t.get("right_rotation")),
                );
                match parts {
                    (Some(a), Some(b), Some(c), Some(d)) => (a, b, c, d),
                    _ => (d.translation, d.left_rotation, d.scale, d.right_rotation),
                }
            }
            Some(list) => match read_floats::<16>(Some(list)) {
                Some(m) => decompose(&m),
                None => (d.translation, d.left_rotation, d.scale, d.right_rotation),
            },
            None => (
                [0.0; 3],
                [0.0, 0.0, 0.0, 1.0],
                [1.0; 3],
                [0.0, 0.0, 0.0, 1.0],
            ),
        };
        d.interpolation_duration = int("interpolation_duration", 0);
        d.interpolation_delay = int("start_interpolation", 0);
        d.teleport_duration = int("teleport_duration", 0).clamp(0, 59);
        d.billboard = text("billboard")
            .and_then(|b| BILLBOARDS.iter().position(|n| *n == b))
            .unwrap_or(0) as u8;
        d.view_range = float("view_range", 1.0);
        d.shadow_radius = float("shadow_radius", 0.0);
        d.shadow_strength = float("shadow_strength", 1.0);
        d.display_width = float("width", 0.0);
        d.display_height = float("height", 0.0);
        d.glow = int("glow_color_override", -1);
        d.brightness = match c.get("brightness") {
            Some(Tag::Compound(b)) => {
                let level = |key: &str| b.get(key).and_then(Tag::as_i64).unwrap_or(0) as i32 & 15;
                level("block") << 4 | level("sky") << 20
            }
            _ => -1,
        };
        match d.kind {
            "minecraft:item_display" => {
                d.item = c
                    .get("item")
                    .and_then(Tag::as_compound)
                    .and_then(|i| crate::stack_nbt::from_nbt(i, |n| self.item_id(n)));
                d.item_transform = text("item_display")
                    .and_then(|v| ITEM_CONTEXTS.iter().position(|n| *n == v))
                    .unwrap_or(0) as u8;
            }
            "minecraft:block_display" => {
                let state = c
                    .get("block_state")
                    .and_then(Tag::as_compound)
                    .and_then(|b| {
                        let name = b.get("Name").and_then(Tag::as_str)?;
                        let mut state = self.parse_state(name)?;
                        if let Some(Tag::Compound(props)) = b.get("Properties") {
                            for (k, v) in props {
                                state = v
                                    .as_str()
                                    .and_then(|v| self.survival.placement.with_prop(state, k, v))
                                    .unwrap_or(state);
                            }
                        }
                        Some(state)
                    });
                d.block = state.or_else(|| self.parse_state("air")).unwrap_or(0) as i32;
            }
            _ => {
                d.text = c.get("text").map_or_else(
                    || serde_json::json!({"text": ""}),
                    crate::stack_nbt::tag_to_json,
                );
                d.line_width = int("line_width", TEXT_LINE_WIDTH);
                d.background = int("background", TEXT_DEFAULT_BACKGROUND);
                d.opacity = int("text_opacity", i32::from(TEXT_OPACITY)) as i8;
                d.flags = TEXT_FLAGS
                    .iter()
                    .filter(|(key, _)| int(key, 0) != 0)
                    .map(|(_, bit)| bit)
                    .sum();
                d.flags |= match text("alignment") {
                    Some("left") => ALIGN_LEFT,
                    Some("right") => ALIGN_RIGHT,
                    _ => 0,
                };
            }
        }
    }

    /// Дисплей или `interaction` из NBT; `None` — другой вид.
    pub(super) fn load_display(&self, kind: &str, pos: [f64; 3], c: &Compound) -> Option<i32> {
        let kind = [
            "minecraft:item_display",
            "minecraft:block_display",
            "minecraft:text_display",
            "minecraft:interaction",
        ]
        .into_iter()
        .find(|k| *k == kind)?;
        let mut display = self.blank_display(kind, pos, 0.0);
        self.read_display(&mut display, c);
        self.add_display(display, entities::nbt_uuid(c.get("UUID")))
    }

    /// `/data merge`: поля из полного NBT и рассылка. `false` — это не дисплей.
    pub(super) fn patch_display(&self, id: i32, c: &Compound) -> bool {
        let Some(mut display) = self.sim().displays.lock().unwrap().get(&id).cloned() else {
            return false;
        };
        self.read_display(&mut display, c);
        let fields = display.fields();
        self.sim().displays.lock().unwrap().insert(id, display);
        self.hub
            .send_about(id, play::entity_meta(self.ids.set_entity_data, id, &fields));
        true
    }

    fn blank_display(&self, kind: &'static str, pos: [f64; 3], yaw: f32) -> DisplayEntity {
        let air = self
            .survival
            .block_defaults
            .get("minecraft:air")
            .copied()
            .unwrap_or(0) as i32;
        DisplayEntity::new(kind, pos, yaw, air)
    }

    fn add_display(&self, display: DisplayEntity, uuid: Option<Uuid>) -> Option<i32> {
        let entity_type = *self.survival.entity_types.get(display.kind)?;
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let tracked = Tracked {
            id,
            pos: display.pos,
            range: self.tracking_range(entity_type),
        };
        self.sim().displays.lock().unwrap().insert(id, display);
        self.note_native(id, uuid.unwrap_or_else(|| Uuid::from_u128(rand::random())));
        let packets = self.display_spawn(id)?;
        self.hub.spawn_tracked(tracked, packets);
        Some(id)
    }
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
        assert!(!d.responsive);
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

    /// Матрица `поворот·масштаб·поворот` из разложения.
    fn compose(t: &Transform) -> [[f64; 3]; 3] {
        let rot = |q: [f32; 4]| {
            let [x, y, z, w] = q.map(f64::from);
            [
                [
                    1.0 - 2.0 * (y * y + z * z),
                    2.0 * (x * y - z * w),
                    2.0 * (x * z + y * w),
                ],
                [
                    2.0 * (x * y + z * w),
                    1.0 - 2.0 * (x * x + z * z),
                    2.0 * (y * z - x * w),
                ],
                [
                    2.0 * (x * z - y * w),
                    2.0 * (y * z + x * w),
                    1.0 - 2.0 * (x * x + y * y),
                ],
            ]
        };
        let (l, r) = (rot(t.1), rot(t.3));
        std::array::from_fn(|i| {
            std::array::from_fn(|j| (0..3).map(|k| l[i][k] * f64::from(t.2[k]) * r[k][j]).sum())
        })
    }

    #[test]
    fn matrix_transformation_is_decomposed_without_loss() {
        let matrices: [[f32; 16]; 5] = [
            [
                1., 0., 0., 0.5, 0., 1., 0., -2., 0., 0., 1., 3., 0., 0., 0., 1.,
            ],
            // Поворот на 90° вокруг Y и разный масштаб.
            [
                0., 0., 2., 0., 0., 3., 0., 0., -0.5, 0., 0., 0., 0., 0., 0., 1.,
            ],
            // Скос: без второго поворота не разложить.
            [
                1., 0.5, 0., 0., 0., 1., 0.25, 0., 0., 0., 1., 0., 0., 0., 0., 1.,
            ],
            // Отражение.
            [
                -1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
            ],
            // Плоская (сплющена по Z).
            [
                1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 0., 0., 0., 0., 0., 1.,
            ],
        ];
        for m in matrices {
            let t = decompose(&m);
            let back = compose(&t);
            for r in 0..3 {
                for c in 0..3 {
                    let want = f64::from(m[r * 4 + c]);
                    assert!((back[r][c] - want).abs() < 1e-5, "{m:?}: {back:?} из {t:?}");
                }
                assert_eq!(t.0[r], m[r * 4 + 3]);
            }
        }
    }

    #[test]
    fn axis_angle_is_a_quaternion() {
        let mut c = Compound::new();
        c.insert("angle".into(), Tag::Float(std::f32::consts::FRAC_PI_2));
        c.insert("axis".into(), floats(&[0.0, 2.0, 0.0]));
        let q = read_quaternion(Some(&Tag::Compound(c))).unwrap();
        let half = std::f32::consts::FRAC_1_SQRT_2;
        for (a, b) in q.iter().zip([0.0, half, 0.0, half]) {
            assert!((a - b).abs() < 1e-6, "{q:?}");
        }
    }
}
