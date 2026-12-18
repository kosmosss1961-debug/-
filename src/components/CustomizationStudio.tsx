import React from 'react';
import { RotateCcw } from 'lucide-react';
import type {
  AnimationSpeed,
  ChatDensity,
  CustomizationSettings,
  ThemePreset,
} from '../types/app';

interface CustomizationStudioProps {
  settings: CustomizationSettings;
  onUpdateSettings: (patch: Partial<CustomizationSettings>) => void;
  onResetDefaults: () => void;
}

const THEME_PRESETS: Array<{ id: ThemePreset; name: string; desc: string; swatch: string }> = [
  { id: 'tgx-slate', name: 'Telegram X Slate', desc: 'Фирменный грифельный тёмный', swatch: '#1B2631' },
  { id: 'amoled', name: 'AMOLED Obsidian', desc: 'Глубокий чёрный без засвета', swatch: '#090C10' },
  { id: 'cobalt', name: 'Cobalt Turbo', desc: 'Насыщенный глубокий синий', swatch: '#111B2E' },
  { id: 'light', name: 'Nordic Light', desc: 'Чистая дневная палитра', swatch: '#F4F6F9' },
];

const ACCENT_SWATCHES = [
  { hex: '#4FA3E3', label: 'Небесный X' },
  { hex: '#3B82F6', label: 'Кобальт' },
  { hex: '#10B981', label: 'Изумруд' },
  { hex: '#F59E0B', label: 'Янтарь' },
  { hex: '#EC4899', label: 'Рубин' },
  { hex: '#6366F1', label: 'Индиго' },
];

export const CustomizationStudio: React.FC<CustomizationStudioProps> = ({
  settings,
  onUpdateSettings,
  onResetDefaults,
}) => {
  return (
    <div className="flex-1 overflow-y-auto vx-scroll p-4 md:p-6 lg:p-8">
      <div className="max-w-5xl mx-auto space-y-6">
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4 pb-4 border-b" style={{ borderColor: 'var(--vx-border)' }}>
          <div>
            <h1 className="font-display text-2xl font-bold tracking-tight">
              Глубокая кастомизация и анимации
            </h1>
            <p className="text-sm mt-1" style={{ color: 'var(--vx-text-secondary)' }}>
              Настройте палитру, геометрию пузырей, плотность списка и отклик анимаций до 120 Гц без нагрузки на процессор.
            </p>
          </div>
          <button
            type="button"
            onClick={onResetDefaults}
            className="px-4 py-2.5 rounded-xl text-xs font-semibold border flex items-center gap-2 vx-transition whitespace-nowrap shrink-0 min-h-[42px]"
            style={{
              backgroundColor: 'var(--vx-bg-surface)',
              borderColor: 'var(--vx-border)',
              color: 'var(--vx-text-primary)',
            }}
          >
            <RotateCcw className="w-4 h-4" />
            <span>Сбросить настройки</span>
          </button>
        </div>

        <div className="grid grid-cols-1 lg:grid-cols-12 gap-6 items-start">
          {/* Left Controls */}
          <div className="lg:col-span-7 space-y-5">
            {/* Theme Presets */}
            <div
              className="p-5 rounded-2xl border space-y-3"
              style={{
                backgroundColor: 'var(--vx-bg-surface)',
                borderColor: 'var(--vx-border)',
              }}
            >
              <h2 className="font-display text-base font-semibold">Тема оформления</h2>
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                {THEME_PRESETS.map((preset) => {
                  const active = settings.theme === preset.id;
                  return (
                    <button
                      key={preset.id}
                      type="button"
                      onClick={() => onUpdateSettings({ theme: preset.id })}
                      className="p-3 rounded-xl border text-left flex items-center gap-3 vx-transition min-h-[56px]"
                      style={{
                        backgroundColor: active ? 'var(--vx-accent-soft)' : 'var(--vx-bg-elevated)',
                        borderColor: active ? 'var(--vx-accent)' : 'var(--vx-border)',
                      }}
                    >
                      <span
                        className="w-8 h-8 rounded-lg border shrink-0"
                        style={{
                          backgroundColor: preset.swatch,
                          borderColor: 'rgba(148,163,184,0.35)',
                        }}
                      />
                      <span className="min-w-0">
                        <span className="block text-sm font-semibold truncate">{preset.name}</span>
                        <span className="block text-xs truncate" style={{ color: 'var(--vx-text-secondary)' }}>
                          {preset.desc}
                        </span>
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>

            {/* Accent & Bubble Radius */}
            <div
              className="p-5 rounded-2xl border space-y-5"
              style={{
                backgroundColor: 'var(--vx-bg-surface)',
                borderColor: 'var(--vx-border)',
              }}
            >
              <div className="space-y-2.5">
                <span className="block text-sm font-semibold">Акцентный цвет</span>
                <div className="flex flex-wrap gap-2.5">
                  {ACCENT_SWATCHES.map((sw) => {
                    const active = settings.accentColor.toLowerCase() === sw.hex.toLowerCase();
                    return (
                      <button
                        key={sw.hex}
                        type="button"
                        onClick={() => onUpdateSettings({ accentColor: sw.hex })}
                        aria-label={`Выбрать акцент ${sw.label}`}
                        className="px-3 py-2 rounded-xl border flex items-center gap-2 text-xs font-medium vx-transition min-h-[40px]"
                        style={{
                          backgroundColor: active ? 'var(--vx-accent-soft)' : 'var(--vx-bg-elevated)',
                          borderColor: active ? sw.hex : 'var(--vx-border)',
                        }}
                      >
                        <span className="w-4 h-4 rounded-full shrink-0" style={{ backgroundColor: sw.hex }} />
                        <span>{sw.label}</span>
                      </button>
                    );
                  })}
                </div>
              </div>

              <div className="space-y-2">
                <div className="flex items-center justify-between text-sm">
                  <span className="font-semibold">Скругление сообщений</span>
                  <span className="font-mono-tabular font-semibold" style={{ color: 'var(--vx-accent)' }}>
                    {settings.bubbleRadiusPx} px
                  </span>
                </div>
                <input
                  type="range"
                  min={4}
                  max={22}
                  value={settings.bubbleRadiusPx}
                  onChange={(e) => onUpdateSettings({ bubbleRadiusPx: Number(e.target.value) })}
                  aria-label="Радиус скругления сообщений"
                  className="w-full accent-sky-500 cursor-pointer"
                />
              </div>

              <div className="grid grid-cols-1 sm:grid-cols-3 gap-4 pt-1">
                <div className="space-y-1.5">
                  <span className="block text-xs font-medium" style={{ color: 'var(--vx-text-secondary)' }}>
                    Анимация интерфейса
                  </span>
                  <select
                    aria-label="Скорость анимации"
                    value={settings.animationSpeed}
                    onChange={(e) => onUpdateSettings({ animationSpeed: e.target.value as AnimationSpeed })}
                    className="w-full h-10 px-3 rounded-xl text-xs border outline-none"
                    style={{
                      backgroundColor: 'var(--vx-bg-elevated)',
                      borderColor: 'var(--vx-border)',
                      color: 'var(--vx-text-primary)',
                    }}
                  >
                    <option value="120hz">120 Гц (Плавная)</option>
                    <option value="balanced">Быстрая (110 мс)</option>
                    <option value="instant">Мгновенная (0 мс)</option>
                  </select>
                </div>

                <div className="space-y-1.5">
                  <span className="block text-xs font-medium" style={{ color: 'var(--vx-text-secondary)' }}>
                    Плотность чатов
                  </span>
                  <select
                    aria-label="Плотность списка чатов"
                    value={settings.density}
                    onChange={(e) => onUpdateSettings({ density: e.target.value as ChatDensity })}
                    className="w-full h-10 px-3 rounded-xl text-xs border outline-none"
                    style={{
                      backgroundColor: 'var(--vx-bg-elevated)',
                      borderColor: 'var(--vx-border)',
                      color: 'var(--vx-text-primary)',
                    }}
                  >
                    <option value="comfortable">Комфортная</option>
                    <option value="compact">Компактная</option>
                  </select>
                </div>

                <div className="space-y-1.5">
                  <span className="block text-xs font-medium" style={{ color: 'var(--vx-text-secondary)' }}>
                    Размер текста
                  </span>
                  <select
                    aria-label="Размер текста сообщений"
                    value={settings.fontSizePx}
                    onChange={(e) => onUpdateSettings({ fontSizePx: Number(e.target.value) as 14 | 15 | 16 })}
                    className="w-full h-10 px-3 rounded-xl text-xs border outline-none"
                    style={{
                      backgroundColor: 'var(--vx-bg-elevated)',
                      borderColor: 'var(--vx-border)',
                      color: 'var(--vx-text-primary)',
                    }}
                  >
                    <option value={14}>14 px (Плотный)</option>
                    <option value={15}>15 px (Стандарт)</option>
                    <option value={16}>16 px (Крупный)</option>
                  </select>
                </div>
              </div>

              <label className="flex items-center gap-2.5 pt-1 cursor-pointer select-none">
                <input
                  type="checkbox"
                  checked={settings.wallpaperPattern}
                  onChange={(e) => onUpdateSettings({ wallpaperPattern: e.target.checked })}
                  className="w-4 h-4 rounded"
                />
                <span className="text-xs" style={{ color: 'var(--vx-text-secondary)' }}>
                  Тонкий геометрический паттерн фона чатов
                </span>
              </label>
            </div>
          </div>

          {/* Right Live Preview */}
          <div
            className="lg:col-span-5 p-5 rounded-2xl border space-y-4"
            style={{
              backgroundColor: 'var(--vx-bg-surface)',
              borderColor: 'var(--vx-border)',
            }}
          >
            <div className="text-xs font-semibold" style={{ color: 'var(--vx-text-secondary)' }}>
              Живой предпросмотр диалога
            </div>

            <div className="space-y-3">
              <div className="flex justify-start">
                <div
                  className="px-3.5 py-2.5 border max-w-[85%] vx-transition"
                  style={{
                    backgroundColor: 'var(--vx-bubble-in)',
                    borderColor: 'var(--vx-border)',
                    borderRadius: `${settings.bubbleRadiusPx}px`,
                    fontSize: `${settings.fontSizePx}px`,
                  }}
                >
                  Плавная анимация без единого фриза даже на слабом железе.
                </div>
              </div>

              <div className="flex justify-end">
                <div
                  className="px-3.5 py-2.5 border max-w-[85%] vx-transition"
                  style={{
                    backgroundColor: 'var(--vx-bubble-out)',
                    color: 'var(--vx-bubble-out-text)',
                    borderColor: 'var(--vx-border)',
                    borderRadius: `${settings.bubbleRadiusPx}px`,
                    fontSize: `${settings.fontSizePx}px`,
                  }}
                >
                  Скругление {settings.bubbleRadiusPx}px, шрифт {settings.fontSizePx}px и мгновенный отклик.
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};
