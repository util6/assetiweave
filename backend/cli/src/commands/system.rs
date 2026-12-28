use crate::args::api::{ApiArgs, ApiCommand};
use crate::args::config::{ConfigArgs, ConfigCommand, ConfigPluginsCommand};
use crate::args::doctor::DoctorArgs;
use crate::args::profile::{ProfileArgs, ProfileCommands};
use crate::args::schema::SchemaArgs;
use crate::args::settings::{SettingsArgs, SettingsCommand};
use crate::args::update::UpdateArgs;
use crate::args::{completion::CompletionArgs, OutputFormat, VersionArgs};
use crate::render::{self, legacy::LegacyJsonOutput, CommandOutput, OutputRenderer};
use crate::service::CliService;
use anyhow::Result;

pub async fn handle_version(args: VersionArgs, renderer: &OutputRenderer) -> Result<()> {
    if args.check_updates {
        let update_info = crate::service::self_update::run_update(
            crate::service::self_update::UpdateRequest::check_only(args.manifest_url),
        )
        .await?;
        renderer.emit(CommandOutput::structured(LegacyJsonOutput::new(
            update_info,
        )))?;
    } else {
        let model = CliService::get_version_static();
        renderer.emit(CommandOutput::structured(model))?;
    }
    Ok(())
}

pub async fn handle_overview(service: &CliService, renderer: &OutputRenderer) -> Result<()> {
    let model = service.get_overview().await?;
    renderer.emit(CommandOutput::structured(model))?;
    Ok(())
}

pub async fn handle_profile(
    args: ProfileArgs,
    service: &CliService,
    renderer: &OutputRenderer,
) -> Result<()> {
    match args.command {
        ProfileCommands::List => {
            let view = service.list_profile_view().await?;
            renderer.emit(CommandOutput::structured(view))?;
        }
    }
    Ok(())
}

pub async fn handle_settings(
    args: SettingsArgs,
    service: &CliService,
    format: OutputFormat,
) -> Result<()> {
    match args.command {
        SettingsCommand::Show => {
            let res = service.system().get_settings().await?;
            render::render_generic(&res, format);
        }
        SettingsCommand::Save(s) => {
            let res = service.system().save_settings(&s.json).await?;
            render::render_generic(&res, format);
        }
    }
    Ok(())
}

pub async fn handle_doctor(
    _args: DoctorArgs,
    service: &CliService,
    format: OutputFormat,
) -> Result<()> {
    let report = service.system().run_doctor().await?;
    render::render_doctor(&report, format);
    Ok(())
}

pub async fn handle_config(
    args: ConfigArgs,
    service: &CliService,
    format: OutputFormat,
) -> Result<()> {
    match args.command {
        ConfigCommand::Plugins(p) => match p.command {
            ConfigPluginsCommand::Show => {
                let res = service.system().config_plugins_show();
                render::render_generic(&res, format);
            }
        },
    }
    Ok(())
}

pub async fn handle_update(args: UpdateArgs, format: OutputFormat) -> Result<()> {
    let res = crate::service::self_update::run_update(
        crate::service::self_update::UpdateRequest::from_args(args),
    )
    .await?;
    render::render_generic(&res, format);
    Ok(())
}

pub fn handle_completion(args: CompletionArgs) -> Result<()> {
    crate::service::system::SystemOperations::generate_completion_static(args.shell);
    Ok(())
}

pub fn handle_schema(args: SchemaArgs, format: OutputFormat) -> Result<()> {
    let res = match args.method {
        Some(m) => crate::service::system::SystemOperations::schema_get_static(&m)?,
        None => crate::service::system::SystemOperations::schema_list_static()?,
    };
    render::render_generic(&res, format);
    Ok(())
}

pub async fn handle_api(args: ApiArgs, service: &CliService, format: OutputFormat) -> Result<()> {
    match args.command {
        ApiCommand::Call(c) => {
            let res = service
                .system()
                .api_call(&c.method, c.json.as_deref(), c.yes)
                .await?;
            render::render_generic(&res, format);
        }
    }
    Ok(())
}
