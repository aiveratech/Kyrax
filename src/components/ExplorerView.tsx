import { useEffect, useState } from 'react';
import { Search, ArrowLeft, Download, FlaskConical } from 'lucide-react';
import type {
  ApiEnvelope,
  DataSourceMode,
  NetworkOverview,
  SimulatedAccount,
  SimulatedBlock,
  SimulatedTransaction,
  SimulatedValidator,
} from '../types/kyrax';

interface ExplorerViewProps {
  dataSource: DataSourceMode;
  blocks: SimulatedBlock[];
  transactions: SimulatedTransaction[];
  validators: SimulatedValidator[];
  initialSubTab?: 'blocks' | 'transactions' | 'validators' | 'accounts';
  initialSelectedBlock?: SimulatedBlock | null;
}

export function ExplorerView({
  dataSource,
  blocks,
  transactions,
  validators,
  initialSubTab = 'blocks',
  initialSelectedBlock = null,
}: ExplorerViewProps) {
  const [subTab, setSubTab] = useState<'blocks' | 'transactions' | 'validators' | 'accounts'>(initialSubTab);
  const [query, setQuery] = useState('');
  const [selectedBlock, setSelectedBlock] = useState<SimulatedBlock | null>(initialSelectedBlock);
  const [selectedTx, setSelectedTx] = useState<SimulatedTransaction | null>(null);
  const [selectedValidator, setSelectedValidator] = useState<SimulatedValidator | null>(null);
  const [accountLookup, setAccountLookup] = useState<SimulatedAccount | null>(null);
  const [accountError, setAccountError] = useState<string | null>(null);
  const [loadingAccount, setLoadingAccount] = useState(false);
  const [unifiedSearchMsg, setUnifiedSearchMsg] = useState<string | null>(null);

  const [isSimulationView, setIsSimulationView] = useState(false);
  const [simData, setSimData] = useState<{
    network: NetworkOverview;
    blocks: SimulatedBlock[];
    transactions: SimulatedTransaction[];
    validators: SimulatedValidator[];
  } | null>(null);
  const [loadingSim, setLoadingSim] = useState(false);
  const [simError, setSimError] = useState<string | null>(null);

  useEffect(() => {
    setSubTab(initialSubTab);
  }, [initialSubTab]);

  useEffect(() => {
    if (initialSelectedBlock) {
      setIsSimulationView(false);
      setSelectedBlock(initialSelectedBlock);
      setSubTab('blocks');
    }
  }, [initialSelectedBlock]);

  const activeBlocks = isSimulationView && simData ? simData.blocks : blocks;
  const activeTransactions = isSimulationView && simData ? simData.transactions : transactions;
  const activeValidators = isSimulationView && simData ? simData.validators : validators;
  const effectiveDataSource: DataSourceMode = isSimulationView ? 'SIMULATED' : dataSource;

  async function loadSimulationDataset() {
    setLoadingSim(true);
    setSimError(null);
    try {
      const res = await fetch('/api/v1/simulation/dataset');
      if (!res.ok) throw new Error('Simülasyon veri kümesi yüklenemedi.');
      const json = (await res.json()) as ApiEnvelope<{
        network: NetworkOverview;
        blocks: SimulatedBlock[];
        transactions: SimulatedTransaction[];
        validators: SimulatedValidator[];
      }>;
      setSimData(json.data);
      setIsSimulationView(true);
      setSelectedBlock(null);
      setSelectedTx(null);
      setSelectedValidator(null);
      setAccountLookup(null);
      setAccountError(null);
      setUnifiedSearchMsg(null);
    } catch (err) {
      setSimError(err instanceof Error ? err.message : 'Simülasyon verisi alınamadı.');
    } finally {
      setLoadingSim(false);
    }
  }

  function exitSimulationView() {
    setIsSimulationView(false);
    setSelectedBlock(null);
    setSelectedTx(null);
    setSelectedValidator(null);
    setAccountLookup(null);
    setAccountError(null);
    setUnifiedSearchMsg(null);
  }

  async function inspectAddress(address: string) {
    const trimmed = address.trim();
    if (!trimmed) return;
    setSubTab('accounts');
    setSelectedBlock(null);
    setSelectedTx(null);
    setSelectedValidator(null);
    setLoadingAccount(true);
    setAccountError(null);
    try {
      const endpoint = isSimulationView
        ? `/api/v1/simulation/accounts/${encodeURIComponent(trimmed)}`
        : `/api/v1/accounts/${encodeURIComponent(trimmed)}`;
      const res = await fetch(endpoint);
      if (!res.ok) {
        const body = await res.json().catch(() => null);
        setAccountLookup(null);
        setAccountError(
          body?.message ??
            (isSimulationView
              ? 'Adres simülasyon kayıtlarında bulunamadı.'
              : 'Adres sorgulanamadı (canlı RPC bağlı değil veya kayıt bulunamadı).')
        );
      } else {
        const json = (await res.json()) as ApiEnvelope<SimulatedAccount>;
        setAccountLookup(json.data);
      }
    } catch {
      setAccountError('API bağlantısı kurulamadı.');
    } finally {
      setLoadingAccount(false);
    }
  }

  async function runUnifiedSearch() {
    const trimmed = query.trim();
    if (!trimmed) {
      setUnifiedSearchMsg(null);
      return;
    }
    try {
      const endpoint = isSimulationView
        ? `/api/v1/simulation/search?q=${encodeURIComponent(trimmed)}`
        : `/api/v1/search?q=${encodeURIComponent(trimmed)}`;
      const res = await fetch(endpoint);
      if (!res.ok) return;
      const json = (await res.json()) as ApiEnvelope<{
        blocks: SimulatedBlock[];
        transactions: SimulatedTransaction[];
        validators: SimulatedValidator[];
      }>;
      const { blocks: foundB, transactions: foundT, validators: foundV } = json.data;
      setUnifiedSearchMsg(
        `API (${json.dataSource}) sonuçları: ${foundB.length} blok · ${foundT.length} işlem · ${foundV.length} validator`
      );
      if (foundB.length === 1 && foundT.length === 0 && foundV.length === 0) {
        setSubTab('blocks');
        setSelectedBlock(foundB[0]);
      } else if (foundV.length === 1 && foundB.length === 0 && foundT.length === 0) {
        setSubTab('validators');
        setSelectedValidator(foundV[0]);
      }
    } catch {
      setUnifiedSearchMsg('Arama API çağrısı başarısız oldu.');
    }
  }

  function exportCurrentViewJson() {
    const payload =
      subTab === 'blocks'
        ? filteredBlocks
        : subTab === 'transactions'
        ? filteredTxs
        : subTab === 'validators'
        ? filteredValidators
        : accountLookup;
    const blob = new Blob(
      [
        JSON.stringify(
          { dataSource: effectiveDataSource, isLiveBlockchain: false, view: subTab, data: payload },
          null,
          2
        ),
      ],
      { type: 'application/json' }
    );
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    const exportTag =
      effectiveDataSource === 'LIVE_LOCAL_DEVNET'
        ? 'live-devnet'
        : effectiveDataSource === 'SIMULATED'
        ? 'simulated'
        : 'disconnected';
    link.download = `kyrax-${exportTag}-${subTab}.json`;
    document.body.appendChild(link);
    link.click();
    link.remove();
    URL.revokeObjectURL(url);
  }

  const normalized = query.trim().toLowerCase();
  const filteredBlocks = activeBlocks.filter(
    (b) =>
      !normalized ||
      String(b.height).includes(normalized) ||
      b.hash.toLowerCase().includes(normalized) ||
      b.proposerLabel.toLowerCase().includes(normalized)
  );
  const filteredTxs = activeTransactions.filter(
    (t) =>
      !normalized ||
      t.hash.toLowerCase().includes(normalized) ||
      t.sender.toLowerCase().includes(normalized) ||
      t.recipient.toLowerCase().includes(normalized)
  );
  const filteredValidators = activeValidators.filter(
    (v) =>
      !normalized ||
      v.label.toLowerCase().includes(normalized) ||
      v.id.toLowerCase().includes(normalized) ||
      v.address.toLowerCase().includes(normalized)
  );

  return (
    <div className="space-y-6">
      <div className="flex flex-col gap-4 border-b border-[#1C3156] pb-5 md:flex-row md:items-end md:justify-between">
        <div>
          <div
            className={`text-xs font-medium ${
              effectiveDataSource === 'LIVE_LOCAL_DEVNET'
                ? 'text-emerald-400'
                : effectiveDataSource === 'SIMULATED'
                ? 'text-[#67E8F9]'
                : 'text-amber-300'
            }`}
          >
            {effectiveDataSource === 'LIVE_LOCAL_DEVNET'
              ? 'LIVE_LOCAL_DEVNET · Yerel Rust Node RPC (RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE)'
              : effectiveDataSource === 'SIMULATED'
              ? 'SIMULATED · Ayrı Eğitim/Test Örneği (/api/v1/simulation/* — Gerçek Zincir Değil)'
              : 'DISCONNECTED · Canlı Rust Node Bağlı Değil (Zincir Verisi Sunulmuyor)'}
          </div>
          <h1 className="mt-1 text-2xl font-bold text-white">KYRAX Block Explorer</h1>
          <p className="mt-1 text-sm text-[#94A3B8]">
            {isSimulationView
              ? 'Şu anda yalnızca /api/v1/simulation/* kaynaklı örnek simülasyon verileri görüntülenmektedir.'
              : 'Çekirdek görünümler yalnızca doğrulanmış yerel Rust node RPC verilerini (/api/v1/*) gösterir.'}
          </p>
        </div>

        {/* Interactive segmented filter tabs */}
        <div className="flex flex-wrap items-center gap-2">
          {!isSimulationView ? (
            <button
              type="button"
              onClick={() => void loadSimulationDataset()}
              disabled={loadingSim}
              className="inline-flex items-center gap-1.5 rounded-lg border border-[#2B4675] bg-[#0A1428] px-3 py-1.5 text-xs font-medium text-[#67E8F9] transition-colors hover:border-[#3B82FF] hover:text-white disabled:opacity-60 whitespace-nowrap shrink-0 cursor-pointer"
            >
              <FlaskConical className="h-3.5 w-3.5" />
              {loadingSim ? 'Yükleniyor…' : 'Simülasyon Örneğini Yükle (SIMULATED)'}
            </button>
          ) : (
            <button
              type="button"
              onClick={exitSimulationView}
              className="inline-flex items-center gap-1.5 rounded-lg border border-amber-500/50 bg-amber-500/10 px-3 py-1.5 text-xs font-medium text-amber-200 transition-colors hover:bg-amber-500/20 whitespace-nowrap shrink-0 cursor-pointer"
            >
              Canlı/Bağlı Görünüme Dön ({dataSource})
            </button>
          )}
          <div className="flex items-center gap-1 rounded-lg border border-[#1C3156] bg-[#0A1428] p-1 overflow-x-auto">
          {(
            [
              ['blocks', 'Bloklar'],
              ['transactions', 'İşlemler'],
              ['validators', 'Doğrulayıcılar'],
              ['accounts', 'Adres'],
            ] as const
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              onClick={() => {
                setSubTab(id);
                setSelectedBlock(null);
                setSelectedTx(null);
                setSelectedValidator(null);
              }}
              className={`rounded-md px-3 py-1.5 text-xs font-medium transition-colors whitespace-nowrap shrink-0 cursor-pointer ${
                subTab === id
                  ? 'bg-[#1E6FFF] text-white'
                  : 'text-[#94A3B8] hover:text-white'
              }`}
            >
              {label}
            </button>
          ))}
          </div>
        </div>
      </div>

      {simError && (
        <div className="rounded-lg border border-amber-500/40 bg-amber-500/10 px-4 py-2.5 text-xs text-amber-200">
          {simError}
        </div>
      )}

      {/* Search bar */}
      <div className="flex flex-col gap-3 sm:flex-row">
        <div className="relative flex-1">
          <Search className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-[#64748B]" />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && query.trim().startsWith('kyx1_')) {
                void inspectAddress(query);
              }
            }}
            placeholder={
              subTab === 'accounts'
                ? 'kyx1_... simülasyon adresi girin ve Ara butonuna basın'
                : 'Blok yüksekliği, hash veya doğrulayıcı ara…'
            }
            className="w-full rounded-lg border border-[#1C3156] bg-[#0A1428] py-2.5 pl-10 pr-4 text-sm text-white placeholder-[#64748B] focus:border-[#3B82FF] focus:outline-none"
          />
        </div>
        {subTab === 'accounts' ? (
          <button
            type="button"
            onClick={() => void inspectAddress(query)}
            className="rounded-lg bg-[#1E6FFF] px-5 py-2.5 text-sm font-medium text-white transition-colors hover:bg-[#3B82FF] whitespace-nowrap shrink-0 cursor-pointer"
          >
            Adres Sorgula
          </button>
        ) : (
          <button
            type="button"
            onClick={() => void runUnifiedSearch()}
            className="rounded-lg border border-[#2B4675] bg-[#0A1428] px-4 py-2.5 text-xs font-medium text-[#E2E8F0] transition-colors hover:border-[#3B82FF] hover:text-white whitespace-nowrap shrink-0 cursor-pointer"
          >
            API Ara
          </button>
        )}
        <button
          type="button"
          onClick={exportCurrentViewJson}
          className="inline-flex items-center justify-center gap-1.5 rounded-lg border border-[#2B4675] bg-[#0A1428] px-4 py-2.5 text-xs font-medium text-[#67E8F9] transition-colors hover:border-[#3B82FF] hover:text-white whitespace-nowrap shrink-0 cursor-pointer"
        >
          <Download className="h-3.5 w-3.5" />
          JSON Dışa Aktar
        </button>
      </div>
      {unifiedSearchMsg && (
        <div className="text-xs text-[#67E8F9] font-mono">{unifiedSearchMsg}</div>
      )}

      {/* Block Detail */}
      {subTab === 'blocks' && selectedBlock && (
        <div className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-6 space-y-5">
          <div className="flex items-center justify-between border-b border-[#1C3156] pb-4">
            <div className="flex items-center gap-3">
              <button
                type="button"
                onClick={() => setSelectedBlock(null)}
                className="inline-flex items-center gap-1.5 text-xs font-medium text-[#67E8F9] hover:text-white cursor-pointer"
              >
                <ArrowLeft className="h-4 w-4" />
                Listeye Dön
              </button>
              <span aria-hidden="true" className="text-[#334155]">/</span>
              <h2 className="font-mono text-lg font-semibold text-white tabular-nums">
                Blok #{selectedBlock.height}
              </h2>
            </div>
            <span className="text-xs text-[#67E8F9]">{selectedBlock.finalityStatus}</span>
          </div>

          <dl className="grid grid-cols-1 gap-4 text-sm md:grid-cols-2">
            <DetailRow label="Blok Hash" value={selectedBlock.hash} mono />
            <DetailRow label="Önceki Blok Hash" value={selectedBlock.parentHash} mono />
            <DetailRow
              label="Transactions Merkle Root"
              value={selectedBlock.transactionsRoot ?? '— (Devnet QC bloğunda sunulmaz)'}
              mono
            />
            <DetailRow
              label="Deterministic State Root"
              value={selectedBlock.stateRoot ?? '— (Devnet QC bloğunda sunulmaz)'}
              mono
            />
            <DetailRow label="Önerici" value={`${selectedBlock.proposerLabel}`} />
            <DetailRow
              label="Zaman Damgası (UTC)"
              value={selectedBlock.timestamp ?? '— (Canlı QC bloğunda zaman damgası yok)'}
              mono
            />
            <DetailRow label="Round / Boyut" value={`Round ${selectedBlock.round} · ${selectedBlock.sizeBytes} bytes`} mono />
            <DetailRow label="İşlem Sayısı" value={`${selectedBlock.txCount} işlem`} mono />
          </dl>

          <div className="border-t border-[#1C3156] pt-4">
            <h3 className="mb-3 text-sm font-semibold text-white">
              Bu Bloktaki İşlemler ({effectiveDataSource})
            </h3>
            <div className="divide-y divide-[#1C3156]/60 text-xs">
              {activeTransactions
                .filter((t) => t.blockHeight === selectedBlock.height)
                .map((t) => (
                  <div key={t.hash} className="flex flex-col gap-1 py-2.5 sm:flex-row sm:items-center sm:justify-between">
                    <button
                      type="button"
                      onClick={() => {
                        setSubTab('transactions');
                        setSelectedBlock(null);
                        setSelectedTx(t);
                      }}
                      className="font-mono text-[#67E8F9] hover:underline text-left cursor-pointer"
                    >
                      {t.hash.slice(0, 22)}…
                    </button>
                    <span className="font-mono text-[#CBD5E1] tabular-nums">
                      {t.amountBaseUnits.toLocaleString('tr-TR')} base units · {t.status}
                    </span>
                  </div>
                ))}
            </div>
          </div>
        </div>
      )}

      {/* Blocks List */}
      {subTab === 'blocks' && !selectedBlock && (
        <div className="overflow-hidden rounded-xl border border-[#1C3156] bg-[#0A1428]">
          <div className="overflow-x-auto">
            <table className="w-full text-left text-sm">
              <thead className="border-b border-[#1C3156] text-xs font-medium text-[#94A3B8]">
                <tr>
                  <th className="px-5 py-3">Yükseklik</th>
                  <th className="px-4 py-3">Round</th>
                  <th className="px-4 py-3">Hash</th>
                  <th className="px-4 py-3">Önerici</th>
                  <th className="px-4 py-3 text-right">İşlem</th>
                  <th className="px-4 py-3 text-right">Boyut</th>
                  <th className="px-5 py-3 text-right">Kesinleşme</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[#1C3156]/60">
                {filteredBlocks.map((b) => (
                  <tr
                    key={b.height}
                    onClick={() => setSelectedBlock(b)}
                    className="cursor-pointer transition-colors hover:bg-[#112240]/70"
                  >
                    <td className="px-5 py-3 font-mono text-xs font-medium text-[#67E8F9] tabular-nums">#{b.height}</td>
                    <td className="px-4 py-3 font-mono text-xs text-[#94A3B8] tabular-nums">{b.round}</td>
                    <td className="px-4 py-3 font-mono text-xs text-[#CBD5E1]">{b.hash.slice(0, 14)}…{b.hash.slice(-6)}</td>
                    <td className="px-4 py-3 text-xs text-[#E2E8F0] whitespace-nowrap">{b.proposerLabel}</td>
                    <td className="px-4 py-3 text-right font-mono text-xs text-[#E2E8F0] tabular-nums">{b.txCount}</td>
                    <td className="px-4 py-3 text-right font-mono text-xs text-[#94A3B8] tabular-nums">{b.sizeBytes} B</td>
                    <td className="px-5 py-3 text-right text-xs text-[#94A3B8] whitespace-nowrap">{b.finalityStatus}</td>
                  </tr>
                ))}
                {filteredBlocks.length === 0 && (
                  <tr>
                    <td colSpan={7} className="px-6 py-8 text-center text-xs text-[#94A3B8]">
                      {effectiveDataSource === 'DISCONNECTED'
                        ? 'DISCONNECTED: Canlı Rust düğüm RPC bağlantısı yok; sahte blok gösterilmiyor.'
                        : 'Gösterilecek blok bulunamadı.'}
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {/* Transaction Detail */}
      {subTab === 'transactions' && selectedTx && (
        <div className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-6 space-y-5">
          <div className="flex items-center justify-between border-b border-[#1C3156] pb-4">
            <button
              type="button"
              onClick={() => setSelectedTx(null)}
              className="inline-flex items-center gap-1.5 text-xs font-medium text-[#67E8F9] hover:text-white cursor-pointer"
            >
              <ArrowLeft className="h-4 w-4" />
              İşlem Listesine Dön
            </button>
            <span className="text-xs text-[#94A3B8]">{selectedTx.status}</span>
          </div>
          <dl className="grid grid-cols-1 gap-4 text-sm md:grid-cols-2">
            <DetailRow label="İşlem Hash" value={selectedTx.hash} mono />
            <DetailRow label="Blok Yüksekliği" value={`#${selectedTx.blockHeight}`} mono />
            <DetailRow label="Gönderici Adresi" value={selectedTx.sender} mono onClick={() => void inspectAddress(selectedTx.sender)} />
            <DetailRow label="Alıcı Adresi" value={selectedTx.recipient} mono onClick={() => void inspectAddress(selectedTx.recipient)} />
            <DetailRow label="Miktar (Base Unit — Sembol Yok)" value={selectedTx.amountBaseUnits.toLocaleString('tr-TR')} mono />
            <DetailRow label="Ücret Birimi / Nonce" value={`${selectedTx.feeUnits} fee · nonce ${selectedTx.nonce}`} mono />
            <DetailRow label="Not" value={selectedTx.memo} />
            <DetailRow label="Zaman Damgası" value={selectedTx.timestamp} mono />
          </dl>
        </div>
      )}

      {/* Transactions List */}
      {subTab === 'transactions' && !selectedTx && (
        <div className="overflow-hidden rounded-xl border border-[#1C3156] bg-[#0A1428]">
          <div className="overflow-x-auto">
            <table className="w-full text-left text-sm">
              <thead className="border-b border-[#1C3156] text-xs font-medium text-[#94A3B8]">
                <tr>
                  <th className="px-5 py-3">İşlem Hash</th>
                  <th className="px-4 py-3">Blok</th>
                  <th className="px-4 py-3">Gönderici</th>
                  <th className="px-4 py-3">Alıcı</th>
                  <th className="px-4 py-3 text-right">Birim (Sim)</th>
                  <th className="px-5 py-3 text-right">Durum</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[#1C3156]/60">
                {filteredTxs.slice(0, 24).map((t) => (
                  <tr
                    key={t.hash}
                    onClick={() => setSelectedTx(t)}
                    className="cursor-pointer transition-colors hover:bg-[#112240]/70"
                  >
                    <td className="px-5 py-3 font-mono text-xs text-[#67E8F9]">{t.hash.slice(0, 14)}…{t.hash.slice(-6)}</td>
                    <td className="px-4 py-3 font-mono text-xs text-[#CBD5E1] tabular-nums">#{t.blockHeight}</td>
                    <td className="px-4 py-3 font-mono text-xs text-[#94A3B8]">{t.sender.slice(0, 12)}…</td>
                    <td className="px-4 py-3 font-mono text-xs text-[#94A3B8]">{t.recipient.slice(0, 12)}…</td>
                    <td className="px-4 py-3 text-right font-mono text-xs text-[#E2E8F0] tabular-nums">
                      {t.amountBaseUnits.toLocaleString('tr-TR')}
                    </td>
                    <td className={`px-5 py-3 text-right text-xs whitespace-nowrap ${t.status.startsWith('Rejected') ? 'text-amber-400' : 'text-[#94A3B8]'}`}>
                      {t.status}
                    </td>
                  </tr>
                ))}
                {filteredTxs.length === 0 && (
                  <tr>
                    <td colSpan={6} className="px-6 py-8 text-center text-xs text-[#94A3B8]">
                      {effectiveDataSource === 'LIVE_LOCAL_DEVNET'
                        ? 'Canlı devnet QC bloklarında kullanıcı işlem endeksi henüz bulunmuyor.'
                        : effectiveDataSource === 'DISCONNECTED'
                        ? 'DISCONNECTED: Canlı Rust düğüm RPC bağlantısı yok; sahte işlem gösterilmiyor.'
                        : 'Eşleşen simüle işlem bulunamadı.'}
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {/* Validator Detail */}
      {subTab === 'validators' && selectedValidator && (
        <div className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-6 space-y-5">
          <div className="flex items-center justify-between border-b border-[#1C3156] pb-4">
            <button
              type="button"
              onClick={() => setSelectedValidator(null)}
              className="inline-flex items-center gap-1.5 text-xs font-medium text-[#67E8F9] hover:text-white cursor-pointer"
            >
              <ArrowLeft className="h-4 w-4" />
              Doğrulayıcı Listesine Dön
            </button>
            <span className="text-xs text-[#67E8F9]">{selectedValidator.status}</span>
          </div>
          <h2 className="text-xl font-semibold text-white">{selectedValidator.label}</h2>
          <dl className="grid grid-cols-1 gap-4 text-sm md:grid-cols-2">
            <DetailRow label="Validator ID" value={selectedValidator.id} mono />
            <DetailRow label="Adres" value={selectedValidator.address} mono onClick={() => void inspectAddress(selectedValidator.address)} />
            <DetailRow
              label={`Oy Gücü / Pay (${effectiveDataSource})`}
              value={`${selectedValidator.votingPower.toLocaleString('tr-TR')} (%${selectedValidator.sharePercent.toFixed(1)})`}
              mono
            />
            <DetailRow
              label="Çalışma Oranı"
              value={
                selectedValidator.uptimePercent !== null
                  ? `%${selectedValidator.uptimePercent.toFixed(2)}`
                  : '— (Canlı telemetri yok)'
              }
              mono
            />
            <DetailRow
              label="Önerilen Blok"
              value={
                selectedValidator.proposedBlocks !== null
                  ? `${selectedValidator.proposedBlocks}`
                  : '—'
              }
              mono
            />
            <DetailRow label="Bölge / Yazılım" value={`${selectedValidator.regionLabel} · ${selectedValidator.softwareVersion}`} />
          </dl>
        </div>
      )}

      {/* Validators List */}
      {subTab === 'validators' && !selectedValidator && (
        <div className="overflow-hidden rounded-xl border border-[#1C3156] bg-[#0A1428]">
          <div className="overflow-x-auto">
            <table className="w-full text-left text-sm">
              <thead className="border-b border-[#1C3156] text-xs font-medium text-[#94A3B8]">
                <tr>
                  <th className="px-5 py-3">Doğrulayıcı</th>
                  <th className="px-4 py-3">Bölge</th>
                  <th className="px-4 py-3 text-right">Oy Gücü</th>
                  <th className="px-4 py-3 text-right">Pay</th>
                  <th className="px-4 py-3 text-right">Uptime</th>
                  <th className="px-5 py-3 text-right">Durum</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[#1C3156]/60">
                {filteredValidators.map((v) => (
                  <tr
                    key={v.id}
                    onClick={() => setSelectedValidator(v)}
                    className="cursor-pointer transition-colors hover:bg-[#112240]/70"
                  >
                    <td className="px-5 py-3">
                      <div className="font-medium text-white">{v.label}</div>
                      <div className="font-mono text-xs text-[#64748B]">{v.id}</div>
                    </td>
                    <td className="px-4 py-3 text-xs text-[#94A3B8] whitespace-nowrap">{v.regionLabel}</td>
                    <td className="px-4 py-3 text-right font-mono text-xs text-[#E2E8F0] tabular-nums">{v.votingPower.toLocaleString('tr-TR')}</td>
                    <td className="px-4 py-3 text-right font-mono text-xs text-[#67E8F9] tabular-nums">%{v.sharePercent.toFixed(1)}</td>
                    <td className="px-4 py-3 text-right font-mono text-xs text-[#CBD5E1] tabular-nums">
                      {v.uptimePercent !== null ? `%${v.uptimePercent.toFixed(2)}` : '—'}
                    </td>
                    <td className="px-5 py-3 text-right text-xs text-[#94A3B8] whitespace-nowrap">{v.status}</td>
                  </tr>
                ))}
                {filteredValidators.length === 0 && (
                  <tr>
                    <td colSpan={6} className="px-6 py-8 text-center text-xs text-[#94A3B8]">
                      {effectiveDataSource === 'DISCONNECTED'
                        ? 'DISCONNECTED: Canlı Rust düğüm RPC bağlantısı yok; sahte validator listesi gösterilmiyor.'
                        : 'Eşleşen doğrulayıcı bulunamadı.'}
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {/* Account Lookup */}
      {subTab === 'accounts' && (
        <div className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-6 space-y-4">
          {loadingAccount && <div className="text-sm text-[#94A3B8]">Hesap sorgulanıyor…</div>}
          {accountError && <div className="text-sm text-amber-400">{accountError}</div>}
          {!loadingAccount && !accountLookup && !accountError && (
            <div className="space-y-3">
              {activeValidators.length > 0 ? (
                <>
                  <div className="text-sm text-[#CBD5E1]">
                    {isSimulationView
                      ? 'Hızlı incelemek için simülasyon hesaplarından birini seçin:'
                      : 'Canlı devnet doğrulayıcı adreslerinden birini sorgulayın:'}
                  </div>
                  <div className="flex flex-wrap gap-2">
                    {activeValidators.slice(0, 3).map((v) => (
                      <button
                        key={v.address}
                        type="button"
                        onClick={() => void inspectAddress(v.address)}
                        className="rounded-lg border border-[#1C3156] bg-[#0D1B33] px-3 py-1.5 font-mono text-xs text-[#67E8F9] hover:border-[#3B82FF] cursor-pointer"
                      >
                        {v.label} ({v.address.slice(0, 12)}…)
                      </button>
                    ))}
                  </div>
                </>
              ) : (
                <div className="text-sm text-[#94A3B8]">
                  DISCONNECTED: Canlı düğüm RPC bağlantısı olmadığı için adres sorgusu yapılamaz. Örnek hesaplar için yukarıdan Simülasyon Örneğini yükleyin.
                </div>
              )}
            </div>
          )}
          {accountLookup && (
            <div className="space-y-5">
              <div className="border-b border-[#1C3156] pb-3">
                <div className="text-xs text-[#67E8F9]">{accountLookup.roleLabel} · {effectiveDataSource}</div>
                <div className="mt-1 break-all font-mono text-sm text-white">{accountLookup.address}</div>
              </div>
              <dl className="grid grid-cols-1 gap-4 sm:grid-cols-3">
                <DetailRow label="Bakiye (Base Units — Sembol Yok)" value={accountLookup.balanceBaseUnits.toLocaleString('tr-TR')} mono />
                <DetailRow label="Nonce (Tekrar Önleme)" value={String(accountLookup.nonce)} mono />
                <DetailRow label="Toplam İşlem" value={String(accountLookup.transactionCount)} mono />
              </dl>
              <div className="border-t border-[#1C3156] pt-4">
                <h3 className="mb-2 text-sm font-semibold text-white">İlişkili Simüle İşlemler</h3>
                {accountLookup.transactions.length === 0 ? (
                  <div className="text-xs text-[#94A3B8]">Bu hesap için henüz simüle işlem kaydı yok.</div>
                ) : (
                  <div className="divide-y divide-[#1C3156]/60 text-xs">
                    {accountLookup.transactions.slice(0, 10).map((t) => (
                      <div key={t.hash} className="flex flex-wrap items-center justify-between gap-2 py-2.5">
                        <span className="font-mono text-[#67E8F9]">{t.hash.slice(0, 20)}…</span>
                        <span className="font-mono text-[#CBD5E1] tabular-nums">
                          #{t.blockHeight} · {t.amountBaseUnits.toLocaleString('tr-TR')} units
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

function DetailRow({
  label,
  value,
  mono = false,
  onClick,
}: {
  label: string;
  value: string;
  mono?: boolean;
  onClick?: () => void;
}) {
  return (
    <div className="rounded-lg border border-[#1C3156]/80 bg-[#0D1B33]/60 px-4 py-3">
      <dt className="text-xs text-[#94A3B8]">{label}</dt>
      <dd
        className={`mt-1 break-all text-xs leading-relaxed ${mono ? 'font-mono tabular-nums' : ''} ${
          onClick ? 'cursor-pointer text-[#67E8F9] hover:underline' : 'text-[#F1F5F9]'
        }`}
        onClick={onClick}
      >
        {value}
      </dd>
    </div>
  );
}
