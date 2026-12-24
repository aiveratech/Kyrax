import { useState } from 'react';
import {
  DOCUMENTATION_LIBRARY,
  ROADMAP_PHASES,
  SECURITY_CONTROLS,
  TESTNET_CHECKLIST,
} from '../data/architectureData';

interface DocsSecurityViewProps {
  mode: 'docs' | 'security' | 'roadmap';
}

export function DocsSecurityView({ mode }: DocsSecurityViewProps) {
  const [selectedDocId, setSelectedDocId] = useState(DOCUMENTATION_LIBRARY[0].id);
  const activeDoc =
    DOCUMENTATION_LIBRARY.find((d) => d.id === selectedDocId) ?? DOCUMENTATION_LIBRARY[0];

  if (mode === 'security') {
    return (
      <div className="space-y-6">
        <div className="border-b border-[#1C3156] pb-5">
          <div className="text-xs font-medium text-[#67E8F9]">Tehdit Modeli · Kriptografik Standartlar · Anahtar Hijyeni</div>
          <h1 className="mt-1 text-2xl font-bold text-white">KYRAX Güvenlik Merkezi</h1>
          <p className="mt-1 max-w-3xl text-sm text-[#94A3B8]">
            KYRAX kendi kriptografik algoritmasını icat etmez. Bağımsız güvenlik denetimi henüz yapılmamıştır (Phase 7 kapsamı).
          </p>
        </div>

        <div className="overflow-hidden rounded-xl border border-[#1C3156] bg-[#0A1428]">
          <div className="overflow-x-auto">
            <table className="w-full text-left text-sm">
              <thead className="border-b border-[#1C3156] text-xs font-medium text-[#94A3B8]">
                <tr>
                  <th className="px-6 py-3">Güvenlik Alanı</th>
                  <th className="px-4 py-3">Standart / Uygulama</th>
                  <th className="px-6 py-3 text-right">Mevcut Durum</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[#1C3156]/60 text-xs">
                {SECURITY_CONTROLS.map((row) => (
                  <tr key={row.area} className="hover:bg-[#112240]/50">
                    <td className="px-6 py-3.5 font-medium text-white">{row.area}</td>
                    <td className="px-4 py-3.5 font-mono text-[#CBD5E1]">{row.standard}</td>
                    <td className="px-6 py-3.5 text-right text-[#67E8F9] whitespace-nowrap">{row.status}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>

        <div className="overflow-hidden rounded-xl border border-[#1C3156] bg-[#0A1428]">
          <div className="border-b border-[#1C3156] px-6 py-4">
            <h2 className="text-base font-semibold text-white">Public Testnet Geçiş Kapısı (Bloker Listesi)</h2>
            <p className="mt-0.5 text-xs text-[#94A3B8]">
              Tüm maddeler doğrulanmadan Public Testnet veya Mainnet başlatılmayacaktır.
            </p>
          </div>
          <div className="divide-y divide-[#1C3156]/60 text-xs">
            {TESTNET_CHECKLIST.map((item) => (
              <div key={item.id} className="flex flex-col gap-1 px-6 py-3 sm:flex-row sm:items-center sm:justify-between">
                <span className="text-[#E2E8F0]">{item.label}</span>
                <span className={`font-mono shrink-0 ${item.done ? 'text-emerald-400' : 'text-amber-300'}`}>
                  {item.state}
                </span>
              </div>
            ))}
          </div>
        </div>

        <div className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-6 text-xs leading-relaxed text-[#CBD5E1]">
          <h2 className="text-sm font-semibold text-white">Özel Anahtar ve Çalıştırma Uyarısı</h2>
          <p className="mt-2">
            Private key hiçbir koşulda log dosyalarına, frontend kaynak koduna, git deposuna veya düz yapılandırma dosyalarına yazılmaz.
            Bu önizleme ortamında gerçek Rust ikili dosyası çalışmamaktadır; hiçbir adres veya bakiye gerçek ekonomik değer taşımaz.
          </p>
        </div>
      </div>
    );
  }

  if (mode === 'roadmap') {
    return (
      <div className="space-y-6">
        <div className="border-b border-[#1C3156] pb-5">
          <div className="text-xs font-medium text-[#67E8F9]">Phase 1 – Phase 7 Mühendislik Planı</div>
          <h1 className="mt-1 text-2xl font-bold text-white">Proje Yol Haritası</h1>
          <p className="mt-1 max-w-3xl text-sm text-[#94A3B8]">
            Her aşama kendi test ve doğrulama raporu tamamlanmadan bir sonraki üretim eşiğine geçirilmez.
          </p>
        </div>

        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          {ROADMAP_PHASES.map((p) => (
            <div key={p.phase} className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-5 space-y-3">
              <div className="flex items-center justify-between text-xs">
                <span className="font-mono font-semibold text-[#67E8F9]">{p.phase}</span>
                <span className="text-[#94A3B8]">{p.status}</span>
              </div>
              <h2 className="text-lg font-semibold text-white">{p.title}</h2>
              <div className="h-1.5 w-full overflow-hidden rounded-full bg-[#1C3156]">
                <div
                  className="h-full rounded-full bg-[#1E6FFF] transition-all"
                  style={{ width: `${p.progress}%` }}
                />
              </div>
              <ul className="space-y-1.5 pt-1 text-xs text-[#CBD5E1]">
                {p.items.map((item) => (
                  <li key={item} className="flex items-start gap-2">
                    <span className="text-[#3B82FF]">—</span>
                    <span>{item}</span>
                  </li>
                ))}
              </ul>
            </div>
          ))}
        </div>
      </div>
    );
  }

  return (
    <div className="space-y-6">
      <div className="border-b border-[#1C3156] pb-5">
        <div className="text-xs font-medium text-[#67E8F9]">ADR · Mimari · Araştırma · Raporlar</div>
        <h1 className="mt-1 text-2xl font-bold text-white">KYRAX Dokümantasyon Merkezi</h1>
        <p className="mt-1 text-sm text-[#94A3B8]">
          Tüm önemli mimari kararlar ve araştırma taslakları sürüm kontrolünde ADR dosyaları olarak saklanır.
        </p>
      </div>

      <div className="grid grid-cols-1 gap-6 lg:grid-cols-12">
        <div className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-3 lg:col-span-4 space-y-1">
          {DOCUMENTATION_LIBRARY.map((doc) => (
            <button
              key={doc.id}
              type="button"
              onClick={() => setSelectedDocId(doc.id)}
              className={`block w-full rounded-lg border px-3.5 py-2.5 text-left transition-colors cursor-pointer ${
                doc.id === activeDoc.id
                  ? 'border-[#3B82FF]/60 bg-[#1E6FFF]/15 text-white'
                  : 'border-transparent text-[#CBD5E1] hover:bg-[#112240]/60'
              }`}
            >
              <div className="text-[11px] text-[#67E8F9]">{doc.category}</div>
              <div className="mt-0.5 text-xs font-medium">{doc.title}</div>
            </button>
          ))}
        </div>

        <article className="rounded-xl border border-[#1C3156] bg-[#0A1428] p-6 lg:col-span-8 space-y-4">
          <div className="border-b border-[#1C3156] pb-4">
            <div className="font-mono text-xs text-[#64748B]">{activeDoc.path}</div>
            <h2 className="mt-1 text-xl font-semibold text-white">{activeDoc.title}</h2>
          </div>
          <div className="whitespace-pre-line text-sm leading-7 text-[#CBD5E1]">
            {activeDoc.body}
          </div>
        </article>
      </div>
    </div>
  );
}
