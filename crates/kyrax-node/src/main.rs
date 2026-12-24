use kyrax_node::{
    bootstrap_node, NodeConfig, NodeMetrics, ValidatorRunMode, DEFAULT_VALIDATOR_KEY_FILE,
};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use tracing::{error, info, Level};

fn parse_tracing_level(level: &str) -> Level {
    match level {
        "trace" => Level::TRACE,
        "debug" => Level::DEBUG,
        "warn" => Level::WARN,
        "error" => Level::ERROR,
        _ => Level::INFO,
    }
}

fn serve_metrics_http(bind: &str, payload: &str) -> std::io::Result<()> {
    let listener = TcpListener::bind(bind)?;
    info!(metrics_bind = %bind, "Serving read-only Prometheus /metrics endpoint.");
    for stream in listener.incoming().flatten() {
        let mut s = stream;
        let mut req_buf = [0u8; 512];
        let _ = s.read(&mut req_buf);
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; version=0.0.4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            payload.len(),
            payload
        );
        let _ = s.write_all(resp.as_bytes());
        let _ = s.flush();
    }
    Ok(())
}

fn main() {
    let node_id = std::env::var("KYRAX_NODE_ID").unwrap_or_else(|_| "kyrax-dev-node-1".to_string());
    let mut config = NodeConfig::local_devnet_default(node_id)
        .expect("default local devnet configuration must be valid");

    let env_network = std::env::var("KYRAX_NETWORK").ok();
    let env_chain_id = std::env::var("KYRAX_CHAIN_ID").ok();
    let env_p2p_bind = std::env::var("KYRAX_P2P_BIND").ok();
    let env_rpc_bind = std::env::var("KYRAX_RPC_BIND").ok();
    let env_log_level = std::env::var("KYRAX_LOG_LEVEL").ok();
    let env_bootstrap_peers = std::env::var("KYRAX_BOOTSTRAP_PEERS").ok();

    if let Err(err) = config.apply_env_overrides(
        env_network.as_deref(),
        env_chain_id.as_deref(),
        env_p2p_bind.as_deref(),
        env_rpc_bind.as_deref(),
        env_log_level.as_deref(),
        env_bootstrap_peers.as_deref(),
    ) {
        eprintln!(
            "KYRAX config validation failed (fail-closed): {err} [status={}]",
            config.consensus_status()
        );
        std::process::exit(1);
    }

    tracing_subscriber::fmt()
        .with_max_level(parse_tracing_level(&config.log_level))
        .init();

    if let Ok(dir) = std::env::var("KYRAX_DATA_DIR") {
        config.data_dir = Some(PathBuf::from(dir));
    }
    if let Ok(key_file) = std::env::var("KYRAX_KEY_FILE") {
        config.key_file = Some(PathBuf::from(key_file));
    }
    if let Ok(metrics_bind) = std::env::var("KYRAX_METRICS_BIND") {
        config.metrics_bind = Some(metrics_bind);
    }
    if let Ok(mode) = std::env::var("KYRAX_VALIDATOR_MODE") {
        match mode.as_str() {
            "dev-ephemeral" => config.validator_mode = ValidatorRunMode::DevEphemeral,
            "persistent-devnet" => {
                config.validator_mode = ValidatorRunMode::PersistentDevnet;
                if config.key_file.is_none() {
                    if let Some(dir) = &config.data_dir {
                        config.key_file = Some(dir.join(DEFAULT_VALIDATOR_KEY_FILE));
                    }
                }
            }
            "production" | "mainnet" => {
                config.validator_mode = ValidatorRunMode::ProductionValidator;
                config.simulated_mode = false;
            }
            other => {
                error!(mode = %other, "Unknown KYRAX_VALIDATOR_MODE; refusing to start.");
                std::process::exit(1);
            }
        }
    }

    let (_store, validator) = match bootstrap_node(&config, None) {
        Ok(components) => components,
        Err(err) => {
            error!(
                error = %err,
                consensus_status = %config.consensus_status(),
                "KYRAX node startup refused (fail-closed)."
            );
            std::process::exit(1);
        }
    };

    let wm = validator.watermark();
    let metrics = NodeMetrics::initial(wm.last_height, wm.last_round);
    let prom_snapshot = metrics.render_prometheus();

    info!(
        node_id = %config.node_id,
        network = %config.network,
        chain_id = %config.chain_id.as_str(),
        p2p_bind = %config.p2p_bind,
        rpc_bind = %config.rpc_bind,
        log_level = %config.log_level,
        bootstrap_peer_count = config.bootstrap_peers.len(),
        validator_address = %validator.address(),
        validator_mode = ?config.validator_mode,
        key_backend = ?validator.key_backend_kind(),
        watermark_height = wm.last_height,
        watermark_round = wm.last_round,
        consensus_status = %config.consensus_status(),
        is_live_network = metrics.is_live_network,
        "KYRAX node initialized with AtomicFileStorage watermark recovery (no live WAN P2P or Mainnet economic value)."
    );

    if std::env::var("KYRAX_SERVE_METRICS").as_deref() == Ok("1") {
        if let Some(bind) = &config.metrics_bind {
            if let Err(err) = serve_metrics_http(bind, &prom_snapshot) {
                error!(error = %err, metrics_bind = %bind, "Metrics HTTP server stopped.");
                std::process::exit(1);
            }
        }
    }
}
