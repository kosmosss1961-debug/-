//! Real native Rust Telegram MTProto 2.0 client binary (`velox-tg`)
//! Connects directly to Telegram production Data Centers with optional external
//! SOCKS5 / WireGuard-SOCKS proxy routing, instant SIMD media prefetching,
//! and local session persistence.

use std::env;
use std::io::{self, Write};
use std::net::SocketAddr;

use anyhow::{Context, Result};
use grammers_client::{Client, Config, InitParams, SignInError};
use grammers_session::Session;

use velox_tg_core::simd_asm_media::{AdaptiveMediaPipeline, MediaKind};
use velox_tg_core::vpn_proxy_call_router::{CallTunnelRouter, ProxyEndpoint, ProxyProtocol};

fn prompt(label: &str) -> Result<String> {
    print!("{label}");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

#[tokio::main]
async fn main() -> Result<()> {
    let api_id: i32 = env::var("TG_API_ID")
        .context("Set TG_API_ID from https://my.telegram.org/apps")?
        .parse()
        .context("TG_API_ID must be a valid integer")?;
    let api_hash = env::var("TG_API_HASH")
        .context("Set TG_API_HASH from https://my.telegram.org/apps")?;

    let proxy_url = env::var("TG_SOCKS5_PROXY").ok();
    let session_file = "velox_tg.session";

    let params = InitParams {
        proxy_url: proxy_url.clone(),
        ..Default::default()
    };

    let client = Client::connect(Config {
        session: Session::load_file_or_create(session_file)?,
        api_id,
        api_hash: api_hash.clone(),
        params,
    })
    .await?;

    if !client.is_authorized().await? {
        let phone = prompt("Phone number (+7...): ")?;
        let token = client.request_login_code(&phone).await?;
        let code = prompt("Telegram verification code: ")?;
        match client.sign_in(&token, &code).await {
            Err(SignInError::PasswordRequired(password_token)) => {
                let password = prompt("2FA cloud password: ")?;
                client
                    .check_password(password_token, password.trim())
                    .await?;
            }
            Err(err) => return Err(err.into()),
            Ok(_) => {}
        }
        client.session().save_to_file(session_file)?;
    }

    let me = client.get_me().await?;
    println!(
        "Connected to Telegram as {} (@{})",
        me.full_name(),
        me.username().unwrap_or("no_username")
    );

    // Initialize SIMD/ASM media prefetch planner
    let pipeline = AdaptiveMediaPipeline::new(true, 94);
    let plan = pipeline.plan_for_bandwidth(12.0, MediaKind::VideoStream);
    println!(
        "SIMD media pipeline ready: {}x DC streams, {} KB preview slice",
        plan.parallel_dc_streams, plan.preview_header_kb
    );

    // Example external VPN/Proxy call tunnel setup if TG_SOCKS5_PROXY is set
    if let Some(proxy_str) = proxy_url {
        let clean = proxy_str.trim_start_matches("socks5://");
        if let Some((host, port_str)) = clean.split_once(':') {
            if let Ok(port) = port_str.parse::<u16>() {
                let router = CallTunnelRouter {
                    endpoint: ProxyEndpoint {
                        label: "Local VPN/SOCKS5".to_string(),
                        host: host.to_string(),
                        port,
                        protocol: ProxyProtocol::WireGuardSocks,
                        supports_udp: true,
                        username: None,
                        password: None,
                    },
                    block_direct_stun_leak: true,
                    force_udp_over_tcp: true,
                };
                println!(
                    "VoIP tunnel mode configured: {:?} -> {}:{}",
                    router.select_tunnel_mode(),
                    host,
                    port
                );
                let _reflector: SocketAddr = "149.154.167.50:1400".parse()?;
            }
        }
    }

    let mut dialogs = client.iter_dialogs();
    let mut count = 0;
    while let Some(dialog) = dialogs.next().await? {
        println!("[{}] {}", dialog.chat().id(), dialog.chat().name());
        count += 1;
        if count >= 20 {
            break;
        }
    }

    Ok(())
}
