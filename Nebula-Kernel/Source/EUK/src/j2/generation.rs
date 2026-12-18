#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotGeneration {
    pub(super) current: u32,
    pub(super) retired: bool,
}
impl SlotGeneration {
    pub const fn new() -> Self {
        Self {
            current: 1,
            retired: false,
        }
    }
    pub const fn current(self) -> u32 {
        self.current
    }
    pub const fn retired(self) -> bool {
        self.retired
    }
    pub fn matches(self, g: u32) -> bool {
        !self.retired && self.current == g
    }
    pub fn advance(&mut self) -> bool {
        match self.current.checked_add(1) {
            Some(n) => {
                self.current = n;
                true
            }
            None => {
                self.retired = true;
                false
            }
        }
    }
}
