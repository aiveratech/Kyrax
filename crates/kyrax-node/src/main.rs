use kyrax_node::{bootstrap_node, NodeConfig, ValidatorRunMode};
use std::path::PathBuf;
use tracing::{error, info};

fn main() {
    tracing_subscriber::fmt::init();

    let node_id = std::env::var("KYRAX_NODE_ID").unwrap_or_else(|_| "kyrax-dev-node-1".to_string());
    let mut config = NodeConfig::local_devnet_default(node_id)
        .expect("default local devnet configuration must be valid");

    if let Ok(dir) = std::env::var("KYRAX_DATA_DIR") {
        config.data_dir = Some(PathBuf::from(dir));
    }
    if let Ok(mode) = std::env::var("KYRAX_VALIDATOR_MODE") {
        match mode.as_str() {
            "dev-ephemeral" => config.validator_mode = ValidatorRunMode::DevEphemeral,
            "persistent-devnet" => config.validator_mode = ValidatorRunMode::PersistentDevnet,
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
    info!(
        node_id = %config.node_id,
        chain_id = %config.chain_id.as_str(),
        validator_address = %validator.address(),
        validator_mode = ?config.validator_mode,
        watermark_height = wm.last_height,
        watermark_round = wm.last_round,
        consensus_status = %config.consensus_status(),
        "KYRAX node initialized with AtomicFileStorage watermark recovery (no live P2P or Mainnet economic value)."
    );
}
