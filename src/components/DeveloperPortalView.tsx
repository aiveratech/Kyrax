import { useState } from 'react';
import { Send, CheckCircle2 } from 'lucide-react';
import { API_ENDPOINTS, RUST_CRATES } from '../data/architectureData';
import { CryptoMerkleLab } from './CryptoMerkleLab';
import { ExecutionSandbox } from './ExecutionSandbox';

export function DeveloperPortalView() {
  const [selectedCrateName, setSelectedCrateName] = useState(RUST_CRATES[0].name);
  const [selectedEndpoint, setSelectedEndpoint] = useState(API_ENDPOINTS[0].path);
  const [apiResponse, setApiResponse] = useState<string>('');
  const [apiStatus, setApiStatus] = useState<number | null>(null);
  const [loadingApi, setLoadingApi] = useState(false);

  const activeCrate = RUST_CRATES.find((c) => c.name === selectedCrateName) ?? RUST_CRATES[0];

  async function executeEndpoint(path: string) {
    setSelectedEndpoint(path);
    setLoadingApi(true);
    try {
      const res = await fetch(path);
      setApiStatus(res.status);
      const json = await res.json();
      setApiResponse(JSON.stringify(json, null, 2));
    } catch (err) {
      setApiStatus(0);
      setApiResponse(String(err));
    } finally {
      setLoadingApi(false);
    }
  }

  return (
    <div className="space-y-8">
      <div className="border-b border-[#1C3156] pb-5">
        <div className="text-xs font-medium text-[#67E8F9]">Rust Workspace · OpenAPI v1 · Docker &amp; CI</div>
        <h1 className="mt-1 text-2xl font-bold text-white">Geliştirici Portalı ve API Referansı</h1>
        <p className="mt-1 max-w-3xl text-sm text-[#94A3B8]">
          10 bağımsız Rust crate modülünün sorumluluklarını, bağımlılıklarını ve birim testlerini inceleyin; canlı RPC veya ayrılmış simülasyon API uç noktalarını doğrudan test edin.
        </p>
      </div>

      {/* Rust Workspace Browser */}
      <section className="grid grid-cols-1 gap-6 lg:grid-cols-12">
        <div className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-4 lg:col-span-4">
          <div className="mb-3 px-2 text-xs font-semibold text-[#94A3B8]">crates/ Workspace (10 Modül)</div>
          <div className="space-y-1">
            {RUST_CRATES.map((c) => (
              <button
                key={c.name}
                type="button"
                onClick={() => setSelectedCrateName(c.name)}
                className={`flex w-full items-center justify-between rounded-lg px-3 py-2 text-left text-xs transition-colors cursor-pointer ${
                  c.name === activeCrate.name
                    ? 'bg-[#1E6FFF]/20 text-white border border-[#3B82FF]/60'
                    : 'text-[#CBD5E1] border border-transparent hover:bg-[#112240]/60'
                }`}
              >
                <span className="font-mono font-medium">{c.name}</span>
                <span className="text-[11px] text-[#64748B] truncate ml-2">{c.layer}</span>
              </button>
            ))}
          </div>
        </div>

        <div className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-6 space-y-5 lg:col-span-8">
          <div className="flex flex-wrap items-start justify-between gap-3 border-b border-[#1C3156] pb-4">
            <div>
              <div className="text-xs text-[#67E8F9]">{activeCrate.layer} · {activeCrate.maturity}</div>
              <h2 className="mt-1 font-mono text-xl font-semibold text-white">{activeCrate.name}</h2>
            </div>
            <span className="font-mono text-xs text-[#94A3B8]">crates/{activeCrate.name}/src/lib.rs</span>
          </div>

          <p className="text-sm leading-relaxed text-[#CBD5E1]">{activeCrate.summary}</p>

          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 text-xs">
            <div className="rounded-lg border border-[#1C3156] bg-[#0D1B33]/60 p-4">
              <div className="font-semibold text-white">Bağımlılıklar</div>
              <div className="mt-2 font-mono text-[#94A3B8] leading-relaxed">
                {activeCrate.dependencies.join(' · ')}
              </div>
            </div>
            <div className="rounded-lg border border-[#1C3156] bg-[#0D1B33]/60 p-4">
              <div className="font-semibold text-white">Açık Arayüzler</div>
              <ul className="mt-2 space-y-1 font-mono text-[#67E8F9]">
                {activeCrate.interfaces.map((iface) => (
                  <li key={iface}>{iface}</li>
                ))}
              </ul>
            </div>
          </div>

          <div>
            <div className="mb-2 text-xs font-semibold text-[#94A3B8]">Kaynak Arayüz Özeti</div>
            <pre className="overflow-x-auto rounded-lg border border-[#1C3156] bg-[#060D1B] p-4 font-mono text-xs leading-relaxed text-[#E2E8F0]">
              {activeCrate.sourcePreview}
            </pre>
          </div>

          <div className="border-t border-[#1C3156] pt-4">
            <div className="mb-2 text-xs font-semibold text-[#94A3B8]">
              Tanımlı Birim Testler (CI / Rust 1.80+ ile çalıştırılır)
            </div>
            <div className="flex flex-wrap gap-x-4 gap-y-2 text-xs font-mono text-[#CBD5E1]">
              {activeCrate.tests.map((t) => (
                <span key={t} className="inline-flex items-center gap-1.5">
                  <CheckCircle2 className="h-3.5 w-3.5 text-[#3B82FF]" />
                  {t}
                </span>
              ))}
            </div>
          </div>
        </div>
      </section>

      {/* Interactive Domain-Separated Merkle Proof Sandbox */}
      <CryptoMerkleLab />

      {/* Interactive Deterministic State Transition Lab */}
      <ExecutionSandbox />

      {/* Interactive API v1 Tester */}
      <section className="rounded-xl border border-[#1C3156] bg-[#0A1428] overflow-hidden">
        <div className="border-b border-[#1C3156] px-6 py-4">
          <h2 className="text-lg font-semibold text-white">Etkileşimli API Referansı (/api/v1/*)</h2>
          <p className="text-xs text-[#94A3B8]">
            Aşağıdaki uç noktalar gerçek Express sunucusuna HTTP isteği gönderir. Canlı Rust node yoksa çekirdek uçlar <span className="font-mono text-amber-300">dataSource: &quot;DISCONNECTED&quot;</span> döndürür; örnek simülasyon verileri yalnızca <span className="font-mono text-[#67E8F9]">/api/v1/simulation/*</span> altındadır.
          </p>
        </div>

        <div className="grid grid-cols-1 lg:grid-cols-12">
          <div className="divide-y divide-[#1C3156]/60 border-b border-[#1C3156] lg:col-span-5 lg:border-r lg:border-b-0">
            {API_ENDPOINTS.map((ep) => (
              <div key={ep.path} className="flex items-center justify-between gap-3 px-5 py-3.5 hover:bg-[#112240]/50">
                <div className="min-w-0">
                  <div className="flex items-center gap-2 font-mono text-xs">
                    <span className="text-[#67E8F9] font-semibold">{ep.method}</span>
                    <span className="truncate text-white">{ep.path}</span>
                  </div>
                  <div className="mt-1 text-xs text-[#94A3B8]">{ep.title}</div>
                </div>
                <button
                  type="button"
                  onClick={() => void executeEndpoint(ep.path)}
                  className="inline-flex items-center gap-1.5 rounded-md border border-[#2B4675] bg-[#0D1B33] px-3 py-1.5 text-xs font-medium text-[#E2E8F0] transition-colors hover:border-[#3B82FF] hover:text-white whitespace-nowrap shrink-0 cursor-pointer"
                >
                  <Send className="h-3 w-3" />
                  Dene
                </button>
              </div>
            ))}
          </div>

          <div className="flex flex-col bg-[#060D1B] p-5 lg:col-span-7">
            <div className="mb-3 flex items-center justify-between text-xs">
              <span className="font-mono text-[#CBD5E1]">{selectedEndpoint}</span>
              <span className="font-mono text-[#67E8F9]">
                {loadingApi ? 'İstek gönderiliyor…' : apiStatus !== null ? `HTTP ${apiStatus}` : 'Hazır'}
              </span>
            </div>
            <pre className="max-h-[360px] flex-1 overflow-auto rounded-lg border border-[#1C3156] bg-[#0A1428] p-4 font-mono text-[11px] leading-relaxed text-[#CBD5E1]">
              {apiResponse || 'Sol taraftan bir uç nokta seçip "Dene" butonuna tıklayarak canlı JSON yanıtını inceleyin.'}
            </pre>
          </div>
        </div>
      </section>
    </div>
  );
}
