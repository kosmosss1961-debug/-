//! Deterministic fixed-budget slab arena for low-RAM and mobile devices.
//! Prevents heap fragmentation and eliminates frame-time GC spikes during fast chat scrolling.

pub struct SlabRingArena<const SLABS: usize, const SLAB_SIZE: usize> {
    pool: [[u8; SLAB_SIZE]; SLABS],
    cursor: usize,
    active_count: usize,
}

impl<const SLABS: usize, const SLAB_SIZE: usize> SlabRingArena<SLABS, SLAB_SIZE> {
    pub const fn new() -> Self {
        Self {
            pool: [[0u8; SLAB_SIZE]; SLABS],
            cursor: 0,
            active_count: 0,
        }
    }

    #[inline(always)]
    pub fn alloc_next_slab(&mut self) -> &mut [u8; SLAB_SIZE] {
        let idx = self.cursor;
        self.cursor = (self.cursor + 1) % SLABS;
        if self.active_count < SLABS {
            self.active_count += 1;
        }
        &mut self.pool[idx]
    }

    pub const fn total_budget_bytes(&self) -> usize {
        SLABS * SLAB_SIZE
    }

    pub const fn used_slabs(&self) -> usize {
        self.active_count
    }
}
