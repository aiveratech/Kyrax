import { useState } from 'react';
import { RotateCcw, FastForward, AlertTriangle, ShieldCheck } from 'lucide-react';

type Phase = 'Prepare' | 'PreCommit' | 'Commit';
type BlockChoice = 'Blok A (0xa1…)' | 'Blok B (0xb2…)';

interface VoteRecord {
  phase: Phase;
  voter: string;
  block: BlockChoice;
}

interface EvidenceEntry {
  voter: string;
  phase: Phase;
  first: BlockChoice;
  conflicting: BlockChoice;
}

const VALIDATORS = ['V1', 'V2', 'V3', 'V4', 'V5'];
const QUORUM = Math.floor((2 * VALIDATORS.length) / 3) + 1; // 4 of 5

export function ConsensusRoundRunner() {
  const [height, setHeight] = useState(1241);
  const [round, setRound] = useState(0);
  const [phase, setPhase] = useState<Phase>('Prepare');
  const [votes, setVotes] = useState<VoteRecord[]>([]);
  const [lockedBlock, setLockedBlock] = useState<BlockChoice | null>(null);
  const [finalizedBlock, setFinalizedBlock] = useState<BlockChoice | null>(null);
  const [evidence, setEvidence] = useState<EvidenceEntry[]>([]);
  const [log, setLog] = useState<string[]>([
    `Yükseklik #1241 · Round 0 başlatıldı. Quorum eşiği Q = ${QUORUM}/${VALIDATORS.length}.`,
  ]);

  function pushLog(msg: string) {
    setLog((prev) => [msg, ...prev.slice(0, 7)]);
  }

  function castVote(voter: string, block: BlockChoice) {
    if (finalizedBlock) {
      pushLog(`Blok zaten kesinleşti (${finalizedBlock}). Yeni yükseklik başlatın.`);
      return;
    }

    const existing = votes.find((v) => v.phase === phase && v.voter === voter);
    if (existing) {
      if (existing.block !== block) {
        setEvidence((prev) => [
          { voter, phase, first: existing.block, conflicting: block },
          ...prev,
        ]);
        pushLog(`EQUIVOCATION: ${voter}, ${phase} aşamasında ${existing.block} ve ${block} için çifte oy verdi — kanıt kaydedildi.`);
      } else {
        pushLog(`${voter} zaten ${phase} aşamasında ${block} oyu vermişti.`);
      }
      return;
    }

    // Locked-block rule enforcement mirroring ConsensusRoundState::record_vote
    if (phase !== 'Prepare' && lockedBlock && block !== lockedBlock) {
      pushLog(`REDDEDİLDİ (LockedBlockViolation): ${voter} oyu (${block}), kilitli blokla (${lockedBlock}) çelişiyor.`);
      return;
    }

    const nextVotes = [...votes, { phase, voter, block }];
    setVotes(nextVotes);
    const tally = nextVotes.filter((v) => v.phase === phase && v.block === block).length;
    pushLog(`${voter} → ${phase}: ${block} (${tally}/${QUORUM})`);

    if (tally >= QUORUM) {
      if (phase === 'Prepare') {
        if (!lockedBlock) {
          setLockedBlock(block);
          pushLog(`QUORUM: ${block} için Prepare kilitlendi (locked_hash ayarlandı).`);
        }
      } else if (phase === 'Commit') {
        setFinalizedBlock(block);
        pushLog(`FINALIZED: #${height} yükseklikte ${block} geri döndürülemez biçimde kesinleşti.`);
      }
    }
  }

  function advancePhaseOrRound() {
    if (finalizedBlock) {
      setHeight((h) => h + 1);
      setRound(0);
      setPhase('Prepare');
      setVotes([]);
      setLockedBlock(null);
      setFinalizedBlock(null);
      setEvidence([]);
      pushLog(`Yeni yükseklik #${height + 1} · Round 0 başlatıldı.`);
      return;
    }
    if (phase === 'Prepare') {
      setPhase('PreCommit');
      pushLog(`Aşama ilerletildi → PreCommit`);
    } else if (phase === 'PreCommit') {
      setPhase('Commit');
      pushLog(`Aşama ilerletildi → Commit`);
    } else {
      const nextRound = round + 1;
      setRound(nextRound);
      setPhase('Prepare');
      setVotes([]);
      pushLog(`Timeout! Round ${nextRound} başlatıldı (locked_block korundu: ${lockedBlock ?? 'yok'}).`);
    }
  }

  function reset() {
    setRound(0);
    setPhase('Prepare');
    setVotes([]);
    setLockedBlock(null);
    setFinalizedBlock(null);
    setEvidence([]);
    setLog([`Yükseklik #${height} · Round 0 sıfırlandı. Quorum eşiği Q = ${QUORUM}/${VALIDATORS.length}.`]);
  }

  const countA = votes.filter((v) => v.phase === phase && v.block === 'Blok A (0xa1…)').length;
  const countB = votes.filter((v) => v.phase === phase && v.block === 'Blok B (0xb2…)').length;

  return (
    <section className="rounded-xl border border-[#1C3156] bg-[#0A1428] overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-[#1C3156] px-6 py-4">
        <div>
          <div className="text-xs font-medium text-[#67E8F9]">Phase 4 Prototip · ConsensusRoundState (DEMO)</div>
          <h2 className="mt-1 text-lg font-semibold text-white">Etkileşimli Tur Durum Makinesi Simülatörü</h2>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={advancePhaseOrRound}
            className="inline-flex items-center gap-1.5 rounded-lg bg-[#1E6FFF] px-3.5 py-2 text-xs font-medium text-white hover:bg-[#3B82FF] whitespace-nowrap shrink-0 cursor-pointer"
          >
            <FastForward className="h-3.5 w-3.5" />
            {finalizedBlock ? 'Sonraki Blok' : phase === 'Commit' ? 'Timeout (Sonraki Round)' : 'Sonraki Aşama'}
          </button>
          <button
            type="button"
            onClick={reset}
            className="inline-flex items-center gap-1.5 rounded-lg border border-[#2B4675] bg-[#0D1B33] px-3 py-2 text-xs font-medium text-[#E2E8F0] hover:border-[#3B82FF] whitespace-nowrap shrink-0 cursor-pointer"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            Sıfırla
          </button>
        </div>
      </div>

      <div className="grid grid-cols-1 gap-6 p-6 lg:grid-cols-12">
        <div className="space-y-4 lg:col-span-7">
          <div className="grid grid-cols-2 gap-px overflow-hidden rounded-lg border border-[#1C3156] bg-[#1C3156] sm:grid-cols-4">
            <StateCell label="Yükseklik / Tur" value={`#${height} · R${round}`} />
            <StateCell label="Aktif Aşama" value={phase} />
            <StateCell label="Kilitli Blok" value={lockedBlock ? lockedBlock.slice(0, 6) : 'Yok'} />
            <StateCell label="Finality" value={finalizedBlock ? finalizedBlock.slice(0, 6) : 'Bekliyor'} />
          </div>

          <div className="space-y-2">
            {VALIDATORS.map((v) => {
              const myVote = votes.find((item) => item.phase === phase && item.voter === v);
              const flagged = evidence.some((e) => e.voter === v);
              return (
                <div
                  key={v}
                  className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-[#1C3156] bg-[#0D1B33]/60 px-4 py-2.5 text-xs"
                >
                  <div className="flex items-center gap-3">
                    <span className="font-mono font-semibold text-white">{v}</span>
                    {flagged ? (
                      <span className="inline-flex items-center gap-1 text-amber-400">
                        <AlertTriangle className="h-3.5 w-3.5" />
                        Equivocation Kanıtlı
                      </span>
                    ) : myVote ? (
                      <span className="text-[#67E8F9]">{phase}: {myVote.block}</span>
                    ) : (
                      <span className="text-[#64748B]">Oy bekliyor</span>
                    )}
                  </div>
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => castVote(v, 'Blok A (0xa1…)')}
                      className="rounded border border-[#2B4675] bg-[#060D1B] px-2.5 py-1 font-mono text-[11px] text-[#67E8F9] hover:border-[#3B82FF] cursor-pointer"
                    >
                      Blok A
                    </button>
                    <button
                      type="button"
                      onClick={() => castVote(v, 'Blok B (0xb2…)')}
                      className="rounded border border-[#2B4675] bg-[#060D1B] px-2.5 py-1 font-mono text-[11px] text-amber-300 hover:border-amber-400 cursor-pointer"
                    >
                      Blok B
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
          <div className="flex items-center justify-between text-xs text-[#94A3B8] font-mono tabular-nums">
            <span>Blok A oyları ({phase}): {countA} / {QUORUM}</span>
            <span>Blok B oyları ({phase}): {countB} / {QUORUM}</span>
          </div>
        </div>

        <div className="space-y-4 lg:col-span-5">
          <div className="rounded-lg border border-[#1C3156] bg-[#060D1B] p-4 space-y-2">
            <div className="flex items-center justify-between text-xs font-semibold text-white">
              <span>Equivocation Kanıt Deposu</span>
              <span className="font-mono text-[#67E8F9]">{evidence.length}</span>
            </div>
            {evidence.length === 0 ? (
              <div className="flex items-center gap-1.5 text-xs text-[#94A3B8]">
                <ShieldCheck className="h-3.5 w-3.5 text-emerald-400" />
                Henüz çifte oy tespit edilmedi.
              </div>
            ) : (
              <div className="space-y-1.5 text-[11px] font-mono text-amber-300">
                {evidence.map((e, i) => (
                  <div key={i}>
                    {e.voter} ({e.phase}): {e.first} vs {e.conflicting}
                  </div>
                ))}
              </div>
            )}
          </div>

          <div className="rounded-lg border border-[#1C3156] bg-[#060D1B] p-4 space-y-2">
            <div className="text-xs font-semibold text-white">Durum Geçiş Günlüğü</div>
            <div className="max-h-48 space-y-1.5 overflow-y-auto font-mono text-[11px] leading-relaxed text-[#CBD5E1]">
              {log.map((entry, idx) => (
                <div key={idx}>{entry}</div>
              ))}
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}

function StateCell({ label, value }: { label: string; value: string }) {
  return (
    <div className="bg-[#0D1B33] px-3.5 py-2.5">
      <div className="text-[11px] text-[#94A3B8]">{label}</div>
      <div className="mt-1 font-mono text-xs font-semibold text-white tabular-nums">{value}</div>
    </div>
  );
}
