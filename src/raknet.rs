//! RakNet (≤26.59 Bedrock era) session proxy: terminate + originate.
//!
//! Front Door terminates the client's RakNet session itself (offline
//! handshake OCR1/OCR2, its own GUID/sequence/reliability state) and
//! originates a second, independent RakNet session to the BDS backend.
//! Encapsulated payloads are translated between the two reliability
//! layers (fresh reliable/sequencing/ordering indices, ACK/NACK and
//! retransmission handled per session, split-packet reassembly across
//! datagrams and re-fragmentation at each side's MTU). Game payloads
//! (Bedrock batches, first byte 0xFE) pass through untouched; RakNet
//! system payloads (NewIncomingConnection 0x13, ConnectedPing/Pong
//! 0x00/0x03, DisconnectionNotification 0x15) are handled locally per
//! session. (0x19 is IncompatibleProtocolVersion, a handshake-stage
//! datagram in the BDS fork — see D-026.)
//!
//! Wire formats follow RakNet SL3 as used by BDS (protocol byte 11 in
//! OpenConnectionRequest1): datagrams `[flags][seq u24 LE][encapsulated…]`,
//! ACK `[0xC0][count u16 BE][record…]`, NACK `[0xA0]…`, record =
//! `[0x01][seq u24 LE]` single or `[0x00][start u24 LE][end u24 LE]` range
//! (ZIM RakNet ACK/NACK tables; D-026 fork note agrees). Split-chunk
//! header: `[compound size u32 BE][compound id u16 BE][index u32 BE]`
//! (ZIM RakNet Frame Set Packet; verified live by the Bedrock login
//! bot's >MTU Login batch — the previous u24-index-first order was
//! silently dropped by BDS).
//! Encapsulated header: `[flags][bit-length u16 BE][indices…][payload]`
//! with little-endian u24 indices.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::net::UdpSocket;
use tokio::sync::mpsc;

use crate::backend::BackendHandle;
use crate::bedrock::{now_millis, RAKNET_MAGIC};

// Offline message identifiers.
pub const ID_OPEN_CONNECTION_REPLY_1: u8 = 0x06;
pub const ID_OPEN_CONNECTION_REQUEST_2: u8 = 0x07;
pub const ID_OPEN_CONNECTION_REPLY_2: u8 = 0x08;
/// Session-level disconnect notification (ZIM RakNet 0x15; encapsulated).
pub const ID_DISCONNECTION_NOTIFICATION: u8 = 0x15;
/// Incompatible Protocol Version (handshake-stage datagram in the BDS
/// fork, D-026; also accepted as a session-teardown signal).
pub const ID_INCOMPATIBLE_PROTOCOL: u8 = 0x19;
pub const ID_NEW_INCOMING_CONNECTION: u8 = 0x13;
pub const ID_CONNECTED_PING: u8 = 0x00;
pub const ID_CONNECTED_PONG: u8 = 0x03;
pub const ID_CONNECTION_REQUEST: u8 = 0x09;
pub const ID_CONNECTION_REQUEST_ACCEPTED: u8 = 0x10;

/// RakNet protocol version BDS clients announce in OCR1 (SL3 era).
pub const RAKNET_PROTOCOL_VERSION: u8 = 11;
const MIN_MTU: usize = 576;
const MAX_MTU: usize = 1400;

/// Reliability classes (3-bit field). Index presence per class,
/// capture-verified against BDS 1.21.44.01 (2026-12-21 probes; exact
/// pong-echo lengths): reliable index {2,3,4,7}; sequenced index {1,4};
/// ordering index {1,3,4}; channel {1,3,4,7}. Header lengths: 0->0,
/// 1->7, 2->3, 3->7, 4->10, 5->0, 6->0, 7->4 bytes.
#[allow(dead_code)]
pub mod reliability {
    pub const UNRELIABLE: u8 = 0;
    pub const UNRELIABLE_SEQUENCED: u8 = 1;
    pub const RELIABLE: u8 = 2;
    pub const RELIABLE_ORDERED: u8 = 3;
    pub const RELIABLE_SEQUENCED: u8 = 4;
    pub const UNRELIABLE_WITH_ACK: u8 = 5;
    pub const RELIABLE_WITH_ACK: u8 = 6;
    pub const BOTH_RELIABLE_ORDERED: u8 = 7;

    pub fn has_reliable_index(r: u8) -> bool {
        // Capture (BDS 1.21.44.01): 2,3,4 and 7 carry a reliable index;
        // 6 carries none (it behaves like 5 on the wire).
        matches!(
            r,
            RELIABLE | RELIABLE_ORDERED | RELIABLE_SEQUENCED | BOTH_RELIABLE_ORDERED
        )
    }
    pub fn has_sequenced_index(r: u8) -> bool {
        // Capture: class 1 also carries a sequenced index.
        matches!(r, UNRELIABLE_SEQUENCED | RELIABLE_SEQUENCED)
    }
    pub fn has_ordering_index(r: u8) -> bool {
        // Capture: class 1 carries ordering+channel too (7-byte header).
        matches!(
            r,
            UNRELIABLE_SEQUENCED | RELIABLE_ORDERED | RELIABLE_SEQUENCED
        )
    }
    pub fn has_channel(r: u8) -> bool {
        // Capture: class 7's 4th byte behaves like a 5-bit channel.
        matches!(
            r,
            UNRELIABLE_SEQUENCED | RELIABLE_ORDERED | RELIABLE_SEQUENCED | BOTH_RELIABLE_ORDERED
        )
    }
    pub fn is_reliable(r: u8) -> bool {
        has_reliable_index(r)
    }
}

fn u24le(v: u32) -> [u8; 3] {
    [
        (v & 0xff) as u8,
        ((v >> 8) & 0xff) as u8,
        ((v >> 16) & 0xff) as u8,
    ]
}

fn read_u24le(b: &[u8]) -> Option<u32> {
    if b.len() < 3 {
        return None;
    }
    Some(b[0] as u32 | (b[1] as u32) << 8 | (b[2] as u32) << 16)
}

// ---------------------------------------------------------------------------
// Offline handshake messages
// ---------------------------------------------------------------------------

/// RakNet `Address` (IPv4 form) as used by the Bedrock fork (verified
/// by packet capture against BDS 1.21.44): `[0x04][~ip bitwise-inverted]
/// [port u16 BE]`. E.g. 127.0.0.1 encodes as `80 ff ff fe`.
pub fn encode_address(addr: SocketAddr) -> Vec<u8> {
    // IPv4-mapped IPv6 socket addresses (::ffff:a.b.c.d, common on
    // dual-stack listeners) encode in the IPv4 form. Native IPv6 uses
    // the fork's 19-byte form below; the wiki's 29-byte IPv6 layout
    // (flow-info/scope fields) is unconfirmed by capture — see
    // CONTINUATION open items (2026-12-16 wiki audit, Medium).
    let addr = match addr {
        SocketAddr::V6(a) => match a.ip().to_ipv4_mapped() {
            Some(ip) => SocketAddr::from((ip, a.port())),
            None => addr,
        },
        other => other,
    };
    match addr {
        SocketAddr::V4(a) => {
            let mut v = vec![0x04];
            for o in a.ip().octets() {
                v.push(!o);
            }
            v.extend_from_slice(&a.port().to_be_bytes());
            v
        }
        SocketAddr::V6(a) => {
            // Native IPv6 form (capture-verified 2026-12-21 against BDS
            // 1.21.44.01): 29 bytes mirroring sockaddr_in6 behind a 0x06
            // marker: [06][family u16 native][port BE][flowinfo u32]
            // [16 address bytes, NOT inverted][scope_id u32].
            let mut v = vec![0x06];
            v.extend_from_slice(&(10u16).to_ne_bytes()); // AF_INET6
            v.extend_from_slice(&a.port().to_be_bytes());
            v.extend_from_slice(&a.flowinfo().to_ne_bytes());
            v.extend_from_slice(&a.ip().octets());
            v.extend_from_slice(&a.scope_id().to_ne_bytes());
            v
        }
    }
}

pub fn decode_address(b: &[u8]) -> Option<(SocketAddr, usize)> {
    if b.len() < 7 {
        return None;
    }
    match b[0] {
        0x04 => {
            let ip = std::net::Ipv4Addr::new(!b[1], !b[2], !b[3], !b[4]);
            let port = u16::from_be_bytes([b[5], b[6]]);
            Some((SocketAddr::from((ip, port)), 7))
        }
        0x06 => {
            // 29-byte sockaddr_in6-style form (capture-verified
            // 2026-12-21): [06][family u16 native][port BE][flowinfo u32]
            // [16 address bytes][scope_id u32].
            if b.len() < 29 {
                return None;
            }
            let port = u16::from_be_bytes([b[3], b[4]]);
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&b[9..25]);
            let flowinfo = u32::from_ne_bytes([b[5], b[6], b[7], b[8]]);
            let scope_id = u32::from_ne_bytes([b[25], b[26], b[27], b[28]]);
            Some((
                SocketAddr::V6(std::net::SocketAddrV6::new(
                    std::net::Ipv6Addr::from(octets),
                    port,
                    flowinfo,
                    scope_id,
                )),
                29,
            ))
        }
        _ => None,
    }
}

/// OCR1 (0x05), STOCK SLNet layout:
/// `[id][magic][protocol u8][address][mtu u16 BE][guid i64 BE]`.
/// NOT used for the BDS fork: fork OCR1 carries no address/MTU/GUID
/// fields (zero-padded instead — see D-026 and the demux handler in
/// bedrock.rs). Kept as the documented stock reference.
#[allow(dead_code)]
pub fn parse_open_connection_request_1(b: &[u8]) -> Option<(SocketAddr, u16, i64)> {
    if b.len() < 1 + 16 + 1 || b[0] != crate::bedrock::ID_OPEN_CONNECTION_REQUEST_1 {
        return None;
    }
    if b[1..17] != RAKNET_MAGIC {
        return None;
    }
    let (addr, used) = decode_address(&b[18..])?;
    let rest = &b[18 + used..];
    if rest.len() < 10 {
        return None;
    }
    let mtu = u16::from_be_bytes([rest[0], rest[1]]);
    let guid = i64::from_be_bytes(rest[2..10].try_into().ok()?);
    Some((addr, mtu, guid))
}

pub fn build_open_connection_reply_1(server_guid: i64, mtu: u16) -> Vec<u8> {
    let mut v = vec![ID_OPEN_CONNECTION_REPLY_1];
    v.extend_from_slice(&RAKNET_MAGIC);
    v.extend_from_slice(&server_guid.to_be_bytes());
    v.push(0); // server has no security password
    v.extend_from_slice(&mtu.to_be_bytes());
    v
}

/// OCR2 (0x07) in the Bedrock fork format (capture-verified):
/// `[id][magic][address][mtu u16 BE][guid i64 BE]`. The address is the
/// *server* address as the connecting side knows it. Stock SL3 OCR2
/// has no magic — tolerated on parse for robustness.
pub fn parse_open_connection_request_2(b: &[u8]) -> Option<(SocketAddr, u16, i64)> {
    if b.is_empty() || b[0] != ID_OPEN_CONNECTION_REQUEST_2 {
        return None;
    }
    let mut off = 1;
    if b.len() >= 17 && b[1..17] == RAKNET_MAGIC {
        off = 17;
    }
    let (addr, used) = decode_address(&b[off..])?;
    let rest = &b[off + used..];
    if rest.len() < 10 {
        return None;
    }
    let mtu = u16::from_be_bytes([rest[0], rest[1]]);
    let guid = i64::from_be_bytes(rest[2..10].try_into().ok()?);
    Some((addr, mtu, guid))
}

/// Reply2 (0x08) fork format (capture-verified from BDS):
/// `[id][magic][serverGuid][clientAddress as observed][mtu][security]`.
pub fn build_open_connection_reply_2(
    server_guid: i64,
    client_addr: SocketAddr,
    mtu: u16,
) -> Vec<u8> {
    let mut v = vec![ID_OPEN_CONNECTION_REPLY_2];
    v.extend_from_slice(&RAKNET_MAGIC);
    v.extend_from_slice(&server_guid.to_be_bytes());
    v.extend_from_slice(&encode_address(client_addr));
    v.extend_from_slice(&mtu.to_be_bytes());
    v.push(0);
    v
}

/// OCR1 (0x05) fork format (capture-verified): `[id][magic][protocol]
/// [zero padding to MTU]`. No address/MTU/guid fields — BDS derives
/// the negotiated MTU from the packet size (Reply1 mtu =
/// min(packet_len + 28, 1400)).
pub fn build_open_connection_request_1(mtu: usize) -> Vec<u8> {
    let mut v = Vec::with_capacity(mtu);
    v.push(crate::bedrock::ID_OPEN_CONNECTION_REQUEST_1);
    v.extend_from_slice(&RAKNET_MAGIC);
    v.push(RAKNET_PROTOCOL_VERSION);
    v.resize(mtu, 0);
    v
}

/// OCR2 (0x07) fork format: `[id][magic][serverAddress][mtu][guid]`.
pub fn build_open_connection_request_2(
    server_addr: SocketAddr,
    mtu: u16,
    client_guid: i64,
) -> Vec<u8> {
    let mut v = vec![ID_OPEN_CONNECTION_REQUEST_2];
    v.extend_from_slice(&RAKNET_MAGIC);
    v.extend_from_slice(&encode_address(server_addr));
    v.extend_from_slice(&mtu.to_be_bytes());
    v.extend_from_slice(&client_guid.to_be_bytes());
    v
}

const NIC_INTERNAL_SLOTS: usize = 20;

/// Milliseconds since this process started (BDS's 0x10 second tail is its
/// RakNet uptime in ms; we send our own process uptime).
pub fn uptime_ms() -> i64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as i64
}

/// NewIncomingConnection (0x13) fork format:
/// `[id][external][internal x20][ping time i64][pong time i64]` = 164 bytes.
/// Slot 0 is `internal0`, slot 1 is `internal1` (or empty), the rest
/// are 0.0.0.0:0. Tails per the wiki (ping time echoed, pong time); BDS
/// itself never sends a NIC, so this is UNVERIFIED against BDS (2026-12-21
/// capture) — sizes are capture-confirmed for the header part.
pub fn build_new_incoming_connection(
    external: SocketAddr,
    internal0: SocketAddr,
    internal1: Option<SocketAddr>,
    ping_time: i64,
    pong_time: i64,
) -> Vec<u8> {
    let zero = SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, 0));
    let mut v = vec![ID_NEW_INCOMING_CONNECTION];
    v.extend_from_slice(&encode_address(external));
    v.extend_from_slice(&encode_address(internal0));
    v.extend_from_slice(&encode_address(internal1.unwrap_or(zero)));
    for _ in 0..(NIC_INTERNAL_SLOTS - 2) {
        v.extend_from_slice(&encode_address(zero));
    }
    v.extend_from_slice(&ping_time.to_be_bytes());
    v.extend_from_slice(&pong_time.to_be_bytes());
    v
}

/// ConnectionRequest (0x09): `[id][guid i64 BE][time i64 BE][00]` (18 B).
pub fn build_connection_request(guid: i64, time: i64) -> Vec<u8> {
    let mut v = vec![ID_CONNECTION_REQUEST];
    v.extend_from_slice(&guid.to_be_bytes());
    v.extend_from_slice(&time.to_be_bytes());
    v.push(0);
    v
}

/// ConnectionRequestAccepted (0x10) fork format (capture-verified
/// 2026-12-21 against BDS 1.21.44.01): `[id][external][00 00][internal
/// x20][request time i64][uptime ms i64]` = 166 bytes. The first tail
/// echoes the CR timestamp; the second is RakNet uptime (NOT a GUID).
pub fn build_connection_request_accepted(
    external: SocketAddr,
    internal0: SocketAddr,
    request_time: i64,
    uptime_ms: i64,
) -> Vec<u8> {
    let zero = SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, 0));
    let mut v = vec![ID_CONNECTION_REQUEST_ACCEPTED];
    v.extend_from_slice(&encode_address(external));
    v.extend_from_slice(&[0u8, 0u8]);
    v.extend_from_slice(&encode_address(internal0));
    for _ in 0..(NIC_INTERNAL_SLOTS - 1) {
        v.extend_from_slice(&encode_address(zero));
    }
    v.extend_from_slice(&request_time.to_be_bytes());
    v.extend_from_slice(&uptime_ms.to_be_bytes());
    v
}

pub fn parse_open_connection_reply_1(b: &[u8]) -> Option<u16> {
    if b.len() < 1 + 16 + 8 + 1 + 2 || b[0] != ID_OPEN_CONNECTION_REPLY_1 {
        return None;
    }
    if b[1..17] != RAKNET_MAGIC {
        return None;
    }
    let off = 1 + 16 + 8 + 1;
    Some(u16::from_be_bytes([b[off], b[off + 1]]))
}

pub fn parse_open_connection_reply_2(b: &[u8]) -> Option<u16> {
    if b.len() < 1 + 8 || b[0] != ID_OPEN_CONNECTION_REPLY_2 {
        return None;
    }
    // Fork Reply2 carries the magic after the id (capture-verified);
    // stock SL3 Reply2 does not. Tolerate both.
    let mut off = 9;
    if b.len() >= 17 && b[1..17] == RAKNET_MAGIC {
        off = 25;
    }
    let rest = b.get(off..)?;
    let (_addr, used) = decode_address(rest)?;
    let rest = &rest[used..];
    if rest.len() < 2 {
        return None;
    }
    Some(u16::from_be_bytes([rest[0], rest[1]]))
}

// ---------------------------------------------------------------------------
// Datagrams: ACK / NACK / data
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Datagram {
    Ack(Vec<u32>),
    Nack(Vec<u32>),
    Data {
        seq: u32,
        packets: Vec<(Encapsulated, Option<SplitHeader>)>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Encapsulated {
    pub reliability: u8,
    pub reliable_index: u32,
    pub sequenced_index: u32,
    pub ordering_index: u32,
    pub ordering_channel: u8,
    pub payload: Vec<u8>,
}

/// Split-packet header parsed from an encapsulated packet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitHeader {
    pub count: u32,
    pub index: u32,
    pub id: u16,
}

fn build_ack_nack(id: u8, seqs: &[u32]) -> Vec<u8> {
    // Coalesce consecutive sequences into ranges.
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    let mut sorted: Vec<u32> = seqs.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    for s in sorted {
        if let Some(last) = ranges.last_mut() {
            if last.1 + 1 == s {
                last.1 = s;
                continue;
            }
        }
        ranges.push((s, s));
    }
    let mut v = vec![id];
    v.extend_from_slice(&(ranges.len() as u16).to_be_bytes());
    for (start, end) in ranges {
        // Record kinds per the wiki RakNet ACK/NACK tables (verified
        // against the local wiki ZIM 2026-12-16; also capture-verified
        // vs BDS + reference client): 0x01 = single, 0x00 = range.
        if start == end {
            v.push(0x01);
            v.extend_from_slice(&u24le(start));
        } else {
            v.push(0x00);
            v.extend_from_slice(&u24le(start));
            v.extend_from_slice(&u24le(end));
        }
    }
    v
}

fn parse_ack_nack(b: &[u8]) -> Option<Vec<u32>> {
    if b.len() < 3 {
        return None;
    }
    let count = u16::from_be_bytes([b[1], b[2]]) as usize;
    let mut pos = 3;
    let mut out = Vec::new();
    for _ in 0..count {
        let kind = *b.get(pos)?;
        pos += 1;
        if kind == 0x01 {
            // Single sequence (fork convention; see build_ack_nack).
            let s = read_u24le(b.get(pos..pos + 3)?)?;
            pos += 3;
            out.push(s);
            if out.len() > 65536 {
                return None;
            }
        } else if kind == 0x00 {
            let start = read_u24le(b.get(pos..pos + 3)?)?;
            let end = read_u24le(b.get(pos + 3..pos + 6)?)?;
            pos += 6;
            // Cap TOTAL expanded sequences across all records (a single
            // range can claim 65536; count records can claim far more).
            if end < start || out.len() + (end - start + 1) as usize > 65_536 {
                return None;
            }
            out.extend(start..=end);
        } else {
            return None;
        }
    }
    Some(out)
}

fn parse_encapsulated(b: &[u8]) -> Option<(Encapsulated, Option<SplitHeader>, usize)> {
    if b.len() < 3 {
        return None;
    }
    let flags = b[0];
    let reliability = (flags >> 5) & 0x07;
    let has_split = flags & 0x10 != 0;
    let bit_len = u16::from_be_bytes([b[1], b[2]]) as usize;
    let byte_len = bit_len.div_ceil(8);
    let mut pos = 3;
    let mut reliable_index = 0u32;
    let mut sequenced_index = 0u32;
    let mut ordering_index = 0u32;
    let mut ordering_channel = 0u8;
    if reliability::has_reliable_index(reliability) {
        reliable_index = read_u24le(b.get(pos..pos + 3)?)?;
        pos += 3;
    }
    if reliability::has_sequenced_index(reliability) {
        sequenced_index = read_u24le(b.get(pos..pos + 3)?)?;
        pos += 3;
    }
    if reliability::has_ordering_index(reliability) {
        ordering_index = read_u24le(b.get(pos..pos + 3)?)?;
        pos += 3;
    }
    if reliability::has_channel(reliability) {
        ordering_channel = *b.get(pos)?;
        pos += 1;
    }
    let split = if has_split {
        // ZIM/SLNet order: compound size u32 BE, compound id u16 BE,
        // index u32 BE (10 bytes total). The previous u24-index-first
        // order was silently dropped by BDS on >MTU payloads.
        let count = u32::from_be_bytes(b.get(pos..pos + 4)?.try_into().ok()?);
        pos += 4;
        let id = u16::from_be_bytes(b.get(pos..pos + 2)?.try_into().ok()?);
        pos += 2;
        let index = u32::from_be_bytes(b.get(pos..pos + 4)?.try_into().ok()?);
        pos += 4;
        if count == 0 || count > 4096 {
            return None;
        }
        Some(SplitHeader { count, index, id })
    } else {
        None
    };
    if pos + byte_len > b.len() {
        return None;
    }
    let payload = b[pos..pos + byte_len].to_vec();
    Some((
        Encapsulated {
            reliability,
            reliable_index,
            sequenced_index,
            ordering_index,
            ordering_channel,
            payload,
        },
        split,
        pos + byte_len,
    ))
}

fn encode_indices(
    out: &mut Vec<u8>,
    reliability: u8,
    reliable_index: u32,
    sequenced_index: u32,
    ordering_index: u32,
    ordering_channel: u8,
) {
    if reliability::has_reliable_index(reliability) {
        out.extend_from_slice(&u24le(reliable_index));
    }
    if reliability::has_sequenced_index(reliability) {
        out.extend_from_slice(&u24le(sequenced_index));
    }
    if reliability::has_ordering_index(reliability) {
        out.extend_from_slice(&u24le(ordering_index));
    }
    if reliability::has_channel(reliability) {
        out.push(ordering_channel);
    }
}

fn encode_encapsulated(out: &mut Vec<u8>, pkt: &Encapsulated) -> Result<(), String> {
    if pkt.payload.len() > 0x1fff {
        return Err("encapsulated payload too large for one packet".into());
    }
    // Note: bit-length is a u16, so payloads up to 8191 bytes encode fine;
    // the MTU splitter keeps datagrams small regardless.
    out.push((pkt.reliability << 5) & 0xe0);
    out.extend_from_slice(&((pkt.payload.len() * 8) as u16).to_be_bytes());
    encode_indices(
        out,
        pkt.reliability,
        pkt.reliable_index,
        pkt.sequenced_index,
        pkt.ordering_index,
        pkt.ordering_channel,
    );
    out.extend_from_slice(&pkt.payload);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn encode_split_chunk(
    out: &mut Vec<u8>,
    reliability: u8,
    reliable_index: u32,
    sequenced_index: u32,
    ordering_index: u32,
    ordering_channel: u8,
    slice: &[u8],
    split_count: u32,
    split_index: u32,
    split_id: u16,
) {
    out.push(((reliability << 5) & 0xe0) | 0x10);
    out.extend_from_slice(&((slice.len() * 8) as u16).to_be_bytes());
    encode_indices(
        out,
        reliability,
        reliable_index,
        sequenced_index,
        ordering_index,
        ordering_channel,
    );
    out.extend_from_slice(&split_count.to_be_bytes());
    out.extend_from_slice(&split_id.to_be_bytes());
    out.extend_from_slice(&split_index.to_be_bytes());
    out.extend_from_slice(slice);
}

/// Header size of an encapsulated packet (excl. split header, excl. payload).
fn encapsulated_header_len(reliability: u8) -> usize {
    let mut n = 3;
    if reliability::has_reliable_index(reliability) {
        n += 3;
    }
    if reliability::has_sequenced_index(reliability) {
        n += 3;
    }
    if reliability::has_ordering_index(reliability) {
        n += 3;
    }
    if reliability::has_channel(reliability) {
        n += 1;
    }
    n
}

pub fn parse_datagram(b: &[u8]) -> Option<Datagram> {
    let first = *b.first()?;
    if first == 0xc0 {
        return Some(Datagram::Ack(parse_ack_nack(b)?));
    }
    if first == 0xa0 {
        return Some(Datagram::Nack(parse_ack_nack(b)?));
    }
    if first & 0x80 == 0 {
        return None;
    }
    let seq = read_u24le(b.get(1..4)?)?;
    let mut pos = 4;
    let mut packets = Vec::new();
    while pos < b.len() {
        let (pkt, split, used) = parse_encapsulated(&b[pos..])?;
        pos += used;
        packets.push((pkt, split));
    }
    Some(Datagram::Data { seq, packets })
}

// ---------------------------------------------------------------------------
// One-sided reliability state (sender counters + receiver ordering)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct SenderState {
    next_seq: u32,
    next_reliable: u32,
    next_sequenced: HashMap<u8, u32>,
    next_ordering: HashMap<u8, u32>,
    next_split_id: u16,
    /// Unacked reliable datagrams: seq -> (bytes, last-sent instant).
    unacked: HashMap<u32, (Vec<u8>, Instant)>,
}

impl SenderState {
    fn take_seq(&mut self) -> u32 {
        let s = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1) & 0xff_ffff;
        s
    }
    fn take_reliable(&mut self) -> u32 {
        let s = self.next_reliable;
        self.next_reliable = self.next_reliable.wrapping_add(1) & 0xff_ffff;
        s
    }
    fn take_sequenced(&mut self, channel: u8) -> u32 {
        let e = self.next_sequenced.entry(channel).or_insert(0);
        let v = *e;
        *e = e.wrapping_add(1) & 0xff_ffff;
        v
    }
    fn take_ordering(&mut self, channel: u8) -> u32 {
        let e = self.next_ordering.entry(channel).or_insert(0);
        let v = *e;
        *e = e.wrapping_add(1) & 0xff_ffff;
        v
    }
    fn take_split_id(&mut self) -> u16 {
        let v = self.next_split_id;
        self.next_split_id = self.next_split_id.wrapping_add(1);
        v
    }
}

type SplitReassembly = HashMap<(u16, u8), (u32, BTreeMap<u32, Vec<u8>>, Encapsulated)>;

/// Caps bounding per-session receiver memory against hostile peers.
const MAX_SPLITS: usize = 64;
const MAX_SPLIT_BYTES: usize = 4 * 1024 * 1024;
const MAX_ORDERING_BUFFERED: usize = 1024;
/// Global ordering-buffer byte budget across all channels (the
/// per-channel count cap alone allowed 256 channels x 1024 packets).
const MAX_ORDERING_BYTES: usize = 4 * 1024 * 1024;
const MAX_SEEN_RELIABLE: usize = 200_000;

#[derive(Default)]
struct ReceiverState {
    /// Ordered delivery buffers per channel: next expected + buffered.
    ordering_next: HashMap<u8, Option<u32>>,
    ordering_buffer: HashMap<u8, BTreeMap<u32, Encapsulated>>,
    /// Total payload bytes currently held in ordering_buffer (all channels).
    ordering_bytes: usize,
    /// Last delivered sequenced index per channel.
    sequenced_last: HashMap<u8, u32>,
    seen_reliable: HashSet<u32>,
    /// Insertion order of seen_reliable for FIFO pruning (a plain
    /// high-water mark is poisonable by one crafted max index).
    seen_order: std::collections::VecDeque<u32>,
    /// Split reassembly across datagrams: (split_id, channel) ->
    /// (count, chunks by index, template packet from chunk 0 arrival).
    splits: SplitReassembly,
    split_bytes: usize,
}

impl ReceiverState {
    /// Feed one encapsulated packet (possibly a split chunk); returns
    /// payloads that are now deliverable.
    fn feed(&mut self, pkt: Encapsulated, split: Option<SplitHeader>) -> Vec<Encapsulated> {
        let r = pkt.reliability;
        // Reliable dedup is per encapsulated packet (per split chunk too).
        if reliability::is_reliable(r) {
            if !self.seen_reliable.insert(pkt.reliable_index) {
                return Vec::new();
            }
            self.seen_order.push_back(pkt.reliable_index);
            while self.seen_reliable.len() > MAX_SEEN_RELIABLE {
                match self.seen_order.pop_front() {
                    Some(old) => {
                        self.seen_reliable.remove(&old);
                    }
                    None => break,
                }
            }
        }
        let pkt = match split {
            None => pkt,
            Some(sh) => {
                if sh.index >= sh.count {
                    return Vec::new(); // bogus chunk index
                }
                let key = (sh.id, pkt.ordering_channel);
                let is_new = !self.splits.contains_key(&key);
                // Byte budget applies to EVERY chunk, not just new
                // splits (audit H3: existing splits grew unbounded).
                if self.split_bytes + pkt.payload.len() > MAX_SPLIT_BYTES
                    || (is_new && self.splits.len() >= MAX_SPLITS)
                {
                    return Vec::new(); // split budget exhausted
                }
                let entry = self
                    .splits
                    .entry(key)
                    .or_insert_with(|| (sh.count, BTreeMap::new(), pkt.clone()));
                if entry.0 != sh.count {
                    return Vec::new(); // inconsistent chunk metadata
                }
                if entry.1.contains_key(&sh.index) {
                    return Vec::new(); // duplicate chunk
                }
                self.split_bytes += pkt.payload.len();
                entry.1.insert(sh.index, pkt.payload.clone());
                if (entry.1.len() as u32) < entry.0 {
                    return Vec::new();
                }
                let (count, chunks, mut template) = self.splits.remove(&key).unwrap();
                let held: usize = chunks.values().map(|c| c.len()).sum();
                self.split_bytes = self.split_bytes.saturating_sub(held);
                let mut full: Vec<u8> = Vec::new();
                for i in 0..count {
                    match chunks.get(&i) {
                        Some(c) => full.extend_from_slice(c),
                        None => return Vec::new(), // incomplete (shouldn't happen)
                    }
                }
                template.payload = full;
                template
            }
        };
        self.deliver(pkt)
    }

    fn deliver(&mut self, pkt: Encapsulated) -> Vec<Encapsulated> {
        let r = pkt.reliability;
        if reliability::has_sequenced_index(r) {
            let last = self.sequenced_last.get(&pkt.ordering_channel).copied();
            if let Some(last) = last {
                // u24 serial comparison (wrap-safe).
                let delta = pkt.sequenced_index.wrapping_sub(last) & 0xff_ffff;
                if delta == 0 || delta > 0x80_0000 {
                    return Vec::new();
                }
            }
            self.sequenced_last
                .insert(pkt.ordering_channel, pkt.sequenced_index);
        }
        if reliability::has_ordering_index(r) {
            let ch = pkt.ordering_channel;
            // Ordering counters start at 0 on a fresh session; expecting
            // the first-seen index instead would deliver reordered early
            // packets immediately and strand the missing prefix forever.
            if self.ordering_next.get(&ch).copied().flatten().is_none() {
                self.ordering_next.insert(ch, Some(0));
            }
            let next = self.ordering_next.get(&ch).copied().flatten().unwrap_or(0);
            // Behind the delivery point (duplicate/stale): drop instead
            // of buffering forever (drain loop only removes `next`).
            let ahead = pkt.ordering_index.wrapping_sub(next) & 0xff_ffff;
            if ahead > 0x80_0000 {
                return Vec::new();
            }
            let buf_len = self.ordering_buffer.get(&ch).map(|b| b.len()).unwrap_or(0);
            if buf_len >= MAX_ORDERING_BUFFERED && ahead != 0 {
                return Vec::new(); // buffer full; drop newest (sender retransmits)
            }
            match self
                .ordering_buffer
                .entry(ch)
                .or_default()
                .entry(pkt.ordering_index)
            {
                std::collections::btree_map::Entry::Vacant(e) => {
                    if self.ordering_bytes + pkt.payload.len() > MAX_ORDERING_BYTES {
                        return Vec::new(); // global ordering budget exhausted
                    }
                    self.ordering_bytes += pkt.payload.len();
                    e.insert(pkt);
                }
                std::collections::btree_map::Entry::Occupied(_) => {}
            }
            let mut out = Vec::new();
            while let Some(expected) = self.ordering_next.get(&ch).copied().flatten() {
                let buf = self.ordering_buffer.entry(ch).or_default();
                match buf.remove(&expected) {
                    Some(p) => {
                        self.ordering_bytes = self.ordering_bytes.saturating_sub(p.payload.len());
                        out.push(p);
                        let nxt = expected.wrapping_add(1) & 0xff_ffff;
                        self.ordering_next.insert(ch, Some(nxt));
                    }
                    None => break,
                }
            }
            return out;
        }
        vec![pkt]
    }
}

// ---------------------------------------------------------------------------
// Session task
// ---------------------------------------------------------------------------

struct OutgoingPayload {
    reliability: u8,
    ordering_channel: u8,
    payload: Vec<u8>,
}

pub struct RakNetSessionConfig {
    pub backend: Arc<BackendHandle>,
    pub client_addr: SocketAddr,
    /// Session identity (kept for diagnostics; the 0x10 tail is no longer
    /// derived from it after the 2026-12-21 capture fix).
    #[allow(dead_code)]
    pub client_guid: i64,
    pub client_mtu: usize,
    pub server_guid: i64,
    /// Backend UDP target (127.0.0.1:effective local UDP port).
    pub backend_addr: SocketAddr,
    /// Datagrams arriving from the client on the shared public socket.
    pub client_inbox: mpsc::Receiver<Vec<u8>>,
    /// Shared public socket (for replies to the client).
    pub public_socket: Arc<UdpSocket>,
}

/// Terminate+originate proxy loop for one Bedrock client. Runs until the
/// client disconnects, the backend session ends, or idle timeout.
pub async fn run_raknet_session(
    cfg: RakNetSessionConfig,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let backend = cfg.backend.clone();
    let client_addr = cfg.client_addr;
    let backend_addr = cfg.backend_addr;
    let session_start = Instant::now();

    // Idle-stop guard: a live player session counts as activity.
    let _guard = backend.connection_started();

    let mut client_tx = SenderState::default();
    let mut client_rx = ReceiverState::default();
    let mut back_tx = SenderState::default();
    let mut back_rx = ReceiverState::default();

    let client_mtu = cfg.client_mtu.clamp(MIN_MTU, MAX_MTU);
    let mut backend_mtu = MAX_MTU;

    let back_socket = match UdpSocket::bind("127.0.0.1:0").await {
        Ok(s) => Arc::new(s),
        Err(e) => {
            tracing::warn!(backend = %backend.cfg.id, error = %e, "raknet backend socket bind failed");
            return;
        }
    };
    let back_guid: i64 = (next_guid_salt() as i64) ^ cfg.server_guid;
    let back_local = back_socket.local_addr().unwrap_or(client_addr);

    // Backend handshake: 0=wait for probe, 1=await Reply1, 2=await Reply2, 3=ready.
    let mut back_stage = 0u8;
    let mut last_ocr_send = Instant::now() - Duration::from_secs(1);

    let mut pending: VecDeque<OutgoingPayload> = VecDeque::new();
    let mut pending_bytes: usize = 0;
    const MAX_PENDING: usize = 512;
    const MAX_PENDING_BYTES: usize = 4 * 1024 * 1024;

    // Client-side liveness only: backend traffic (incl. our own 5s
    // ConnectedPing replies) must not keep a vanished client's session
    // alive forever.
    let mut last_client_activity = Instant::now();
    let mut last_ping_sent = Instant::now();
    let mut buf = vec![0u8; 65535];

    let mut client_rx_chan = cfg.client_inbox;
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    'outer: loop {
        tokio::select! {
            _ = shutdown.changed() => break 'outer,
            _ = tick.tick() => {
                let now = Instant::now();
                if back_stage < 3 {
                    if back_stage == 0 && backend.probe_bedrock().await.is_some() {
                        tracing::debug!(backend = %backend.cfg.id, "raknet backend probe live; originating OCR1");
                        back_stage = 1;
                    }
                    if back_stage == 1 && now.duration_since(last_ocr_send) >= Duration::from_millis(400) {
                        // Fork format: OCR1 is zero-padded to the full
                        // desired MTU; BDS derives the negotiated MTU
                        // from the packet size (verified live: Reply1
                        // MTU = min(packet_len + 28, 1400)).
                        let req = build_open_connection_request_1(backend_mtu);
                        let _ = back_socket.send_to(&req, backend_addr).await;
                        last_ocr_send = now;
                    } else if back_stage == 2 && now.duration_since(last_ocr_send) >= Duration::from_millis(400) {
                        let req = build_open_connection_request_2(backend_addr, backend_mtu as u16, back_guid);
                        let _ = back_socket.send_to(&req, backend_addr).await;
                        last_ocr_send = now;
                    }
                    if now.duration_since(session_start) > Duration::from_secs(180) {
                        tracing::warn!(backend = %backend.cfg.id, "raknet backend handshake timeout");
                        break 'outer;
                    }
                }
                retransmit_tick(&back_socket, backend_addr, &mut back_tx, now).await;
                retransmit_tick(&cfg.public_socket, client_addr, &mut client_tx, now).await;
                if back_stage == 3 && now.duration_since(last_ping_sent) >= Duration::from_secs(5) {
                    last_ping_sent = now;
                    let p = OutgoingPayload {
                        reliability: reliability::RELIABLE_ORDERED,
                        ordering_channel: 0,
                        payload: connected_ping_payload(now_millis()),
                    };
                    send_payloads(&back_socket, backend_addr, &mut back_tx, backend_mtu, vec![p]).await;
                }
                if back_stage == 3 && now.duration_since(last_client_activity) > Duration::from_secs(45) {
                    tracing::info!(backend = %backend.cfg.id, client = %client_addr, "raknet session idle timeout");
                    break 'outer;
                }
            }
            maybe = client_rx_chan.recv() => {
                let Some(data) = maybe else { break 'outer };
                // Audit L-K: only successfully parsed datagrams count
                // as client activity — junk must not keep the session
                // (and its idle-stop guard) alive forever.
                let parsed = parse_datagram(&data);
                if parsed.is_some() {
                    last_client_activity = Instant::now();
                }
                match parsed {
                    Some(Datagram::Ack(seqs)) => {
                        // Client ACKs acknowledge FD->client datagrams.
                        for s in seqs { client_tx.unacked.remove(&s); }
                    }
                    Some(Datagram::Nack(seqs)) => {
                        let mut resend = Vec::new();
                        let mut seen = std::collections::HashSet::new();
                        for s in &seqs {
                            if !seen.insert(*s) {
                                continue;
                            }
                            if let Some((bytes, sent_at)) = client_tx.unacked.get_mut(s) {
                                resend.push(bytes.clone());
                                *sent_at = Instant::now();
                            }
                        }
                        for bytes in resend {
                            let _ = cfg.public_socket.send_to(&bytes, client_addr).await;
                        }
                    }
                    Some(Datagram::Data { seq, packets }) => {
                        let ack = build_ack_nack(0xc0, &[seq]);
                        let _ = cfg.public_socket.send_to(&ack, client_addr).await;
                        let mut to_backend: Vec<OutgoingPayload> = Vec::new();
                        for (pkt, split) in packets {
                            for delivered in client_rx.feed(pkt, split) {
                                match delivered.payload.first() {
                                    Some(&ID_NEW_INCOMING_CONNECTION) => {
                                        tracing::debug!(backend = %backend.cfg.id, "raknet client session established");
                                    }
                                    Some(&ID_CONNECTION_REQUEST) => {
                                        let req_time = payload_request_time(&delivered.payload)
                                            .unwrap_or_else(now_millis);
                                        let p = OutgoingPayload {
                                            reliability: reliability::RELIABLE_ORDERED,
                                            ordering_channel: 0,
                                            payload: build_connection_request_accepted(
                                                client_addr, client_addr, req_time, uptime_ms(),
                                            ),
                                        };
                                        send_payloads(&cfg.public_socket, client_addr, &mut client_tx, client_mtu, vec![p]).await;
                                    }
                                    Some(&ID_CONNECTION_REQUEST_ACCEPTED) => {
                                        tracing::debug!(backend = %backend.cfg.id, "raknet client connection-request accepted (consumed)");
                                    }
                                    Some(&ID_CONNECTED_PING) => {
                                        if delivered.payload.len() >= 9 {
                                            let mut pong = vec![ID_CONNECTED_PONG];
                                            pong.extend_from_slice(&delivered.payload[1..9]);
                                            // Pong time (ZIM: pong is 17 bytes:
                                            // [0x03][ping time][pong time]).
                                            pong.extend_from_slice(&now_millis().to_be_bytes());
                                            let p = OutgoingPayload {
                                                reliability: delivered.reliability,
                                                ordering_channel: delivered.ordering_channel,
                                                payload: pong,
                                            };
                                            send_payloads(&cfg.public_socket, client_addr, &mut client_tx, client_mtu, vec![p]).await;
                                        }
                                    }
                                    Some(&ID_CONNECTED_PONG) => {
                                        // Pong to a ping we did not send from
                                        // this session side: consume locally.
                                    }
                                    Some(&ID_DISCONNECTION_NOTIFICATION)
                                    | Some(&ID_INCOMPATIBLE_PROTOCOL) => {
                                        // Post-loop teardown sends the single
                                        // notification to the backend.
                                        break 'outer;
                                    }
                                    _ => to_backend.push(OutgoingPayload {
                                        reliability: delivered.reliability,
                                        ordering_channel: delivered.ordering_channel,
                                        payload: delivered.payload,
                                    }),
                                }
                            }
                        }
                        if back_stage == 3 {
                            send_payloads(&back_socket, backend_addr, &mut back_tx, backend_mtu, to_backend).await;
                        } else {
                            for p in to_backend {
                                if pending.len() < MAX_PENDING
                                    && pending_bytes + p.payload.len() <= MAX_PENDING_BYTES
                                {
                                    pending_bytes += p.payload.len();
                                    pending.push_back(p);
                                }
                            }
                        }
                    }
                    None => {
                        tracing::debug!(backend = %backend.cfg.id, "raknet: unparsable datagram from client ignored");
                    }
                }
            }
            recv = back_socket.recv_from(&mut buf) => {
                let (n, src) = match recv {
                    Ok(v) => v,
                    Err(e) => {
                        tracing::debug!(backend = %backend.cfg.id, error = %e, "raknet backend recv error");
                        continue 'outer;
                    }
                };
                if src != backend_addr {
                    tracing::debug!(backend = %backend.cfg.id, %src, expected = %backend_addr, "raknet backend socket: ignoring datagram from unexpected source");
                    continue 'outer;
                }
                let data = &buf[..n];
                if back_stage < 3 {
                    match data.first().copied() {
                        Some(ID_OPEN_CONNECTION_REPLY_1) => {
                            tracing::debug!(backend = %backend.cfg.id, len = n, "raknet backend Reply1 received");
                            if let Some(mtu) = parse_open_connection_reply_1(data) {
                                backend_mtu = (mtu as usize).clamp(MIN_MTU, MAX_MTU);
                                let req = build_open_connection_request_2(backend_addr, backend_mtu as u16, back_guid);
                                let _ = back_socket.send_to(&req, backend_addr).await;
                                last_ocr_send = Instant::now();
                                back_stage = 2;
                            } else {
                                // Stay in stage 1; tick resends OCR1.
                                tracing::warn!(backend = %backend.cfg.id, "raknet backend Reply1 parse failed; ignoring");
                            }
                        }
                        Some(ID_OPEN_CONNECTION_REPLY_2) => {
                            let Some(mtu) = parse_open_connection_reply_2(data) else {
                                // Stay in stage 2; tick resends OCR2.
                                tracing::warn!(backend = %backend.cfg.id, "raknet backend Reply2 parse failed; ignoring");
                                continue 'outer;
                            };
                            backend_mtu = (mtu as usize).clamp(MIN_MTU, MAX_MTU);
                            // Fork handshake order (capture-verified):
                            // ConnectionRequest (reliable) then NIC
                            // (reliable-ordered).
                            let cr_time = now_millis();
                            let cr = OutgoingPayload {
                                reliability: reliability::RELIABLE,
                                ordering_channel: 0,
                                payload: build_connection_request(back_guid, cr_time),
                            };
                            send_payloads(&back_socket, backend_addr, &mut back_tx, backend_mtu, vec![cr]).await;
                            let nic = build_new_incoming_connection(
                                backend_addr,
                                backend_addr,
                                Some(back_local),
                                cr_time,
                                now_millis(),
                            );
                            let p = OutgoingPayload {
                                reliability: reliability::RELIABLE_ORDERED,
                                ordering_channel: 0,
                                payload: nic,
                            };
                            send_payloads(&back_socket, backend_addr, &mut back_tx, backend_mtu, vec![p]).await;
                            back_stage = 3;
                            tracing::info!(backend = %backend.cfg.id, client = %client_addr, "raknet backend session established");
                            let queued: Vec<OutgoingPayload> = pending.drain(..).collect();
                            pending_bytes = 0;
                            send_payloads(&back_socket, backend_addr, &mut back_tx, backend_mtu, queued).await;
                        }
                        _ => {}
                    }
                    continue 'outer;
                }
                match parse_datagram(data) {
                    Some(Datagram::Ack(seqs)) => {
                        for s in seqs { back_tx.unacked.remove(&s); }
                    }
                    Some(Datagram::Nack(seqs)) => {
                        let mut resend = Vec::new();
                        let mut seen = std::collections::HashSet::new();
                        for s in &seqs {
                            if !seen.insert(*s) {
                                continue;
                            }
                            if let Some((bytes, sent_at)) = back_tx.unacked.get_mut(s) {
                                resend.push(bytes.clone());
                                *sent_at = Instant::now();
                            }
                        }
                        for bytes in resend {
                            let _ = back_socket.send_to(&bytes, backend_addr).await;
                        }
                    }
                    Some(Datagram::Data { seq, packets }) => {
                        let ack = build_ack_nack(0xc0, &[seq]);
                        let _ = back_socket.send_to(&ack, backend_addr).await;
                        let mut to_client: Vec<OutgoingPayload> = Vec::new();
                        for (pkt, split) in packets {
                            for delivered in back_rx.feed(pkt, split) {
                                match delivered.payload.first() {
                                    Some(&ID_NEW_INCOMING_CONNECTION) => {
                                        // BDS's NIC to us: confirmed; not forwarded.
                                    }
                                    Some(&ID_CONNECTION_REQUEST) => {
                                        let req_time = payload_request_time(&delivered.payload)
                                            .unwrap_or_else(now_millis);
                                        let p = OutgoingPayload {
                                            reliability: reliability::RELIABLE_ORDERED,
                                            ordering_channel: 0,
                                            payload: build_connection_request_accepted(
                                                backend_addr, backend_addr, req_time, uptime_ms(),
                                            ),
                                        };
                                        send_payloads(&back_socket, backend_addr, &mut back_tx, backend_mtu, vec![p]).await;
                                    }
                                    Some(&ID_CONNECTION_REQUEST_ACCEPTED) => {
                                        tracing::debug!(backend = %backend.cfg.id, "raknet backend connection-request accepted");
                                    }
                                    Some(&ID_CONNECTED_PING) => {
                                        if delivered.payload.len() >= 9 {
                                            let mut pong = vec![ID_CONNECTED_PONG];
                                            pong.extend_from_slice(&delivered.payload[1..9]);
                                            // Pong time (ZIM: pong is 17 bytes:
                                            // [0x03][ping time][pong time]).
                                            pong.extend_from_slice(&now_millis().to_be_bytes());
                                            let p = OutgoingPayload {
                                                reliability: delivered.reliability,
                                                ordering_channel: delivered.ordering_channel,
                                                payload: pong,
                                            };
                                            send_payloads(&back_socket, backend_addr, &mut back_tx, backend_mtu, vec![p]).await;
                                        }
                                    }
                                    Some(&ID_CONNECTED_PONG) => {
                                        // Consume locally (see client loop).
                                    }
                                    Some(&ID_DISCONNECTION_NOTIFICATION)
                                    | Some(&ID_INCOMPATIBLE_PROTOCOL) => {
                                        break 'outer;
                                    }
                                    _ => to_client.push(OutgoingPayload {
                                        reliability: delivered.reliability,
                                        ordering_channel: delivered.ordering_channel,
                                        payload: delivered.payload,
                                    }),
                                }
                            }
                        }
                        send_payloads(&cfg.public_socket, client_addr, &mut client_tx, client_mtu, to_client).await;
                    }
                    None => {}
                }
            }
        }
    }

    if back_stage == 3 {
        let p = OutgoingPayload {
            reliability: reliability::RELIABLE_ORDERED,
            ordering_channel: 0,
            payload: vec![ID_DISCONNECTION_NOTIFICATION],
        };
        send_payloads(
            &back_socket,
            backend_addr,
            &mut back_tx,
            backend_mtu,
            vec![p],
        )
        .await;
    }
    // Audit L-A (wiki RakNet Disconnection Notification): mirror the
    // notification to the client too — whichever side ended the
    // session, the peer should not have to wait out its own timeout.
    // Best-effort: harmless if the client never completed handshake.
    {
        let p = OutgoingPayload {
            reliability: reliability::RELIABLE_ORDERED,
            ordering_channel: 0,
            payload: vec![ID_DISCONNECTION_NOTIFICATION],
        };
        send_payloads(
            &cfg.public_socket,
            client_addr,
            &mut client_tx,
            client_mtu,
            vec![p],
        )
        .await;
    }
}

/// ConnectionRequest timestamp (bytes 9..17) for the 0x10 request-time echo.
fn payload_request_time(payload: &[u8]) -> Option<i64> {
    if payload.len() >= 17 {
        Some(i64::from_be_bytes(payload[9..17].try_into().ok()?))
    } else {
        None
    }
}

fn connected_ping_payload(ts: i64) -> Vec<u8> {
    let mut v = vec![ID_CONNECTED_PING];
    v.extend_from_slice(&ts.to_be_bytes());
    v
}

fn next_guid_salt() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static C: AtomicU64 = AtomicU64::new(0x9e37_79b9_7f4a_7c15);
    let n = C.fetch_add(0x2545_f491_4f6c_dd1d, Ordering::Relaxed);
    // Mix in time + pid so salts are not a plain predictable sequence
    // across restarts (backend socket is loopback-ephemeral; hardening).
    n ^ (crate::bedrock::now_millis() as u64).rotate_left(23) ^ ((std::process::id() as u64) << 32)
}

async fn retransmit_tick(sock: &UdpSocket, dest: SocketAddr, tx: &mut SenderState, now: Instant) {
    let mut resend: Vec<Vec<u8>> = Vec::new();
    for (bytes, sent_at) in tx.unacked.values_mut() {
        if now.duration_since(*sent_at) >= Duration::from_millis(400) {
            resend.push(bytes.clone());
            *sent_at = now;
        }
    }
    for bytes in resend {
        let _ = sock.send_to(&bytes, dest).await;
    }
}

/// Datagram assembly: packs encapsulated packets up to MTU, assigning the
/// datagram sequence and registering reliable datagrams for retransmit.
/// Cap on retained unacked reliable datagrams per sender (~4096 × MTU
/// bounds retransmit memory; beyond this, datagrams are still sent but
/// not retained for retransmission).
const MAX_UNACKED: usize = 4096;

struct DatagramBuilder {
    mtu: usize,
    cur: Vec<u8>,
    /// Reliability category of the current datagram's contents
    /// (None = empty). Mixed-category datagrams are never built, so a
    /// retransmitted datagram never duplicates unreliable payloads.
    reliable: Option<bool>,
}

impl DatagramBuilder {
    fn new(mtu: usize) -> Self {
        // 0x84: valid bit + fork bit both observed implementations
        // (BDS and the reference client) set on data datagrams.
        Self {
            mtu,
            cur: vec![0x84, 0, 0, 0],
            reliable: None,
        }
    }
    fn has_data(&self) -> bool {
        self.cur.len() > 4
    }
    fn flush(&mut self, tx: &mut SenderState, out: &mut Vec<Vec<u8>>) {
        if !self.has_data() {
            return;
        }
        let seq = tx.take_seq();
        let s = u24le(seq);
        self.cur[1] = s[0];
        self.cur[2] = s[1];
        self.cur[3] = s[2];
        if self.reliable == Some(true) && tx.unacked.len() < MAX_UNACKED {
            tx.unacked.insert(seq, (self.cur.clone(), Instant::now()));
        }
        out.push(std::mem::replace(&mut self.cur, vec![0x84, 0, 0, 0]));
        self.reliable = None;
    }
    fn push(&mut self, tx: &mut SenderState, out: &mut Vec<Vec<u8>>, enc: &[u8], reliable: bool) {
        if self.has_data()
            && (self.reliable != Some(reliable) || self.cur.len() + enc.len() > self.mtu)
        {
            self.flush(tx, out);
        }
        self.cur.extend_from_slice(enc);
        self.reliable = Some(reliable);
    }
}

/// Encapsulate payloads into datagrams fitting `mtu`, splitting oversized
/// payloads, registering reliable datagrams for retransmission.
async fn send_payloads(
    sock: &UdpSocket,
    dest: SocketAddr,
    tx: &mut SenderState,
    mtu: usize,
    payloads: Vec<OutgoingPayload>,
) {
    if payloads.is_empty() {
        return;
    }
    let mut builder = DatagramBuilder::new(mtu);
    let mut out: Vec<Vec<u8>> = Vec::new();
    for p in payloads {
        let reliability_flag = p.reliability;
        let is_rel = reliability::is_reliable(reliability_flag);
        let sequenced_idx = if reliability::has_sequenced_index(reliability_flag) {
            tx.take_sequenced(p.ordering_channel)
        } else {
            0
        };
        let ordering_idx = if reliability::has_ordering_index(reliability_flag) {
            tx.take_ordering(p.ordering_channel)
        } else {
            0
        };
        let hdr = encapsulated_header_len(reliability_flag);
        let max_single = mtu.saturating_sub(4 + hdr).max(1);
        if p.payload.len() <= max_single {
            let reliable_idx = if is_rel { tx.take_reliable() } else { 0 };
            let mut enc: Vec<u8> = Vec::new();
            let _ = encode_encapsulated(
                &mut enc,
                &Encapsulated {
                    reliability: reliability_flag,
                    reliable_index: reliable_idx,
                    sequenced_index: sequenced_idx,
                    ordering_index: ordering_idx,
                    ordering_channel: p.ordering_channel,
                    payload: p.payload,
                },
            );
            builder.push(tx, &mut out, &enc, is_rel);
        } else {
            const SPLIT_HDR: usize = 10; // count u32 + id u16 + index u32 (ZIM)
            let chunk_size = mtu.saturating_sub(4 + hdr + SPLIT_HDR).max(1);
            let chunks: Vec<&[u8]> = p.payload.chunks(chunk_size).collect();
            let count = chunks.len() as u32;
            let split_id = tx.take_split_id();
            for (i, chunk) in chunks.iter().enumerate() {
                // Each chunk is its own encapsulated packet: fresh
                // reliable index per chunk, shared ordering/sequenced.
                let reliable_idx = if is_rel { tx.take_reliable() } else { 0 };
                let mut enc: Vec<u8> = Vec::new();
                encode_split_chunk(
                    &mut enc,
                    reliability_flag,
                    reliable_idx,
                    sequenced_idx,
                    ordering_idx,
                    p.ordering_channel,
                    chunk,
                    count,
                    i as u32,
                    split_id,
                );
                builder.push(tx, &mut out, &enc, is_rel);
            }
        }
    }
    builder.flush(tx, &mut out);
    for bytes in out {
        let _ = sock.send_to(&bytes, dest).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_addr(ip: &str, port: u16) -> SocketAddr {
        format!("{ip}:{port}").parse().unwrap()
    }

    #[test]
    fn ocr1_fork_shape() {
        // Fork OCR1: [05][magic][11][zeros to MTU] — no fields at all.
        let req = build_open_connection_request_1(1400);
        assert_eq!(req.len(), 1400);
        assert_eq!(req[0], crate::bedrock::ID_OPEN_CONNECTION_REQUEST_1);
        assert_eq!(&req[1..17], &RAKNET_MAGIC);
        assert_eq!(req[17], RAKNET_PROTOCOL_VERSION);
        assert!(req[18..].iter().all(|&b| b == 0));
        let rep = build_open_connection_reply_1(777, 1400);
        assert_eq!(rep[0], ID_OPEN_CONNECTION_REPLY_1);
        assert_eq!(parse_open_connection_reply_1(&rep), Some(1400));
    }

    #[test]
    fn address_fork_inverted_roundtrip() {
        // 127.0.0.1 encodes as 80 ff ff fe (bitwise-inverted octets).
        let a = test_addr("127.0.0.1", 19132);
        let enc = encode_address(a);
        assert_eq!(enc, vec![0x04, 0x80, 0xff, 0xff, 0xfe, 0x4a, 0xbc]);
        let (back, used) = decode_address(&enc).unwrap();
        assert_eq!(back, a);
        assert_eq!(used, 7);
    }

    #[test]
    fn address_ipv6_sockaddr_layout_from_capture() {
        // Golden bytes from a BDS 1.21.44.01 Reply2 over ::1 (2026-12-21):
        // [06][AF_INET6 u16 native][port BE][flowinfo][addr NOT inverted][scope].
        let a: SocketAddr = "[::1]:60507".parse().unwrap();
        let enc = encode_address(a);
        assert_eq!(enc.len(), 29);
        assert_eq!(&enc[..5], &[0x06, 0x0a, 0x00, 0xec, 0x5b]);
        assert_eq!(
            &enc[9..25],
            &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]
        );
        assert_eq!(&enc[25..29], &[0, 0, 0, 0]);
        let (back, used) = decode_address(&enc).unwrap();
        assert_eq!(back, a);
        assert_eq!(used, 29);
    }

    #[test]
    fn fork_system_packet_shapes() {
        let a = test_addr("127.0.0.1", 19132);
        let nic = build_new_incoming_connection(a, a, Some(a), 123, 456);
        assert_eq!(nic.len(), 164);
        assert_eq!(nic[0], ID_NEW_INCOMING_CONNECTION);
        let acc = build_connection_request_accepted(a, a, 123, 456);
        assert_eq!(acc.len(), 166);
        assert_eq!(acc[0], ID_CONNECTION_REQUEST_ACCEPTED);
        let cr = build_connection_request(456, 123);
        assert_eq!(cr.len(), 18);
        assert_eq!(cr[0], ID_CONNECTION_REQUEST);
        // Reply2 fork shape parses back to the MTU.
        let rep2 = build_open_connection_reply_2(99, a, 1400);
        assert_eq!(rep2[0], ID_OPEN_CONNECTION_REPLY_2);
        assert_eq!(&rep2[1..17], &RAKNET_MAGIC);
        assert_eq!(parse_open_connection_reply_2(&rep2), Some(1400));
    }

    #[test]
    fn ocr2_roundtrip() {
        let addr = test_addr("10.0.0.9", 19132);
        let req = build_open_connection_request_2(addr, 1200, -99);
        let (a, mtu, guid) = parse_open_connection_request_2(&req).unwrap();
        assert_eq!(a, addr);
        assert_eq!(mtu, 1200);
        assert_eq!(guid, -99);
        let rep = build_open_connection_reply_2(5, addr, 1200);
        assert_eq!(parse_open_connection_reply_2(&rep), Some(1200));
    }

    #[test]
    fn ack_roundtrip_ranges() {
        // Fork wire shape: single record kind=0x01 (capture-verified).
        assert_eq!(build_ack_nack(0xc0, &[5]), vec![0xc0, 0, 1, 1, 5, 0, 0]);
        let bytes = build_ack_nack(0xc0, &[5, 6, 7, 9, 10, 42]);
        match parse_datagram(&bytes) {
            Some(Datagram::Ack(seqs)) => assert_eq!(seqs, vec![5, 6, 7, 9, 10, 42]),
            other => panic!("expected Ack, got {other:?}"),
        }
        let nack = build_ack_nack(0xa0, &[3]);
        assert!(matches!(parse_datagram(&nack), Some(Datagram::Nack(_))));
        // Total-expansion cap: many maximal range records must be
        // rejected, not expanded into a giant allocation.
        let mut evil = vec![0xc0u8, 0xff, 0xff];
        for _ in 0..200 {
            evil.push(0x00);
            evil.extend_from_slice(&u24le(0));
            evil.extend_from_slice(&u24le(0xff_ffff));
        }
        assert!(parse_datagram(&evil).is_none());
    }

    #[test]
    fn encapsulated_reliable_ordered_roundtrip() {
        let pkt = Encapsulated {
            reliability: reliability::RELIABLE_ORDERED,
            reliable_index: 0x123456,
            sequenced_index: 0,
            ordering_index: 0xabc,
            ordering_channel: 2,
            payload: vec![0xfe, 1, 2, 3, 4],
        };
        let mut enc = Vec::new();
        encode_encapsulated(&mut enc, &pkt).unwrap();
        let mut dg = vec![0x80];
        dg.extend_from_slice(&u24le(77));
        dg.extend_from_slice(&enc);
        match parse_datagram(&dg) {
            Some(Datagram::Data { seq, packets }) => {
                assert_eq!(seq, 77);
                assert_eq!(packets.len(), 1);
                assert_eq!(packets[0].0, pkt);
                assert_eq!(packets[0].1, None);
            }
            other => panic!("expected Data, got {other:?}"),
        }
    }

    #[test]
    fn receiver_orders_and_dedups() {
        let mut rx = ReceiverState::default();
        let mk = |rel: u32, ord: u32, b: u8| Encapsulated {
            reliability: reliability::RELIABLE_ORDERED,
            reliable_index: rel,
            sequenced_index: 0,
            ordering_index: ord,
            ordering_channel: 0,
            payload: vec![b],
        };
        assert!(rx.feed(mk(10, 2, 2), None).is_empty());
        let out: Vec<u8> = rx
            .feed(mk(11, 0, 0), None)
            .iter()
            .map(|p| p.payload[0])
            .collect();
        assert_eq!(out, vec![0]);
        assert!(rx.feed(mk(11, 0, 0), None).is_empty()); // duplicate reliable idx
        let out: Vec<u8> = rx
            .feed(mk(12, 1, 1), None)
            .iter()
            .map(|p| p.payload[0])
            .collect();
        assert_eq!(out, vec![1, 2]);
    }

    #[test]
    fn split_reassembly_across_feeds() {
        let mut rx = ReceiverState::default();
        let mk = |rel: u32, chunk: &[u8]| Encapsulated {
            reliability: reliability::RELIABLE_ORDERED,
            reliable_index: rel,
            sequenced_index: 0,
            ordering_index: 0,
            ordering_channel: 0,
            payload: chunk.to_vec(),
        };
        let sh = |index: u32| SplitHeader {
            count: 3,
            index,
            id: 42,
        };
        assert!(rx.feed(mk(1, b"hello-"), Some(sh(0))).is_empty());
        assert!(rx.feed(mk(2, b"wor"), Some(sh(1))).is_empty());
        let out = rx.feed(mk(3, b"ld!"), Some(sh(2)));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].payload, b"hello-world!");
        assert_eq!(out[0].ordering_index, 0);
    }

    #[test]
    fn bad_datagrams_rejected() {
        assert!(parse_datagram(&[]).is_none());
        assert!(parse_datagram(&[0x05, 1, 2]).is_none()); // offline id, not datagram
        assert!(parse_datagram(&[0x80, 1]).is_none()); // truncated seq
        assert!(parse_open_connection_request_1(b"\x05short").is_none());
    }
}
