//! Minimal Minecraft Java wire primitives (clean-room, from documented protocol formats).
//! All reads are bounded: packet lengths are validated before allocation.

use anyhow::{bail, Result};
use tokio::io::{AsyncRead, AsyncReadExt};

/// Packet IDs for Minecraft 26.2 / protocol 776, derived from the vanilla
/// server jar's own data-generation report (`net.minecraft.data.Main --reports`,
/// reports/packets.json) — NOT copied from the 26.3/777 wiki tables
/// (e.g. Configuration Transfer is 11 in 776, 12 in 777).
#[allow(dead_code)] // complete 26.2 table; unused entries are used as M8 expands versions
pub mod p776 {
    pub const HANDSHAKE_INTENTION: i32 = 0;
    pub const STATUS_RESPONSE: i32 = 0;
    pub const STATUS_PONG: i32 = 1;
    pub const STATUS_REQUEST: i32 = 0;
    pub const STATUS_PING: i32 = 1;

    pub const LOGIN_DISCONNECT: i32 = 0;
    pub const LOGIN_ENCRYPTION_REQUEST: i32 = 1; // "hello"
    pub const LOGIN_SUCCESS: i32 = 2; // "login_finished"
    pub const LOGIN_COMPRESSION: i32 = 3;
    pub const LOGIN_HELLO: i32 = 0; // Login Start (serverbound)
    pub const LOGIN_KEY: i32 = 1; // Encryption Response (serverbound)
    pub const LOGIN_ACKNOWLEDGED: i32 = 3; // serverbound

    pub const CONFIG_DISCONNECT: i32 = 2;
    pub const CONFIG_FINISH: i32 = 3;
    pub const CONFIG_KEEP_ALIVE: i32 = 4;
    pub const CONFIG_TRANSFER: i32 = 11;
    pub const CONFIG_SHOW_DIALOG: i32 = 18;
    pub const CONFIG_CLIENT_INFORMATION: i32 = 0; // serverbound
    pub const CONFIG_FINISH_ACK: i32 = 3; // Acknowledge Finish Configuration (serverbound)
    pub const CONFIG_KEEP_ALIVE_SB: i32 = 4; // serverbound
}

/// Packet IDs for Minecraft 26.3 / protocol 777, derived from the vanilla
/// 26.3 server jar's own data-generation report (jar SHA-1
/// `33680f5f2ac32864d6d7cf5e56a705fdb3e05f4c`, generated on the Wyse with
/// `net.minecraft.data.Main --reports`). Identical to 776 except
/// Configuration Transfer 12 (776: 11 — a packet inserted before it) and
/// the dialog/code-of-conduct IDs shifting by one (unused). Field layouts
/// jar-class-verified unchanged: LoginFinished = GameProfile + sessionId,
/// Transfer = host String + port VarInt (class-file field inspection).
#[allow(dead_code)]
pub mod p777 {
    pub const HANDSHAKE_INTENTION: i32 = 0;
    pub const STATUS_RESPONSE: i32 = 0;
    pub const STATUS_PONG: i32 = 1;
    pub const STATUS_REQUEST: i32 = 0;
    pub const STATUS_PING: i32 = 1;

    pub const LOGIN_DISCONNECT: i32 = 0;
    pub const LOGIN_ENCRYPTION_REQUEST: i32 = 1; // "hello"
    pub const LOGIN_SUCCESS: i32 = 2; // "login_finished"
    pub const LOGIN_COMPRESSION: i32 = 3;
    pub const LOGIN_HELLO: i32 = 0; // Login Start (serverbound)
    pub const LOGIN_KEY: i32 = 1; // Encryption Response (serverbound)
    pub const LOGIN_ACKNOWLEDGED: i32 = 3; // serverbound

    pub const CONFIG_DISCONNECT: i32 = 2;
    pub const CONFIG_FINISH: i32 = 3;
    pub const CONFIG_KEEP_ALIVE: i32 = 4;
    pub const CONFIG_TRANSFER: i32 = 12;
    pub const CONFIG_SHOW_DIALOG: i32 = 19;
    pub const CONFIG_CLIENT_INFORMATION: i32 = 0; // serverbound
    pub const CONFIG_FINISH_ACK: i32 = 3; // Acknowledge Finish Configuration (serverbound)
    pub const CONFIG_KEEP_ALIVE_SB: i32 = 4; // serverbound
}

/// Packet IDs for Minecraft 26.4 / protocol 778, derived from the vanilla
/// 26.4 server jar's own data-generation report (jar SHA-1
/// `61082a6d523bb729ae1e775a0c3c74bdee576c27`, tools/extract_profile.py).
/// 26.4 replaced the login `hello` (Encryption Request) packet with a
/// `key` packet (clientbound id 1) — the online-mode handshake changed, so
/// LOGIN_ENCRYPTION_REQUEST is the -1 sentinel (offline fabricated login
/// is unaffected; online takeover bails explicitly). Transfer stays 12;
/// LoginFinished still carries GameProfile + sessionId (jar-class-verified).
#[allow(dead_code)]
pub mod p778 {
    pub const HANDSHAKE_INTENTION: i32 = 0;
    pub const STATUS_RESPONSE: i32 = 0;
    pub const STATUS_PONG: i32 = 1;
    pub const STATUS_REQUEST: i32 = 0;
    pub const STATUS_PING: i32 = 1;

    pub const LOGIN_DISCONNECT: i32 = 0;
    pub const LOGIN_ENCRYPTION_REQUEST: i32 = -1; // absent in 26.4 (key packet instead)
    pub const LOGIN_SUCCESS: i32 = 2; // "login_finished"
    pub const LOGIN_COMPRESSION: i32 = 3; // "setup_compression" in 26.4
    pub const LOGIN_HELLO: i32 = 0; // Login Start (serverbound)
    pub const LOGIN_KEY: i32 = 1; // Key Response (serverbound)
    pub const LOGIN_ACKNOWLEDGED: i32 = 3; // serverbound

    pub const CONFIG_DISCONNECT: i32 = 2;
    pub const CONFIG_FINISH: i32 = 3;
    pub const CONFIG_KEEP_ALIVE: i32 = 4;
    pub const CONFIG_TRANSFER: i32 = 12;
    pub const CONFIG_SHOW_DIALOG: i32 = 19;
    pub const CONFIG_CLIENT_INFORMATION: i32 = 0; // serverbound
    pub const CONFIG_FINISH_ACK: i32 = 3; // Acknowledge Finish Configuration (serverbound)
    pub const CONFIG_KEEP_ALIVE_SB: i32 = 4; // serverbound
}

/// Per-protocol template (D-012 bare minimum + era layout flags).
/// One row per supported protocol — adding a version means adding a row
/// (IDs from that version's jar data report, flags from its packet class
/// layouts; see tools/extract_profile.py), never copying another row's
/// numbers. Unknown protocols have no profile and take the
/// wake-then-reconnect fallback instead of the hold path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProtocolProfile {
    pub protocol: i32,
    pub version_name: &'static str,
    pub status_response: i32,
    pub status_ping: i32,
    pub status_pong: i32,
    pub status_request: i32,
    pub login_disconnect: i32,
    pub login_encryption_request: i32,
    pub login_success: i32,
    pub login_hello: i32,
    pub login_key: i32,
    pub login_acknowledged: i32,
    pub config_disconnect: i32,
    pub config_keep_alive: i32,
    pub config_transfer: i32,
    /// Era flags (layout differences beyond IDs):
    pub has_config_phase: bool,
    pub supports_transfer: bool,
    pub login_start_has_uuid: bool,
    pub login_success_session_id: bool,
    pub encryption_should_authenticate: bool,
}

const P776: ProtocolProfile = ProtocolProfile {
    protocol: 776,
    version_name: "26.2",
    status_response: p776::STATUS_RESPONSE,
    status_ping: p776::STATUS_PING,
    status_pong: p776::STATUS_PONG,
    status_request: p776::STATUS_REQUEST,
    login_disconnect: p776::LOGIN_DISCONNECT,
    login_encryption_request: p776::LOGIN_ENCRYPTION_REQUEST,
    login_success: p776::LOGIN_SUCCESS,
    login_hello: p776::LOGIN_HELLO,
    login_key: p776::LOGIN_KEY,
    login_acknowledged: p776::LOGIN_ACKNOWLEDGED,
    config_disconnect: p776::CONFIG_DISCONNECT,
    config_keep_alive: p776::CONFIG_KEEP_ALIVE,
    config_transfer: p776::CONFIG_TRANSFER,
    has_config_phase: true,
    supports_transfer: true,
    login_start_has_uuid: true,
    login_success_session_id: true,
    encryption_should_authenticate: true,
};

const P777: ProtocolProfile = ProtocolProfile {
    protocol: 777,
    version_name: "26.3",
    status_response: p777::STATUS_RESPONSE,
    status_ping: p777::STATUS_PING,
    status_pong: p777::STATUS_PONG,
    status_request: p777::STATUS_REQUEST,
    login_disconnect: p777::LOGIN_DISCONNECT,
    login_encryption_request: p777::LOGIN_ENCRYPTION_REQUEST,
    login_success: p777::LOGIN_SUCCESS,
    login_hello: p777::LOGIN_HELLO,
    login_key: p777::LOGIN_KEY,
    login_acknowledged: p777::LOGIN_ACKNOWLEDGED,
    config_disconnect: p777::CONFIG_DISCONNECT,
    config_keep_alive: p777::CONFIG_KEEP_ALIVE,
    config_transfer: p777::CONFIG_TRANSFER,
    has_config_phase: true,
    supports_transfer: true,
    login_start_has_uuid: true,
    login_success_session_id: true,
    encryption_should_authenticate: true,
};

const P778: ProtocolProfile = ProtocolProfile {
    protocol: 778,
    version_name: "26.4",
    status_response: p778::STATUS_RESPONSE,
    status_ping: p778::STATUS_PING,
    status_pong: p778::STATUS_PONG,
    status_request: p778::STATUS_REQUEST,
    login_disconnect: p778::LOGIN_DISCONNECT,
    login_encryption_request: p778::LOGIN_ENCRYPTION_REQUEST,
    login_success: p778::LOGIN_SUCCESS,
    login_hello: p778::LOGIN_HELLO,
    login_key: p778::LOGIN_KEY,
    login_acknowledged: p778::LOGIN_ACKNOWLEDGED,
    config_disconnect: p778::CONFIG_DISCONNECT,
    config_keep_alive: p778::CONFIG_KEEP_ALIVE,
    config_transfer: p778::CONFIG_TRANSFER,
    has_config_phase: true,
    supports_transfer: true,
    login_start_has_uuid: true,
    login_success_session_id: true,
    encryption_should_authenticate: false,
};

/// The template table: one row per supported protocol.
pub const PROFILES: &[ProtocolProfile] = &[P776, P777, P778];

pub fn profile_for(protocol: i32) -> Option<&'static ProtocolProfile> {
    PROFILES.iter().find(|p| p.protocol == protocol)
}

pub fn encode_varint(value: i32, out: &mut Vec<u8>) {
    // Logical shift on the unsigned view: arithmetic >> on negatives never reaches 0.
    let mut v = value as u32;
    loop {
        let mut byte = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if v == 0 {
            break;
        }
    }
}

pub fn varint_bytes(value: i32) -> Vec<u8> {
    let mut v = Vec::with_capacity(5);
    encode_varint(value, &mut v);
    v
}

pub fn mc_string(s: &str) -> Vec<u8> {
    let mut out = varint_bytes(s.len() as i32);
    out.extend_from_slice(s.as_bytes());
    out
}

pub fn prefixed_bytes(b: &[u8]) -> Vec<u8> {
    let mut out = varint_bytes(b.len() as i32);
    out.extend_from_slice(b);
    out
}

/// Frame a packet: VarInt(length = id + payload) ‖ VarInt(id) ‖ payload.
pub fn frame(packet_id: i32, payload: &[u8]) -> Vec<u8> {
    let mut body = varint_bytes(packet_id);
    body.extend_from_slice(payload);
    let mut out = varint_bytes(body.len() as i32);
    out.extend_from_slice(&body);
    out
}

#[derive(Debug, Clone)]
pub struct Packet {
    pub id: i32,
    /// Payload bytes after the packet id.
    pub data: Vec<u8>,
    /// Full packet as read (length prefix + id + payload), for transparent relay.
    pub raw: Vec<u8>,
}

/// Read one framed packet. `max_len` bounds the announced body length and is
/// checked *before* allocating the body buffer.
pub async fn read_packet<R: AsyncRead + Unpin>(reader: &mut R, max_len: usize) -> Result<Packet> {
    read_packet_prefixed(reader, None, max_len).await
}

/// Like `read_packet`, but the first length byte was already consumed
/// (used to peek at the stream's first byte for legacy-ping detection).
/// The returned `raw` still includes that byte.
pub async fn read_packet_prefixed<R: AsyncRead + Unpin>(
    reader: &mut R,
    first_byte: Option<u8>,
    max_len: usize,
) -> Result<Packet> {
    let mut prefix: Vec<u8> = Vec::with_capacity(5);
    let mut len: i32 = 0;
    let mut shift = 0u32;
    let mut pending_first = first_byte;
    loop {
        let byte_val: u8 = if let Some(b) = pending_first.take() {
            b
        } else {
            let mut byte = [0u8; 1];
            let n = reader.read(&mut byte).await?;
            if n == 0 {
                bail!("eof while reading packet length");
            }
            byte[0]
        };
        prefix.push(byte_val);
        let byte = [byte_val];
        if prefix.len() > 5 {
            bail!("varint packet length too long");
        }
        len |= ((byte[0] & 0x7f) as i32) << shift;
        shift += 7;
        if byte[0] & 0x80 == 0 {
            break;
        }
        if shift >= 35 {
            bail!("varint packet length overflow");
        }
    }
    if len <= 0 {
        bail!("invalid packet length {len}");
    }
    if len as usize > max_len {
        bail!("packet length {len} exceeds max {max_len}");
    }
    let mut body = vec![0u8; len as usize];
    reader.read_exact(&mut body).await?;
    let mut cur = Cursor::new(&body);
    let id = cur.varint()?;
    let data = body[cur.pos..].to_vec();
    let mut raw = prefix;
    raw.extend_from_slice(&body);
    Ok(Packet { id, data, raw })
}

/// Cursor over a packet payload with bounded, checked readers.
#[derive(Debug, Clone)]
pub struct Cursor<'a> {
    buf: &'a [u8],
    pub pos: usize,
}

#[allow(dead_code)] // i64/boolean readers are used by upcoming packet handlers (M8)
impl<'a> Cursor<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.remaining() < n {
            bail!("packet truncated: need {n}, have {}", self.remaining());
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub fn varint(&mut self) -> Result<i32> {
        let mut value: i32 = 0;
        let mut shift = 0u32;
        loop {
            if self.pos >= self.buf.len() {
                bail!("eof in varint");
            }
            let byte = self.buf[self.pos];
            self.pos += 1;
            if shift >= 35 {
                bail!("varint too long");
            }
            value |= ((byte & 0x7f) as i32) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                break;
            }
        }
        Ok(value)
    }

    pub fn string(&mut self, max_chars: usize) -> Result<String> {
        let len = self.varint()?;
        if len < 0 || len as usize > max_chars * 3 {
            bail!("string length {len} out of bounds (max_chars {max_chars})");
        }
        let bytes = self.take(len as usize)?;
        let s =
            std::str::from_utf8(bytes).map_err(|e| anyhow::anyhow!("invalid utf-8 string: {e}"))?;
        Ok(s.to_string())
    }

    pub fn prefixed_bytes(&mut self, max_len: usize) -> Result<Vec<u8>> {
        let len = self.varint()?;
        if len < 0 || len as usize > max_len {
            bail!("prefixed bytes length {len} out of bounds (max {max_len})");
        }
        Ok(self.take(len as usize)?.to_vec())
    }

    pub fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn i64(&mut self) -> Result<i64> {
        let b = self.take(8)?;
        Ok(i64::from_be_bytes(b.try_into().unwrap()))
    }

    pub fn boolean(&mut self) -> Result<bool> {
        let b = self.take(1)?;
        Ok(b[0] != 0)
    }

    pub fn uuid_bytes(&mut self) -> Result<[u8; 16]> {
        let b = self.take(16)?;
        Ok(b.try_into().unwrap())
    }
}

/// Format 16 bytes as a canonical dashed UUID string.
pub fn format_uuid(bytes: &[u8; 16]) -> String {
    let h: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        h[0..4].join(""),
        h[4..6].join(""),
        h[6..8].join(""),
        h[8..10].join(""),
        h[10..16].join("")
    )
}

/// Minimal NBT STRING tag encoding (empty name), as used for modern
/// Text Component values in Configuration disconnects.
/// Assumption to re-verify against a real 26.2 client (see docs/WIKI-RESEARCH.md);
/// a malformed reason still results in a disconnect, which is the safe failure mode.
pub fn nbt_string_component(text: &str) -> Vec<u8> {
    // NBT string lengths are u16: truncate on a char boundary instead of wrapping.
    let mut truncated = String::new();
    for ch in text.chars() {
        if truncated.len() + ch.len_utf8() > 65535 {
            break;
        }
        truncated.push(ch);
    }
    let mut out = Vec::with_capacity(truncated.len() + 5);
    out.push(0x08); // TAG_String
    out.extend_from_slice(&0u16.to_be_bytes()); // empty name
    out.extend_from_slice(&(truncated.len() as u16).to_be_bytes());
    out.extend_from_slice(truncated.as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[test]
    fn varint_roundtrip() {
        for v in [0, 1, 127, 128, 25565, -1, i32::MIN, i32::MAX] {
            let bytes = varint_bytes(v);
            let mut c = Cursor::new(&bytes);
            assert_eq!(c.varint().unwrap(), v, "v={v}");
        }
    }

    #[tokio::test]
    async fn packet_roundtrip_and_bounds() {
        let framed = frame(0, &mc_string("hello"));
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(framed.clone()));
        let pkt = read_packet(&mut reader, 1024).await.unwrap();
        assert_eq!(pkt.id, 0);
        assert_eq!(pkt.raw, framed);
        let mut c = Cursor::new(&pkt.data);
        assert_eq!(c.string(16).unwrap(), "hello");

        // Oversized announced length must be rejected before allocation.
        let mut evil = varint_bytes(2_000_000);
        evil.extend_from_slice(&[0u8; 4]);
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(evil));
        assert!(read_packet(&mut reader, 1024).await.is_err());
    }

    #[tokio::test]
    async fn duplex_write_read() {
        let (mut a, mut b) = tokio::io::duplex(4096);
        a.write_all(&frame(3, &mc_string("x"))).await.unwrap();
        let pkt = read_packet(&mut b, 1024).await.unwrap();
        assert_eq!(pkt.id, 3);
    }
}
