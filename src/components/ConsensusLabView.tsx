import { useEffect, useState } from 'react';
import { Play, ShieldCheck, AlertTriangle } from 'lucide-react';
import { CONSENSUS_COMPARISON, CONSENSUS_DESIGN_QUESTIONS, SCENARIO_LIST } from '../data/architectureData';
import { ConsensusRoundRunner } from './ConsensusRoundRunner';
import type { ApiEnvelope, ConsensusScenarioId, ConsensusSimulationResult } from '../types/kyrax';

export function ConsensusLabView() {
  const [scenarioId, setScenarioId] = useState<ConsensusScenarioId>('normal');
  const [validatorCount, setValidatorCount] = useState<number>(7);
  const [result, setResult] = useState<ConsensusSimulationResult | null>(null);
  const [loading, setLoading] = useState(false);

  async function runSimulation(targetScenario = scenarioId, count = validatorCount) {
    setLoading(true);
    try {
      const res = await fetch('/api/v1/consensus/simulate', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ scenarioId: targetScenario, totalValidators: count }),
      });
      if (res.ok) {
        const json = (await res.json()) as ApiEnvelope<ConsensusSimulationResult>;
        setResult(json.data);
      }
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    void runSimulation('normal', 7);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const fMax = Math.floor((validatorCount - 1) / 3);
  const quorum = Math.floor((2 * validatorCount) / 3) + 1;

  return (
    <div className="space-y-8">
      <div className="border-b border-[#1C3156] pb-5">
        <div className="text-xs font-medium text-[#67E8F9]">
          Araştırma Alanı · Özgün Algoritma Henüz Üretim İçin Doğrulanmadı
        </div>
        <h1 className="mt-1 text-2xl font-bold text-white">KYRAX Konsensüs Laboratuvarı</h1>
        <p className="mt-1 max-w-3xl text-sm text-[#94A3B8]">
          11 zorunlu hata ve saldırı senaryosunu kısmi senkronizasyon BFT quorum modeli (Q = ⌊2n/3⌋ + 1) üzerinde simüle edin ve klasik protokol aileleriyle karşılaştırın.
        </p>
      </div>

      {/* Interactive Fault Simulator */}
      <section className="grid grid-cols-1 gap-6 lg:grid-cols-12">
        <div className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-6 space-y-5 lg:col-span-4">
          <h2 className="text-base font-semibold text-white">Simülasyon Senaryosu Seç</h2>

          <div>
            <label htmlFor="validator-range" className="flex items-center justify-between text-xs text-[#94A3B8]">
              <span>Validator Sayısı (n)</span>
              <span className="font-mono text-[#67E8F9] tabular-nums">{validatorCount} · Q={quorum} · f_max={fMax}</span>
            </label>
            <input
              id="validator-range"
              type="range"
              min={4}
              max={25}
              value={validatorCount}
              onChange={(e) => {
                const v = Number(e.target.value);
                setValidatorCount(v);
              }}
              className="mt-2 w-full accent-[#1E6FFF] cursor-pointer"
            />
          </div>

          <div className="space-y-1.5 max-h-[340px] overflow-y-auto pr-1">
            {SCENARIO_LIST.map((s) => (
              <button
                key={s.id}
                type="button"
                onClick={() => {
                  setScenarioId(s.id);
                  void runSimulation(s.id, validatorCount);
                }}
                className={`flex w-full items-center justify-between rounded-lg border px-3.5 py-2.5 text-left text-xs transition-colors cursor-pointer ${
                  scenarioId === s.id
                    ? 'border-[#3B82FF] bg-[#1E6FFF]/15 text-white'
                    : 'border-[#1C3156]/80 bg-[#0D1B33]/50 text-[#CBD5E1] hover:border-[#2B4675] hover:text-white'
                }`}
              >
                <span className="font-medium">{s.label}</span>
                <span className="text-[11px] text-[#64748B] whitespace-nowrap">{s.group}</span>
              </button>
            ))}
          </div>

          <button
            type="button"
            onClick={() => void runSimulation(scenarioId, validatorCount)}
            disabled={loading}
            className="inline-flex w-full items-center justify-center gap-2 rounded-lg bg-[#1E6FFF] px-4 py-2.5 text-sm font-medium text-white transition-colors hover:bg-[#3B82FF] disabled:opacity-60 cursor-pointer"
          >
            <Play className="h-4 w-4" />
            {loading ? 'Çalıştırılıyor…' : 'Simülasyonu Çalıştır'}
          </button>
        </div>

        {/* Simulation Result Panel */}
        <div className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-6 space-y-6 lg:col-span-8">
          {result ? (
            <>
              <div className="flex flex-wrap items-start justify-between gap-4 border-b border-[#1C3156] pb-4">
                <div>
                  <div className="text-xs font-medium text-[#67E8F9]">SIMÜLASYON ÇIKTISI · {result.scenarioId}</div>
                  <h2 className="mt-1 text-xl font-semibold text-white">{result.title}</h2>
                </div>
                <div className="flex items-center gap-2 text-xs text-[#E2E8F0]">
                  {result.safetyPreserved ? (
                    <ShieldCheck className="h-4 w-4 text-emerald-400" />
                  ) : (
                    <AlertTriangle className="h-4 w-4 text-amber-400" />
                  )}
                  <span>{result.safetyPreserved ? 'Safety Korundu' : 'Safety Riski'}</span>
                </div>
              </div>

              <div className="grid grid-cols-2 gap-px overflow-hidden rounded-lg border border-[#1C3156] bg-[#1C3156] sm:grid-cols-4">
                <SmallMetric label="Safety" value={result.safetyPreserved ? 'Korundu' : 'İhlal'} />
                <SmallMetric label="Liveness" value={result.livenessPreserved ? 'Aktif' : 'Duraklatıldı'} />
                <SmallMetric label="Finality" value={result.finalityAchieved ? 'Kesinleşti' : 'Bekliyor'} />
                <SmallMetric label="Oy / Quorum" value={`${result.votesCollected} / ${result.quorumThreshold}`} />
              </div>

              {/* Clean Quorum SVG Visualization */}
              <div className="rounded-lg border border-[#1C3156] bg-[#060D1B] p-4">
                <div className="mb-2 flex items-center justify-between text-xs text-[#94A3B8]">
                  <span>Doğrulayıcı Quorum Dağılımı (n = {result.totalValidators})</span>
                  <span className="font-mono tabular-nums">Eşik Q = {result.quorumThreshold}</span>
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {Array.from({ length: result.totalValidators }, (_, idx) => {
                    const isFault = idx >= result.totalValidators - result.faultyOrOffline;
                    const isVote = !isFault && idx < result.votesCollected;
                    return (
                      <div
                        key={idx}
                        title={`val-${idx + 1}: ${isFault ? 'Hatalı / Çevrimdışı' : isVote ? 'Geçerli Oy' : 'Beklemede'}`}
                        className={`flex h-9 w-9 items-center justify-center rounded border font-mono text-[11px] tabular-nums ${
                          isFault
                            ? 'border-amber-500/50 bg-amber-500/15 text-amber-300'
                            : isVote
                            ? 'border-[#3B82FF]/70 bg-[#1E6FFF]/25 text-[#67E8F9]'
                            : 'border-[#1C3156] bg-[#0A1428] text-[#64748B]'
                        }`}
                      >
                        V{idx + 1}
                      </div>
                    );
                  })}
                </div>
                <div className="mt-3 flex flex-wrap gap-4 text-[11px] text-[#94A3B8]">
                  <span>Mavi: Geçerli oy</span>
                  <span>Kehribar: Hatalı / çevrimdışı / bölünmüş</span>
                </div>
              </div>

              <div className="space-y-3 text-sm">
                <p className="leading-relaxed text-[#E2E8F0]">{result.outcomeSummary}</p>
                <p className="text-xs text-[#94A3B8]">
                  <span className="font-medium text-[#67E8F9]">Önleme Mekanizması:</span> {result.mitigationMechanism}
                </p>
              </div>

              <div className="space-y-2 border-t border-[#1C3156] pt-4">
                <h3 className="text-xs font-semibold text-[#94A3B8]">Simülasyon Tur Günlüğü</h3>
                <div className="divide-y divide-[#1C3156]/60">
                  {result.rounds.map((r, i) => (
                    <div key={i} className="flex flex-col gap-1 py-2.5 text-xs sm:flex-row sm:items-center sm:justify-between">
                      <div className="flex items-center gap-3">
                        <span className="font-mono text-[#67E8F9] tabular-nums">R{r.round}</span>
                        <span className="font-medium text-white">{r.phase}</span>
                        <span className="text-[#94A3B8]">{r.detail}</span>
                      </div>
                      <span
                        className={`font-mono shrink-0 ${
                          r.status === 'BLOCKED'
                            ? 'text-amber-400'
                            : r.status === 'WARN'
                            ? 'text-[#67E8F9]'
                            : 'text-emerald-400'
                        }`}
                      >
                        {r.status}
                      </span>
                    </div>
                  ))}
                </div>
              </div>
            </>
          ) : (
            <div className="py-12 text-center text-sm text-[#94A3B8]">Simülasyon hazırlanıyor…</div>
          )}
        </div>
      </section>

      {/* Interactive Phase 4 Round State Machine */}
      <ConsensusRoundRunner />

      {/* Comparative Analysis Matrix */}
      <section className="overflow-hidden rounded-xl border border-[#1C3156] bg-[#0A1428]">
        <div className="border-b border-[#1C3156] px-6 py-4">
          <h2 className="text-lg font-semibold text-white">Konsensüs Aileleri Karşılaştırma Matrisi</h2>
          <p className="text-xs text-[#94A3B8]">Araştırma referansı — kopyalama değil güvenlik ve sınır analizi</p>
        </div>
        <div className="overflow-x-auto">
          <table className="w-full text-left text-sm">
            <thead className="border-b border-[#1C3156] text-xs font-medium text-[#94A3B8]">
              <tr>
                <th className="px-6 py-3">Protokol Ailesi</th>
                <th className="px-4 py-3">Ağ Modeli</th>
                <th className="px-4 py-3">Finality</th>
                <th className="px-4 py-3">Hata Toleransı</th>
                <th className="px-4 py-3">Karmaşıklık</th>
                <th className="px-6 py-3">Temel Denge (Trade-off)</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[#1C3156]/60 text-xs">
              {CONSENSUS_COMPARISON.map((row) => (
                <tr key={row.family} className="hover:bg-[#112240]/50">
                  <td className="px-6 py-3.5 font-medium text-white whitespace-nowrap">{row.family}</td>
                  <td className="px-4 py-3.5 text-[#CBD5E1] whitespace-nowrap">{row.network}</td>
                  <td className="px-4 py-3.5 text-[#67E8F9] whitespace-nowrap">{row.finality}</td>
                  <td className="px-4 py-3.5 font-mono text-[#E2E8F0] whitespace-nowrap">{row.tolerance}</td>
                  <td className="px-4 py-3.5 font-mono text-[#94A3B8] whitespace-nowrap">{row.complexity}</td>
                  <td className="px-6 py-3.5 text-[#94A3B8]">{row.tradeoff}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      {/* Phase 2: 10 Core Consensus Design Questions */}
      <section className="overflow-hidden rounded-xl border border-[#1C3156] bg-[#0A1428]">
        <div className="border-b border-[#1C3156] px-6 py-4">
          <div className="text-xs font-medium text-[#67E8F9]">Phase 2 Araştırma Taslağı · ADR-0004</div>
          <h2 className="mt-1 text-lg font-semibold text-white">10 Temel Konsensüs Tasarım Sorusu ve Yanıtları</h2>
        </div>
        <div className="overflow-x-auto">
          <table className="w-full text-left text-sm">
            <thead className="border-b border-[#1C3156] text-xs font-medium text-[#94A3B8]">
              <tr>
                <th className="px-6 py-3">#</th>
                <th className="px-4 py-3">Tasarım Sorusu</th>
                <th className="px-4 py-3">Phase 2 Taslak Yaklaşım</th>
                <th className="px-6 py-3">Açık Araştırma Riski</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[#1C3156]/60 text-xs">
              {CONSENSUS_DESIGN_QUESTIONS.map((item) => (
                <tr key={item.id} className="hover:bg-[#112240]/50">
                  <td className="px-6 py-3.5 font-mono text-[#67E8F9] tabular-nums">{String(item.id).padStart(2, '0')}</td>
                  <td className="px-4 py-3.5 font-medium text-white">{item.question}</td>
                  <td className="px-4 py-3.5 text-[#CBD5E1]">{item.approach}</td>
                  <td className="px-6 py-3.5 text-[#94A3B8]">{item.openRisk}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
    </div>
  );
}

function SmallMetric({ label, value }: { label: string; value: string }) {
  return (
    <div className="bg-[#0D1B33] px-4 py-3">
      <div className="text-[11px] text-[#94A3B8]">{label}</div>
      <div className="mt-1 font-mono text-sm font-semibold text-white tabular-nums">{value}</div>
    </div>
  );
}
