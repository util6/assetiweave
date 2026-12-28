mod account;
mod ai;
mod conversation;
mod memory;
mod provider;
mod skill;
mod skill_group;
mod source;
pub mod startup;
mod system;

use crate::args::{CliArgs, Commands};
use crate::render::OutputRenderer;
use crate::service::CliService;

use anyhow::Result;

pub async fn dispatch(cli: CliArgs, renderer: &OutputRenderer) -> Result<()> {
    let format = renderer.format();
    let intent = startup::classify_command(cli.command.as_ref());
    let service = match intent.db {
        startup::DbAccess::None => None,
        startup::DbAccess::ReadOnly | startup::DbAccess::Writable => {
            Some(CliService::bootstrap_with_intent(intent).await?)
        }
    };
    let svc = || {
        service
            .as_ref()
            .expect("service must be bootstrapped for database-backed command")
    };
    let result: Result<()> = match cli.command {
        Some(Commands::Version(args)) => system::handle_version(args, service.as_ref(), renderer),
        Some(Commands::Overview) => system::handle_overview(svc(), renderer).await,
        Some(Commands::Skill(args)) => skill::handle_skill(args, service.as_ref(), renderer).await,
        Some(Commands::Asset(args)) => skill::handle_asset(args, svc(), format).await,
        Some(Commands::Source(args)) => source::handle_source(args, svc(), format).await,
        Some(Commands::Profile(args)) => system::handle_profile(args, svc(), renderer).await,
        Some(Commands::Conversation(args)) => {
            conversation::handle_conversation(args, service.as_ref(), renderer).await
        }
        Some(Commands::Memory(args)) => memory::handle_memory(args, svc(), format).await,
        Some(Commands::Account(args)) => account::handle_account(args, svc(), renderer).await,
        Some(Commands::Ai(args)) => ai::handle_ai(args, service.as_ref(), format).await,
        Some(Commands::Provider(args)) => provider::handle_provider(args, svc(), renderer).await,
        Some(Commands::Settings(args)) => system::handle_settings(args, svc(), format).await,
        Some(Commands::Doctor(args)) => system::handle_doctor(args, svc(), format).await,
        Some(Commands::Config(args)) => system::handle_config(args, svc(), format).await,
        Some(Commands::Update(args)) => system::handle_update(args, svc(), format),
        Some(Commands::Completion(args)) => system::handle_completion(args),
        Some(Commands::Schema(args)) => system::handle_schema(args, format),
        Some(Commands::Api(args)) => system::handle_api(args, svc(), format).await,
        None => system::handle_overview(svc(), renderer).await,
    };
    if let Some(svc) = service.as_ref() {
        svc.flush_birth_certificates().await;
    }
    result
}
