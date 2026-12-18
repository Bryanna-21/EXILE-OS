//! G4 strict ELF64 parsing, load planning and D5 process-image integration.
#![allow(dead_code)]
pub mod address;
pub mod checked;
pub mod entry;
pub mod error;
pub mod header;
pub mod ident;
pub mod image;
pub mod integration;
pub mod load_plan;
pub mod loader;
pub mod mapping;
pub mod parser;
pub mod permissions;
pub mod policy;
pub mod populate;
pub mod process_image;
pub mod program_header;
pub mod rollback;
pub mod segment;
pub mod tests;
pub mod validation;
pub use error::Error;
pub use image::ExecutableImage;
pub use load_plan::LoadPlan;
