//! Проверка игрока через Mojang session server (`hasJoined`).

use chunkwake_protocol::packets::ProfileProperty;
use serde::Deserialize;
use uuid::Uuid;

pub const MOJANG_SESSION_SERVER: &str = "https://sessionserver.mojang.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameProfile {
    pub uuid: Uuid,
    pub name: String,
    pub properties: Vec<ProfileProperty>,
    /// Адрес игрока, если прокси прислал его с подписью (Velocity).
    /// `None` — брать адрес TCP-соединения.
    pub address: Option<std::net::IpAddr>,
}

#[derive(Deserialize)]
struct RawProfile {
    id: String,
    name: String,
    #[serde(default)]
    properties: Vec<RawProperty>,
}

#[derive(Deserialize)]
struct RawProperty {
    name: String,
    value: String,
    signature: Option<String>,
}

#[derive(Debug)]
pub enum AuthError {
    /// Сервер сессий ответил, что игрок не заходил (HTTP 204).
    NotAuthenticated,
    Http(String),
}

/// `GET {base}/session/minecraft/hasJoined?username=..&serverId=..`
pub async fn has_joined(
    http: &reqwest::Client,
    base: &str,
    username: &str,
    server_hash: &str,
) -> Result<GameProfile, AuthError> {
    let resp = http
        .get(format!("{base}/session/minecraft/hasJoined"))
        .query(&[("username", username), ("serverId", server_hash)])
        .send()
        .await
        .map_err(|e| AuthError::Http(e.to_string()))?;
    if resp.status() == reqwest::StatusCode::NO_CONTENT {
        return Err(AuthError::NotAuthenticated);
    }
    if !resp.status().is_success() {
        return Err(AuthError::Http(format!("HTTP {}", resp.status())));
    }
    let raw: RawProfile = resp
        .json()
        .await
        .map_err(|e| AuthError::Http(e.to_string()))?;
    decode_raw(raw)
}

#[derive(Deserialize)]
struct NameHit {
    id: String,
    name: String,
}

fn decode_raw(raw: RawProfile) -> Result<GameProfile, AuthError> {
    let uuid = Uuid::try_parse(&raw.id).map_err(|e| AuthError::Http(e.to_string()))?;
    Ok(GameProfile {
        uuid,
        name: raw.name,
        properties: raw
            .properties
            .into_iter()
            .map(|p| ProfileProperty {
                name: p.name,
                value: p.value,
                signature: p.signature,
            })
            .collect(),
        address: None,
    })
}

/// Профиль по UUID: `GET /session/minecraft/profile/{id}?unsigned=false`.
pub async fn profile_by_id(http: &reqwest::Client, uuid: Uuid) -> Result<GameProfile, AuthError> {
    let id = uuid.simple().to_string();
    let resp = http
        .get(format!(
            "{MOJANG_SESSION_SERVER}/session/minecraft/profile/{id}"
        ))
        .query(&[("unsigned", "false")])
        .send()
        .await
        .map_err(|e| AuthError::Http(e.to_string()))?;
    if resp.status() == reqwest::StatusCode::NO_CONTENT
        || resp.status() == reqwest::StatusCode::NOT_FOUND
    {
        return Err(AuthError::NotAuthenticated);
    }
    if !resp.status().is_success() {
        return Err(AuthError::Http(format!("HTTP {}", resp.status())));
    }
    let raw: RawProfile = resp
        .json()
        .await
        .map_err(|e| AuthError::Http(e.to_string()))?;
    decode_raw(raw)
}

/// Имя → UUID, затем полный профиль с текстурами.
///
/// Сначала `api.minecraftservices.com`, при отказе — старый `api.mojang.com`.
pub async fn profile_by_name(http: &reqwest::Client, name: &str) -> Result<GameProfile, AuthError> {
    let (uuid, _) = lookup_name(http, name).await?;
    profile_by_id(http, uuid).await
}

async fn lookup_name(http: &reqwest::Client, name: &str) -> Result<(Uuid, String), AuthError> {
    let services =
        format!("https://api.minecraftservices.com/minecraft/profile/lookup/name/{name}");
    match name_hit(http, &services).await {
        Ok(Some(hit)) => return Ok(hit),
        Ok(None) | Err(_) => {}
    }
    let legacy = format!("https://api.mojang.com/users/profiles/minecraft/{name}");
    name_hit(http, &legacy)
        .await?
        .ok_or(AuthError::NotAuthenticated)
}

/// `Ok(None)` — такого имени нет. `Err` — сеть или неожиданный ответ.
async fn name_hit(http: &reqwest::Client, url: &str) -> Result<Option<(Uuid, String)>, AuthError> {
    let resp = http
        .get(url)
        .send()
        .await
        .map_err(|e| AuthError::Http(e.to_string()))?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND
        || resp.status() == reqwest::StatusCode::NO_CONTENT
    {
        return Ok(None);
    }
    if !resp.status().is_success() {
        return Err(AuthError::Http(format!("HTTP {}", resp.status())));
    }
    let raw: NameHit = resp
        .json()
        .await
        .map_err(|e| AuthError::Http(e.to_string()))?;
    let uuid = Uuid::try_parse(&raw.id).map_err(|e| AuthError::Http(e.to_string()))?;
    Ok(Some((uuid, raw.name)))
}
