import React, { useEffect, useState } from 'react';
import {
  AlertCircle,
  Cpu,
  KeyRound,
  Phone,
  QrCode,
  RefreshCw,
  ShieldCheck,
} from 'lucide-react';
import {
  pollTelegramQrStatus,
  sendTelegramCode,
  startTelegramQr,
  verifyTelegram2FA,
  verifyTelegramCode,
  type TgStatusResponse,
} from '../api/telegramApi';

interface TelegramAuthScreenProps {
  status: TgStatusResponse;
  onAuthenticated: () => void;
  onOpenProxySettings: () => void;
  onOpenRustCore: () => void;
}

type AuthStep = 'phone' | 'code' | '2fa';

export const TelegramAuthScreen: React.FC<TelegramAuthScreenProps> = ({
  status,
  onAuthenticated,
  onOpenProxySettings,
  onOpenRustCore,
}) => {
  const [mode, setMode] = useState<'phone' | 'qr'>('phone');
  const [step, setStep] = useState<AuthStep>('phone');
  const [phoneNumber, setPhoneNumber] = useState('');
  const [code, setCode] = useState('');
  const [password2FA, setPassword2FA] = useState('');
  const [qrDataUrl, setQrDataUrl] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (mode !== 'qr' || !status.configured) return;
    let active = true;
    setError(null);
    setBusy(true);

    startTelegramQr()
      .then((res) => {
        if (active) setQrDataUrl(res.qrDataUrl);
      })
      .catch((err) => {
        if (active) setError(err instanceof Error ? err.message : 'Ошибка QR-авторизации');
      })
      .finally(() => {
        if (active) setBusy(false);
      });

    const interval = window.setInterval(async () => {
      try {
        const poll = await pollTelegramQrStatus();
        if (!active) return;
        if (poll.qrDataUrl) setQrDataUrl(poll.qrDataUrl);
        if (poll.status === 'authorized') {
          window.clearInterval(interval);
          onAuthenticated();
        } else if (poll.status === 'needs_2fa') {
          window.clearInterval(interval);
          setMode('phone');
          setStep('2fa');
        } else if (poll.status === 'error' && poll.error) {
          setError(poll.error);
        }
      } catch {
        // ignore transient poll error
      }
    }, 2000);

    return () => {
      active = false;
      window.clearInterval(interval);
    };
  }, [mode, status.configured, onAuthenticated]);

  const handleSendCode = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setBusy(true);
    try {
      await sendTelegramCode(phoneNumber);
      setStep('code');
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Не удалось отправить код');
    } finally {
      setBusy(false);
    }
  };

  const handleVerifyCode = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setBusy(true);
    try {
      const res = await verifyTelegramCode(code);
      if (res.needs2FA) {
        setStep('2fa');
      } else {
        onAuthenticated();
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Неверный код подтверждения');
    } finally {
      setBusy(false);
    }
  };

  const handleVerify2FA = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setBusy(true);
    try {
      await verifyTelegram2FA(password2FA);
      onAuthenticated();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Неверный облачный пароль');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex-1 overflow-y-auto vx-scroll flex items-center justify-center p-4 md:p-8">
      <div
        className="w-full max-w-lg rounded-3xl border p-6 md:p-8 space-y-6"
        style={{
          backgroundColor: 'var(--vx-bg-surface)',
          borderColor: 'var(--vx-border)',
        }}
      >
        <div className="space-y-2">
          <h1 className="font-display text-2xl font-bold tracking-tight">
            Вход в реальный Telegram (MTProto 2.0)
          </h1>
          <p className="text-sm" style={{ color: 'var(--vx-text-secondary)' }}>
            Подключение напрямую к серверам Telegram через серверный движок или через ваш внешний SOCKS5 / MTProto прокси.
          </p>
        </div>

        {/* Active Proxy Indicator */}
        <div
          className="p-3.5 rounded-2xl border flex items-center justify-between gap-3"
          style={{
            backgroundColor: 'var(--vx-bg-elevated)',
            borderColor: 'var(--vx-border)',
          }}
        >
          <div className="flex items-center gap-2.5 min-w-0">
            <ShieldCheck className="w-4 h-4 shrink-0" style={{ color: 'var(--vx-accent)' }} />
            <span className="text-xs truncate">
              {status.proxy
                ? `Прокси: ${status.proxy.label} (${status.proxy.protocol} · ${status.proxy.host}:${status.proxy.port})`
                : 'Транспорт: прямое подключение MTProto TCP'}
            </span>
          </div>
          <button
            type="button"
            onClick={onOpenProxySettings}
            className="text-xs font-semibold whitespace-nowrap shrink-0 hover:underline"
            style={{ color: 'var(--vx-accent)' }}
          >
            Настроить прокси
          </button>
        </div>

        {!status.configured ? (
          <div className="space-y-4">
            <div
              role="status"
              className="p-4 rounded-2xl border space-y-2.5 text-sm"
              style={{
                backgroundColor: 'var(--vx-accent-soft)',
                borderColor: 'var(--vx-accent)',
              }}
            >
              <div className="flex items-center gap-2 font-semibold" style={{ color: 'var(--vx-accent)' }}>
                <AlertCircle className="w-4 h-4 shrink-0" />
                <span>Требуются серверные переменные TG_API_ID и TG_API_HASH</span>
              </div>
              <p className="text-xs leading-relaxed" style={{ color: 'var(--vx-text-primary)' }}>
                Чтобы веб-сервер подключался к официальным дата-центрам Telegram без хранения ключей в браузере, добавьте <span className="font-mono-tabular font-semibold">TG_API_ID</span> и <span className="font-mono-tabular font-semibold">TG_API_HASH</span> (с сайта <span className="font-mono-tabular">my.telegram.org</span>) в панель <strong>Secrets</strong> окружения и перезапустите сервер.
              </p>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
              <button
                type="button"
                onClick={onOpenRustCore}
                className="h-11 px-4 rounded-xl text-xs font-semibold text-white flex items-center justify-center gap-2 vx-transition whitespace-nowrap"
                style={{ backgroundColor: 'var(--vx-accent)' }}
              >
                <Cpu className="w-4 h-4 shrink-0" />
                <span>Нативный Rust-клиент</span>
              </button>

              <button
                type="button"
                onClick={onOpenProxySettings}
                className="h-11 px-4 rounded-xl text-xs font-semibold border flex items-center justify-center gap-2 vx-transition"
                style={{
                  backgroundColor: 'var(--vx-bg-elevated)',
                  borderColor: 'var(--vx-border)',
                  color: 'var(--vx-text-primary)',
                }}
              >
                <ShieldCheck className="w-4 h-4" />
                <span>Проверить прокси и VPN</span>
              </button>
            </div>
          </div>
        ) : (
          <div className="space-y-4">
            {/* Phone / QR Mode Tabs */}
            <div
              className="grid grid-cols-2 gap-1 p-1 rounded-xl"
              style={{ backgroundColor: 'var(--vx-bg-elevated)' }}
            >
              <button
                type="button"
                onClick={() => {
                  setMode('phone');
                  setError(null);
                }}
                className="py-2 px-3 rounded-lg text-xs font-semibold flex items-center justify-center gap-2 vx-transition min-h-[38px]"
                style={{
                  backgroundColor: mode === 'phone' ? 'var(--vx-bg-surface)' : 'transparent',
                  color: mode === 'phone' ? 'var(--vx-accent)' : 'var(--vx-text-secondary)',
                }}
              >
                <Phone className="w-3.5 h-3.5" />
                <span>По номеру телефона</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  setMode('qr');
                  setError(null);
                }}
                className="py-2 px-3 rounded-lg text-xs font-semibold flex items-center justify-center gap-2 vx-transition min-h-[38px]"
                style={{
                  backgroundColor: mode === 'qr' ? 'var(--vx-bg-surface)' : 'transparent',
                  color: mode === 'qr' ? 'var(--vx-accent)' : 'var(--vx-text-secondary)',
                }}
              >
                <QrCode className="w-3.5 h-3.5" />
                <span>По QR-коду</span>
              </button>
            </div>

            {error && (
              <div
                role="alert"
                className="p-3 rounded-xl text-xs bg-red-500/10 text-red-400 border border-red-500/20"
              >
                {error}
              </div>
            )}

            {mode === 'qr' ? (
              <div className="flex flex-col items-center text-center space-y-3 py-2">
                {qrDataUrl ? (
                  <img
                    src={qrDataUrl}
                    alt="QR-код для входа в Telegram"
                    className="w-52 h-52 rounded-2xl bg-white p-2"
                  />
                ) : (
                  <div
                    className="w-52 h-52 rounded-2xl flex items-center justify-center text-xs"
                    style={{ backgroundColor: 'var(--vx-bg-elevated)', color: 'var(--vx-text-muted)' }}
                  >
                    {busy ? 'Генерация QR-токена...' : 'Ожидание QR-кода'}
                  </div>
                )}
                <p className="text-xs max-w-xs" style={{ color: 'var(--vx-text-secondary)' }}>
                  Откройте Telegram на телефоне → Настройки → Устройства → Подключить устройство и отсканируйте код.
                </p>
              </div>
            ) : step === 'phone' ? (
              <form onSubmit={handleSendCode} className="space-y-3">
                <div className="space-y-1">
                  <label
                    htmlFor="tg-phone"
                    className="block text-xs font-medium"
                    style={{ color: 'var(--vx-text-secondary)' }}
                  >
                    Номер телефона
                  </label>
                  <input
                    id="tg-phone"
                    type="tel"
                    value={phoneNumber}
                    onChange={(e) => setPhoneNumber(e.target.value)}
                    placeholder="+7 999 000 00 00"
                    required
                    className="w-full h-11 px-3.5 rounded-xl text-sm font-mono-tabular border outline-none"
                    style={{
                      backgroundColor: 'var(--vx-bg-elevated)',
                      borderColor: 'var(--vx-border)',
                      color: 'var(--vx-text-primary)',
                    }}
                  />
                </div>
                <button
                  type="submit"
                  disabled={busy}
                  className="w-full h-11 rounded-xl text-sm font-semibold text-white flex items-center justify-center gap-2 vx-transition"
                  style={{ backgroundColor: 'var(--vx-accent)' }}
                >
                  {busy && <RefreshCw className="w-4 h-4 animate-spin" />}
                  <span>{busy ? 'Отправка запроса...' : 'Получить код в Telegram'}</span>
                </button>
              </form>
            ) : step === 'code' ? (
              <form onSubmit={handleVerifyCode} className="space-y-3">
                <div className="space-y-1">
                  <label
                    htmlFor="tg-code"
                    className="block text-xs font-medium"
                    style={{ color: 'var(--vx-text-secondary)' }}
                  >
                    Код подтверждения из Telegram ({phoneNumber})
                  </label>
                  <input
                    id="tg-code"
                    type="text"
                    inputMode="numeric"
                    value={code}
                    onChange={(e) => setCode(e.target.value)}
                    placeholder="12345"
                    required
                    className="w-full h-11 px-3.5 rounded-xl text-sm font-mono-tabular border outline-none"
                    style={{
                      backgroundColor: 'var(--vx-bg-elevated)',
                      borderColor: 'var(--vx-border)',
                      color: 'var(--vx-text-primary)',
                    }}
                  />
                </div>
                <div className="flex gap-2">
                  <button
                    type="button"
                    onClick={() => setStep('phone')}
                    className="h-11 px-4 rounded-xl text-xs font-semibold border"
                    style={{
                      backgroundColor: 'var(--vx-bg-elevated)',
                      borderColor: 'var(--vx-border)',
                    }}
                  >
                    Назад
                  </button>
                  <button
                    type="submit"
                    disabled={busy}
                    className="flex-1 h-11 rounded-xl text-sm font-semibold text-white vx-transition"
                    style={{ backgroundColor: 'var(--vx-accent)' }}
                  >
                    {busy ? 'Проверка...' : 'Войти'}
                  </button>
                </div>
              </form>
            ) : (
              <form onSubmit={handleVerify2FA} className="space-y-3">
                <div className="space-y-1">
                  <label
                    htmlFor="tg-2fa"
                    className="block text-xs font-medium"
                    style={{ color: 'var(--vx-text-secondary)' }}
                  >
                    Облачный пароль (2FA)
                  </label>
                  <input
                    id="tg-2fa"
                    type="password"
                    value={password2FA}
                    onChange={(e) => setPassword2FA(e.target.value)}
                    placeholder="Введите облачный пароль"
                    required
                    className="w-full h-11 px-3.5 rounded-xl text-sm border outline-none"
                    style={{
                      backgroundColor: 'var(--vx-bg-elevated)',
                      borderColor: 'var(--vx-border)',
                      color: 'var(--vx-text-primary)',
                    }}
                  />
                </div>
                <button
                  type="submit"
                  disabled={busy}
                  className="w-full h-11 rounded-xl text-sm font-semibold text-white flex items-center justify-center gap-2 vx-transition"
                  style={{ backgroundColor: 'var(--vx-accent)' }}
                >
                  <KeyRound className="w-4 h-4" />
                  <span>{busy ? 'Расшифровка...' : 'Подтвердить пароль'}</span>
                </button>
              </form>
            )}
          </div>
        )}
      </div>
    </div>
  );
};
