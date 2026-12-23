use anyhow::Result;
use clap::{Parser, Subcommand};
use local_inbox_core::config::{CongestionMode, CoreConfig};
use local_inbox_core::transfer::service::InboxService;
use rand::RngCore;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Parser)]
#[command(name = "bench-cli", about = "LocalInbox headless test & benchmark tool")]
struct Cli {
    #[command(subcommand)]
    cmd: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run a local 2-node pure-offline loopback benchmark (no relays, no internet).
    Loopback {
        /// File size in MiB to generate and transfer.
        #[arg(long, default_value_t = 100)]
        size_mb: u64,
        /// Number of repeated runs.
        #[arg(long, default_value_t = 3)]
        runs: usize,
        /// QUIC congestion controller (`bbr3` or `cubic`).
        #[arg(long, default_value = "bbr3")]
        mode: String,
    },
    /// Start a headless listener node and print its 1-time pairing ticket.
    Listen {
        #[arg(long, default_value = "Desktop-Node")]
        name: String,
        #[arg(long)]
        data_dir: PathBuf,
        #[arg(long)]
        download_dir: PathBuf,
        #[arg(long, default_value = "bbr3")]
        mode: String,
    },
}

fn parse_mode(s: &str) -> CongestionMode {
    if s.eq_ignore_ascii_case("cubic") {
        CongestionMode::Cubic
    } else {
        CongestionMode::Bbr3
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter("info")
        .init();

    let cli = Cli::parse();
    match cli.cmd {
        Commands::Loopback { size_mb, runs, mode } => {
            run_loopback(size_mb, runs, parse_mode(&mode)).await?;
        }
        Commands::Listen {
            name,
            data_dir,
            download_dir,
            mode,
        } => {
            let mut cfg = CoreConfig::default_for(name);
            cfg.data_dir = data_dir;
            cfg.download_dir = download_dir;
            cfg.congestion_mode = parse_mode(&mode);
            let key_path = cfg.key_fallback_path();
            let svc = InboxService::start_with_file_key(cfg, &key_path).await?;
            let (_, encoded) = svc.create_pairing_ticket()?;
            println!("Node ID: {}", svc.node_id());
            println!("Pairing Ticket:\n{encoded}");
            println!("Listening (strictly offline, RelayMode::Disabled). Press Ctrl+C to stop.");
            tokio::signal::ctrl_c().await?;
            svc.shutdown().await?;
        }
    }
    Ok(())
}

async fn run_loopback(size_mb: u64, runs: usize, mode: CongestionMode) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let total_bytes = size_mb * 1024 * 1024;

    let mut cfg_a = CoreConfig::default_for("Sender");
    cfg_a.data_dir = tmp.path().join("sender-data");
    cfg_a.download_dir = tmp.path().join("sender-dl");
    cfg_a.congestion_mode = mode;
    cfg_a.enable_mdns = false;

    let mut cfg_b = CoreConfig::default_for("Receiver");
    cfg_b.data_dir = tmp.path().join("recv-data");
    cfg_b.download_dir = tmp.path().join("recv-dl");
    cfg_b.congestion_mode = mode;
    cfg_b.enable_mdns = false;
    cfg_b.auto_accept_paired = true;

    let sender = InboxService::start_with_file_key(cfg_a, &tmp.path().join("sender.key")).await?;
    let receiver = InboxService::start_with_file_key(cfg_b, &tmp.path().join("recv.key")).await?;

    let (_, ticket) = receiver.create_pairing_ticket()?;
    let (peer_on_sender, sas) = sender.pair_with_ticket(&ticket).await?;
    println!("Paired loopback nodes! SAS={sas}");

    // Test instant text + URL + FTS5 search
    let msg = sender
        .send_text_message(
            &peer_on_sender.node_id,
            "Check https://example.com/demo for notes",
            None,
        )
        .await?;
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    let hits = receiver.db().search_messages("example", 10).await?;
    println!("Text sync OK (id={}), FTS5 hits={}", msg.id, hits.len());

    let mut rx = receiver.subscribe();
    let mut speeds_mbs = Vec::new();
    for run in 1..=runs {
        // Generate UNIQUE random payload per run so runs 2..N never hit BLAKE3 dedup cache!
        let src_file = tmp.path().join(format!("payload-{size_mb}mb-run{run}.bin"));
        let mut expected_hasher = blake3::Hasher::new();
        {
            let mut f = File::create(&src_file)?;
            let mut chunk = vec![0u8; 1024 * 1024];
            for _ in 0..size_mb {
                rand::rngs::OsRng.fill_bytes(&mut chunk);
                expected_hasher.update(&chunk);
                f.write_all(&chunk)?;
            }
        }
        let expected_hash = expected_hasher.finalize().to_hex().to_string();

        let t0 = Instant::now();
        sender
            .send_file_message(&peer_on_sender.node_id, &src_file, "benchmark file")
            .await?;

        // Wait for live auto_accept_paired download completion (tests real production path!)
        let out_path = tokio::time::timeout(std::time::Duration::from_secs(120), async {
            loop {
                match rx.recv().await? {
                    local_inbox_core::transfer::progress::InboxEvent::TransferCompleted {
                        local_path,
                        ..
                    } => return Ok::<String, anyhow::Error>(local_path),
                    local_inbox_core::transfer::progress::InboxEvent::TransferFailed {
                        error,
                        ..
                    } => anyhow::bail!("transfer failed: {error}"),
                    _ => continue,
                }
            }
        })
        .await??;

        let elapsed = t0.elapsed().as_secs_f64();

        // Verify byte length and BLAKE3 integrity of received file
        let mut actual_hasher = blake3::Hasher::new();
        let mut got_bytes = 0u64;
        {
            use std::io::Read;
            let mut rf = File::open(&out_path)?;
            let mut buf = vec![0u8; 1024 * 1024];
            loop {
                let n = rf.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                got_bytes += n as u64;
                actual_hasher.update(&buf[..n]);
            }
        }
        anyhow::ensure!(
            got_bytes == total_bytes,
            "size mismatch: got {got_bytes}, expected {total_bytes}"
        );
        let actual_hash = actual_hasher.finalize().to_hex().to_string();
        anyhow::ensure!(
            actual_hash == expected_hash,
            "BLAKE3 mismatch: got {actual_hash}, expected {expected_hash}"
        );

        let mb_per_s = (total_bytes as f64 / (1024.0 * 1024.0)) / elapsed;
        speeds_mbs.push(mb_per_s);
        println!(
            "Run {run}/{runs} [{mode:?}] VERIFIED: {size_mb} MiB in {elapsed:.2}s ({mb_per_s:.2} MiB/s) -> {out_path}"
        );
    }

    speeds_mbs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = speeds_mbs[speeds_mbs.len() / 2];
    println!("MEDIAN COLD [{mode:?}]: {median:.2} MiB/s ({:.2} Mbps)", median * 8.388608);

    sender.shutdown().await?;
    receiver.shutdown().await?;
    Ok(())
}
