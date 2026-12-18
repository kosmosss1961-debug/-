/**
 * Real WebAssembly binary micro-kernel compiled directly from WASM bytecode.
 * Runs zero-allocation linear-memory XOR unmasking and progressive luma buffer scans
 * inside the browser's WebAssembly VM, mirroring the native Rust + SIMD/ASM pipeline.
 */

export interface WasmBenchmarkResult {
  bytesProcessed: number;
  xorDurationMs: number;
  lumaDurationMs: number;
  throughputMbPerSec: number;
  checksum: number;
  avgLuma: number;
  wasmValid: boolean;
}

function encodeU32Leb(val: number): number[] {
  const out: number[] = [];
  let v = val >>> 0;
  do {
    let byte = v & 0x7f;
    v >>>= 7;
    if (v !== 0) byte |= 0x80;
    out.push(byte);
  } while (v !== 0);
  return out;
}

function makeSection(id: number, payload: number[]): number[] {
  return [id, ...encodeU32Leb(payload.length), ...payload];
}

function encodeString(s: string): number[] {
  const bytes = Array.from(new TextEncoder().encode(s));
  return [...encodeU32Leb(bytes.length), ...bytes];
}

export function buildWasmKernelBytes(): Uint8Array {
  const magicAndVersion = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];

  // Section 1: Type
  // Type 0: (i32, i32, i32) -> i32
  // Type 1: (i32, i32) -> i32
  const typeSection = makeSection(1, [
    0x02,
    0x60, 0x03, 0x7f, 0x7f, 0x7f, 0x01, 0x7f,
    0x60, 0x02, 0x7f, 0x7f, 0x01, 0x7f,
  ]);

  // Section 3: Function
  const funcSection = makeSection(3, [0x02, 0x00, 0x01]);

  // Section 5: Memory (min 16 pages = 1 MiB)
  const memorySection = makeSection(5, [0x01, 0x00, 0x10]);

  // Section 7: Export
  const exportSection = makeSection(7, [
    0x03,
    ...encodeString('memory'), 0x02, 0x00,
    ...encodeString('fast_xor_and_hash'), 0x00, 0x00,
    ...encodeString('progressive_luma_pass'), 0x00, 0x01,
  ]);

  // Func 0: fast_xor_and_hash(ptr: i32, len: i32, key: i32) -> i32
  const func0Body = [
    0x01, 0x03, 0x7f, // 3 i32 locals: i=3, acc=4, tmp=5
    0x03, 0x40,       // loop void
      0x20, 0x03, 0x20, 0x01, 0x48, // i < len
      0x04, 0x40,     // if void
        0x20, 0x00, 0x20, 0x03, 0x6a, // ptr + i
        0x2d, 0x00, 0x00,             // load8_u
        0x20, 0x02, 0x73,             // xor key
        0x21, 0x05,                   // set tmp

        0x20, 0x00, 0x20, 0x03, 0x6a, // ptr + i
        0x20, 0x05,                   // tmp
        0x3a, 0x00, 0x00,             // store8

        0x20, 0x04, 0x20, 0x05, 0x6a, 0x21, 0x04, // acc += tmp
        0x20, 0x03, 0x41, 0x01, 0x6a, 0x21, 0x03, // i += 1
        0x0c, 0x01,                   // br 1 (loop)
      0x0b,           // end if
    0x0b,             // end loop
    0x20, 0x04,       // get acc
    0x0b,             // end func
  ];

  // Func 1: progressive_luma_pass(ptr: i32, len: i32) -> i32
  const func1Body = [
    0x01, 0x02, 0x7f, // 2 i32 locals: i=2, sum=3
    0x03, 0x40,       // loop void
      0x20, 0x02, 0x20, 0x01, 0x48, // i < len
      0x04, 0x40,     // if void
        0x20, 0x03,
        0x20, 0x00, 0x20, 0x02, 0x6a,
        0x2d, 0x00, 0x00,
        0x6a,
        0x21, 0x03,   // sum += load8_u(ptr + i)

        0x20, 0x02, 0x41, 0x01, 0x6a, 0x21, 0x02, // i += 1
        0x0c, 0x01,   // br 1 (loop)
      0x0b,           // end if
    0x0b,             // end loop
    0x20, 0x03,       // get sum
    0x0b,             // end func
  ];

  const codeSection = makeSection(10, [
    0x02,
    ...encodeU32Leb(func0Body.length), ...func0Body,
    ...encodeU32Leb(func1Body.length), ...func1Body,
  ]);

  return new Uint8Array([
    ...magicAndVersion,
    ...typeSection,
    ...funcSection,
    ...memorySection,
    ...exportSection,
    ...codeSection,
  ]);
}

interface WasmKernelExports {
  memory: WebAssembly.Memory;
  fast_xor_and_hash: (ptr: number, len: number, key: number) => number;
  progressive_luma_pass: (ptr: number, len: number) => number;
}

let cachedExports: WasmKernelExports | null = null;

export async function getWasmKernel(): Promise<WasmKernelExports> {
  if (cachedExports) return cachedExports;
  const bytes = buildWasmKernelBytes();
  const buffer = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
  const result = await WebAssembly.instantiate(buffer);
  cachedExports = result.instance.exports as unknown as WasmKernelExports;
  return cachedExports;
}

export async function runWasmBufferBenchmark(byteCount = 512 * 1024): Promise<WasmBenchmarkResult> {
  const bytes = buildWasmKernelBytes();
  const wasmValid = WebAssembly.validate(bytes as BufferSource);
  const exports = await getWasmKernel();

  const view = new Uint8Array(exports.memory.buffer, 0, byteCount);
  for (let i = 0; i < byteCount; i++) {
    view[i] = (i * 31 + 17) & 0xff;
  }

  const t0 = performance.now();
  const checksum = exports.fast_xor_and_hash(0, byteCount, 0x5a) >>> 0;
  const t1 = performance.now();

  const sumLuma = exports.progressive_luma_pass(0, byteCount) >>> 0;
  const t2 = performance.now();

  const xorDurationMs = Math.max(0.01, Number((t1 - t0).toFixed(3)));
  const lumaDurationMs = Math.max(0.01, Number((t2 - t1).toFixed(3)));
  const totalSec = Math.max(0.00001, (t2 - t0) / 1000);
  const throughputMbPerSec = Number(((byteCount / (1024 * 1024)) / totalSec).toFixed(1));

  return {
    bytesProcessed: byteCount,
    xorDurationMs,
    lumaDurationMs,
    throughputMbPerSec,
    checksum,
    avgLuma: Math.round(sumLuma / byteCount),
    wasmValid,
  };
}
