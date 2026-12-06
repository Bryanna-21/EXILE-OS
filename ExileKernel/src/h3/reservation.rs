use super::error::H3Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalReservation { pub start: u64, pub pages: u64 }
impl PhysicalReservation {
    pub fn end(self) -> Result<u64, H3Error> {
        self.start.checked_add(self.pages.checked_mul(4096).ok_or(H3Error::ArithmeticOverflow)?)
            .ok_or(H3Error::ArithmeticOverflow)
    }
    pub fn overlaps(self, start: u64, pages: u64) -> Result<bool, H3Error> {
        let end = start.checked_add(pages.checked_mul(4096).ok_or(H3Error::ArithmeticOverflow)?)
            .ok_or(H3Error::ArithmeticOverflow)?;
        Ok(start < self.end()? && self.start < end)
    }
}
pub struct ReservationBook<const N: usize> { entries: [Option<PhysicalReservation>; N] }
impl<const N: usize> ReservationBook<N> {
    pub fn new() -> Self { Self { entries: [None; N] } }
    pub fn reserve(&mut self, range: PhysicalReservation) -> Result<usize, H3Error> {
        if range.pages == 0 || range.start % 4096 != 0 { return Err(H3Error::ArithmeticOverflow); }
        let _ = range.end()?;
        for old in self.entries.iter().flatten() {
            if old.overlaps(range.start, range.pages)? { return Err(H3Error::Reserved); }
        }
        let slot = self.entries.iter().position(Option::is_none).ok_or(H3Error::Capacity)?;
        self.entries[slot] = Some(range);
        Ok(slot)
    }
    pub fn release(&mut self, slot: usize) -> Result<(), H3Error> {
        let entry = self.entries.get_mut(slot).ok_or(H3Error::InvalidId)?;
        if entry.take().is_none() { return Err(H3Error::InvalidId); }
        Ok(())
    }
    pub fn overlaps(&self, start: u64, pages: u64) -> Result<bool, H3Error> {
        for range in self.entries.iter().flatten() {
            if range.overlaps(start, pages)? { return Ok(true); }
        }
        Ok(false)
    }
    pub fn len(&self) -> usize { self.entries.iter().flatten().count() }
}
impl<const N: usize> Default for ReservationBook<N> { fn default() -> Self { Self::new() } }
