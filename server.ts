import crypto from 'node:crypto';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import dotenv from 'dotenv';
import express, { type NextFunction, type Request, type Response } from 'express';
import QRCode from 'qrcode';
import { Api, TelegramClient } from 'telegram';
import { NewMessage } from 'telegram/events/index.js';
import { StringSession } from 'telegram/sessions/index.js';
import {
  validatePeerId,
  validatePhoneNumber,
  validatePublicProxyTarget,
} from './server/proxyGuard.ts';

dotenv.config();

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PORT = Number(process.env.PORT || 3000);

interface ServerProxyConfig {
  label: string;
  host: string;
  port: number;
  resolvedIp: string;
  protocol: 'SOCKS5' | 'SOCKS4' | 'MTProto';
  username?: string;
  password?: string;
  mtprotoSecret?: string;
}

interface SessionState {
  token: string;
  client: TelegramClient | null;
  sessionString: string;
  proxy: ServerProxyConfig | null;
  phoneNumber: string | null;
  phoneCodeHash: string | null;
  qrState: {
    status: 'idle' | 'pending' | 'authorized' | 'needs_2fa' | 'error';
    qrDataUrl?: string;
    expires?: number;
    error?: string;
  };
  sseClients: Set<Response>;
  avatarCache: Map<string, { buf: Buffer; contentType: string }>;
  createdAt: number;
}

const sessions = new Map<string, SessionState>();

function getTgCredentials(): { apiId: number; apiHash: string } | null {
  const rawId = process.env.TG_API_ID?.trim() ?? '';
  const rawHash = process.env.TG_API_HASH?.trim() ?? '';
  const apiId = Number(rawId);
  if (!Number.isInteger(apiId) || apiId <= 0 || !rawHash) {
    return null;
  }
  return { apiId, apiHash: rawHash };
}

function extractBearerToken(req: Request): string | null {
  const authHeader = req.headers.authorization;
  if (typeof authHeader === 'string' && authHeader.startsWith('Bearer ')) {
    const token = authHeader.slice(7).trim();
    return token || null;
  }
  return null;
}

function requireSession(req: Request, res: Response, next: NextFunction): void {
  const token = extractBearerToken(req);
  if (!token || !sessions.has(token)) {
    res.status(401).json({ error: 'Сессия не найдена. Создайте сессию через POST /api/tg/session.' });
    return;
  }
  (req as Request & { tgSession?: SessionState }).tgSession = sessions.get(token);
  next();
}

function getSessionFromReq(req: Request): SessionState {
  return (req as Request & { tgSession?: SessionState }).tgSession!;
}

function buildClientOptions(proxy: ServerProxyConfig | null) {
  const base: Record<string, unknown> = {
    connectionRetries: 3,
    useWSS: false,
  };

  if (proxy) {
    if (proxy.protocol === 'MTProto' && proxy.mtprotoSecret) {
      base.proxy = {
        ip: proxy.resolvedIp,
        port: proxy.port,
        MTProxy: true,
        secret: proxy.mtprotoSecret,
      };
    } else {
      base.proxy = {
        ip: proxy.resolvedIp,
        port: proxy.port,
        socksType: proxy.protocol === 'SOCKS4' ? 4 : 5,
        timeout: 8,
        ...(proxy.username ? { username: proxy.username } : {}),
        ...(proxy.password ? { password: proxy.password } : {}),
      };
    }
  }
  return base;
}

async function ensureConnectedClient(
  state: SessionState,
  creds: { apiId: number; apiHash: string }
): Promise<TelegramClient> {
  if (state.client && state.client.connected) {
    return state.client;
  }
  if (state.client) {
    try {
      await state.client.disconnect();
    } catch {
      // ignore disconnect cleanup
    }
  }
  const stringSession = new StringSession(state.sessionString);
  const client = new TelegramClient(
    stringSession,
    creds.apiId,
    creds.apiHash,
    buildClientOptions(state.proxy) as never
  );
  await client.connect();

  client.addEventHandler((event) => {
    const msg = event.message;
    if (!msg) return;
    const chatId = msg.chatId?.toString() ?? '';
    const payload = JSON.stringify({
      type: 'new_message',
      chatId,
      message: {
        id: String(msg.id),
        chatId,
        sender: msg.out ? 'self' : 'peer',
        senderName: msg.out ? 'Вы' : 'Собеседник',
        text: msg.message || (msg.media ? '[Медиафайл]' : ''),
        timestamp: formatUnixTime(msg.date),
        read: !msg.out,
        reactions: [],
      },
    });
    for (const res of state.sseClients) {
      res.write(`data: ${payload}\n\n`);
    }
  }, new NewMessage({}));

  state.client = client;
  return client;
}

function formatUnixTime(unixSec?: number): string {
  if (!unixSec) return '';
  const d = new Date(unixSec * 1000);
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

function getInitials(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  if (parts.length === 0) return 'TG';
  if (parts.length === 1) return parts[0].slice(0, 2).toUpperCase();
  return `${parts[0][0]}${parts[1][0]}`.toUpperCase();
}

function pickAccentForId(id: string): string {
  const palette = ['#2B5278', '#1E6091', '#0F4C81', '#1B4965', '#274C77', '#335C67'];
  let sum = 0;
  for (let i = 0; i < id.length; i++) sum += id.charCodeAt(i);
  return palette[sum % palette.length];
}

function testTcpReachability(ip: string, port: number, timeoutMs = 3500): Promise<number> {
  return new Promise((resolve, reject) => {
    const start = performance.now();
    const socket = net.createConnection({ host: ip, port });
    socket.setTimeout(timeoutMs);

    socket.once('connect', () => {
      const elapsed = Math.max(1, Math.round(performance.now() - start));
      socket.destroy();
      resolve(elapsed);
    });
    socket.once('timeout', () => {
      socket.destroy();
      reject(new Error('Таймаут подключения к прокси-серверу.'));
    });
    socket.once('error', (err) => {
      socket.destroy();
      reject(err);
    });
  });
}

async function createApp() {
  const app = express();
  app.set('trust proxy', 1);
  app.use(express.json({ limit: '1mb' }));

  // Create or validate an opaque Bearer session token (never stored in browser localStorage)
  app.post('/api/tg/session', (_req, res) => {
    const token = crypto.randomBytes(32).toString('hex');
    sessions.set(token, {
      token,
      client: null,
      sessionString: '',
      proxy: null,
      phoneNumber: null,
      phoneCodeHash: null,
      qrState: { status: 'idle' },
      sseClients: new Set(),
      avatarCache: new Map(),
      createdAt: Date.now(),
    });
    res.json({ token });
  });

  app.get('/api/tg/status', async (req, res) => {
    const creds = getTgCredentials();
    const token = extractBearerToken(req);
    const state = token ? sessions.get(token) : undefined;

    if (!creds) {
      res.json({
        configured: false,
        authorized: false,
        me: null,
        proxy: state?.proxy
          ? {
              label: state.proxy.label,
              host: state.proxy.host,
              port: state.proxy.port,
              protocol: state.proxy.protocol,
            }
          : null,
      });
      return;
    }

    if (!state || !state.client) {
      res.json({
        configured: true,
        authorized: false,
        me: null,
        proxy: state?.proxy
          ? {
              label: state.proxy.label,
              host: state.proxy.host,
              port: state.proxy.port,
              protocol: state.proxy.protocol,
            }
          : null,
      });
      return;
    }

    try {
      const authorized = await state.client.checkAuthorization();
      if (!authorized) {
        res.json({ configured: true, authorized: false, me: null, proxy: state.proxy });
        return;
      }
      const me = (await state.client.getMe()) as Api.User;
      res.json({
        configured: true,
        authorized: true,
        me: {
          id: me.id.toString(),
          firstName: me.firstName ?? '',
          lastName: me.lastName ?? '',
          username: me.username ? `@${me.username}` : '',
          phone: me.phone ? `+${me.phone}` : '',
        },
        proxy: state.proxy
          ? {
              label: state.proxy.label,
              host: state.proxy.host,
              port: state.proxy.port,
              protocol: state.proxy.protocol,
            }
          : null,
      });
    } catch {
      res.json({ configured: true, authorized: false, me: null, proxy: state.proxy });
    }
  });

  app.post('/api/tg/proxy/test', requireSession, async (req, res) => {
    const host = typeof req.body?.host === 'string' ? req.body.host : '';
    const port = Number(req.body?.port);
    const check = await validatePublicProxyTarget(host, port);
    if (check.ok === false) {
      res.status(400).json({ error: check.error });
      return;
    }
    try {
      const pingMs = await testTcpReachability(check.resolvedIp, port);
      res.json({ ok: true, pingMs, resolvedIp: check.resolvedIp });
    } catch (err) {
      res.status(502).json({
        error: err instanceof Error ? err.message : 'Прокси-сервер недоступен по TCP.',
      });
    }
  });

  app.post('/api/tg/proxy', requireSession, async (req, res) => {
    const state = getSessionFromReq(req);
    if (req.body?.clear === true) {
      state.proxy = null;
      if (state.client) {
        await state.client.disconnect().catch(() => {});
        state.client = null;
      }
      res.json({ ok: true, proxy: null });
      return;
    }

    const label = typeof req.body?.label === 'string' ? req.body.label.trim() : 'Custom Proxy';
    const host = typeof req.body?.host === 'string' ? req.body.host.trim() : '';
    const port = Number(req.body?.port);
    const protocol = req.body?.protocol;
    if (protocol !== 'SOCKS5' && protocol !== 'SOCKS4' && protocol !== 'MTProto') {
      res.status(400).json({ error: 'Поддерживаются протоколы SOCKS5, SOCKS4 и MTProto.' });
      return;
    }

    const check = await validatePublicProxyTarget(host, port);
    if (check.ok === false) {
      res.status(400).json({ error: check.error });
      return;
    }

    state.proxy = {
      label: label || `${protocol} ${host}`,
      host,
      port,
      resolvedIp: check.resolvedIp,
      protocol,
      username: typeof req.body?.username === 'string' ? req.body.username : undefined,
      password: typeof req.body?.password === 'string' ? req.body.password : undefined,
      mtprotoSecret: typeof req.body?.mtprotoSecret === 'string' ? req.body.mtprotoSecret : undefined,
    };

    // Reconnect client with new proxy on next operation
    if (state.client) {
      await state.client.disconnect().catch(() => {});
      state.client = null;
    }

    res.json({
      ok: true,
      proxy: {
        label: state.proxy.label,
        host: state.proxy.host,
        port: state.proxy.port,
        protocol: state.proxy.protocol,
      },
    });
  });

  app.post('/api/tg/auth/send-code', requireSession, async (req, res) => {
    const creds = getTgCredentials();
    if (!creds) {
      res.status(503).json({
        error: 'Серверу не заданы TG_API_ID и TG_API_HASH в переменных окружения (Secrets).',
      });
      return;
    }

    const phone = validatePhoneNumber(typeof req.body?.phoneNumber === 'string' ? req.body.phoneNumber : '');
    if (!phone) {
      res.status(400).json({ error: 'Введите корректный номер телефона в международном формате (+7...).' });
      return;
    }

    const state = getSessionFromReq(req);
    try {
      const client = await ensureConnectedClient(state, creds);
      const sent = await client.sendCode(creds, phone);
      state.phoneNumber = phone;
      state.phoneCodeHash = sent.phoneCodeHash;
      res.json({ ok: true, isCodeViaApp: sent.isCodeViaApp });
    } catch (err) {
      res.status(400).json({
        error: err instanceof Error ? err.message : 'Не удалось отправить код подтверждения в Telegram.',
      });
    }
  });

  app.post('/api/tg/auth/verify-code', requireSession, async (req, res) => {
    const creds = getTgCredentials();
    if (!creds) {
      res.status(503).json({ error: 'TG_API_ID / TG_API_HASH не настроены на сервере.' });
      return;
    }

    const state = getSessionFromReq(req);
    const code = typeof req.body?.code === 'string' ? req.body.code.trim() : '';
    if (!state.phoneNumber || !state.phoneCodeHash || !/^\d{4,8}$/.test(code)) {
      res.status(400).json({ error: 'Некорректный или просроченный код подтверждения.' });
      return;
    }

    try {
      const client = await ensureConnectedClient(state, creds);
      await client.invoke(
        new Api.auth.SignIn({
          phoneNumber: state.phoneNumber,
          phoneCodeHash: state.phoneCodeHash,
          phoneCode: code,
        })
      );
      state.sessionString = String(client.session.save());
      const me = (await client.getMe()) as Api.User;
      res.json({
        ok: true,
        needs2FA: false,
        me: {
          id: me.id.toString(),
          firstName: me.firstName ?? '',
          lastName: me.lastName ?? '',
          username: me.username ? `@${me.username}` : '',
          phone: me.phone ? `+${me.phone}` : '',
        },
      });
    } catch (err: unknown) {
      const msg = err instanceof Error ? err.message : String(err);
      if (msg.includes('SESSION_PASSWORD_NEEDED')) {
        res.json({ ok: true, needs2FA: true });
        return;
      }
      res.status(400).json({ error: msg });
    }
  });

  app.post('/api/tg/auth/verify-2fa', requireSession, async (req, res) => {
    const creds = getTgCredentials();
    if (!creds) {
      res.status(503).json({ error: 'TG_API_ID / TG_API_HASH не настроены на сервере.' });
      return;
    }
    const password = typeof req.body?.password === 'string' ? req.body.password : '';
    if (!password) {
      res.status(400).json({ error: 'Введите облачный пароль двухфакторной аутентификации.' });
      return;
    }

    const state = getSessionFromReq(req);
    try {
      const client = await ensureConnectedClient(state, creds);
      await client.signInWithPassword(creds, {
        password: async () => password,
        onError: async (err) => {
          throw err;
        },
      });
      state.sessionString = String(client.session.save());
      state.qrState = { status: 'authorized' };
      const me = (await client.getMe()) as Api.User;
      res.json({
        ok: true,
        me: {
          id: me.id.toString(),
          firstName: me.firstName ?? '',
          lastName: me.lastName ?? '',
          username: me.username ? `@${me.username}` : '',
          phone: me.phone ? `+${me.phone}` : '',
        },
      });
    } catch (err) {
      res.status(400).json({
        error: err instanceof Error ? err.message : 'Неверный облачный пароль.',
      });
    }
  });

  app.post('/api/tg/auth/qr', requireSession, async (req, res) => {
    const creds = getTgCredentials();
    if (!creds) {
      res.status(503).json({ error: 'TG_API_ID / TG_API_HASH не настроены на сервере.' });
      return;
    }

    const state = getSessionFromReq(req);
    try {
      const client = await ensureConnectedClient(state, creds);
      state.qrState = { status: 'pending' };

      let resolvedInitial = false;
      const promise = client.signInUserWithQrCode(creds, {
        qrCode: async (code) => {
          const loginUrl = `tg://login?token=${Buffer.from(code.token).toString('base64url')}`;
          const qrDataUrl = await QRCode.toDataURL(loginUrl, {
            width: 240,
            margin: 1,
            color: { dark: '#0F172A', light: '#FFFFFF' },
          });
          state.qrState = {
            status: 'pending',
            qrDataUrl,
            expires: code.expires,
          };
          if (!resolvedInitial) {
            resolvedInitial = true;
            res.json({ ok: true, qrDataUrl, expires: code.expires });
          }
        },
        onError: async (err) => {
          const msg = err instanceof Error ? err.message : String(err);
          if (msg.includes('SESSION_PASSWORD_NEEDED')) {
            state.qrState = { status: 'needs_2fa' };
            return true;
          }
          state.qrState = { status: 'error', error: msg };
          return true;
        },
      });

      promise
        .then(() => {
          state.sessionString = String(client.session.save());
          state.qrState = { status: 'authorized' };
        })
        .catch((err) => {
          const msg = err instanceof Error ? err.message : String(err);
          if (msg.includes('SESSION_PASSWORD_NEEDED')) {
            state.qrState = { status: 'needs_2fa' };
          } else {
            state.qrState = { status: 'error', error: msg };
          }
        });
    } catch (err) {
      res.status(400).json({
        error: err instanceof Error ? err.message : 'Не удалось сгенерировать QR-код входа.',
      });
    }
  });

  app.get('/api/tg/auth/qr-status', requireSession, (req, res) => {
    const state = getSessionFromReq(req);
    res.json(state.qrState);
  });

  app.post('/api/tg/auth/logout', requireSession, async (req, res) => {
    const state = getSessionFromReq(req);
    try {
      if (state.client) {
        await state.client.invoke(new Api.auth.LogOut()).catch(() => {});
        await state.client.disconnect().catch(() => {});
      }
    } finally {
      state.client = null;
      state.sessionString = '';
      state.phoneNumber = null;
      state.phoneCodeHash = null;
      state.qrState = { status: 'idle' };
    }
    res.json({ ok: true });
  });

  app.get('/api/tg/dialogs', requireSession, async (req, res) => {
    const state = getSessionFromReq(req);
    if (!state.client) {
      res.status(401).json({ error: 'Сначала выполните вход в Telegram.' });
      return;
    }

    try {
      const dialogs = await state.client.getDialogs({ limit: 40 });
      const items = dialogs.map((d) => {
        const id = d.id?.toString() ?? '';
        const title = d.title || d.name || 'Без названия';
        const entity = d.entity as { username?: string; status?: { className?: string } } | undefined;
        const handle = entity?.username ? `@${entity.username}` : `id:${id}`;
        const isChannel = Boolean(d.isChannel || d.isGroup);
        const lastMsg = d.message;
        const lastText = lastMsg?.message
          ? lastMsg.message
          : lastMsg?.media
            ? '[Медиафайл]'
            : '';

        return {
          id,
          title,
          handle,
          folder: isChannel ? 'channels' : 'personal',
          pinned: Boolean(d.pinned),
          unreadCount: d.unreadCount ?? 0,
          lastMessage: lastText,
          lastTimestamp: formatUnixTime(d.date),
          online: entity?.status?.className === 'UserStatusOnline',
          avatarUrl: `/api/tg/avatar/${encodeURIComponent(id)}`,
          initials: getInitials(title),
          accentBg: pickAccentForId(id),
          muted: Boolean(d.dialog?.notifySettings?.muteUntil),
        };
      });

      res.json({ dialogs: items });
    } catch (err) {
      res.status(500).json({
        error: err instanceof Error ? err.message : 'Ошибка загрузки списка диалогов.',
      });
    }
  });

  app.get('/api/tg/messages/:peerId', requireSession, async (req, res) => {
    const state = getSessionFromReq(req);
    if (!state.client) {
      res.status(401).json({ error: 'Сначала выполните вход в Telegram.' });
      return;
    }

    const peerId = validatePeerId(String(req.params.peerId ?? ''));
    if (!peerId) {
      res.status(400).json({ error: 'Некорректный идентификатор чата.' });
      return;
    }

    try {
      const entity = await state.client.getInputEntity(peerId);
      const msgs = await state.client.getMessages(entity, { limit: 40 });
      const ordered = [...msgs].reverse().map((m) => {
        const sender = m.sender as { firstName?: string; lastName?: string; title?: string } | undefined;
        const senderName =
          sender?.title ||
          [sender?.firstName, sender?.lastName].filter(Boolean).join(' ') ||
          (m.out ? 'Вы' : 'Собеседник');

        let media:
          | {
              kind: 'photo' | 'video';
              url: string;
              caption?: string;
              resolution: string;
              sizeLabel: string;
            }
          | undefined;

        if (m.photo) {
          media = {
            kind: 'photo',
            url: `/api/tg/media/${encodeURIComponent(peerId)}/${m.id}`,
            caption: m.message || undefined,
            resolution: 'Фото Telegram',
            sizeLabel: 'DC Поток',
          };
        } else if (m.video) {
          media = {
            kind: 'video',
            url: `/api/tg/media/${encodeURIComponent(peerId)}/${m.id}`,
            caption: m.message || undefined,
            resolution: 'Видео Telegram',
            sizeLabel: 'DC Поток',
          };
        }

        return {
          id: String(m.id),
          chatId: peerId,
          sender: m.out ? 'self' : 'peer',
          senderName,
          text: m.message || (media ? '' : m.media ? '[Вложение]' : ''),
          timestamp: formatUnixTime(m.date),
          read: !m.out || true,
          media,
          reactions: [],
        };
      });

      res.json({ messages: ordered });
    } catch (err) {
      res.status(500).json({
        error: err instanceof Error ? err.message : 'Ошибка загрузки сообщений.',
      });
    }
  });

  app.post('/api/tg/messages/:peerId', requireSession, async (req, res) => {
    const state = getSessionFromReq(req);
    if (!state.client) {
      res.status(401).json({ error: 'Сначала выполните вход в Telegram.' });
      return;
    }

    const peerId = validatePeerId(String(req.params.peerId ?? ''));
    const text = typeof req.body?.text === 'string' ? req.body.text.trim() : '';
    const replyToId = req.body?.replyToId ? Number(req.body.replyToId) : undefined;

    if (!peerId || !text || text.length > 4096) {
      res.status(400).json({ error: 'Некорректные параметры сообщения.' });
      return;
    }

    try {
      const entity = await state.client.getInputEntity(peerId);
      const sent = await state.client.sendMessage(entity, {
        message: text,
        ...(replyToId && Number.isInteger(replyToId) ? { replyTo: replyToId } : {}),
      });
      res.json({
        ok: true,
        message: {
          id: String(sent.id),
          chatId: peerId,
          sender: 'self',
          senderName: 'Вы',
          text,
          timestamp: formatUnixTime(sent.date),
          read: false,
          reactions: [],
        },
      });
    } catch (err) {
      res.status(500).json({
        error: err instanceof Error ? err.message : 'Не удалось отправить сообщение.',
      });
    }
  });

  app.get('/api/tg/media/:peerId/:msgId', requireSession, async (req, res) => {
    const state = getSessionFromReq(req);
    if (!state.client) {
      res.status(401).end();
      return;
    }

    const peerId = validatePeerId(String(req.params.peerId ?? ''));
    const msgId = Number(req.params.msgId);
    if (!peerId || !Number.isInteger(msgId) || msgId <= 0) {
      res.status(400).end();
      return;
    }

    try {
      const entity = await state.client.getInputEntity(peerId);
      const msgs = await state.client.getMessages(entity, { ids: [msgId] });
      const target = msgs[0];
      if (!target || !target.media) {
        res.status(404).end();
        return;
      }

      const data = await state.client.downloadMedia(target, {});
      if (!data || typeof data === 'string') {
        res.status(404).end();
        return;
      }

      const isVideo = Boolean(target.video);
      res.setHeader('Content-Type', isVideo ? 'video/mp4' : 'image/jpeg');
      res.setHeader('X-Content-Type-Options', 'nosniff');
      res.setHeader('Cache-Control', 'private, max-age=3600');
      res.send(data);
    } catch {
      res.status(404).end();
    }
  });

  app.get('/api/tg/avatar/:peerId', requireSession, async (req, res) => {
    const state = getSessionFromReq(req);
    if (!state.client) {
      res.status(401).end();
      return;
    }

    const peerId = validatePeerId(String(req.params.peerId ?? ''));
    if (!peerId) {
      res.status(400).end();
      return;
    }

    const cached = state.avatarCache.get(peerId);
    if (cached) {
      res.setHeader('Content-Type', cached.contentType);
      res.setHeader('X-Content-Type-Options', 'nosniff');
      res.setHeader('Cache-Control', 'private, max-age=3600');
      res.send(cached.buf);
      return;
    }

    try {
      const entity = await state.client.getInputEntity(peerId);
      const photo = await state.client.downloadProfilePhoto(entity, { isBig: false });
      if (!photo || typeof photo === 'string' || photo.length === 0) {
        res.status(404).end();
        return;
      }
      const buf = Buffer.isBuffer(photo) ? photo : Buffer.from(photo);
      if (state.avatarCache.size > 100) {
        const firstKey = state.avatarCache.keys().next().value;
        if (firstKey) state.avatarCache.delete(firstKey);
      }
      state.avatarCache.set(peerId, { buf, contentType: 'image/jpeg' });
      res.setHeader('Content-Type', 'image/jpeg');
      res.setHeader('X-Content-Type-Options', 'nosniff');
      res.setHeader('Cache-Control', 'private, max-age=3600');
      res.send(buf);
    } catch {
      res.status(404).end();
    }
  });

  app.get('/api/tg/stream', requireSession, (req, res) => {
    const state = getSessionFromReq(req);
    res.setHeader('Content-Type', 'text/event-stream');
    res.setHeader('Cache-Control', 'no-cache');
    res.setHeader('Connection', 'keep-alive');
    res.flushHeaders();
    state.sseClients.add(res);

    const keepAlive = setInterval(() => {
      res.write(': ping\n\n');
    }, 20000);

    req.on('close', () => {
      clearInterval(keepAlive);
      state.sseClients.delete(res);
    });
  });

  // Vite dev middleware or production static assets
  const distDir = path.resolve(__dirname, 'dist');
  const isProd = process.env.NODE_ENV === 'production' && fs.existsSync(distDir);

  if (isProd) {
    app.use(express.static(distDir));
    app.get('*splat', (_req, res) => {
      res.sendFile(path.join(distDir, 'index.html'));
    });
  } else {
    const { createServer: createViteServer } = await import('vite');
    const vite = await createViteServer({
      server: { middlewareMode: true },
      appType: 'spa',
    });
    app.use(vite.middlewares);
  }

  app.listen(PORT, '0.0.0.0', () => {
    console.log(`VeloX server listening on http://0.0.0.0:${PORT}`);
  });
}

createApp().catch((err) => {
  console.error('Failed to start server:', err);
  process.exit(1);
});
