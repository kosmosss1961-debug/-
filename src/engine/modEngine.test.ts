import test from 'node:test';
import assert from 'node:assert/strict';
import {
  computeAdaptiveMediaPlan,
  filterAndSortChats,
  resolveCallRoutingPlan,
  validateProxyInput,
  type ChatSummary,
  type ProxyNode,
} from './modEngine';
import { buildWasmKernelBytes } from './wasmKernel';

test('computeAdaptiveMediaPlan scales parallel streams and keeps preview slice small on slow network', () => {
  const slowPhoto = computeAdaptiveMediaPlan(2.0, 'photo', true, 'balanced');
  assert.equal(slowPhoto.parallelDcStreams, 3);
  assert.equal(slowPhoto.previewHeaderKb, 16);
  assert.ok(slowPhoto.estimatedFirstFrameMs < 100);

  const fastVideo = computeAdaptiveMediaPlan(45.0, 'video', true, 'lossless');
  assert.equal(fastVideo.parallelDcStreams, 8);
  assert.equal(fastVideo.progressiveChunkKb, 512);
});

test('resolveCallRoutingPlan forces UDP-over-TCP when proxy lacks UDP or force flag is set', () => {
  const vlessProxy: ProxyNode = {
    id: 'p1',
    label: 'VLESS Reality NL',
    host: '185.22.14.9',
    port: 10808,
    protocol: 'VLESS-TCP',
    region: 'Нидерланды',
    supportsUdp: false,
    pingMs: 38,
  };

  const plan = resolveCallRoutingPlan(vlessProxy, true, false, true);
  assert.equal(plan.ready, true);
  assert.equal(plan.tunnelMode, 'UdpOverTcpEncapsulated');
  assert.equal(plan.leakProtected, true);
  assert.equal(plan.warning, null);

  const direct = resolveCallRoutingPlan(vlessProxy, false, false, false);
  assert.equal(direct.tunnelMode, 'DirectBlocked');
  assert.ok(direct.warning !== null);
});

test('filterAndSortChats keeps pinned chats first and filters unread/search correctly', () => {
  const sample: ChatSummary[] = [
    {
      id: '1',
      title: 'Архитектура Rust',
      handle: '@rust_core',
      folder: 'channels',
      pinned: false,
      unreadCount: 4,
      lastMessage: 'Вышла сборка AVX2',
      lastTimestamp: '12:10',
      online: false,
      initials: 'АР',
      accentBg: '#2563EB',
    },
    {
      id: '2',
      title: 'Алексей Морозов',
      handle: '@alex_sys',
      folder: 'personal',
      pinned: true,
      unreadCount: 0,
      lastMessage: 'Созвон через SOCKS5 готов',
      lastTimestamp: '12:05',
      online: true,
      initials: 'АМ',
      accentBg: '#0EA5E9',
    },
  ];

  const all = filterAndSortChats(sample, 'all', '');
  assert.equal(all[0].id, '2');

  const unread = filterAndSortChats(sample, 'unread', '');
  assert.equal(unread.length, 1);
  assert.equal(unread[0].id, '1');

  const searched = filterAndSortChats(sample, 'all', 'socks5');
  assert.equal(searched.length, 1);
  assert.equal(searched[0].id, '2');
});

test('validateProxyInput rejects invalid host or port and accepts valid config', () => {
  assert.ok(
    validateProxyInput({
      label: '',
      host: '127.0.0.1',
      port: 1080,
      protocol: 'SOCKS5',
      region: 'DE',
      supportsUdp: true,
    }) !== null
  );

  assert.ok(
    validateProxyInput({
      label: 'My Proxy',
      host: '127.0.0.1',
      port: 70000,
      protocol: 'SOCKS5',
      region: 'DE',
      supportsUdp: true,
    }) !== null
  );

  assert.equal(
    validateProxyInput({
      label: 'Local WireGuard SOCKS',
      host: '127.0.0.1',
      port: 10808,
      protocol: 'WireGuard-SOCKS',
      region: 'Франкфурт',
      supportsUdp: true,
    }),
    null
  );
});

test('WASM binary kernel compiles, validates, and executes linear-memory operations', async () => {
  const bytes = buildWasmKernelBytes();
  assert.equal(WebAssembly.validate(bytes as BufferSource), true);

  const buf = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
  const inst = await WebAssembly.instantiate(buf);
  const exports = inst.instance.exports as {
    memory: WebAssembly.Memory;
    fast_xor_and_hash: (ptr: number, len: number, key: number) => number;
    progressive_luma_pass: (ptr: number, len: number) => number;
  };

  const mem = new Uint8Array(exports.memory.buffer, 0, 16);
  mem.set([10, 20, 30, 40]);

  const sumBefore = exports.progressive_luma_pass(0, 4);
  assert.equal(sumBefore, 100);

  const xorSum = exports.fast_xor_and_hash(0, 4, 0xff);
  assert.equal(mem[0], 10 ^ 0xff);
  assert.equal(xorSum, (10 ^ 0xff) + (20 ^ 0xff) + (30 ^ 0xff) + (40 ^ 0xff));
});
