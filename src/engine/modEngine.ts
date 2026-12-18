export type ChatFolder = 'all' | 'personal' | 'channels' | 'unread';

export type ProxyProtocol = 'SOCKS5' | 'WireGuard-SOCKS' | 'VLESS-TCP' | 'Shadowsocks' | 'HTTP-CONNECT';

export interface ProxyNode {
  id: string;
  label: string;
  host: string;
  port: number;
  protocol: ProxyProtocol;
  region: string;
  supportsUdp: boolean;
  pingMs: number;
  active?: boolean;
}

export interface ChatSummary {
  id: string;
  title: string;
  handle: string;
  folder: 'personal' | 'channels';
  pinned: boolean;
  unreadCount: number;
  lastMessage: string;
  lastTimestamp: string;
  online: boolean;
  avatarUrl?: string;
  initials: string;
  accentBg: string;
  muted?: boolean;
}

export interface AdaptiveMediaPlan {
  parallelDcStreams: number;
  previewHeaderKb: number;
  progressiveChunkKb: number;
  estimatedFirstFrameMs: number;
  qualityLabel: string;
  codecPath: string;
}

export interface CallRoutingPlan {
  ready: boolean;
  tunnelMode: 'Socks5UdpAssociate' | 'UdpOverTcpEncapsulated' | 'DirectBlocked';
  routeSummary: string;
  leakProtected: boolean;
  estimatedJitterMs: number;
  warning: string | null;
}

export interface ProxyFormInput {
  label: string;
  host: string;
  port: number;
  protocol: ProxyProtocol;
  region: string;
  supportsUdp: boolean;
}

export function computeAdaptiveMediaPlan(
  bandwidthMbps: number,
  mediaType: 'photo' | 'video',
  turboPrefetch: boolean,
  qualityMode: 'balanced' | 'lossless' | 'data-saver'
): AdaptiveMediaPlan {
  const safeMbps = Math.max(0.5, bandwidthMbps);

  const parallelDcStreams = !turboPrefetch
    ? 1
    : safeMbps < 3
      ? 3
      : safeMbps < 15
        ? 6
        : 8;

  const previewHeaderKb = mediaType === 'photo' ? 16 : safeMbps < 4 ? 48 : 64;
  const progressiveChunkKb = mediaType === 'photo'
    ? (qualityMode === 'data-saver' ? 64 : 128)
    : (safeMbps < 4 ? 256 : 512);

  // Time to decode first progressive slice over parallel DC streams
  const effectiveMbps = safeMbps * (turboPrefetch ? Math.min(2.6, 1 + parallelDcStreams * 0.22) : 1);
  const firstSliceBits = previewHeaderKb * 8 * 1024;
  const networkMs = (firstSliceBits / (effectiveMbps * 1_000_000)) * 1000;
  const simdDecodeMs = mediaType === 'photo' ? 4 : 9;
  const estimatedFirstFrameMs = Math.max(8, Math.round(networkMs + simdDecodeMs));

  const qualityLabel =
    qualityMode === 'lossless'
      ? mediaType === 'photo' ? 'Оригинал 100% (WebP/HEIC SIMD)' : '1080p60 · Высокий битрейт'
      : qualityMode === 'data-saver'
        ? mediaType === 'photo' ? 'Чёткий смарт-сжатый (82%)' : '720p · Экономия трафика'
        : mediaType === 'photo' ? 'Адаптивный HDR (94%)' : '1080p · Мгновенный старт';

  const codecPath = mediaType === 'photo'
    ? 'Rust zero-copy -> AVX2/NEON YUV -> GPU texture'
    : 'MTProto DC-Mux -> Fast moov atom -> H.265/AV1 hardware';

  return {
    parallelDcStreams,
    previewHeaderKb,
    progressiveChunkKb,
    estimatedFirstFrameMs,
    qualityLabel,
    codecPath,
  };
}

export function resolveCallRoutingPlan(
  proxy: ProxyNode | null,
  routeCallsThroughProxy: boolean,
  forceUdpOverTcp: boolean,
  leakGuard: boolean
): CallRoutingPlan {
  if (!routeCallsThroughProxy) {
    return {
      ready: true,
      tunnelMode: 'DirectBlocked',
      routeSummary: 'Прямое соединение (без VPN/прокси)',
      leakProtected: false,
      estimatedJitterMs: 14,
      warning: 'Звонок идёт напрямую в обход прокси. Включите маршрутизацию через VPN/прокси для защиты и стабильности.',
    };
  }

  if (!proxy) {
    return {
      ready: false,
      tunnelMode: 'DirectBlocked',
      routeSummary: 'Прокси-узел не выбран',
      leakProtected: leakGuard,
      estimatedJitterMs: 0,
      warning: 'Выберите или добавьте рабочий VPN/прокси узел для звонков.',
    };
  }

  const useUdpOverTcp = forceUdpOverTcp || !proxy.supportsUdp || proxy.protocol === 'HTTP-CONNECT' || proxy.protocol === 'VLESS-TCP';
  const tunnelMode = useUdpOverTcp ? 'UdpOverTcpEncapsulated' : 'Socks5UdpAssociate';

  const modeLabel = useUdpOverTcp ? 'UDP-over-TCP туннель' : 'SOCKS5 UDP Associate';
  const guardLabel = leakGuard ? ' · STUN IP-защита' : '';

  return {
    ready: true,
    tunnelMode,
    routeSummary: `${proxy.label} (${proxy.protocol}) · ${modeLabel}${guardLabel}`,
    leakProtected: leakGuard,
    estimatedJitterMs: Math.max(4, Math.round(proxy.pingMs * 0.14) + (useUdpOverTcp ? 3 : 1)),
    warning: !leakGuard ? 'Защита от утечки WebRTC/STUN отключена — реальный IP может быть виден собеседнику.' : null,
  };
}

export function filterAndSortChats(
  chats: ChatSummary[],
  folder: ChatFolder,
  query: string
): ChatSummary[] {
  const q = query.trim().toLowerCase();
  const filtered = chats.filter((chat) => {
    const matchesFolder =
      folder === 'all'
        ? true
        : folder === 'unread'
          ? chat.unreadCount > 0
          : chat.folder === folder;

    if (!matchesFolder) return false;
    if (!q) return true;
    return (
      chat.title.toLowerCase().includes(q) ||
      chat.handle.toLowerCase().includes(q) ||
      chat.lastMessage.toLowerCase().includes(q)
    );
  });

  return [...filtered].sort((a, b) => {
    if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
    return 0;
  });
}

export function validateProxyInput(input: ProxyFormInput): string | null {
  if (!input.label.trim()) {
    return 'Укажите название узла (например, WireGuard Frankfurt).';
  }
  const host = input.host.trim();
  if (!host || /\s/.test(host)) {
    return 'Введите корректный IP-адрес или домен прокси-сервера.';
  }
  if (!Number.isInteger(input.port) || input.port < 1 || input.port > 65535) {
    return 'Порт должен быть целым числом от 1 до 65535.';
  }
  if (!input.region.trim()) {
    return 'Укажите регион узла.';
  }
  return null;
}
