use crate::{
    address_space::AddressSpace,
    g4::{
        error::Error,
        image::ExecutableImage,
        load_plan,
        loader,
    },
    process::{Limits, ProcHandle, ProcessEnv, ProcessTable},
};

#[derive(Debug, Clone, Copy)]
pub struct ProcessImage {
    pub process: ProcHandle,
    pub image: ExecutableImage,
}

pub fn spawn<E: ProcessEnv, const P: usize>(
    table: &mut ProcessTable<P>,
    env: &mut E,
    parent: Option<ProcHandle>,
    limits: Limits,
    kernel_pml4: u64,
    bytes: &[u8],
) -> Result<ProcessImage, Error> {
    let plan = load_plan::build(bytes)?;

    if plan.mapped_pages > limits.max_pages {
        return Err(Error::Process(
            crate::process::Error::Limit(
                crate::process::LimitKind::Pages,
            ),
        ));
    }

    let (mem, frames) = env.phys();
    let mut space = AddressSpace::new(mem, frames, kernel_pml4)?;

    let loaded = match loader::load(bytes, &mut space, mem, frames) {
        Ok(image) => image,
        Err(error) => {
            return match space.destroy(mem, frames) {
                Ok(()) => Err(error),
                Err(cleanup) => Err(Error::AddressSpace(cleanup)),
            };
        }
    };

    if space.mapped_pages() > limits.max_pages {
        return match space.destroy(mem, frames) {
            Ok(()) => Err(Error::Process(
                crate::process::Error::Limit(
                    crate::process::LimitKind::Pages,
                ),
            )),
            Err(cleanup) => Err(Error::AddressSpace(cleanup)),
        };
    }

    let process = match table.create(parent, limits, space) {
        Ok(handle) => handle,
        Err((error, mut space)) => {
            return match space.destroy(mem, frames) {
                Ok(()) => Err(Error::Process(error)),
                Err(cleanup) => Err(Error::AddressSpace(cleanup)),
            };
        }
    };

    Ok(ProcessImage {
        process,
        image: loaded,
    })
}
