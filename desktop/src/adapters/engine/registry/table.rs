#[cfg(test)]
use super::types::CommandExposure;
use super::types::CommandSpec;
use super::{accounts, agents, catalog, conversations, memory, mounting, system};

static ALL_COMMANDS: std::sync::LazyLock<Vec<CommandSpec>> = std::sync::LazyLock::new(|| {
    let mut specs = Vec::with_capacity(260);
    specs.extend_from_slice(system::COMMANDS);
    specs.extend_from_slice(memory::COMMANDS);
    specs.extend_from_slice(mounting::COMMANDS);
    specs.extend_from_slice(catalog::COMMANDS);
    specs.extend_from_slice(agents::COMMANDS);
    specs.extend_from_slice(accounts::COMMANDS);
    specs.extend_from_slice(&conversations::COMMANDS);
    specs
});

pub(crate) fn command_specs() -> &'static [CommandSpec] {
    &ALL_COMMANDS
}

pub(crate) fn find(method: &str) -> Option<&'static CommandSpec> {
    command_specs()
        .iter()
        .find(|spec| spec.method == method)
        .or_else(|| {
            command_specs()
                .iter()
                .find(|spec| spec.canonical_method == method)
        })
}

#[cfg(test)]
pub(crate) fn is_app_method(method: &str) -> bool {
    find(method).is_some_and(|spec| spec.exposure == CommandExposure::App)
}
