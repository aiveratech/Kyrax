import { useEffect, useState } from 'react';
import { CheckCircle2, AlertTriangle, Plus, Trash2 } from 'lucide-react';

interface ProofStep {
  siblingHex: string;
  isLeftSibling: boolean;
}

const textEncoder = new TextEncoder();

async function sha256Domain(domain: string, payload: Uint8Array): Promise<Uint8Array> {
  const domBytes = textEncoder.encode(domain);
  const combined = new Uint8Array(4 + domBytes.length + payload.length);
  const view = new DataView(combined.buffer);
  view.setUint32(0, domBytes.length, true);
  combined.set(domBytes, 4);
  combined.set(payload, 4 + domBytes.length);
  const digest = await crypto.subtle.digest('SHA-256', combined);
  return new Uint8Array(digest);
}

function bytesToHex(bytes: Uint8Array): string {
  return `0x${Array.from(bytes)
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('')}`;
}

function hexToBytes(hex: string): Uint8Array {
  const clean = hex.startsWith('0x') ? hex.slice(2) : hex;
  const out = new Uint8Array(clean.length / 2);
  for (let i = 0; i < out.length; i++) {
    out[i] = parseInt(clean.slice(i * 2, i * 2 + 2), 16);
  }
  return out;
}

async function computeTree(txPayloads: string[]) {
  if (txPayloads.length === 0) {
    const empty = await sha256Domain('KYRAX_MERKLE_EMPTY_V1', new Uint8Array());
    return { root: bytesToHex(empty), leaves: [] as string[], levels: [] as string[][] };
  }
  const rawLeafHashes = await Promise.all(
    txPayloads.map((p) => sha256Domain('KYRAX_TX_ID_V1', textEncoder.encode(p)))
  );
  let level = await Promise.all(
    rawLeafHashes.map((lh) => sha256Domain('KYRAX_MERKLE_LEAF_V1', lh))
  );
  const levels: string[][] = [level.map(bytesToHex)];

  while (level.length > 1) {
    const next: Uint8Array[] = [];
    for (let i = 0; i < level.length; i += 2) {
      const left = level[i];
      const right = i + 1 < level.length ? level[i + 1] : level[i];
      const pair = new Uint8Array(64);
      pair.set(left, 0);
      pair.set(right, 32);
      next.push(await sha256Domain('KYRAX_MERKLE_NODE_V1', pair));
    }
    level = next;
    levels.push(level.map(bytesToHex));
  }

  return {
    root: bytesToHex(level[0]),
    leaves: rawLeafHashes.map(bytesToHex),
    levels,
  };
}

function buildProof(levels: string[][], leafIndex: number): ProofStep[] {
  const steps: ProofStep[] = [];
  let idx = leafIndex;
  for (let l = 0; l < levels.length - 1; l++) {
    const cur = levels[l];
    const isRight = idx % 2 === 1;
    const siblingIdx = isRight ? idx - 1 : idx + 1;
    const siblingHex = siblingIdx < cur.length ? cur[siblingIdx] : cur[idx];
    steps.push({ siblingHex, isLeftSibling: isRight });
    idx = Math.floor(idx / 2);
  }
  return steps;
}

async function verifyProof(leafTxText: string, steps: ProofStep[], expectedRoot: string): Promise<boolean> {
  const txId = await sha256Domain('KYRAX_TX_ID_V1', textEncoder.encode(leafTxText));
  let cur = await sha256Domain('KYRAX_MERKLE_LEAF_V1', txId);
  for (const step of steps) {
    const sib = hexToBytes(step.siblingHex);
    const pair = new Uint8Array(64);
    if (step.isLeftSibling) {
      pair.set(sib, 0);
      pair.set(cur, 32);
    } else {
      pair.set(cur, 0);
      pair.set(sib, 32);
    }
    cur = await sha256Domain('KYRAX_MERKLE_NODE_V1', pair);
  }
  return bytesToHex(cur) === expectedRoot;
}

export function CryptoMerkleLab() {
  const [txs, setTxs] = useState<string[]>([
    'tx#0 alice -> bob : 120 units (nonce 0)',
    'tx#1 bob -> carol : 45 units (nonce 0)',
    'tx#2 treasury -> val-1 : 500 units (nonce 12)',
    'tx#3 carol -> alice : 10 units (nonce 0)',
  ]);
  const [newTx, setNewTx] = useState('');
  const [root, setRoot] = useState('');
  const [levels, setLevels] = useState<string[][]>([]);
  const [selectedIdx, setSelectedIdx] = useState(0);
  const [proofSteps, setProofSteps] = useState<ProofStep[]>([]);
  const [candidatePayload, setCandidatePayload] = useState('');
  const [verified, setVerified] = useState<boolean | null>(null);

  useEffect(() => {
    let cancelled = false;
    void computeTree(txs).then((res) => {
      if (cancelled) return;
      setRoot(res.root);
      setLevels(res.levels);
      const safeIdx = Math.min(selectedIdx, Math.max(0, txs.length - 1));
      setSelectedIdx(safeIdx);
      const steps = txs.length > 0 ? buildProof(res.levels, safeIdx) : [];
      setProofSteps(steps);
      setCandidatePayload(txs[safeIdx] ?? '');
    });
    return () => {
      cancelled = true;
    };
  }, [txs, selectedIdx]);

  useEffect(() => {
    if (!root || txs.length === 0) {
      setVerified(null);
      return;
    }
    let cancelled = false;
    void verifyProof(candidatePayload, proofSteps, root).then((ok) => {
      if (!cancelled) setVerified(ok);
    });
    return () => {
      cancelled = true;
    };
  }, [candidatePayload, proofSteps, root, txs.length]);

  function addTx() {
    const trimmed = newTx.trim();
    if (!trimmed || txs.length >= 8) return;
    setTxs((prev) => [...prev, trimmed]);
    setNewTx('');
  }

  return (
    <section className="rounded-xl border border-[#1C3156] bg-[#0A1428] overflow-hidden">
      <div className="border-b border-[#1C3156] px-6 py-4">
        <div className="text-xs font-medium text-[#67E8F9]">
          Gerçek Tarayıcı İçi SHA-256 (Web Crypto API) · Eğitim / Simülasyon Aracı
        </div>
        <h2 className="mt-1 text-lg font-semibold text-white">
          Domain-Separated Merkle Kökü ve Kanıt Doğrulayıcı
        </h2>
        <p className="mt-1 text-xs text-[#94A3B8]">
          <span className="font-mono text-[#CBD5E1]">kyrax-ledger</span> içindeki{' '}
          <span className="font-mono text-[#CBD5E1]">KYRAX_MERKLE_LEAF_V1</span> ve{' '}
          <span className="font-mono text-[#CBD5E1]">KYRAX_MERKLE_NODE_V1</span> şemasıyla birebir aynı özet hesaplamasını test edin.
        </p>
      </div>

      <div className="grid grid-cols-1 gap-6 p-6 lg:grid-cols-12">
        {/* Leaf list */}
        <div className="space-y-4 lg:col-span-6">
          <div className="flex items-center justify-between text-xs text-[#94A3B8]">
            <span>Blok İşlem Yaprakları ({txs.length}/8)</span>
            <span>Katman Sayısı: {levels.length}</span>
          </div>

          <div className="space-y-2">
            {txs.map((tx, idx) => (
              <div
                key={idx}
                className={`flex items-center gap-2 rounded-lg border px-3 py-2 text-xs transition-colors ${
                  idx === selectedIdx
                    ? 'border-[#3B82FF] bg-[#1E6FFF]/12 text-white'
                    : 'border-[#1C3156] bg-[#0D1B33]/60 text-[#CBD5E1]'
                }`}
              >
                <button
                  type="button"
                  onClick={() => setSelectedIdx(idx)}
                  className="flex-1 text-left font-mono truncate cursor-pointer"
                  title="Bu yaprak için Merkle kanıtı üret"
                >
                  [{idx}] {tx}
                </button>
                {txs.length > 1 && (
                  <button
                    type="button"
                    aria-label="İşlemi sil"
                    onClick={() => setTxs((prev) => prev.filter((_, i) => i !== idx))}
                    className="p-1 text-[#64748B] hover:text-amber-400 cursor-pointer"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                )}
              </div>
            ))}
          </div>

          <div className="flex gap-2">
            <input
              type="text"
              value={newTx}
              onChange={(e) => setNewTx(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') addTx();
              }}
              placeholder="Yeni simüle işlem satırı ekle…"
              className="flex-1 rounded-lg border border-[#1C3156] bg-[#060D1B] px-3 py-2 font-mono text-xs text-white placeholder-[#64748B] focus:border-[#3B82FF] focus:outline-none"
            />
            <button
              type="button"
              onClick={addTx}
              disabled={txs.length >= 8}
              className="inline-flex items-center gap-1.5 rounded-lg bg-[#1E6FFF] px-3.5 py-2 text-xs font-medium text-white hover:bg-[#3B82FF] disabled:opacity-50 whitespace-nowrap shrink-0 cursor-pointer"
            >
              <Plus className="h-3.5 w-3.5" />
              Ekle
            </button>
          </div>

          <div className="rounded-lg border border-[#1C3156] bg-[#060D1B] p-4">
            <div className="text-[11px] text-[#94A3B8]">Hesaplanan Transactions Merkle Root</div>
            <div className="mt-1 break-all font-mono text-xs text-[#67E8F9]">{root || '—'}</div>
          </div>
        </div>

        {/* Inclusion Proof & Tamper Test */}
        <div className="space-y-4 lg:col-span-6">
          <div className="text-xs font-semibold text-white">
            Seçili Yaprak [#{selectedIdx}] İçin Kanıt ve Bütünlük Testi
          </div>

          <div>
            <label htmlFor="candidate-tx" className="text-[11px] text-[#94A3B8]">
              Doğrulanacak İşlem Metni (1 karakter bile değiştirirseniz kanıt reddedilir)
            </label>
            <input
              id="candidate-tx"
              type="text"
              value={candidatePayload}
              onChange={(e) => setCandidatePayload(e.target.value)}
              className="mt-1.5 w-full rounded-lg border border-[#1C3156] bg-[#060D1B] px-3 py-2 font-mono text-xs text-white focus:border-[#3B82FF] focus:outline-none"
            />
          </div>

          <div className="flex items-center justify-between rounded-lg border border-[#1C3156] bg-[#0D1B33]/60 px-4 py-3 text-xs">
            <span className="text-[#94A3B8]">Merkle Kanıt Sonucu</span>
            {verified === null ? (
              <span className="text-[#64748B]">Bekleniyor</span>
            ) : verified ? (
              <span className="inline-flex items-center gap-1.5 font-medium text-emerald-400">
                <CheckCircle2 className="h-4 w-4" />
                Doğrulandı (Kök Eşleşti)
              </span>
            ) : (
              <span className="inline-flex items-center gap-1.5 font-medium text-amber-400">
                <AlertTriangle className="h-4 w-4" />
                Reddedildi (Veri Değiştirilmiş)
              </span>
            )}
          </div>

          <div className="space-y-1.5">
            <div className="text-[11px] text-[#94A3B8]">Kanıt Adımları ({proofSteps.length} kardeş özet)</div>
            <div className="max-h-40 space-y-1.5 overflow-y-auto rounded-lg border border-[#1C3156] bg-[#060D1B] p-3 font-mono text-[11px]">
              {proofSteps.length === 0 ? (
                <div className="text-[#64748B]">Tek yaprak mevcut; ek kardeş hash gerekmiyor.</div>
              ) : (
                proofSteps.map((step, i) => (
                  <div key={i} className="flex items-center justify-between gap-2 text-[#CBD5E1]">
                    <span className="text-[#64748B] shrink-0">
                      Adım {i + 1} · {step.isLeftSibling ? 'SOL' : 'SAĞ'}
                    </span>
                    <span className="truncate">{step.siblingHex}</span>
                  </div>
                ))
              )}
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}
