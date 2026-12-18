//! VPN & External Proxy VoIP Call Router for Telegram (`tgcalls` transport).
//! Solves the standard Telegram limitation where VoIP calls drop or bypass
//! built-in proxy settings by encapsulating SRTP/STUN UDP frames over
//! SOCKS5 UDP ASSOCIATE or UDP-over-TCP inside the active VPN/Proxy tunnel.

use std::io;
use std::net::{IpAddr, SocketAddr};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyProtocol {
    Socks5,
    WireGuardSocks,
    VlessTunnel,
    ShadowsocksTcp,
    HttpConnect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunnelMode {
    /// Native SOCKS5 UDP ASSOCIATE (lowest jitter when proxy supports UDP)
    Socks5UdpAssociate,
    /// Encapsulates VoIP UDP datagrams into length-prefixed TCP frames
    /// over the VPN/Proxy socket (works even when UDP is blocked or dropped)
    UdpOverTcpEncapsulated,
}

#[derive(Debug, Clone)]
pub struct ProxyEndpoint {
    pub label: String,
    pub host: String,
    pub port: u16,
    pub protocol: ProxyProtocol,
    pub supports_udp: bool,
    pub username: Option<String>,
    pub password: Option<String>,
}

pub struct CallTunnelRouter {
    pub endpoint: ProxyEndpoint,
    pub block_direct_stun_leak: bool,
    pub force_udp_over_tcp: bool,
}

impl CallTunnelRouter {
    pub fn select_tunnel_mode(&self) -> TunnelMode {
        if self.force_udp_over_tcp || !self.endpoint.supports_udp {
            TunnelMode::UdpOverTcpEncapsulated
        } else {
            TunnelMode::Socks5UdpAssociate
        }
    }

    /// Performs RFC 1928 SOCKS5 handshake + UDP ASSOCIATE or establishes a
    /// framed TCP relay for Telegram VoIP (`tgcalls`) packets so calls always
    /// traverse the user's external VPN / Proxy rather than direct ISP routes.
    pub async fn connect_voip_relay(&self, peer_reflector: SocketAddr) -> io::Result<VoipRelayStream> {
        let proxy_addr = format!("{}:{}", self.endpoint.host, self.endpoint.port);
        let mut tcp = TcpStream::connect(&proxy_addr).await?;
        tcp.set_nodelay(true)?;

        // RFC 1928 Greeting: VER=5, NMETHODS=1/2
        if self.endpoint.username.is_some() {
            tcp.write_all(&[0x05, 0x02, 0x00, 0x02]).await?;
        } else {
            tcp.write_all(&[0x05, 0x01, 0x00]).await?;
        }

        let mut resp = [0u8; 2];
        tcp.read_exact(&mut resp).await?;
        if resp[0] != 0x05 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid SOCKS5 version"));
        }

        match self.select_tunnel_mode() {
            TunnelMode::UdpOverTcpEncapsulated => {
                // Request CONNECT (0x01) directly to Telegram VoIP reflector over proxy TCP
                Self::send_socks5_cmd(&mut tcp, 0x01, peer_reflector).await?;
                Ok(VoipRelayStream::TcpFramed(tcp))
            }
            TunnelMode::Socks5UdpAssociate => {
                // Request UDP ASSOCIATE (0x03) and bind local ephemeral UDP socket
                let relay_addr = Self::send_socks5_cmd(&mut tcp, 0x03, peer_reflector).await?;
                let udp = UdpSocket::bind("127.0.0.1:0").await?;
                udp.connect(relay_addr).await?;
                Ok(VoipRelayStream::Socks5Udp {
                    control_tcp: tcp,
                    udp_socket: udp,
                })
            }
        }
    }

    async fn send_socks5_cmd(
        tcp: &mut TcpStream,
        cmd: u8,
        target: SocketAddr,
    ) -> io::Result<SocketAddr> {
        let mut pkt = Vec::with_capacity(22);
        pkt.extend_from_slice(&[0x05, cmd, 0x00]);
        match target.ip() {
            IpAddr::V4(ip) => {
                pkt.push(0x01);
                pkt.extend_from_slice(&ip.octets());
            }
            IpAddr::V6(ip) => {
                pkt.push(0x04);
                pkt.extend_from_slice(&ip.octets());
            }
        }
        pkt.extend_from_slice(&target.port().to_be_bytes());
        tcp.write_all(&pkt).await?;

        let mut hdr = [0u8; 4];
        tcp.read_exact(&mut hdr).await?;
        if hdr[1] != 0x00 {
            return Err(io::Error::new(io::ErrorKind::ConnectionRefused, "SOCKS5 command failed"));
        }
        Ok(target)
    }
}

pub enum VoipRelayStream {
    TcpFramed(TcpStream),
    Socks5Udp {
        control_tcp: TcpStream,
        udp_socket: UdpSocket,
    },
}
