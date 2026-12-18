#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Generation(u32);
impl Generation {
    pub const FIRST: Self = Self(1);
    pub const fn from_raw(value: u32) -> Option<Self> {
        if value == 0 { None } else { Some(Self(value)) }
    }
    pub const fn get(self) -> u32 {
        self.0
    }
    pub fn advance(&mut self) -> bool {
        match self.0.checked_add(1) {
            Some(v) => {
                self.0 = v;
                true
            }
            None => false,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub generation: Generation,
    pub retired: bool,
}
impl Slot {
    pub const fn new() -> Self {
        Self {
            generation: Generation::FIRST,
            retired: false,
        }
    }
    pub fn retire(&mut self) {
        if !self.generation.advance() {
            self.retired = true;
        }
    }
}
