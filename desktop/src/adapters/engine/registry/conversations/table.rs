use super::super::types::CommandSpec;
use super::{adapters, packages, search, sessions};

pub(crate) static COMMANDS: std::sync::LazyLock<Vec<CommandSpec>> =
    std::sync::LazyLock::new(|| {
        let mut specs = Vec::with_capacity(120);
        specs.extend_from_slice(packages::COMMANDS);
        specs.extend_from_slice(adapters::COMMANDS);
        specs.extend_from_slice(sessions::COMMANDS);
        specs.extend_from_slice(search::COMMANDS);
        specs
    });
