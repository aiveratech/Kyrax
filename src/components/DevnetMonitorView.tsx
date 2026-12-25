import { useEffect, useState } from 'react';
import { Play, Power, RefreshCw, Terminal } from 'lucide-react';
import type { ApiEnvelope, DataSourceMode } from '../types/kyrax';

interface DevnetNode {
  id: string;
  role: string;
  p2pPort: number;
  rpcPort: number;
  peers: string[];
  height: number;
  online: boolean;
  halted?: boolean;
  haltedReason?: string | null;
  status?: string;
}

export function DevnetMonitorView() {
  const [nodes, setNodes] = useState<DevnetNode[]>([]);
  const [dataSource, setDataSource] = useState<DataSourceMode>('DISCONNECTED');
  const [simOverride, setSimOverride] = useState(false);
  const [tipHeight, setTipHeight] = useState(0);
  const [log, setLog] = useState<string[]>([
    'Yerel 4-node kümesi RPC uçlarından (/api/v1/devnet/nodes) sorgulanıyor...',
  ]);

  async function refreshDevnet() {
    try {
      const r = await fetch('/api/v1/devnet/nodes');
      const json = (await r.json()) as ApiEnvelope<DevnetNode[]>;
      setDataSource(json.dataSource);
      setSimOverride(false);
      setNodes(json.data);
      const maxH = json.data.reduce((m, n) => Math.max(m, n.height), 0);
      setTipHeight(maxH);
      setLog((prev) => [
        json.dataSource === 'LIVE_LOCAL_DEVNET'
          ? `Canlı RPC yanıtı alındı: ${json.data.filter((n) => n.online).length}/${json.data.length} node çevrimiçi (en yüksek #${maxH}).`
          : 'DISCONNECTED: Yerel KYRAX Rust node RPC portları (26657..26687) yanıt vermiyor.',
        ...prev.slice(0, 6),
      ]);
    } catch {
      setDataSource('DISCONNECTED');
      setLog((prev) => ['DISCONNECTED: /api/v1/devnet/nodes erişilemedi.', ...prev.slice(0, 6)]);
    }
  }

  useEffect(() => {
    void refreshDevnet();
  }, []);

  const onlineCount = nodes.filter((n) => n.online).length;
  const quorum = Math.floor((2 * Math.max(nodes.length, 4)) / 3) + 1;
  const canProduce = onlineCount >= quorum;

  function produceBlock() {
    if (dataSource === 'LIVE_LOCAL_DEVNET') {
      void refreshDevnet();
      return;
    }
    if (!canProduce) {
      setLog((prev) => [
        `Blok üretimi duraklatıldı (DISCONNECTED): aktif düğüm ${onlineCount}/${quorum}.`,
        ...prev.slice(0, 6),
      ]);
      return;
    }
    setSimOverride(true);
    const nextHeight = tipHeight + 1;
    setTipHeight(nextHeight);
    setNodes((prev) => prev.map((n) => (n.online ? { ...n, height: nextHeight } : n)));
    setLog((prev) => [
      `Blok #${nextHeight} simüle edildi (${onlineCount} düğüm, SIMULATED).`,
      ...prev.slice(0, 6),
    ]);
  }

  function toggleNode(id: string) {
    setSimOverride(true);
    setNodes((prev) =>
      prev.map((n) => {
        if (n.id !== id) return n;
        const goingOnline = !n.online;
        setLog((l) => [
          goingOnline ? `${id} yerel simülasyonda açıldı (SIMULATED).` : `${id} yerel simülasyonda kapatıldı (SIMULATED).`,
          ...l.slice(0, 6),
        ]);
        return { ...n, online: goingOnline };
      })
    );
  }

  function syncLaggingNodes() {
    if (dataSource === 'LIVE_LOCAL_DEVNET') {
      void refreshDevnet();
      return;
    }
    setSimOverride(true);
    setNodes((prev) => prev.map((n) => (n.online ? { ...n, height: tipHeight } : n)));
    setLog((prev) => [`Yerel simülasyon düğümleri #${tipHeight} yüksekliğine hizalandı.`, ...prev.slice(0, 6)]);
  }

  const effectiveMode: DataSourceMode = dataSource === 'LIVE_LOCAL_DEVNET' ? 'LIVE_LOCAL_DEVNET' : simOverride ? 'SIMULATED' : 'DISCONNECTED';

  return (
    <div className="space-y-6">
      <div className="flex flex-col gap-4 border-b border-[#1C3156] pb-5 md:flex-row md:items-end md:justify-between">
        <div>
          <div
            className={`text-xs font-medium ${
              effectiveMode === 'LIVE_LOCAL_DEVNET'
                ? 'text-emerald-400'
                : effectiveMode === 'SIMULATED'
                ? 'text-[#67E8F9]'
                : 'text-amber-300'
            }`}
          >
            {effectiveMode === 'LIVE_LOCAL_DEVNET'
              ? 'LIVE_LOCAL_DEVNET · Gerçek Rust Node RPC Bağlı (RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE)'
              : effectiveMode === 'SIMULATED'
              ? 'SIMULATED (Yerel UI Sandbox) · Gerçek Rust Node Değil'
              : 'DISCONNECTED · Canlı Rust Node RPC Bağlı Değil (Yerel Devnet Başlatılmamış)'}
          </div>
          <h1 className="mt-1 text-2xl font-bold text-white">
            Yerel Devnet İzleme (
            {effectiveMode === 'LIVE_LOCAL_DEVNET'
              ? 'Canlı 4 OS Süreci'
              : effectiveMode === 'SIMULATED'
              ? 'SIMULATED Sandbox'
              : 'DISCONNECTED'}
            )
          </h1>
          <p className="mt-1 text-sm text-[#94A3B8]">
            BFT <span className="font-mono text-[#CBD5E1]">n=4, f_max=1, Q={quorum}</span> yerel devnet topolojisi. Canlı düğümler <span className="font-mono text-[#CBD5E1]">./scripts/start-local-devnet.sh start</span> ile başlatıldığında gerçek RPC verisi otomatik gösterilir.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={() => void refreshDevnet()}
            className="inline-flex items-center gap-2 rounded-lg bg-[#1E6FFF] px-4 py-2 text-xs font-medium text-white hover:bg-[#3B82FF] whitespace-nowrap shrink-0 cursor-pointer"
          >
            <RefreshCw className="h-3.5 w-3.5" />
            RPC Yenile
          </button>
          <button
            type="button"
            onClick={produceBlock}
            className="inline-flex items-center gap-2 rounded-lg border border-[#2B4675] bg-[#0A1428] px-3.5 py-2 text-xs font-medium text-[#E2E8F0] hover:border-[#3B82FF] whitespace-nowrap shrink-0 cursor-pointer"
          >
            <Play className="h-3.5 w-3.5" />
            {dataSource === 'LIVE_LOCAL_DEVNET' ? 'Canlı Durumu Çek' : 'Blok Üret (Sim)'}
          </button>
          <button
            type="button"
            onClick={syncLaggingNodes}
            className="inline-flex items-center gap-2 rounded-lg border border-[#2B4675] bg-[#0A1428] px-3.5 py-2 text-xs font-medium text-[#E2E8F0] hover:border-[#3B82FF] whitespace-nowrap shrink-0 cursor-pointer"
          >
            <RefreshCw className="h-3.5 w-3.5" />
            Senkronize Et
          </button>
        </div>
      </div>

      {/* Node Topology Grid */}
      <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
        {nodes.map((node) => {
          const lag = tipHeight - node.height;
          return (
            <div
              key={node.id}
              className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-5 space-y-4"
            >
              <div className="flex items-start justify-between gap-3">
                <div>
                  <div className="flex items-center gap-2 font-mono text-base font-semibold text-white">
                    <span>{node.id}</span>
                    <span className="text-xs font-normal text-[#64748B]">· {node.role}</span>
                  </div>
                  <div className="mt-1 font-mono text-xs text-[#94A3B8]">
                    P2P :{node.p2pPort} · RPC :{node.rpcPort}
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => toggleNode(node.id)}
                  disabled={dataSource === 'LIVE_LOCAL_DEVNET'}
                  title={
                    dataSource === 'LIVE_LOCAL_DEVNET'
                      ? 'Canlı OS süreçleri arayüzden kapatılamaz; yalnızca simülasyon modunda aktiftir.'
                      : undefined
                  }
                  className={`inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-medium whitespace-nowrap shrink-0 cursor-pointer disabled:cursor-not-allowed disabled:opacity-50 ${
                    node.halted
                      ? 'border-rose-500/50 bg-rose-500/15 text-rose-300'
                      : node.online
                      ? 'border-[#2B4675] bg-[#0D1B33] text-[#67E8F9] hover:border-amber-400 hover:text-amber-300'
                      : 'border-amber-500/50 bg-amber-500/15 text-amber-300 hover:border-emerald-400 hover:text-emerald-300'
                  }`}
                >
                  <Power className="h-3.5 w-3.5" />
                  {dataSource === 'LIVE_LOCAL_DEVNET'
                    ? node.halted
                      ? 'Durduruldu (Halt)'
                      : 'Canlı Süreç'
                    : node.online
                    ? 'Kapat'
                    : 'Başlat'}
                </button>
              </div>

              <div className="grid grid-cols-3 gap-2 border-t border-[#1C3156] pt-3 text-xs">
                <div>
                  <div className="text-[#64748B]">Durum</div>
                  <div
                    className={`mt-0.5 font-medium ${
                      node.halted
                        ? 'text-rose-400'
                        : node.online
                        ? 'text-emerald-400'
                        : 'text-amber-400'
                    }`}
                  >
                    {node.halted ? 'Halted (Güvenlik)' : node.online ? 'Çevrimiçi' : 'Çevrimdışı'}
                  </div>
                </div>
                <div>
                  <div className="text-[#64748B]">Yükseklik</div>
                  <div className="mt-0.5 font-mono text-white tabular-nums">#{node.height}</div>
                </div>
                <div>
                  <div className="text-[#64748B]">Senkron Farkı</div>
                  <div className={`mt-0.5 font-mono tabular-nums ${lag > 0 ? 'text-amber-400' : 'text-[#67E8F9]'}`}>
                    {lag > 0 ? `-${lag} blok` : 'Güncel'}
                  </div>
                </div>
              </div>
              {node.halted && node.haltedReason && (
                <div className="rounded-lg border border-rose-500/40 bg-rose-500/10 px-3 py-2 font-mono text-[11px] text-rose-200 break-words">
                  Halt nedeni: {node.haltedReason}
                </div>
              )}
              <div className="text-xs text-[#64748B]">
                Eşler (Peers): <span className="font-mono text-[#94A3B8]">{node.peers.join(', ')}</span>
              </div>
            </div>
          );
        })}
      </div>

      {/* Quorum Health + CLI Launch Guide */}
      <div className="grid grid-cols-1 gap-6 lg:grid-cols-12">
        <div className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-5 lg:col-span-6 space-y-2">
          <div className="text-xs font-semibold text-white">
            Devnet Olay Günlüğü ({effectiveMode})
          </div>
          <div className="space-y-1.5 font-mono text-xs text-[#CBD5E1]">
            {log.map((item, i) => (
              <div key={i}>{item}</div>
            ))}
          </div>
        </div>

        <div className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-5 lg:col-span-6 space-y-3">
          <div className="flex items-center gap-2 text-xs font-semibold text-white">
            <Terminal className="h-4 w-4 text-[#67E8F9]" />
            Yerel 4-Node Devnet Başlatma (Linux &amp; Docker)
          </div>
          <pre className="overflow-x-auto rounded-lg border border-[#1C3156] bg-[#060D1B] p-3.5 font-mono text-xs leading-relaxed text-[#CBD5E1]">
{`# Linux (Docker olmadan 4 gerçek OS süreci):
./scripts/start-local-devnet.sh start
./scripts/start-local-devnet.sh --smoke-test

# Docker kurulu ortamda:
./scripts/start-devnet.sh`}
          </pre>
          <div className="text-xs text-[#94A3B8]">
            Genesis şablonu: <span className="font-mono text-[#67E8F9]">devnet/genesis.example.json</span> (gizli anahtar içermez).
          </div>
        </div>
      </div>
    </div>
  );
}
