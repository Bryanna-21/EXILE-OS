use crate::k2::{
    error::K2Error,
    runqueue::{Entry, RunQueue},
};

pub struct Scheduler<const N: usize> {
    queue: RunQueue<N>,
    current: Option<u32>,
    generation: u64,
}

impl<const N: usize> Scheduler<N> {
    pub const fn new() -> Self {
        Self { queue: RunQueue::new(), current: None, generation: 0 }
    }

    pub fn enqueue(&mut self, id: u32, priority: u8) -> Result<(), K2Error> {
        if id == 0 {
            return Err(K2Error::InvalidRange);
        }
        self.queue.push(Entry { id, priority })
    }

    pub fn schedule(&mut self) -> Result<Option<u32>, K2Error> {
        self.current = self.queue.pop().map(|entry| entry.id);
        self.generation = self.generation.checked_add(1).ok_or(K2Error::GenerationExhausted)?;
        Ok(self.current)
    }

    pub fn current(&self) -> Option<u32> {
        self.current
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn yield_current(&mut self, priority: u8) -> Result<(), K2Error> {
        let id = self.current.take().ok_or(K2Error::InvalidState)?;
        self.enqueue(id, priority)
    }
}
