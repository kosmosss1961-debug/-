import React, { useEffect, useRef, useState } from 'react';
import {
  ArrowLeft,
  Check,
  CheckCheck,
  EyeOff,
  RefreshCw,
  Reply,
  Send,
  Shield,
  X,
} from 'lucide-react';
import type {
  ChatMessage,
  ChatSummary,
  CustomizationSettings,
  MessageMedia,
} from '../types/app';
import { AuthorizedAvatar, AuthorizedMediaPreview } from './AuthorizedMedia';

interface ChatViewportProps {
  chat: ChatSummary;
  messages: ChatMessage[];
  loadingMessages: boolean;
  sendingMessage: boolean;
  sendError: string | null;
  settings: CustomizationSettings;
  activeProxyLabel: string | null;
  onSendMessage: (text: string, replyTo?: ChatMessage) => Promise<void>;
  onRefreshMessages: () => void;
  onOpenMedia: (media: MessageMedia) => void;
  onBackMobile?: () => void;
}

export const ChatViewport: React.FC<ChatViewportProps> = ({
  chat,
  messages,
  loadingMessages,
  sendingMessage,
  sendError,
  settings,
  activeProxyLabel,
  onSendMessage,
  onRefreshMessages,
  onOpenMedia,
  onBackMobile,
}) => {
  const [draft, setDraft] = useState('');
  const [replyTarget, setReplyTarget] = useState<ChatMessage | null>(null);
  const listEndRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    listEndRef.current?.scrollIntoView({
      behavior: settings.animationSpeed === 'instant' ? 'auto' : 'smooth',
    });
  }, [chat.id, messages.length, settings.animationSpeed]);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = draft.trim();
    if (!trimmed || sendingMessage) return;
    await onSendMessage(trimmed, replyTarget ?? undefined);
    setDraft('');
    setReplyTarget(null);
  };

  return (
    <div
      className="flex flex-col h-full flex-1 min-w-0 relative"
      style={{
        backgroundColor: 'var(--vx-bg-canvas)',
        backgroundImage: settings.wallpaperPattern
          ? 'radial-gradient(circle at 1px 1px, rgba(148, 163, 184, 0.08) 1px, transparent 0)'
          : 'none',
        backgroundSize: '24px 24px',
      }}
    >
      <header
        className="h-14 px-3 md:px-5 flex items-center justify-between gap-3 border-b shrink-0"
        style={{
          backgroundColor: 'var(--vx-bg-surface)',
          borderColor: 'var(--vx-border)',
        }}
      >
        <div className="flex items-center gap-2.5 min-w-0">
          {onBackMobile && (
            <button
              type="button"
              onClick={onBackMobile}
              aria-label="Назад к списку чатов"
              className="md:hidden min-h-[44px] min-w-[44px] flex items-center justify-center rounded-xl hover:bg-black/5 dark:hover:bg-white/5"
            >
              <ArrowLeft className="w-5 h-5" />
            </button>
          )}
          <AuthorizedAvatar
            src={chat.avatarUrl}
            alt={chat.title}
            initials={chat.initials}
            accentBg={chat.accentBg}
            className="w-9 h-9"
          />
          <div className="min-w-0">
            <h2 className="text-sm font-semibold truncate leading-tight">{chat.title}</h2>
            <div className="text-xs truncate" style={{ color: 'var(--vx-text-secondary)' }}>
              {chat.online ? 'в сети' : chat.handle}
              {settings.ghostMode ? ' · Призрак активен' : ''}
            </div>
          </div>
        </div>

        <div className="flex items-center gap-2 shrink-0">
          <div
            className="hidden xl:flex items-center gap-1.5 text-xs"
            style={{ color: 'var(--vx-text-muted)' }}
          >
            <Shield className="w-3.5 h-3.5" style={{ color: 'var(--vx-accent)' }} />
            <span className="whitespace-nowrap">
              {activeProxyLabel ? `MTProto: ${activeProxyLabel}` : 'MTProto: Прямой'}
            </span>
          </div>

          <button
            type="button"
            onClick={onRefreshMessages}
            aria-label="Обновить историю сообщений"
            title="Обновить сообщения"
            className="min-h-[40px] min-w-[40px] flex items-center justify-center rounded-xl hover:bg-black/5 dark:hover:bg-white/10 vx-transition"
            style={{ color: 'var(--vx-accent)' }}
          >
            <RefreshCw className={`w-4 h-4 ${loadingMessages ? 'animate-spin' : ''}`} />
          </button>
        </div>
      </header>

      {settings.ghostMode && (
        <div
          className="px-4 py-1.5 text-xs flex items-center justify-center gap-2 border-b"
          style={{
            backgroundColor: 'var(--vx-accent-soft)',
            borderColor: 'var(--vx-border)',
            color: 'var(--vx-accent)',
          }}
        >
          <EyeOff className="w-3.5 h-3.5 shrink-0" />
          <span>Режим призрака: клиент не помечает входящие диалоги прочитанными</span>
        </div>
      )}

      <div className="flex-1 overflow-y-auto vx-scroll px-3 md:px-6 py-4 space-y-2.5">
        {loadingMessages && messages.length === 0 ? (
          <div className="py-12 text-center text-xs" style={{ color: 'var(--vx-text-muted)' }}>
            Загрузка истории сообщений из Telegram...
          </div>
        ) : messages.length === 0 ? (
          <div className="py-12 text-center text-xs" style={{ color: 'var(--vx-text-muted)' }}>
            В этом диалоге пока нет сообщений.
          </div>
        ) : (
          messages.map((msg) => {
            const isSelf = msg.sender === 'self';
            return (
              <div key={msg.id} className={`flex ${isSelf ? 'justify-end' : 'justify-start'}`}>
                <div
                  className="group relative max-w-[85%] sm:max-w-[72%] px-3.5 py-2.5 border vx-transition"
                  style={{
                    backgroundColor: isSelf ? 'var(--vx-bubble-out)' : 'var(--vx-bubble-in)',
                    color: isSelf ? 'var(--vx-bubble-out-text)' : 'var(--vx-text-primary)',
                    borderColor: 'var(--vx-border)',
                    borderRadius: `${settings.bubbleRadiusPx}px`,
                    fontSize: `${settings.fontSizePx}px`,
                  }}
                >
                  {!isSelf && msg.senderName && (
                    <div className="text-[11px] font-semibold mb-1" style={{ color: 'var(--vx-accent)' }}>
                      {msg.senderName}
                    </div>
                  )}

                  {msg.media && (
                    <button
                      type="button"
                      onClick={() => onOpenMedia(msg.media!)}
                      className="block w-full text-left mb-2 rounded-xl overflow-hidden"
                      aria-label="Открыть медиафайл"
                    >
                      <AuthorizedMediaPreview
                        src={msg.media.url}
                        alt={msg.media.caption ?? 'Медиафайл'}
                        kind={msg.media.kind}
                      />
                    </button>
                  )}

                  {msg.text && (
                    <p className="leading-relaxed whitespace-pre-wrap break-words m-0">{msg.text}</p>
                  )}

                  <div className="flex items-center justify-between gap-3 mt-1.5">
                    <button
                      type="button"
                      onClick={() => setReplyTarget(msg)}
                      aria-label="Ответить на сообщение"
                      title="Ответить"
                      className="opacity-0 group-hover:opacity-100 focus:opacity-100 p-1 rounded-md hover:bg-black/10 dark:hover:bg-white/10 vx-transition"
                    >
                      <Reply className="w-3.5 h-3.5" />
                    </button>

                    <div className="flex items-center gap-1 text-[11px] font-mono-tabular opacity-70 shrink-0">
                      <span>{msg.timestamp}</span>
                      {isSelf && (
                        msg.read ? <CheckCheck className="w-3.5 h-3.5" /> : <Check className="w-3.5 h-3.5" />
                      )}
                    </div>
                  </div>
                </div>
              </div>
            );
          })
        )}
        <div ref={listEndRef} />
      </div>

      {sendError && (
        <div role="alert" className="px-4 py-2 text-xs bg-red-500/10 text-red-400 border-t border-red-500/20">
          {sendError}
        </div>
      )}

      {replyTarget && (
        <div
          className="px-4 py-2 border-t flex items-center justify-between gap-3"
          style={{
            backgroundColor: 'var(--vx-bg-surface)',
            borderColor: 'var(--vx-border)',
          }}
        >
          <div className="min-w-0">
            <div className="text-xs font-semibold" style={{ color: 'var(--vx-accent)' }}>
              Ответ для {replyTarget.senderName}
            </div>
            <div className="text-xs truncate" style={{ color: 'var(--vx-text-secondary)' }}>
              {replyTarget.text || '[Медиа]'}
            </div>
          </div>
          <button
            type="button"
            onClick={() => setReplyTarget(null)}
            aria-label="Отменить ответ"
            className="min-h-[36px] min-w-[36px] flex items-center justify-center rounded-lg hover:bg-black/10 dark:hover:bg-white/10"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      )}

      <form
        onSubmit={handleSubmit}
        className="p-2.5 md:p-3 border-t flex items-center gap-2 shrink-0"
        style={{
          backgroundColor: 'var(--vx-bg-surface)',
          borderColor: 'var(--vx-border)',
        }}
      >
        <input
          type="text"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          placeholder="Сообщение в Telegram..."
          aria-label="Текст сообщения"
          className="flex-1 h-11 px-3.5 rounded-xl text-sm outline-none border vx-transition min-w-0"
          style={{
            backgroundColor: 'var(--vx-bg-elevated)',
            borderColor: 'var(--vx-border)',
            color: 'var(--vx-text-primary)',
          }}
        />

        <button
          type="submit"
          disabled={!draft.trim() || sendingMessage}
          aria-label="Отправить сообщение"
          className="h-11 px-4 rounded-xl text-white font-medium text-sm flex items-center justify-center gap-1.5 vx-transition shrink-0 disabled:opacity-50"
          style={{ backgroundColor: 'var(--vx-accent)' }}
        >
          <Send className="w-4 h-4" />
          <span className="hidden sm:inline whitespace-nowrap">
            {sendingMessage ? 'Отправка...' : 'Отправить'}
          </span>
        </button>
      </form>
    </div>
  );
};
