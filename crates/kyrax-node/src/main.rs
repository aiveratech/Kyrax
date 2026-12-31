use kyrax_node::{
    daemon::{init_node_identity, run_node_daemon},
    NodeConfig, ValidatorRunMode, DEFAULT_VALIDATOR_KEY_FILE,
};
use std::path::PathBuf;
use tracing::{error, Level};

fn parse_tracing_level(level: &str) -> Level {
    match level {
        "trace" => Level::TRACE,
        "debug" => Level::DEBUG,
        "warn" => Level::WARN,
        "error" => Level::ERROR,
        _ => Level::INFO,
    }
}

fn main() {
    let init_keys_only = std::env::args().any(|arg| arg == "--init-keys-only");

    let node_id = std::env::var("KYRAX_NODE_ID").unwrap_or_else(|_| "kyrax-dev-node-1".to_string());
    let mut config = match NodeConfig::local_devnet_default(node_id) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("Default local devnet configuration failed: {err}");
            std::process::exit(1);
        }
    };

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

    if !init_keys_only {
        tracing_subscriber::fmt()
            .with_writer(std::io::stderr)
            .with_max_level(parse_tracing_level(&config.log_level))
            .init();
    }

    if let Ok(dir) = std::env::var("KYRAX_DATA_DIR") {
        if dir.trim().is_empty() {
            eprintln!("Invalid KYRAX_DATA_DIR: path must not be empty");
            std::process::exit(1);
        }
        config.data_dir = Some(PathBuf::from(dir));
    }
    if let Ok(key_file) = std::env::var("KYRAX_KEY_FILE") {
        if key_file.trim().is_empty() {
            eprintln!("Invalid KYRAX_KEY_FILE: path must not be empty");
            std::process::exit(1);
        }
        config.key_file = Some(PathBuf::from(key_file));
    }
    if let Ok(metrics_bind) = std::env::var("KYRAX_METRICS_BIND") {
        let trimmed = metrics_bind.trim();
        if trimmed.parse::<std::net::SocketAddr>().is_err() {
            eprintln!("Invalid KYRAX_METRICS_BIND='{metrics_bind}'; expected ip:port");
            std::process::exit(1);
        }
        config.metrics_bind = Some(trimmed.to_string());
    }
    if let Ok(adv_addr) = std::env::var("KYRAX_P2P_ADVERTISE_ADDR") {
        let trimmed = adv_addr.trim();
        if !trimmed.is_empty() {
            if !kyrax_node::is_valid_peer_addr(trimmed) {
                eprintln!(
                    "Invalid KYRAX_P2P_ADVERTISE_ADDR='{adv_addr}'; expected dialable host:port"
                );
                std::process::exit(1);
            }
            config.p2p_advertise_addr = Some(trimmed.to_string());
        }
    }
    if let Ok(genesis_file) = std::env::var("KYRAX_GENESIS_FILE") {
        if !genesis_file.trim().is_empty() {
            config.genesis_file = Some(PathBuf::from(genesis_file));
        }
    }
    if let Ok(max_h) = std::env::var("KYRAX_MAX_HEIGHT") {
        match max_h.trim().parse::<u64>() {
            Ok(v) if v > 0 => config.max_height = Some(v),
            _ => {
                eprintln!("Invalid KYRAX_MAX_HEIGHT='{max_h}'; expected positive integer");
                std::process::exit(1);
            }
        }
    }
    if let Ok(interval) = std::env::var("KYRAX_BLOCK_INTERVAL_MS") {
        match interval.trim().parse::<u64>() {
            Ok(v) if v >= 10 => config.block_interval_ms = v,
            _ => {
                eprintln!("Invalid KYRAX_BLOCK_INTERVAL_MS='{interval}'; expected >= 10");
                std::process::exit(1);
            }
        }
    }
    if let Ok(timeout) = std::env::var("KYRAX_ROUND_TIMEOUT_MS") {
        match timeout.trim().parse::<u64>() {
            Ok(v) if v >= 200 => config.round_timeout_ms = v,
            _ => {
                eprintln!("Invalid KYRAX_ROUND_TIMEOUT_MS='{timeout}'; expected >= 200");
                std::process::exit(1);
            }
        }
    }

    if let Ok(mode) = std::env::var("KYRAX_VALIDATOR_MODE") {
        match mode.trim().to_ascii_lowercase().as_str() {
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
                eprintln!("Unknown KYRAX_VALIDATOR_MODE='{other}'; refusing to start.");
                std::process::exit(1);
            }
        }
    }

    if init_keys_only {
        match init_node_identity(&config) {
            Ok(summary) => match serde_json::to_string(&summary) {
                Ok(json) => {
                    println!("{json}");
                    return;
                }
                Err(err) => {
                    eprintln!("NodeIdentitySummary serialization failed: {err}");
                    std::process::exit(1);
                }
            },
            Err(err) => {
                eprintln!(
                    "KYRAX key initialization failed (fail-closed): {err} [status={}]",
                    config.consensus_status()
                );
                std::process::exit(1);
            }
        }
    }

    let serve_metrics = std::env::var("KYRAX_SERVE_METRICS").as_deref() == Ok("1");
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("Tokio runtime initialization failed: {err}");
            std::process::exit(1);
        }
    };

    if let Err(err) = rt.block_on(run_node_daemon(config.clone(), serve_metrics)) {
        error!(
            node_id = %config.node_id,
            p2p_bind = %config.p2p_bind,
            rpc_bind = %config.rpc_bind,
            metrics_bind = ?config.metrics_bind,
            error = %err,
            consensus_status = %config.consensus_status(),
            "KYRAX node daemon exited with error (fail-closed)."
        );
        eprintln!(
            "KYRAX node daemon exited with error (fail-closed) [node_id={} p2p={} rpc={} metrics={:?}]: {err} [status={}]",
            config.node_id,
            config.p2p_bind,
            config.rpc_bind,
            config.metrics_bind,
            config.consensus_status()
        );
        std::process::exit(1);
    }
}
