import React, { useEffect, useState } from 'react';
import { X, Zap } from 'lucide-react';
import { runWasmBufferBenchmark, type WasmBenchmarkResult } from '../engine/wasmKernel';
import type { MessageMedia } from '../types/app';
import { AuthorizedMediaPreview } from './AuthorizedMedia';

interface MediaViewerModalProps {
  media: MessageMedia;
  onClose: () => void;
}

export const MediaViewerModal: React.FC<MediaViewerModalProps> = ({ media, onClose }) => {
  const [decodeStats, setDecodeStats] = useState<WasmBenchmarkResult | null>(null);

  useEffect(() => {
    let active = true;
    runWasmBufferBenchmark(128 * 1024).then((res) => {
      if (active) setDecodeStats(res);
    });
    return () => {
      active = false;
    };
  }, [media.url]);

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Просмотр медиафайла"
      className="fixed inset-0 z-50 flex flex-col bg-black/92 backdrop-blur-md text-white"
    >
      <div className="flex items-center justify-between px-4 md:px-6 h-14 border-b border-white/10 shrink-0">
        <div className="min-w-0">
          <div className="text-sm font-semibold truncate">{media.caption ?? 'Медиапоток Telegram'}</div>
          <div className="text-xs text-slate-400 font-mono-tabular truncate">
            {media.resolution} · {media.sizeLabel}
            {decodeStats ? ` · WASM буфер ${decodeStats.lumaDurationMs} мс` : ''}
          </div>
        </div>
        <button
          type="button"
          onClick={onClose}
          aria-label="Закрыть просмотр медиа"
          className="min-h-[44px] min-w-[44px] flex items-center justify-center rounded-xl hover:bg-white/10"
        >
          <X className="w-5 h-5" />
        </button>
      </div>

      <div className="flex-1 flex items-center justify-center p-4 overflow-hidden">
        <AuthorizedMediaPreview
          src={media.url}
          alt={media.caption ?? 'Медиа'}
          kind={media.kind}
          className="max-h-full max-w-full rounded-2xl object-contain shadow-2xl"
        />
      </div>

      <div className="px-4 md:px-6 py-3 border-t border-white/10 flex items-center justify-center gap-2 text-xs text-slate-300">
        <Zap className="w-3.5 h-3.5 text-sky-400" />
        <span>Потоковая загрузка напрямую из Telegram DC</span>
      </div>
    </div>
  );
};
