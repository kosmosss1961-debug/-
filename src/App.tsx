import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { Menu, PhoneCall } from 'lucide-react';
import {
  fetchTelegramDialogs,
  fetchTelegramMessages,
  fetchTelegramStatus,
  logoutTelegram,
  sendTelegramMessage,
  subscribeTelegramEvents,
  type TgStatusResponse,
} from './api/telegramApi';
import { ChatListPane } from './components/ChatListPane';
import { ChatViewport } from './components/ChatViewport';
import { CustomizationStudio } from './components/CustomizationStudio';
import { InstantMediaLab } from './components/InstantMediaLab';
import { MediaViewerModal } from './components/MediaViewerModal';
import { RustCoreInspector } from './components/RustCoreInspector';
import { TelegramAuthScreen } from './components/TelegramAuthScreen';
import { TelegramXStartMenu } from './components/TelegramXStartMenu';
import { VpnProxyCallConsole } from './components/VpnProxyCallConsole';
import { DEFAULT_CUSTOMIZATION } from './data/seedData';
import { filterAndSortChats, type ChatFolder } from './engine/modEngine';
import type {
  AppView,
  ChatMessage,
  ChatSummary,
  CustomizationSettings,
  MessageMedia,
  ProxyNode,
} from './types/app';

const STORAGE_SETTINGS_KEY = 'velox_tg_settings_v1';
const STORAGE_PROXIES_KEY = 'velox_tg_custom_proxies_v1';

function loadStoredSettings(): CustomizationSettings {
  try {
    const raw = localStorage.getItem(STORAGE_SETTINGS_KEY);
    if (!raw) return DEFAULT_CUSTOMIZATION;
    return { ...DEFAULT_CUSTOMIZATION, ...JSON.parse(raw) };
  } catch {
    return DEFAULT_CUSTOMIZATION;
  }
}

function loadStoredProxies(): ProxyNode[] {
  try {
    const raw = localStorage.getItem(STORAGE_PROXIES_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

export default function App() {
  const [settings, setSettings] = useState<CustomizationSettings>(loadStoredSettings);
  const [activeView, setActiveView] = useState<AppView>('chats');

  const [tgStatus, setTgStatus] = useState<TgStatusResponse>({
    configured: false,
    authorized: false,
    me: null,
    proxy: null,
  });

  const [dialogs, setDialogs] = useState<ChatSummary[]>([]);
  const [loadingDialogs, setLoadingDialogs] = useState(false);
  const [activeChatId, setActiveChatId] = useState<string>('');
  const [messagesByChat, setMessagesByChat] = useState<Record<string, ChatMessage[]>>({});
  const [loadingMessages, setLoadingMessages] = useState(false);
  const [sendingMessage, setSendingMessage] = useState(false);
  const [sendError, setSendError] = useState<string | null>(null);

  const [folder, setFolder] = useState<ChatFolder>('all');
  const [searchQuery, setSearchQuery] = useState('');

  const [proxies, setProxies] = useState<ProxyNode[]>(loadStoredProxies);
  const [activeProxyId, setActiveProxyId] = useState<string>(() => loadStoredProxies()[0]?.id ?? '');
  const [viewerMedia, setViewerMedia] = useState<MessageMedia | null>(null);

  const [mobileMenuOpen, setMobileMenuOpen] = useState(false);
  const [mobileChatListOpen, setMobileChatListOpen] = useState(false);

  // Sync theme, accent, and animation CSS variables on <html>
  useEffect(() => {
    const root = document.documentElement;
    if (settings.theme === 'light') {
      root.classList.remove('dark');
      root.removeAttribute('data-theme');
    } else {
      root.classList.add('dark');
      root.setAttribute('data-theme', settings.theme);
    }
    root.style.setProperty('--vx-accent', settings.accentColor);
    root.style.setProperty('--vx-accent-soft', `${settings.accentColor}24`);
    const animMs =
      settings.animationSpeed === '120hz'
        ? '180ms'
        : settings.animationSpeed === 'balanced'
          ? '110ms'
          : '0ms';
    root.style.setProperty('--vx-anim-duration', animMs);
    root.style.setProperty('--vx-bubble-radius', `${settings.bubbleRadiusPx}px`);
    localStorage.setItem(STORAGE_SETTINGS_KEY, JSON.stringify(settings));
  }, [settings]);

  useEffect(() => {
    localStorage.setItem(STORAGE_PROXIES_KEY, JSON.stringify(proxies));
  }, [proxies]);

  const refreshStatusAndDialogs = useCallback(async () => {
    try {
      const status = await fetchTelegramStatus();
      setTgStatus(status);
      if (status.authorized) {
        setLoadingDialogs(true);
        const list = await fetchTelegramDialogs();
        setDialogs(list);
        if (list.length > 0) {
          setActiveChatId((prev) => prev || list[0].id);
        }
      } else {
        setDialogs([]);
        setMessagesByChat({});
        setActiveChatId('');
      }
    } catch {
      // ignore initial status fetch error
    } finally {
      setLoadingDialogs(false);
    }
  }, []);

  useEffect(() => {
    refreshStatusAndDialogs();
  }, [refreshStatusAndDialogs]);

  const loadMessagesForChat = useCallback(async (peerId: string) => {
    if (!peerId) return;
    setLoadingMessages(true);
    setSendError(null);
    try {
      const msgs = await fetchTelegramMessages(peerId);
      setMessagesByChat((prev) => ({ ...prev, [peerId]: msgs }));
    } catch (err) {
      setSendError(err instanceof Error ? err.message : 'Ошибка загрузки сообщений');
    } finally {
      setLoadingMessages(false);
    }
  }, []);

  useEffect(() => {
    if (tgStatus.authorized && activeChatId) {
      loadMessagesForChat(activeChatId);
    }
  }, [tgStatus.authorized, activeChatId, loadMessagesForChat]);

  // Subscribe to real-time incoming Telegram messages via SSE
  useEffect(() => {
    if (!tgStatus.authorized) return;
    return subscribeTelegramEvents((chatId, msg) => {
      setMessagesByChat((prev) => {
        const existing = prev[chatId] ?? [];
        if (existing.some((m) => m.id === msg.id)) return prev;
        return { ...prev, [chatId]: [...existing, msg] };
      });
      setDialogs((prev) =>
        prev.map((d) =>
          d.id === chatId
            ? {
                ...d,
                lastMessage: msg.text,
                lastTimestamp: msg.timestamp,
                unreadCount: d.id === activeChatId ? d.unreadCount : d.unreadCount + 1,
              }
            : d
        )
      );
    });
  }, [tgStatus.authorized, activeChatId]);

  const visibleChats = useMemo(
    () => filterAndSortChats(dialogs, folder, searchQuery),
    [dialogs, folder, searchQuery]
  );
  const activeChat = dialogs.find((c) => c.id === activeChatId) ?? dialogs[0] ?? null;
  const unreadTotal = useMemo(
    () => dialogs.reduce((acc, c) => acc + c.unreadCount, 0),
    [dialogs]
  );

  const handleUpdateSettings = (patch: Partial<CustomizationSettings>) => {
    setSettings((prev) => ({ ...prev, ...patch }));
  };

  const handleSelectChat = (chatId: string) => {
    setActiveChatId(chatId);
    setMobileChatListOpen(false);
  };

  const handleSendMessage = async (text: string, replyTo?: ChatMessage) => {
    if (!activeChat) return;
    setSendingMessage(true);
    setSendError(null);
    try {
      const sent = await sendTelegramMessage(activeChat.id, text, replyTo?.id);
      setMessagesByChat((prev) => ({
        ...prev,
        [activeChat.id]: [...(prev[activeChat.id] ?? []), sent],
      }));
      setDialogs((prev) =>
        prev.map((d) =>
          d.id === activeChat.id
            ? { ...d, lastMessage: sent.text, lastTimestamp: sent.timestamp }
            : d
        )
      );
    } catch (err) {
      setSendError(err instanceof Error ? err.message : 'Не удалось отправить сообщение');
    } finally {
      setSendingMessage(false);
    }
  };

  const handleLogout = async () => {
    await logoutTelegram().catch(() => {});
    await refreshStatusAndDialogs();
  };

  const viewTitleMap: Record<AppView, string> = {
    chats: tgStatus.authorized ? 'VeloX Чаты' : 'Вход в Telegram',
    calls: 'Прокси, VPN и звонки',
    media: 'Быстрые медиа',
    customize: 'Кастомизация',
    'rust-core': 'Rust и машинный код',
  };

  return (
    <div className="h-screen w-screen overflow-hidden flex flex-col">
      {/* Compact Mobile Header */}
      <div
        className="lg:hidden h-[52px] px-3 border-b flex items-center justify-between gap-3 shrink-0"
        style={{
          backgroundColor: 'var(--vx-bg-surface)',
          borderColor: 'var(--vx-border)',
        }}
      >
        <div className="flex items-center gap-2 min-w-0">
          <button
            type="button"
            onClick={() => setMobileMenuOpen(true)}
            aria-label="Открыть стартовое меню Telegram X"
            className="min-h-[44px] min-w-[44px] flex items-center justify-center rounded-xl hover:bg-black/5 dark:hover:bg-white/10"
          >
            <Menu className="w-5 h-5" />
          </button>
          <span className="font-display font-semibold text-base truncate">
            {viewTitleMap[activeView]}
          </span>
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {activeView === 'chats' && tgStatus.authorized && (
            <button
              type="button"
              onClick={() => setMobileChatListOpen((prev) => !prev)}
              className="px-3 py-1.5 rounded-xl text-xs font-semibold border whitespace-nowrap min-h-[38px]"
              style={{
                backgroundColor: 'var(--vx-bg-elevated)',
                borderColor: 'var(--vx-border)',
              }}
            >
              {mobileChatListOpen ? 'К диалогу' : 'Список чатов'}
            </button>
          )}
          <button
            type="button"
            onClick={() => setActiveView('calls')}
            aria-label="Открыть настройки прокси и VPN"
            className="min-h-[44px] min-w-[44px] flex items-center justify-center rounded-xl"
            style={{ color: 'var(--vx-accent)' }}
          >
            <PhoneCall className="w-5 h-5" />
          </button>
        </div>
      </div>

      {/* Main 3-Zone Telegram X Workspace */}
      <div className="flex-1 flex min-h-0 overflow-hidden">
        <TelegramXStartMenu
          tgStatus={tgStatus}
          onLogout={handleLogout}
          activeView={activeView}
          onSelectView={(view) => {
            setActiveView(view);
            setMobileChatListOpen(false);
          }}
          unreadTotal={unreadTotal}
          settings={settings}
          onUpdateSettings={handleUpdateSettings}
          mobileOpen={mobileMenuOpen}
          onCloseMobile={() => setMobileMenuOpen(false)}
        />

        {activeView === 'chats' && (
          <main className="flex-1 flex min-w-0 min-h-0 overflow-hidden">
            {!tgStatus.authorized ? (
              <TelegramAuthScreen
                status={tgStatus}
                onAuthenticated={refreshStatusAndDialogs}
                onOpenProxySettings={() => setActiveView('calls')}
                onOpenRustCore={() => setActiveView('rust-core')}
              />
            ) : (
              <>
                <div className={`${mobileChatListOpen ? 'flex w-full' : 'hidden md:flex'} h-full shrink-0`}>
                  <ChatListPane
                    chats={visibleChats}
                    activeChatId={activeChat?.id ?? ''}
                    onSelectChat={handleSelectChat}
                    folder={folder}
                    onChangeFolder={setFolder}
                    searchQuery={searchQuery}
                    onSearchChange={setSearchQuery}
                    onRefreshDialogs={refreshStatusAndDialogs}
                    loadingDialogs={loadingDialogs}
                    density={settings.density}
                  />
                </div>

                <div className={`${mobileChatListOpen ? 'hidden md:flex' : 'flex'} flex-1 min-w-0 h-full`}>
                  {activeChat ? (
                    <ChatViewport
                      chat={activeChat}
                      messages={messagesByChat[activeChat.id] ?? []}
                      loadingMessages={loadingMessages}
                      sendingMessage={sendingMessage}
                      sendError={sendError}
                      settings={settings}
                      activeProxyLabel={tgStatus.proxy?.label ?? null}
                      onSendMessage={handleSendMessage}
                      onRefreshMessages={() => loadMessagesForChat(activeChat.id)}
                      onOpenMedia={setViewerMedia}
                      onBackMobile={() => setMobileChatListOpen(true)}
                    />
                  ) : (
                    <div
                      className="flex-1 flex items-center justify-center text-sm"
                      style={{ color: 'var(--vx-text-muted)' }}
                    >
                      Выберите диалог слева
                    </div>
                  )}
                </div>
              </>
            )}
          </main>
        )}

        {activeView === 'calls' && (
          <main className="flex-1 flex min-w-0 min-h-0 overflow-hidden">
            <VpnProxyCallConsole
              tgStatus={tgStatus}
              proxies={proxies}
              activeProxyId={activeProxyId}
              onSelectProxy={setActiveProxyId}
              onAddProxy={(node) => {
                setProxies((prev) => [node, ...prev]);
                setActiveProxyId(node.id);
              }}
              onRemoveProxy={(id) => {
                setProxies((prev) => {
                  const next = prev.filter((p) => p.id !== id);
                  if (activeProxyId === id) setActiveProxyId(next[0]?.id ?? '');
                  return next;
                });
              }}
              onUpdateProxyPing={(id, pingMs) => {
                setProxies((prev) =>
                  prev.map((p) => (p.id === id ? { ...p, pingMs } : p))
                );
              }}
              onRefreshStatus={refreshStatusAndDialogs}
              onOpenRustCore={() => setActiveView('rust-core')}
              settings={settings}
              onUpdateSettings={handleUpdateSettings}
            />
          </main>
        )}

        {activeView === 'media' && (
          <main className="flex-1 flex min-w-0 min-h-0 overflow-hidden">
            <InstantMediaLab
              settings={settings}
              onUpdateSettings={handleUpdateSettings}
              onOpenMedia={setViewerMedia}
            />
          </main>
        )}

        {activeView === 'customize' && (
          <main className="flex-1 flex min-w-0 min-h-0 overflow-hidden">
            <CustomizationStudio
              settings={settings}
              onUpdateSettings={handleUpdateSettings}
              onResetDefaults={() => setSettings(DEFAULT_CUSTOMIZATION)}
            />
          </main>
        )}

        {activeView === 'rust-core' && (
          <main className="flex-1 flex min-w-0 min-h-0 overflow-hidden">
            <RustCoreInspector />
          </main>
        )}
      </div>

      {viewerMedia && (
        <MediaViewerModal media={viewerMedia} onClose={() => setViewerMedia(null)} />
      )}
    </div>
  );
}
