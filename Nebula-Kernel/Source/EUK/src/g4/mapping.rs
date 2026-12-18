use crate::{address_space::{AddressSpace,MAX_REGIONS,PAGE},elf::{STACK_BASE,STACK_TOP},g4::{error::Error,load_plan::LoadPlan,rollback::RollbackLedger}};
pub fn preflight(space:&AddressSpace,p:&LoadPlan)->Result<RollbackLedger,Error>{
 let j=RollbackLedger::from_plan(p)?;
 if space.region_count().checked_add(j.len()).ok_or(Error::MappingCapacity)?>MAX_REGIONS{return Err(Error::MappingCapacity)}
 for s in p.segments.iter().flatten(){if space.regions().any(|r|s.mapped.start<r.end&&r.start<s.mapped.end){return Err(Error::ExistingMappingConflict)}}
 let stack_end=STACK_BASE.checked_add(crate::elf::STACK_PAGES.checked_mul(PAGE).ok_or(Error::AddressOverflow)?).ok_or(Error::AddressOverflow)?;
 if space.regions().any(|r|STACK_BASE<r.end&&r.start<stack_end)||STACK_TOP<=STACK_BASE{return Err(Error::ExistingMappingConflict)}
 Ok(j)
}
