#![cfg_attr(not(feature = "std"), no_std)]

pub mod cache_arena;
pub mod mtproto_zero_copy;
pub mod simd_asm_media;
pub mod vpn_proxy_call_router;

pub use cache_arena::SlabRingArena;
pub use mtproto_zero_copy::{MtProtoFramer, PacketHeader};
pub use simd_asm_media::{AdaptiveMediaPipeline, MediaChunkPlan};
pub use vpn_proxy_call_router::{CallTunnelRouter, ProxyEndpoint, ProxyProtocol, TunnelMode};
