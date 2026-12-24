import { useEffect, useState } from 'react';
import { Play, Power, RefreshCw, Terminal } from 'lucide-react';
import type { ApiEnvelope } from '../types/kyrax';

interface DevnetNode {
  id: string;
  role: string;
  p2pPort: number;
  rpcPort: number;
  peers: string[];
  height: number;
  online: boolean;
}

export function DevnetMonitorView() {
  const [nodes, setNodes] = useState<DevnetNode[]>([]);
  const [tipHeight, setTipHeight] = useState(1240);
  const [log, setLog] = useState<string[]>([
    '4 doğrulayıcılı yerel devnet şablonu (n=4, Q=3, f_max=1) simülasyon modunda hazır.',
  ]);

  useEffect(() => {
    void fetch('/api/v1/devnet/nodes')
      .then((r) => r.json())
      .then((json: ApiEnvelope<Array<Omit<DevnetNode, 'online'> & { status: string }>>) => {
        const mapped = json.data.map((n) => ({
          id: n.id,
          role: n.role,
          p2pPort: n.p2pPort,
          rpcPort: n.rpcPort,
          peers: n.peers,
          height: n.height,
          online: true,
        }));
        setNodes(mapped);
        if (mapped.length > 0) setTipHeight(mapped[0].height);
      })
      .catch(() => {
        setNodes([
          { id: 'val-1', role: 'Bootstrap Validator', p2pPort: 26656, rpcPort: 26657, peers: ['val-2', 'val-3', 'val-4'], height: 1240, online: true },
          { id: 'val-2', role: 'Validator', p2pPort: 26666, rpcPort: 26667, peers: ['val-1', 'val-3', 'val-4'], height: 1240, online: true },
          { id: 'val-3', role: 'Validator', p2pPort: 26676, rpcPort: 26677, peers: ['val-1', 'val-2', 'val-4'], height: 1240, online: true },
          { id: 'val-4', role: 'Validator', p2pPort: 26686, rpcPort: 26687, peers: ['val-1', 'val-2', 'val-3'], height: 1240, online: true },
        ]);
      });
  }, []);

  const onlineCount = nodes.filter((n) => n.online).length;
  const quorum = Math.floor((2 * Math.max(nodes.length, 4)) / 3) + 1;
  const canProduce = onlineCount >= quorum;

  function produceBlock() {
    if (!canProduce) {
      setLog((prev) => [
        `Blok üretimi duraklatıldı: aktif düğüm ${onlineCount}/${quorum} (Safety > Liveness).`,
        ...prev.slice(0, 6),
      ]);
      return;
    }
    const nextHeight = tipHeight + 1;
    setTipHeight(nextHeight);
    setNodes((prev) =>
      prev.map((n) => (n.online ? { ...n, height: nextHeight } : n))
    );
    setLog((prev) => [
      `Blok #${nextHeight} üretildi ve ${onlineCount} çevrimiçi düğümde kesinleşti (Simülasyon).`,
      ...prev.slice(0, 6),
    ]);
  }

  function toggleNode(id: string) {
    setNodes((prev) =>
      prev.map((n) => {
        if (n.id !== id) return n;
        const goingOnline = !n.online;
        setLog((l) => [
          goingOnline
            ? `${id} yeniden çevrimiçi oldu (${n.height} → yakalama senkronu bekleniyor).`
            : `${id} çevrimdışı bırakıldı.`,
          ...l.slice(0, 6),
        ]);
        return { ...n, online: goingOnline };
      })
    );
  }

  function syncLaggingNodes() {
    setNodes((prev) =>
      prev.map((n) => (n.online ? { ...n, height: tipHeight } : n))
    );
    setLog((prev) => [
      `Çevrimiçi geride kalan düğümler #${tipHeight} yüksekliğine senkronize edildi.`,
      ...prev.slice(0, 6),
    ]);
  }

  return (
    <div className="space-y-6">
      <div className="flex flex-col gap-4 border-b border-[#1C3156] pb-5 md:flex-row md:items-end md:justify-between">
        <div>
          <div className="text-xs font-medium text-amber-300">
            SIMULATED · Canlı Node / Docker Bağlı Değil (LIVE değildir)
          </div>
          <h1 className="mt-1 text-2xl font-bold text-white">Yerel Devnet (4 Doğrulayıcı — Simülasyon Görünümü)</h1>
          <p className="mt-1 text-sm text-[#94A3B8]">
            BFT <span className="font-mono text-[#CBD5E1]">n=4, f_max=1, Q={quorum}</span> yerel devnet şablonudur. Gerçek Noise XX TCP çoklu düğüm testleri Rust paketinde (<span className="font-mono text-[#CBD5E1]">four_node_devnet.rs</span>) yürütülür; bu ekran yalnızca simüle edilmiştir.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={produceBlock}
            className="inline-flex items-center gap-2 rounded-lg bg-[#1E6FFF] px-4 py-2 text-xs font-medium text-white hover:bg-[#3B82FF] whitespace-nowrap shrink-0 cursor-pointer"
          >
            <Play className="h-3.5 w-3.5" />
            Blok Üret (Sim)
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
                  className={`inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-medium whitespace-nowrap shrink-0 cursor-pointer ${
                    node.online
                      ? 'border-[#2B4675] bg-[#0D1B33] text-[#67E8F9] hover:border-amber-400 hover:text-amber-300'
                      : 'border-amber-500/50 bg-amber-500/15 text-amber-300 hover:border-emerald-400 hover:text-emerald-300'
                  }`}
                >
                  <Power className="h-3.5 w-3.5" />
                  {node.online ? 'Kapat' : 'Başlat'}
                </button>
              </div>

              <div className="grid grid-cols-3 gap-2 border-t border-[#1C3156] pt-3 text-xs">
                <div>
                  <div className="text-[#64748B]">Durum</div>
                  <div className={`mt-0.5 font-medium ${node.online ? 'text-emerald-400' : 'text-amber-400'}`}>
                    {node.online ? 'Çevrimiçi' : 'Çevrimdışı'}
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
          <div className="text-xs font-semibold text-white">Devnet Olay Günlüğü (Simülasyon)</div>
          <div className="space-y-1.5 font-mono text-xs text-[#CBD5E1]">
            {log.map((item, i) => (
              <div key={i}>{item}</div>
            ))}
          </div>
        </div>

        <div className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-5 lg:col-span-6 space-y-3">
          <div className="flex items-center gap-2 text-xs font-semibold text-white">
            <Terminal className="h-4 w-4 text-[#67E8F9]" />
            Yerel Docker Devnet Başlatma Komutları
          </div>
          <pre className="overflow-x-auto rounded-lg border border-[#1C3156] bg-[#060D1B] p-3.5 font-mono text-xs leading-relaxed text-[#CBD5E1]">
{`chmod +x scripts/start-devnet.sh
./scripts/start-devnet.sh
# veya doğrudan:
docker compose --profile devnet up --build -d`}
          </pre>
          <div className="text-xs text-[#94A3B8]">
            Genesis şablonu: <span className="font-mono text-[#67E8F9]">devnet/genesis.example.json</span> (gizli anahtar içermez).
          </div>
        </div>
      </div>
    </div>
  );
}
