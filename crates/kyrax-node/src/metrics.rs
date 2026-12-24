//! # kyrax-node::metrics
//!
//! Lightweight node observability metrics formatted for Prometheus text scraping.
//! Explicitly marks `kyrax_is_live_network` and `kyrax_consensus_status` so dashboards
//! never confuse local devnet prototypes with live Mainnet data.

use kyrax_consensus::CONSENSUS_MATURITY_STATUS;
use kyrax_types::{BlockHeight, Round};
use serde::{Deserialize, Serialize};

/// Snapshot of runtime consensus, persistence, and peer-sync telemetry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeMetrics {
    pub block_height: BlockHeight,
    pub finalized_height: BlockHeight,
    pub current_round: Round,
    pub view_changes: u64,
    pub connected_peers: u64,
    pub buffered_future_votes: u64,
    pub watermark_height: BlockHeight,
    pub watermark_round: Round,
    pub is_live_network: bool,
    pub consensus_status: String,
}

impl NodeMetrics {
    pub fn initial(watermark_height: BlockHeight, watermark_round: Round) -> Self {
        Self {
            block_height: 0,
            finalized_height: 0,
            current_round: 0,
            view_changes: 0,
            connected_peers: 0,
            buffered_future_votes: 0,
            watermark_height,
            watermark_round,
            is_live_network: false,
            consensus_status: CONSENSUS_MATURITY_STATUS.to_string(),
        }
    }

    /// Renders metrics in standard Prometheus exposition text format (0.0.4).
    pub fn render_prometheus(&self) -> String {
        let live_flag = u8::from(self.is_live_network);
        format!(
            "# HELP kyrax_block_height Latest observed block height.\n\
             # TYPE kyrax_block_height gauge\n\
             kyrax_block_height {}\n\
             # HELP kyrax_finalized_height Latest finalized block height.\n\
             # TYPE kyrax_finalized_height gauge\n\
             kyrax_finalized_height {}\n\
             # HELP kyrax_current_round Active consensus round.\n\
             # TYPE kyrax_current_round gauge\n\
             kyrax_current_round {}\n\
             # HELP kyrax_view_changes_total Total view changes observed.\n\
             # TYPE kyrax_view_changes_total counter\n\
             kyrax_view_changes_total {}\n\
             # HELP kyrax_connected_peers Authenticated Noise TCP peer count.\n\
             # TYPE kyrax_connected_peers gauge\n\
             kyrax_connected_peers {}\n\
             # HELP kyrax_buffered_future_votes Verified future consensus votes buffered.\n\
             # TYPE kyrax_buffered_future_votes gauge\n\
             kyrax_buffered_future_votes {}\n\
             # HELP kyrax_watermark_height Persisted validator signing watermark height.\n\
             # TYPE kyrax_watermark_height gauge\n\
             kyrax_watermark_height {}\n\
             # HELP kyrax_watermark_round Persisted validator signing watermark round.\n\
             # TYPE kyrax_watermark_round gauge\n\
             kyrax_watermark_round {}\n\
             # HELP kyrax_is_live_network 1 only if connected to a live multi-host network.\n\
             # TYPE kyrax_is_live_network gauge\n\
             kyrax_is_live_network {}\n\
             # HELP kyrax_consensus_info Consensus maturity status label.\n\
             # TYPE kyrax_consensus_info gauge\n\
             kyrax_consensus_info{{status=\"{}\"}} 1\n",
            self.block_height,
            self.finalized_height,
            self.current_round,
            self.view_changes,
            self.connected_peers,
            self.buffered_future_votes,
            self.watermark_height,
            self.watermark_round,
            live_flag,
            self.consensus_status,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_prometheus_metrics_with_prototype_status() {
        let mut m = NodeMetrics::initial(10, 2);
        m.block_height = 12;
        m.finalized_height = 11;
        m.current_round = 1;
        m.view_changes = 3;
        m.connected_peers = 3;
        m.buffered_future_votes = 4;

        let out = m.render_prometheus();
        assert!(out.contains("kyrax_block_height 12"));
        assert!(out.contains("kyrax_finalized_height 11"));
        assert!(out.contains("kyrax_current_round 1"));
        assert!(out.contains("kyrax_view_changes_total 3"));
        assert!(out.contains("kyrax_connected_peers 3"));
        assert!(out.contains("kyrax_buffered_future_votes 4"));
        assert!(out.contains("kyrax_watermark_height 10"));
        assert!(out.contains("kyrax_watermark_round 2"));
        assert!(out.contains("kyrax_is_live_network 0"));
        assert!(out.contains("RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE"));
    }
}
