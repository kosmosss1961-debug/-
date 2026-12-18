import React, { useState } from 'react';
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Cpu,
  Lock,
  Plus,
  ShieldCheck,
  Trash2,
} from 'lucide-react';
import { applyServerProxy, testServerProxy, type TgStatusResponse } from '../api/telegramApi';
import { resolveCallRoutingPlan, validateProxyInput, type ProxyNode, type ProxyProtocol } from '../engine/modEngine';
import type { CustomizationSettings } from '../types/app';

interface VpnProxyCallConsoleProps {
  tgStatus: TgStatusResponse;
  proxies: ProxyNode[];
  activeProxyId: string;
  onSelectProxy: (id: string) => void;
  onAddProxy: (node: ProxyNode) => void;
  onRemoveProxy: (id: string) => void;
  onUpdateProxyPing: (id: string, pingMs: number) => void;
  onRefreshStatus: () => void;
  onOpenRustCore: () => void;
  settings: CustomizationSettings;
  onUpdateSettings: (patch: Partial<CustomizationSettings>) => void;
}

export const VpnProxyCallConsole: React.FC<VpnProxyCallConsoleProps> = ({
  tgStatus,
  proxies,
  activeProxyId,
  onSelectProxy,
  onAddProxy,
  onRemoveProxy,
  onUpdateProxyPing,
  onRefreshStatus,
  onOpenRustCore,
  settings,
  onUpdateSettings,
}) => {
  const activeProxy = proxies.find((p) => p.id === activeProxyId) ?? null;
  const routingPlan = resolveCallRoutingPlan(
    activeProxy,
    settings.routeCallsThroughProxy,
    settings.forceUdpOverTcp,
    settings.stunLeakGuard
  );

  const [label, setLabel] = useState('');
  const [host, setHost] = useState('');
  const [port, setPort] = useState('1080');
  const [protocol, setProtocol] = useState<ProxyProtocol>('SOCKS5');
  const [region, setRegion] = useState('');
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [supportsUdp, setSupportsUdp] = useState(true);
  const [formError, setFormError] = useState<string | null>(null);
  const [actionMsg, setActionMsg] = useState<string | null>(null);
  const [testingId, setTestingId] = useState<string | null>(null);
  const [applyingServer, setApplyingServer] = useState(false);

  const handleAddSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setActionMsg(null);
    const numericPort = Number(port);
    const err = validateProxyInput({
      label,
      host,
      port: numericPort,
      protocol,
      region,
      supportsUdp,
    });
    if (err) {
      setFormError(err);
      return;
    }

    setFormError(null);
    const newNode: ProxyNode = {
      id: `proxy-${Date.now()}`,
      label: label.trim(),
      host: host.trim(),
      port: numericPort,
      protocol,
      region: region.trim(),
      supportsUdp,
      pingMs: 0,
    };
    onAddProxy(newNode);

    if (protocol === 'SOCKS5') {
      setApplyingServer(true);
      try {
        await applyServerProxy({
          label: newNode.label,
          host: newNode.host,
          port: newNode.port,
          protocol: 'SOCKS5',
          username: username.trim() || undefined,
          password: password.trim() || undefined,
        });
        onRefreshStatus();
        setActionMsg(`Прокси ${newNode.host}:${newNode.port} применён для MTProto-соединения.`);
      } catch (serverErr) {
        setFormError(serverErr instanceof Error ? serverErr.message : 'Ошибка применения прокси на сервере');
      } finally {
        setApplyingServer(false);
      }
    }

    setLabel('');
    setHost('');
    setRegion('');
    setUsername('');
    setPassword('');
  };

  const handlePing = async (node: ProxyNode) => {
    setTestingId(node.id);
    setFormError(null);
    setActionMsg(null);
    try {
      const res = await testServerProxy(node.host, node.port);
      onUpdateProxyPing(node.id, res.pingMs);
      setActionMsg(`TCP-рукопожатие с ${node.host}:${node.port} (${res.resolvedIp}) выполнено за ${res.pingMs} мс.`);
    } catch (err) {
      setFormError(err instanceof Error ? err.message : 'Ошибка проверки узла');
    } finally {
      setTestingId(null);
    }
  };

  const handleActivateForMtproto = async (node: ProxyNode) => {
    onSelectProxy(node.id);
    setFormError(null);
    setActionMsg(null);
    setApplyingServer(true);
    try {
      await applyServerProxy({
        label: node.label,
        host: node.host,
        port: node.port,
        protocol: 'SOCKS5',
      });
      onRefreshStatus();
      setActionMsg(`Активный MTProto-прокси переключён на ${node.label}.`);
    } catch (err) {
      setFormError(err instanceof Error ? err.message : 'Узел не применён на облачном сервере');
    } finally {
      setApplyingServer(false);
    }
  };

  const handleDisableServerProxy = async () => {
    setFormError(null);
    setActionMsg(null);
    setApplyingServer(true);
    try {
      await applyServerProxy({ clear: true });
      onRefreshStatus();
      setActionMsg('Веб-клиент переключён на прямое подключение к серверам Telegram.');
    } catch (err) {
      setFormError(err instanceof Error ? err.message : 'Не удалось отключить прокси');
    } finally {
      setApplyingServer(false);
    }
  };

  return (
    <div className="flex-1 overflow-y-auto vx-scroll p-4 md:p-6 lg:p-8 space-y-6">
      <div className="max-w-5xl mx-auto space-y-6">
        <div
          className="flex flex-col sm:flex-row sm:items-center justify-between gap-4 pb-4 border-b"
          style={{ borderColor: 'var(--vx-border)' }}
        >
          <div>
            <h1 className="font-display text-2xl font-bold tracking-tight">
              Прокси, VPN и маршрутизация звонков
            </h1>
            <p className="text-sm mt-1" style={{ color: 'var(--vx-text-secondary)' }}>
              Настройка реального SOCKS5-прокси для MTProto-соединения веб-клиента и параметров VoIP-туннелирования для нативного Rust-клиента.
            </p>
          </div>

          {tgStatus.proxy && (
            <button
              type="button"
              onClick={handleDisableServerProxy}
              disabled={applyingServer}
              className="px-4 py-2.5 rounded-xl text-xs font-semibold border vx-transition whitespace-nowrap shrink-0 min-h-[42px]"
              style={{
                backgroundColor: 'var(--vx-bg-surface)',
                borderColor: 'var(--vx-border)',
              }}
            >
              Отключить серверный прокси
            </button>
          )}
        </div>

        {/* Active MTProto Server Connection Status */}
        <div
          className="p-4 rounded-2xl border flex flex-col md:flex-row md:items-center justify-between gap-4"
          style={{
            backgroundColor: 'var(--vx-bg-surface)',
            borderColor: 'var(--vx-border)',
          }}
        >
          <div className="flex items-start gap-3">
            {tgStatus.proxy ? (
              <CheckCircle2 className="w-5 h-5 text-emerald-500 shrink-0 mt-0.5" />
            ) : (
              <ShieldCheck className="w-5 h-5 shrink-0 mt-0.5" style={{ color: 'var(--vx-accent)' }} />
            )}
            <div>
              <div className="text-sm font-semibold">
                {tgStatus.proxy
                  ? `Активный MTProto-прокси: ${tgStatus.proxy.label} (${tgStatus.proxy.host}:${tgStatus.proxy.port})`
                  : 'Веб-клиент подключён напрямую к дата-центрам Telegram'}
              </div>
              <div className="text-xs mt-1" style={{ color: 'var(--vx-text-secondary)' }}>
                План для нативного VoIP-модуля Rust: {routingPlan.routeSummary}
              </div>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2 shrink-0">
            <button
              type="button"
              role="switch"
              aria-checked={settings.forceUdpOverTcp}
              onClick={() => onUpdateSettings({ forceUdpOverTcp: !settings.forceUdpOverTcp })}
              className="px-3 py-2 rounded-xl text-xs font-medium border vx-transition min-h-[40px]"
              style={{
                backgroundColor: settings.forceUdpOverTcp ? 'var(--vx-accent-soft)' : 'var(--vx-bg-elevated)',
                borderColor: settings.forceUdpOverTcp ? 'var(--vx-accent)' : 'var(--vx-border)',
                color: settings.forceUdpOverTcp ? 'var(--vx-accent)' : 'var(--vx-text-secondary)',
              }}
            >
              UDP-over-TCP: {settings.forceUdpOverTcp ? 'Принудительно' : 'Авто'}
            </button>

            <button
              type="button"
              role="switch"
              aria-checked={settings.stunLeakGuard}
              onClick={() => onUpdateSettings({ stunLeakGuard: !settings.stunLeakGuard })}
              className="px-3 py-2 rounded-xl text-xs font-medium border vx-transition min-h-[40px]"
              style={{
                backgroundColor: settings.stunLeakGuard ? 'var(--vx-accent-soft)' : 'var(--vx-bg-elevated)',
                borderColor: settings.stunLeakGuard ? 'var(--vx-accent)' : 'var(--vx-border)',
                color: settings.stunLeakGuard ? 'var(--vx-accent)' : 'var(--vx-text-secondary)',
              }}
            >
              Защита STUN IP: {settings.stunLeakGuard ? 'Вкл' : 'Выкл'}
            </button>
          </div>
        </div>

        {/* Honest technical note about browser sandbox vs native Rust VoIP */}
        <div
          className="p-4 rounded-2xl border flex flex-col sm:flex-row sm:items-center justify-between gap-4"
          style={{
            backgroundColor: 'var(--vx-bg-elevated)',
            borderColor: 'var(--vx-border)',
          }}
        >
          <div className="flex items-start gap-3">
            <AlertTriangle className="w-5 h-5 text-amber-500 shrink-0 mt-0.5" />
            <div className="text-xs leading-relaxed" style={{ color: 'var(--vx-text-secondary)' }}>
              <strong>Ограничение браузера для звонков и локальных VPN (127.0.0.1):</strong> облачный сервер принимает только публичные IP-адреса SOCKS5 для MTProto-чатов, а полноценная маршрутизация зашифрованных VoIP-звонков <span className="font-mono-tabular">tgcalls</span> через ваш локальный WireGuard/VLESS/Nekoray-прокси (<span className="font-mono-tabular">127.0.0.1:10808</span>) работает в нативном Rust-клиенте <span className="font-mono-tabular">velox-tg</span>.
            </div>
          </div>

          <button
            type="button"
            onClick={onOpenRustCore}
            className="px-3.5 py-2 rounded-xl text-xs font-semibold text-white flex items-center gap-1.5 whitespace-nowrap shrink-0"
            style={{ backgroundColor: 'var(--vx-accent)' }}
          >
            <Cpu className="w-4 h-4" />
            <span>Открыть Rust-клиент</span>
          </button>
        </div>

        {formError && (
          <div role="alert" className="p-3 rounded-xl text-xs bg-red-500/10 text-red-400 border border-red-500/20">
            {formError}
          </div>
        )}

        {actionMsg && (
          <div role="status" className="p-3 rounded-xl text-xs bg-emerald-500/10 text-emerald-400 border border-emerald-500/20">
            {actionMsg}
          </div>
        )}

        {/* Two Column Grid: Saved Proxies & Add Public SOCKS5 Form */}
        <div className="grid grid-cols-1 lg:grid-cols-12 gap-6 items-start">
          <div className="lg:col-span-7 space-y-3">
            <h2 className="font-display text-base font-semibold">
              Сохранённые прокси-узлы
            </h2>

            {proxies.length === 0 ? (
              <div
                className="p-6 rounded-2xl border text-center text-xs"
                style={{
                  backgroundColor: 'var(--vx-bg-surface)',
                  borderColor: 'var(--vx-border)',
                  color: 'var(--vx-text-muted)',
                }}
              >
                Добавьте публичный SOCKS5 прокси справа, чтобы проверить задержку TCP и подключить MTProto через него.
              </div>
            ) : (
              <div className="space-y-2.5">
                {proxies.map((node) => {
                  const isActive = node.id === activeProxyId;
                  return (
                    <div
                      key={node.id}
                      className="p-3.5 rounded-2xl border flex items-center justify-between gap-3 vx-transition"
                      style={{
                        backgroundColor: isActive ? 'var(--vx-accent-soft)' : 'var(--vx-bg-surface)',
                        borderColor: isActive ? 'var(--vx-accent)' : 'var(--vx-border)',
                      }}
                    >
                      <button
                        type="button"
                        onClick={() => handleActivateForMtproto(node)}
                        className="flex-1 min-w-0 text-left flex items-center gap-3"
                      >
                        <span
                          className="w-9 h-9 rounded-xl flex items-center justify-center shrink-0"
                          style={{
                            backgroundColor: isActive ? 'var(--vx-accent)' : 'var(--vx-bg-elevated)',
                            color: isActive ? '#FFFFFF' : 'var(--vx-text-secondary)',
                          }}
                        >
                          {isActive ? <ShieldCheck className="w-4 h-4" /> : <Lock className="w-4 h-4" />}
                        </span>
                        <div className="min-w-0">
                          <div className="text-sm font-semibold truncate">{node.label}</div>
                          <div
                            className="text-xs font-mono-tabular mt-0.5 flex flex-wrap items-center gap-x-1.5"
                            style={{ color: 'var(--vx-text-secondary)' }}
                          >
                            <span>{node.protocol}</span>
                            <span aria-hidden="true">·</span>
                            <span>{node.host}:{node.port}</span>
                            <span aria-hidden="true">·</span>
                            <span>{node.region}</span>
                          </div>
                        </div>
                      </button>

                      <div className="flex items-center gap-1.5 shrink-0">
                        <span className="font-mono-tabular text-xs px-2 py-1" style={{ color: 'var(--vx-text-primary)' }}>
                          {testingId === node.id
                            ? '...'
                            : node.pingMs > 0
                              ? `${node.pingMs} мс`
                              : '—'}
                        </span>
                        <button
                          type="button"
                          onClick={() => handlePing(node)}
                          aria-label={`Проверить пинг узла ${node.label}`}
                          title="Проверить реальный TCP пинг"
                          className="min-h-[38px] min-w-[38px] flex items-center justify-center rounded-xl hover:bg-black/10 dark:hover:bg-white/10"
                        >
                          <Activity className="w-4 h-4" />
                        </button>
                        <button
                          type="button"
                          onClick={() => onRemoveProxy(node.id)}
                          aria-label={`Удалить узел ${node.label}`}
                          title="Удалить"
                          className="min-h-[38px] min-w-[38px] flex items-center justify-center rounded-xl hover:bg-red-500/15 text-red-400"
                        >
                          <Trash2 className="w-4 h-4" />
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>

          <form
            onSubmit={handleAddSubmit}
            className="lg:col-span-5 p-4 md:p-5 rounded-2xl border space-y-3.5"
            style={{
              backgroundColor: 'var(--vx-bg-surface)',
              borderColor: 'var(--vx-border)',
            }}
          >
            <h2 className="font-display text-base font-semibold">
              Добавить внешний прокси
            </h2>

            <div className="space-y-1">
              <label htmlFor="proxy-label" className="block text-xs font-medium" style={{ color: 'var(--vx-text-secondary)' }}>
                Название узла
              </label>
              <input
                id="proxy-label"
                type="text"
                value={label}
                onChange={(e) => setLabel(e.target.value)}
                placeholder="Например: VPS Frankfurt SOCKS5"
                className="w-full h-10 px-3 rounded-xl text-sm border outline-none"
                style={{
                  backgroundColor: 'var(--vx-bg-elevated)',
                  borderColor: 'var(--vx-border)',
                  color: 'var(--vx-text-primary)',
                }}
              />
            </div>

            <div className="grid grid-cols-3 gap-2.5">
              <div className="col-span-2 space-y-1">
                <label htmlFor="proxy-host" className="block text-xs font-medium" style={{ color: 'var(--vx-text-secondary)' }}>
                  Публичный Хост / IP
                </label>
                <input
                  id="proxy-host"
                  type="text"
                  value={host}
                  onChange={(e) => setHost(e.target.value)}
                  placeholder="94.130.x.x"
                  className="w-full h-10 px-3 rounded-xl text-sm font-mono-tabular border outline-none"
                  style={{
                    backgroundColor: 'var(--vx-bg-elevated)',
                    borderColor: 'var(--vx-border)',
                    color: 'var(--vx-text-primary)',
                  }}
                />
              </div>

              <div className="space-y-1">
                <label htmlFor="proxy-port" className="block text-xs font-medium" style={{ color: 'var(--vx-text-secondary)' }}>
                  Порт
                </label>
                <input
                  id="proxy-port"
                  type="number"
                  value={port}
                  onChange={(e) => setPort(e.target.value)}
                  placeholder="1080"
                  className="w-full h-10 px-3 rounded-xl text-sm font-mono-tabular border outline-none"
                  style={{
                    backgroundColor: 'var(--vx-bg-elevated)',
                    borderColor: 'var(--vx-border)',
                    color: 'var(--vx-text-primary)',
                  }}
                />
              </div>
            </div>

            <div className="grid grid-cols-2 gap-2.5">
              <div className="space-y-1">
                <label htmlFor="proxy-proto" className="block text-xs font-medium" style={{ color: 'var(--vx-text-secondary)' }}>
                  Протокол
                </label>
                <select
                  id="proxy-proto"
                  value={protocol}
                  onChange={(e) => setProtocol(e.target.value as ProxyProtocol)}
                  className="w-full h-10 px-2.5 rounded-xl text-sm border outline-none"
                  style={{
                    backgroundColor: 'var(--vx-bg-elevated)',
                    borderColor: 'var(--vx-border)',
                    color: 'var(--vx-text-primary)',
                  }}
                >
                  <option value="SOCKS5">SOCKS5</option>
                  <option value="WireGuard-SOCKS">WireGuard-SOCKS</option>
                  <option value="VLESS-TCP">VLESS-TCP</option>
                  <option value="Shadowsocks">Shadowsocks</option>
                </select>
              </div>

              <div className="space-y-1">
                <label htmlFor="proxy-region" className="block text-xs font-medium" style={{ color: 'var(--vx-text-secondary)' }}>
                  Регион
                </label>
                <input
                  id="proxy-region"
                  type="text"
                  value={region}
                  onChange={(e) => setRegion(e.target.value)}
                  placeholder="Германия"
                  className="w-full h-10 px-3 rounded-xl text-sm border outline-none"
                  style={{
                    backgroundColor: 'var(--vx-bg-elevated)',
                    borderColor: 'var(--vx-border)',
                    color: 'var(--vx-text-primary)',
                  }}
                />
              </div>
            </div>

            <div className="grid grid-cols-2 gap-2.5">
              <div className="space-y-1">
                <label htmlFor="proxy-user" className="block text-xs font-medium" style={{ color: 'var(--vx-text-secondary)' }}>
                  Логин (опц.)
                </label>
                <input
                  id="proxy-user"
                  type="text"
                  value={username}
                  onChange={(e) => setUsername(e.target.value)}
                  className="w-full h-10 px-3 rounded-xl text-sm border outline-none"
                  style={{
                    backgroundColor: 'var(--vx-bg-elevated)',
                    borderColor: 'var(--vx-border)',
                    color: 'var(--vx-text-primary)',
                  }}
                />
              </div>
              <div className="space-y-1">
                <label htmlFor="proxy-pass" className="block text-xs font-medium" style={{ color: 'var(--vx-text-secondary)' }}>
                  Пароль (опц.)
                </label>
                <input
                  id="proxy-pass"
                  type="password"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  className="w-full h-10 px-3 rounded-xl text-sm border outline-none"
                  style={{
                    backgroundColor: 'var(--vx-bg-elevated)',
                    borderColor: 'var(--vx-border)',
                    color: 'var(--vx-text-primary)',
                  }}
                />
              </div>
            </div>

            <label className="flex items-center gap-2.5 pt-1 cursor-pointer select-none">
              <input
                type="checkbox"
                checked={supportsUdp}
                onChange={(e) => setSupportsUdp(e.target.checked)}
                className="w-4 h-4 rounded"
              />
              <span className="text-xs" style={{ color: 'var(--vx-text-secondary)' }}>
                Узел поддерживает SOCKS5 UDP Associate
              </span>
            </label>

            <button
              type="submit"
              disabled={applyingServer}
              className="w-full h-11 rounded-xl text-sm font-semibold text-white flex items-center justify-center gap-2 vx-transition hover:opacity-95"
              style={{ backgroundColor: 'var(--vx-accent)' }}
            >
              <Plus className="w-4 h-4" />
              <span>{applyingServer ? 'Подключение...' : 'Добавить и применить'}</span>
            </button>
          </form>
        </div>
      </div>
    </div>
  );
};
