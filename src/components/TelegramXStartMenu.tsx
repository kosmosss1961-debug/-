import React from 'react';
import {
  Cpu,
  EyeOff,
  Gauge,
  LogOut,
  MessageSquare,
  Moon,
  Palette,
  PhoneCall,
  ShieldCheck,
  Sparkles,
  Sun,
  UserCheck,
  X,
  Zap,
} from 'lucide-react';
import type { TgStatusResponse } from '../api/telegramApi';
import type { AppView, CustomizationSettings, ThemePreset } from '../types/app';
import { AuthorizedAvatar } from './AuthorizedMedia';

interface TelegramXStartMenuProps {
  tgStatus: TgStatusResponse;
  onLogout: () => void;
  activeView: AppView;
  onSelectView: (view: AppView) => void;
  unreadTotal: number;
  settings: CustomizationSettings;
  onUpdateSettings: (patch: Partial<CustomizationSettings>) => void;
  mobileOpen: boolean;
  onCloseMobile: () => void;
}

export const TelegramXStartMenu: React.FC<TelegramXStartMenuProps> = ({
  tgStatus,
  onLogout,
  activeView,
  onSelectView,
  unreadTotal,
  settings,
  onUpdateSettings,
  mobileOpen,
  onCloseMobile,
}) => {
  const me = tgStatus.me;
  const fullName = me ? [me.firstName, me.lastName].filter(Boolean).join(' ') || 'Telegram' : 'Гость VeloX';
  const subline = me
    ? `${me.username || me.id}${me.phone ? ` · ${me.phone}` : ''}`
    : tgStatus.configured
      ? 'Ожидается вход в Telegram'
      : 'Настройте TG_API_ID / TG_API_HASH';

  const navItems: Array<{
    id: AppView;
    label: string;
    subtitle: string;
    icon: React.ReactNode;
    badge?: string;
  }> = [
    {
      id: 'chats',
      label: 'Чаты',
      subtitle: tgStatus.authorized ? 'Реальные диалоги MTProto' : 'Вход в аккаунт Telegram',
      icon: <MessageSquare className="w-[18px] h-[18px]" />,
      badge: unreadTotal > 0 ? String(unreadTotal) : undefined,
    },
    {
      id: 'calls',
      label: 'Прокси, VPN и звонки',
      subtitle: tgStatus.proxy
        ? `${tgStatus.proxy.protocol} · ${tgStatus.proxy.host}:${tgStatus.proxy.port}`
        : 'Прямое соединение',
      icon: <PhoneCall className="w-[18px] h-[18px]" />,
    },
    {
      id: 'media',
      label: 'Быстрые медиа',
      subtitle: settings.turboMediaPrefetch ? 'Префетч SIMD активен' : 'Стандартный поток',
      icon: <Zap className="w-[18px] h-[18px]" />,
    },
    {
      id: 'customize',
      label: 'Кастомизация',
      subtitle: 'Темы, 120 Гц, интерфейс',
      icon: <Palette className="w-[18px] h-[18px]" />,
    },
    {
      id: 'rust-core',
      label: 'Rust и машинный код',
      subtitle: 'grammers MTProto · AVX2 / NEON',
      icon: <Cpu className="w-[18px] h-[18px]" />,
    },
  ];

  const themeChoices: Array<{ id: ThemePreset; label: string; icon: React.ReactNode }> = [
    { id: 'tgx-slate', label: 'TGX', icon: <Moon className="w-3.5 h-3.5" /> },
    { id: 'amoled', label: 'OLED', icon: <Sparkles className="w-3.5 h-3.5" /> },
    { id: 'light', label: 'Свет', icon: <Sun className="w-3.5 h-3.5" /> },
  ];

  const handleNavClick = (view: AppView) => {
    onSelectView(view);
    onCloseMobile();
  };

  const menuContent = (
    <div
      className="flex flex-col h-full select-none"
      style={{
        backgroundColor: 'var(--vx-bg-surface)',
        borderColor: 'var(--vx-border)',
        color: 'var(--vx-text-primary)',
      }}
    >
      {/* Modernized Telegram X Profile Header */}
      <div
        className="relative px-4 pt-4 pb-3.5 border-b"
        style={{
          borderColor: 'var(--vx-border)',
          background: `linear-gradient(155deg, color-mix(in srgb, var(--vx-accent) 20%, var(--vx-bg-elevated)) 0%, var(--vx-bg-surface) 88%)`,
        }}
      >
        <div className="flex items-start justify-between gap-2 mb-2">
          <div className="flex items-center gap-3 min-w-0">
            <AuthorizedAvatar
              src={me ? `/api/tg/avatar/${encodeURIComponent(me.id)}` : undefined}
              alt={fullName}
              initials={me ? fullName.slice(0, 2).toUpperCase() : 'VX'}
              accentBg="var(--vx-accent)"
              className="w-12 h-12"
            />
            <div className="min-w-0">
              <div className="font-display font-semibold text-base leading-tight truncate">
                VeloX
              </div>
              <div className="text-xs truncate mt-0.5" style={{ color: 'var(--vx-text-secondary)' }}>
                {fullName}
              </div>
            </div>
          </div>

          <button
            type="button"
            onClick={onCloseMobile}
            aria-label="Закрыть меню"
            className="lg:hidden min-h-[44px] min-w-[44px] flex items-center justify-center rounded-xl hover:bg-black/10 dark:hover:bg-white/10 vx-transition"
          >
            <X className="w-5 h-5" />
          </button>
        </div>

        <div className="flex items-center justify-between gap-2 pt-1">
          <div className="flex items-center gap-1.5 text-xs min-w-0" style={{ color: 'var(--vx-text-secondary)' }}>
            <UserCheck className="w-3.5 h-3.5 shrink-0" style={{ color: me ? 'var(--vx-accent)' : 'var(--vx-text-muted)' }} />
            <span className="truncate">{subline}</span>
          </div>

          {tgStatus.authorized && (
            <button
              type="button"
              onClick={onLogout}
              aria-label="Выйти из аккаунта Telegram"
              title="Выйти из Telegram"
              className="p-1.5 rounded-lg hover:bg-red-500/15 text-red-400 shrink-0 vx-transition"
            >
              <LogOut className="w-4 h-4" />
            </button>
          )}
        </div>
      </div>

      {/* Primary Telegram X Navigation */}
      <nav aria-label="Стартовое меню Telegram X" className="flex-1 overflow-y-auto vx-scroll px-2.5 py-3 space-y-1">
        {navItems.map((item) => {
          const isActive = activeView === item.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => handleNavClick(item.id)}
              className="w-full flex items-center gap-3 px-3 py-2.5 rounded-xl text-left vx-transition min-h-[44px]"
              style={{
                backgroundColor: isActive ? 'var(--vx-accent-soft)' : 'transparent',
                color: isActive ? 'var(--vx-accent)' : 'var(--vx-text-primary)',
              }}
            >
              <span className="shrink-0">{item.icon}</span>
              <span className="min-w-0 flex-1">
                <span className="block text-sm font-semibold leading-tight truncate">
                  {item.label}
                </span>
                <span
                  className="block text-[11px] leading-tight truncate mt-0.5"
                  style={{ color: isActive ? 'var(--vx-accent)' : 'var(--vx-text-muted)' }}
                >
                  {item.subtitle}
                </span>
              </span>
              {item.badge && (
                <span
                  className="font-mono-tabular text-[11px] font-semibold px-2 py-0.5 rounded-full text-white shrink-0"
                  style={{ backgroundColor: 'var(--vx-accent)' }}
                >
                  {item.badge}
                </span>
              )}
            </button>
          );
        })}

        <div className="my-3 border-t" style={{ borderColor: 'var(--vx-border)' }} />

        <div className="px-2 pb-1 text-xs font-medium" style={{ color: 'var(--vx-text-muted)' }}>
          Режимы клиента
        </div>

        <button
          type="button"
          role="switch"
          aria-checked={settings.turboMediaPrefetch}
          onClick={() => onUpdateSettings({ turboMediaPrefetch: !settings.turboMediaPrefetch })}
          className="w-full flex items-center justify-between gap-2 px-3 py-2.5 rounded-xl hover:bg-black/5 dark:hover:bg-white/5 vx-transition min-h-[44px]"
        >
          <span className="flex items-center gap-2.5 min-w-0">
            <Gauge className="w-4 h-4 shrink-0" style={{ color: 'var(--vx-accent)' }} />
            <span className="text-xs font-medium truncate">Турбо-загрузка медиа</span>
          </span>
          <span
            className="w-9 h-5 rounded-full p-0.5 vx-transition shrink-0 flex items-center"
            style={{
              backgroundColor: settings.turboMediaPrefetch ? 'var(--vx-accent)' : 'rgba(148,163,184,0.3)',
            }}
          >
            <span
              className="w-4 h-4 rounded-full bg-white shadow-sm vx-transition"
              style={{
                transform: settings.turboMediaPrefetch ? 'translateX(16px)' : 'translateX(0px)',
              }}
            />
          </span>
        </button>

        <button
          type="button"
          role="switch"
          aria-checked={settings.routeCallsThroughProxy}
          onClick={() => onUpdateSettings({ routeCallsThroughProxy: !settings.routeCallsThroughProxy })}
          className="w-full flex items-center justify-between gap-2 px-3 py-2.5 rounded-xl hover:bg-black/5 dark:hover:bg-white/5 vx-transition min-h-[44px]"
        >
          <span className="flex items-center gap-2.5 min-w-0">
            <ShieldCheck className="w-4 h-4 shrink-0" style={{ color: 'var(--vx-accent)' }} />
            <span className="text-xs font-medium truncate">Звонки через VPN/прокси</span>
          </span>
          <span
            className="w-9 h-5 rounded-full p-0.5 vx-transition shrink-0 flex items-center"
            style={{
              backgroundColor: settings.routeCallsThroughProxy ? 'var(--vx-accent)' : 'rgba(148,163,184,0.3)',
            }}
          >
            <span
              className="w-4 h-4 rounded-full bg-white shadow-sm vx-transition"
              style={{
                transform: settings.routeCallsThroughProxy ? 'translateX(16px)' : 'translateX(0px)',
              }}
            />
          </span>
        </button>

        <button
          type="button"
          role="switch"
          aria-checked={settings.ghostMode}
          onClick={() => onUpdateSettings({ ghostMode: !settings.ghostMode })}
          className="w-full flex items-center justify-between gap-2 px-3 py-2.5 rounded-xl hover:bg-black/5 dark:hover:bg-white/5 vx-transition min-h-[44px]"
        >
          <span className="flex items-center gap-2.5 min-w-0">
            <EyeOff className="w-4 h-4 shrink-0" style={{ color: 'var(--vx-text-secondary)' }} />
            <span className="text-xs font-medium truncate">Режим призрака</span>
          </span>
          <span
            className="w-9 h-5 rounded-full p-0.5 vx-transition shrink-0 flex items-center"
            style={{
              backgroundColor: settings.ghostMode ? 'var(--vx-accent)' : 'rgba(148,163,184,0.3)',
            }}
          >
            <span
              className="w-4 h-4 rounded-full bg-white shadow-sm vx-transition"
              style={{
                transform: settings.ghostMode ? 'translateX(16px)' : 'translateX(0px)',
              }}
            />
          </span>
        </button>
      </nav>

      {/* Bottom Quick Theme Bar */}
      <div className="p-3 border-t" style={{ borderColor: 'var(--vx-border)' }}>
        <div
          className="grid grid-cols-3 gap-1 p-1 rounded-xl"
          style={{ backgroundColor: 'var(--vx-bg-elevated)' }}
        >
          {themeChoices.map((t) => {
            const active = settings.theme === t.id;
            return (
              <button
                key={t.id}
                type="button"
                onClick={() => onUpdateSettings({ theme: t.id })}
                className="flex items-center justify-center gap-1.5 py-1.5 px-2 rounded-lg text-xs font-medium vx-transition whitespace-nowrap min-h-[36px]"
                style={{
                  backgroundColor: active ? 'var(--vx-bg-surface)' : 'transparent',
                  color: active ? 'var(--vx-accent)' : 'var(--vx-text-secondary)',
                }}
              >
                {t.icon}
                <span>{t.label}</span>
              </button>
            );
          })}
        </div>
      </div>
    </div>
  );

  return (
    <>
      <aside
        className="hidden lg:block w-[272px] shrink-0 h-full border-r"
        style={{ borderColor: 'var(--vx-border)' }}
      >
        {menuContent}
      </aside>

      {mobileOpen && (
        <div className="fixed inset-0 z-50 lg:hidden flex">
          <button
            type="button"
            aria-label="Закрыть затемнение"
            onClick={onCloseMobile}
            className="fixed inset-0 bg-black/55 backdrop-blur-xs"
          />
          <aside className="relative z-10 w-[290px] max-w-[85vw] h-full shadow-2xl">
            {menuContent}
          </aside>
        </div>
      )}
    </>
  );
};
