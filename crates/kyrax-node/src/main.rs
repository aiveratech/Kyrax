use kyrax_node::NodeConfig;
use kyrax_storage::InMemoryStorage;
use kyrax_validator::ValidatorNode;
use tracing::info;

fn main() {
    tracing_subscriber::fmt::init();

    let node_id = std::env::var("KYRAX_NODE_ID").unwrap_or_else(|_| "kyrax-dev-node-1".to_string());
    let config = NodeConfig::local_devnet_default(node_id)
        .expect("default local devnet configuration must be valid");

    let _storage = InMemoryStorage::default();
    let validator = ValidatorNode::new_ephemeral(config.chain_id.clone());

    info!(
        node_id = %config.node_id,
        chain_id = %config.chain_id.as_str(),
        validator_address = %validator.address(),
        consensus_status = %config.consensus_status(),
        "KYRAX Phase 1 Foundation node initialized (no live P2P or Mainnet economic value)."
    );
}
