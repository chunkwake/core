//! Шифрование входа 26.4: X25519 и потоковый AES-128/CFB8.
//!
//! Как `net.minecraft.util.crypto`: стороны обмениваются открытыми ключами
//! X25519, из общего секрета HKDF-SHA256 выводит четыре ключа — два потоковых
//! (по одному на направление), ключ хэша для session server и ключ подписи,
//! которой клиент подтверждает, что переговоры никто не подменил.

use aes::Aes128;
use cfb8::cipher::generic_array::GenericArray;
use cfb8::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use ring::agreement::{EphemeralPrivateKey, UnparsedPublicKey, X25519, agree_ephemeral};
use ring::{hkdf, hmac};

/// Имя сервера в обмене ключами (`ServerLoginPacketListenerImpl.SERVER_NAME`).
pub const SERVER_NAME: &str = "server";

/// Заголовок X.509 `SubjectPublicKeyInfo` ключа X25519; дальше 32 байта ключа.
const X25519_SPKI: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00,
];

/// `SessionKeyExchange.SALT`: добавляется к соли соединения.
const SALT: [i64; 3] = [
    3195254534265565831,
    8302438179253405948,
    6794457759077931664,
];

/// `SessionKeys.DIGEST_SEPARATOR`.
const SEPARATOR: &[u8] = b"+";

/// Открытые условия переговоров (`SessionCommonInfo` и имя игрока).
#[derive(Clone, Copy, Debug)]
pub struct SessionInfo<'a> {
    pub protocol: i32,
    pub salt: i64,
    pub authenticate: bool,
    pub player: &'a str,
}

/// Одноразовая пара X25519 одной стороны.
pub struct KeyExchange {
    private: EphemeralPrivateKey,
    public_der: Vec<u8>,
}

#[chunkwake_units::own_unit]
impl KeyExchange {
    /// `None` — система не дала случайных чисел.
    pub fn generate() -> Option<Self> {
        let rng = ring::rand::SystemRandom::new();
        let private = EphemeralPrivateKey::generate(&X25519, &rng).ok()?;
        let public = private.compute_public_key().ok()?;
        let public_der = [&X25519_SPKI[..], public.as_ref()].concat();
        Some(Self {
            private,
            public_der,
        })
    }

    /// Открытый ключ в X.509 DER, как в пакетах `key`.
    pub fn public_der(&self) -> &[u8] {
        &self.public_der
    }

    /// Ключи соединения на стороне сервера. `None` — ключ клиента не X25519.
    pub fn server_keys(self, client_der: &[u8], info: &SessionInfo) -> Option<SessionKeys> {
        let server_der = self.public_der;
        agree(self.private, client_der, |secret| {
            SessionKeys::derive(secret, &server_der, client_der, info)
        })
    }

    /// То же на стороне клиента (тесты и боты).
    pub fn client_keys(self, server_der: &[u8], info: &SessionInfo) -> Option<SessionKeys> {
        let client_der = self.public_der;
        agree(self.private, server_der, |secret| {
            SessionKeys::derive(secret, server_der, &client_der, info)
        })
    }
}

fn agree(
    private: EphemeralPrivateKey,
    peer_der: &[u8],
    derive: impl FnOnce(&[u8]) -> SessionKeys,
) -> Option<SessionKeys> {
    let peer = peer_der.strip_prefix(&X25519_SPKI)?;
    agree_ephemeral(private, &UnparsedPublicKey::new(&X25519, peer), derive).ok()
}

/// Ключи соединения (`SessionKeys`): сторона A — сервер, B — клиент.
pub struct SessionKeys {
    to_client: [u8; 16],
    to_server: [u8; 16],
    /// Хэш для `hasJoined`: Base32hex первых 25 байт HMAC открытых ключей.
    pub server_id: String,
    /// Подпись переговоров, её присылает клиент.
    integrity: [u8; 32],
}

#[chunkwake_units::own_unit]
impl SessionKeys {
    fn derive(secret: &[u8], server_der: &[u8], client_der: &[u8], info: &SessionInfo) -> Self {
        let player = info.player;
        let mut salt = info.salt.to_be_bytes().to_vec();
        salt.extend(SALT.iter().flat_map(|v| v.to_be_bytes()));
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &salt).extract(secret);
        let stream = format!("a={SERVER_NAME};b={player};protocol={}", info.protocol);
        let auth = format!("a={SERVER_NAME};b={player}");

        let key: [u8; 32] = expand(&prk, &format!("authenticate;{auth}"));
        let mut mac = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA256, &key));
        for part in [server_der, SEPARATOR, client_der] {
            mac.update(part);
        }
        let server_id = base32_hex(&mac.sign().as_ref()[..25]);

        let key: [u8; 32] = expand(&prk, &format!("verify;{auth}"));
        let mut mac = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA256, &key));
        for part in [
            &info.protocol.to_be_bytes()[..],
            SEPARATOR,
            &info.salt.to_be_bytes(),
            SEPARATOR,
            &[if info.authenticate { 1 } else { 2 }],
            SEPARATOR,
            SERVER_NAME.as_bytes(),
            SEPARATOR,
            server_der,
            SEPARATOR,
            player.as_bytes(),
            SEPARATOR,
            client_der,
        ] {
            mac.update(part);
        }
        let mut integrity = [0; 32];
        integrity.copy_from_slice(mac.sign().as_ref());

        Self {
            to_client: expand(&prk, &format!("a_to_b;{stream}")),
            to_server: expand(&prk, &format!("b_to_a;{stream}")),
            server_id,
            integrity,
        }
    }

    /// Подпись для пакета `key` клиента.
    pub fn signature(&self) -> [u8; 32] {
        self.integrity
    }

    /// Сходится ли подпись клиента (сравнение за постоянное время).
    pub fn verify(&self, signature: &[u8]) -> bool {
        signature.len() == self.integrity.len()
            && signature
                .iter()
                .zip(&self.integrity)
                .fold(0, |acc, (a, b)| acc | (a ^ b))
                == 0
    }

    pub fn server_cipher(&self) -> StreamCipher {
        let (to_client, to_server) = self.ivs();
        StreamCipher::new((&self.to_client, &to_client), (&self.to_server, &to_server))
    }

    pub fn client_cipher(&self) -> StreamCipher {
        let (to_client, to_server) = self.ivs();
        StreamCipher::new((&self.to_server, &to_server), (&self.to_client, &to_client))
    }

    /// `StreamCryptoUtils.IVGenerator`: `java.util.Random` от
    /// `Arrays.hashCode(подпись)`; сначала вектор к клиенту, затем к серверу.
    fn ivs(&self) -> ([u8; 16], [u8; 16]) {
        let hash = self.integrity.iter().fold(1i32, |h, &b| {
            h.wrapping_mul(31).wrapping_add(i32::from(b as i8))
        });
        const MASK: u64 = (1 << 48) - 1;
        let mut state = (i64::from(hash) as u64 ^ 0x5_DEEC_E66D) & MASK;
        let mut next = || {
            let mut iv = [0; 16];
            for word in iv.as_chunks_mut::<4>().0 {
                state = state.wrapping_mul(0x5_DEEC_E66D).wrapping_add(0xB) & MASK;
                *word = ((state >> 16) as u32).to_le_bytes();
            }
            iv
        };
        (next(), next())
    }
}

fn expand<const N: usize>(prk: &hkdf::Prk, info: &str) -> [u8; N] {
    struct Len(usize);
    impl hkdf::KeyType for Len {
        fn len(&self) -> usize {
            self.0
        }
    }
    let mut out = [0; N];
    prk.expand(&[info.as_bytes()], Len(N))
        .and_then(|okm| okm.fill(&mut out))
        .expect("HKDF: длина ключа не больше 32 байт");
    out
}

/// Base32 с алфавитом `0-9A-V`; длина кратна 5 байтам, дополнения нет.
fn base32_hex(data: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV";
    let mut out = String::with_capacity(data.len() / 5 * 8);
    for chunk in data.as_chunks::<5>().0 {
        let bits = chunk.iter().fold(0u64, |acc, &b| acc << 8 | u64::from(b));
        for i in (0..8).rev() {
            out.push(ALPHABET[(bits >> (i * 5)) as usize & 31] as char);
        }
    }
    out
}

/// Пара шифраторов соединения: у каждого направления свои ключ и IV.
pub struct StreamCipher {
    enc: cfb8::Encryptor<Aes128>,
    dec: cfb8::Decryptor<Aes128>,
}

#[chunkwake_units::own_unit]
impl StreamCipher {
    /// Пары «ключ, IV»: исходящее направление и входящее.
    pub fn new(out: (&[u8; 16], &[u8; 16]), inp: (&[u8; 16], &[u8; 16])) -> Self {
        Self {
            enc: cfb8::Encryptor::new(out.0.into(), out.1.into()),
            dec: cfb8::Decryptor::new(inp.0.into(), inp.1.into()),
        }
    }

    /// Весь срез одним вызовом: бэкенд AES берётся один раз, а не на байт.
    pub fn encrypt(&mut self, data: &mut [u8]) {
        self.enc.encrypt_blocks_mut(as_blocks(data));
    }

    pub fn decrypt(&mut self, data: &mut [u8]) {
        self.dec.decrypt_blocks_mut(as_blocks(data));
    }
}

/// Блок CFB8 — один байт (`GenericArray<u8, U1>`, та же раскладка, что у `u8`).
fn as_blocks(data: &mut [u8]) -> &mut [GenericArray<u8, cfb8::cipher::consts::U1>] {
    // SAFETY: `GenericArray<u8, U1>` — `repr(transparent)` над `[u8; 1]`.
    unsafe { std::slice::from_raw_parts_mut(data.as_mut_ptr().cast(), data.len()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: SessionInfo = SessionInfo {
        protocol: 779,
        salt: 0x0123_4567_89ab_cdef,
        authenticate: true,
        player: "Ethosa_1",
    };

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }

    fn symmetric() -> StreamCipher {
        let secret = [3u8; 16];
        StreamCipher::new((&secret, &secret), (&secret, &secret))
    }

    /// Значения сняты запуском классов `util.crypto` из server.jar 26.4.1.
    #[test]
    fn derived_keys_match_vanilla() {
        let secret = hex("c78083d2b7ae58b97b0b8b653b6c7021302854d18da1c16e112667e77bf65f3f");
        let server = hex(
            "302a300506032b656e032100a625bc58ae5c978fccbaec9525e789cb558a3b12ede9379cb5d54a3b81011955",
        );
        let client = hex(
            "302a300506032b656e0321006c2548ff3cb6df60f86b4734ee35e9b4626fd63e5ea6a3f4341ec12e98922668",
        );
        let keys = SessionKeys::derive(&secret, &server, &client, &INFO);
        assert_eq!(keys.to_server[..], hex("0bd391ce3ebbc198c283c1875c50999b"));
        assert_eq!(keys.to_client[..], hex("98be7b757367a0b6e486ff2fa28b0f86"));
        assert_eq!(keys.server_id, "OATS8F0JD9DC6ABCUQIHVATQFVC3LVKO4O4B6JG1");
        assert_eq!(
            keys.integrity[..],
            hex("d0d5b791c4cde1b2a2f1ee983f1fd05db2e91e189e0cbbee289c46391b547abf")
        );
        let (to_client, to_server) = keys.ivs();
        assert_eq!(to_client[..], hex("51042582f9bae016a022ac2e53abe085"));
        assert_eq!(to_server[..], hex("54455589264db1909cb00304edea5aa5"));
    }

    #[test]
    fn both_sides_agree() {
        let (server, client) = (
            KeyExchange::generate().unwrap(),
            KeyExchange::generate().unwrap(),
        );
        let (server_der, client_der) = (server.public_der.clone(), client.public_der.clone());
        let a = server.server_keys(&client_der, &INFO).unwrap();
        let b = client.client_keys(&server_der, &INFO).unwrap();
        assert_eq!(a.server_id, b.server_id);
        assert!(a.verify(&b.signature()));
        assert!(!a.verify(&[0; 32]) && !a.verify(&[]));

        let (mut server, mut client) = (a.server_cipher(), b.client_cipher());
        for (from, to) in [(true, b"to client"), (false, b"to server")] {
            let mut data = *to;
            let (x, y) = if from {
                (&mut server, &mut client)
            } else {
                (&mut client, &mut server)
            };
            x.encrypt(&mut data);
            assert_ne!(&data, to);
            y.decrypt(&mut data);
            assert_eq!(&data, to);
        }
    }

    #[test]
    fn rejects_foreign_keys() {
        let key = || KeyExchange::generate().unwrap();
        assert!(key().server_keys(&[1, 2, 3], &INFO).is_none());
        // Точка малого порядка дала бы нулевой общий секрет.
        let zero = [&X25519_SPKI[..], &[0; 32]].concat();
        assert!(key().server_keys(&zero, &INFO).is_none());
    }

    #[test]
    fn bulk_matches_per_byte() {
        let secret = [3u8; 16];
        let data: Vec<u8> = (0..5000u32).map(|i| (i * 31 % 251) as u8).collect();
        let mut bulk = data.clone();
        let mut c = symmetric();
        c.encrypt(&mut bulk[..100]);
        c.encrypt(&mut bulk[100..]);
        let mut one = data.clone();
        let mut e = cfb8::Encryptor::<Aes128>::new((&secret).into(), (&secret).into());
        for b in &mut one {
            let mut block = GenericArray::from([*b]);
            e.encrypt_block_mut(&mut block);
            *b = block[0];
        }
        assert_eq!(bulk, one);
        symmetric().decrypt(&mut bulk);
        assert_eq!(bulk, data);
    }

    #[test]
    fn cfb8_stream_roundtrip_in_pieces() {
        let (mut a, mut b) = (symmetric(), symmetric());
        let plain: Vec<u8> = (0..=255).collect();
        let mut data = plain.clone();
        a.encrypt(&mut data[..100]);
        a.encrypt(&mut data[100..]);
        assert_ne!(data, plain);
        b.decrypt(&mut data[..7]);
        b.decrypt(&mut data[7..]);
        assert_eq!(data, plain);
    }
}
