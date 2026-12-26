//! Layer 1 deep network, discovery, fault-injection, integrity, and security E2E tests.
//!
//! Unlike the fast unit tests (which disable mDNS/beacons), these tests exercise:
//! - Real Ed25519-signed UDP LAN beacons over OS sockets with **zero cached `last_addrs`**.
//! - One-sided trust (`PeerNeedsRepair` event & error + clean recovery after re-pairing).
//! - Offline FIFO queuing -> peer restart -> automatic reconnect & `MessageDelivered` flush.
//! - Real **100 MiB** QUIC BBR3 file transfer with full `BLAKE3` verification & zero leaks.
//! - Security rejection matrix (unpaired frames, path traversal, OTA downgrade/bad metadata).

use local_inbox_core::config::{CongestionMode, CoreConfig};
use local_inbox_core::error::InboxError;
use local_inbox_core::net::lan_beacon::{build_signed_beacon, now_unix_secs, verify_beacon, MAX_BEACON_BYTES};
use local_inbox_core::net::pairing::PairingTicket;
use local_inbox_core::security::sanitize::sanitize_file_name;
use local_inbox_core::transfer::progress::InboxEvent;
use local_inbox_core::transfer::service::InboxService;
use rand::RngCore;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::time::Duration;

fn free_udp_port() -> u16 {
    let sock = UdpSocket::bind("127.0.0.1:0").expect("bind ephemeral udp port");
    sock.local_addr().unwrap().port()
}

fn base_cfg(dir: &Path, name: &str, beacon_port: Option<u16>, beacon_targets: Option<Vec<SocketAddr>>) -> CoreConfig {
    let mut c = CoreConfig::default_for(name);
    c.data_dir = dir.join(format!("{name}-data"));
    c.download_dir = dir.join(format!("{name}-dl"));
    c.congestion_mode = CongestionMode::Bbr3;
    c.enable_mdns = false;
    c.listen_port = 0;
    c.beacon_port = beacon_port;
    c.beacon_targets = beacon_targets;
    c.enable_gateway_fallback = false;
    c.auto_accept_paired = true;
    c
}

#[tokio::test]
async fn beacon_auto_discovers_with_zero_cached_addrs() {
    let tmp = tempfile::tempdir().unwrap();
    let pa = free_udp_port();
    let pb = free_udp_port();
    let sa_a = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), pa);
    let sa_b = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), pb);

    let a = InboxService::start_with_file_key(
        base_cfg(tmp.path(), "b-a", Some(pa), Some(vec![sa_b])),
        &tmp.path().join("b-a.key"),
    )
    .await
    .unwrap();
    let b = InboxService::start_with_file_key(
        base_cfg(tmp.path(), "b-b", Some(pb), Some(vec![sa_a])),
        &tmp.path().join("b-b.key"),
    )
    .await
    .unwrap();

    // Pair once, then wipe cached addresses completely on both sides.
    let (_, ticket) = b.create_pairing_ticket().unwrap();
    let (peer_b, _) = a.pair_with_ticket(&ticket).await.unwrap();
    let a_id = a.node_id().to_string();

    a.db().update_peer_seen(&peer_b.node_id, &[]).await.unwrap();
    sqlx_clear_addrs(&a, &peer_b.node_id).await;
    sqlx_clear_addrs(&b, &a_id).await;
    assert!(a.db().get_peer(&peer_b.node_id).await.unwrap().unwrap().last_addrs.is_empty());

    // Subscribe and poke beacons; A must rediscover B with zero cached IPs and deliver "hi".
    let mut rx_a = a.subscribe();
    let mut rx_b = b.subscribe();
    b.poke_discovery();
    a.poke_discovery();

    let discovered = tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            if let Ok(InboxEvent::PeerOnline { node_id, .. }) = rx_a.recv().await {
                if node_id == peer_b.node_id {
                    return true;
                }
            }
        }
    })
    .await
    .expect("A did not rediscover B via signed UDP beacon");
    assert!(discovered);

    let refreshed = a.db().get_peer(&peer_b.node_id).await.unwrap().unwrap();
    assert!(!refreshed.last_addrs.is_empty(), "expected beacon to populate last_addrs");

    let msg = a.send_text_message(&peer_b.node_id, "hi via beacon", None).await.unwrap();
    let delivered = tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            if let Ok(InboxEvent::MessageDelivered { message_id, .. }) = rx_a.recv().await {
                if message_id == msg.id {
                    return true;
                }
            }
        }
    })
    .await
    .expect("beacon-discovered peer did not acknowledge message");
    assert!(delivered);

    let received = tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            if let Ok(InboxEvent::MessageReceived { message_id, .. }) = rx_b.recv().await {
                if message_id == msg.id {
                    return true;
                }
            }
        }
    })
    .await
    .expect("B did not receive message");
    assert!(received);

    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

async fn sqlx_clear_addrs(svc: &InboxService, peer_id: &str) {
    // Wait: peers table exposes last_addrs_json via Db pool; clear directly for zero-cache simulation.
    sqlx::query("UPDATE peers SET last_addrs_json = '[]' WHERE node_id = ?")
        .bind(peer_id)
        .execute(svc.db().pool())
        .await
        .unwrap();
}

#[tokio::test]
async fn one_sided_trust_emits_repair_event_and_recovers() {
    let tmp = tempfile::tempdir().unwrap();
    let a = InboxService::start_with_file_key(
        base_cfg(tmp.path(), "t-a", None, None),
        &tmp.path().join("t-a.key"),
    )
    .await
    .unwrap();
    let b = InboxService::start_with_file_key(
        base_cfg(tmp.path(), "t-b", None, None),
        &tmp.path().join("t-b.key"),
    )
    .await
    .unwrap();

    // Legit pairing first, then simulate B wiping/unpairing A (exact real-world bug!).
    let (_, ticket) = b.create_pairing_ticket().unwrap();
    let (peer_b, _) = a.pair_with_ticket(&ticket).await.unwrap();
    b.db().unpair_peer(&a.node_id().to_string()).await.unwrap();

    // 1. Background text send must emit InboxEvent::PeerNeedsRepair on A.
    let mut rx_a = a.subscribe();
    let _msg = a.send_text_message(&peer_b.node_id, "should trigger repair", None).await.unwrap();

    let got_repair = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(InboxEvent::PeerNeedsRepair { peer_id, .. }) = rx_a.recv().await {
                if peer_id == peer_b.node_id {
                    return true;
                }
            }
        }
    })
    .await
    .expect("A did not emit PeerNeedsRepair when B rejected untrusted message");
    assert!(got_repair);

    // 2. offer_android_update must explicitly return Err(InboxError::PeerNeedsRepair(_)).
    let fake_apk = tmp.path().join("upd.apk");
    fs::write(&fake_apk, vec![0x42u8; 4096]).unwrap();
    let offer_res = a
        .offer_android_update(&peer_b.node_id, &fake_apk, "1.0.0", 1007, "arm64-v8a")
        .await;
    assert!(
        matches!(offer_res, Err(InboxError::PeerNeedsRepair(_))),
        "expected PeerNeedsRepair, got {offer_res:?}"
    );

    // 3. Re-pairing restores two-way delivery cleanly.
    let (_, ticket2) = b.create_pairing_ticket().unwrap();
    let _ = a.pair_with_ticket(&ticket2).await.unwrap();
    let msg2 = a.send_text_message(&peer_b.node_id, "back online!", None).await.unwrap();
    let delivered = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(InboxEvent::MessageDelivered { message_id, .. }) = rx_a.recv().await {
                if message_id == msg2.id {
                    return true;
                }
            }
        }
    })
    .await
    .expect("delivery did not recover after re-pair");
    assert!(delivered);

    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn offline_queue_flushes_fifo_on_reconnect() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "local_inbox_core=debug,iroh=warn,noq_proto=debug".into()),
        )
        .with_test_writer()
        .try_init();
    let tmp = tempfile::tempdir().unwrap();
    let fixed_b_port = free_udp_port();
    let a = InboxService::start_with_file_key(
        base_cfg(tmp.path(), "q-a", None, None),
        &tmp.path().join("q-a.key"),
    )
    .await
    .unwrap();
    let mut cfg_b1 = base_cfg(tmp.path(), "q-b", None, None);
    cfg_b1.listen_port = fixed_b_port;
    let key_b = tmp.path().join("q-b.key");
    let b1 = InboxService::start_with_file_key(cfg_b1.clone(), &key_b).await.unwrap();

    let (_, ticket) = b1.create_pairing_ticket().unwrap();
    let (peer_b, _) = a.pair_with_ticket(&ticket).await.unwrap();
    b1.shutdown().await.unwrap();

    // Queue 5 messages while B is completely offline.
    for i in 1..=5 {
        a.send_text_message(&peer_b.node_id, format!("queued-{i}"), None).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let queued = a.db().list_queued_messages(&peer_b.node_id, 20).await.unwrap();
    assert_eq!(queued.len(), 5, "all 5 messages should remain queued while B is offline");

    // Restart B on the same key & port; retry loop / sync must flush all 5 in FIFO order.
    let b2 = InboxService::start_with_file_key(cfg_b1, &key_b).await.unwrap();
    let b2_addrs = b2.local_addrs();
    assert!(
        b2_addrs.iter().any(|sa| sa.port() == fixed_b_port),
        "b2 did not rebind fixed_b_port {fixed_b_port}: {b2_addrs:?}"
    );
    let mut rx_a = a.subscribe();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        if a.db().list_queued_messages(&peer_b.node_id, 20).await.unwrap().is_empty() {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            let diag = a.diagnose_peer(&peer_b.node_id).await.ok();
            panic!("queued messages failed to flush after B restarted (b2={b2_addrs:?}, diag={diag:?})");
        }
        let _ = tokio::time::timeout(Duration::from_millis(500), rx_a.recv()).await;
    }

    let got = b2.db().list_messages(&a.node_id().to_string(), None, 20).await.unwrap();
    let bodies: Vec<&str> = got.iter().map(|m| m.body.as_str()).collect();
    assert_eq!(bodies, vec!["queued-1", "queued-2", "queued-3", "queued-4", "queued-5"]);

    a.shutdown().await.unwrap();
    b2.shutdown().await.unwrap();
}

#[tokio::test]
async fn large_100mb_transfer_blake3_and_zero_leak() {
    let tmp = tempfile::tempdir().unwrap();
    let size_mb: u64 = 100;
    let total_bytes = size_mb * 1024 * 1024;
    let src_path = tmp.path().join("big-100mb.bin");

    let mut expected_hasher = blake3::Hasher::new();
    {
        let mut f = File::create(&src_path).unwrap();
        let mut buf = vec![0u8; 1024 * 1024];
        for _ in 0..size_mb {
            rand::rngs::OsRng.fill_bytes(&mut buf);
            expected_hasher.update(&buf);
            f.write_all(&buf).unwrap();
        }
    }
    let expected_hash = expected_hasher.finalize().to_hex().to_string();

    let a = InboxService::start_with_file_key(
        base_cfg(tmp.path(), "big-a", None, None),
        &tmp.path().join("big-a.key"),
    )
    .await
    .unwrap();
    let b = InboxService::start_with_file_key(
        base_cfg(tmp.path(), "big-b", None, None),
        &tmp.path().join("big-b.key"),
    )
    .await
    .unwrap();

    let (_, ticket) = b.create_pairing_ticket().unwrap();
    let (peer_b, _) = a.pair_with_ticket(&ticket).await.unwrap();
    let mut rx_b = b.subscribe();

    a.send_file_message(&peer_b.node_id, &src_path, "100 MiB test").await.unwrap();

    let out_path = tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            match rx_b.recv().await.unwrap() {
                InboxEvent::TransferCompleted { local_path, .. } => return local_path,
                InboxEvent::TransferFailed { error, .. } => panic!("100 MB transfer failed: {error}"),
                _ => continue,
            }
        }
    })
    .await
    .expect("100 MB transfer timed out");

    let mut actual_hasher = blake3::Hasher::new();
    let mut got_bytes = 0u64;
    let mut rf = File::open(&out_path).unwrap();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = rf.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        got_bytes += n as u64;
        actual_hasher.update(&buf[..n]);
    }
    assert_eq!(got_bytes, total_bytes);
    assert_eq!(actual_hasher.finalize().to_hex().to_string(), expected_hash);

    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(a.active_transfer_count(), 0);
    assert_eq!(b.active_transfer_count(), 0);

    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn security_rejection_matrix() {
    // 1. Path traversal filenames must be stripped/rejected safely.
    for bad in ["../../evil.exe", "..\\..\\windows\\system32\\cmd.exe", "foo/bar:baz?.pdf"] {
        if let Ok(clean) = sanitize_file_name(bad) {
            assert!(!clean.contains(".."));
            assert!(!clean.contains('/'));
            assert!(!clean.contains('\\'));
        }
    }

    // 2. Oversized, self-echo, wrong-magic, public-IP, and overflow beacons rejected.
    let k1 = iroh::SecretKey::generate();
    let k2 = iroh::SecretKey::generate();
    let raw = build_signed_beacon(&k1, 42424, now_unix_secs());
    assert!(raw.len() <= MAX_BEACON_BYTES);
    assert!(verify_beacon(&raw, IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), now_unix_secs(), &k2.public()).is_none());
    assert!(verify_beacon(&vec![b'x'; MAX_BEACON_BYTES + 1], IpAddr::V4(Ipv4Addr::LOCALHOST), now_unix_secs(), &k2.public()).is_none());
    assert!(verify_beacon(&raw, IpAddr::V4(Ipv4Addr::LOCALHOST), now_unix_secs(), &k1.public()).is_none());

    // 3. Forged pairing ticket & invalid ABI OTA offer rejected.
    let tmp = tempfile::tempdir().unwrap();
    let a = InboxService::start_with_file_key(
        base_cfg(tmp.path(), "sec-a", None, None),
        &tmp.path().join("sec-a.key"),
    )
    .await
    .unwrap();
    let b = InboxService::start_with_file_key(
        base_cfg(tmp.path(), "sec-b", None, None),
        &tmp.path().join("sec-b.key"),
    )
    .await
    .unwrap();
    let forged = PairingTicket::create(b.node_id(), "Fake", "windows", b.local_addrs())
        .encode()
        .unwrap();
    assert!(a.pair_with_ticket(&forged).await.is_err());

    let fake_apk = tmp.path().join("bad.apk");
    fs::write(&fake_apk, vec![0x01u8; 1024]).unwrap();
    assert!(a.offer_android_update(&b.node_id().to_string(), &fake_apk, "1.0.0", 0, "arm64-v8a").await.is_err());
    assert!(a.offer_android_update(&b.node_id().to_string(), &fake_apk, "1.0.0", 1007, "mips").await.is_err());

    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn sync_flushes_queued_and_returns_counts_with_deleted_seq_gap() {
    let tmp = tempfile::tempdir().unwrap();
    let a = InboxService::start_with_file_key(
        base_cfg(tmp.path(), "sync-a", None, None),
        &tmp.path().join("sync-a.key"),
    )
    .await
    .unwrap();
    let b_cfg = base_cfg(tmp.path(), "sync-b", None, None);
    let b_key = tmp.path().join("sync-b.key");
    let b = InboxService::start_with_file_key(b_cfg.clone(), &b_key)
        .await
        .unwrap();

    let (_, ticket) = b.create_pairing_ticket().unwrap();
    let (peer_b, _) = a.pair_with_ticket(&ticket).await.unwrap();
    let a_id = a.node_id().to_string();

    // Stop B so messages sent by A stay queued.
    b.shutdown().await.unwrap();

    let m1 = a.send_text_message(&peer_b.node_id, "deleted before sync", None).await.unwrap();
    let m2 = a.send_text_message(&peer_b.node_id, "survives gap", None).await.unwrap();
    assert_eq!(m1.seq, 1);
    assert_eq!(m2.seq, 2);
    // Delete m1 before B ever sees it; m3 MUST get seq=3 (never reuse seq=1 or 2).
    a.delete_message(&m1.id).await.unwrap();
    let m3 = a.send_text_message(&peer_b.node_id, "after delete", None).await.unwrap();
    assert_eq!(m3.seq, 3);

    // Restart B on its persisted identity and DB, then let A sync.
    let b2 = InboxService::start_with_file_key(b_cfg, &b_key)
        .await
        .unwrap();
    let b_addrs = b2.local_addrs();
    a.update_peer_addr(&peer_b.node_id, b_addrs[0]).await.ok();

    let got_on_b = b2.db().list_messages(&a_id, None, 20).await.unwrap();
    assert!(got_on_b.iter().any(|m| m.id == m2.id));
    assert!(got_on_b.iter().any(|m| m.id == m3.id));
    // Sync from B to A to confirm B advances past deleted seq=1 after clean EOF CursorSyncRequest.
    let _ = b2.sync_with_peer(&a_id).await.unwrap();
    assert_eq!(b2.db().get_peer(&a_id).await.unwrap().unwrap().last_sync_seq, 3);

    // Stage a queued message on A via raw DB insert and verify sync_with_peer flushes and reports sent=1.
    let mut queued = local_inbox_core::db::messages::MessageRecord {
        id: "manual-q-1".into(),
        peer_id: peer_b.node_id.clone(),
        sender_id: a_id.clone(),
        seq: 0,
        kind: "text".into(),
        body: "manual flush test".into(),
        reply_to_id: None,
        extracted_urls: vec![],
        created_at: chrono::Utc::now().timestamp_millis(),
        delivery_state: "queued".into(),
        attachments: vec![],
    };
    a.db().insert_outgoing_message(&mut queued).await.unwrap();
    assert_eq!(queued.seq, 4);
    let res = a.sync_with_peer(&peer_b.node_id).await.unwrap();
    assert_eq!(res.sent, 1);

    a.shutdown().await.unwrap();
    b2.shutdown().await.unwrap();
}

#[tokio::test]
async fn blob_access_cache_hit_rejected_after_out_of_band_unpair() {
    let tmp = tempfile::tempdir().unwrap();
    let a = InboxService::start_with_file_key(
        base_cfg(tmp.path(), "oob-a", None, None),
        &tmp.path().join("oob-a.key"),
    )
    .await
    .unwrap();
    let mut b_cfg = base_cfg(tmp.path(), "oob-b", None, None);
    b_cfg.auto_accept_paired = false;
    let b = InboxService::start_with_file_key(
        b_cfg,
        &tmp.path().join("oob-b.key"),
    )
    .await
    .unwrap();

    let (_, ticket) = b.create_pairing_ticket().unwrap();
    let (peer_b, _) = a.pair_with_ticket(&ticket).await.unwrap();
    let a_id = a.node_id().to_string();

    let secret_file = tmp.path().join("secret-oob.bin");
    std::fs::write(&secret_file, vec![0x5Au8; 64 * 1024]).unwrap();

    // A sends file to B, populating A's in-memory blob_access cache.
    let msg = a.send_file_message(&peer_b.node_id, &secret_file, "oob").await.unwrap();
    let att = msg.attachments[0].clone();

    // Wait for B to receive the message metadata so B tries to pull the blob.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let msgs = b.db().list_messages(&a_id, None, 10).await.unwrap();
        if msgs.iter().any(|m| m.id == msg.id) {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "B never received file metadata");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Simulate out-of-band unpair directly in A's SQLite WITHOUT calling revoke_peer().
    a.db().unpair_peer(&peer_b.node_id).await.unwrap();
    assert!(!a.db().is_peer_trusted(&peer_b.node_id).await.unwrap());

    // B attempts a real QUIC iroh-blobs Get download; AuthorizedBlobsHandler::accept MUST reject.
    let dl_res = b.download_attachment(&a_id, &att).await;
    assert!(
        dl_res.is_err(),
        "expected untrusted peer download to be rejected even with warm blob_access cache, got {dl_res:?}"
    );

    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}
