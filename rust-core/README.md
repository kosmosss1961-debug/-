# VeloX Native Rust Telegram Client (`velox-tg`)

Реальный нативный MTProto 2.0 клиент Telegram на Rust (`grammers-client`) со вставками машинного кода (`core::arch::asm!` AVX2 / ARM64 NEON) и поддержкой локальных SOCKS5/WireGuard прокси-туннелей.

## Сборка на вашем ПК или Android (Termux / NDK)

```bash
cd rust-core
export TG_API_ID=123456
export TG_API_HASH=your_api_hash_from_my_telegram_org
# Опционально: прокси-туннель внешнего VPN (например WireGuard-SOCKS / v2ray / Nekoray)
export TG_SOCKS5_PROXY="socks5://127.0.0.1:10808"

cargo run --release --bin velox-tg
```
