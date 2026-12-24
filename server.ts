import express, { Request, Response } from 'express';
import path from 'path';
import { fileURLToPath } from 'url';
import dotenv from 'dotenv';
import { createServer as createViteServer } from 'vite';
import type {
  ApiEnvelope,
  ConsensusScenarioId,
  ConsensusSimulationResult,
  NetworkOverview,
  SimulatedAccount,
  SimulatedBlock,
  SimulatedTransaction,
  SimulatedValidator,
} from './src/types/kyrax.ts';

dotenv.config();

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

const DISCLAIMER =
  'SIMÜLASYON VERİSİ: Gerçek KYRAX Layer 1 ağı bağlı değildir. Hiçbir blok, işlem, bakiye veya doğrulayıcı ekonomik değer taşımaz.';

function envelope<T>(data: T): ApiEnvelope<T> {
  return {
    apiVersion: 'v1',
    dataSource: 'SIMULATED',
    isLiveBlockchain: false,
    disclaimer: DISCLAIMER,
    timestamp: new Date().toISOString(),
    data,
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
  app.use((err: Error & { status?: number }, _req: Request, res: Response, next: express.NextFunction) => {
    if (err instanceof SyntaxError && err.status === 400) {
      res.status(400).json({
        errorCode: 'INVALID_JSON',
        message: 'İstek gövdesi geçerli bir JSON değil.',
      });
      return;
    }
    next(err);
  });

  // Standardized /api/v1/* endpoints (Strictly labeled SIMULATED)
  app.get('/api/v1/health', (_req: Request, res: Response) => {
    res.json(
      envelope({
        status: 'ok',
        service: 'kyrax-portal-simulation-api',
        phase: 'PHASE_7_SECURITY_TESTNET_PREP',
        rustNodeConnected: false,
      })
    );
  });

  app.get('/api/v1/network', (_req: Request, res: Response) => {
    const overview: NetworkOverview = {
      chainId: process.env.KYRAX_CHAIN_ID || 'kyrax-local-devnet-0',
      phase: 'Phase 7 — Security & Testnet Prep (Simulated)',
      consensusStatus: 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE',
      blockHeight: TOP_HEIGHT,
      targetBlockTimeMs: 2400,
      activeValidators: VALIDATORS.filter((v) => v.status === 'Active (Simulated)').length,
      totalValidators: VALIDATORS.length,
      networkHealthLabel: 'Simülasyon Aktif (Canlı Ağ Yok)',
      networkMode: process.env.KYRAX_NETWORK || 'local-devnet',
      connectionState: 'SIMULATED_NO_LIVE_NODE',
      peerCountSimulated: 12,
      pendingTransactions: 7,
      finalizedHeight: TOP_HEIGHT - 1,
      rustToolchainNote: 'Rust 1.80+ CI / Docker ile derlenir; web portalı canlı Rust düğümüne bağlı değildir.',
    };
    res.json(envelope(overview));
  });

  app.get('/api/v1/blocks', (_req: Request, res: Response) => {
    res.json(envelope(BLOCKS));
  });

  app.get('/api/v1/blocks/:height', (req: Request, res: Response) => {
    const h = Number(req.params.height);
    if (!Number.isInteger(h)) {
      res.status(400).json({ errorCode: 'INVALID_HEIGHT', message: 'Blok yüksekliği tam sayı olmalıdır.' });
      return;
    }
    const found = BLOCKS.find((b) => b.height === h);
    if (!found) {
      res.status(404).json({ errorCode: 'BLOCK_NOT_FOUND', message: `Blok #${h} simülasyon veri setinde bulunamadı.` });
      return;
    }
    const txs = TRANSACTIONS.filter((t) => t.blockHeight === h);
    res.json(envelope({ block: found, transactions: txs }));
  });

  app.get('/api/v1/transactions', (_req: Request, res: Response) => {
    res.json(envelope(TRANSACTIONS));
  });

  app.get('/api/v1/transactions/:hash', (req: Request, res: Response) => {
    const hash = String(req.params.hash);
    const found = TRANSACTIONS.find((t) => t.hash === hash);
    if (!found) {
      res.status(404).json({ errorCode: 'TX_NOT_FOUND', message: 'İşlem hash değeri bulunamadı.' });
      return;
    }
    res.json(envelope(found));
  });

  app.get('/api/v1/validators', (_req: Request, res: Response) => {
    res.json(envelope(VALIDATORS));
  });

  app.get('/api/v1/validators/:id', (req: Request, res: Response) => {
    const id = String(req.params.id);
    const found = VALIDATORS.find((v) => v.id === id || v.address === id);
    if (!found) {
      res.status(404).json({ errorCode: 'VALIDATOR_NOT_FOUND', message: 'Doğrulayıcı bulunamadı.' });
      return;
    }
    const proposed = BLOCKS.filter((b) => b.proposerAddress === found.address);
    res.json(envelope({ validator: found, recentProposedBlocks: proposed }));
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

  app.get('/api/v1/devnet/nodes', (_req: Request, res: Response) => {
    res.json(
      envelope([
        { id: 'val-1', role: 'Bootstrap Validator', p2pPort: 26656, rpcPort: 26657, peers: ['val-2', 'val-3', 'val-4'], height: TOP_HEIGHT, status: 'Online (Simulated)' },
        { id: 'val-2', role: 'Validator', p2pPort: 26666, rpcPort: 26667, peers: ['val-1', 'val-3', 'val-4'], height: TOP_HEIGHT, status: 'Online (Simulated)' },
        { id: 'val-3', role: 'Validator', p2pPort: 26676, rpcPort: 26677, peers: ['val-1', 'val-2', 'val-4'], height: TOP_HEIGHT, status: 'Online (Simulated)' },
        { id: 'val-4', role: 'Validator', p2pPort: 26686, rpcPort: 26687, peers: ['val-1', 'val-2', 'val-3'], height: TOP_HEIGHT, status: 'Online (Simulated)' },
      ])
    );
  });

  app.get('/api/v1/metrics', (_req: Request, res: Response) => {
    res.json(
      envelope({
        chainHeight: TOP_HEIGHT,
        finalizedHeight: TOP_HEIGHT - 1,
        activeValidators: VALIDATORS.filter((v) => v.status === 'Active (Simulated)').length,
        totalValidators: VALIDATORS.length,
        simulatedBlocksStored: BLOCKS.length,
        simulatedTransactionsStored: TRANSACTIONS.length,
        targetBlockTimeMs: 2400,
        consensusMaturity: 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE',
      })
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

  const isProduction = process.env.NODE_ENV === 'production';
  if (!isProduction) {
    const vite = await createViteServer({
      server: { middlewareMode: true },
      appType: 'spa',
    });
    app.use(vite.middlewares);
  } else {
    const distDir = path.resolve(__dirname, 'dist');
    app.use(express.static(distDir));
    app.get('*', (_req: Request, res: Response) => {
      res.sendFile(path.join(distDir, 'index.html'));
    });
  }

  const port = Number(process.env.PORT || 3000);
  app.listen(port, '0.0.0.0', () => {
    console.log(`KYRAX Developer Portal & Simulation API listening on http://localhost:${port}`);
  });
}

startServer().catch((err) => {
  console.error('Failed to start KYRAX server:', err);
  process.exit(1);
});
