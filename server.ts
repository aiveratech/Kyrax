import express from 'express';
import type { NextFunction, Request, Response } from 'express';
import crypto from 'crypto';
import fs from 'fs';
import path from 'path';
import { fileURLToPath } from 'url';
import dotenv from 'dotenv';
import type {
  ApiEnvelope,
  ConsensusScenarioId,
  ConsensusSimulationResult,
  DataSourceMode,
  NetworkOverview,
  SimulatedAccount,
  SimulatedBlock,
  SimulatedTransaction,
  SimulatedValidator,
} from './src/types/kyrax.ts';

dotenv.config();

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

const DEFAULT_NODE_RPCS = [
  'http://127.0.0.1:26657',
  'http://127.0.0.1:26667',
  'http://127.0.0.1:26677',
  'http://127.0.0.1:26687',
];

function isLoopbackHostname(hostname: string): boolean {
  const h = hostname.toLowerCase();
  return h === '127.0.0.1' || h === 'localhost' || h === '::1' || h === '[::1]';
}

function parseConfiguredRpcUrls(): string[] {
  const allowRemote =
    process.env.KYRAX_ALLOW_REMOTE_RPC === '1' ||
    process.env.KYRAX_ALLOW_REMOTE_RPC?.toLowerCase() === 'true';
  const raw = process.env.KYRAX_NODE_RPCS;
  if (!raw || !raw.trim()) return DEFAULT_NODE_RPCS;
  const parsed: string[] = [];
  for (const item of raw.split(',')) {
    const trimmed = item.trim().replace(/\/+$/, '');
    try {
      const u = new URL(trimmed);
      if (u.username || u.password) continue;
      if (u.protocol !== 'http:' && u.protocol !== 'https:') continue;
      if (!allowRemote && !isLoopbackHostname(u.hostname)) {
        continue;
      }
      parsed.push(u.origin);
    } catch {
      // Ignore malformed RPC URL entry
    }
  }
  return parsed.length > 0 ? parsed : DEFAULT_NODE_RPCS;
}

const NODE_RPC_URLS = parseConfiguredRpcUrls();

const DISCLAIMER_SIM =
  'SIMULATED: Ayrı simülasyon uç noktası verisidir (/api/v1/simulation/*). Gerçek blockchain verisi değildir ve ekonomik değer taşımaz.';
const DISCLAIMER_DISCONNECTED =
  'DISCONNECTED: Yerel KYRAX Rust node RPC bağlantısı doğrulanmadı; zincir verisi sunulmamaktadır.';
const DISCLAIMER_LIVE_DEVNET =
  'LIVE_LOCAL_DEVNET (RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE): Yerel KYRAX Rust node RPC kümesine bağlı; Mainnet değildir, ekonomik değer taşımaz.';

function envelope<T>(
  data: T,
  dataSource: DataSourceMode = 'SIMULATED',
  disclaimer = dataSource === 'LIVE_LOCAL_DEVNET'
    ? DISCLAIMER_LIVE_DEVNET
    : dataSource === 'DISCONNECTED'
    ? DISCLAIMER_DISCONNECTED
    : DISCLAIMER_SIM
): ApiEnvelope<T> {
  return {
    apiVersion: 'v1',
    dataSource,
    isLiveBlockchain: false,
    disclaimer,
    timestamp: new Date().toISOString(),
    data,
  };
}

interface RustNodeStatus {
  node_id: string;
  network: string;
  chain_id: string;
  consensus_status: string;
  is_live_network: boolean;
  validator_address: string;
  peer_id: string;
  p2p_listen_addr: string;
  rpc_listen_addr: string;
  current_height: number;
  current_round: number;
  finalized_height: number;
  latest_finalized_hash: string | null;
  connected_peers: number;
  connected_peer_ids: string[];
  known_peer_addrs: string[];
  watermark: {
    last_height: number;
    last_round: number;
    last_phase: string | null;
    last_signed_hash: string | null;
  };
  view_changes: number;
  buffered_future_votes: number;
  rejected_stale_messages: number;
  rejected_invalid_messages: number;
  halted?: boolean;
  halted_reason?: string | null;
  target_block_time_ms?: number | null;
  genesis_hash?: string | null;
}

interface RustBlockSummary {
  height: number;
  prev_block_hash?: string;
  round?: number;
  header_round?: number;
  header_proposer?: string;
  block_hash: string;
  voter_count: number;
  voters: string[];
  commit_qc: {
    round: number;
    votes: Array<{ vote: { voter: string } }>;
  };
}

interface RustValidatorEntry {
  id: string;
  address: string;
  voting_power: number;
  active: boolean;
  is_self: boolean;
  consensus_status: string;
}

interface RustPeersResponse {
  node_id: string;
  peer_id: string;
  p2p_listen_addr: string;
  connected_peers: number;
  peers: Array<{ peer_id: string; listen_addr: string | null }>;
  known_peer_addrs: string[];
}

function isVerifiedRustNodeStatus(payload: unknown): payload is RustNodeStatus {
  if (!payload || typeof payload !== 'object') return false;
  const st = payload as Partial<RustNodeStatus>;
  return (
    typeof st.node_id === 'string' &&
    st.node_id.length > 0 &&
    typeof st.chain_id === 'string' &&
    st.chain_id.length > 0 &&
    st.consensus_status === 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE' &&
    st.is_live_network === false &&
    typeof st.finalized_height === 'number' &&
    Number.isFinite(st.finalized_height) &&
    typeof st.current_height === 'number' &&
    Number.isFinite(st.current_height)
  );
}

function resolveTargetBlockTimeMs(liveStatus?: RustNodeStatus): {
  ms: number | null;
  source: string;
} {
  if (
    typeof liveStatus?.target_block_time_ms === 'number' &&
    Number.isFinite(liveStatus.target_block_time_ms) &&
    liveStatus.target_block_time_ms >= 250
  ) {
    return { ms: liveStatus.target_block_time_ms, source: 'live-node-rpc' };
  }

  const candidateFiles = [
    process.env.KYRAX_GENESIS_FILE?.trim(),
    path.resolve(__dirname, '.local-devnet/genesis.json'),
    path.resolve(__dirname, 'devnet/genesis.example.json'),
  ].filter((p): p is string => Boolean(p));

  for (const filePath of candidateFiles) {
    try {
      if (!fs.existsSync(filePath)) continue;
      const parsed = JSON.parse(fs.readFileSync(filePath, 'utf8')) as {
        target_block_time_ms?: unknown;
      };
      if (
        typeof parsed.target_block_time_ms === 'number' &&
        Number.isFinite(parsed.target_block_time_ms) &&
        parsed.target_block_time_ms >= 250
      ) {
        return {
          ms: parsed.target_block_time_ms,
          source: path.relative(__dirname, filePath) || path.basename(filePath),
        };
      }
    } catch {
      // Ignore malformed genesis candidate and try next source
    }
  }

  const envMs = Number(process.env.KYRAX_TARGET_BLOCK_TIME_MS);
  if (Number.isFinite(envMs) && envMs >= 250) {
    return { ms: Math.floor(envMs), source: 'KYRAX_TARGET_BLOCK_TIME_MS' };
  }

  return { ms: null, source: 'unavailable' };
}

function parsePortFromUrl(rawUrl: string, fallbackPort: number): number {
  try {
    const u = new URL(rawUrl);
    if (u.port) {
      const p = Number(u.port);
      if (Number.isInteger(p) && p > 0) return p;
    }
    return u.protocol === 'https:' ? 443 : u.protocol === 'http:' ? 80 : fallbackPort;
  } catch {
    return fallbackPort;
  }
}

function parsePortFromSocketAddr(addr: string, fallbackPort: number): number {
  const idx = addr.lastIndexOf(':');
  if (idx === -1) return fallbackPort;
  const p = Number(addr.slice(idx + 1));
  return Number.isInteger(p) && p > 0 ? p : fallbackPort;
}

async function fetchNodeJson<T>(baseUrl: string, rpcPath: string, timeoutMs = 600): Promise<T | null> {
  try {
    const res = await fetch(`${baseUrl}${rpcPath}`, {
      signal: AbortSignal.timeout(timeoutMs),
    });
    if (!res.ok) return null;
    return (await res.json()) as T;
  } catch {
    return null;
  }
}

async function fetchFirstReachable<T>(rpcPath: string): Promise<{ url: string; payload: T } | null> {
  const results = await Promise.all(
    NODE_RPC_URLS.map(async (url) => ({
      url,
      payload: await fetchNodeJson<T>(url, rpcPath),
    }))
  );
  const hit = results.find((r) => r.payload !== null);
  return hit && hit.payload ? { url: hit.url, payload: hit.payload } : null;
}

async function fetchVerifiedLiveStatus(): Promise<{ url: string; payload: RustNodeStatus } | null> {
  const results = await Promise.all(
    NODE_RPC_URLS.map(async (url) => ({
      url,
      payload: await fetchNodeJson<unknown>(url, '/status'),
    }))
  );
  const hit = results.find((r) => isVerifiedRustNodeStatus(r.payload));
  return hit && isVerifiedRustNodeStatus(hit.payload)
    ? { url: hit.url, payload: hit.payload }
    : null;
}

function mapLiveRustBlock(
  b: RustBlockSummary,
  idx: number,
  arr: RustBlockSummary[]
): SimulatedBlock {
  const nextParent = b.prev_block_hash || arr[idx + 1]?.block_hash || `0x${'0'.repeat(64)}`;
  const proposerAddr = b.header_proposer || b.voters[0] || 'unknown';
  return {
    height: b.height,
    round: b.header_round ?? b.round ?? b.commit_qc?.round ?? 0,
    hash: b.block_hash,
    parentHash: nextParent,
    transactionsRoot: null,
    stateRoot: null,
    proposerAddress: proposerAddr,
    proposerLabel: `QC Voters: ${b.voter_count}`,
    timestamp: null,
    txCount: 0,
    finalityStatus: 'Finalized (Live Devnet)',
    sizeBytes: 512 + b.voter_count * 128,
  };
}

// Deterministic pseudo-hash helper for clearly labeled simulation fixtures (NOT cryptography)
function simHex(seed: string, len = 64): string {
  let h = 2166136261;
  let out = '';
  let counter = 0;
  while (out.length < len) {
    const input = `${seed}:${counter++}`;
    for (let i = 0; i < input.length; i++) {
      h ^= input.charCodeAt(i);
      h = Math.imul(h, 16777619);
    }
    out += (h >>> 0).toString(16).padStart(8, '0');
  }
  return `0x${out.slice(0, len)}`;
}

const VALIDATORS: SimulatedValidator[] = [
  {
    id: 'kyx-val-01',
    label: 'Genesis Research Node 01',
    address: `kyx1_${simHex('val-01', 40).slice(2)}`,
    votingPower: 2500,
    sharePercent: 25.0,
    status: 'Active (Simulated)',
    uptimePercent: 99.94,
    proposedBlocks: 318,
    regionLabel: 'EU-Central (Sim)',
    softwareVersion: 'kyrax-node 0.1.0-alpha',
  },
  {
    id: 'kyx-val-02',
    label: 'Protocol Lab Node 02',
    address: `kyx1_${simHex('val-02', 40).slice(2)}`,
    votingPower: 2200,
    sharePercent: 22.0,
    status: 'Active (Simulated)',
    uptimePercent: 99.82,
    proposedBlocks: 281,
    regionLabel: 'EU-West (Sim)',
    softwareVersion: 'kyrax-node 0.1.0-alpha',
  },
  {
    id: 'kyx-val-03',
    label: 'Consensus Test Node 03',
    address: `kyx1_${simHex('val-03', 40).slice(2)}`,
    votingPower: 1900,
    sharePercent: 19.0,
    status: 'Active (Simulated)',
    uptimePercent: 99.61,
    proposedBlocks: 245,
    regionLabel: 'TR-Istanbul (Sim)',
    softwareVersion: 'kyrax-node 0.1.0-alpha',
  },
  {
    id: 'kyx-val-04',
    label: 'Security Audit Node 04',
    address: `kyx1_${simHex('val-04', 40).slice(2)}`,
    votingPower: 1800,
    sharePercent: 18.0,
    status: 'Active (Simulated)',
    uptimePercent: 99.78,
    proposedBlocks: 229,
    regionLabel: 'US-East (Sim)',
    softwareVersion: 'kyrax-node 0.1.0-alpha',
  },
  {
    id: 'kyx-val-05',
    label: 'Shadow Sync Node 05',
    address: `kyx1_${simHex('val-05', 40).slice(2)}`,
    votingPower: 1600,
    sharePercent: 16.0,
    status: 'Standby (Simulated)',
    uptimePercent: 94.12,
    proposedBlocks: 167,
    regionLabel: 'AP-Northeast (Sim)',
    softwareVersion: 'kyrax-node 0.1.0-alpha',
  },
];

const SIM_ACCOUNTS = [
  `kyx1_${simHex('acct-treasury-sim', 40).slice(2)}`,
  `kyx1_${simHex('acct-dev-alice', 40).slice(2)}`,
  `kyx1_${simHex('acct-dev-bob', 40).slice(2)}`,
  `kyx1_${simHex('acct-faucet-sim', 40).slice(2)}`,
  `kyx1_${simHex('acct-bench-runner', 40).slice(2)}`,
];

const BASE_TIME = Date.parse('2026-12-24T05:20:00Z');
const TOP_HEIGHT = 1240;

const BLOCKS: SimulatedBlock[] = Array.from({ length: 18 }, (_, i) => {
  const height = TOP_HEIGHT - i;
  const val = VALIDATORS[height % 4];
  const txCount = height % 3 === 0 ? 4 : height % 2 === 0 ? 3 : 2;
  return {
    height,
    round: height % 7 === 0 ? 1 : 0,
    hash: simHex(`block-hash-${height}`),
    parentHash: simHex(`block-hash-${height - 1}`),
    transactionsRoot: simHex(`tx-root-${height}`),
    stateRoot: simHex(`state-root-${height}`),
    proposerAddress: val.address,
    proposerLabel: val.label,
    timestamp: new Date(BASE_TIME - i * 2400).toISOString(),
    txCount,
    finalityStatus: i === 0 ? 'PreCommit (Simulated)' : 'Finalized (Simulated)',
    sizeBytes: 1420 + txCount * 384,
  };
});

const TRANSACTIONS: SimulatedTransaction[] = BLOCKS.flatMap((block, bi) =>
  Array.from({ length: block.txCount }, (_, ti) => {
    const sender = SIM_ACCOUNTS[(bi + ti) % SIM_ACCOUNTS.length];
    const recipient = SIM_ACCOUNTS[(bi + ti + 1) % SIM_ACCOUNTS.length];
    const isRejected = bi === 4 && ti === 1;
    return {
      hash: simHex(`tx-${block.height}-${ti}`),
      blockHeight: block.height,
      timestamp: block.timestamp ?? new Date(BASE_TIME - bi * 2400).toISOString(),
      sender,
      recipient,
      amountBaseUnits: ((block.height * 17 + ti * 250) % 4800) + 120,
      feeUnits: 1 + (ti % 4),
      nonce: Math.max(0, 140 - bi * 3 - ti),
      status: isRejected ? 'Rejected (Simulated)' : 'Confirmed (Simulated)',
      memo: isRejected
        ? 'SIM: Invalid nonce replay guard test'
        : `SIM: Devnet transfer payload #${ti + 1}`,
    };
  })
);

const VALID_SCENARIOS = new Set<ConsensusScenarioId>([
  'normal',
  'validator_loss',
  'network_delay',
  'network_partition',
  'byzantine',
  'double_spend',
  'sybil',
  'eclipse',
  'replay',
  'invalid_block',
  'conflicting_proposals',
]);

function runConsensusSimulation(
  scenarioId: ConsensusScenarioId,
  totalValidators: number
): ConsensusSimulationResult {
  const n = Math.max(4, Math.min(25, Number.isFinite(totalValidators) ? Math.floor(totalValidators) : 7));
  const fMax = Math.floor((n - 1) / 3);
  const quorum = Math.floor((2 * n) / 3) + 1;

  const scenarios: Record<ConsensusScenarioId, Omit<ConsensusSimulationResult, 'totalValidators' | 'quorumThreshold'>> = {
    normal: {
      scenarioId: 'normal',
      title: 'Normal Ağ Çalışması',
      activeValidators: n,
      faultyOrOffline: 0,
      votesCollected: n,
      safetyPreserved: true,
      livenessPreserved: true,
      finalityAchieved: true,
      outcomeSummary: 'Tüm doğrulayıcılar tek öneride uzlaştı. Finality tek turda sağlandı.',
      mitigationMechanism: 'Strict supermajority (> 2/3) Commit sertifikası.',
      rounds: [
        { round: 0, phase: 'Propose', proposer: 'val-1', detail: 'Blok önerisi geçerli Merkle köküyle yayınlandı.', status: 'OK' },
        { round: 0, phase: 'Prepare', proposer: 'all', detail: `${n}/${n} geçerli hazırlık oyu doğrulandı.`, status: 'OK' },
        { round: 0, phase: 'Commit', proposer: 'all', detail: `Quorum eşiği (${quorum}) aşıldı; blok kesinleşti.`, status: 'OK' },
      ],
    },
    validator_loss: {
      scenarioId: 'validator_loss',
      title: 'Validator Kaybı (Çevrimdışı)',
      activeValidators: n - fMax,
      faultyOrOffline: fMax,
      votesCollected: n - fMax,
      safetyPreserved: true,
      livenessPreserved: true,
      finalityAchieved: true,
      outcomeSummary: `${fMax} validator çevrimdışı olsa da kalan ${n - fMax} düğüm quorum (${quorum}) eşiğini korudu.`,
      mitigationMechanism: 'Kısmi senkronizasyon altında n >= 3f+1 hata toleransı.',
      rounds: [
        { round: 0, phase: 'Propose', proposer: 'val-2', detail: 'Lider rotasyonu ile aktif önerici seçildi.', status: 'OK' },
        { round: 0, phase: 'Prepare', proposer: 'subset', detail: `${fMax} düğüm zaman aşımına uğradı.`, status: 'WARN' },
        { round: 0, phase: 'Commit', proposer: 'subset', detail: `${n - fMax} >= ${quorum} ile finality tamamlandı.`, status: 'OK' },
      ],
    },
    network_delay: {
      scenarioId: 'network_delay',
      title: 'Ağ Gecikmesi (Latency Spike)',
      activeValidators: n,
      faultyOrOffline: 0,
      votesCollected: quorum,
      safetyPreserved: true,
      livenessPreserved: true,
      finalityAchieved: true,
      outcomeSummary: 'Round 0 zaman aşımına uğradı; Round 1 GST sonrası yeni zaman aşımıyla kesinleşti.',
      mitigationMechanism: 'Üstel geri çekilme (backoff) ve round ilerletme.',
      rounds: [
        { round: 0, phase: 'Propose', proposer: 'val-1', detail: 'Öneri paketi Δ üstü gecikti.', status: 'WARN' },
        { round: 1, phase: 'View Change', proposer: 'val-2', detail: 'Artırılmış timeout ile Round 1 başlatıldı.', status: 'OK' },
        { round: 1, phase: 'Commit', proposer: 'all', detail: `Quorum (${quorum}) oyu toplandı.`, status: 'OK' },
      ],
    },
    network_partition: {
      scenarioId: 'network_partition',
      title: 'Ağ Bölünmesi (Partition)',
      activeValidators: Math.ceil(n / 2),
      faultyOrOffline: Math.floor(n / 2),
      votesCollected: Math.ceil(n / 2),
      safetyPreserved: true,
      livenessPreserved: false,
      finalityAchieved: false,
      outcomeSummary: 'İki bölüm de tek başına quorum eşiğine ulaşamadı. Çatallanma engellendi; canlılık iyileşmeye kadar duraklatıldı.',
      mitigationMechanism: 'Safety > Liveness önceliği (Quorum kesişim kuralı).',
      rounds: [
        { round: 0, phase: 'Partition', proposer: 'split', detail: `Grup A: ${Math.ceil(n / 2)} · Grup B: ${Math.floor(n / 2)} düğüm.`, status: 'WARN' },
        { round: 0, phase: 'Prepare', proposer: 'split', detail: `Hiçbir grup ${quorum} oy gücüne ulaşamadı.`, status: 'BLOCKED' },
        { round: 0, phase: 'Safety Hold', proposer: 'all', detail: 'Finality bekletildi; çift zincir oluşmadı.', status: 'OK' },
      ],
    },
    byzantine: {
      scenarioId: 'byzantine',
      title: 'Byzantine Validator Davranışı',
      activeValidators: n,
      faultyOrOffline: fMax,
      votesCollected: n - fMax,
      safetyPreserved: true,
      livenessPreserved: true,
      finalityAchieved: true,
      outcomeSummary: `${fMax} kötü niyetli validator çelişkili oy gönderdi; equivocation tespitiyle oylar reddedildi.`,
      mitigationMechanism: 'QuorumModel::detect_equivocation ve high-watermark imza koruması.',
      rounds: [
        { round: 0, phase: 'PreCommit', proposer: 'byz-val', detail: 'Aynı yükseklik/tur için iki farklı blok hash imzası yakalandı.', status: 'BLOCKED' },
        { round: 0, phase: 'Evidence', proposer: 'honest', detail: 'Equivocation kanıtı ağdaki dürüst düğümlere iletildi.', status: 'WARN' },
        { round: 0, phase: 'Commit', proposer: 'honest', detail: `${n - fMax} dürüst oy >= ${quorum} ile blok kesinleşti.`, status: 'OK' },
      ],
    },
    double_spend: {
      scenarioId: 'double_spend',
      title: 'Çift Harcama Girişimi',
      activeValidators: n,
      faultyOrOffline: 1,
      votesCollected: n - 1,
      safetyPreserved: true,
      livenessPreserved: true,
      finalityAchieved: true,
      outcomeSummary: 'Aynı nonce ile gelen ikinci işlem deterministik durum geçişinde reddedildi.',
      mitigationMechanism: 'Kanonik nonce artışı ve BTreeMap sıralı durum kökü.',
      rounds: [
        { round: 0, phase: 'Mempool', proposer: 'client', detail: 'Nonce=42 içeren iki farklı alıcılı işlem görüldü.', status: 'WARN' },
        { round: 0, phase: 'Execute', proposer: 'engine', detail: 'İlk işlem uygulandı; ikinci işlem InvalidNonce ile reddedildi.', status: 'BLOCKED' },
        { round: 0, phase: 'Commit', proposer: 'all', detail: 'Tüm dürüst düğümler aynı state_root değerini üretti.', status: 'OK' },
      ],
    },
    sybil: {
      scenarioId: 'sybil',
      title: 'Sybil Saldırısı',
      activeValidators: n,
      faultyOrOffline: fMax,
      votesCollected: n,
      safetyPreserved: true,
      livenessPreserved: true,
      finalityAchieved: true,
      outcomeSummary: 'Kimliği ağırlıksız çoklu sahte düğümler quorum hesabında sıfır oy gücüne sahip olduğundan etki etmedi.',
      mitigationMechanism: 'Kimlik sayısına değil doğrulanmış validator oy gücüne dayalı quorum.',
      rounds: [
        { round: 0, phase: 'Discovery', proposer: 'network', detail: '120 ağırlıksız sahte peer bağlantısı algılandı.', status: 'WARN' },
        { round: 0, phase: 'Admission', proposer: 'consensus', detail: 'Kayıtsız adresler oy kümesinden dışlandı.', status: 'BLOCKED' },
        { round: 0, phase: 'Commit', proposer: 'validators', detail: 'Aktif oy gücü korundu; blok finalize edildi.', status: 'OK' },
      ],
    },
    eclipse: {
      scenarioId: 'eclipse',
      title: 'Eclipse Saldırısı',
      activeValidators: n - 1,
      faultyOrOffline: 1,
      votesCollected: n - 1,
      safetyPreserved: true,
      livenessPreserved: true,
      finalityAchieved: true,
      outcomeSummary: 'İzole edilmeye çalışılan düğüm çeşitli peer/rate-limit kuralları nedeniyle yanlış zincire geçmedi.',
      mitigationMechanism: 'Çeşitli alt-ağ peer seçimi ve inbound bağlantı kotası (Phase 5).',
      rounds: [
        { round: 0, phase: 'Peer Guard', proposer: 'network', detail: 'Tek alt-ağdan gelen aşırı inbound istekler sınırlandı.', status: 'WARN' },
        { round: 0, phase: 'Sync Check', proposer: 'node', detail: 'Alternatif bootstrap düğümüyle state_root çapraz doğrulandı.', status: 'OK' },
        { round: 0, phase: 'Commit', proposer: 'honest', detail: 'Kanonik zincir bütünlüğü korundu.', status: 'OK' },
      ],
    },
    replay: {
      scenarioId: 'replay',
      title: 'Tekrarlanan İşlem (Replay)',
      activeValidators: n,
      faultyOrOffline: 0,
      votesCollected: n,
      safetyPreserved: true,
      livenessPreserved: true,
      finalityAchieved: true,
      outcomeSummary: 'Önceden kesinleşmiş işlem tekrar yayınlandığında ChainId + Nonce kontrolü tarafından engellendi.',
      mitigationMechanism: 'ChainId alan ayrımı ve katı artan hesap nonce değeri.',
      rounds: [
        { round: 0, phase: 'Verify', proposer: 'execution', detail: 'İmza geçerli ancak nonce beklenen değerden düşük.', status: 'BLOCKED' },
        { round: 0, phase: 'Reject', proposer: 'node', detail: 'İşlem InvalidNonce hatasıyla havuzdan atıldı.', status: 'OK' },
        { round: 0, phase: 'Commit', proposer: 'all', detail: 'Durum bütünlüğü etkilenmedi.', status: 'OK' },
      ],
    },
    invalid_block: {
      scenarioId: 'invalid_block',
      title: 'Geçersiz Blok Önerisi',
      activeValidators: n,
      faultyOrOffline: 1,
      votesCollected: n - 1,
      safetyPreserved: true,
      livenessPreserved: true,
      finalityAchieved: true,
      outcomeSummary: 'Hatalı Merkle kökü taşıyan öneri oy almadan reddedildi; bir sonraki round temiz ilerledi.',
      mitigationMechanism: 'validate_block_continuity ve transactions_root doğrulaması.',
      rounds: [
        { round: 0, phase: 'Validate', proposer: 'bad-leader', detail: 'Hesaplanan Merkle kökü başlıkla uyuşmadı.', status: 'BLOCKED' },
        { round: 1, phase: 'Propose', proposer: 'val-2', detail: 'Bir sonraki dürüst önerici geçerli blok sundu.', status: 'OK' },
        { round: 1, phase: 'Commit', proposer: 'honest', detail: `Blok ${n - 1} oyla kesinleşti.`, status: 'OK' },
      ],
    },
    conflicting_proposals: {
      scenarioId: 'conflicting_proposals',
      title: 'Çakışan Blok Önerileri',
      activeValidators: n,
      faultyOrOffline: 1,
      votesCollected: quorum,
      safetyPreserved: true,
      livenessPreserved: true,
      finalityAchieved: true,
      outcomeSummary: 'Aynı yükseklik için gelen iki blok önerisinden en fazla biri supermajority quorum toplayabildi.',
      mitigationMechanism: 'İki farklı blok aynı yükseklikte > 2/3 kesişim nedeniyle birlikte kesinleşemez.',
      rounds: [
        { round: 0, phase: 'Propose', proposer: 'split-leader', detail: 'Aday Blok A ve Aday Blok B aynı anda yayıldı.', status: 'WARN' },
        { round: 0, phase: 'Prepare', proposer: 'honest', detail: 'Dürüst düğümler yalnızca ilk gördükleri geçerli öneriye oy verdi.', status: 'OK' },
        { round: 0, phase: 'Commit', proposer: 'honest', detail: 'Yalnızca quorum alan tek kanonik blok kesinleşti.', status: 'OK' },
      ],
    },
  };

  const base = scenarios[scenarioId] ?? scenarios.normal;
  return {
    ...base,
    totalValidators: n,
    quorumThreshold: quorum,
  };
}

async function startServer() {
  const app = express();
  app.disable('x-powered-by');
  const trustProxyEnabled =
    process.env.KYRAX_TRUST_PROXY === '1' ||
    process.env.KYRAX_TRUST_PROXY?.toLowerCase() === 'true';
  app.set('trust proxy', trustProxyEnabled ? 1 : false);

  const apiBuckets = new Map<string, { count: number; resetAt: number }>();
  const simBuckets = new Map<string, { count: number; resetAt: number }>();

  function checkRateLimit(
    buckets: Map<string, { count: number; resetAt: number }>,
    key: string,
    limit: number,
    windowMs: number
  ): { allowed: boolean; retryAfterSec: number } {
    const now = Date.now();
    const cur = buckets.get(key);
    if (!cur || cur.resetAt <= now) {
      if (buckets.size >= 4096) {
        for (const [k, v] of buckets) {
          if (v.resetAt <= now) buckets.delete(k);
        }
        if (buckets.size >= 4096) {
          const oldestKey = buckets.keys().next().value;
          if (oldestKey !== undefined) buckets.delete(oldestKey);
        }
      }
      buckets.set(key, { count: 1, resetAt: now + windowMs });
      return { allowed: true, retryAfterSec: 0 };
    }
    if (cur.count >= limit) {
      return {
        allowed: false,
        retryAfterSec: Math.max(1, Math.ceil((cur.resetAt - now) / 1000)),
      };
    }
    cur.count += 1;
    return { allowed: true, retryAfterSec: 0 };
  }

  function constantTimeTokenMatch(provided: string, expected: string): boolean {
    const a = Buffer.from(provided);
    const b = Buffer.from(expected);
    if (a.length !== b.length) return false;
    return crypto.timingSafeEqual(a, b);
  }

  app.use((_req: Request, res: Response, next: NextFunction) => {
    res.setHeader('X-Content-Type-Options', 'nosniff');
    res.setHeader('Referrer-Policy', 'strict-origin-when-cross-origin');
    res.setHeader('Vary', 'Origin');
    next();
  });

  app.use('/api', (req: Request, res: Response, next: NextFunction) => {
    res.setHeader('Cache-Control', 'no-store');

    const originHeader = req.get('origin');
    if (originHeader && req.method !== 'GET' && req.method !== 'HEAD' && req.method !== 'OPTIONS') {
      try {
        const originHost = new URL(originHeader).host;
        const rawHost = trustProxyEnabled
          ? req.get('x-forwarded-host') || req.get('host') || ''
          : req.get('host') || '';
        const expectedHost = rawHost.split(',')[0].trim();
        let appUrlHost = '';
        if (process.env.APP_URL) {
          try {
            appUrlHost = new URL(process.env.APP_URL).host;
          } catch {
            // Ignore placeholder or malformed APP_URL values; Origin header is still strictly enforced
          }
        }
        if (originHost !== expectedHost && (!appUrlHost || originHost !== appUrlHost)) {
          res.status(403).json({
            errorCode: 'CORS_ORIGIN_FORBIDDEN',
            message: 'Çapraz kaynaklı (cross-origin) yazma isteği reddedildi.',
          });
          return;
        }
      } catch {
        res.status(403).json({
          errorCode: 'CORS_ORIGIN_INVALID',
          message: 'Geçersiz Origin başlığı.',
        });
        return;
      }
    }

    const portalToken = process.env.KYRAX_PORTAL_API_TOKEN?.trim();
    if (portalToken) {
      const authHeader = req.get('authorization') || '';
      const token = authHeader.startsWith('Bearer ') ? authHeader.slice(7).trim() : '';
      if (!token || !constantTimeTokenMatch(token, portalToken)) {
        res.status(401).json({
          errorCode: 'UNAUTHORIZED',
          message: 'Geçerli Bearer API token gereklidir.',
        });
        return;
      }
    }

    const clientIp = req.ip || req.socket.remoteAddress || 'unknown';
    const isSimPost = req.method === 'POST' && req.path === '/v1/consensus/simulate';
    const rl = checkRateLimit(
      isSimPost ? simBuckets : apiBuckets,
      clientIp,
      isSimPost ? 30 : 120,
      60_000
    );
    if (!rl.allowed) {
      res.setHeader('Retry-After', String(rl.retryAfterSec));
      res.status(429).json({
        errorCode: 'RATE_LIMITED',
        message: 'Çok fazla API isteği; lütfen kısa süre sonra tekrar deneyin.',
      });
      return;
    }

    next();
  });

  app.use(express.json({ limit: '256kb' }));
  app.use(
    (
      err: Error & { status?: number; type?: string },
      _req: Request,
      res: Response,
      next: NextFunction
    ) => {
      if (err.type === 'entity.too.large' || err.status === 413) {
        res.status(413).json({
          errorCode: 'PAYLOAD_TOO_LARGE',
          message: 'İstek gövdesi izin verilen 256kb sınırını aşıyor.',
        });
        return;
      }
      if (err instanceof SyntaxError && err.status === 400) {
        res.status(400).json({
          errorCode: 'INVALID_JSON',
          message: 'İstek gövdesi geçerli bir JSON değil.',
        });
        return;
      }
      next(err);
    }
  );

  // Liveness/readiness endpoint for container/Cloud Run health probes
  app.get('/healthz', (_req: Request, res: Response) => {
    res.status(200).json({
      status: 'ok',
      service: 'kyrax-developer-portal',
      consensusStatus: 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE',
      timestamp: new Date().toISOString(),
    });
  });

  // Standardized /api/v1/* endpoints: strictly verified live local Rust node RPC or honest DISCONNECTED
  app.get('/api/v1/health', async (_req: Request, res: Response) => {
    const live = await fetchVerifiedLiveStatus();
    if (live) {
      const halted = Boolean(live.payload.halted);
      res.status(halted ? 503 : 200).json(
        envelope(
          {
            status: halted ? 'halted' : 'ok',
            service: 'kyrax-portal-live-devnet-proxy',
            phase: 'MULTI_PROCESS_LOCAL_DEVNET',
            rustNodeConnected: true,
            nodeId: live.payload.node_id,
            finalizedHeight: live.payload.finalized_height,
            connectedPeers: live.payload.connected_peers,
            consensusStatus: live.payload.consensus_status,
            halted,
            haltedReason: live.payload.halted_reason ?? null,
          },
          'LIVE_LOCAL_DEVNET'
        )
      );
      return;
    }
    res.json(
      envelope(
        {
          status: 'disconnected',
          service: 'kyrax-portal-api',
          phase: 'PHASE_7_SECURITY_TESTNET_PREP',
          rustNodeConnected: false,
          consensusStatus: 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE',
        },
        'DISCONNECTED'
      )
    );
  });

  app.get('/api/v1/network', async (_req: Request, res: Response) => {
    const live = await fetchVerifiedLiveStatus();
    if (live) {
      const vals = await fetchNodeJson<RustValidatorEntry[]>(live.url, '/api/v1/validators');
      const totalVals = Array.isArray(vals) ? vals.length : 0;
      const activeVals = Array.isArray(vals) ? vals.filter((v) => v.active).length : 0;
      const blockTime = resolveTargetBlockTimeMs(live.payload);
      const overview: NetworkOverview = {
        chainId: live.payload.chain_id,
        phase: 'Multi-Process Local Devnet (Noise XX TCP · BFT)',
        consensusStatus: live.payload.consensus_status,
        blockHeight: live.payload.current_height,
        targetBlockTimeMs: blockTime.ms,
        targetBlockTimeSource: blockTime.source,
        genesisHash:
          typeof live.payload.genesis_hash === 'string' && live.payload.genesis_hash.trim()
            ? live.payload.genesis_hash.trim()
            : null,
        activeValidators: activeVals,
        totalValidators: totalVals,
        networkHealthLabel: live.payload.halted
          ? `Güvenlik Durdurması / Halted (${live.payload.node_id})`
          : `Canlı Yerel Devnet Bağlı (${live.payload.node_id})`,
        networkMode: live.payload.network,
        connectionState: 'CONNECTED_LOCAL_DEVNET',
        peerCountSimulated: live.payload.connected_peers,
        pendingTransactions: 0,
        finalizedHeight: live.payload.finalized_height,
        rustToolchainNote: live.payload.halted
          ? `Canlı Rust RPC bağlı (${live.payload.node_id}), ancak node güvenlik durdurmasında (halted): ${live.payload.halted_reason ?? 'bilinmeyen hata'}.`
          : `Canlı Rust RPC bağlı (${live.payload.node_id}); ${live.payload.connected_peers} Noise XX peer aktif.`,
      };
      res.json(envelope(overview, 'LIVE_LOCAL_DEVNET'));
      return;
    }

    const blockTime = resolveTargetBlockTimeMs();
    const overview: NetworkOverview = {
      chainId: process.env.KYRAX_CHAIN_ID || 'kyrax-local-devnet-0',
      phase: 'Phase 7 — Security & Testnet Prep (RPC Bağlı Değil)',
      consensusStatus: 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE',
      blockHeight: 0,
      targetBlockTimeMs: blockTime.ms,
      targetBlockTimeSource: blockTime.source,
      genesisHash: null,
      activeValidators: 0,
      totalValidators: 0,
      networkHealthLabel: 'DISCONNECTED (Canlı Rust Node RPC bulunamadı)',
      networkMode: process.env.KYRAX_NETWORK || 'local-devnet',
      connectionState: 'DISCONNECTED',
      peerCountSimulated: 0,
      pendingTransactions: 0,
      finalizedHeight: 0,
      rustToolchainNote:
        'Canlı düğüm bağlı değil. Başlatmak için: ./scripts/start-local-devnet.sh start · Simülasyon için: /api/v1/simulation/dataset',
    };
    res.json(envelope(overview, 'DISCONNECTED'));
  });

  app.get('/api/v1/blocks', async (_req: Request, res: Response) => {
    const live = await fetchVerifiedLiveStatus();
    if (live) {
      const blocks = await fetchNodeJson<RustBlockSummary[]>(live.url, '/api/v1/blocks');
      if (Array.isArray(blocks)) {
        const mapped = blocks.map(mapLiveRustBlock);
        res.json(envelope(mapped, 'LIVE_LOCAL_DEVNET'));
        return;
      }
    }
    res.json(envelope<SimulatedBlock[]>([], 'DISCONNECTED'));
  });

  app.get('/api/v1/blocks/:height', async (req: Request, res: Response) => {
    const h = Number(req.params.height);
    if (!Number.isInteger(h) || h < 1) {
      res.status(400).json({ errorCode: 'INVALID_HEIGHT', message: 'Blok yüksekliği pozitif bir tam sayı olmalıdır.' });
      return;
    }
    const live = await fetchVerifiedLiveStatus();
    if (!live) {
      res.status(503).json({
        ...envelope(null, 'DISCONNECTED'),
        errorCode: 'RPC_DISCONNECTED',
        message: 'Canlı Rust düğüm RPC bağlantısı yok; blok verisi sunulmuyor.',
      });
      return;
    }
    const b = await fetchNodeJson<RustBlockSummary>(live.url, `/api/v1/blocks/${h}`);
    if (!b) {
      res.status(404).json({ errorCode: 'BLOCK_NOT_FOUND', message: `Blok #${h} kesinleşmiş bloklarda bulunamadı.` });
      return;
    }
    const mapped = mapLiveRustBlock(b, 0, [b]);
    res.json(envelope({ block: mapped, transactions: [] }, 'LIVE_LOCAL_DEVNET'));
  });

  app.get('/api/v1/transactions', async (_req: Request, res: Response) => {
    const live = await fetchVerifiedLiveStatus();
    if (live) {
      res.json(envelope<SimulatedTransaction[]>([], 'LIVE_LOCAL_DEVNET'));
      return;
    }
    res.json(envelope<SimulatedTransaction[]>([], 'DISCONNECTED'));
  });

  app.get('/api/v1/transactions/:hash', async (_req: Request, res: Response) => {
    const live = await fetchVerifiedLiveStatus();
    if (!live) {
      res.status(503).json({
        ...envelope(null, 'DISCONNECTED'),
        errorCode: 'RPC_DISCONNECTED',
        message: 'Canlı Rust düğüm RPC bağlantısı yok; işlem verisi sunulmuyor.',
      });
      return;
    }
    res.status(404).json({
      ...envelope(null, 'LIVE_LOCAL_DEVNET'),
      errorCode: 'TX_NOT_FOUND',
      message: 'Devnet QC bloklarında kullanıcı işlem endeksi henüz bulunmuyor.',
    });
  });

  app.get('/api/v1/validators', async (_req: Request, res: Response) => {
    const live = await fetchVerifiedLiveStatus();
    if (live) {
      const [vals, blocks] = await Promise.all([
        fetchNodeJson<RustValidatorEntry[]>(live.url, '/api/v1/validators'),
        fetchNodeJson<RustBlockSummary[]>(live.url, '/api/v1/blocks'),
      ]);
      if (Array.isArray(vals)) {
        const proposalCounts = new Map<string, number>();
        if (Array.isArray(blocks)) {
          for (const b of blocks) {
            if (b.header_proposer) {
              proposalCounts.set(
                b.header_proposer,
                (proposalCounts.get(b.header_proposer) ?? 0) + 1
              );
            }
          }
        }
        const totalPower = vals.reduce((acc, v) => acc + v.voting_power, 0) || 1;
        const mapped: SimulatedValidator[] = vals.map((v) => ({
          id: v.id,
          label: v.is_self ? `${v.id} (Primary RPC)` : v.id,
          address: v.address,
          votingPower: v.voting_power,
          sharePercent: Number(((v.voting_power / totalPower) * 100).toFixed(1)),
          status: v.active ? 'Active (Live Devnet)' : 'Offline Test',
          uptimePercent: null,
          proposedBlocks: Array.isArray(blocks) ? (proposalCounts.get(v.address) ?? 0) : null,
          regionLabel: 'Local OS Process (Noise XX)',
          softwareVersion: 'kyrax-node 0.1.0 (devnet)',
        }));
        res.json(envelope(mapped, 'LIVE_LOCAL_DEVNET'));
        return;
      }
    }
    res.json(envelope<SimulatedValidator[]>([], 'DISCONNECTED'));
  });

  app.get('/api/v1/validators/:id', async (req: Request, res: Response) => {
    const id = String(req.params.id);
    const live = await fetchVerifiedLiveStatus();
    if (!live) {
      res.status(503).json({
        ...envelope(null, 'DISCONNECTED'),
        errorCode: 'RPC_DISCONNECTED',
        message: 'Canlı Rust düğüm RPC bağlantısı yok; doğrulayıcı verisi sunulmuyor.',
      });
      return;
    }
    const [vals, blocks] = await Promise.all([
      fetchNodeJson<RustValidatorEntry[]>(live.url, '/api/v1/validators'),
      fetchNodeJson<RustBlockSummary[]>(live.url, '/api/v1/blocks'),
    ]);
    const match = Array.isArray(vals) ? vals.find((v) => v.id === id || v.address === id) : undefined;
    if (!match || !vals) {
      res.status(404).json({ errorCode: 'VALIDATOR_NOT_FOUND', message: 'Canlı doğrulayıcı bulunamadı.' });
      return;
    }
    const totalPower = vals.reduce((acc, v) => acc + v.voting_power, 0) || 1;
    const recentProposedBlocks = Array.isArray(blocks)
      ? blocks.filter((b) => b.header_proposer === match.address).map(mapLiveRustBlock)
      : [];
    const validator: SimulatedValidator = {
      id: match.id,
      label: match.is_self ? `${match.id} (Primary RPC)` : match.id,
      address: match.address,
      votingPower: match.voting_power,
      sharePercent: Number(((match.voting_power / totalPower) * 100).toFixed(1)),
      status: match.active ? 'Active (Live Devnet)' : 'Offline Test',
      uptimePercent: null,
      proposedBlocks: Array.isArray(blocks) ? recentProposedBlocks.length : null,
      regionLabel: 'Local OS Process (Noise XX)',
      softwareVersion: 'kyrax-node 0.1.0 (devnet)',
    };
    res.json(envelope({ validator, recentProposedBlocks }, 'LIVE_LOCAL_DEVNET'));
  });

  app.get('/api/v1/peers', async (_req: Request, res: Response) => {
    const live = await fetchVerifiedLiveStatus();
    if (live) {
      const peers = await fetchNodeJson<RustPeersResponse>(live.url, '/api/v1/peers');
      if (peers) {
        res.json(envelope({ connected: true, nodeId: live.payload.node_id, ...peers }, 'LIVE_LOCAL_DEVNET'));
        return;
      }
    }
    res.json(
      envelope(
        {
          connected: false,
          node_id: null,
          peer_id: null,
          connected_peers: 0,
          peers: [],
          known_peer_addrs: [],
        },
        'DISCONNECTED'
      )
    );
  });

  app.get('/api/v1/accounts/:address', async (req: Request, res: Response) => {
    const address = String(req.params.address);
    const live = await fetchVerifiedLiveStatus();
    if (!live) {
      res.status(503).json({
        ...envelope(null, 'DISCONNECTED'),
        errorCode: 'RPC_DISCONNECTED',
        message: 'Canlı Rust düğüm RPC bağlantısı yok; hesap sorgusu yapılamıyor.',
      });
      return;
    }
    const vals = await fetchNodeJson<RustValidatorEntry[]>(live.url, '/api/v1/validators');
    const valMatch = Array.isArray(vals) ? vals.find((v) => v.address === address) : undefined;
    if (!valMatch) {
      res.status(404).json({
        ...envelope(null, 'LIVE_LOCAL_DEVNET'),
        errorCode: 'ACCOUNT_NOT_FOUND',
        message: 'Adres canlı devnet doğrulayıcı kümesinde bulunamadı (bakiye RPC uç noktası henüz aktif değil).',
      });
      return;
    }
    const account: SimulatedAccount = {
      address,
      balanceBaseUnits: 0,
      nonce: 0,
      roleLabel: `Canlı Devnet Doğrulayıcısı · ${valMatch.id} (Oy gücü: ${valMatch.voting_power})`,
      transactionCount: 0,
      transactions: [],
    };
    res.json(envelope(account, 'LIVE_LOCAL_DEVNET'));
  });

  app.get('/api/v1/devnet/nodes', async (_req: Request, res: Response) => {
    const statuses = await Promise.all(
      NODE_RPC_URLS.map(async (url, idx) => {
        const rawSt = await fetchNodeJson<unknown>(url, '/status');
        const rpcPort = parsePortFromUrl(url, 26657 + idx * 10);
        if (isVerifiedRustNodeStatus(rawSt)) {
          const st = rawSt;
          const halted = Boolean(st.halted);
          const p2pPort = parsePortFromSocketAddr(st.p2p_listen_addr, 26656 + idx * 10);
          return {
            id: st.node_id,
            role: idx === 0 ? 'Bootstrap Validator (Live)' : 'Validator (Live)',
            p2pPort,
            rpcPort,
            peers: st.connected_peer_ids,
            height: st.finalized_height,
            online: !halted,
            halted,
            haltedReason: st.halted_reason ?? null,
            status: halted ? 'Halted (Safety Stop)' : 'Online (Live Node)',
            latestHash: st.latest_finalized_hash,
            genesisHash:
              typeof st.genesis_hash === 'string' && st.genesis_hash.trim()
                ? st.genesis_hash.trim()
                : null,
          };
        }
        return {
          id: `kyrax-node-${idx + 1}`,
          role: idx === 0 ? 'Bootstrap Validator' : 'Validator',
          p2pPort: 26656 + idx * 10,
          rpcPort,
          peers: [],
          height: 0,
          online: false,
          halted: false,
          haltedReason: null,
          status: 'Disconnected',
          latestHash: null,
          genesisHash: null,
        };
      })
    );
    const anyLive = statuses.some((n) => n.online || n.halted);
    res.json(envelope(statuses, anyLive ? 'LIVE_LOCAL_DEVNET' : 'DISCONNECTED'));
  });

  app.get('/api/v1/metrics', async (_req: Request, res: Response) => {
    const live = await fetchVerifiedLiveStatus();
    if (live) {
      const blockTime = resolveTargetBlockTimeMs(live.payload);
      res.json(
        envelope(
          {
            rustNodeConnected: true,
            chainHeight: live.payload.current_height,
            finalizedHeight: live.payload.finalized_height,
            connectedPeers: live.payload.connected_peers,
            watermarkHeight: live.payload.watermark.last_height,
            viewChanges: live.payload.view_changes,
            rejectedInvalidMessages: live.payload.rejected_invalid_messages,
            rejectedStaleMessages: live.payload.rejected_stale_messages,
            halted: Boolean(live.payload.halted),
            haltedReason: live.payload.halted_reason ?? null,
            targetBlockTimeMs: blockTime.ms,
            targetBlockTimeSource: blockTime.source,
            consensusMaturity: live.payload.consensus_status,
            nodeId: live.payload.node_id,
          },
          'LIVE_LOCAL_DEVNET'
        )
      );
      return;
    }
    const blockTime = resolveTargetBlockTimeMs();
    res.json(
      envelope(
        {
          rustNodeConnected: false,
          chainHeight: 0,
          finalizedHeight: 0,
          connectedPeers: 0,
          activeValidators: 0,
          totalValidators: 0,
          targetBlockTimeMs: blockTime.ms,
          targetBlockTimeSource: blockTime.source,
          consensusMaturity: 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE',
        },
        'DISCONNECTED'
      )
    );
  });

  app.get('/api/v1/search', async (req: Request, res: Response) => {
    const q = String(req.query.q ?? '').trim().toLowerCase();
    const live = await fetchVerifiedLiveStatus();
    if (!live) {
      res.json(envelope({ query: q, blocks: [], transactions: [], validators: [] }, 'DISCONNECTED'));
      return;
    }
    if (!q) {
      res.json(envelope({ query: q, blocks: [], transactions: [], validators: [] }, 'LIVE_LOCAL_DEVNET'));
      return;
    }
    const [rawBlocks, rawVals] = await Promise.all([
      fetchNodeJson<RustBlockSummary[]>(live.url, '/api/v1/blocks'),
      fetchNodeJson<RustValidatorEntry[]>(live.url, '/api/v1/validators'),
    ]);
    const liveBlocks = Array.isArray(rawBlocks) ? rawBlocks.map(mapLiveRustBlock) : [];
    const blocks = liveBlocks
      .filter(
        (b) =>
          String(b.height) === q ||
          b.hash.toLowerCase().includes(q) ||
          b.proposerAddress.toLowerCase().includes(q)
      )
      .slice(0, 5);
    const totalPower = Array.isArray(rawVals)
      ? rawVals.reduce((acc, v) => acc + v.voting_power, 0) || 1
      : 1;
    const validators: SimulatedValidator[] = Array.isArray(rawVals)
      ? rawVals
          .filter(
            (v) => v.id.toLowerCase().includes(q) || v.address.toLowerCase().includes(q)
          )
          .map(
            (v): SimulatedValidator => ({
              id: v.id,
              label: v.is_self ? `${v.id} (Primary RPC)` : v.id,
              address: v.address,
              votingPower: v.voting_power,
              sharePercent: Number(((v.voting_power / totalPower) * 100).toFixed(1)),
              status: v.active ? 'Active (Live Devnet)' : 'Offline Test',
              uptimePercent: null,
              proposedBlocks: null,
              regionLabel: 'Local OS Process (Noise XX)',
              softwareVersion: 'kyrax-node 0.1.0 (devnet)',
            })
          )
          .slice(0, 5)
      : [];
    res.json(
      envelope({ query: q, blocks, transactions: [], validators }, 'LIVE_LOCAL_DEVNET')
    );
  });

  // Dedicated, explicitly labeled simulation endpoints (/api/v1/simulation/*)
  app.get('/api/v1/simulation/dataset', (_req: Request, res: Response) => {
    const blockTime = resolveTargetBlockTimeMs();
    const network: NetworkOverview = {
      chainId: process.env.KYRAX_CHAIN_ID || 'kyrax-local-devnet-0',
      phase: 'Phase 7 — Simülasyon Sandbox (Gerçek Zincir Değil)',
      consensusStatus: 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE',
      blockHeight: TOP_HEIGHT,
      targetBlockTimeMs: blockTime.ms ?? 2400,
      targetBlockTimeSource: blockTime.ms ? blockTime.source : 'simulation-fixture',
      activeValidators: VALIDATORS.filter((v) => v.status === 'Active (Simulated)').length,
      totalValidators: VALIDATORS.length,
      networkHealthLabel: 'SIMULATED (Statik Eğitim/Test Verisi)',
      networkMode: 'simulated-devnet',
      connectionState: 'SIMULATED_NO_LIVE_NODE',
      peerCountSimulated: 4,
      pendingTransactions: 0,
      finalizedHeight: TOP_HEIGHT - 1,
      rustToolchainNote: 'Bu veri kümesi yalnızca arayüz simülasyonudur; canlı Rust node RPC bağlantısı değildir.',
    };
    res.json(
      envelope(
        { network, blocks: BLOCKS, transactions: TRANSACTIONS, validators: VALIDATORS },
        'SIMULATED'
      )
    );
  });

  app.get('/api/v1/simulation/accounts/:address', (req: Request, res: Response) => {
    const address = String(req.params.address);
    const txs = TRANSACTIONS.filter((t) => t.sender === address || t.recipient === address);
    const valMatch = VALIDATORS.find((v) => v.address === address);
    if (txs.length === 0 && !valMatch) {
      res.status(404).json({
        ...envelope(null, 'SIMULATED'),
        errorCode: 'ACCOUNT_NOT_FOUND',
        message: 'Adres simülasyon kayıtlarında bulunamadı.',
      });
      return;
    }
    const account: SimulatedAccount = {
      address,
      balanceBaseUnits: valMatch ? valMatch.votingPower * 100 : 18450 + txs.length * 120,
      nonce: txs.filter((t) => t.sender === address).length,
      roleLabel: valMatch ? `Validator · ${valMatch.label}` : 'Simulated Devnet Account',
      transactionCount: txs.length,
      transactions: txs,
    };
    res.json(envelope(account, 'SIMULATED'));
  });

  app.get('/api/v1/simulation/search', (req: Request, res: Response) => {
    const q = String(req.query.q ?? '').trim().toLowerCase();
    if (!q) {
      res.json(envelope({ query: q, blocks: [], transactions: [], validators: [] }, 'SIMULATED'));
      return;
    }
    const blocks = BLOCKS.filter(
      (b) =>
        String(b.height) === q ||
        b.hash.toLowerCase().includes(q) ||
        b.proposerLabel.toLowerCase().includes(q)
    ).slice(0, 5);
    const transactions = TRANSACTIONS.filter(
      (t) =>
        t.hash.toLowerCase().includes(q) ||
        t.sender.toLowerCase().includes(q) ||
        t.recipient.toLowerCase().includes(q)
    ).slice(0, 8);
    const validators = VALIDATORS.filter(
      (v) =>
        v.id.toLowerCase().includes(q) ||
        v.label.toLowerCase().includes(q) ||
        v.address.toLowerCase().includes(q)
    ).slice(0, 5);
    res.json(envelope({ query: q, blocks, transactions, validators }, 'SIMULATED'));
  });

  app.post('/api/v1/consensus/simulate', (req: Request, res: Response) => {
    const rawScenario = String(req.body?.scenarioId ?? 'normal');
    if (!VALID_SCENARIOS.has(rawScenario as ConsensusScenarioId)) {
      res.status(400).json({
        errorCode: 'INVALID_SCENARIO',
        message: `Geçersiz scenarioId: '${rawScenario}'.`,
      });
      return;
    }
    const totalValidators = Number(req.body?.totalValidators ?? 7);
    const result = runConsensusSimulation(rawScenario as ConsensusScenarioId, totalValidators);
    res.json(envelope(result, 'SIMULATED'));
  });

  app.use('/api', (_req: Request, res: Response) => {
    res.status(404).json({
      errorCode: 'NOT_FOUND',
      message: 'API endpoint bulunamadı.',
    });
  });

  const isProduction = process.env.NODE_ENV === 'production';
  if (!isProduction) {
    const { createServer: createViteServer } = await import('vite');
    const vite = await createViteServer({
      server: { middlewareMode: true },
      appType: 'spa',
    });
    app.use(vite.middlewares);
  } else {
    const distDir = path.resolve(__dirname, 'dist');
    const indexHtml = path.join(distDir, 'index.html');
    app.use(express.static(distDir, { index: 'index.html' }));
    app.get('*', (_req: Request, res: Response) => {
      if (!fs.existsSync(indexHtml)) {
        res.status(503).json({
          errorCode: 'DIST_NOT_BUILT',
          message: 'Frontend build (dist/index.html) bulunamadı; önce npm run build çalıştırın.',
        });
        return;
      }
      res.sendFile(indexHtml);
    });
  }

  const port = Number(process.env.PORT || 3000);
  const host = process.env.PORTAL_HOST?.trim() || '127.0.0.1';
  const portalToken = process.env.KYRAX_PORTAL_API_TOKEN?.trim();
  if (!isLoopbackHostname(host) && !portalToken) {
    throw new Error(
      'KYRAX_PORTAL_API_TOKEN is required when PORTAL_HOST is not a loopback address.'
    );
  }
  const server = app.listen(port, host, () => {
    console.log(`KYRAX Developer Portal & Simulation API listening on http://${host}:${port}`);
  });

  const shutdown = (signal: string) => {
    console.log(`Received ${signal}, shutting down KYRAX server...`);
    server.close(() => {
      process.exit(0);
    });
    setTimeout(() => process.exit(1), 5000).unref();
  };
  process.once('SIGTERM', () => shutdown('SIGTERM'));
  process.once('SIGINT', () => shutdown('SIGINT'));
}

startServer().catch((err) => {
  console.error('Failed to start KYRAX server:', err);
  process.exit(1);
});
