import type { ChatMessage, ChatSummary } from '../types/app';

let memorySessionToken: string | null = null;

export function getSessionToken(): string | null {
  return memorySessionToken;
}

export async function ensureSessionToken(): Promise<string> {
  if (memorySessionToken) return memorySessionToken;
  const res = await fetch('/api/tg/session', { method: 'POST' });
  if (!res.ok) {
    throw new Error('Не удалось инициализировать серверную сессию.');
  }
  const data = (await res.json()) as { token: string };
  memorySessionToken = data.token;
  return data.token;
}

async function apiFetch<T>(url: string, init: RequestInit = {}): Promise<T> {
  const token = await ensureSessionToken();
  const headers = new Headers(init.headers);
  headers.set('Authorization', `Bearer ${token}`);
  if (init.body && !headers.has('Content-Type')) {
    headers.set('Content-Type', 'application/json');
  }

  const res = await fetch(url, { ...init, headers });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) {
    throw new Error((data as { error?: string }).error || `Ошибка HTTP ${res.status}`);
  }
  return data as T;
}

export interface TgStatusResponse {
  configured: boolean;
  authorized: boolean;
  me: {
    id: string;
    firstName: string;
    lastName: string;
    username: string;
    phone: string;
  } | null;
  proxy: {
    label: string;
    host: string;
    port: number;
    protocol: string;
  } | null;
}

export async function fetchTelegramStatus(): Promise<TgStatusResponse> {
  return apiFetch<TgStatusResponse>('/api/tg/status');
}

export async function testServerProxy(host: string, port: number): Promise<{ pingMs: number; resolvedIp: string }> {
  return apiFetch('/api/tg/proxy/test', {
    method: 'POST',
    body: JSON.stringify({ host, port }),
  });
}

export async function applyServerProxy(payload: {
  clear?: boolean;
  label?: string;
  host?: string;
  port?: number;
  protocol?: 'SOCKS5' | 'SOCKS4' | 'MTProto';
  username?: string;
  password?: string;
  mtprotoSecret?: string;
}): Promise<{ ok: boolean; proxy: TgStatusResponse['proxy'] }> {
  return apiFetch('/api/tg/proxy', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

export async function sendTelegramCode(phoneNumber: string): Promise<{ ok: boolean; isCodeViaApp: boolean }> {
  return apiFetch('/api/tg/auth/send-code', {
    method: 'POST',
    body: JSON.stringify({ phoneNumber }),
  });
}

export async function verifyTelegramCode(code: string): Promise<{
  ok: boolean;
  needs2FA: boolean;
  me?: TgStatusResponse['me'];
}> {
  return apiFetch('/api/tg/auth/verify-code', {
    method: 'POST',
    body: JSON.stringify({ code }),
  });
}

export async function verifyTelegram2FA(password: string): Promise<{
  ok: boolean;
  me: TgStatusResponse['me'];
}> {
  return apiFetch('/api/tg/auth/verify-2fa', {
    method: 'POST',
    body: JSON.stringify({ password }),
  });
}

export async function startTelegramQr(): Promise<{ ok: boolean; qrDataUrl: string; expires: number }> {
  return apiFetch('/api/tg/auth/qr', { method: 'POST' });
}

export async function pollTelegramQrStatus(): Promise<{
  status: 'idle' | 'pending' | 'authorized' | 'needs_2fa' | 'error';
  qrDataUrl?: string;
  expires?: number;
  error?: string;
}> {
  return apiFetch('/api/tg/auth/qr-status');
}

export async function logoutTelegram(): Promise<void> {
  await apiFetch('/api/tg/auth/logout', { method: 'POST' });
}

export async function fetchTelegramDialogs(): Promise<ChatSummary[]> {
  const data = await apiFetch<{ dialogs: ChatSummary[] }>('/api/tg/dialogs');
  return data.dialogs;
}

export async function fetchTelegramMessages(peerId: string): Promise<ChatMessage[]> {
  const data = await apiFetch<{ messages: ChatMessage[] }>(
    `/api/tg/messages/${encodeURIComponent(peerId)}`
  );
  return data.messages;
}

export async function sendTelegramMessage(
  peerId: string,
  text: string,
  replyToId?: string
): Promise<ChatMessage> {
  const data = await apiFetch<{ ok: boolean; message: ChatMessage }>(
    `/api/tg/messages/${encodeURIComponent(peerId)}`,
    {
      method: 'POST',
      body: JSON.stringify({
        text,
        ...(replyToId ? { replyToId: Number(replyToId) } : {}),
      }),
    }
  );
  return data.message;
}

export async function fetchAuthorizedMediaBlobUrl(
  url: string,
  signal?: AbortSignal
): Promise<string | null> {
  if (!url.startsWith('/api/tg/')) return url;
  const token = await ensureSessionToken();
  const res = await fetch(url, {
    headers: { Authorization: `Bearer ${token}` },
    signal,
  });
  if (!res.ok) return null;
  const blob = await res.blob();
  return URL.createObjectURL(blob);
}

export function subscribeTelegramEvents(
  onMessage: (chatId: string, msg: ChatMessage) => void
): () => void {
  const controller = new AbortController();

  (async () => {
    try {
      const token = await ensureSessionToken();
      const res = await fetch('/api/tg/stream', {
        headers: { Authorization: `Bearer ${token}` },
        signal: controller.signal,
      });
      if (!res.ok || !res.body) return;

      const reader = res.body.getReader();
      const decoder = new TextDecoder();
      let buffer = '';

      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        buffer += decoder.decode(value, { stream: true });
        const parts = buffer.split('\n\n');
        buffer = parts.pop() ?? '';
        for (const chunk of parts) {
          const line = chunk.split('\n').find((l) => l.startsWith('data: '));
          if (!line) continue;
          try {
            const parsed = JSON.parse(line.slice(6)) as {
              type: string;
              chatId: string;
              message: ChatMessage;
            };
            if (parsed.type === 'new_message' && parsed.chatId && parsed.message) {
              onMessage(parsed.chatId, parsed.message);
            }
          } catch {
            // ignore malformed event chunk
          }
        }
      }
    } catch {
      // ignore aborted stream
    }
  })();

  return () => controller.abort();
}
