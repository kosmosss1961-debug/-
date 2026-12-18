//! Zero-copy MTProto 2.0 packet framer using fixed-size ring buffers.

#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub struct PacketHeader {
    pub auth_key_id: u64,
    pub msg_key: [u8; 16],
    pub payload_len: u32,
}

pub struct MtProtoFramer<const CAP: usize> {
    ring: [u8; CAP],
    head: usize,
    tail: usize,
}

impl<const CAP: usize> MtProtoFramer<CAP> {
    pub const fn new() -> Self {
        Self {
            ring: [0u8; CAP],
            head: 0,
            tail: 0,
        }
    }

    #[inline(always)]
    pub fn available(&self) -> usize {
        self.tail.wrapping_sub(self.head)
    }

    pub fn push_slice(&mut self, data: &[u8]) -> Result<(), &'static str> {
        if data.len() > CAP - self.available() {
            return Err("ring buffer overflow");
        }
        for &b in data {
            let idx = self.tail % CAP;
            self.ring[idx] = b;
            self.tail = self.tail.wrapping_add(1);
        }
        Ok(())
    }

    pub fn read_header_zero_alloc(&self) -> Option<PacketHeader> {
        if self.available() < core::mem::size_of::<PacketHeader>() {
            return None;
        }
        let mut raw = [0u8; 28];
        for (i, slot) in raw.iter_mut().enumerate() {
            *slot = self.ring[(self.head + i) % CAP];
        }
        let auth_key_id = u64::from_le_bytes(raw[0..8].try_into().ok()?);
        let msg_key: [u8; 16] = raw[8..24].try_into().ok()?;
        let payload_len = u32::from_le_bytes(raw[24..28].try_into().ok()?);
        Some(PacketHeader {
            auth_key_id,
            msg_key,
            payload_len,
        })
    }
}
