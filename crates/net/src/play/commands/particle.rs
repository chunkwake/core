//! `/particle`: пакет `level_particles`.
//!
//! Настройки сложных частиц — SNBT сразу после имени (`dust{color,scale}`),
//! как аргумент `minecraft:particle` в 26.3. У простой частицы лишний `{…}`
//! и битые поля отвечают `particle.invalidOptions`.

use super::Context;
use super::args::{self, Basis};
use super::dispatch::{Call, Outcome, translate};
use super::entity::usage;
use super::selector::Target;
use crate::play::PlayPlan;
use chunkwake_protocol::Writer;
use chunkwake_protocol::inventory::{self, Stack};
use chunkwake_units::own_unit;
use chunkwake_world::nbt::{Compound, Tag};
use serde_json::{Value, json};

/// Ближе 32 блоков частица видна всегда, с `force` — до 512.
const NEAR: f64 = 32.0 * 32.0;
const FAR: f64 = 512.0 * 512.0;

#[own_unit]
impl PlayPlan {
    pub(crate) fn particle_id(&self, name: &str) -> Option<i32> {
        self.particle_types.lock().unwrap().get(name).copied()
    }
}

/// `/particle <name> [pos] [delta speed count] [force|normal] [viewers]`.
pub(super) fn particle(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(token) = input.balanced() else {
        return usage("/particle <name>");
    };
    let Some((raw_name, options)) = split_particle(token) else {
        return failed(
            "particle.invalidOptions",
            vec![Value::String(token.to_owned())],
        );
    };
    let name = args::resource_name(raw_name);
    let Some(id) = ctx.plan.particle_id(&name) else {
        return failed("particle.notFound", vec![Value::String(name)]);
    };
    let body = match particle_options(ctx, &name, options) {
        Ok(body) => body,
        Err(outcome) => return outcome,
    };
    let (origin, yaw, pitch) = look(ctx, call);
    let basis = Basis::from_rotation(yaw, pitch);
    let mut pos = origin;
    let mut delta = [0.0f32; 3];
    let mut speed = 0.0f32;
    let mut count = 0i32;
    if peek_coord(&input) {
        let Some(at) = read_vec(&mut input, origin, basis, args::vec3) else {
            return usage("/particle <name> <pos>");
        };
        pos = at;
        if peek_coord(&input) {
            let Some(spread) = read_vec(&mut input, origin, basis, args::coords3) else {
                return usage("/particle <name> <pos> <delta> <speed> <count>");
            };
            delta = [spread[0] as f32, spread[1] as f32, spread[2] as f32];
            let Some(speed_token) = input.word() else {
                return usage("/particle <name> <pos> <delta> <speed> <count>");
            };
            speed = match speed_token.parse::<f32>() {
                Ok(speed) if speed >= 0.0 && speed.is_finite() => speed,
                _ => {
                    return failed(
                        "argument.float.low",
                        vec![json!(0), json!({"text": speed_token})],
                    );
                }
            };
            let Some(count_token) = input.word() else {
                return usage("/particle <name> <pos> <delta> <speed> <count>");
            };
            count = match count_token.parse::<i32>() {
                Ok(count) if count >= 0 => count,
                _ => {
                    return failed(
                        "argument.integer.low",
                        vec![json!(0), json!({"text": count_token})],
                    );
                }
            };
        } else if !input.is_empty() {
            return usage("/particle <name> <pos> <delta> <speed> <count>");
        }
    } else if !input.is_empty() {
        return usage("/particle <name> [pos]");
    }
    let mut force = false;
    if !input.is_empty() {
        force = match input.word() {
            Some("force") => true,
            Some("normal") => false,
            _ => {
                return usage("/particle <name> <pos> <delta> <speed> <count> <force|normal>");
            }
        };
    }
    let viewers = if input.is_empty() {
        ctx.targets()
            .into_iter()
            .filter(|target| target.game_mode.is_some())
            .collect()
    } else {
        let Some(token) = input.word() else {
            return usage("/particle <name> <pos> <delta> <speed> <count> <mode> <viewers>");
        };
        if !input.is_empty() {
            return usage("/particle <name> <pos> <delta> <speed> <count> <mode> <viewers>");
        }
        match players(ctx, call, token) {
            Ok(list) => list,
            Err(outcome) => return outcome,
        }
    };
    ctx.plan
        .note_particle_body(body.clone().unwrap_or_default());
    let packet = chunkwake_protocol::play::level_particles_with(
        ctx.plan.ids.level_particles,
        id,
        body.as_deref(),
        force,
        pos,
        delta,
        speed,
        count,
    );
    let mut sent = 0;
    for player in &viewers {
        if in_range(player.pos, pos, force) {
            ctx.plan.send_to(player.uuid, packet.clone());
            sent += 1;
        }
    }
    if sent == 0 {
        return failed("commands.particle.failed", Vec::new());
    }
    Outcome::Feedback(translate(
        "commands.particle.success",
        vec![Value::String(name)],
    ))
}

/// Имя и `{snbt}`, если он приклеен к аргументу частицы.
fn split_particle(token: &str) -> Option<(&str, Option<&str>)> {
    let token = token.trim();
    if let Some(start) = token.find('{') {
        if token[..start].is_empty() || !token.ends_with('}') {
            return None;
        }
        return Some((&token[..start], Some(&token[start..])));
    }
    (!token.is_empty()).then_some((token, None))
}

/// Тело пакета по кодеку варианта. `None` — у простой частицы тела нет.
fn particle_options(
    ctx: &Context<'_>,
    name: &str,
    options: Option<&str>,
) -> Result<Option<Vec<u8>>, Outcome> {
    let config = match options {
        None => None,
        Some(text) => match super::snbt::parse_value(text) {
            Some(Tag::Compound(map)) => Some(map),
            _ => return Err(invalid(name)),
        },
    };
    let body = match name {
        "minecraft:block"
        | "minecraft:block_crumble"
        | "minecraft:block_marker"
        | "minecraft:dust_pillar"
        | "minecraft:falling_dust" => block_body(ctx, name, config.as_ref())?,
        "minecraft:item" => item_body(ctx, name, config.as_ref())?,
        "minecraft:vibration" => vibration_body(ctx, name, config.as_ref())?,
        _ => return plain_options(name, config.as_ref()),
    };
    Ok(Some(body))
}

/// Частица из NBT (`{type:…,параметры}`): номер вида и параметры. Виды с
/// блоком, предметом и целью сюда не входят — `None`.
pub(crate) fn plain_particle(plan: &PlayPlan, nbt: &Compound) -> Option<Vec<u8>> {
    let name = args::resource_name(nbt.get("type")?.as_str()?);
    let mut config = nbt.clone();
    config.remove("type");
    let config = (!config.is_empty()).then_some(config);
    let options = plain_options(&name, config.as_ref()).ok()?;
    let mut w = Writer::new();
    w.var_int(plan.particle_id(&name)?);
    w.buf.extend(options.unwrap_or_default());
    Some(w.buf)
}

/// Параметры, которым не нужны ни мир, ни реестры.
fn plain_options(name: &str, config: Option<&Compound>) -> Result<Option<Vec<u8>>, Outcome> {
    let body = match name {
        "minecraft:dust" => dust_body(name, config)?,
        "minecraft:dust_color_transition" => transition_body(name, config)?,
        "minecraft:trail" => trail_option(name, config)?,
        "minecraft:sculk_charge" => float_body(name, config, "roll")?,
        "minecraft:shriek" => {
            let delay = int_field(name, config, "delay", 0, i32::MAX)?;
            var_int_body(delay)
        }
        "minecraft:flash" | "minecraft:tinted_leaves" | "minecraft:entity_effect" => {
            let color = argb_field(name, config, "color")?;
            i32_body(color)
        }
        "minecraft:effect" | "minecraft:instant_effect" => spell_body(name, config)?,
        "minecraft:dragon_breath" => {
            let power = optional_float(name, config, "power", 1.0)?;
            f32_body(power)
        }
        "minecraft:bubble_column_up" => {
            let chance = optional_float(name, config, "pop_chance", 0.5)?;
            if chance > 1.0 {
                return Err(invalid(name));
            }
            f32_body(chance)
        }
        "minecraft:current_down" => f32_body(optional_float(name, config, "radius", 0.5)?),
        "minecraft:geyser" | "minecraft:geyser_plume" => geyser_body(name, config, false)?,
        "minecraft:geyser_base" | "minecraft:geyser_poof" => geyser_body(name, config, true)?,
        _ => {
            if config.is_some() {
                return Err(invalid(name));
            }
            return Ok(None);
        }
    };
    Ok(Some(body))
}

fn dust_body(name: &str, config: Option<&Compound>) -> Result<Vec<u8>, Outcome> {
    let color = rgb_field(name, config, "color")?;
    let scale = scale_field(name, config)?;
    Ok(chunkwake_protocol::play::dust_body(color, scale))
}

fn transition_body(name: &str, config: Option<&Compound>) -> Result<Vec<u8>, Outcome> {
    let from = rgb_field(name, config, "from_color")?;
    let to = rgb_field(name, config, "to_color")?;
    let scale = scale_field(name, config)?;
    let mut w = Writer::new();
    w.i32(from).i32(to).f32(scale);
    Ok(w.buf)
}

fn block_body(
    ctx: &Context<'_>,
    name: &str,
    config: Option<&Compound>,
) -> Result<Vec<u8>, Outcome> {
    let Some(tag) = config.and_then(|c| c.get("block_state")) else {
        return Err(invalid(name));
    };
    let Some(state) = block_state(ctx, tag) else {
        return Err(invalid(name));
    };
    Ok(var_int_body(state))
}

fn item_body(ctx: &Context<'_>, name: &str, config: Option<&Compound>) -> Result<Vec<u8>, Outcome> {
    let Some(tag) = config.and_then(|c| c.get("item")) else {
        return Err(invalid(name));
    };
    let Some(stack) = item_stack(ctx, tag) else {
        return Err(invalid(name));
    };
    let mut w = Writer::new();
    inventory::write_stack_template(&mut w, &stack);
    Ok(w.buf)
}

fn vibration_body(
    ctx: &Context<'_>,
    name: &str,
    config: Option<&Compound>,
) -> Result<Vec<u8>, Outcome> {
    let Some(config) = config else {
        return Err(invalid(name));
    };
    let Some(dest) = config.get("destination").and_then(Tag::as_compound) else {
        return Err(invalid(name));
    };
    let ticks = match config.get("arrival_in_ticks").and_then(Tag::as_i64) {
        Some(n) if (0..=i32::MAX as i64).contains(&n) => n as i32,
        _ => return Err(invalid(name)),
    };
    let kind = dest.get("type").and_then(Tag::as_str).unwrap_or("");
    let mut w = Writer::new();
    match kind {
        "block" | "minecraft:block" => {
            let Some(pos) = dest.get("pos").and_then(int3) else {
                return Err(invalid(name));
            };
            w.var_int(0).i64(pack_block(pos));
        }
        "entity" | "minecraft:entity" => {
            let Some(uuid) = dest.get("source_entity").and_then(entity_uuid) else {
                return Err(invalid(name));
            };
            let Some(offset) = finite_field(Some(dest), "y_offset") else {
                return Err(invalid(name));
            };
            // Нет сущности в мире — ваниль всё равно шлёт пакет, id 0.
            let id = ctx.plan.entity_network_id(uuid).unwrap_or(0);
            w.var_int(1).var_int(id).f32(offset);
        }
        _ => return Err(invalid(name)),
    }
    w.var_int(ticks);
    Ok(w.buf)
}

/// `UUIDUtil`: строка или четыре int `[I; a, b, c, d]`.
fn entity_uuid(tag: &Tag) -> Option<uuid::Uuid> {
    match tag {
        Tag::String(text) => uuid::Uuid::parse_str(text).ok(),
        Tag::IntArray(parts) if parts.len() == 4 => {
            let half = |hi: i32, lo: i32| ((hi as u64) << 32) | u64::from(lo as u32);
            let bits =
                (u128::from(half(parts[0], parts[1])) << 64) | u128::from(half(parts[2], parts[3]));
            Some(uuid::Uuid::from_u128(bits))
        }
        _ => None,
    }
}

fn trail_option(name: &str, config: Option<&Compound>) -> Result<Vec<u8>, Outcome> {
    let Some(config) = config else {
        return Err(invalid(name));
    };
    let Some(target) = config.get("target").and_then(float3) else {
        return Err(invalid(name));
    };
    let Some(color) = config.get("color").and_then(rgb) else {
        return Err(invalid(name));
    };
    let duration = match config.get("duration").and_then(Tag::as_i64) {
        Some(n) if (0..=i32::MAX as i64).contains(&n) => n as i32,
        _ => return Err(invalid(name)),
    };
    Ok(chunkwake_protocol::play::trail_body(
        target, color, duration,
    ))
}

fn spell_body(name: &str, config: Option<&Compound>) -> Result<Vec<u8>, Outcome> {
    let color = match config.and_then(|c| c.get("color")) {
        Some(tag) => rgb(tag).ok_or_else(|| invalid(name))?,
        None => -1,
    };
    let power = optional_float(name, config, "power", 1.0)?;
    let mut w = Writer::new();
    w.i32(color).f32(power);
    Ok(w.buf)
}

fn geyser_body(name: &str, config: Option<&Compound>, impulse: bool) -> Result<Vec<u8>, Outcome> {
    let water = int_field(name, config, "water_blocks", 1, i32::MAX)?;
    let mut w = Writer::new();
    w.i32(water);
    if impulse {
        let burst = finite_field(config, "burst_impulse_base").ok_or_else(|| invalid(name))?;
        w.f32(burst);
    }
    Ok(w.buf)
}

fn float_body(name: &str, config: Option<&Compound>, key: &str) -> Result<Vec<u8>, Outcome> {
    let value = finite_field(config, key).ok_or_else(|| invalid(name))?;
    Ok(f32_body(value))
}

fn block_state(ctx: &Context<'_>, tag: &Tag) -> Option<i32> {
    let spec = match tag {
        Tag::String(text) => text.clone(),
        Tag::Compound(map) => {
            let id = map
                .get("id")
                .or_else(|| map.get("Name"))
                .and_then(Tag::as_str)?;
            let props = map
                .get("properties")
                .or_else(|| map.get("Properties"))
                .and_then(Tag::as_compound);
            match props.filter(|p| !p.is_empty()) {
                None => id.to_owned(),
                Some(props) => {
                    let mut spec = format!("{id}[");
                    for (index, (key, value)) in props.iter().enumerate() {
                        if index > 0 {
                            spec.push(',');
                        }
                        let text = value
                            .as_str()
                            .map(str::to_owned)
                            .or_else(|| value.as_i64().map(|n| n.to_string()))?;
                        spec.push_str(key);
                        spec.push('=');
                        spec.push_str(&text);
                    }
                    spec.push(']');
                    spec
                }
            }
        }
        _ => return None,
    };
    ctx.plan.parse_block_state(&spec).map(|state| state as i32)
}

fn item_stack(ctx: &Context<'_>, tag: &Tag) -> Option<Stack> {
    match tag {
        Tag::String(text) => {
            let parsed = super::item::parse_item(text, &ctx.plan.survival.item_ids)?;
            let mut stack = Stack::new(parsed.id, 1);
            stack.damage = parsed.damage.unwrap_or(0);
            stack.extra = parsed.extra;
            Some(stack)
        }
        Tag::Compound(map) => crate::stack_nbt::from_nbt(map, |name| ctx.plan.item_id_named(name)),
        _ => None,
    }
}

fn rgb_field(name: &str, config: Option<&Compound>, key: &str) -> Result<i32, Outcome> {
    config
        .and_then(|c| c.get(key))
        .and_then(rgb)
        .ok_or_else(|| invalid(name))
}

fn argb_field(name: &str, config: Option<&Compound>, key: &str) -> Result<i32, Outcome> {
    config
        .and_then(|c| c.get(key))
        .and_then(argb)
        .ok_or_else(|| invalid(name))
}

fn scale_field(name: &str, config: Option<&Compound>) -> Result<f32, Outcome> {
    let scale = finite_field(config, "scale").ok_or_else(|| invalid(name))?;
    if (0.01..=4.0).contains(&scale) {
        Ok(scale)
    } else {
        Err(invalid(name))
    }
}

/// Цвет `0xRRGGBB`: упакованное целое или три канала 0..1.
fn rgb(tag: &Tag) -> Option<i32> {
    if let Some(packed) = packed_int(tag) {
        return Some(packed);
    }
    let [r, g, b] = channels(tag, 3)?;
    Some(pack_channels(r, g, b, 1.0))
}

/// Цвет `0xAARRGGBB`: упакованное целое или четыре канала 0..1 (R, G, B, A).
fn argb(tag: &Tag) -> Option<i32> {
    if let Some(packed) = packed_int(tag) {
        return Some(packed);
    }
    let [r, g, b, a] = channels(tag, 4)?;
    Some(pack_channels(r, g, b, a))
}

fn channels<const N: usize>(tag: &Tag, len: usize) -> Option<[f64; N]> {
    let list = tag.as_list()?;
    if list.len() != len || N != len {
        return None;
    }
    let mut out = [0.0; N];
    for (slot, part) in out.iter_mut().zip(list) {
        let value = super::snbt::number(part)?;
        if !(0.0..=1.0).contains(&value) {
            return None;
        }
        *slot = value;
    }
    Some(out)
}

fn pack_channels(r: f64, g: f64, b: f64, a: f64) -> i32 {
    let byte = |v: f64| (v * 255.0).floor() as i32;
    (byte(a) << 24) | (byte(r) << 16) | (byte(g) << 8) | byte(b)
}

fn packed_int(tag: &Tag) -> Option<i32> {
    match tag {
        Tag::Byte(v) => Some(i32::from(*v)),
        Tag::Short(v) => Some(i32::from(*v)),
        Tag::Int(v) => Some(*v),
        Tag::Long(v) => i32::try_from(*v).ok(),
        _ => None,
    }
}

fn int_field(
    name: &str,
    config: Option<&Compound>,
    key: &str,
    min: i32,
    max: i32,
) -> Result<i32, Outcome> {
    let Some(n) = config.and_then(|c| c.get(key)).and_then(Tag::as_i64) else {
        return Err(invalid(name));
    };
    if (i64::from(min)..=i64::from(max)).contains(&n) {
        Ok(n as i32)
    } else {
        Err(invalid(name))
    }
}

fn optional_float(
    name: &str,
    config: Option<&Compound>,
    key: &str,
    default: f32,
) -> Result<f32, Outcome> {
    match config.and_then(|c| c.get(key)) {
        None => Ok(default),
        Some(_) => finite_field(config, key)
            .filter(|v| *v >= 0.0)
            .ok_or_else(|| invalid(name)),
    }
}

fn finite_field(config: Option<&Compound>, key: &str) -> Option<f32> {
    let value = super::snbt::number(config?.get(key)?)? as f32;
    value.is_finite().then_some(value)
}

fn int3(tag: &Tag) -> Option<[i32; 3]> {
    let list = tag.as_list()?;
    if list.len() != 3 {
        return None;
    }
    Some([
        i32::try_from(list[0].as_i64()?).ok()?,
        i32::try_from(list[1].as_i64()?).ok()?,
        i32::try_from(list[2].as_i64()?).ok()?,
    ])
}

fn float3(tag: &Tag) -> Option<[f64; 3]> {
    let list = tag.as_list()?;
    if list.len() != 3 {
        return None;
    }
    Some([
        super::snbt::number(&list[0])?,
        super::snbt::number(&list[1])?,
        super::snbt::number(&list[2])?,
    ])
}

/// `BlockPos` пакета: 26 бит X, 26 бит Z со смещения 12, 12 бит Y.
fn pack_block([x, y, z]: [i32; 3]) -> i64 {
    ((x as i64 & 0x3ff_ffff) << 38) | ((z as i64 & 0x3ff_ffff) << 12) | (y as i64 & 0xfff)
}

fn var_int_body(value: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(value);
    w.buf
}

fn i32_body(value: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.i32(value);
    w.buf
}

fn f32_body(value: f32) -> Vec<u8> {
    let mut w = Writer::new();
    w.f32(value);
    w.buf
}

fn invalid(name: &str) -> Outcome {
    failed(
        "particle.invalidOptions",
        vec![Value::String(name.to_owned())],
    )
}

fn peek_coord(input: &args::Input<'_>) -> bool {
    input
        .rest()
        .split_whitespace()
        .next()
        .is_some_and(args::is_coord)
}

fn read_vec(
    input: &mut args::Input<'_>,
    base: [f64; 3],
    basis: Basis,
    parse: fn(&str, &str, &str) -> Option<[args::Coord; 3]>,
) -> Option<[f64; 3]> {
    let x = input.word()?;
    let y = input.word()?;
    let z = input.word()?;
    let coords = parse(x, y, z)?;
    Some(basis.resolve(coords, base))
}

fn look(ctx: &Context<'_>, call: &Call<'_>) -> ([f64; 3], f32, f32) {
    if let Some(origin) = ctx.execution_origin() {
        return origin;
    }
    if let Some(uuid) = call.source.uuid
        && let Some(pose) = ctx.pose(uuid)
    {
        return pose;
    }
    (ctx.spawn(), 0.0, 0.0)
}

pub(crate) fn in_range(player: [f64; 3], at: [f64; 3], force: bool) -> bool {
    let dx = player[0] - at[0];
    let dy = player[1] - at[1];
    let dz = player[2] - at[2];
    let distance = dx * dx + dy * dy + dz * dz;
    distance < NEAR || (force && distance < FAR)
}

fn players(ctx: &Context<'_>, call: &Call<'_>, token: &str) -> Result<Vec<Target>, Outcome> {
    let targets = match ctx.select(call.source, token, false) {
        Ok(list) => list,
        Err(error) => return Err(Outcome::Feedback(error.component())),
    };
    let players: Vec<Target> = targets
        .into_iter()
        .filter(|target| target.game_mode.is_some())
        .collect();
    if players.is_empty() {
        return Err(failed("argument.entity.notfound.player", Vec::new()));
    }
    Ok(players)
}

fn failed(key: &str, with: Vec<Value>) -> Outcome {
    let mut value = translate(key, with);
    if let Some(object) = value.as_object_mut() {
        object.insert("color".into(), json!("red"));
    }
    Outcome::Feedback(value)
}

pub(super) fn specs() -> Vec<super::dispatch::Spec> {
    use super::dispatch::Spec;
    use super::registry::{GAMEMASTERS, ent, float, int, vec3};
    use chunkwake_protocol::text::Parser;
    let viewers = || Spec::arg_leaf("viewers", GAMEMASTERS, ent(true, false), particle);
    vec![
        Spec::group(
            "particle",
            GAMEMASTERS,
            vec![
                Spec::arg_leaf("name", GAMEMASTERS, Parser::Particle, particle).with_children(
                    vec![
                        Spec::arg_leaf("pos", GAMEMASTERS, vec3(), particle).with_children(vec![
                            Spec::arg(
                                "delta",
                                GAMEMASTERS,
                                Parser::Vec3(false),
                                vec![Spec::arg(
                                    "speed",
                                    GAMEMASTERS,
                                    float(0.0, f32::MAX as f64),
                                    vec![
                                        Spec::arg_leaf(
                                            "count",
                                            GAMEMASTERS,
                                            int(0, i32::MAX),
                                            particle,
                                        )
                                        .with_children(
                                            vec![
                                                Spec::exec(
                                                    "force",
                                                    GAMEMASTERS,
                                                    particle,
                                                    vec![viewers()],
                                                ),
                                                Spec::exec(
                                                    "normal",
                                                    GAMEMASTERS,
                                                    particle,
                                                    vec![viewers()],
                                                ),
                                            ],
                                        ),
                                    ],
                                )],
                            ),
                        ]),
                    ],
                ),
            ],
        )
        .with_handler(particle),
    ]
}
