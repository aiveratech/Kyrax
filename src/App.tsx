import { useEffect, useState } from 'react';
import {
  Activity,
  Blocks,
  BookOpen,
  Code2,
  Cpu,
  Menu,
  RefreshCw,
  Route,
  Server,
  Shield,
  X,
} from 'lucide-react';
import { OverviewView } from './components/OverviewView';
import { ExplorerView } from './components/ExplorerView';
import { ConsensusLabView } from './components/ConsensusLabView';
import { DeveloperPortalView } from './components/DeveloperPortalView';
import { DevnetMonitorView } from './components/DevnetMonitorView';
import { DocsSecurityView } from './components/DocsSecurityView';
import type {
  ApiEnvelope,
  DataSourceMode,
  NetworkOverview,
  SimulatedBlock,
  SimulatedTransaction,
  SimulatedValidator,
} from './types/kyrax';

type NavId = 'overview' | 'explorer' | 'consensus' | 'devnet' | 'developer' | 'docs' | 'security' | 'roadmap';

const NAV_ITEMS: Array<{ id: NavId; label: string; icon: typeof Activity }> = [
  { id: 'overview', label: 'Ağ Genel Bakışı', icon: Activity },
  { id: 'explorer', label: 'Block Explorer', icon: Blocks },
  { id: 'consensus', label: 'Konsensüs Laboratuvarı', icon: Cpu },
  { id: 'devnet', label: 'Local Devnet', icon: Server },
  { id: 'developer', label: 'Geliştirici & API', icon: Code2 },
  { id: 'docs', label: 'Dokümantasyon & ADR', icon: BookOpen },
  { id: 'security', label: 'Güvenlik Merkezi', icon: Shield },
  { id: 'roadmap', label: 'Yol Haritası', icon: Route },
];

export default function App() {
  const [activeNav, setActiveNav] = useState<NavId>('overview');
  const [mobileMenuOpen, setMobileMenuOpen] = useState(false);

  const [network, setNetwork] = useState<NetworkOverview | null>(null);
  const [dataSource, setDataSource] = useState<DataSourceMode>('DISCONNECTED');
  const [blocks, setBlocks] = useState<SimulatedBlock[]>([]);
  const [transactions, setTransactions] = useState<SimulatedTransaction[]>([]);
  const [validators, setValidators] = useState<SimulatedValidator[]>([]);
  const [selectedBlockForExplorer, setSelectedBlockForExplorer] = useState<SimulatedBlock | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [fetchError, setFetchError] = useState<string | null>(null);

  async function loadAllData() {
    setRefreshing(true);
    setFetchError(null);
    try {
      const [netRes, blkRes, txRes, valRes] = await Promise.all([
        fetch('/api/v1/network'),
        fetch('/api/v1/blocks'),
        fetch('/api/v1/transactions'),
        fetch('/api/v1/validators'),
      ]);
      if (!netRes.ok || !blkRes.ok || !txRes.ok || !valRes.ok) {
        throw new Error('Portal API yanıtı alınamadı.');
      }
      const netJson = (await netRes.json()) as ApiEnvelope<NetworkOverview>;
      const blkJson = (await blkRes.json()) as ApiEnvelope<SimulatedBlock[]>;
      const txJson = (await txRes.json()) as ApiEnvelope<SimulatedTransaction[]>;
      const valJson = (await valRes.json()) as ApiEnvelope<SimulatedValidator[]>;
      setNetwork(netJson.data);
      setDataSource(netJson.dataSource);
      setBlocks(blkJson.data);
      setTransactions(txJson.data);
      setValidators(valJson.data);
    } catch (err) {
      setFetchError(err instanceof Error ? err.message : 'Bağlantı hatası');
    } finally {
      setRefreshing(false);
    }
  }

  useEffect(() => {
    void loadAllData();
  }, []);

  const currentLabel = NAV_ITEMS.find((n) => n.id === activeNav)?.label ?? 'Ağ Genel Bakışı';

  function navigateTo(id: string) {
    setActiveNav(id as NavId);
    setMobileMenuOpen(false);
    window.scrollTo({ top: 0, behavior: 'smooth' });
  }

  function handleSelectBlockFromOverview(block: SimulatedBlock) {
    setSelectedBlockForExplorer(block);
    setActiveNav('explorer');
    window.scrollTo({ top: 0, behavior: 'smooth' });
  }

  return (
    <div className="min-h-screen bg-[#060D1B] text-[#F1F5F9] flex">
      {/* Desktop Sidebar */}
      <aside className="hidden lg:flex lg:w-64 lg:flex-col lg:fixed lg:inset-y-0 border-r border-[#1C3156] bg-[#0A1428]">
        <div className="flex h-16 items-center px-6 border-b border-[#1C3156]">
          <button
            type="button"
            onClick={() => navigateTo('overview')}
            className="text-xl font-bold tracking-tight text-white whitespace-nowrap shrink-0 cursor-pointer"
          >
            KYRAX
          </button>
        </div>

        <nav className="flex-1 space-y-1 px-3 py-5" aria-label="Ana navigasyon">
          {NAV_ITEMS.map((item) => {
            const Icon = item.icon;
            const active = activeNav === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => navigateTo(item.id)}
                className={`flex w-full items-center gap-3 rounded-lg px-3.5 py-2.5 text-sm font-medium transition-colors whitespace-nowrap shrink-0 cursor-pointer ${
                  active
                    ? 'bg-[#1E6FFF]/18 text-white'
                    : 'text-[#94A3B8] hover:bg-[#112240]/70 hover:text-white'
                }`}
              >
                <Icon className={`h-4 w-4 shrink-0 ${active ? 'text-[#67E8F9]' : 'text-[#64748B]'}`} />
                <span className="truncate">{item.label}</span>
              </button>
            );
          })}
        </nav>

        <div className="border-t border-[#1C3156] px-5 py-4 text-xs leading-relaxed text-[#94A3B8]">
          <div className={`font-medium ${dataSource === 'LIVE_LOCAL_DEVNET' ? 'text-emerald-400' : 'text-amber-300'}`}>
            {dataSource === 'LIVE_LOCAL_DEVNET' ? 'LIVE LOCAL DEVNET' : 'DISCONNECTED'}
          </div>
          <div className="mt-1">
            {dataSource === 'LIVE_LOCAL_DEVNET'
              ? 'Yerel Rust düğümleri bağlı (RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE).'
              : 'Canlı node RPC bulunamadı; sahte zincir verisi sunulmuyor.'}
          </div>
        </div>
      </aside>

      {/* Mobile Drawer */}
      {mobileMenuOpen && (
        <div className="fixed inset-0 z-50 lg:hidden">
          <div
            className="absolute inset-0 bg-[#060D1B]/80"
            onClick={() => setMobileMenuOpen(false)}
          />
          <aside className="relative flex h-full w-72 max-w-[85vw] flex-col border-r border-[#1C3156] bg-[#0A1428]">
            <div className="flex h-16 items-center justify-between px-6 border-b border-[#1C3156]">
              <span className="text-xl font-bold tracking-tight text-white">KYRAX</span>
              <button
                type="button"
                onClick={() => setMobileMenuOpen(false)}
                aria-label="Menüyü kapat"
                className="rounded-lg p-2 text-[#94A3B8] hover:text-white cursor-pointer"
              >
                <X className="h-5 w-5" />
              </button>
            </div>
            <nav className="flex-1 space-y-1 px-3 py-5">
              {NAV_ITEMS.map((item) => {
                const Icon = item.icon;
                const active = activeNav === item.id;
                return (
                  <button
                    key={item.id}
                    type="button"
                    onClick={() => navigateTo(item.id)}
                    className={`flex w-full items-center gap-3 rounded-lg px-3.5 py-2.5 text-sm font-medium whitespace-nowrap cursor-pointer ${
                      active ? 'bg-[#1E6FFF]/18 text-white' : 'text-[#94A3B8] hover:text-white'
                    }`}
                  >
                    <Icon className="h-4 w-4 shrink-0" />
                    <span>{item.label}</span>
                  </button>
                );
              })}
            </nav>
          </aside>
        </div>
      )}

      {/* Main Content Area */}
      <div className="flex flex-1 flex-col lg:pl-64 min-w-0">
        {/* Clean Top Bar Contract */}
        <header className="sticky top-0 z-30 flex h-16 items-center justify-between gap-4 border-b border-[#1C3156] bg-[#060D1B]/95 px-4 backdrop-blur md:px-8">
          <div className="flex items-center gap-3 min-w-0">
            <button
              type="button"
              onClick={() => setMobileMenuOpen(true)}
              aria-label="Navigasyon menüsünü aç"
              className="rounded-lg p-2 text-[#94A3B8] hover:bg-[#112240] hover:text-white lg:hidden cursor-pointer"
            >
              <Menu className="h-5 w-5" />
            </button>
            <div className="flex items-center gap-2 text-sm min-w-0">
              <span className="hidden text-[#64748B] sm:inline whitespace-nowrap">KYRAX Portal</span>
              <span aria-hidden="true" className="hidden text-[#334155] sm:inline">/</span>
              <span className="truncate font-medium text-white">{currentLabel}</span>
            </div>
          </div>

          <div className="flex items-center gap-4 shrink-0">
            <span
              className={`hidden sm:inline font-mono text-xs whitespace-nowrap ${
                dataSource === 'LIVE_LOCAL_DEVNET' ? 'text-emerald-400' : 'text-amber-300'
              }`}
            >
              {dataSource === 'LIVE_LOCAL_DEVNET'
                ? 'LIVE LOCAL DEVNET · RPC Bağlı'
                : 'DISCONNECTED · Canlı Node Yok'}
            </span>
            <button
              type="button"
              onClick={() => void loadAllData()}
              disabled={refreshing}
              className="inline-flex items-center gap-2 rounded-lg border border-[#2B4675] bg-[#0A1428] px-3.5 py-2 text-xs font-medium text-[#E2E8F0] transition-colors hover:border-[#3B82FF] hover:text-white disabled:opacity-60 whitespace-nowrap shrink-0 cursor-pointer"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${refreshing ? 'animate-spin' : ''}`} />
              Verileri Yenile
            </button>
          </div>
        </header>

        <main className="flex-1 px-4 py-6 md:px-8 md:py-8 max-w-[1440px] w-full mx-auto">
          {fetchError && (
            <div className="mb-6 rounded-lg border border-amber-500/40 bg-amber-500/10 px-4 py-3 text-xs text-amber-200">
              API hatası: {fetchError}
            </div>
          )}

          {activeNav === 'overview' && (
            <OverviewView
              dataSource={dataSource}
              network={network}
              blocks={blocks}
              transactions={transactions}
              onNavigate={navigateTo}
              onSelectBlock={handleSelectBlockFromOverview}
            />
          )}

          {activeNav === 'explorer' && (
            <ExplorerView
              dataSource={dataSource}
              blocks={blocks}
              transactions={transactions}
              validators={validators}
              initialSelectedBlock={selectedBlockForExplorer}
            />
          )}

          {activeNav === 'consensus' && <ConsensusLabView />}

          {activeNav === 'devnet' && <DevnetMonitorView />}

          {activeNav === 'developer' && <DeveloperPortalView />}

          {activeNav === 'docs' && <DocsSecurityView mode="docs" />}
          {activeNav === 'security' && <DocsSecurityView mode="security" />}
          {activeNav === 'roadmap' && <DocsSecurityView mode="roadmap" />}
        </main>

        <footer className="border-t border-[#1C3156] px-4 py-5 text-xs text-[#64748B] md:px-8">
          <div className="mx-auto flex max-w-[1440px] flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
            <span>
              KYRAX Layer 1 — RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE · Veri Modu:{' '}
              {dataSource === 'LIVE_LOCAL_DEVNET'
                ? 'LIVE_LOCAL_DEVNET (Yerel 4-Node RPC)'
                : 'DISCONNECTED (Canlı RPC Yok)'}
            </span>
            <span>Yerel devnet profili · Mainnet değildir</span>
          </div>
        </footer>
      </div>
    </div>
  );
}
