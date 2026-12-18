#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Generation(u32);
impl Generation {
    pub const FIRST: Self = Self(1);
    pub const fn get(self) -> u32 {
        self.0
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterruptId {
    slot: u16,
    generation: Generation,
}
impl InterruptId {
    pub const fn new(slot: u16, generation: Generation) -> Self {
        Self { slot, generation }
    }
    pub const fn slot(self) -> u16 {
        self.slot
    }
    pub const fn generation(self) -> Generation {
        self.generation
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotGeneration {
    current: Generation,
    retired: bool,
}
impl SlotGeneration {
    pub const fn new() -> Self {
        Self {
            current: Generation::FIRST,
            retired: false,
        }
    }
    pub const fn current(self) -> Generation {
        self.current
    }
    pub const fn is_retired(self) -> bool {
        self.retired
    }
    pub fn matches(self, generation: Generation) -> bool {
        !self.retired && self.current == generation
    }
    /// Never wrap: a slot at u32::MAX is permanently retired.
    pub fn advance(&mut self) -> bool {
        match self.current.0.checked_add(1) {
            Some(next) => {
                self.current = Generation(next);
                true
            }
            None => {
                self.retired = true;
                false
            }
        }
    }
}
