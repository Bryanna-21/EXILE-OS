#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Generation {
    current: u32,
    retired: bool,
}
impl Generation {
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
    pub const fn matches(self, value: u32) -> bool {
        !self.retired && self.current == value
    }
    pub fn advance(&mut self) -> bool {
        match self.current.checked_add(1) {
            Some(next) => {
                self.current = next;
                true
            }
            None => {
                self.retired = true;
                false
            }
        }
    }
}
