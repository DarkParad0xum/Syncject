#[derive(Clone, Copy)]
pub struct Hash64(pub u64);

impl Hash64 {
    #[inline(always)]
    pub fn new_fnv() -> Self {
        Hash64(0xcbf29ce484222325) // FNV offset basis
    }

    #[inline(always)]
    pub fn hash_wrap(&mut self, v: u32) {
        self.hash(v);
        self.fnv_wrap();
    }

    #[inline(always)]
    pub fn hash(&mut self, v: u32) {
        // Gedreht: vertauschte Werte (x und y) ergeben einen anderen Hash
        self.0 = self.0.rotate_left(11) ^ hash32(v) as u64;
    }

    #[inline(always)]
    pub fn fnv_wrap(&mut self) {
        self.0 = self.0.wrapping_mul(0x100000001b3); // FNV prime
    }

    pub fn finalize(&self) -> u64 {
        self.0
    }
}

#[inline(always)]
fn hash32(x: u32) -> u32 {
    // from https://nullprogram.com/blog/2018/07/31/
    let mut x = x ^ (x >> 16);
    x = x.overflowing_mul(0x7feb352d).0;
    x = x ^ (x >> 15);
    x = x.overflowing_mul(0x846ca68b).0;
    x = x ^ (x >> 16);
    x
}
