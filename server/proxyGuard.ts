import dns from 'node:dns/promises';
import net from 'node:net';

export function isBlockedIpAddress(ip: string): boolean {
  const normalized = ip.trim().toLowerCase();
  if (!normalized) return true;

  // Handle IPv4-mapped IPv6 addresses like ::ffff:127.0.0.1
  const v4MappedMatch = normalized.match(/^::ffff:(\d+\.\d+\.\d+\.\d+)$/);
  const target = v4MappedMatch ? v4MappedMatch[1] : normalized;

  if (net.isIPv4(target)) {
    const parts = target.split('.').map(Number);
    if (parts.length !== 4 || parts.some((n) => Number.isNaN(n) || n < 0 || n > 255)) {
      return true;
    }
    const [a, b] = parts;
    if (a === 0) return true; // 0.0.0.0/8
    if (a === 10) return true; // 10.0.0.0/8 private
    if (a === 127) return true; // 127.0.0.0/8 loopback
    if (a === 169 && b === 254) return true; // 169.254.0.0/16 link-local & cloud metadata
    if (a === 172 && b >= 16 && b <= 31) return true; // 172.16.0.0/12 private
    if (a === 192 && b === 168) return true; // 192.168.0.0/16 private
    if (a === 100 && b >= 64 && b <= 127) return true; // CGNAT
    return false;
  }

  if (net.isIPv6(target)) {
    if (target === '::' || target === '::1') return true;
    if (target.startsWith('fe80:') || target.startsWith('fc') || target.startsWith('fd')) {
      return true;
    }
    return false;
  }

  return true;
}

export async function validatePublicProxyTarget(
  host: string,
  port: number
): Promise<{ ok: true; resolvedIp: string } | { ok: false; error: string }> {
  const cleanHost = host.trim();
  if (!cleanHost || cleanHost.length > 253 || /\s/.test(cleanHost)) {
    return { ok: false, error: 'Некорректный адрес прокси-сервера.' };
  }
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    return { ok: false, error: 'Порт должен быть целым числом от 1 до 65535.' };
  }

  const lower = cleanHost.toLowerCase();
  if (lower === 'localhost' || lower.endsWith('.local') || lower.endsWith('.internal')) {
    return {
      ok: false,
      error: 'Локальные и внутренние адреса (localhost/127.0.0.1) заблокированы на облачном сервере. Для локального VPN-туннеля используйте нативный Rust-клиент.',
    };
  }

  if (net.isIP(cleanHost)) {
    if (isBlockedIpAddress(cleanHost)) {
      return {
        ok: false,
        error: 'Частные, loopback и link-local IP-адреса недоступны через облачный прокси.',
      };
    }
    return { ok: true, resolvedIp: cleanHost };
  }

  try {
    const records = await dns.lookup(cleanHost, { all: true });
    if (!records || records.length === 0) {
      return { ok: false, error: 'Не удалось разрешить DNS-имя прокси-сервера.' };
    }
    for (const rec of records) {
      if (isBlockedIpAddress(rec.address)) {
        return {
          ok: false,
          error: 'Домен прокси указывает на приватный или loopback IP-адрес.',
        };
      }
    }
    return { ok: true, resolvedIp: records[0].address };
  } catch {
    return { ok: false, error: 'Ошибка DNS-разрешения для указанного прокси-хоста.' };
  }
}

export function validatePhoneNumber(raw: string): string | null {
  const cleaned = raw.trim().replace(/[\s\-()]/g, '');
  if (!/^\+?\d{7,16}$/.test(cleaned)) {
    return null;
  }
  return cleaned.startsWith('+') ? cleaned : `+${cleaned}`;
}

export function validatePeerId(raw: string): string | null {
  const trimmed = raw.trim();
  if (!/^-?\d{1,22}$/.test(trimmed)) {
    return null;
  }
  return trimmed;
}
