import React, { useState } from 'react';
import { Gauge, Play, Sparkles, Zap } from 'lucide-react';
import { computeAdaptiveMediaPlan } from '../engine/modEngine';
import { runWasmBufferBenchmark, type WasmBenchmarkResult } from '../engine/wasmKernel';
import type { CustomizationSettings, MessageMedia } from '../types/app';

interface InstantMediaLabProps {
  settings: CustomizationSettings;
  onUpdateSettings: (patch: Partial<CustomizationSettings>) => void;
  onOpenMedia: (media: MessageMedia) => void;
}

export const InstantMediaLab: React.FC<InstantMediaLabProps> = ({
  settings,
  onUpdateSettings,
  onOpenMedia,
}) => {
  const [bandwidthMbps, setBandwidthMbps] = useState(8);
  const [mediaKind, setMediaKind] = useState<'photo' | 'video'>('video');
  const [benchResult, setBenchResult] = useState<WasmBenchmarkResult | null>(null);
  const [running, setRunning] = useState(false);

  const plan = computeAdaptiveMediaPlan(
    bandwidthMbps,
    mediaKind,
    settings.turboMediaPrefetch,
    settings.mediaQualityMode
  );

  const handleRunRealWasmDecode = async () => {
    setRunning(true);
    try {
      const res = await runWasmBufferBenchmark(512 * 1024);
      setBenchResult(res);
    } finally {
      setRunning(false);
    }
  };

  const sampleMedia: MessageMedia =
    mediaKind === 'photo'
      ? {
          kind: 'photo',
          url: '/src/assets/images/media_sample_alpine_1797588787016.jpg',
          caption: 'Альпийский рассвет · Мгновенная прогрессивная отрисовка',
          resolution: '4096 × 2304',
          sizeLabel: `Старт ${plan.previewHeaderKb} КБ · ${plan.parallelDcStreams} DC-потока`,
        }
      : {
          kind: 'video',
          url: '/src/assets/images/media_sample_city_night_1797588787084.jpg',
          caption: 'Ночной мегаполис 4K · Параллельный префетч кадров',
          resolution: '3840 × 2160',
          sizeLabel: `Старт ${plan.previewHeaderKb} КБ · Чанк ${plan.progressiveChunkKb} КБ`,
          durationSec: 42,
        };

  return (
    <div className="flex-1 overflow-y-auto vx-scroll p-4 md:p-6 lg:p-8">
      <div className="max-w-5xl mx-auto space-y-6">
        <div className="pb-4 border-b" style={{ borderColor: 'var(--vx-border)' }}>
          <h1 className="font-display text-2xl font-bold tracking-tight">
            Мгновенная загрузка фото и видео
          </h1>
          <p className="text-sm mt-1" style={{ color: 'var(--vx-text-secondary)' }}>
            Адаптивный параллельный префетч по нескольким DC-сокетам и SIMD/WASM декодирование первого кадра без мыла и задержек даже при слабом интернете.
          </p>
        </div>

        {/* Controls Grid */}
        <div className="grid grid-cols-1 lg:grid-cols-12 gap-6 items-start">
          <div
            className="lg:col-span-6 p-5 rounded-2xl border space-y-5"
            style={{
              backgroundColor: 'var(--vx-bg-surface)',
              borderColor: 'var(--vx-border)',
            }}
          >
            <div className="space-y-2">
              <div className="flex items-center justify-between text-sm">
                <span className="font-medium">Скорость канала пользователя</span>
                <span className="font-mono-tabular font-semibold" style={{ color: 'var(--vx-accent)' }}>
                  {bandwidthMbps} Мбит/с
                </span>
              </div>
              <input
                type="range"
                min={1}
                max={100}
                value={bandwidthMbps}
                onChange={(e) => setBandwidthMbps(Number(e.target.value))}
                aria-label="Скорость канала в Мбит/с"
                className="w-full accent-sky-500 cursor-pointer"
              />
              <div className="flex justify-between text-[11px] font-mono-tabular" style={{ color: 'var(--vx-text-muted)' }}>
                <span>1 Мбит/с (Слабый 3G)</span>
                <span>15 Мбит/с (4G)</span>
                <span>100 Мбит/с (Wi-Fi)</span>
              </div>
            </div>

            <div className="space-y-2">
              <span className="block text-sm font-medium">Тип медиапотока</span>
              <div className="grid grid-cols-2 gap-2 p-1 rounded-xl" style={{ backgroundColor: 'var(--vx-bg-elevated)' }}>
                <button
                  type="button"
                  onClick={() => setMediaKind('photo')}
                  className="py-2 px-3 rounded-lg text-xs font-semibold vx-transition min-h-[38px]"
                  style={{
                    backgroundColor: mediaKind === 'photo' ? 'var(--vx-bg-surface)' : 'transparent',
                    color: mediaKind === 'photo' ? 'var(--vx-accent)' : 'var(--vx-text-secondary)',
                  }}
                >
                  Фото (HDR / WebP)
                </button>
                <button
                  type="button"
                  onClick={() => setMediaKind('video')}
                  className="py-2 px-3 rounded-lg text-xs font-semibold vx-transition min-h-[38px]"
                  style={{
                    backgroundColor: mediaKind === 'video' ? 'var(--vx-bg-surface)' : 'transparent',
                    color: mediaKind === 'video' ? 'var(--vx-accent)' : 'var(--vx-text-secondary)',
                  }}
                >
                  Видео (HEVC / AV1)
                </button>
              </div>
            </div>

            <div className="space-y-2">
              <span className="block text-sm font-medium">Целевое качество</span>
              <div className="grid grid-cols-3 gap-1.5 p-1 rounded-xl" style={{ backgroundColor: 'var(--vx-bg-elevated)' }}>
                {[
                  { id: 'balanced', label: 'Баланс' },
                  { id: 'lossless', label: 'Макс. чёткость' },
                  { id: 'data-saver', label: 'Эконом' },
                ].map((q) => {
                  const active = settings.mediaQualityMode === q.id;
                  return (
                    <button
                      key={q.id}
                      type="button"
                      onClick={() =>
                        onUpdateSettings({
                          mediaQualityMode: q.id as CustomizationSettings['mediaQualityMode'],
                        })
                      }
                      className="py-2 px-2 rounded-lg text-xs font-medium vx-transition whitespace-nowrap min-h-[36px]"
                      style={{
                        backgroundColor: active ? 'var(--vx-bg-surface)' : 'transparent',
                        color: active ? 'var(--vx-accent)' : 'var(--vx-text-secondary)',
                      }}
                    >
                      {q.label}
                    </button>
                  );
                })}
              </div>
            </div>

            <div className="flex flex-wrap gap-2 pt-1">
              <button
                type="button"
                onClick={handleRunRealWasmDecode}
                disabled={running}
                className="flex-1 min-h-[44px] px-4 rounded-xl text-sm font-semibold text-white flex items-center justify-center gap-2 vx-transition"
                style={{ backgroundColor: 'var(--vx-accent)' }}
              >
                <Zap className="w-4 h-4" />
                <span>{running ? 'Обработка WASM...' : 'Замерить WASM-декодер'}</span>
              </button>

              <button
                type="button"
                onClick={() => onOpenMedia(sampleMedia)}
                className="min-h-[44px] px-4 rounded-xl text-sm font-semibold border flex items-center justify-center gap-2 vx-transition"
                style={{
                  backgroundColor: 'var(--vx-bg-elevated)',
                  borderColor: 'var(--vx-border)',
                  color: 'var(--vx-text-primary)',
                }}
              >
                <Play className="w-4 h-4" />
                <span>Открыть медиа</span>
              </button>
            </div>
          </div>

          {/* Calculated Pipeline & Live WASM Metrics */}
          <div className="lg:col-span-6 space-y-4">
            <div
              className="p-5 rounded-2xl border space-y-4"
              style={{
                backgroundColor: 'var(--vx-bg-surface)',
                borderColor: 'var(--vx-border)',
              }}
            >
              <div className="flex items-center justify-between">
                <h2 className="font-display text-base font-semibold">План доставки кадра</h2>
                <Gauge className="w-4 h-4" style={{ color: 'var(--vx-accent)' }} />
              </div>

              <div className="grid grid-cols-2 gap-4">
                <div>
                  <div className="text-xs" style={{ color: 'var(--vx-text-muted)' }}>Первый кадр на экране</div>
                  <div className="font-mono-tabular text-2xl font-bold mt-0.5" style={{ color: 'var(--vx-accent)' }}>
                    {plan.estimatedFirstFrameMs} мс
                  </div>
                </div>
                <div>
                  <div className="text-xs" style={{ color: 'var(--vx-text-muted)' }}>Параллельных DC-потоков</div>
                  <div className="font-mono-tabular text-2xl font-bold mt-0.5">
                    {plan.parallelDcStreams}×
                  </div>
                </div>
                <div>
                  <div className="text-xs" style={{ color: 'var(--vx-text-muted)' }}>Срез предпросмотра</div>
                  <div className="font-mono-tabular text-base font-semibold mt-0.5">
                    {plan.previewHeaderKb} КБ
                  </div>
                </div>
                <div>
                  <div className="text-xs" style={{ color: 'var(--vx-text-muted)' }}>Размер чанка</div>
                  <div className="font-mono-tabular text-base font-semibold mt-0.5">
                    {plan.progressiveChunkKb} КБ
                  </div>
                </div>
              </div>

              <div className="pt-3 border-t text-xs space-y-1" style={{ borderColor: 'var(--vx-border)', color: 'var(--vx-text-secondary)' }}>
                <div>Качество: <span className="font-semibold" style={{ color: 'var(--vx-text-primary)' }}>{plan.qualityLabel}</span></div>
                <div className="font-mono-tabular">{plan.codecPath}</div>
              </div>
            </div>

            {benchResult && (
              <div
                className="p-4 rounded-2xl border space-y-2"
                style={{
                  backgroundColor: 'var(--vx-bg-surface)',
                  borderColor: 'var(--vx-accent)',
                }}
              >
                <div className="flex items-center gap-2 text-sm font-semibold" style={{ color: 'var(--vx-accent)' }}>
                  <Sparkles className="w-4 h-4" />
                  <span>Реальный замер WebAssembly буфера (512 КБ)</span>
                </div>
                <div className="grid grid-cols-3 gap-3 text-xs font-mono-tabular pt-1">
                  <div>
                    <div style={{ color: 'var(--vx-text-muted)' }}>XOR-демаскировка</div>
                    <div className="text-sm font-bold">{benchResult.xorDurationMs} мс</div>
                  </div>
                  <div>
                    <div style={{ color: 'var(--vx-text-muted)' }}>Luma-проход</div>
                    <div className="text-sm font-bold">{benchResult.lumaDurationMs} мс</div>
                  </div>
                  <div>
                    <div style={{ color: 'var(--vx-text-muted)' }}>Поток памяти</div>
                    <div className="text-sm font-bold">{benchResult.throughputMbPerSec} МБ/с</div>
                  </div>
                </div>
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
