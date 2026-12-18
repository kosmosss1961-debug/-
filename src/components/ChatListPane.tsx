import React from 'react';
import { BellOff, Pin, RefreshCw, Search } from 'lucide-react';
import type { ChatFolder } from '../engine/modEngine';
import type { ChatDensity, ChatSummary } from '../types/app';
import { AuthorizedAvatar } from './AuthorizedMedia';

interface ChatListPaneProps {
  chats: ChatSummary[];
  activeChatId: string;
  onSelectChat: (id: string) => void;
  folder: ChatFolder;
  onChangeFolder: (folder: ChatFolder) => void;
  searchQuery: string;
  onSearchChange: (q: string) => void;
  onRefreshDialogs: () => void;
  loadingDialogs: boolean;
  density: ChatDensity;
}

export const ChatListPane: React.FC<ChatListPaneProps> = ({
  chats,
  activeChatId,
  onSelectChat,
  folder,
  onChangeFolder,
  searchQuery,
  onSearchChange,
  onRefreshDialogs,
  loadingDialogs,
  density,
}) => {
  const folders: Array<{ id: ChatFolder; label: string }> = [
    { id: 'all', label: 'Все' },
    { id: 'personal', label: 'Личные' },
    { id: 'channels', label: 'Каналы' },
    { id: 'unread', label: 'Новые' },
  ];

  return (
    <section
      aria-label="Список чатов"
      className="flex flex-col h-full border-r w-full md:w-[330px] lg:w-[340px] shrink-0"
      style={{
        backgroundColor: 'var(--vx-bg-surface)',
        borderColor: 'var(--vx-border)',
      }}
    >
      <div className="p-3 space-y-2.5 border-b" style={{ borderColor: 'var(--vx-border)' }}>
        <div className="flex items-center gap-2">
          <div className="relative flex-1">
            <Search
              className="w-4 h-4 absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none"
              style={{ color: 'var(--vx-text-muted)' }}
            />
            <input
              type="search"
              value={searchQuery}
              onChange={(e) => onSearchChange(e.target.value)}
              placeholder="Поиск диалогов..."
              aria-label="Поиск чатов и контактов"
              className="w-full h-10 pl-9 pr-3 rounded-xl text-sm outline-none border vx-transition"
              style={{
                backgroundColor: 'var(--vx-bg-elevated)',
                borderColor: 'var(--vx-border)',
                color: 'var(--vx-text-primary)',
              }}
            />
          </div>
          <button
            type="button"
            onClick={onRefreshDialogs}
            aria-label="Обновить диалоги из Telegram"
            title="Обновить диалоги"
            className="h-10 w-10 shrink-0 rounded-xl flex items-center justify-center border vx-transition hover:opacity-90"
            style={{
              backgroundColor: 'var(--vx-bg-elevated)',
              borderColor: 'var(--vx-border)',
              color: 'var(--vx-accent)',
            }}
          >
            <RefreshCw className={`w-4 h-4 ${loadingDialogs ? 'animate-spin' : ''}`} />
          </button>
        </div>

        <div
          role="tablist"
          aria-label="Папки чатов"
          className="grid grid-cols-4 gap-1 p-1 rounded-xl"
          style={{ backgroundColor: 'var(--vx-bg-elevated)' }}
        >
          {folders.map((f) => {
            const active = folder === f.id;
            return (
              <button
                key={f.id}
                type="button"
                role="tab"
                aria-selected={active}
                onClick={() => onChangeFolder(f.id)}
                className="py-1.5 px-2 rounded-lg text-xs font-medium vx-transition whitespace-nowrap truncate min-h-[34px]"
                style={{
                  backgroundColor: active ? 'var(--vx-bg-surface)' : 'transparent',
                  color: active ? 'var(--vx-accent)' : 'var(--vx-text-secondary)',
                }}
              >
                {f.label}
              </button>
            );
          })}
        </div>
      </div>

      <div className="flex-1 overflow-y-auto vx-scroll p-2 space-y-0.5">
        {loadingDialogs && chats.length === 0 ? (
          <div className="py-12 px-4 text-center text-xs" style={{ color: 'var(--vx-text-muted)' }}>
            Синхронизация диалогов с сервером Telegram...
          </div>
        ) : chats.length === 0 ? (
          <div className="py-12 px-4 text-center space-y-2">
            <div className="text-sm font-medium" style={{ color: 'var(--vx-text-primary)' }}>
              Диалоги не найдены
            </div>
            <div className="text-xs" style={{ color: 'var(--vx-text-muted)' }}>
              Измените фильтр или обновите список из Telegram.
            </div>
          </div>
        ) : (
          chats.map((chat) => {
            const isSelected = chat.id === activeChatId;
            return (
              <button
                key={chat.id}
                type="button"
                onClick={() => onSelectChat(chat.id)}
                className={`w-full flex items-center gap-3 px-2.5 rounded-xl text-left vx-transition ${
                  density === 'compact' ? 'py-2' : 'py-2.5'
                }`}
                style={{
                  backgroundColor: isSelected ? 'var(--vx-accent-soft)' : 'transparent',
                }}
              >
                <div className="relative shrink-0">
                  <AuthorizedAvatar
                    src={chat.avatarUrl}
                    alt={chat.title}
                    initials={chat.initials}
                    accentBg={chat.accentBg}
                    className={density === 'compact' ? 'w-10 h-10' : 'w-11 h-11'}
                  />
                  {chat.online && (
                    <span
                      aria-hidden="true"
                      className="absolute bottom-0 right-0 w-3 h-3 rounded-full border-2 bg-sky-400"
                      style={{ borderColor: 'var(--vx-bg-surface)' }}
                    />
                  )}
                </div>

                <div className="min-w-0 flex-1">
                  <div className="flex items-center justify-between gap-2">
                    <span className="flex items-center gap-1.5 min-w-0">
                      <span
                        className="text-sm font-semibold truncate"
                        style={{ color: isSelected ? 'var(--vx-accent)' : 'var(--vx-text-primary)' }}
                      >
                        {chat.title}
                      </span>
                      {chat.muted && (
                        <BellOff className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--vx-text-muted)' }} />
                      )}
                    </span>
                    <span
                      className="font-mono-tabular text-[11px] shrink-0"
                      style={{ color: 'var(--vx-text-muted)' }}
                    >
                      {chat.lastTimestamp}
                    </span>
                  </div>

                  <div className="flex items-center justify-between gap-2 mt-0.5">
                    <span
                      className="text-xs truncate"
                      style={{ color: 'var(--vx-text-secondary)' }}
                    >
                      {chat.lastMessage || 'Нет сообщений'}
                    </span>
                    <span className="flex items-center gap-1.5 shrink-0">
                      {chat.pinned && chat.unreadCount === 0 && (
                        <Pin className="w-3.5 h-3.5" style={{ color: 'var(--vx-text-muted)' }} />
                      )}
                      {chat.unreadCount > 0 && (
                        <span
                          className="font-mono-tabular text-[11px] font-semibold px-1.5 min-w-[20px] h-5 rounded-full flex items-center justify-center text-white"
                          style={{
                            backgroundColor: chat.muted ? 'var(--vx-text-muted)' : 'var(--vx-accent)',
                          }}
                        >
                          {chat.unreadCount}
                        </span>
                      )}
                    </span>
                  </div>
                </div>
              </button>
            );
          })
        )}
      </div>
    </section>
  );
};
