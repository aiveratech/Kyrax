import { useState } from 'react';
import { ArrowRight, Layers, Shield, Cpu, Terminal } from 'lucide-react';
import type { DataSourceMode, NetworkOverview, SimulatedBlock, SimulatedTransaction } from '../types/kyrax';

interface OverviewViewProps {
  dataSource: DataSourceMode;
  network: NetworkOverview | null;
  blocks: SimulatedBlock[];
  transactions: SimulatedTransaction[];
  onNavigate: (tab: string) => void;
  onSelectBlock: (block: SimulatedBlock) => void;
}

const HERO_IMAGE = '/src/assets/images/kyrax_network_architecture_1798118911330.jpg';

export function OverviewView({
  dataSource,
  network,
  blocks,
  transactions,
  onNavigate,
  onSelectBlock,
}: OverviewViewProps) {
  const [imgFailed, setImgFailed] = useState(false);
  const isLive = dataSource === 'LIVE_LOCAL_DEVNET' && network?.connectionState === 'CONNECTED_LOCAL_DEVNET';

  return (
    <div className="space-y-8">
      {/* Hero Banner with measured dark scrim and fallback */}
      <section className="relative overflow-hidden rounded-xl border border-[#1C3156] bg-[#0A1428]">
        {!imgFailed ? (
          <img
            src={HERO_IMAGE}
            alt="KYRAX modüler Layer 1 ağ mimarisi soyut görseli"
            referrerPolicy="no-referrer"
            onError={() => setImgFailed(true)}
            className="absolute inset-0 h-full w-full object-cover opacity-55"
          />
        ) : (
          <div className="absolute inset-0 bg-gradient-to-br from-[#0A1428] via-[#0F2347] to-[#060D1B]" />
        )}
        <div className="absolute inset-0 bg-gradient-to-r from-[#060D1B]/95 via-[#060D1B]/82 to-[#060D1B]/45" />

        <div className="relative z-10 flex flex-col justify-between gap-6 px-6 py-10 md:px-10 md:py-12 lg:flex-row lg:items-end">
          <div className="max-w-2xl space-y-4">
            <div className="flex flex-wrap items-center gap-2 text-xs font-medium text-[#67E8F9]">
              <span>Bağımsız Layer 1 Protokolü</span>
              <span aria-hidden="true" className="text-[#475569]">·</span>
              <span>{network?.phase ?? 'Phase 7 — Security & Testnet Prep'}</span>
              <span aria-hidden="true" className="text-[#475569]">·</span>
              <span>
                {isLive ? 'LIVE LOCAL DEVNET RPC' : 'DISCONNECTED · Canlı Node Yok'}
              </span>
            </div>
            <h1 className="text-3xl font-bold tracking-tight text-white md:text-4xl">
              KYRAX Çekirdek Ağ ve Geliştirici Portalı
            </h1>
            <p className="max-w-xl text-sm leading-relaxed text-[#CBD5E1] md:text-base">
              10 modüllü Rust çalışma alanı, deterministik yürütme, Noise XX P2P konsensüs motoru ve gerçek RPC izleme paneli.{' '}
              {isLive
                ? 'Şu anda çalışan yerel KYRAX Rust düğüm kümesinden canlı RPC verisi okunmaktadır.'
                : 'Canlı Rust düğüm RPC bağlantısı bulunmadığından zincir verisi sunulmamaktadır (DISCONNECTED); örnek simülasyon verileri yalnızca ayrı simülasyon uçlarında yer alır.'}
            </p>
            <div className="flex flex-wrap items-center gap-3 pt-2">
              <button
                type="button"
                onClick={() => onNavigate('consensus')}
                className="inline-flex items-center gap-2 rounded-lg bg-[#1E6FFF] px-4 py-2.5 text-sm font-medium text-white transition-colors hover:bg-[#3B82FF] whitespace-nowrap shrink-0 cursor-pointer"
              >
                Konsensüs Simülatörünü Aç
                <ArrowRight className="h-4 w-4" />
              </button>
              <button
                type="button"
                onClick={() => onNavigate('developer')}
                className="inline-flex items-center gap-2 rounded-lg border border-[#2B4675] bg-[#0A1428]/80 px-4 py-2.5 text-sm font-medium text-[#E2E8F0] transition-colors hover:border-[#67E8F9]/60 hover:text-white whitespace-nowrap shrink-0 cursor-pointer"
              >
                Rust Modüllerini İncele
              </button>
            </div>
          </div>

          <div className="shrink-0 space-y-1 border-t border-[#1C3156] pt-4 text-xs text-[#94A3B8] lg:border-t-0 lg:border-l lg:pl-6 lg:pt-0">
            <div>Zincir Kimliği</div>
            <div className="font-mono text-sm font-medium text-[#E2E8F0]">
              {network?.chainId ?? 'kyrax-local-devnet-0'}
            </div>
            <div className="pt-2">Veri Kaynağı</div>
            <div
              className={`font-mono text-xs font-medium ${
                isLive ? 'text-emerald-400' : 'text-amber-300'
              }`}
            >
              {isLive ? 'LIVE_LOCAL_DEVNET' : 'DISCONNECTED'}
            </div>
          </div>
        </div>
      </section>

      {/* Full-Width 4-Column Metric Strip */}
      <section className="grid grid-cols-1 gap-px overflow-hidden rounded-xl border border-[#1C3156] bg-[#1C3156] sm:grid-cols-2 lg:grid-cols-4">
        <MetricCell
          label={isLive ? 'Blok Yüksekliği (Canlı Devnet)' : 'Blok Yüksekliği (RPC Yok)'}
          value={isLive && network ? `#${network.blockHeight.toLocaleString('tr-TR')}` : '—'}
          meta={
            isLive && network
              ? `Kesinleşen #${network.finalizedHeight.toLocaleString('tr-TR')}`
              : 'DISCONNECTED · Canlı düğüm bağlı değil'
          }
        />
        <MetricCell
          label={isLive ? 'Doğrulayıcı Kümesi (Canlı)' : 'Doğrulayıcı Kümesi (RPC Yok)'}
          value={isLive && network ? `${network.activeValidators} / ${network.totalValidators}` : '0 / 0'}
          meta={isLive ? `${network?.peerCountSimulated ?? 0} aktif P2P eş` : '0 aktif P2P eş'}
        />
        <MetricCell
          label="Hedef Blok Süresi"
          value={network?.targetBlockTimeMs != null ? `${(network.targetBlockTimeMs / 1000).toFixed(1)} sn` : '—'}
          meta={
            network?.targetBlockTimeSource
              ? `Kaynak: ${network.targetBlockTimeSource}`
              : 'Yapılandırma okunamadı'
          }
        />
        <MetricCell
          label="Rust Workspace Modülü"
          value="10 Crate"
          meta="Phase 7 Hazırlık · E2E & BFT Devnet"
        />
      </section>

      {/* Architecture + Recent Simulated Blocks Split */}
      <section className="grid grid-cols-1 items-stretch gap-6 lg:grid-cols-12">
        <div className="flex flex-col rounded-xl border border-[#1C3156] bg-[#0A1428] p-6 lg:col-span-5">
          <div className="mb-4 flex items-center justify-between">
            <div>
              <h2 className="text-lg font-semibold text-white">Modüler Mimari Özeti</h2>
              <p className="text-xs text-[#94A3B8]">Bağımlılık katmanları ve açık arayüzler</p>
            </div>
            <button
              type="button"
              onClick={() => onNavigate('docs')}
              className="text-xs font-medium text-[#67E8F9] hover:text-white transition-colors whitespace-nowrap shrink-0 cursor-pointer"
            >
              ADR &amp; Belgeler
            </button>
          </div>

          <div className="flex-1 divide-y divide-[#1C3156]/80 text-sm">
            {[
              { icon: Layers, title: 'Çekirdek & Defter', desc: 'kyrax-types · kyrax-core · kyrax-ledger · kyrax-execution' },
              { icon: Shield, title: 'Kriptografi & Doğrulayıcı', desc: 'kyrax-cryptography (SHA-256 / Ed25519) · kyrax-validator' },
              { icon: Cpu, title: 'Konsensüs Araştırması', desc: 'kyrax-consensus (Üretim için henüz doğrulanmadı)' },
              { icon: Terminal, title: 'Ağ, Depolama & Düğüm', desc: 'kyrax-network · kyrax-storage · kyrax-node' },
            ].map((item) => (
              <div key={item.title} className="flex items-start gap-3 py-3.5 first:pt-1 last:pb-0">
                <item.icon className="mt-0.5 h-4 w-4 shrink-0 text-[#3B82FF]" />
                <div className="min-w-0">
                  <div className="font-medium text-[#F1F5F9]">{item.title}</div>
                  <div className="mt-0.5 font-mono text-xs text-[#94A3B8] break-words">{item.desc}</div>
                </div>
              </div>
            ))}
          </div>

          <div className="mt-5 border-t border-[#1C3156] pt-4 text-xs leading-relaxed text-[#94A3B8] space-y-2">
            <div>
              <span className="font-medium text-[#E2E8F0]">Ekonomik Durum:</span> Coin sembolü, maksimum arz, ödül ve ücret parametreleri araştırma tamamlanmadan belirlenmeyecektir.
            </div>
            <div className="flex flex-wrap items-center gap-4 pt-1">
              <button
                type="button"
                onClick={() => onNavigate('devnet')}
                className="font-medium text-[#67E8F9] hover:text-white transition-colors whitespace-nowrap shrink-0 cursor-pointer"
              >
                Local Devnet Topolojisi
              </button>
              <button
                type="button"
                onClick={() => onNavigate('security')}
                className="font-medium text-[#67E8F9] hover:text-white transition-colors whitespace-nowrap shrink-0 cursor-pointer"
              >
                Testnet Güvenlik Kapısı
              </button>
            </div>
          </div>
        </div>

        <div className="flex flex-col rounded-xl border border-[#1C3156] bg-[#0A1428] lg:col-span-7">
          <div className="flex items-center justify-between border-b border-[#1C3156] px-6 py-4">
            <div>
              <h2 className="text-lg font-semibold text-white">
                {isLive ? 'Son Kesinleşen Bloklar (Canlı Devnet)' : 'Son Bloklar (RPC Bağlı Değil)'}
              </h2>
              <p className="text-xs text-[#94A3B8]">
                {isLive
                  ? '/api/v1/blocks · Yerel Rust Devnet RPC'
                  : '/api/v1/blocks · DISCONNECTED (Sahte blok gösterilmez)'}
              </p>
            </div>
            <button
              type="button"
              onClick={() => onNavigate('explorer')}
              className="text-xs font-medium text-[#67E8F9] hover:text-white transition-colors whitespace-nowrap shrink-0 cursor-pointer"
            >
              Tümünü Gör
            </button>
          </div>

          <div className="overflow-x-auto">
            <table className="w-full text-left text-sm">
              <thead className="border-b border-[#1C3156] text-xs font-medium text-[#94A3B8]">
                <tr>
                  <th className="px-6 py-3">Yükseklik</th>
                  <th className="px-4 py-3">Blok Hash</th>
                  <th className="px-4 py-3">Önerici</th>
                  <th className="px-4 py-3 text-right">İşlem</th>
                  <th className="px-6 py-3 text-right">Durum</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[#1C3156]/60">
                {blocks.slice(0, 6).map((b) => (
                  <tr
                    key={b.height}
                    onClick={() => onSelectBlock(b)}
                    className="cursor-pointer transition-colors hover:bg-[#112240]/70"
                  >
                    <td className="px-6 py-3 font-mono text-xs font-medium text-[#67E8F9] tabular-nums">
                      #{b.height}
                    </td>
                    <td className="px-4 py-3 font-mono text-xs text-[#CBD5E1]">
                      {b.hash.slice(0, 12)}…{b.hash.slice(-6)}
                    </td>
                    <td className="px-4 py-3 text-xs text-[#CBD5E1] whitespace-nowrap">
                      {b.proposerLabel}
                    </td>
                    <td className="px-4 py-3 text-right font-mono text-xs text-[#E2E8F0] tabular-nums">
                      {b.txCount}
                    </td>
                    <td className="px-6 py-3 text-right text-xs text-[#94A3B8] whitespace-nowrap">
                      {b.finalityStatus.startsWith('Finalized (Live')
                        ? 'Kesinleşti (Live QC)'
                        : b.finalityStatus.startsWith('Finalized')
                        ? 'Kesinleşti (Sim)'
                        : 'Ön Onay (Sim)'}
                    </td>
                  </tr>
                ))}
                {blocks.length === 0 && (
                  <tr>
                    <td colSpan={5} className="px-6 py-8 text-center text-xs text-[#94A3B8]">
                      {isLive
                        ? 'Canlı düğüm henüz kesinleşmiş blok üretmedi veya blok sorgusu boş döndü.'
                        : 'DISCONNECTED: Canlı Rust düğüm RPC bağlantısı olmadığından blok listesi boştur. Örnek veri için Block Explorer içinden Simülasyon Örneğini yükleyin.'}
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
          <div className="mt-auto border-t border-[#1C3156] px-6 py-3 text-xs text-[#94A3B8]">
            {isLive
              ? `${transactions.length} işlem kaydı · Canlı blok ayrıntıları için herhangi bir satıra tıklayın.`
              : 'DISCONNECTED modunda sahte blok veya işlem listelenmez · Simülasyon verileri yalnızca /api/v1/simulation/* altındadır.'}
          </div>
        </div>
      </section>
    </div>
  );
}

function MetricCell({ label, value, meta }: { label: string; value: string; meta: string }) {
  return (
    <div className="bg-[#0A1428] px-6 py-5">
      <div className="text-xs font-medium text-[#94A3B8]">{label}</div>
      <div className="mt-2 font-mono text-2xl font-semibold tracking-tight text-white tabular-nums">
        {value}
      </div>
      <div className="mt-1 text-xs text-[#64748B]">{meta}</div>
    </div>
  );
}
