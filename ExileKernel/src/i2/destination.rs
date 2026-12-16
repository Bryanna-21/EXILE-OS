use super::{
    affinity::Affinity,
    error::{I2Error, Result},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cpu {
    pub logical: u8,
    pub apic_id: u32,
    pub online: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Destination {
    pub cpu: u8,
    pub apic_id: u32,
}
pub struct CpuMap {
    cpus: [Option<Cpu>; 64],
    count: usize,
}
impl CpuMap {
    pub const fn new() -> Self {
        Self {
            cpus: [None; 64],
            count: 0,
        }
    }
    pub fn insert(&mut self, cpu: Cpu) -> Result<()> {
        if cpu.logical >= 64 || self.cpus[cpu.logical as usize].is_some() || self.count == 64 {
            return Err(I2Error::InvalidCpu);
        }
        self.cpus[cpu.logical as usize] = Some(cpu);
        self.count += 1;
        Ok(())
    }
    pub fn set_online(&mut self, logical: u8, online: bool) -> Result<()> {
        let cpu = self.cpus.get_mut(logical as usize).ok_or(I2Error::InvalidCpu)?;
        let cpu = cpu.as_mut().ok_or(I2Error::InvalidCpu)?;
        cpu.online = online;
        Ok(())
    }
    pub fn select(&self, a: Affinity) -> Result<Destination> {
        for (i, c) in self.cpus.iter().enumerate() {
            if let Some(c) = c {
                if c.online && a.contains(i as u8) {
                    return Ok(Destination {
                        cpu: i as u8,
                        apic_id: c.apic_id,
                    });
                }
            }
        }
        Err(I2Error::NoCpuAvailable)
    }
    pub fn online_mask(&self) -> u64 {
        self.cpus.iter().enumerate().fold(0, |m, (i, c)| {
            m | if c.map(|x| x.online).unwrap_or(false) {
                1u64 << i
            } else {
                0
            }
        })
    }
}
impl Default for CpuMap {
    fn default() -> Self {
        Self::new()
    }
}
