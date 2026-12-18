import React, { useState } from 'react';
import { Check, Copy, Cpu, Download, Play } from 'lucide-react';
import { RUST_CORE_FILES } from '../data/rustCoreSources';
import { runWasmBufferBenchmark, type WasmBenchmarkResult } from '../engine/wasmKernel';

export const RustCoreInspector: React.FC = () => {
  const [selectedPath, setSelectedPath] = useState(RUST_CORE_FILES[0].path);
  const [copied, setCopied] = useState(false);
  const [bench, setBench] = useState<WasmBenchmarkResult | null>(null);
  const [running, setRunning] = useState(false);

  const activeFile = RUST_CORE_FILES.find((f) => f.path === selectedPath) ?? RUST_CORE_FILES[0];

  const handleCopy = async () => {
    await navigator.clipboard.writeText(activeFile.code);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1600);
  };

  const handleDownloadCrate = () => {
    const bundleText = RUST_CORE_FILES.map(
      (f) => `// ============================================================\n// FILE: ${f.path}\n// ============================================================\n\n${f.code}\n`
    ).join('\n');
    const blob = new Blob([bundleText], { type: 'text/plain;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = 'velox-tg-rust-asm-core.rs.txt';
    a.click();
    URL.revokeObjectURL(url);
  };

  const handleRunKernel = async () => {
    setRunning(true);
    try {
      const res = await runWasmBufferBenchmark(1024 * 1024);
      setBench(res);
    } finally {
      setRunning(false);
    }
  };

  return (
    <div className="flex-1 overflow-y-auto vx-scroll p-4 md:p-6 lg:p-8">
      <div className="max-w-6xl mx-auto space-y-6">
        <div className="flex flex-col md:flex-row md:items-center justify-between gap-4 pb-4 border-b" style={{ borderColor: 'var(--vx-border)' }}>
          <div>
            <h1 className="font-display text-2xl font-bold tracking-tight">
              Rust, машинный код (AVX2 / NEON) и WebAssembly
            </h1>
            <p className="text-sm mt-1" style={{ color: 'var(--vx-text-secondary)' }}>
              Исходный код модулей низкоуровневого движка без сборщика мусора и лишних аллокаций, а также живой WASM-микрокернел в браузере.
            </p>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={handleRunKernel}
              disabled={running}
              className="px-4 py-2.5 rounded-xl text-xs font-semibold text-white flex items-center gap-2 vx-transition min-h-[42px]"
              style={{ backgroundColor: 'var(--vx-accent)' }}
            >
              <Play className="w-4 h-4" />
              <span>{running ? 'Запуск 1 МБ...' : 'Тест WASM ядра (1 МБ)'}</span>
            </button>

            <button
              type="button"
              onClick={handleDownloadCrate}
              className="px-4 py-2.5 rounded-xl text-xs font-semibold border flex items-center gap-2 vx-transition min-h-[42px]"
              style={{
                backgroundColor: 'var(--vx-bg-surface)',
                borderColor: 'var(--vx-border)',
                color: 'var(--vx-text-primary)',
              }}
            >
              <Download className="w-4 h-4" />
              <span>Скачать Rust-ядро</span>
            </button>
          </div>
        </div>

        {bench && (
          <div
            className="p-4 rounded-2xl border grid grid-cols-2 sm:grid-cols-4 gap-4"
            style={{
              backgroundColor: 'var(--vx-bg-surface)',
              borderColor: 'var(--vx-accent)',
            }}
          >
            <div>
              <div className="text-xs" style={{ color: 'var(--vx-text-muted)' }}>Валидация WASM</div>
              <div className="font-mono-tabular text-sm font-bold mt-0.5 text-emerald-400">
                {bench.wasmValid ? 'Пройдена (бинарный)' : 'Ошибка'}
              </div>
            </div>
            <div>
              <div className="text-xs" style={{ color: 'var(--vx-text-muted)' }}>XOR + CRC (1 МБ)</div>
              <div className="font-mono-tabular text-sm font-bold mt-0.5">{bench.xorDurationMs} мс</div>
            </div>
            <div>
              <div className="text-xs" style={{ color: 'var(--vx-text-muted)' }}>Luma-сканер (1 МБ)</div>
              <div className="font-mono-tabular text-sm font-bold mt-0.5">{bench.lumaDurationMs} мс</div>
            </div>
            <div>
              <div className="text-xs" style={{ color: 'var(--vx-text-muted)' }}>Пропускная способность</div>
              <div className="font-mono-tabular text-sm font-bold mt-0.5" style={{ color: 'var(--vx-accent)' }}>
                {bench.throughputMbPerSec} МБ/с
              </div>
            </div>
          </div>
        )}

        <div className="grid grid-cols-1 lg:grid-cols-12 gap-5 items-start">
          {/* File Selector */}
          <div className="lg:col-span-4 space-y-2">
            {RUST_CORE_FILES.map((file) => {
              const active = file.path === selectedPath;
              return (
                <button
                  key={file.path}
                  type="button"
                  onClick={() => setSelectedPath(file.path)}
                  className="w-full p-3.5 rounded-2xl border text-left vx-transition"
                  style={{
                    backgroundColor: active ? 'var(--vx-accent-soft)' : 'var(--vx-bg-surface)',
                    borderColor: active ? 'var(--vx-accent)' : 'var(--vx-border)',
                  }}
                >
                  <div className="flex items-center gap-2">
                    <Cpu className="w-4 h-4 shrink-0" style={{ color: active ? 'var(--vx-accent)' : 'var(--vx-text-muted)' }} />
                    <span className="text-sm font-semibold truncate">{file.title}</span>
                  </div>
                  <div className="font-mono-tabular text-[11px] truncate mt-1" style={{ color: 'var(--vx-text-muted)' }}>
                    {file.path}
                  </div>
                  <div className="text-xs mt-1.5 line-clamp-2" style={{ color: 'var(--vx-text-secondary)' }}>
                    {file.summary}
                  </div>
                </button>
              );
            })}
          </div>

          {/* Code Viewer */}
          <div
            className="lg:col-span-8 rounded-2xl border overflow-hidden"
            style={{
              backgroundColor: 'var(--vx-bg-surface)',
              borderColor: 'var(--vx-border)',
            }}
          >
            <div
              className="px-4 py-2.5 border-b flex items-center justify-between gap-2"
              style={{
                backgroundColor: 'var(--vx-bg-elevated)',
                borderColor: 'var(--vx-border)',
              }}
            >
              <span className="font-mono-tabular text-xs font-medium truncate">{activeFile.path}</span>
              <button
                type="button"
                onClick={handleCopy}
                className="px-3 py-1.5 rounded-lg text-xs font-medium flex items-center gap-1.5 hover:bg-black/10 dark:hover:bg-white/10 vx-transition shrink-0"
              >
                {copied ? <Check className="w-3.5 h-3.5 text-emerald-400" /> : <Copy className="w-3.5 h-3.5" />}
                <span>{copied ? 'Скопировано' : 'Копировать'}</span>
              </button>
            </div>
            <pre className="p-4 text-xs font-mono-tabular overflow-x-auto max-h-[540px] leading-relaxed m-0">
              <code>{activeFile.code}</code>
            </pre>
          </div>
        </div>
      </div>
    </div>
  );
};
