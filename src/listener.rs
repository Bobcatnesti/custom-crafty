//! Per-backend public listener and Minecraft connection handling.
//! Port identifies the backend (no hostname routing). Packet IDs/flags come
//! from the external profiles file per client protocol (`profiles.json`,
//! see proto::ProtocolProfile); the backend's own protocol is discovered
//! from its status ping (see backend::BackendHandle::known_backend_protocol).

use crate::admission::Precheck;
use crate::auth::{perform_online_auth, EncryptedReader, EncryptedWriter};
use crate::backend::{ActiveGuard, BackendHandle, LifecycleState, Wake, WakeState};
use crate::config::LimitsConfig;
use crate::proto::{
    format_uuid, frame, mc_string, nbt_string_component, read_packet, Cursor, Packet,
};
use anyhow::{Context, Result};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch, Semaphore};

pub async fn run_listener(
    backend: Arc<BackendHandle>,
    limits: LimitsConfig,
    global: Arc<Semaphore>,
    mut shutdown: watch::Receiver<bool>,
    ready: Option<oneshot::Sender<Result<()>>>,
) -> Result<()> {
    // Preserve the io::Error chain in the ready signal so callers can
    // classify AddrInUse (PORT_IN_USE warning) instead of stringifying.
    let listener =
        match TcpListener::bind((backend.cfg.effective_public_bind(), backend.cfg.public_port))
            .await
            .with_context(|| {
                format!(
                    "binding backend {} public port {}",
                    backend.cfg.id, backend.cfg.public_port
                )
            }) {
            Ok(l) => {
                if let Some(tx) = ready {
                    let _ = tx.send(Ok(()));
                }
                l
            }
            Err(e) => {
                if let Some(tx) = ready {
                    let _ = tx.send(Err(e));
                }
                return Err(anyhow::anyhow!("listener failed to bind"));
            }
        };
    tracing::info!(backend = %backend.cfg.id, port = backend.cfg.public_port, "listening");
    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                tracing::info!(backend = %backend.cfg.id, "shutdown requested, listener stopping");
                return Ok(());
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, peer)) => {
                        let permit = match global.clone().try_acquire_owned() {
                            Ok(p) => p,
                            Err(_) => {
                                tracing::warn!(backend = %backend.cfg.id, "global connection limit reached, dropping");
                                continue;
                            }
                        };
                        let b = backend.clone();
                        let lim = limits.clone();
                        let peer_ip = peer.ip();
                        // Small packets dominate the preamble/login phase;
                        // Nagle + delayed-ACK would add up to ~40ms stalls.
                        let _ = stream.set_nodelay(true);
                        tokio::spawn(async move {
                            let _permit = permit;
                            if let Err(e) = handle_connection(stream, Some(peer_ip), b, lim).await {
                                tracing::debug!(error = %e, "connection ended");
                            }
                        });
                    }
                    Err(e) => {
                        tracing::warn!(backend = %backend.cfg.id, error = %e, "accept error, backing off");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        }
    }
}

async fn read_pkt_timeout<R: AsyncRead + Unpin>(
    r: &mut R,
    max: usize,
    secs: u64,
) -> Result<Packet> {
    tokio::time::timeout(Duration::from_secs(secs), read_packet(r, max))
        .await
        .with_context(|| format!("timed out reading packet ({secs}s)"))?
}

fn valid_name(name: &str) -> bool {
    (3..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

async fn login_disconnect<W: AsyncWrite + Unpin>(
    writer: &mut W,
    packet_id: i32,
    message: &str,
) -> Result<()> {
    let reason = serde_json::json!({ "text": message }).to_string();
    writer
        .write_all(&frame(packet_id, &mc_string(&reason)))
        .await?;
    writer.flush().await?;
    Ok(())
}

/// Configuration-state disconnect reason encoding by era: JSON string
/// on 764 (1.20.2), NBT text component from 765 (1.20.3 — "chat
/// components now serialize to NBT when sent over network", ZIM).
/// Always-NBT garbled 764 disconnects (audit finding).
fn config_disconnect_payload(profile: &crate::proto::ProtocolProfile, message: &str) -> Vec<u8> {
    if profile.protocol >= 765 {
        nbt_string_component(message)
    } else {
        let reason = serde_json::json!({ "text": message }).to_string();
        mc_string(&reason)
    }
}

struct Handshake {
    protocol: i32,
    _host: String,
    intent: i32,
    raw: Vec<u8>,
}

fn parse_handshake(pkt: &Packet) -> Result<Handshake> {
    let mut c = Cursor::new(&pkt.data);
    let protocol = c.varint()?;
    let host = c.string(255)?;
    let _port = c.u16()?;
    let intent = c.varint()?;
    Ok(Handshake {
        protocol,
        _host: host,
        intent,
        raw: pkt.raw.clone(),
    })
}

struct LoginStart {
    name: String,
    uuid: [u8; 16],
}

fn parse_login_start(
    pkt: &Packet,
    profile: Option<&crate::proto::ProtocolProfile>,
) -> Result<LoginStart> {
    let mut c = Cursor::new(&pkt.data);
    let name = c.string(16).context("parsing login start name")?;
    // 1.20.2+ Login Start carries a UUID; older formats are name-only.
    // Unknown protocol: assume the modern layout (parse failure then
    // disconnects in the login state, the safe outcome).
    let uuid = if profile.is_none_or(|p| p.login_start_has_uuid) {
        c.uuid_bytes().context("parsing login start uuid")?
    } else {
        [0u8; 16]
    };
    Ok(LoginStart { name, uuid })
}

pub async fn handle_connection<S>(
    stream: S,
    peer_ip: Option<IpAddr>,
    backend: Arc<BackendHandle>,
    limits: LimitsConfig,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    // Buffered reads: packet-length VarInts are read byte-by-byte, so
    // without buffering every preamble byte is its own poll/syscall.
    // BufReader forwards writes straight to the inner stream, and any
    // leftover buffered bytes flow into the relay untouched.
    let mut stream = tokio::io::BufReader::with_capacity(8192, stream);
    // First byte: legacy 0xFE ping (pre-1.7) is dropped; otherwise it is the
    // first byte of the handshake length VarInt and kept for relay purposes.
    let mut first = [0u8; 1];
    tokio::time::timeout(Duration::from_secs(10), stream.read_exact(&mut first))
        .await
        .context("timed out reading first byte")??;
    // Note: no legacy 0xFE special-casing — a modern handshake whose length
    // VarInt starts with 0xFE must not be dropped (legacy ping support is M8).
    let hs = tokio::time::timeout(
        Duration::from_secs(10),
        crate::proto::read_packet_prefixed(&mut stream, Some(first[0]), 1024),
    )
    .await
    .context("handshake timeout")??;
    // The handshake intention packet is id 0 in every protocol (it is the
    // only packet in the handshake state).
    if hs.id != 0 {
        anyhow::bail!("expected handshake packet 0, got {}", hs.id);
    }
    let hs_info = parse_handshake(&hs)?;
    // Client protocol template (None for a protocol with no profiles-file
    // row yet: status uses universal ids, login takes the
    // wake-then-reconnect fallback in login_flow).
    let client_profile = crate::proto::profile_for(hs_info.protocol);
    match hs_info.intent {
        1 => status_flow(&mut stream, &backend, client_profile).await,
        2 => {
            login_flow(
                stream,
                hs_info,
                peer_ip,
                &backend,
                &limits,
                false,
                client_profile,
            )
            .await
        }
        3 => {
            login_flow(
                stream,
                hs_info,
                peer_ip,
                &backend,
                &limits,
                true,
                client_profile,
            )
            .await
        }
        other => {
            tracing::debug!(intent = other, "unknown handshake intent, closing");
            Ok(())
        }
    }
}

async fn status_flow<S>(
    stream: &mut S,
    backend: &Arc<BackendHandle>,
    profile: Option<crate::proto::ProtocolProfile>,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    // Status packet ids come from the client's profile row; without one
    // the universal 0/1 ids (identical in every protocol) are used.
    let (req_id, resp_id, ping_id, pong_id) = match &profile {
        Some(p) => (
            p.status_request,
            p.status_response,
            p.status_ping,
            p.status_pong,
        ),
        None => (0, 0, 1, 1),
    };
    let req = read_pkt_timeout(stream, 64, 10).await?;
    if req.id == ping_id {
        // Ping-only clients may skip the Status Request entirely and
        // send Ping first (wiki Server List Ping); echo it as Pong.
        stream.write_all(&frame(pong_id, &req.data)).await?;
        stream.flush().await?;
        return Ok(());
    }
    if req.id != req_id {
        return Ok(());
    }
    let (raw, _running) = backend.status_for_list().await;
    tracing::debug!(backend = %backend.cfg.id, status_len = raw.len(), "status response ready, writing");
    stream.write_all(&frame(resp_id, &mc_string(&raw))).await?;
    stream.flush().await?;
    tracing::debug!(backend = %backend.cfg.id, "status response written");
    // Optional ping/pong; clients may also just disconnect after the response.
    if let Ok(Ok(ping)) =
        tokio::time::timeout(Duration::from_secs(10), read_packet(stream, 64)).await
    {
        if ping.id == ping_id {
            stream.write_all(&frame(pong_id, &ping.data)).await?;
            stream.flush().await?;
        }
    }
    Ok(())
}

async fn relay<S>(stream: S, first_bytes: Vec<u8>, backend: &Arc<BackendHandle>) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let _guard = backend.connection_started();
    let mut upstream = tokio::time::timeout(
        Duration::from_secs(5),
        TcpStream::connect(("127.0.0.1", backend.cfg.local_port)),
    )
    .await
    .context("backend connect timeout")??;
    let _ = upstream.set_nodelay(true);
    upstream.write_all(&first_bytes).await?;
    let mut stream = stream;
    let (up, down) = tokio::io::copy_bidirectional(&mut stream, &mut upstream).await?;
    tracing::debug!(backend = %backend.cfg.id, up, down, "relay ended");
    Ok(())
}

async fn login_flow<S>(
    mut stream: S,
    hs: Handshake,
    peer_ip: Option<IpAddr>,
    backend: &Arc<BackendHandle>,
    limits: &LimitsConfig,
    is_transfer_intent: bool,
    client_profile: Option<crate::proto::ProtocolProfile>,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    // Read Login Start (raw kept for relay paths).
    // 32 KiB: real 1.19/1.19.2 clients send an RSA signature block
    // (~600 B+) in Login Start; 512 B rejected them (2026-12-21 audit).
    let ls_pkt = read_pkt_timeout(&mut stream, 32768, 10).await?;
    let hello_id = client_profile.as_ref().map_or(0, |p| p.login_hello);
    if ls_pkt.id != hello_id {
        return Ok(());
    }
    // Login Disconnect id for error paths (exact id from the client's
    // profile row; 0 = universal fallback without a row).
    let disc_id = client_profile.as_ref().map_or(0, |p| p.login_disconnect);
    let mut first_bytes = hs.raw.clone();
    first_bytes.extend_from_slice(&ls_pkt.raw);

    if is_transfer_intent {
        // Arrived via our own Transfer packet (or a manual transfer): the
        // backend is authoritative — relay transparently, never re-auth
        // here. Wrong-server guardrail still applies: intent is
        // client-controlled, so a crafted transfer-intent handshake must
        // not relay into a foreign squatter on the backend port.
        if backend.probe_once().await.is_some()
            && backend.crafty_running_fresh().await == Some(false)
        {
            let msg = backend.port_conflict_msg();
            tracing::error!(backend = %backend.cfg.id, "{msg}");
            let _ = login_disconnect(&mut stream, disc_id, &msg).await;
            return Ok(());
        }
        // Backend asleep (crashed between our Transfer and this
        // reconnect, or a crafted intent-3): wake it and reject with a
        // clean Login Disconnect instead of dropping the connection
        // in relay()'s connect (wiki Transfer semantics).
        if backend.probe_once().await.is_none() {
            let _w = backend.ensure_waking();
            let _ = login_disconnect(
                &mut stream,
                disc_id,
                "The server is starting. Please reconnect in a moment.",
            )
            .await;
            return Ok(());
        }
        return relay(stream, first_bytes, backend).await;
    }

    let login = match parse_login_start(&ls_pkt, client_profile.as_ref()) {
        Ok(l) => l,
        Err(e) => {
            login_disconnect(&mut stream, disc_id, "Invalid login packet.")
                .await
                .ok();
            return Err(e);
        }
    };
    if !valid_name(&login.name) {
        let _ = login_disconnect(&mut stream, disc_id, "That player name isn't valid.").await;
        return Ok(());
    }

    // An idle-stop may be in flight: wait for the transition to settle so we
    // never relay a player into a backend that is about to stop.
    let stop_deadline = Instant::now() + Duration::from_secs(backend.cfg.wake_timeout_secs);
    while matches!(backend.lifecycle(), LifecycleState::Stopping) && Instant::now() < stop_deadline
    {
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    // Already running: proxy transparently (backend enforces its own auth;
    // no wake is needed, so no spoofable wake gate is involved).
    if backend.probe_once().await.is_some() {
        // Wrong-server guardrail: local port answers but Crafty says this
        // backend is stopped — a foreign server owns the port. Refuse to
        // relay into it; tell the player/admin instead.
        if backend.crafty_running_fresh().await == Some(false) {
            let msg = backend.port_conflict_msg();
            tracing::error!(backend = %backend.cfg.id, player = %login.name, "{msg}");
            let _ = login_disconnect(&mut stream, disc_id, &msg).await;
            return Ok(());
        }
        return relay(stream, first_bytes, backend).await;
    }

    // Asleep (probe failed): any Ready wake in the slot is stale — drop it so
    // ensure_waking spawns a fresh attempt instead of reusing it.
    backend.invalidate_ready_wake();

    // Asleep: admission gate before any wake.
    let Some(waiting_guard) = backend.try_enter_waiting(limits.max_waiting_per_backend) else {
        let _ = login_disconnect(
            &mut stream,
            disc_id,
            "The server is starting and the waiting queue is full. Try again in a minute.",
        )
        .await;
        return Ok(());
    };

    let mut identity_uuid = login.uuid;
    let mut identity_name = login.name.clone();
    let mut shared_secret: Option<[u8; 16]> = None;
    match backend.admission.precheck(&backend.cfg, &login.name).await {
        Err(internal) => {
            // Internal details stay server-side; the player gets a generic message.
            tracing::warn!(backend = %backend.cfg.id, player = %login.name, error = %internal, "admission check failed internally, failing closed");
            let _ = login_disconnect(
                &mut stream,
                disc_id,
                "Could not verify admission. Please try again later.",
            )
            .await;
            return Ok(());
        }
        Ok(Precheck::Reject(msg)) => {
            let _ = login_disconnect(&mut stream, disc_id, &msg).await;
            return Ok(());
        }
        Ok(Precheck::Skip) => {}
        Ok(Precheck::ReadyOffline { uuid }) => {
            identity_uuid = uuid;
        }
        Ok(Precheck::NeedsOnlineAuth) => {
            let prevent_proxy = match backend.admission.settings(&backend.cfg.server_dir).await {
                Ok(s) => s.prevent_proxy_connections,
                Err(e) => {
                    tracing::warn!(backend = %backend.cfg.id, error = %e, "settings re-read failed during online auth, failing closed");
                    let _ = login_disconnect(&mut stream, disc_id, "Authentication failed.").await;
                    return Ok(());
                }
            };
            // Online takeover needs the exact encryption packet ids from
            // the client's profile row; without a row (protocol not yet
            // auto-created) wake in the background and ask to reconnect
            // once the backend's ping has provisioned it.
            let Some(auth_profile) = client_profile.as_ref() else {
                let _wake = backend.ensure_waking();
                let bp = backend
                    .login_backend_protocol()
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "unknown".to_string());
                let _ = login_disconnect(
                    &mut stream,
                    disc_id,
                    &format!(
                        "The server is starting up. This server runs {} (protocol {}); \
                         reconnect in about a minute.",
                        backend.login_version_name(),
                        bp
                    ),
                )
                .await;
                return Ok(());
            };
            match perform_online_auth(
                &mut stream,
                &login.name,
                peer_ip,
                prevent_proxy,
                auth_profile,
            )
            .await
            {
                Err(e) => {
                    tracing::info!(backend = %backend.cfg.id, player = %login.name, error = %e, "online auth failed");
                    let _ = login_disconnect(&mut stream, disc_id, "Authentication failed.").await;
                    return Ok(());
                }
                Ok((game_profile, secret)) => {
                    match backend.admission.whitelist(&backend.cfg.server_dir).await {
                        Ok(wl) => {
                            if !wl.contains(&game_profile.uuid) {
                                let _ = login_disconnect(
                                    &mut stream,
                                    disc_id,
                                    "You are not white-listed on this server!",
                                )
                                .await;
                                return Ok(());
                            }
                        }
                        Err(e) => {
                            tracing::warn!(backend = %backend.cfg.id, error = %e, "whitelist unavailable, failing closed");
                            let _ = login_disconnect(
                                &mut stream,
                                disc_id,
                                "Could not verify the whitelist. Try again later.",
                            )
                            .await;
                            return Ok(());
                        }
                    }
                    identity_uuid = game_profile.uuid;
                    identity_name = game_profile.name;
                    shared_secret = Some(secret);
                }
            }
        }
    }

    // Admission (incl. a possible Mojang round-trip) may have taken a
    // while: an idle-stop may have claimed Stopping meanwhile. Refuse
    // cleanly instead of racing the stop with a fresh wake.
    if matches!(backend.lifecycle(), LifecycleState::Stopping) {
        let _ = login_disconnect(
            &mut stream,
            disc_id,
            "The server is restarting. Please reconnect in a moment.",
        )
        .await;
        return Ok(());
    }

    let active_guard = backend.connection_started();

    // Hold requires the client's profile row (with a configuration phase)
    // and no known backend-protocol mismatch. The backend protocol comes
    // from its own status ping (config seed only as fallback); when it is
    // still unknown we optimistically hold with the client's profile and
    // re-check in serve_config once the wake-time probe has discovered it.
    // Otherwise: wake in the background + reconnect fallback.
    let backend_protocol = backend.login_backend_protocol();
    let mismatch = backend_protocol.is_some_and(|bp| bp != hs.protocol);
    let hold_profile = client_profile.clone().filter(|p| p.has_config_phase);
    if mismatch || hold_profile.is_none() {
        let _wake = backend.ensure_waking();
        let bp = backend_protocol
            .map(|p| p.to_string())
            .unwrap_or_else(|| "unknown".to_string());
        let _ = login_disconnect(
            &mut stream, disc_id,
            &format!(
                "The server is starting up. This server runs {} (protocol {}); switch to that version \
                 for automatic transfer, or reconnect in about a minute.",
                backend.login_version_name(),
                bp
            ),
        )
        .await;
        return Ok(());
    }
    let profile = hold_profile.unwrap();

    let wake = backend.ensure_waking();
    // Subscribe immediately (before any await) so a fast-finishing wake can
    // never be missed, then carry the receiver through the ack wait.
    let wake_rx = wake.subscribe_once();
    let held = HeldPlayer {
        profile,
        profile_uuid: identity_uuid,
        player_name: identity_name,
        wake,
        wake_rx,
        backend: backend.clone(),
        _active: active_guard,
        _waiting: waiting_guard,
    };
    if let Some(secret) = shared_secret {
        let (r, w) = tokio::io::split(stream);
        let reader = EncryptedReader::new(r, &secret);
        let writer = EncryptedWriter::new(w, &secret);
        serve_config(reader, writer, held).await
    } else {
        let (r, w) = tokio::io::split(stream);
        serve_config(r, w, held).await
    }
}

/// Aborts the held-player reader task when `serve_config` returns (any
/// path), so the reader and its split-stream half cannot outlive the hold.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// A player admitted and waiting in Configuration state. The guards keep
/// active/waiting accounting correct for the whole hold.
struct HeldPlayer {
    profile: crate::proto::ProtocolProfile,
    profile_uuid: [u8; 16],
    player_name: String,
    wake: Arc<Wake>,
    wake_rx: watch::Receiver<WakeState>,
    backend: Arc<BackendHandle>,
    _active: ActiveGuard,
    _waiting: crate::backend::WaitingGuard,
}

async fn serve_config<R, W>(mut reader: R, mut writer: W, held: HeldPlayer) -> Result<()>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let HeldPlayer {
        profile,
        profile_uuid,
        player_name,
        wake,
        mut wake_rx,
        backend,
        _active,
        _waiting,
    } = held;
    // Login Success: GameProfile(uuid, name, properties=[]) + SessionId
    // where the era carries one (776/777 jar-verified; pre-session eras omit it).
    let mut payload = profile_uuid.to_vec();
    payload.extend(mc_string(&player_name));
    payload.extend(crate::proto::varint_bytes(0));
    if profile.login_success_session_id {
        payload.extend(uuid::Uuid::new_v4().as_bytes());
    }
    writer
        .write_all(&frame(profile.login_success, &payload))
        .await
        .context("sending login success")?;

    // Wait for Login Acknowledged (switches the client to Configuration).
    let ack_deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if Instant::now() >= ack_deadline {
            tracing::warn!(backend = %backend.cfg.id, player = %player_name, "login acknowledged timed out, disconnecting");
            let _ = login_disconnect(
                &mut writer,
                profile.login_disconnect,
                "Login timed out. Please reconnect.",
            )
            .await;
            return Ok(());
        }
        let pkt = tokio::time::timeout(Duration::from_secs(10), read_packet(&mut reader, 4096))
            .await
            .context("timed out reading login acknowledged")??;
        if pkt.id == profile.login_acknowledged {
            break;
        }
        // Ignore other login-state packets (cookie responses etc.).
    }

    tracing::info!(backend = %backend.cfg.id, player = %player_name, profile = %format_uuid(&profile_uuid), "player held in configuration state while backend starts");
    // Dedicated reader task: its read_packet futures are never cancelled by
    // the select loop below, so packet framing can't desync on keep-alive ticks.
    let (pkt_tx, mut pkt_rx) = tokio::sync::mpsc::channel::<Packet>(16);
    let reader_handle = tokio::spawn(async move {
        while let Ok(p) = read_packet(&mut reader, 65536).await {
            if pkt_tx.send(p).await.is_err() {
                break;
            }
        }
    });
    let _reader_guard = AbortOnDrop(reader_handle);
    let hold_deadline = wake
        .started
        .checked_add(Duration::from_secs(backend.cfg.wake_timeout_secs + 60))
        .unwrap_or_else(|| Instant::now() + Duration::from_secs(3600));
    let mut keepalive = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(10),
        Duration::from_secs(10),
    );
    // Vanilla keep-alive discipline in hold (audit): replies must echo
    // a sent id, and a client silent for 20s is gone (vanilla kicks
    // at 15s; we use 20s for slack). Outstanding ids are tracked with
    // send times (2026-12-16 wiki audit): a valid echo delayed past
    // the next 10s tick must not false-disconnect. Previously replies
    // were consumed but never validated, parking dead clients until
    // the wake deadline.
    let mut last_client_seen = Instant::now();
    let mut outstanding_keepalives: Vec<(i64, Instant)> = Vec::new();
    loop {
        // Terminal-state re-check at loop top (owned clone; the borrow guard
        // is dropped in this block, never held across an await). This also
        // catches a wake that finished before we subscribed.
        let wake_state = {
            let guard = wake_rx.borrow();
            guard.clone()
        };
        match wake_state {
            WakeState::Ready => {
                // Wrong-server guardrail (belt-and-suspenders vs run_wake):
                // never Transfer into a foreign process squatting on the
                // backend port.
                if backend.crafty_running_fresh().await == Some(false) {
                    let msg = backend.port_conflict_msg();
                    tracing::error!(backend = %backend.cfg.id, player = %player_name, "{msg}");
                    writer
                        .write_all(&frame(
                            profile.config_disconnect,
                            &config_disconnect_payload(&profile, &msg),
                        ))
                        .await
                        .ok();
                    writer.flush().await.ok();
                    return Ok(());
                }
                // The wake-time probe has now discovered the backend's real
                // protocol via status ping. If it differs from the client's
                // (it was unknown when the hold began), a Transfer would land
                // on a mismatched backend — disconnect with instructions
                // instead; reconnecting after switching versions hits the relay.
                if let Some(bp) = backend.login_backend_protocol() {
                    if bp != profile.protocol {
                        writer
                            .write_all(&frame(
                                profile.config_disconnect,
                                &config_disconnect_payload(
                                    &profile,
                                    &format!(
                                        "This server runs {} (protocol {}); switch to that version and reconnect.",
                                        backend.login_version_name(),
                                        bp
                                    ),
                                ),
                            ))
                            .await
                            .ok();
                        writer.flush().await.ok();
                        return Ok(());
                    }
                }
                if profile.supports_transfer {
                    let mut p = mc_string(&backend.cfg.transfer_host);
                    p.extend(crate::proto::varint_bytes(backend.cfg.public_port as i32));
                    writer
                        .write_all(&frame(profile.config_transfer, &p))
                        .await
                        .context("sending transfer")?;
                    writer.flush().await.ok();
                    // Give the client a moment to act on the transfer (observed client quirk).
                    tokio::time::sleep(Duration::from_secs(1)).await;
                } else {
                    // Pre-transfer eras (config phase without Transfer):
                    // the backend is ready — ask the player to reconnect,
                    // which lands via the transparent relay.
                    writer
                        .write_all(&frame(
                            profile.config_disconnect,
                            &config_disconnect_payload(
                                &profile,
                                "The server is ready! Please reconnect.",
                            ),
                        ))
                        .await
                        .ok();
                    writer.flush().await.ok();
                }
                return Ok(());
            }
            WakeState::Failed(reason) => {
                writer
                    .write_all(&frame(
                        profile.config_disconnect,
                        &config_disconnect_payload(&profile, &reason),
                    ))
                    .await
                    .ok();
                writer.flush().await.ok();
                return Ok(());
            }
            WakeState::Pending => {}
        }
        if last_client_seen.elapsed() > Duration::from_secs(20) {
            tracing::warn!(backend = %backend.cfg.id, player = %player_name, "held player silent >20s in configuration state; disconnecting");
            writer
                .write_all(&frame(
                    profile.config_disconnect,
                    &config_disconnect_payload(&profile, "Timed out. Please reconnect."),
                ))
                .await
                .ok();
            writer.flush().await.ok();
            return Ok(());
        }
        tokio::select! {
            _ = keepalive.tick() => {
                let id_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                outstanding_keepalives
                    .retain(|(_, sent)| sent.elapsed() <= Duration::from_secs(20));
                outstanding_keepalives.push((id_ms, Instant::now()));
                writer
                    .write_all(&frame(profile.config_keep_alive, &id_ms.to_be_bytes()))
                    .await
                    .context("sending config keep-alive")?;
            }
            _ = tokio::time::sleep_until(tokio::time::Instant::from_std(hold_deadline)) => {
                tracing::warn!(backend = %backend.cfg.id, player = %player_name, "hold deadline exceeded, disconnecting held player");
                writer
                    .write_all(&frame(
                        profile.config_disconnect,
                        &config_disconnect_payload(
                            &profile,
                            "Timed out waiting for the server to start. Please reconnect.",
                        ),
                    ))
                    .await
                    .ok();
                writer.flush().await.ok();
                return Ok(());
            }
            // Wakeup only: the loop-top re-check handles the terminal state.
            changed = wake_rx.changed() => {
                if changed.is_err() {
                    return Ok(());
                }
            }
            maybe_pkt = pkt_rx.recv() => {
                match maybe_pkt {
                    Some(pkt) => {
                        // Liveness (audit L-J): only a valid keep-alive
                        // echo resets the silence timer below — junk
                        // dribbled every <20s must not hold a slot.
                        // Keep-alive reply validation (audit): the reply
                        // arrives under the SERVERBOUND keep-alive id,
                        // a different namespace from the clientbound id
                        // we send with (equal on some eras, not all), so
                        // match on the echoed payload id: any packet
                        // carrying any outstanding i64 counts as the
                        // reply. A packet on our sent id with a payload
                        // that is not outstanding is a genuine mismatch
                        // -> disconnect.
                        if pkt.data.len() >= 8 {
                            let got = i64::from_be_bytes(pkt.data[..8].try_into().unwrap());
                            if let Some(pos) = outstanding_keepalives
                                .iter()
                                .position(|(want, _)| *want == got)
                            {
                                outstanding_keepalives.remove(pos);
                                last_client_seen = Instant::now();
                            } else if pkt.id == profile.config_keep_alive {
                                tracing::warn!(backend = %backend.cfg.id, player = %player_name, "config keep-alive id mismatch; disconnecting held player");
                                return Ok(());
                            }
                        }
                        // Other config packets (known packs, settings...):
                        // consumed in hold; they do not reset the
                        // silence timer (only valid echoes do, above).
                    }
                    None => {
                        tracing::debug!(backend = %backend.cfg.id, player = %player_name, "held player disconnected");
                        return Ok(());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::BackendConfig;
    use crate::crafty::CraftyClient;
    use std::path::Path;

    fn test_backend(local_port: u16, dir: &Path) -> Arc<BackendHandle> {
        let token = dir.join("token");
        std::fs::write(&token, "test-token-123456").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o600));
        }
        let crafty = Arc::new(
            CraftyClient::new(&crate::config::CraftyConfig {
                base_url: "http://127.0.0.1:9".into(),
                token_file: token.display().to_string(),
                allow_insecure_tls: false,
                exit_when_unreachable_secs: 0,
            })
            .unwrap(),
        );
        let cfg = BackendConfig {
            id: "test".into(),
            name: "Test".into(),
            crafty_server_id: "00000000-0000-4000-8000-000000000001".into(),
            public_port: 25565,
            local_port,
            transfer_host: "127.0.0.1".into(),
            server_dir: dir.display().to_string(),
            loopback_bind: true,
            bind_port: 0,
            public_udp_port: 0,
            local_udp_port: 0,
            public_bind: None,
            protocol_version: Some(776),
            server_version_name: Some("26.2".into()),
            max_players: 20,
            motd: None,
            wake_timeout_secs: 300,
            idle_timeout_secs: 300,
            auto_shutdown: true,
        };
        BackendHandle::new(cfg, crafty, dir.to_path_buf())
    }

    async fn fake_status_server() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let _hs = read_packet(&mut sock, 1024).await.unwrap();
            let _req = read_packet(&mut sock, 1024).await.unwrap();
            let body = r#"{"version":{"name":"26.2","protocol":776},"players":{"max":5,"online":1},"description":"fake"}"#;
            sock.write_all(&frame(0, &mc_string(body))).await.unwrap();
            let ping = read_packet(&mut sock, 1024).await.unwrap();
            if ping.id == 1 {
                sock.write_all(&frame(1, &ping.data)).await.unwrap();
            }
        });
        port
    }

    #[tokio::test]
    async fn status_flow_sleeping_then_running_never_wakes_crafty() {
        let dir = std::env::temp_dir().join(format!("fd-listener-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Sleeping: local port with nothing listening.
        let probe_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_port = probe_listener.local_addr().unwrap().port();
        drop(probe_listener);
        let backend = test_backend(closed_port, &dir);

        let (mut client, server) = tokio::io::duplex(8192);
        let b = backend.clone();
        let server_task = tokio::spawn(handle_connection(server, None, b, LimitsConfig::default()));

        // Handshake intent=1, protocol 776.
        let mut hs = crate::proto::varint_bytes(776);
        hs.extend(mc_string("localhost"));
        hs.extend(25565u16.to_be_bytes());
        hs.extend(crate::proto::varint_bytes(1));
        client.write_all(&frame(0, &hs)).await.unwrap();
        client.write_all(&frame(0, &[])).await.unwrap();
        let resp = read_packet(&mut client, 1_000_000).await.unwrap();
        assert_eq!(resp.id, 0);
        let mut c = Cursor::new(&resp.data);
        let text = c.string(1_000_000).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["players"]["online"], 0);
        // Never pinged: description falls back to the backend's own name
        // (no Front Door pitch text is invented for sleeping servers).
        assert_eq!(v["description"]["text"], "Test");
        // Ping/pong echo.
        client
            .write_all(&frame(1, &123i64.to_be_bytes()))
            .await
            .unwrap();
        let pong = read_packet(&mut client, 1024).await.unwrap();
        assert_eq!(pong.id, 1);
        assert_eq!(pong.data, 123i64.to_be_bytes());
        server_task.await.unwrap().unwrap();

        // Running: fake status server answers, front door proxies its JSON.
        let port = fake_status_server().await;
        let backend2 = test_backend(port, &dir);
        let (mut client2, server2) = tokio::io::duplex(8192);
        let task2 = tokio::spawn(handle_connection(
            server2,
            None,
            backend2,
            LimitsConfig::default(),
        ));
        client2.write_all(&frame(0, &hs)).await.unwrap();
        client2.write_all(&frame(0, &[])).await.unwrap();
        let resp2 = read_packet(&mut client2, 1_000_000).await.unwrap();
        let mut c2 = Cursor::new(&resp2.data);
        let text2 = c2.string(1_000_000).unwrap();
        assert!(text2.contains("\"online\":1"), "got {text2}");
        client2
            .write_all(&frame(1, &7i64.to_be_bytes()))
            .await
            .unwrap();
        let _pong2 = read_packet(&mut client2, 1024).await.unwrap();
        task2.await.unwrap().unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }
}
