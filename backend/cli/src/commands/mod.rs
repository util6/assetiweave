mod account;
mod agent;
mod conversation;
mod harvester;
mod memory;
mod provider;
mod skill;
mod source;
mod system;
mod tenant;

use crate::args::{CliArgs, Commands};
use crate::render::OutputRenderer;

use anyhow::Result;

pub async fn dispatch(cli: CliArgs, renderer: &OutputRenderer) -> Result<()> {
    let format = renderer.format();
    match cli.command {
        Some(Commands::Version(args)) => system::handle_version(args, renderer).await?,
        Some(Commands::Overview) => system::handle_overview(renderer).await?,
        Some(Commands::Skill(args)) => skill::handle_skill(args, format).await?,
        Some(Commands::Asset(args)) => skill::handle_asset(args, format).await?,
        Some(Commands::Source(args)) => source::handle_source(args, format).await?,
        Some(Commands::Tenant(args)) => tenant::handle_tenant(args, format).await?,
        Some(Commands::Profile(args)) => system::handle_profile(args, format).await?,
        Some(Commands::Conversation(args)) => {
            conversation::handle_conversation(args, renderer).await?
        }
        Some(Commands::Memory(args)) => memory::handle_memory(args, format).await?,
        Some(Commands::Account(args)) => account::handle_account(args, format).await?,
        Some(Commands::Agent(args)) => agent::handle_agent(args, format).await?,
        Some(Commands::Provider(args)) => provider::handle_provider(args, renderer).await?,
        Some(Commands::Harvester(args)) => harvester::handle_harvester(args, format).await?,
        Some(Commands::Settings(args)) => system::handle_settings(args, format).await?,
        Some(Commands::Doctor(args)) => system::handle_doctor(args, format).await?,
        Some(Commands::Config(args)) => system::handle_config(args, format).await?,
        Some(Commands::Update(args)) => system::handle_update(args, format).await?,
        Some(Commands::Completion(args)) => system::handle_completion(args).await?,
        Some(Commands::Schema(args)) => system::handle_schema(args, format).await?,
        Some(Commands::Api(args)) => system::handle_api(args, format).await?,
        None => {
            system::handle_overview(renderer).await?;
        }
    }
    Ok(())
}
