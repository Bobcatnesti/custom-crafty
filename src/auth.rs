//! Online-mode pre-wake authentication (R1 spike, implemented):
//! we act as the server for the login encryption handshake, verify the
//! shared secret + token (RSA PKCS#1 v1.5), confirm the profile with
//! Mojang's `hasJoined`, and return the authenticated UUID plus the shared
//! secret so the caller can continue the (encrypted) login itself.
//! The real backend re-authenticates after transfer — this never bypasses it.

use crate::admission::minecraft_server_hash;
use crate::proto::{frame, mc_string, prefixed_bytes, Cursor, Packet};
use aes::cipher::{BlockEncrypt, KeyInit};
use anyhow::{bail, Context, Result};
use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

pub const SESSION_SERVER_BASE: &str = "https://sessionserver.mojang.com";

static SERVER_KEYPAIR: std::sync::OnceLock<Option<(rsa::PrivateKey, Vec<u8>)>> =
    std::sync::OnceLock::new();

fn server_keypair() -> Result<(rsa::PrivateKey, Vec<u8>)> {
    use rsa::pkcs8::EncodePublicKey;
    if let Some(Some(pair)) = SERVER_KEYPAIR.get() {
        return Ok(pair.clone());
    }
    let mut rng = rand::rng();
    let key = rsa::PrivateKey::new(&mut rng, 1024).context("RSA keypair generation")?;
    let der = key
        .to_public_key()
        .to_public_key_der()
        .context("encoding RSA public key")?
        .to_vec();
    let pair = (key, der);
    match SERVER_KEYPAIR.set(Some(pair.clone())) {
        Ok(()) => Ok(pair),
        Err(_) => match SERVER_KEYPAIR.get() {
            Some(Some(existing)) => Ok(existing.clone()),
            _ => Ok(pair),
        },
    }
}

static MOJANG_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();

fn mojang_client() -> Result<&'static reqwest::Client> {
    if let Some(c) = MOJANG_CLIENT.get() {
        return Ok(c);
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .context("building sessionserver client")?;
    match MOJANG_CLIENT.set(client) {
        Ok(()) => Ok(MOJANG_CLIENT.get().unwrap()),
        Err(_) => Ok(MOJANG_CLIENT.get().unwrap()),
    }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

#[derive(Debug, Clone)]
pub struct AuthenticatedProfile {
    pub uuid: [u8; 16],
    pub name: String,
}

/// Perform the server side of the encryption handshake on a plaintext stream.
/// On success returns (profile, shared_secret); the caller then wraps the
/// split stream halves in EncryptedReader/EncryptedWriter with that secret.
/// All failures occur *before* encryption is enabled, so the caller can
/// still send a plaintext Login Disconnect.
pub async fn perform_online_auth<S>(
    stream: &mut S,
    username: &str,
    peer_ip: Option<IpAddr>,
    prevent_proxy_connections: bool,
    profile: &crate::proto::ProtocolProfile,
) -> Result<(AuthenticatedProfile, [u8; 16])>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    if profile.login_encryption_request < 0 {
        bail!(
            "online-mode encryption handshake changed in protocol {} (no hello packet); not yet supported",
            profile.protocol
        );
    }
    // Vanilla servers generate one RSA keypair at startup and reuse it;
    // regenerating per login would let unauthenticated attempts burn CPU.
    let (private_key, public_der) = server_keypair()?;

    let verify_token: [u8; 4] = rand::random();
    let mut payload = mc_string("");
    payload.extend(prefixed_bytes(&public_der));
    payload.extend(prefixed_bytes(&verify_token));
    if profile.encryption_should_authenticate {
        payload.push(1); // should_authenticate = true (1.20.5+ field)
    }
    let req = frame(profile.login_encryption_request, &payload);
    stream
        .write_all(&req)
        .await
        .context("sending encryption request")?;

    let resp: Packet = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        crate::proto::read_packet(stream, 1024),
    )
    .await
    .context("timed out waiting for encryption response")??;
    if resp.id != profile.login_key {
        bail!(
            "unexpected packet id {} while expecting encryption response",
            resp.id
        );
    }
    let mut cur = Cursor::new(&resp.data);
    let enc_secret = cur
        .prefixed_bytes(512)
        .context("reading encrypted shared secret")?;
    let enc_token = cur
        .prefixed_bytes(512)
        .context("reading encrypted verify token")?;

    let (secret, token_ok) = tokio::task::spawn_blocking({
        let private_key = private_key.clone();
        move || -> Result<(Vec<u8>, bool)> {
            use rsa::pkcs1v15::Pkcs1v15Encrypt;
            let secret = private_key
                .decrypt(Pkcs1v15Encrypt, &enc_secret)
                .context("decrypting shared secret")?;
            let token = private_key
                .decrypt(Pkcs1v15Encrypt, &enc_token)
                .context("decrypting verify token")?;
            Ok((secret, ct_eq(&token, &verify_token)))
        }
    })
    .await
    .context("RSA decrypt task")??;
    if !token_ok {
        bail!("verify token mismatch");
    }
    if secret.len() != 16 {
        bail!("shared secret length {} != 16", secret.len());
    }
    let mut secret_arr = [0u8; 16];
    secret_arr.copy_from_slice(&secret);

    // Confirm with Mojang: GET hasJoined?username&serverId[&ip]
    let server_hash = minecraft_server_hash("", &secret_arr, &public_der);
    let http = mojang_client()?;
    let mut url = format!(
        "{SESSION_SERVER_BASE}/session/minecraft/hasJoined?username={}&serverId={}",
        urlencode(username),
        urlencode(&server_hash)
    );
    if prevent_proxy_connections {
        // Audit L-E: demanding the ip check but unable to supply the
        // peer IP must fail closed, not silently skip the parameter.
        match peer_ip {
            Some(ip) => url.push_str(&format!("&ip={}", urlencode(&ip.to_string()))),
            None => bail!("prevent-proxy-connections is on but the peer IP is unknown"),
        }
    }
    let resp = http
        .get(&url)
        .send()
        .await
        .context("hasJoined request failed")?;
    if resp.status() == reqwest::StatusCode::NO_CONTENT {
        bail!("sessionserver hasJoined returned 204 (profile not found for this serverId)");
    }
    if !resp.status().is_success() {
        bail!("sessionserver hasJoined returned HTTP {}", resp.status());
    }
    let body: serde_json::Value = resp.json().await.context("parsing hasJoined response")?;
    let id_hex = body
        .get("id")
        .and_then(|v| v.as_str())
        .context("hasJoined response missing profile id")?;
    // Audit L-E: a missing name must fail, not default to the login
    // username (which would make the mismatch check below vacuous).
    let profile_name = body
        .get("name")
        .and_then(|v| v.as_str())
        .context("hasJoined response missing profile name")?;
    if !profile_name.eq_ignore_ascii_case(username) {
        bail!("hasJoined profile name {profile_name:?} does not match login name {username:?}");
    }
    let uuid = parse_hex_uuid(id_hex).context("parsing hasJoined profile id")?;
    Ok((
        AuthenticatedProfile {
            uuid,
            name: profile_name.to_string(),
        },
        secret_arr,
    ))
}

fn urlencode(s: &str) -> String {
    // Usernames and hashes are [A-Za-z0-9_-]; encode conservatively anyway.
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn parse_hex_uuid(s: &str) -> Result<[u8; 16]> {
    let clean: String = s.chars().filter(|c| *c != '-').collect();
    if clean.len() != 32 || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("invalid uuid hex {s:?}");
    }
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = u8::from_str_radix(&clean[i * 2..i * 2 + 2], 16)?;
    }
    Ok(out)
}

/// AES-128 CFB8 (Minecraft protocol encryption), implemented directly:
/// per byte, encrypt the 16-byte shift register with AES, XOR the first
/// keystream byte, then shift the register left and insert the ciphertext
/// byte. Key = IV = shared secret. Verified against the published
/// RustCrypto CFB8 test vector in `cfb8_vector` test below.
struct AesCfb8 {
    cipher: aes::Aes128,
    shift: [u8; 16],
}

impl AesCfb8 {
    fn new(secret: &[u8; 16]) -> Self {
        Self {
            cipher: aes::Aes128::new_from_slice(secret).expect("16-byte key"),
            shift: *secret,
        }
    }

    fn keystream_byte(&mut self) -> u8 {
        let mut block = aes::cipher::generic_array::GenericArray::clone_from_slice(&self.shift);
        self.cipher.encrypt_block(&mut block);
        block[0]
    }

    fn encrypt_bytes(&mut self, data: &mut [u8]) {
        for b in data.iter_mut() {
            *b ^= self.keystream_byte();
            self.shift.copy_within(1.., 0);
            self.shift[15] = *b;
        }
    }

    fn decrypt_bytes(&mut self, data: &mut [u8]) {
        for b in data.iter_mut() {
            let cipher_byte = *b;
            *b ^= self.keystream_byte();
            self.shift.copy_within(1.., 0);
            self.shift[15] = cipher_byte;
        }
    }
}

/// AES/CFB8 decrypting reader. CFB8 is a stream cipher: decrypting exactly
/// the bytes placed into the caller's buffer keeps the keystream in sync
/// (length prefixes are encrypted too, so framing works unchanged).
pub struct EncryptedReader<R> {
    inner: R,
    cipher: AesCfb8,
}

impl<R> EncryptedReader<R> {
    pub fn new(inner: R, secret: &[u8; 16]) -> Self {
        Self {
            inner,
            cipher: AesCfb8::new(secret),
        }
    }
}

impl<R> AsyncRead for EncryptedReader<R>
where
    R: AsyncRead + Unpin,
{
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let me = &mut *self;
        let before = buf.filled().len();
        match Pin::new(&mut me.inner).poll_read(cx, buf) {
            Poll::Ready(Ok(())) => {
                // Decrypt exactly the bytes just filled: CFB8 keystream state
                // must advance only by what the caller actually consumed.
                let n = buf.filled().len() - before;
                let filled = &mut buf.filled_mut()[before..before + n];
                me.cipher.decrypt_bytes(filled);
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

/// AES/CFB8 encrypting writer with explicit pending-buffer state so partial
/// writes never lose or re-encrypt bytes.
pub struct EncryptedWriter<W> {
    inner: W,
    cipher: AesCfb8,
    pending: Vec<u8>,
    offset: usize,
    /// Length of the plaintext buffer that created `pending`. `poll_write`
    /// asserts the next call passes exactly the unconsumed remainder
    /// (`pending_src_len - offset`) while a write is pending, so a
    /// different buffer can never be silently discarded
    /// (2026-12-21 audit H-1). Only `write_all` is used today, for
    /// which this invariant always holds.
    pending_src_len: usize,
}

impl<W> EncryptedWriter<W> {
    pub fn new(inner: W, secret: &[u8; 16]) -> Self {
        Self {
            inner,
            cipher: AesCfb8::new(secret),
            pending: Vec::new(),
            offset: 0,
            pending_src_len: 0,
        }
    }

    fn poll_drain_pending(&mut self, cx: &mut TaskContext<'_>) -> Poll<io::Result<()>>
    where
        W: AsyncWrite + Unpin,
    {
        loop {
            if self.pending.is_empty() {
                return Poll::Ready(Ok(()));
            }
            match Pin::new(&mut self.inner).poll_write(cx, &self.pending[self.offset..]) {
                Poll::Ready(Ok(0)) => {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "failed to write pending encrypted bytes",
                    )))
                }
                Poll::Ready(Ok(n)) => {
                    self.offset += n;
                    if self.offset >= self.pending.len() {
                        self.pending.clear();
                        self.offset = 0;
                        return Poll::Ready(Ok(()));
                    }
                }
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

impl<W> AsyncWrite for EncryptedWriter<W>
where
    W: AsyncWrite + Unpin,
{
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        let me = &mut *self;
        if me.pending.is_empty() {
            let mut encrypted = data.to_vec();
            me.cipher.encrypt_bytes(&mut encrypted);
            me.pending = encrypted;
            me.offset = 0;
            me.pending_src_len = data.len();
        } else {
            debug_assert_eq!(
                data.len(),
                me.pending_src_len - me.offset,
                "EncryptedWriter poll_write: a different buffer arrived while a write is pending"
            );
        }
        // Bytes of THIS call's `data` consumed so far (pending may span calls
        // when write_all re-invokes us with the unconsumed remainder).
        let start_offset = me.offset;
        match Pin::new(&mut me.inner).poll_write(cx, &me.pending[me.offset..]) {
            Poll::Ready(Ok(n)) => {
                me.offset += n;
                if me.offset >= me.pending.len() {
                    me.pending.clear();
                    me.offset = 0;
                    Poll::Ready(Ok(data.len()))
                } else {
                    Poll::Ready(Ok(me.offset - start_offset))
                }
            }
            Poll::Ready(Err(e)) => Poll::Ready(Err(e)),
            Poll::Pending => {
                if me.offset > start_offset {
                    Poll::Ready(Ok(me.offset - start_offset))
                } else {
                    Poll::Pending
                }
            }
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<io::Result<()>> {
        match self.poll_drain_pending(cx) {
            Poll::Ready(Ok(())) => Pin::new(&mut self.inner).poll_flush(cx),
            other => other,
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<io::Result<()>> {
        match self.poll_drain_pending(cx) {
            Poll::Ready(Ok(())) => Pin::new(&mut self.inner).poll_shutdown(cx),
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::mc_string;
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn aes_cfb8_roundtrip_over_duplex() {
        let secret = [7u8; 16];
        // Opposite duplex ends: writer side encrypts into the pipe,
        // reader side decrypts out of it (split halves of one end do NOT loop back).
        let (client, server) = tokio::io::duplex(4096);
        let mut enc_reader = EncryptedReader::new(server, &secret);
        let mut enc_writer = EncryptedWriter::new(client, &secret);

        let payload = crate::proto::frame(2, &mc_string("hello-secret"));
        enc_writer.write_all(&payload).await.unwrap();
        enc_writer.flush().await.unwrap();

        let pkt = crate::proto::read_packet(&mut enc_reader, 1024)
            .await
            .unwrap();
        assert_eq!(pkt.id, 2);
        let mut c = Cursor::new(&pkt.data);
        assert_eq!(c.string(64).unwrap(), "hello-secret");
    }

    #[test]
    fn cfb8_published_vector_and_chunking() {
        // Published RustCrypto CFB8 example vector.
        let key: [u8; 16] = *b"very secret key.";
        let iv: [u8; 16] = *b"unique init vect";
        let mut secret = [0u8; 16];
        secret.copy_from_slice(&key);
        let mut c = AesCfb8 {
            cipher: aes::Aes128::new_from_slice(&key).unwrap(),
            shift: iv,
        };
        let mut data = b"The quick brown fox jumps over the lazy dog.".to_vec();
        // Encrypt in 3-byte chunks: keystream state must carry across chunks.
        for chunk in data.chunks_mut(3) {
            c.encrypt_bytes(chunk);
        }
        let expected = hex_bytes("8fb603d866a1181c08506c7537ee9cad35be8ff8e0c795269d735d04c0a93017b1a748e025146b6823fc9ad3");
        assert_eq!(data, expected);
        let mut d = AesCfb8 {
            cipher: aes::Aes128::new_from_slice(&key).unwrap(),
            shift: iv,
        };
        for chunk in data.chunks_mut(5) {
            d.decrypt_bytes(chunk);
        }
        assert_eq!(data, b"The quick brown fox jumps over the lazy dog.");
        let _ = secret;
    }

    fn hex_bytes(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn rsa_pkcs1_roundtrip() {
        use rsa::pkcs1v15::Pkcs1v15Encrypt;
        let mut rng = rand::rng();
        let key = rsa::PrivateKey::new(&mut rng, 1024).unwrap();
        let msg = b"0123456789abcdef";
        let enc = key
            .to_public_key()
            .encrypt(&mut rng, Pkcs1v15Encrypt, msg)
            .unwrap();
        let dec = key.decrypt(Pkcs1v15Encrypt, &enc).unwrap();
        assert_eq!(dec, msg);
    }

    #[test]
    fn hex_uuid_parse() {
        let b = parse_hex_uuid("069a79f444e94726a5befca90e38aaf5").unwrap();
        assert_eq!(
            crate::proto::format_uuid(&b),
            "069a79f4-44e9-4726-a5be-fca90e38aaf5"
        );
    }
}
