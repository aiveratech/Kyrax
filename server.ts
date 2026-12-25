import express from 'express';
import type { NextFunction, Request, Response } from 'express';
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

function parseConfiguredRpcUrls(): string[] {
  const raw = process.env.KYRAX_NODE_RPCS;
  if (!raw || !raw.trim()) return DEFAULT_NODE_RPCS;
  const parsed: string[] = [];
  for (const item of raw.split(',')) {
    const trimmed = item.trim().replace(/\/+$/, '');
    try {
      const u = new URL(trimmed);
      if (u.protocol === 'http:' || u.protocol === 'https:') {
        parsed.push(u.origin);
      }
    } catch {
      // Ignore malformed RPC URL entry
    }
  }
  return parsed.length > 0 ? parsed : DEFAULT_NODE_RPCS;
}

const NODE_RPC_URLS = parseConfiguredRpcUrls();

const DISCLAIMER_SIM =
  'SIMULATED / DISCONNECTED: Yerel KYRAX Rust node RPC bağlantısı yok. Aşağıdaki veriler simülasyon amaçlıdır; ekonomik değer taşımaz.';
const DISCLAIMER_LIVE_DEVNET =
  'LIVE_LOCAL_DEVNET (RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE): Yerel KYRAX Rust node RPC kümesine bağlı; Mainnet değildir, ekonomik değer taşımaz.';

function envelope<T>(
  data: T,
  dataSource: DataSourceMode = 'SIMULATED',
  disclaimer = dataSource === 'LIVE_LOCAL_DEVNET' ? DISCLAIMER_LIVE_DEVNET : DISCLAIMER_SIM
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
      timestamp: block.timestamp,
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
  app.use((_req: Request, res: Response, next) => {
    res.setHeader('X-Content-Type-Options', 'nosniff');
    res.setHeader('Referrer-Policy', 'strict-origin-when-cross-origin');
    next();
  });
  app.use(express.json({ limit: '256kb' }));
  app.use((err: Error & { status?: number }, _req: Request, res: Response, next: NextFunction) => {
    if (err instanceof SyntaxError && err.status === 400) {
      res.status(400).json({
        errorCode: 'INVALID_JSON',
        message: 'İstek gövdesi geçerli bir JSON değil.',
      });
      return;
    }
    next(err);
  });

  // Liveness/readiness endpoint for container/Cloud Run health probes
  app.get('/healthz', (_req: Request, res: Response) => {
    res.status(200).json({
      status: 'ok',
      service: 'kyrax-developer-portal',
      consensusStatus: 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE',
      timestamp: new Date().toISOString(),
    });
  });

  // Standardized /api/v1/* endpoints: live local Rust node RPC with honest DISCONNECTED/SIMULATED fallback
  app.get('/api/v1/health', async (_req: Request, res: Response) => {
    const live = await fetchFirstReachable<RustNodeStatus>('/status');
    if (live) {
      const halted = Boolean(live.payload.halted);
      res.status(halted ? 503 : 200).json(
        envelope(
          {
            status: halted ? 'halted' : 'ok',
            service: 'kyrax-portal-live-devnet-proxy',
            phase: 'MULTI_PROCESS_LOCAL_DEVNET',
            rustNodeConnected: true,
            connectedRpc: live.url,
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
          service: 'kyrax-portal-simulation-api',
          phase: 'PHASE_7_SECURITY_TESTNET_PREP',
          rustNodeConnected: false,
          consensusStatus: 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE',
        },
        'DISCONNECTED'
      )
    );
  });

  app.get('/api/v1/network', async (_req: Request, res: Response) => {
    const live = await fetchFirstReachable<RustNodeStatus>('/status');
    if (live) {
      const vals = await fetchNodeJson<RustValidatorEntry[]>(live.url, '/api/v1/validators');
      const totalVals = vals ? vals.length : 4;
      const activeVals = vals ? vals.filter((v) => v.active).length : 4;
      const overview: NetworkOverview = {
        chainId: live.payload.chain_id,
        phase: 'Multi-Process Local Devnet (Noise XX TCP · BFT)',
        consensusStatus: live.payload.consensus_status,
        blockHeight: live.payload.current_height,
        targetBlockTimeMs: 400,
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
          ? `Canlı Rust RPC bağlı (${live.url}), ancak node güvenlik durdurmasında (halted): ${live.payload.halted_reason ?? 'bilinmeyen hata'}.`
          : `Canlı Rust RPC bağlı (${live.url}); ${live.payload.connected_peers} Noise XX peer aktif.`,
      };
      res.json(envelope(overview, 'LIVE_LOCAL_DEVNET'));
      return;
    }

    const overview: NetworkOverview = {
      chainId: process.env.KYRAX_CHAIN_ID || 'kyrax-local-devnet-0',
      phase: 'Phase 7 — Security & Testnet Prep (Simulated Fallback)',
      consensusStatus: 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE',
      blockHeight: TOP_HEIGHT,
      targetBlockTimeMs: 2400,
      activeValidators: VALIDATORS.filter((v) => v.status === 'Active (Simulated)').length,
      totalValidators: VALIDATORS.length,
      networkHealthLabel: 'DISCONNECTED (Canlı Rust Node RPC bulunamadı · SIMULATED)',
      networkMode: process.env.KYRAX_NETWORK || 'local-devnet',
      connectionState: 'DISCONNECTED',
      peerCountSimulated: 0,
      pendingTransactions: 0,
      finalizedHeight: TOP_HEIGHT - 1,
      rustToolchainNote: 'Yerel Rust node başlatmak için: ./scripts/start-local-devnet.sh start',
    };
    res.json(envelope(overview, 'SIMULATED'));
  });

  app.get('/api/v1/blocks', async (_req: Request, res: Response) => {
    const live = await fetchFirstReachable<RustBlockSummary[]>('/api/v1/blocks');
    if (live && Array.isArray(live.payload)) {
      const mapped: SimulatedBlock[] = live.payload.map((b, idx, arr) => {
        const nextParent = b.prev_block_hash ?? arr[idx + 1]?.block_hash ?? `0x${'0'.repeat(64)}`;
        const proposerAddr = b.header_proposer ?? b.voters[0] ?? 'unknown';
        return {
          height: b.height,
          round: b.header_round ?? b.round ?? b.commit_qc?.round ?? 0,
          hash: b.block_hash,
          parentHash: nextParent,
          transactionsRoot: `0x${'0'.repeat(64)}`,
          stateRoot: b.block_hash,
          proposerAddress: proposerAddr,
          proposerLabel: `QC Voters: ${b.voter_count}`,
          timestamp: new Date().toISOString(),
          txCount: 0,
          finalityStatus: 'Finalized (Live Devnet)',
          sizeBytes: 512 + b.voter_count * 128,
        };
      });
      res.json(envelope(mapped, 'LIVE_LOCAL_DEVNET'));
      return;
    }
    res.json(envelope(BLOCKS, 'SIMULATED'));
  });

  app.get('/api/v1/blocks/:height', async (req: Request, res: Response) => {
    const h = Number(req.params.height);
    if (!Number.isInteger(h) || h < 1) {
      res.status(400).json({ errorCode: 'INVALID_HEIGHT', message: 'Blok yüksekliği pozitif bir tam sayı olmalıdır.' });
      return;
    }
    const live = await fetchFirstReachable<RustBlockSummary>(`/api/v1/blocks/${h}`);
    if (live) {
      const b = live.payload;
      const mapped: SimulatedBlock = {
        height: b.height,
        round: b.header_round ?? b.round ?? b.commit_qc?.round ?? 0,
        hash: b.block_hash,
        parentHash: b.prev_block_hash ?? `0x${'0'.repeat(64)}`,
        transactionsRoot: `0x${'0'.repeat(64)}`,
        stateRoot: b.block_hash,
        proposerAddress: b.header_proposer ?? b.voters[0] ?? 'unknown',
        proposerLabel: `QC Voters: ${b.voter_count}`,
        timestamp: new Date().toISOString(),
        txCount: 0,
        finalityStatus: 'Finalized (Live Devnet)',
        sizeBytes: 512 + b.voter_count * 128,
      };
      res.json(envelope({ block: mapped, transactions: [] }, 'LIVE_LOCAL_DEVNET'));
      return;
    }
    const found = BLOCKS.find((b) => b.height === h);
    if (!found) {
      res.status(404).json({ errorCode: 'BLOCK_NOT_FOUND', message: `Blok #${h} bulunamadı.` });
      return;
    }
    const txs = TRANSACTIONS.filter((t) => t.blockHeight === h);
    res.json(envelope({ block: found, transactions: txs }, 'SIMULATED'));
  });

  app.get('/api/v1/transactions', async (_req: Request, res: Response) => {
    const live = await fetchFirstReachable<RustNodeStatus>('/status');
    if (live) {
      res.json(envelope([], 'LIVE_LOCAL_DEVNET'));
      return;
    }
    res.json(envelope(TRANSACTIONS, 'SIMULATED'));
  });

  app.get('/api/v1/transactions/:hash', (req: Request, res: Response) => {
    const hash = String(req.params.hash);
    const found = TRANSACTIONS.find((t) => t.hash === hash);
    if (!found) {
      res.status(404).json({ errorCode: 'TX_NOT_FOUND', message: 'İşlem hash değeri bulunamadı.' });
      return;
    }
    res.json(envelope(found, 'SIMULATED'));
  });

  app.get('/api/v1/validators', async (_req: Request, res: Response) => {
    const live = await fetchFirstReachable<RustValidatorEntry[]>('/api/v1/validators');
    if (live && Array.isArray(live.payload) && live.payload.length > 0) {
      const totalPower = live.payload.reduce((acc, v) => acc + v.voting_power, 0) || 1;
      const mapped: SimulatedValidator[] = live.payload.map((v) => ({
        id: v.id,
        label: v.is_self ? `${v.id} (Primary RPC)` : v.id,
        address: v.address,
        votingPower: v.voting_power,
        sharePercent: Number(((v.voting_power / totalPower) * 100).toFixed(1)),
        status: 'Active (Live Devnet)',
        uptimePercent: 100.0,
        proposedBlocks: 0,
        regionLabel: 'Local OS Process (Noise XX)',
        softwareVersion: 'kyrax-node 0.1.0 (devnet)',
      }));
      res.json(envelope(mapped, 'LIVE_LOCAL_DEVNET'));
      return;
    }
    res.json(envelope(VALIDATORS, 'SIMULATED'));
  });

  app.get('/api/v1/validators/:id', (req: Request, res: Response) => {
    const id = String(req.params.id);
    const found = VALIDATORS.find((v) => v.id === id || v.address === id);
    if (!found) {
      res.status(404).json({ errorCode: 'VALIDATOR_NOT_FOUND', message: 'Doğrulayıcı bulunamadı.' });
      return;
    }
    const proposed = BLOCKS.filter((b) => b.proposerAddress === found.address);
    res.json(envelope({ validator: found, recentProposedBlocks: proposed }, 'SIMULATED'));
  });

  app.get('/api/v1/peers', async (_req: Request, res: Response) => {
    const live = await fetchFirstReachable<RustPeersResponse>('/api/v1/peers');
    if (live) {
      res.json(envelope({ connected: true, rpcSource: live.url, ...live.payload }, 'LIVE_LOCAL_DEVNET'));
      return;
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

  app.get('/api/v1/accounts/:address', (req: Request, res: Response) => {
    const address = String(req.params.address);
    const txs = TRANSACTIONS.filter((t) => t.sender === address || t.recipient === address);
    const valMatch = VALIDATORS.find((v) => v.address === address);
    if (txs.length === 0 && !valMatch) {
      res.status(404).json({ errorCode: 'ACCOUNT_NOT_FOUND', message: 'Adres simülasyon kayıtlarında bulunamadı.' });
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
    res.json(envelope(account));
  });

  app.get('/api/v1/devnet/nodes', async (_req: Request, res: Response) => {
    const statuses = await Promise.all(
      NODE_RPC_URLS.map(async (url, idx) => {
        const st = await fetchNodeJson<RustNodeStatus>(url, '/status');
        const rpcPort = Number(new URL(url).port || (26657 + idx * 10));
        if (st) {
          const halted = Boolean(st.halted);
          const p2pPort = Number(st.p2p_listen_addr.split(':').pop() ?? 26656 + idx * 10);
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
        };
      })
    );
    const anyOnline = statuses.some((n) => n.online);
    res.json(envelope(statuses, anyOnline ? 'LIVE_LOCAL_DEVNET' : 'DISCONNECTED'));
  });

  app.get('/api/v1/metrics', async (_req: Request, res: Response) => {
    const live = await fetchFirstReachable<RustNodeStatus>('/status');
    if (live) {
      res.json(
        envelope(
          {
            chainHeight: live.payload.current_height,
            finalizedHeight: live.payload.finalized_height,
            connectedPeers: live.payload.connected_peers,
            watermarkHeight: live.payload.watermark.last_height,
            viewChanges: live.payload.view_changes,
            rejectedInvalidMessages: live.payload.rejected_invalid_messages,
            rejectedStaleMessages: live.payload.rejected_stale_messages,
            halted: Boolean(live.payload.halted),
            haltedReason: live.payload.halted_reason ?? null,
            consensusMaturity: live.payload.consensus_status,
            rpcSource: live.url,
          },
          'LIVE_LOCAL_DEVNET'
        )
      );
      return;
    }
    res.json(
      envelope(
        {
          chainHeight: TOP_HEIGHT,
          finalizedHeight: TOP_HEIGHT - 1,
          activeValidators: VALIDATORS.filter((v) => v.status === 'Active (Simulated)').length,
          totalValidators: VALIDATORS.length,
          simulatedBlocksStored: BLOCKS.length,
          simulatedTransactionsStored: TRANSACTIONS.length,
          targetBlockTimeMs: 2400,
          consensusMaturity: 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE',
        },
        'SIMULATED'
      )
    );
  });

  app.get('/api/v1/search', (req: Request, res: Response) => {
    const q = String(req.query.q ?? '').trim().toLowerCase();
    if (!q) {
      res.json(envelope({ query: q, blocks: [], transactions: [], validators: [] }));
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
    res.json(envelope({ query: q, blocks, transactions, validators }));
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
    res.json(envelope(result));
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
  const server = app.listen(port, '0.0.0.0', () => {
    console.log(`KYRAX Developer Portal & Simulation API listening on http://0.0.0.0:${port}`);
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
