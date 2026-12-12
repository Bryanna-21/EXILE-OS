use crate::k2::error::K2Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    pub id: u32,
    pub priority: u8,
}

pub struct RunQueue<const N: usize> {
    items: [Option<Entry>; N],
    len: usize,
}

impl<const N: usize> RunQueue<N> {
    pub const fn new() -> Self {
        Self { items: [None; N], len: 0 }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn push(&mut self, entry: Entry) -> Result<(), K2Error> {
        if self.len == N {
            return Err(K2Error::QueueFull);
        }
        if self.items[..self.len].iter().flatten().any(|item| item.id == entry.id) {
            return Err(K2Error::Duplicate);
        }
        let mut index = self.len;
        while index > 0 && self.items[index - 1].unwrap().priority < entry.priority {
            self.items[index] = self.items[index - 1];
            index -= 1;
        }
        self.items[index] = Some(entry);
        self.len += 1;
        Ok(())
    }

    pub fn pop(&mut self) -> Option<Entry> {
        if self.len == 0 {
            return None;
        }
        let result = self.items[0].take();
        for index in 1..self.len {
            self.items[index - 1] = self.items[index].take();
        }
        self.len -= 1;
        result
    }
}
