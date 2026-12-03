use crate::{address_space, elf, process};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Truncated, BadMagic, UnsupportedClass, UnsupportedEndian, UnsupportedIdentVersion,
    UnsupportedAbi, UnsupportedType, UnsupportedMachine, BadHeaderSize, BadProgramHeaderSize,
    TooManyProgramHeaders, ProgramHeaderTableOutOfBounds, BadProgramHeader,
    UnsupportedProgramHeader, NoLoadSegments, TooManyLoadSegments, FileRange,
    FileSizeExceedsMemorySize, BadAlignment, Congruence, AddressOverflow,
    AddressOutOfRange, SegmentOverlap, InvalidFlags, WritableExecutable,
    ExecutableStack, InvalidEntry, InvalidTls, MappingCapacity,
    ExistingMappingConflict, PopulationRange, RollbackFailed, UpstreamElf(elf::Error),
    AddressSpace(address_space::Error), Process(process::Error),
}
impl From<elf::Error> for Error { fn from(v: elf::Error) -> Self { Self::UpstreamElf(v) } }
impl From<address_space::Error> for Error { fn from(v: address_space::Error) -> Self { Self::AddressSpace(v) } }
impl From<process::Error> for Error { fn from(v: process::Error) -> Self { Self::Process(v) } }
