//! Confined Linux helper IPC, seccomp self-confinement, and helper clients
//! for PDF pages, AVIF/JPEG 2000 images, and native 3D mesh decoders.
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod image_helper;
pub mod mesh_helper;
pub mod pdf_helper;

pub use pdf_helper::run_if_requested;
