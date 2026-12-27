//! Удалённое управление: RCON (`RconThread`, `RconClient`) и опрос GameSpy4
//! (`QueryThreadGs4`). Оба выключены, пока их не включат в `server.properties`.

use crate::config::Properties;
use chunkwake_net::play::{PlayPlan, QueryStatus};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};

const AUTH: i32 = 3;
const COMMAND: i32 = 2;
/// `SERVERDATA_AUTH_RESPONSE`; он же вид ответа на неверный пароль (id −1).
const AUTH_RESPONSE: i32 = 2;
const RESPONSE: i32 = 0;
/// Буфер запроса `RconClient`.
const MAX_REQUEST: usize = 1460;
/// Длина куска ответа в символах (`sendCmdResponse`).
const CHUNK: usize = 4096;
/// `CHALLENGE_CHECK_INTERVAL` и `RESPONSE_CACHE_TIME`.
const CHALLENGE_LIFE: Duration = Duration::from_secs(30);
const RULES_LIFE: Duration = Duration::from_secs(5);
/// Адрес отправителя UDP подделать легко, поэтому таблица ограничена.
const MAX_CHALLENGES: usize = 4096;

/// Запускает то, что включено. Занятый порт — ошибка в журнале, не остановка.
pub async fn start(props: &Properties, ip: IpAddr, plan: &Arc<PlayPlan>) {
    if props.enable_query {
        let addr = SocketAddr::new(ip, props.query_port);
        match UdpSocket::bind(addr).await {
            Ok(socket) => {
                tracing::info!("Query running on {addr}");
                let host_ip = if ip.is_unspecified() {
                    local_ip().unwrap_or(ip)
                } else {
                    ip
                };
                let query = Query {
                    plan: plan.clone(),
                    motd: props.motd.clone(),
                    map: props.level_name.clone(),
                    host_ip: host_ip.to_string(),
                    port: props.server_port,
                    max_players: props.max_players,
                    challenges: HashMap::new(),
                    rules: None,
                };
                tokio::spawn(query.serve(socket));
            }
            Err(error) => tracing::error!("unable to start query on {addr}: {error}"),
        }
    }
    if props.enable_rcon {
        if props.rcon_password.is_empty() {
            tracing::warn!("No rcon password set in server.properties, rcon disabled!");
            return;
        }
        let addr = SocketAddr::new(ip, props.rcon_port);
        match TcpListener::bind(addr).await {
            Ok(listener) => {
                tracing::info!("RCON running on {addr}");
                tokio::spawn(accept(listener, props.rcon_password.clone(), plan.clone()));
            }
            Err(error) => tracing::error!("unable to start RCON on {addr}: {error}"),
        }
    }
}

/// `InetAddress.getLocalHost`: адрес, с которого машина ходит в сеть.
/// `connect` у UDP пакетов не шлёт, только выбирает маршрут.
fn local_ip() -> Option<IpAddr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    Some(socket.local_addr().ok()?.ip())
}

async fn accept(listener: TcpListener, password: String, plan: Arc<PlayPlan>) {
    loop {
        let (mut stream, addr) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                tracing::warn!("RCON: {error}");
                tokio::time::sleep(Duration::from_millis(500)).await;
                continue;
            }
        };
        let (password, plan) = (password.clone(), plan.clone());
        tokio::spawn(async move {
            tracing::info!("RCON client {addr} connected");
            let run = |line: String| {
                let plan = plan.clone();
                async move { plan.remote_command(&line, addr).await }
            };
            if let Err(error) = session(&mut stream, &password, run).await {
                tracing::debug!("RCON client {addr}: {error}");
            }
            tracing::info!("RCON client {addr} disconnected");
        });
    }
}

/// Разговор с одним клиентом до конца потока или битого пакета.
async fn session<S: AsyncRead + AsyncWrite + Unpin, F: Future<Output = String>>(
    stream: &mut S,
    password: &str,
    run: impl Fn(String) -> F,
) -> std::io::Result<()> {
    let mut authed = false;
    loop {
        let len = match stream.read_i32_le().await {
            Ok(len) => usize::try_from(len).unwrap_or(0),
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        };
        if !(10..=MAX_REQUEST).contains(&len) {
            return Ok(());
        }
        let mut body = vec![0; len];
        stream.read_exact(&mut body).await?;
        let int =
            |at: usize| i32::from_le_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]]);
        let (id, kind) = (int(0), int(4));
        let text = body[8..].split(|&b| b == 0).next().unwrap_or_default();
        let text = String::from_utf8_lossy(text);
        match kind {
            AUTH => {
                authed = same(text.as_bytes(), password.as_bytes());
                let id = if authed { id } else { -1 };
                send(stream, id, AUTH_RESPONSE, "").await?;
            }
            COMMAND if authed => {
                let reply = run(text.into_owned()).await;
                for part in pieces(&reply) {
                    send(stream, id, RESPONSE, part).await?;
                }
            }
            COMMAND => send(stream, -1, AUTH_RESPONSE, "").await?,
            other => send(stream, id, RESPONSE, &format!("Unknown request {other:x}")).await?,
        }
    }
}

/// Сравнение пароля за время, не зависящее от места первого расхождения.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// Ответ по `CHUNK` символов; пустой — один пустой кусок.
fn pieces(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        let at = rest
            .char_indices()
            .nth(CHUNK)
            .map_or(rest.len(), |(at, _)| at);
        let (head, tail) = rest.split_at(at);
        out.push(head);
        if tail.is_empty() {
            return out;
        }
        rest = tail;
    }
}

async fn send<S: AsyncWrite + Unpin>(
    stream: &mut S,
    id: i32,
    kind: i32,
    text: &str,
) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(text.len() + 14);
    out.extend((text.len() as i32 + 10).to_le_bytes());
    out.extend(id.to_le_bytes());
    out.extend(kind.to_le_bytes());
    out.extend(text.as_bytes());
    out.extend([0, 0]);
    stream.write_all(&out).await?;
    stream.flush().await
}

/// Вопрос клиента GameSpy4.
#[derive(Debug, PartialEq)]
enum Ask {
    Challenge {
        ident: [u8; 4],
    },
    Status {
        ident: [u8; 4],
        token: i32,
        full: bool,
    },
}

/// `QueryThreadGs4.processPacket`: `FE FD`, вид, метка клиента, ответ на вызов.
fn parse(packet: &[u8]) -> Option<Ask> {
    let [0xFE, 0xFD, kind, a, b, c, d, rest @ ..] = packet else {
        return None;
    };
    let ident = [*a, *b, *c, *d];
    match kind {
        9 => Some(Ask::Challenge { ident }),
        0 => {
            let token = rest.get(..4)?;
            Some(Ask::Status {
                ident,
                token: i32::from_be_bytes(token.try_into().ok()?),
                full: packet.len() == 15,
            })
        }
        _ => None,
    }
}

struct Query {
    plan: Arc<PlayPlan>,
    motd: String,
    map: String,
    host_ip: String,
    port: u16,
    max_players: usize,
    challenges: HashMap<SocketAddr, (i32, Instant)>,
    /// Полный ответ без вида и метки.
    rules: Option<(Instant, Vec<u8>)>,
}

impl Query {
    async fn serve(mut self, socket: UdpSocket) {
        let mut buf = [0; MAX_REQUEST];
        loop {
            // Ошибка приёма в Windows — это ответ ICMP на прошлую отправку.
            let Ok((len, from)) = socket.recv_from(&mut buf).await else {
                tokio::time::sleep(Duration::from_millis(5)).await;
                continue;
            };
            if let Some(reply) = self.answer(&buf[..len], from).await {
                let _ = socket.send_to(&reply, from).await;
            }
        }
    }

    async fn answer(&mut self, packet: &[u8], from: SocketAddr) -> Option<Vec<u8>> {
        match parse(packet)? {
            Ask::Challenge { ident } => {
                if self.challenges.len() >= MAX_CHALLENGES {
                    self.challenges
                        .retain(|_, (_, at)| at.elapsed() < CHALLENGE_LIFE);
                    if self.challenges.len() >= MAX_CHALLENGES {
                        return None;
                    }
                }
                // `RequestChallenge`: `nextInt(16777216)`.
                let token = (rand::random::<u32>() & 0xFF_FFFF) as i32;
                self.challenges.insert(from, (token, Instant::now()));
                let mut out = vec![9];
                out.extend(ident);
                string(&mut out, &token.to_string());
                Some(out)
            }
            Ask::Status { ident, token, full } => {
                let &(want, at) = self.challenges.get(&from)?;
                if want != token || at.elapsed() >= CHALLENGE_LIFE {
                    return None;
                }
                let mut out = vec![0];
                out.extend(ident);
                if !full {
                    out.extend(basic(&self.status(false, from.ip()).await));
                    return Some(out);
                }
                let fresh = self
                    .rules
                    .as_ref()
                    .is_some_and(|(at, _)| at.elapsed() < RULES_LIFE);
                if !fresh {
                    let body = rules(&self.status(true, from.ip()).await);
                    self.rules = Some((Instant::now(), body));
                }
                out.extend(&self.rules.as_ref()?.1);
                Some(out)
            }
        }
    }

    async fn status(&self, full: bool, from: IpAddr) -> QueryStatus {
        let players = self.plan.online_names();
        let status = QueryStatus {
            motd: self.motd.clone(),
            version: chunkwake_server::MC_VERSION.into(),
            plugins: String::new(),
            map: self.map.clone(),
            online: players.len() as i32,
            max: self.max_players as i32,
            host: self.host_ip.clone(),
            port: i32::from(self.port),
            players,
        };
        self.plan.query_event(full, from, status).await
    }
}

/// `NetworkDataOutputStream.writeString`: байты строки и ноль. `writeBytes`
/// у Java берёт младший байт символа, поэтому цвета (`§`) доходят одним байтом.
fn string(out: &mut Vec<u8>, text: &str) {
    out.extend(text.encode_utf16().map(|c| c as u8).filter(|&b| b != 0));
    out.push(0);
}

fn basic(s: &QueryStatus) -> Vec<u8> {
    let mut out = Vec::new();
    let (online, max) = (s.online.to_string(), s.max.to_string());
    for text in [&s.motd, "SMP", &s.map, &online, &max] {
        string(&mut out, text);
    }
    out.extend((s.port as u16).to_le_bytes());
    string(&mut out, &s.host);
    out
}

fn rules(s: &QueryStatus) -> Vec<u8> {
    let mut out = Vec::new();
    string(&mut out, "splitnum");
    out.extend([128, 0]);
    let (online, max, port) = (s.online.to_string(), s.max.to_string(), s.port.to_string());
    for (key, value) in [
        ("hostname", s.motd.as_str()),
        ("gametype", "SMP"),
        ("game_id", "MINECRAFT"),
        ("version", &s.version),
        ("plugins", &s.plugins),
        ("map", &s.map),
        ("numplayers", &online),
        ("maxplayers", &max),
        ("hostport", &port),
        ("hostip", &s.host),
    ] {
        string(&mut out, key);
        string(&mut out, value);
    }
    out.extend([0, 1]);
    string(&mut out, "player_");
    out.push(0);
    for name in &s.players {
        string(&mut out, name);
    }
    out.push(0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn ask(
        stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
        id: i32,
        kind: i32,
        text: &str,
    ) {
        send(stream, id, kind, text).await.unwrap();
    }

    async fn reply(stream: &mut (impl AsyncRead + Unpin)) -> (i32, i32, String) {
        let len = stream.read_i32_le().await.unwrap() as usize;
        let mut body = vec![0; len];
        stream.read_exact(&mut body).await.unwrap();
        let int = |at: usize| i32::from_le_bytes(body[at..at + 4].try_into().unwrap());
        assert_eq!(&body[len - 2..], [0, 0]);
        (
            int(0),
            int(4),
            String::from_utf8(body[8..len - 2].to_vec()).unwrap(),
        )
    }

    #[tokio::test]
    async fn rcon_runs_commands_only_after_the_password() {
        let (mut client, mut server) = tokio::io::duplex(1 << 16);
        let talk = tokio::spawn(async move {
            session(&mut server, "secret", async |line: String| {
                match line.as_str() {
                    "long" => "x".repeat(CHUNK + 1),
                    "quiet" => String::new(),
                    line => format!("ran {line}"),
                }
            })
            .await
        });
        ask(&mut client, 5, COMMAND, "list").await;
        assert_eq!(reply(&mut client).await, (-1, 2, String::new()));
        ask(&mut client, 6, AUTH, "wrong").await;
        assert_eq!(reply(&mut client).await, (-1, 2, String::new()));
        ask(&mut client, 7, AUTH, "secret").await;
        assert_eq!(reply(&mut client).await, (7, 2, String::new()));
        ask(&mut client, 8, COMMAND, "list").await;
        assert_eq!(reply(&mut client).await, (8, 0, "ran list".into()));
        ask(&mut client, 9, COMMAND, "quiet").await;
        assert_eq!(reply(&mut client).await, (9, 0, String::new()));
        ask(&mut client, 10, COMMAND, "long").await;
        assert_eq!(reply(&mut client).await.2.len(), CHUNK);
        assert_eq!(reply(&mut client).await.2.len(), 1);
        ask(&mut client, 11, 200, "").await;
        assert_eq!(
            reply(&mut client).await,
            (11, 0, "Unknown request c8".into())
        );
        drop(client);
        talk.await.unwrap().unwrap();
    }

    #[test]
    fn query_packets_are_told_apart() {
        let head = [0xFE, 0xFD, 9, 1, 2, 3, 4];
        assert_eq!(
            parse(&head),
            Some(Ask::Challenge {
                ident: [1, 2, 3, 4]
            })
        );
        let mut stat = vec![0xFE, 0xFD, 0, 1, 2, 3, 4, 0, 0, 1, 0];
        let want = |full| Ask::Status {
            ident: [1, 2, 3, 4],
            token: 256,
            full,
        };
        assert_eq!(parse(&stat), Some(want(false)));
        stat.extend([0; 4]);
        assert_eq!(parse(&stat), Some(want(true)));
        assert_eq!(parse(&[0xFE, 0xFD, 0, 1, 2, 3, 4]), None);
        assert_eq!(parse(&[0xFE, 0xFE, 9, 1, 2, 3, 4]), None);
    }

    #[test]
    fn query_answers_have_the_vanilla_layout() {
        let status = QueryStatus {
            motd: "§aHi".into(),
            version: chunkwake_protocol::MC_VERSION.into(),
            plugins: "P".into(),
            map: "world".into(),
            online: 1,
            max: 20,
            host: "1.2.3.4".into(),
            port: 25565,
            players: vec!["Bob".into()],
        };
        let mut want = vec![0xA7];
        want.extend(b"aHi\0SMP\0world\x001\x0020\0");
        want.extend([0xDD, 0x63]);
        want.extend(b"1.2.3.4\0");
        assert_eq!(basic(&status), want);
        let full = rules(&status);
        assert!(full.starts_with(b"splitnum\0\x80\0hostname\0"));
        assert!(full.ends_with(b"hostip\x001.2.3.4\0\0\x01player_\0\0Bob\0\0"));
    }
}
