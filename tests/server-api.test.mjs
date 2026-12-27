import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { once } from 'node:events';

const SERVER_ENTRY = path.resolve(process.cwd(), 'server.ts');

async function findFreePort(host = '127.0.0.1') {
  const srv = http.createServer();
  srv.listen(0, host);
  await once(srv, 'listening');
  const addr = srv.address();
  const port = typeof addr === 'object' && addr ? addr.port : 0;
  srv.close();
  await once(srv, 'close');
  return port;
}

async function startMockRpc(handler, host = '127.0.0.1') {
  const srv = http.createServer((req, res) => {
    handler(req, res);
  });
  srv.listen(0, host);
  await once(srv, 'listening');
  const addr = srv.address();
  const port = typeof addr === 'object' && addr ? addr.port : 0;
  return {
    host,
    port,
    url: `http://${host}:${port}`,
    close: async () => {
      if (!srv.listening) return;
      srv.closeAllConnections?.();
      srv.close();
      await once(srv, 'close');
    },
  };
}

function validNodeStatus(overrides = {}) {
  return {
    node_id: 'kyrax-node-1',
    network: 'local-devnet',
    chain_id: 'kyrax-local-devnet-0',
    consensus_status: 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE',
    is_live_network: false,
    validator_address: 'kyx1_val1',
    peer_id: 'peer-1',
    p2p_listen_addr: '127.0.0.1:26656',
    rpc_listen_addr: '127.0.0.1:26657',
    current_height: 12,
    current_round: 0,
    finalized_height: 11,
    latest_finalized_hash: `0x${'ab'.repeat(32)}`,
    connected_peers: 3,
    connected_peer_ids: ['p2', 'p3', 'p4'],
    known_peer_addrs: [],
    watermark: {
      last_height: 12,
      last_round: 0,
      last_phase: 'Commit',
      last_signed_hash: null,
    },
    view_changes: 0,
    buffered_future_votes: 0,
    rejected_stale_messages: 0,
    rejected_invalid_messages: 0,
    halted: false,
    halted_reason: null,
    target_block_time_ms: 1500,
    ...overrides,
  };
}

function createStandardLiveHandler(statusFactory) {
  return (req, res) => {
    res.setHeader('Content-Type', 'application/json');
    if (req.url === '/status') {
      res.end(JSON.stringify(statusFactory()));
      return;
    }
    if (req.url === '/api/v1/validators') {
      res.end(
        JSON.stringify([
          {
            id: 'kyrax-node-1',
            address: 'kyx1_val1',
            voting_power: 100,
            active: true,
            is_self: true,
            consensus_status: 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE',
          },
          {
            id: 'kyrax-node-2',
            address: 'kyx1_val2',
            voting_power: 100,
            active: true,
            is_self: false,
            consensus_status: 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE',
          },
        ])
      );
      return;
    }
    if (req.url === '/api/v1/blocks') {
      res.end(
        JSON.stringify([
          {
            height: 11,
            round: 0,
            header_proposer: 'kyx1_val1',
            block_hash: `0x${'ab'.repeat(32)}`,
            prev_block_hash: `0x${'cd'.repeat(32)}`,
            voter_count: 4,
            voters: ['kyx1_val1', 'kyx1_val2'],
            commit_qc: { round: 0, votes: [] },
          },
        ])
      );
      return;
    }
    if (req.url === '/api/v1/blocks/11') {
      res.end(
        JSON.stringify({
          height: 11,
          round: 0,
          header_proposer: 'kyx1_val1',
          block_hash: `0x${'ab'.repeat(32)}`,
          prev_block_hash: `0x${'cd'.repeat(32)}`,
          voter_count: 4,
          voters: ['kyx1_val1', 'kyx1_val2'],
          commit_qc: { round: 0, votes: [] },
        })
      );
      return;
    }
    if (req.url === '/api/v1/peers') {
      res.end(
        JSON.stringify({
          node_id: 'kyrax-node-1',
          peer_id: 'peer-1',
          p2p_listen_addr: '127.0.0.1:26656',
          connected_peers: 3,
          peers: [{ peer_id: 'p2', listen_addr: '127.0.0.1:26666' }],
          known_peer_addrs: ['127.0.0.1:26666'],
        })
      );
      return;
    }
    res.statusCode = 404;
    res.end(JSON.stringify({ error: 'not found' }));
  };
}

async function startPortal(envOverrides = {}) {
  const port = await findFreePort('127.0.0.1');
  const baseUrl = `http://127.0.0.1:${port}`;
  let logs = '';
  const child = spawn(process.execPath, [SERVER_ENTRY], {
    cwd: process.cwd(),
    env: {
      ...process.env,
      NODE_ENV: 'production',
      PORT: String(port),
      KYRAX_PORTAL_API_TOKEN: '',
      PORTAL_HOST: '127.0.0.1',
      KYRAX_ALLOW_REMOTE_RPC: '0',
      KYRAX_NODE_RPCS: 'http://127.0.0.1:1',
      NO_PROXY: '127.0.0.1,127.0.0.2,localhost,::1',
      no_proxy: '127.0.0.1,127.0.0.2,localhost,::1',
      APP_URL: '',
      ...envOverrides,
    },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  child.stdout.on('data', (chunk) => {
    logs += chunk.toString();
  });
  child.stderr.on('data', (chunk) => {
    logs += chunk.toString();
  });

  let ready = false;
  for (let i = 0; i < 60; i++) {
    if (child.exitCode !== null) {
      throw new Error(`Portal exited early with code ${child.exitCode}: ${logs}`);
    }
    try {
      const res = await fetch(`${baseUrl}/healthz`, { signal: AbortSignal.timeout(300) });
      if (res.ok) {
        ready = true;
        break;
      }
    } catch {
      // Wait for listen
    }
    await new Promise((r) => setTimeout(r, 100));
  }

  if (!ready) {
    child.kill('SIGTERM');
    throw new Error(`Portal failed to become ready on ${baseUrl}: ${logs}`);
  }

  return {
    port,
    baseUrl,
    stop: async () => {
      if (child.exitCode !== null) return;
      child.kill('SIGTERM');
      const exitPromise = once(child, 'exit');
      const killTimer = setTimeout(() => {
        if (child.exitCode === null) child.kill('SIGKILL');
      }, 2000);
      killTimer.unref();
      await exitPromise;
      clearTimeout(killTimer);
    },
  };
}

test('DISCONNECTED mode returns no fabricated chain data and isolates simulation APIs', async (t) => {
  const portal = await startPortal();
  t.after(() => portal.stop());

  const hz = await fetch(`${portal.baseUrl}/healthz`);
  assert.equal(hz.status, 200);
  assert.equal(hz.headers.get('x-content-type-options'), 'nosniff');
  assert.equal(hz.headers.get('x-powered-by'), null);
  const hzBody = await hz.json();
  assert.equal(hzBody.consensusStatus, 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE');

  const healthRes = await fetch(`${portal.baseUrl}/api/v1/health`);
  assert.equal(healthRes.status, 200);
  assert.equal(healthRes.headers.get('cache-control'), 'no-store');
  const health = await healthRes.json();
  assert.equal(health.dataSource, 'DISCONNECTED');
  assert.equal(health.isLiveBlockchain, false);
  assert.equal(health.data.rustNodeConnected, false);
  assert.equal(health.data.consensusStatus, 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE');

  const net = await (await fetch(`${portal.baseUrl}/api/v1/network`)).json();
  assert.equal(net.dataSource, 'DISCONNECTED');
  assert.equal(net.data.connectionState, 'DISCONNECTED');
  assert.equal(net.data.blockHeight, 0);
  assert.equal(net.data.finalizedHeight, 0);
  assert.equal(net.data.activeValidators, 0);
  assert.equal(net.data.totalValidators, 0);
  assert.equal(net.data.targetBlockTimeMs, 2400);
  assert.equal(net.data.targetBlockTimeSource, 'devnet/genesis.example.json');
  assert.equal(net.data.consensusStatus, 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE');

  const blocks = await (await fetch(`${portal.baseUrl}/api/v1/blocks`)).json();
  assert.equal(blocks.dataSource, 'DISCONNECTED');
  assert.deepEqual(blocks.data, []);

  const blk1 = await fetch(`${portal.baseUrl}/api/v1/blocks/1`);
  assert.equal(blk1.status, 503);
  const blk1Json = await blk1.json();
  assert.equal(blk1Json.dataSource, 'DISCONNECTED');
  assert.equal(blk1Json.errorCode, 'RPC_DISCONNECTED');

  const badHeight = await fetch(`${portal.baseUrl}/api/v1/blocks/0`);
  assert.equal(badHeight.status, 400);
  assert.equal((await badHeight.json()).errorCode, 'INVALID_HEIGHT');

  const txs = await (await fetch(`${portal.baseUrl}/api/v1/transactions`)).json();
  assert.equal(txs.dataSource, 'DISCONNECTED');
  assert.deepEqual(txs.data, []);

  const txDetail = await fetch(`${portal.baseUrl}/api/v1/transactions/0xabc`);
  assert.equal(txDetail.status, 503);
  assert.equal((await txDetail.json()).errorCode, 'RPC_DISCONNECTED');

  const vals = await (await fetch(`${portal.baseUrl}/api/v1/validators`)).json();
  assert.equal(vals.dataSource, 'DISCONNECTED');
  assert.deepEqual(vals.data, []);

  const valDetail = await fetch(`${portal.baseUrl}/api/v1/validators/kyrax-node-1`);
  assert.equal(valDetail.status, 503);
  assert.equal((await valDetail.json()).errorCode, 'RPC_DISCONNECTED');

  const acct = await fetch(`${portal.baseUrl}/api/v1/accounts/kyx1_test`);
  assert.equal(acct.status, 503);
  assert.equal((await acct.json()).errorCode, 'RPC_DISCONNECTED');

  const peers = await (await fetch(`${portal.baseUrl}/api/v1/peers`)).json();
  assert.equal(peers.dataSource, 'DISCONNECTED');
  assert.equal(peers.data.connected, false);
  assert.deepEqual(peers.data.peers, []);

  const nodes = await (await fetch(`${portal.baseUrl}/api/v1/devnet/nodes`)).json();
  assert.equal(nodes.dataSource, 'DISCONNECTED');
  assert.ok(nodes.data.every((n) => n.online === false && n.height === 0));

  const search = await (await fetch(`${portal.baseUrl}/api/v1/search?q=1240`)).json();
  assert.equal(search.dataSource, 'DISCONNECTED');
  assert.deepEqual(search.data.blocks, []);
  assert.deepEqual(search.data.transactions, []);
  assert.deepEqual(search.data.validators, []);

  // Dedicated simulation routes remain isolated and explicitly labeled SIMULATED
  const simDataset = await (await fetch(`${portal.baseUrl}/api/v1/simulation/dataset`)).json();
  assert.equal(simDataset.dataSource, 'SIMULATED');
  assert.equal(simDataset.isLiveBlockchain, false);
  assert.equal(simDataset.data.network.consensusStatus, 'RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE');
  assert.ok(simDataset.data.blocks.length > 0);
  assert.ok(simDataset.data.validators.length > 0);

  const simSearch = await (await fetch(`${portal.baseUrl}/api/v1/simulation/search?q=1240`)).json();
  assert.equal(simSearch.dataSource, 'SIMULATED');
  assert.ok(simSearch.data.blocks.some((b) => b.height === 1240));

  const simValAddr = simDataset.data.validators[0].address;
  const simAcct = await (
    await fetch(`${portal.baseUrl}/api/v1/simulation/accounts/${encodeURIComponent(simValAddr)}`)
  ).json();
  assert.equal(simAcct.dataSource, 'SIMULATED');
  assert.equal(simAcct.data.address, simValAddr);

  const simPost = await fetch(`${portal.baseUrl}/api/v1/consensus/simulate`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ scenarioId: 'byzantine', totalValidators: 4 }),
  });
  assert.equal(simPost.status, 200);
  const simPostJson = await simPost.json();
  assert.equal(simPostJson.dataSource, 'SIMULATED');
  assert.equal(simPostJson.data.safetyPreserved, true);

  const badScenario = await fetch(`${portal.baseUrl}/api/v1/consensus/simulate`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ scenarioId: 'unknown_attack', totalValidators: 4 }),
  });
  assert.equal(badScenario.status, 400);
  assert.equal((await badScenario.json()).errorCode, 'INVALID_SCENARIO');

  const badJson = await fetch(`${portal.baseUrl}/api/v1/consensus/simulate`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: '{broken-json',
  });
  assert.equal(badJson.status, 400);
  assert.equal((await badJson.json()).errorCode, 'INVALID_JSON');

  const notFound = await fetch(`${portal.baseUrl}/api/v1/does-not-exist`);
  assert.equal(notFound.status, 404);
  assert.equal((await notFound.json()).errorCode, 'NOT_FOUND');
});

test('Unverified or spoofed RPC status responses never enable LIVE_LOCAL_DEVNET', async (t) => {
  const cases = [
    ['wrong consensus_status', () => validNodeStatus({ consensus_status: 'PRODUCTION_MAINNET' })],
    ['is_live_network true', () => validNodeStatus({ is_live_network: true })],
    ['empty node_id', () => validNodeStatus({ node_id: '' })],
    ['empty chain_id', () => validNodeStatus({ chain_id: '' })],
    ['missing finalized_height', () => {
      const st = validNodeStatus();
      delete st.finalized_height;
      return st;
    }],
    ['non-numeric current_height', () => validNodeStatus({ current_height: '12' })],
  ];

  const mocks = [];
  for (const [, factory] of cases) {
    mocks.push(
      await startMockRpc((req, res) => {
        res.setHeader('Content-Type', 'application/json');
        if (req.url === '/status') {
          res.end(JSON.stringify(factory()));
          return;
        }
        res.statusCode = 404;
        res.end('{}');
      })
    );
  }
  const nonJsonMock = await startMockRpc((_req, res) => {
    res.setHeader('Content-Type', 'text/plain');
    res.end('not-json');
  });
  const errorMock = await startMockRpc((_req, res) => {
    res.statusCode = 500;
    res.end(JSON.stringify({ error: 'internal failure' }));
  });
  t.after(async () => {
    await Promise.all([...mocks, nonJsonMock, errorMock].map((m) => m.close()));
  });

  const allBadRpcs = [
    ...mocks.map((m) => m.url),
    nonJsonMock.url,
    errorMock.url,
    'not-a-valid-url',
    'ftp://127.0.0.1:26657',
  ].join(',');

  const portal = await startPortal({ KYRAX_NODE_RPCS: allBadRpcs });
  t.after(() => portal.stop());

  const net = await (await fetch(`${portal.baseUrl}/api/v1/network`)).json();
  assert.equal(net.dataSource, 'DISCONNECTED');
  assert.equal(net.data.blockHeight, 0);

  const blks = await (await fetch(`${portal.baseUrl}/api/v1/blocks`)).json();
  assert.equal(blks.dataSource, 'DISCONNECTED');
  assert.deepEqual(blks.data, []);

  const blk1 = await fetch(`${portal.baseUrl}/api/v1/blocks/1`);
  assert.equal(blk1.status, 503);
});

test('Verified LIVE_LOCAL_DEVNET keeps unavailable fields null, handles disconnect and halted nodes', async (t) => {
  let halted = false;
  let blockTimeOverride = 1500;
  const mock = await startMockRpc(
    createStandardLiveHandler(() =>
      validNodeStatus({
        halted,
        halted_reason: halted ? 'watermark mismatch' : null,
        target_block_time_ms: blockTimeOverride,
        genesis_hash: 'abcd1234abcd1234abcd1234abcd1234abcd1234abcd1234abcd1234abcd1234',
      })
    )
  );
  t.after(() => mock.close());

  const portal = await startPortal({ KYRAX_NODE_RPCS: mock.url });
  t.after(() => portal.stop());

  const net = await (await fetch(`${portal.baseUrl}/api/v1/network`)).json();
  assert.equal(net.dataSource, 'LIVE_LOCAL_DEVNET');
  assert.equal(net.isLiveBlockchain, false);
  assert.equal(net.data.connectionState, 'CONNECTED_LOCAL_DEVNET');
  assert.equal(net.data.blockHeight, 12);
  assert.equal(net.data.finalizedHeight, 11);
  assert.equal(net.data.activeValidators, 2);
  assert.equal(net.data.targetBlockTimeMs, 1500);
  assert.equal(net.data.targetBlockTimeSource, 'live-node-rpc');
  assert.equal(
    net.data.genesisHash,
    'abcd1234abcd1234abcd1234abcd1234abcd1234abcd1234abcd1234abcd1234'
  );

  const blks = await (await fetch(`${portal.baseUrl}/api/v1/blocks`)).json();
  assert.equal(blks.dataSource, 'LIVE_LOCAL_DEVNET');
  assert.equal(blks.data.length, 1);
  assert.equal(blks.data[0].transactionsRoot, null);
  assert.equal(blks.data[0].stateRoot, null);
  assert.equal(blks.data[0].timestamp, null);
  assert.equal(blks.data[0].finalityStatus, 'Finalized (Live Devnet)');

  const vals = await (await fetch(`${portal.baseUrl}/api/v1/validators`)).json();
  assert.equal(vals.dataSource, 'LIVE_LOCAL_DEVNET');
  assert.equal(vals.data[0].uptimePercent, null);
  assert.equal(vals.data[0].proposedBlocks, 1);
  assert.equal(vals.data[1].proposedBlocks, 0);

  // Invalid live target_block_time_ms (< 250ms) falls back to real genesis config
  blockTimeOverride = 100;
  const fallbackNet = await (await fetch(`${portal.baseUrl}/api/v1/network`)).json();
  assert.equal(fallbackNet.dataSource, 'LIVE_LOCAL_DEVNET');
  assert.equal(fallbackNet.data.targetBlockTimeMs, 2400);
  assert.equal(fallbackNet.data.targetBlockTimeSource, 'devnet/genesis.example.json');

  // Internal node RPC URLs must not be leaked in public portal JSON responses
  const healthLive = await (await fetch(`${portal.baseUrl}/api/v1/health`)).json();
  assert.equal(healthLive.data.connectedRpc, undefined);
  assert.equal(healthLive.data.nodeId, 'kyrax-node-1');
  const peersLive = await (await fetch(`${portal.baseUrl}/api/v1/peers`)).json();
  assert.equal(peersLive.data.rpcSource, undefined);
  assert.equal(peersLive.data.nodeId, 'kyrax-node-1');
  const metricsLive = await (await fetch(`${portal.baseUrl}/api/v1/metrics`)).json();
  assert.equal(metricsLive.data.rpcSource, undefined);
  assert.equal(metricsLive.data.nodeId, 'kyrax-node-1');
  assert.ok(!net.data.rustToolchainNote.includes('http://'));

  // Halted node reports 503 honestly while remaining LIVE_LOCAL_DEVNET
  halted = true;
  const haltedHealth = await fetch(`${portal.baseUrl}/api/v1/health`);
  assert.equal(haltedHealth.status, 503);
  const haltedJson = await haltedHealth.json();
  assert.equal(haltedJson.dataSource, 'LIVE_LOCAL_DEVNET');
  assert.equal(haltedJson.data.status, 'halted');
  assert.equal(haltedJson.data.haltedReason, 'watermark mismatch');

  // Disconnecting the RPC immediately transitions back to DISCONNECTED
  await mock.close();
  const afterDrop = await (await fetch(`${portal.baseUrl}/api/v1/network`)).json();
  assert.equal(afterDrop.dataSource, 'DISCONNECTED');
  assert.equal(afterDrop.data.blockHeight, 0);
  const afterDropBlk = await fetch(`${portal.baseUrl}/api/v1/blocks/11`);
  assert.equal(afterDropBlk.status, 503);
});

test('target_block_time_ms reads custom KYRAX_GENESIS_FILE and rejects invalid (<250ms) entries', async (t) => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'kyrax-genesis-test-'));
  const validGenesisPath = path.join(tmpDir, 'valid-genesis.json');
  const invalidGenesisPath = path.join(tmpDir, 'invalid-genesis.json');
  fs.writeFileSync(validGenesisPath, JSON.stringify({ target_block_time_ms: 3200 }));
  fs.writeFileSync(invalidGenesisPath, JSON.stringify({ target_block_time_ms: 150 }));
  t.after(() => fs.rmSync(tmpDir, { recursive: true, force: true }));

  const validPortal = await startPortal({ KYRAX_GENESIS_FILE: validGenesisPath });
  t.after(() => validPortal.stop());
  const validNet = await (await fetch(`${validPortal.baseUrl}/api/v1/network`)).json();
  assert.equal(validNet.dataSource, 'DISCONNECTED');
  assert.equal(validNet.data.targetBlockTimeMs, 3200);
  assert.ok(validNet.data.targetBlockTimeSource.endsWith('valid-genesis.json'));

  const invalidPortal = await startPortal({ KYRAX_GENESIS_FILE: invalidGenesisPath });
  t.after(() => invalidPortal.stop());
  const invalidNet = await (await fetch(`${invalidPortal.baseUrl}/api/v1/network`)).json();
  assert.equal(invalidNet.data.targetBlockTimeMs, 2400);
  assert.equal(invalidNet.data.targetBlockTimeSource, 'devnet/genesis.example.json');
});

test('Loopback RPC guard blocks non-loopback and credentialed URLs by default', async (t) => {
  let remoteHits = 0;
  let loopbackHits = 0;
  const remoteHandler = createStandardLiveHandler(() => validNodeStatus());
  const loopbackHandler = createStandardLiveHandler(() => validNodeStatus());

  const remoteMock = await startMockRpc((req, res) => {
    remoteHits += 1;
    remoteHandler(req, res);
  }, '127.0.0.2');
  const loopbackMock = await startMockRpc((req, res) => {
    loopbackHits += 1;
    loopbackHandler(req, res);
  }, '127.0.0.1');
  t.after(async () => {
    await Promise.all([remoteMock.close(), loopbackMock.close()]);
  });

  // Default KYRAX_ALLOW_REMOTE_RPC=0 rejects 127.0.0.2 without dialing it
  const blockedPortal = await startPortal({
    KYRAX_ALLOW_REMOTE_RPC: '0',
    KYRAX_NODE_RPCS: remoteMock.url,
  });
  t.after(() => blockedPortal.stop());
  const blockedNet = await (await fetch(`${blockedPortal.baseUrl}/api/v1/network`)).json();
  assert.equal(blockedNet.dataSource, 'DISCONNECTED');
  assert.equal(remoteHits, 0);

  // Explicit KYRAX_ALLOW_REMOTE_RPC=1 allows 127.0.0.2
  const allowedPortal = await startPortal({
    KYRAX_ALLOW_REMOTE_RPC: '1',
    KYRAX_NODE_RPCS: remoteMock.url,
  });
  t.after(() => allowedPortal.stop());
  const allowedNet = await (await fetch(`${allowedPortal.baseUrl}/api/v1/network`)).json();
  assert.equal(allowedNet.dataSource, 'LIVE_LOCAL_DEVNET');
  assert.ok(remoteHits > 0);

  // Embedded credentials are always rejected without dialing even when remote RPC is enabled
  const credUrl = `http://user:pass@127.0.0.1:${loopbackMock.port}`;
  const credPortal = await startPortal({
    KYRAX_ALLOW_REMOTE_RPC: '1',
    KYRAX_NODE_RPCS: credUrl,
  });
  t.after(() => credPortal.stop());
  const credNet = await (await fetch(`${credPortal.baseUrl}/api/v1/network`)).json();
  assert.equal(credNet.dataSource, 'DISCONNECTED');
  assert.equal(loopbackHits, 0);
});

test('Bearer token auth, CORS origin checks, and rate limiting protect /api/*', async (t) => {
  const token = 'kyrax-ci-test-token-value';
  const authPortal = await startPortal({ KYRAX_PORTAL_API_TOKEN: token });
  t.after(() => authPortal.stop());

  // /healthz remains accessible for container liveness checks
  assert.equal((await fetch(`${authPortal.baseUrl}/healthz`)).status, 200);

  // Missing, malformed, or wrong Bearer tokens rejected across /api/*
  for (const pathName of ['/api/v1/network', '/api/v1/blocks', '/api/v1/simulation/dataset']) {
    assert.equal((await fetch(`${authPortal.baseUrl}${pathName}`)).status, 401);
    assert.equal(
      (
        await fetch(`${authPortal.baseUrl}${pathName}`, {
          headers: { Authorization: 'Bearer wrong-token' },
        })
      ).status,
      401
    );
    assert.equal(
      (
        await fetch(`${authPortal.baseUrl}${pathName}`, {
          headers: { Authorization: `Basic ${token}` },
        })
      ).status,
      401
    );
    assert.equal(
      (
        await fetch(`${authPortal.baseUrl}${pathName}`, {
          headers: { Authorization: `Bearer ${token}` },
        })
      ).status,
      200
    );
  }

  // CORS Origin guard on mutating requests
  const crossOrigin = await fetch(`${authPortal.baseUrl}/api/v1/consensus/simulate`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${token}`,
      'Content-Type': 'application/json',
      Origin: 'https://evil.example',
    },
    body: JSON.stringify({ scenarioId: 'normal', totalValidators: 4 }),
  });
  assert.equal(crossOrigin.status, 403);
  assert.equal((await crossOrigin.json()).errorCode, 'CORS_ORIGIN_FORBIDDEN');

  const malformedOrigin = await fetch(`${authPortal.baseUrl}/api/v1/consensus/simulate`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${token}`,
      'Content-Type': 'application/json',
      Origin: 'not-a-valid-origin',
    },
    body: JSON.stringify({ scenarioId: 'normal', totalValidators: 4 }),
  });
  assert.equal(malformedOrigin.status, 403);
  assert.equal((await malformedOrigin.json()).errorCode, 'CORS_ORIGIN_INVALID');

  const sameOrigin = await fetch(`${authPortal.baseUrl}/api/v1/consensus/simulate`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${token}`,
      'Content-Type': 'application/json',
      Origin: authPortal.baseUrl,
    },
    body: JSON.stringify({ scenarioId: 'normal', totalValidators: 4 }),
  });
  assert.equal(sameOrigin.status, 200);

  // Simulation POST rate limit (30/min): 1 already succeeded above, so 29 more allowed, then 429
  for (let i = 0; i < 29; i++) {
    const r = await fetch(`${authPortal.baseUrl}/api/v1/consensus/simulate`, {
      method: 'POST',
      headers: {
        Authorization: `Bearer ${token}`,
        'Content-Type': 'application/json',
      },
      body: JSON.stringify({ scenarioId: 'normal', totalValidators: 4 }),
    });
    assert.equal(r.status, 200, `Expected 200 on request #${i + 2}, got ${r.status}`);
  }
  const limitedPost = await fetch(`${authPortal.baseUrl}/api/v1/consensus/simulate`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${token}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ scenarioId: 'normal', totalValidators: 4 }),
  });
  assert.equal(limitedPost.status, 429);
  assert.ok(Number(limitedPost.headers.get('retry-after')) >= 1);
  assert.equal((await limitedPost.json()).errorCode, 'RATE_LIMITED');

  // General /api/* rate limit (120/min) on a clean portal instance
  const rlPortal = await startPortal();
  t.after(() => rlPortal.stop());
  for (let i = 0; i < 120; i++) {
    const r = await fetch(`${rlPortal.baseUrl}/api/v1/health`);
    assert.equal(r.status, 200, `Expected 200 on GET #${i + 1}, got ${r.status}`);
  }
  const limitedGet = await fetch(`${rlPortal.baseUrl}/api/v1/health`);
  assert.equal(limitedGet.status, 429);
  assert.ok(Number(limitedGet.headers.get('retry-after')) >= 1);
  assert.equal((await limitedGet.json()).errorCode, 'RATE_LIMITED');

  // Spoofing X-Forwarded-For must NOT bypass rate limiting when KYRAX_TRUST_PROXY is unset
  const spoofedXff = await fetch(`${rlPortal.baseUrl}/api/v1/health`, {
    headers: { 'X-Forwarded-For': '203.0.113.99' },
  });
  assert.equal(spoofedXff.status, 429);

  // Placeholder APP_URL (e.g. "MY_APP_URL" from .env.example) must not break same-origin POSTs
  const appUrlPortal = await startPortal({ APP_URL: 'MY_APP_URL' });
  t.after(() => appUrlPortal.stop());
  const okWithPlaceholder = await fetch(`${appUrlPortal.baseUrl}/api/v1/consensus/simulate`, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      Origin: appUrlPortal.baseUrl,
    },
    body: JSON.stringify({ scenarioId: 'normal', totalValidators: 4 }),
  });
  assert.equal(okWithPlaceholder.status, 200);
  const blockedCrossWithPlaceholder = await fetch(
    `${appUrlPortal.baseUrl}/api/v1/consensus/simulate`,
    {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        Origin: 'https://evil.example',
        'X-Forwarded-Host': 'evil.example',
      },
      body: JSON.stringify({ scenarioId: 'normal', totalValidators: 4 }),
    }
  );
  assert.equal(blockedCrossWithPlaceholder.status, 403);

  // Oversized JSON (>256kb) returns structured JSON 413, not HTML error page
  const bigBody = JSON.stringify({ scenarioId: 'normal', padding: 'x'.repeat(270 * 1024) });
  const tooLarge = await fetch(`${appUrlPortal.baseUrl}/api/v1/consensus/simulate`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: bigBody,
  });
  assert.equal(tooLarge.status, 413);
  assert.equal((await tooLarge.json()).errorCode, 'PAYLOAD_TOO_LARGE');

  // Malformed JSON returns structured JSON 400
  const badJson = await fetch(`${appUrlPortal.baseUrl}/api/v1/consensus/simulate`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: '{invalid-json',
  });
  assert.equal(badJson.status, 400);
  assert.equal((await badJson.json()).errorCode, 'INVALID_JSON');

  // Explicit KYRAX_TRUST_PROXY=1 honors X-Forwarded-For for rate-limit bucket separation
  const trustedPortal = await startPortal({ KYRAX_TRUST_PROXY: '1' });
  t.after(() => trustedPortal.stop());
  for (let i = 0; i < 30; i++) {
    const r = await fetch(`${trustedPortal.baseUrl}/api/v1/consensus/simulate`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        'X-Forwarded-For': '198.51.100.10',
      },
      body: JSON.stringify({ scenarioId: 'normal', totalValidators: 4 }),
    });
    assert.equal(r.status, 200);
  }
  const clientALimited = await fetch(`${trustedPortal.baseUrl}/api/v1/consensus/simulate`, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      'X-Forwarded-For': '198.51.100.10',
    },
    body: JSON.stringify({ scenarioId: 'normal', totalValidators: 4 }),
  });
  assert.equal(clientALimited.status, 429);
  const clientBAllowed = await fetch(`${trustedPortal.baseUrl}/api/v1/consensus/simulate`, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      'X-Forwarded-For': '198.51.100.11',
    },
    body: JSON.stringify({ scenarioId: 'normal', totalValidators: 4 }),
  });
  assert.equal(clientBAllowed.status, 200);
});


test('portal binds to loopback by default and requires a token for non-loopback binds', async (t) => {
  const localPortal = await startPortal();
  t.after(() => localPortal.stop());
  await assert.rejects(
    fetch(`http://127.0.0.2:${localPortal.port}/healthz`, { signal: AbortSignal.timeout(500) })
  );

  await assert.rejects(
    startPortal({ PORTAL_HOST: '0.0.0.0', KYRAX_PORTAL_API_TOKEN: '' }),
    /exited early/
  );

  const remotePortal = await startPortal({
    PORTAL_HOST: '0.0.0.0',
    KYRAX_PORTAL_API_TOKEN: 'required-external-bind-token',
  });
  t.after(() => remotePortal.stop());

  const denied = await fetch(`${remotePortal.baseUrl}/api/v1/health`);
  assert.equal(denied.status, 401);
  const allowed = await fetch(`${remotePortal.baseUrl}/api/v1/health`, {
    headers: { Authorization: 'Bearer required-external-bind-token' },
  });
  assert.equal(allowed.status, 200);
});
