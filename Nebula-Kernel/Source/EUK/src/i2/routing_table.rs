use super::{
    error::{I2Error, Result},
    route::{RouteHandle, RouteRecord, RouteState},
};
pub struct RoutingTable<const N: usize> {
    slots: [Option<RouteRecord>; N],
    generations: [u32; N],
}
impl<const N: usize> RoutingTable<N> {
    pub const fn new() -> Self {
        Self {
            slots: [None; N],
            generations: [0; N],
        }
    }
    pub fn insert(&mut self, r: RouteRecord) -> Result<RouteHandle> {
        let i = self
            .slots
            .iter()
            .position(Option::is_none)
            .ok_or(I2Error::RouteCapacity)?;
        let g = self.generations[i]
            .checked_add(1)
            .filter(|x| *x != 0)
            .ok_or(I2Error::GenerationExhausted)?;
        self.generations[i] = g;
        self.slots[i] = Some(r);
        Ok(RouteHandle {
            slot: i as u16,
            generation: g,
        })
    }
    pub fn get(&self, h: RouteHandle) -> Result<&RouteRecord> {
        let i = h.slot as usize;
        if i >= N || self.generations[i] != h.generation {
            return Err(I2Error::StaleRoute);
        }
        self.slots[i].as_ref().ok_or(I2Error::RouteNotFound)
    }
    pub fn remove(&mut self, h: RouteHandle) -> Result<RouteRecord> {
        let i = h.slot as usize;
        if i >= N || self.generations[i] != h.generation {
            return Err(I2Error::StaleRoute);
        }
        let r = self.slots[i].as_ref().ok_or(I2Error::RouteNotFound)?;
        if r.state() == RouteState::Active {
            return Err(I2Error::RouteBusy);
        }
        let next_generation = self.generations[i]
            .checked_add(1)
            .filter(|generation| *generation != 0)
            .ok_or(I2Error::GenerationExhausted)?;
        let removed = self.slots[i].take().ok_or(I2Error::RouteNotFound)?;
        self.generations[i] = next_generation;
        Ok(removed)
    }
    pub fn len(&self) -> usize {
        self.slots.iter().filter(|x| x.is_some()).count()
    }
}
impl<const N: usize> Default for RoutingTable<N> {
    fn default() -> Self {
        Self::new()
    }
}
