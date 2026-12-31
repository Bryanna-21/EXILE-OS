//! Strict, allocation-free parser for native Nebula service manifests.
#![allow(dead_code)]

pub const MAX_NAME: usize = 32;
pub const MAX_PATH: usize = 128;
pub const MAX_DEPENDENCIES: usize = 4;
pub const MAX_CONFIG_BYTES: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restart {
    Never,
    OnFailure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub name: [u8; MAX_NAME],
    pub name_len: usize,
    pub executable: [u8; MAX_PATH],
    pub executable_len: usize,
    pub dependencies: [[u8; MAX_NAME]; MAX_DEPENDENCIES],
    pub dependency_lengths: [usize; MAX_DEPENDENCIES],
    pub dependency_count: usize,
    pub restart: Restart,
    pub max_restarts: u8,
    pub initial_backoff: u64,
    pub max_backoff: u64,
    pub health_timeout_ticks: u64,
    pub shutdown_timeout_ticks: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Empty, TooLarge, InvalidLine, DuplicateField, UnknownField, MissingField,
    InvalidName, InvalidPath, InvalidValue, TooManyDependencies, DuplicateDependency,
}

impl Manifest {
    pub fn parse(input: &[u8]) -> Result<Self, Error> {
        if input.is_empty() { return Err(Error::Empty); }
        if input.len() > MAX_CONFIG_BYTES { return Err(Error::TooLarge); }
        if input.contains(&0) { return Err(Error::InvalidLine); }

        let mut out = Self {
            name: [0; MAX_NAME], name_len: 0,
            executable: [0; MAX_PATH], executable_len: 0,
            dependencies: [[0; MAX_NAME]; MAX_DEPENDENCIES],
            dependency_lengths: [0; MAX_DEPENDENCIES], dependency_count: 0,
            restart: Restart::OnFailure, max_restarts: 0,
            initial_backoff: 1, max_backoff: 8,
            health_timeout_ticks: 20, shutdown_timeout_ticks: 5,
        };
        let mut seen = 0u16;
        for raw in input.split(|b| *b == b'\n') {
            let line = trim(raw);
            if line.is_empty() || line[0] == b'#' { continue; }
            let Some(eq) = line.iter().position(|b| *b == b'=') else { return Err(Error::InvalidLine); };
            let key = trim(&line[..eq]);
            let value = trim(&line[eq + 1..]);
            let (bit, field) = match key {
                b"name" => (1, 0), b"executable" => (2, 1), b"dependencies" => (4, 2),
                b"restart" => (8, 3), b"max_restarts" => (16, 4),
                b"initial_backoff" => (32, 5), b"max_backoff" => (64, 6),
                b"health_timeout_ticks" => (128, 7), b"shutdown_timeout_ticks" => (256, 8),
                _ => return Err(Error::UnknownField),
            };
            if seen & bit != 0 { return Err(Error::DuplicateField); }
            seen |= bit;
            match field {
                0 => {
                    if value.is_empty() || value.len() > MAX_NAME || !value.iter().all(|b|
                        b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.'|b'_'|b'-')) {
                        return Err(Error::InvalidName);
                    }
                    out.name[..value.len()].copy_from_slice(value); out.name_len = value.len();
                }
                1 => {
                    if value.len() < 2 || value.len() > MAX_PATH || value[0] != b'/' ||
                        value.contains(&0) || value.windows(2).any(|w| w == b"..") {
                        return Err(Error::InvalidPath);
                    }
                    out.executable[..value.len()].copy_from_slice(value); out.executable_len = value.len();
                }
                2 => {
                    if !value.is_empty() {
                        for dep in value.split(|b| *b == b',') {
                            let dep = trim(dep);
                            if dep.is_empty() || dep.len() > MAX_NAME ||
                                !dep.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.'|b'_'|b'-')) {
                                return Err(Error::InvalidName);
                            }
                            if out.dependency_count == MAX_DEPENDENCIES { return Err(Error::TooManyDependencies); }
                            let slot = out.dependency_count;
                            if out.dependencies[..slot].iter().zip(out.dependency_lengths[..slot].iter())
                                .any(|(old, len)| *len == dep.len() && &old[..*len] == dep) {
                                return Err(Error::DuplicateDependency);
                            }
                            out.dependencies[slot][..dep.len()].copy_from_slice(dep);
                            out.dependency_lengths[slot] = dep.len();
                            out.dependency_count += 1;
                        }
                    }
                }
                3 => out.restart = match value { b"never" => Restart::Never, b"on-failure" => Restart::OnFailure, _ => return Err(Error::InvalidValue) },
                4 => out.max_restarts = parse_u8(value)?,
                5 => out.initial_backoff = parse_u64(value)?,
                6 => out.max_backoff = parse_u64(value)?,
                7 => out.health_timeout_ticks = parse_u64(value)?,
                8 => out.shutdown_timeout_ticks = parse_u64(value)?,
                _ => return Err(Error::UnknownField),
            }
        }
        if seen & 3 != 3 { return Err(Error::MissingField); }
        if out.health_timeout_ticks == 0 || out.shutdown_timeout_ticks == 0 ||
            out.initial_backoff == 0 || out.max_backoff < out.initial_backoff {
            return Err(Error::InvalidValue);
        }
        Ok(out)
    }
}

fn trim(mut bytes: &[u8]) -> &[u8] {
    while bytes.first().is_some_and(u8::is_ascii_whitespace) { bytes = &bytes[1..]; }
    while bytes.last().is_some_and(u8::is_ascii_whitespace) { bytes = &bytes[..bytes.len()-1]; }
    bytes
}
fn parse_u64(bytes: &[u8]) -> Result<u64, Error> {
    if bytes.is_empty() { return Err(Error::InvalidValue); }
    let mut value = 0u64;
    for byte in bytes {
        if !byte.is_ascii_digit() { return Err(Error::InvalidValue); }
        value = value.checked_mul(10).and_then(|v| v.checked_add((byte-b'0') as u64)).ok_or(Error::InvalidValue)?;
    }
    Ok(value)
}
fn parse_u8(bytes: &[u8]) -> Result<u8, Error> {
    u8::try_from(parse_u64(bytes)?).map_err(|_| Error::InvalidValue)
}

#[cfg(test)]
mod tests {
    use super::*;
    const GOOD: &[u8] = b"name=web\nexecutable=/bin/WEB.ELF\ndependencies=network,storage\nrestart=on-failure\nmax_restarts=3\ninitial_backoff=2\nmax_backoff=16\nhealth_timeout_ticks=30\nshutdown_timeout_ticks=5\n";
    #[test] fn parses_full_manifest() {
        let m = Manifest::parse(GOOD).unwrap();
        assert_eq!(&m.name[..m.name_len], b"web");
        assert_eq!(&m.executable[..m.executable_len], b"/bin/WEB.ELF");
        assert_eq!(m.dependency_count, 2);
        assert_eq!(m.max_restarts, 3);
        assert_eq!(m.max_backoff, 16);
    }
    #[test] fn rejects_duplicate_and_unknown_fields() {
        assert_eq!(Manifest::parse(b"name=x\nname=y\nexecutable=/bin/X"), Err(Error::DuplicateField));
        assert_eq!(Manifest::parse(b"name=x\nexecutable=/bin/X\nwat=1"), Err(Error::UnknownField));
    }
    #[test] fn rejects_traversal_and_bad_numbers() {
        assert_eq!(Manifest::parse(b"name=x\nexecutable=/bin/../X"), Err(Error::InvalidPath));
        assert_eq!(Manifest::parse(b"name=x\nexecutable=/bin/X\nmax_restarts=999"), Err(Error::InvalidValue));
    }
}
