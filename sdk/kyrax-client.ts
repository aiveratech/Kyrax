/**
 * KYRAX TypeScript Client SDK (Draft v1)
 * Decoupled HTTP client consuming the versioned /api/v1/* node API contract.
 * Note: Against Phase 1–6 preview deployments, responses carry dataSource: "SIMULATED".
 */
import type {
  ApiEnvelope,
  ConsensusScenarioId,
  ConsensusSimulationResult,
  NetworkOverview,
  SimulatedAccount,
  SimulatedBlock,
  SimulatedTransaction,
  SimulatedValidator,
} from '../src/types/kyrax';

export interface KyraxClientOptions {
  baseUrl?: string;
}

export class KyraxClient {
  private readonly baseUrl: string;

  constructor(options: KyraxClientOptions = {}) {
    this.baseUrl = (options.baseUrl ?? '').replace(/\/$/, '');
  }

  private async getJson<T>(path: string): Promise<ApiEnvelope<T>> {
    const res = await fetch(`${this.baseUrl}${path}`);
    if (!res.ok) {
      throw new Error(`KYRAX API ${res.status} on ${path}`);
    }
    return (await res.json()) as ApiEnvelope<T>;
  }

  getNetwork(): Promise<ApiEnvelope<NetworkOverview>> {
    return this.getJson<NetworkOverview>('/api/v1/network');
  }

  getBlocks(): Promise<ApiEnvelope<SimulatedBlock[]>> {
    return this.getJson<SimulatedBlock[]>('/api/v1/blocks');
  }

  getTransactions(): Promise<ApiEnvelope<SimulatedTransaction[]>> {
    return this.getJson<SimulatedTransaction[]>('/api/v1/transactions');
  }

  getValidators(): Promise<ApiEnvelope<SimulatedValidator[]>> {
    return this.getJson<SimulatedValidator[]>('/api/v1/validators');
  }

  getAccount(address: string): Promise<ApiEnvelope<SimulatedAccount>> {
    return this.getJson<SimulatedAccount>(`/api/v1/accounts/${encodeURIComponent(address)}`);
  }

  async simulateConsensus(
    scenarioId: ConsensusScenarioId,
    totalValidators = 7
  ): Promise<ApiEnvelope<ConsensusSimulationResult>> {
    const res = await fetch(`${this.baseUrl}/api/v1/consensus/simulate`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ scenarioId, totalValidators }),
    });
    if (!res.ok) {
      throw new Error(`KYRAX API ${res.status} on /api/v1/consensus/simulate`);
    }
    return (await res.json()) as ApiEnvelope<ConsensusSimulationResult>;
  }
}
