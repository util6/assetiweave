//! Built-in import adapters.
//!
//! Adding a second external account source means adding one module here and one line in
//! [`default_registry`]. Nothing above this directory — not the registry, not the service,
//! not the host command surface — learns the new source's name or on-disk format.

pub(crate) mod cockpit_tools;
mod registry;

pub use registry::default_registry;
