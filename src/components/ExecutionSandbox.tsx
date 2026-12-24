import { useEffect, useState } from 'react';
import { RotateCcw, Send } from 'lucide-react';

interface AccountEntry {
  name: string;
  balance: number;
  nonce: number;
}

interface ReceiptItem {
  id: number;
  sender: string;
  recipient: string;
  amount: number;
  fee: number;
  nonce: number;
  success: boolean;
  message: string;
}

const INITIAL_ACCOUNTS: AccountEntry[] = [
  { name: 'alice', balance: 1000, nonce: 0 },
  { name: 'bob', balance: 250, nonce: 0 },
  { name: 'carol', balance: 100, nonce: 0 },
];

const encoder = new TextEncoder();

async function computeStateRoot(accounts: AccountEntry[]): Promise<string> {
  // Canonical sorted order mirroring Rust BTreeMap<Address, AccountState>
  const sorted = [...accounts].sort((a, b) => a.name.localeCompare(b.name));
  const serialized = sorted.map((a) => `${a.name}:${a.balance}:${a.nonce}`).join('|');
  const domain = encoder.encode('KYRAX_STATE_ROOT_PROTO_V1');
  const body = encoder.encode(serialized);
  const buf = new Uint8Array(4 + domain.length + body.length);
  new DataView(buf.buffer).setUint32(0, domain.length, true);
  buf.set(domain, 4);
  buf.set(body, 4 + domain.length);
  const digest = await crypto.subtle.digest('SHA-256', buf);
  return `0x${Array.from(new Uint8Array(digest))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('')}`;
}

export function ExecutionSandbox() {
  const [accounts, setAccounts] = useState<AccountEntry[]>(INITIAL_ACCOUNTS);
  const [sender, setSender] = useState('alice');
  const [recipient, setRecipient] = useState('bob');
  const [amount, setAmount] = useState('120');
  const [fee, setFee] = useState('5');
  const [nonceInput, setNonceInput] = useState('0');
  const [stateRoot, setStateRoot] = useState('');
  const [receipts, setReceipts] = useState<ReceiptItem[]>([]);
  const [nextId, setNextId] = useState(1);

  useEffect(() => {
    let cancelled = false;
    void computeStateRoot(accounts).then((root) => {
      if (!cancelled) setStateRoot(root);
    });
    return () => {
      cancelled = true;
    };
  }, [accounts]);

  function executeTx() {
    const parsedAmount = Number(amount);
    const parsedFee = Number(fee);
    const parsedNonce = Number(nonceInput);

    if (!Number.isInteger(parsedAmount) || parsedAmount < 0 || !Number.isInteger(parsedFee) || parsedFee < 0 || !Number.isInteger(parsedNonce) || parsedNonce < 0) {
      setReceipts((prev) => [
        { id: nextId, sender, recipient, amount: parsedAmount, fee: parsedFee, nonce: parsedNonce, success: false, message: 'Geçersiz tam sayı parametresi' },
        ...prev.slice(0, 5),
      ]);
      setNextId((n) => n + 1);
      return;
    }

    const senderAcct = accounts.find((a) => a.name === sender);
    if (!senderAcct) return;

    if (parsedNonce !== senderAcct.nonce) {
      setReceipts((prev) => [
        {
          id: nextId,
          sender,
          recipient,
          amount: parsedAmount,
          fee: parsedFee,
          nonce: parsedNonce,
          success: false,
          message: `InvalidNonce (beklenen: ${senderAcct.nonce}, gelen: ${parsedNonce}) — Replay reddedildi`,
        },
        ...prev.slice(0, 5),
      ]);
      setNextId((n) => n + 1);
      return;
    }

    const totalDebit = parsedAmount + parsedFee;
    if (senderAcct.balance < totalDebit) {
      setReceipts((prev) => [
        {
          id: nextId,
          sender,
          recipient,
          amount: parsedAmount,
          fee: parsedFee,
          nonce: parsedNonce,
          success: false,
          message: `InsufficientBalance (gerekli: ${totalDebit}, mevcut: ${senderAcct.balance})`,
        },
        ...prev.slice(0, 5),
      ]);
      setNextId((n) => n + 1);
      return;
    }

    setAccounts((prev) =>
      prev.map((acct) => {
        if (sender === recipient && acct.name === sender) {
          return { ...acct, balance: acct.balance - parsedFee, nonce: acct.nonce + 1 };
        }
        if (acct.name === sender) {
          return { ...acct, balance: acct.balance - totalDebit, nonce: acct.nonce + 1 };
        }
        if (acct.name === recipient) {
          return { ...acct, balance: acct.balance + parsedAmount };
        }
        return acct;
      })
    );
    setNonceInput(String(senderAcct.nonce + 1));
    setReceipts((prev) => [
      {
        id: nextId,
        sender,
        recipient,
        amount: parsedAmount,
        fee: parsedFee,
        nonce: parsedNonce,
        success: true,
        message: sender === recipient ? 'Self-transfer uygulandı (yalnızca fee düşüldü)' : 'Uygulandı — state_root güncellendi',
      },
      ...prev.slice(0, 5),
    ]);
    setNextId((n) => n + 1);
  }

  function resetAll() {
    setAccounts(INITIAL_ACCOUNTS);
    setSender('alice');
    setRecipient('bob');
    setAmount('120');
    setFee('5');
    setNonceInput('0');
    setReceipts([]);
  }

  return (
    <section className="rounded-xl border border-[#1C3156] bg-[#0A1428] overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-[#1C3156] px-6 py-4">
        <div>
          <div className="text-xs font-medium text-[#67E8F9]">Phase 3 Prototip · kyrax-execution Simülasyonu (DEMO)</div>
          <h2 className="mt-1 text-lg font-semibold text-white">Deterministik Durum Geçişi ve State Root Laboratuvarı</h2>
        </div>
        <button
          type="button"
          onClick={resetAll}
          className="inline-flex items-center gap-1.5 rounded-lg border border-[#2B4675] bg-[#0D1B33] px-3 py-1.5 text-xs font-medium text-[#E2E8F0] hover:border-[#3B82FF] whitespace-nowrap shrink-0 cursor-pointer"
        >
          <RotateCcw className="h-3.5 w-3.5" />
          Durumu Sıfırla
        </button>
      </div>

      <div className="grid grid-cols-1 gap-6 p-6 lg:grid-cols-12">
        <div className="space-y-4 lg:col-span-5">
          <div className="grid grid-cols-2 gap-3 text-xs">
            <label className="space-y-1">
              <span className="text-[#94A3B8]">Gönderici</span>
              <select
                value={sender}
                onChange={(e) => {
                  const next = e.target.value;
                  setSender(next);
                  const found = accounts.find((a) => a.name === next);
                  if (found) setNonceInput(String(found.nonce));
                }}
                className="w-full rounded-lg border border-[#1C3156] bg-[#060D1B] px-3 py-2 text-white"
              >
                {accounts.map((a) => (
                  <option key={a.name} value={a.name}>{a.name}</option>
                ))}
              </select>
            </label>
            <label className="space-y-1">
              <span className="text-[#94A3B8]">Alıcı (self-transfer denenebilir)</span>
              <select
                value={recipient}
                onChange={(e) => setRecipient(e.target.value)}
                className="w-full rounded-lg border border-[#1C3156] bg-[#060D1B] px-3 py-2 text-white"
              >
                {accounts.map((a) => (
                  <option key={a.name} value={a.name}>{a.name}</option>
                ))}
              </select>
            </label>
            <label className="space-y-1">
              <span className="text-[#94A3B8]">Miktar (base units)</span>
              <input
                type="number"
                min={0}
                value={amount}
                onChange={(e) => setAmount(e.target.value)}
                className="w-full rounded-lg border border-[#1C3156] bg-[#060D1B] px-3 py-2 font-mono text-white"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[#94A3B8]">Ücret / Fee</span>
              <input
                type="number"
                min={0}
                value={fee}
                onChange={(e) => setFee(e.target.value)}
                className="w-full rounded-lg border border-[#1C3156] bg-[#060D1B] px-3 py-2 font-mono text-white"
              />
            </label>
          </div>

          <label className="block space-y-1 text-xs">
            <span className="text-[#94A3B8]">Nonce (Replay testi için eski nonce girin)</span>
            <input
              type="number"
              min={0}
              value={nonceInput}
              onChange={(e) => setNonceInput(e.target.value)}
              className="w-full rounded-lg border border-[#1C3156] bg-[#060D1B] px-3 py-2 font-mono text-white"
            />
          </label>

          <button
            type="button"
            onClick={executeTx}
            className="inline-flex w-full items-center justify-center gap-2 rounded-lg bg-[#1E6FFF] px-4 py-2.5 text-sm font-medium text-white hover:bg-[#3B82FF] cursor-pointer"
          >
            <Send className="h-4 w-4" />
            İşlemi Uygula
          </button>
        </div>

        <div className="space-y-4 lg:col-span-7">
          <div className="overflow-hidden rounded-lg border border-[#1C3156] bg-[#060D1B]">
            <table className="w-full text-left text-xs">
              <thead className="border-b border-[#1C3156] text-[#94A3B8]">
                <tr>
                  <th className="px-4 py-2.5">Hesap (BTreeMap Sıralı)</th>
                  <th className="px-4 py-2.5 text-right">Bakiye (Units)</th>
                  <th className="px-4 py-2.5 text-right">Nonce</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[#1C3156]/60 font-mono">
                {accounts.map((a) => (
                  <tr key={a.name}>
                    <td className="px-4 py-2.5 text-[#67E8F9]">{a.name}</td>
                    <td className="px-4 py-2.5 text-right text-white tabular-nums">{a.balance.toLocaleString('tr-TR')}</td>
                    <td className="px-4 py-2.5 text-right text-[#CBD5E1] tabular-nums">{a.nonce}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>

          <div className="rounded-lg border border-[#1C3156] bg-[#060D1B] p-3.5">
            <div className="text-[11px] text-[#94A3B8]">Kanonik State Root (SHA-256 · KYRAX_STATE_ROOT_PROTO_V1)</div>
            <div className="mt-1 break-all font-mono text-xs text-[#67E8F9]">{stateRoot || '—'}</div>
          </div>

          <div className="space-y-1.5">
            <div className="text-[11px] font-medium text-[#94A3B8]">Son Yürütme Makbuzları (Receipts)</div>
            <div className="max-h-36 space-y-1.5 overflow-y-auto text-xs">
              {receipts.length === 0 ? (
                <div className="text-[#64748B]">Henüz işlem yürütülmedi.</div>
              ) : (
                receipts.map((r) => (
                  <div
                    key={r.id}
                    className={`rounded-lg border px-3 py-2 font-mono ${
                      r.success
                        ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-200'
                        : 'border-amber-500/40 bg-amber-500/10 text-amber-200'
                    }`}
                  >
                    #{r.id} {r.sender} → {r.recipient} ({r.amount}, n={r.nonce}): {r.message}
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
