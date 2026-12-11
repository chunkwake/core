//! `/fetchprofile`: профиль игрока для головы и манекена.
//!
//! `entity` показывает профиль как есть и сеть не трогает: он есть только у
//! игрока. `name` и `id` сначала берут уже зашедшего игрока (имя, UUID и
//! текстуры сессии), иначе спрашивают Mojang. Запрос идёт в отдельном потоке,
//! чтобы не занимать runtime тика; ответ команды ждёт его не дольше пяти секунд.

use super::Context;
use super::dispatch::{Call, Outcome, translate};
use super::entity::usage;
use super::selector::Target;
use super::snbt;
use crate::auth::{self, GameProfile};
use crate::play::PlayPlan;
use chunkwake_protocol::text::Parser;
use chunkwake_world::nbt::{Compound, Tag};
use serde_json::{Value, json};
use std::sync::OnceLock;
use std::time::Duration;
use uuid::Uuid;

const USAGE: &str = "/fetchprofile <entity|id|name>";

/// `/fetchprofile entity|id|name`.
pub(super) fn fetchprofile(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    match call.path.first().map(String::as_str) {
        Some("entity") => by_entity(ctx, call),
        Some("id") => by_id(ctx, call),
        Some("name") => by_name(ctx, call),
        _ => usage(USAGE),
    }
}

fn by_entity(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(token) = input.word() else {
        return usage(USAGE);
    };
    let selector = match super::selector::Selector::parse(token) {
        Ok(selector) => selector,
        Err(error) => return Outcome::Feedback(error.component()),
    };
    if !selector.expects_single() {
        return failed("argument.entity.toomany", Vec::new());
    }
    let targets = match ctx.select_any(call.source, token, true) {
        Ok(list) => list,
        Err(error) => return Outcome::Feedback(error.component()),
    };
    let Some(target) = targets.first() else {
        return failed("argument.entity.notfound.entity", Vec::new());
    };
    if targets.len() != 1 {
        return failed("argument.entity.toomany", Vec::new());
    }
    let Some(profile) = player_profile(ctx.plan, target) else {
        return failed(
            "commands.fetchprofile.no_profile",
            vec![json!({"text": target.name})],
        );
    };
    report(
        "commands.fetchprofile.entity.success",
        &target.name,
        &profile,
    )
}

fn by_id(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let mut input = call.t();
    let Some(token) = input.word() else {
        return usage(USAGE);
    };
    let Ok(uuid) = Uuid::try_parse(token) else {
        return failed("argument.uuid.invalid", Vec::new());
    };
    let profile = local_by_id(ctx.plan, uuid).or_else(|| remote(Remote::Id(uuid)));
    match profile {
        Some(profile) => report("commands.fetchprofile.id.success", token, &profile),
        None => failed("commands.fetchprofile.id.failure", vec![json!(token)]),
    }
}

fn by_name(ctx: &Context<'_>, call: &Call<'_>) -> Outcome {
    let name = call.t().rest().trim();
    if name.is_empty() {
        return usage(USAGE);
    }
    if let Some(profile) = local_by_name(ctx.plan, name) {
        return report("commands.fetchprofile.name.success", name, &profile);
    }
    if !account_name(name) {
        return failed("commands.fetchprofile.name.failure", vec![json!(name)]);
    }
    match remote(Remote::Name(name.to_owned())) {
        Some(profile) => report("commands.fetchprofile.name.success", name, &profile),
        None => failed("commands.fetchprofile.name.failure", vec![json!(name)]),
    }
}

/// Имя аккаунта Mojang: иначе сеть не спрашиваем.
fn account_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn player_profile(plan: &PlayPlan, target: &Target) -> Option<GameProfile> {
    if target.game_mode.is_none() {
        return None;
    }
    Some(local_by_id(plan, target.uuid).unwrap_or(GameProfile {
        uuid: target.uuid,
        name: target.name.clone(),
        properties: Vec::new(),
        address: None,
    }))
}

fn local_by_name(plan: &PlayPlan, name: &str) -> Option<GameProfile> {
    let players = plan.hub.players.lock().unwrap();
    let player = players
        .values()
        .find(|p| p.entry.name.eq_ignore_ascii_case(name))?;
    Some(profile_from(player))
}

fn local_by_id(plan: &PlayPlan, uuid: Uuid) -> Option<GameProfile> {
    let players = plan.hub.players.lock().unwrap();
    players
        .values()
        .find(|p| p.entry.uuid == uuid)
        .map(profile_from)
}

fn profile_from(player: &crate::play::Online) -> GameProfile {
    GameProfile {
        uuid: player.entry.uuid,
        name: player.entry.name.clone(),
        properties: player.entry.properties.clone(),
        address: None,
    }
}

enum Remote {
    Name(String),
    Id(Uuid),
}

/// Один runtime на запросы профиля: его нельзя крутить на потоке тика.
fn remote(query: Remote) -> Option<GameProfile> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("fetchprofile".into())
        .spawn(move || {
            let found = runtime().and_then(|rt| rt.block_on(fetch(query)));
            let _ = tx.send(found);
        })
        .ok()?;
    rx.recv_timeout(Duration::from_secs(5)).ok().flatten()
}

fn runtime() -> Option<&'static tokio::runtime::Runtime> {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    if let Some(rt) = RT.get() {
        return Some(rt);
    }
    // Этот поток не внутри runtime сервера: иначе tokio откажется стартовать.
    let built = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .thread_name("fetchprofile-rt")
        .build()
        .ok()?;
    let _ = RT.set(built);
    RT.get()
}

async fn fetch(query: Remote) -> Option<GameProfile> {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .build()
        .ok()?;
    let result = match query {
        Remote::Name(name) => auth::profile_by_name(&http, &name).await,
        Remote::Id(uuid) => auth::profile_by_id(&http, uuid).await,
    };
    match result {
        Ok(profile) => Some(profile),
        Err(error) => {
            tracing::debug!("fetchprofile: {error:?}");
            None
        }
    }
}

fn report(key: &str, query: &str, profile: &GameProfile) -> Outcome {
    Outcome::Feedback(translate(
        key,
        vec![json!({"text": query}), actions(profile)],
    ))
}

/// Четыре зелёные ссылки: скопировать профиль, выдать голову, призвать
/// манекен, скопировать компонент с головой игрока.
fn actions(profile: &GameProfile) -> Value {
    let snbt = profile_snbt(profile);
    let sprite = sprite_component(profile);
    json!({
        "text": "",
        "extra": [
            bracket("commands.fetchprofile.copy_component", None, json!({
                "action": "copy_to_clipboard",
                "value": snbt,
            })),
            {"text": " "},
            bracket("commands.fetchprofile.give_item", None, json!({
                "action": "run_command",
                "command": format!("/give @s minecraft:player_head[profile={snbt}]"),
            })),
            {"text": " "},
            bracket("commands.fetchprofile.summon_mannequin", None, json!({
                "action": "run_command",
                "command": format!("/summon minecraft:mannequin ~ ~ ~ {{profile:{snbt}}}"),
            })),
            {"text": " "},
            bracket(
                "commands.fetchprofile.copy_text",
                Some(json!([{"text": profile.name}])),
                json!({"action": "copy_to_clipboard", "value": sprite}),
            ),
        ]
    })
}

fn bracket(key: &str, with: Option<Value>, click: Value) -> Value {
    let mut inner = json!({
        "translate": key,
        "color": "green",
        "click_event": click,
    });
    if let Some(with) = with
        && let Some(object) = inner.as_object_mut()
    {
        object.insert("with".into(), with);
    }
    json!({
        "translate": "chat.square_brackets",
        "with": [inner],
        "color": "green",
    })
}

/// SNBT `ResolvableProfile`: UUID — массив из четырёх int, как в ваниле.
fn profile_snbt(profile: &GameProfile) -> String {
    let bytes = profile.uuid.as_bytes();
    let ints = [0, 4, 8, 12]
        .map(|i| i32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]));
    let mut root = Compound::new();
    root.insert("id".into(), Tag::IntArray(ints.to_vec()));
    root.insert("name".into(), Tag::String(profile.name.clone()));
    if !profile.properties.is_empty() {
        let props = profile
            .properties
            .iter()
            .map(|property| {
                let mut compound = Compound::new();
                compound.insert("name".into(), Tag::String(property.name.clone()));
                if let Some(signature) = &property.signature {
                    compound.insert("signature".into(), Tag::String(signature.clone()));
                }
                compound.insert("value".into(), Tag::String(property.value.clone()));
                Tag::Compound(compound)
            })
            .collect();
        root.insert("properties".into(), Tag::List(props));
    }
    snbt::format_tag(&Tag::Compound(root))
}

fn sprite_component(profile: &GameProfile) -> String {
    json!({
        "text": "",
        "extra": [
            {"text": profile.name},
            {
                "type": "object",
                "object": "minecraft:player",
                "player": {
                    "name": profile.name,
                    "id": profile.uuid.to_string(),
                }
            }
        ]
    })
    .to_string()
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
    use super::registry::{GAMEMASTERS, ent, greedy};
    vec![Spec::group(
        "fetchprofile",
        GAMEMASTERS,
        vec![
            Spec::group(
                "entity",
                GAMEMASTERS,
                vec![Spec::arg_leaf(
                    "entity",
                    GAMEMASTERS,
                    ent(false, true),
                    fetchprofile,
                )],
            ),
            Spec::group(
                "id",
                GAMEMASTERS,
                vec![Spec::arg_leaf(
                    "id",
                    GAMEMASTERS,
                    Parser::Uuid,
                    fetchprofile,
                )],
            ),
            Spec::group(
                "name",
                GAMEMASTERS,
                vec![Spec::arg_leaf("name", GAMEMASTERS, greedy(), fetchprofile)],
            ),
        ],
    )]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_snbt_is_an_int_array_and_the_links_quote_it() {
        let profile = GameProfile {
            uuid: Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef),
            name: "Ada".to_owned(),
            properties: Vec::new(),
            address: None,
        };
        let snbt = profile_snbt(&profile);
        assert!(snbt.starts_with("{id:[I;"), "{snbt}");
        assert!(snbt.contains("name:\"Ada\""), "{snbt}");
        let text = actions(&profile).to_string();
        assert!(text.contains("copy_to_clipboard"), "{text}");
        assert!(text.contains("run_command"), "{text}");
        assert!(text.contains("minecraft:player_head[profile="), "{text}");
        assert!(text.contains("minecraft:mannequin"), "{text}");
        assert!(text.contains(&snbt.replace('"', "\\\"")), "{text}");
        assert!(text.contains("minecraft:player"), "{text}");
    }
}
