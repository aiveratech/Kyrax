export type DataSourceMode = 'LIVE_LOCAL_DEVNET' | 'SIMULATED' | 'DISCONNECTED';

export interface ApiEnvelope<T> {
  apiVersion: 'v1';
  dataSource: DataSourceMode;
  isLiveBlockchain: false;
  disclaimer: string;
  timestamp: string;
  data: T;
}

export interface NetworkOverview {
  chainId: string;
  phase: string;
  consensusStatus: string;
  blockHeight: number;
  targetBlockTimeMs: number | null;
  targetBlockTimeSource?: string;
  genesisHash?: string | null;
  activeValidators: number;
  totalValidators: number;
  networkHealthLabel: string;
  networkMode?: string;
  connectionState?: 'CONNECTED_LOCAL_DEVNET' | 'DISCONNECTED' | 'SIMULATED_NO_LIVE_NODE';
  peerCountSimulated: number;
  pendingTransactions: number;
  finalizedHeight: number;
  rustToolchainNote: string;
}

export interface SimulatedBlock {
  height: number;
  round: number;
  hash: string;
  parentHash: string;
  transactionsRoot: string | null;
  stateRoot: string | null;
  proposerAddress: string;
  proposerLabel: string;
  timestamp: string | null;
  txCount: number;
  finalityStatus: 'Finalized (Live Devnet)' | 'Finalized (Simulated)' | 'PreCommit (Simulated)';
  sizeBytes: number;
}

export interface SimulatedTransaction {
  hash: string;
  blockHeight: number;
  timestamp: string;
  sender: string;
  recipient: string;
  amountBaseUnits: number;
  feeUnits: number;
  nonce: number;
  status: 'Confirmed (Simulated)' | 'Rejected (Simulated)';
  memo: string;
}

export interface SimulatedValidator {
  id: string;
  label: string;
  address: string;
  votingPower: number;
  sharePercent: number;
  status: 'Active (Live Devnet)' | 'Active (Simulated)' | 'Standby (Simulated)' | 'Offline Test';
  uptimePercent: number | null;
  proposedBlocks: number | null;
  regionLabel: string;
  softwareVersion: string;
}

export interface SimulatedAccount {
  address: string;
  balanceBaseUnits: number;
  nonce: number;
  roleLabel: string;
  transactionCount: number;
  transactions: SimulatedTransaction[];
}

export type ConsensusScenarioId =
  | 'normal'
  | 'validator_loss'
  | 'network_delay'
  | 'network_partition'
  | 'byzantine'
  | 'double_spend'
  | 'sybil'
  | 'eclipse'
  | 'replay'
  | 'invalid_block'
  | 'conflicting_proposals';

export interface ConsensusSimulationResult {
  scenarioId: ConsensusScenarioId;
  title: string;
  totalValidators: number;
  activeValidators: number;
  faultyOrOffline: number;
  quorumThreshold: number;
  votesCollected: number;
  safetyPreserved: boolean;
  livenessPreserved: boolean;
  finalityAchieved: boolean;
  outcomeSummary: string;
  mitigationMechanism: string;
  rounds: Array<{
    round: number;
    phase: string;
    proposer: string;
    detail: string;
    status: 'OK' | 'WARN' | 'BLOCKED';
  }>;
}

export interface CrateModuleInfo {
  name: string;
  layer: string;
  maturity: string;
  summary: string;
  dependencies: string[];
  interfaces: string[];
  tests: string[];
  sourcePreview: string;
}
