//! Engine 命令注册表：Conversations / Adapters

use super::super::types::*;

pub(super) const COMMANDS: &[CommandSpec] = &[
    command!(
        "conversation.adapter.list",
        "conversation.adapter.list",
        "List conversation adapters",
        Read,
        Friendly,
        false,
        NoParams,
        ServiceAsync => |service, _params| service.conversations().list_conversation_adapters().await,
        &[],
        None
    ),
    command!(
        "conversation.adapter.scaffold",
        "conversation.adapter.scaffold",
        "Create a system-runtime conversation adapter manifest scaffold",
        Write,
        Friendly,
        true,
        asset_service::conversations::ExternalAdapterScaffoldParams,
        Service => |service, params| service.conversations().scaffold_conversation_adapter(params),
        &[
            param!("directory", "Directory where scaffold files will be created"),
            param!("id", "Adapter identifier"),
            param!("name", "Adapter display name"),
            param!("runtime_type", "Adapter runtime: node, python, bash, or executable", ["runtimeType"]),
            param!("runtime_entry", "Adapter entry path relative to the adapter directory", ["runtimeEntry"]),
            param!("runtime_version", "Runtime version requirement such as >=20 or >=3.10", ["runtimeVersion"]),
            param!("dry_run", "Preview without writing files", ["dryRun"]),
        ],
        None
    ),
    command!(
        "conversation.adapter.validate",
        "conversation.adapter.validate",
        "Validate a conversation adapter manifest",
        Read,
        Friendly,
        false,
        asset_service::conversations::ExternalAdapterValidateParams,
        Service => |service, params| service.conversations().validate_conversation_adapter(params),
        &[param!("manifest_path", "Adapter manifest path", ["manifestPath"])],
        None
    ),
    command!(
        "conversation.adapter.runtime-status",
        "conversation.adapter.runtime-status",
        "List detected system runtimes for conversation adapters",
        Read,
        Friendly,
        false,
        NoParams,
        ServiceAsync => |service, _params| service.conversations().list_conversation_adapter_runtime_statuses().await,
        &[],
        None
    ),
    command!(
        "conversation.adapter.register",
        "conversation.adapter.register",
        "Register a trusted conversation adapter script",
        HighRiskWrite,
        Friendly,
        true,
        asset_service::conversations::ExternalAdapterRegisterParams,
        ServiceAsync => |service, params| service.conversations().register_conversation_adapter(params).await,
        &[
            param!("manifest_path", "Adapter manifest path", ["manifestPath"]),
            param!("dry_run", "Preview without persisting", ["dryRun"]),
            param!("yes", "Confirm trusting this adapter"),
        ],
        None
    ),
    command!(
        "conversation.adapter.unregister",
        "conversation.adapter.unregister",
        "Unregister an external conversation adapter",
        HighRiskWrite,
        Friendly,
        true,
        asset_service::conversations::ConversationAdapterUnregisterParams,
        ServiceAsync => |service, params| service.conversations().unregister_conversation_adapter(params).await,
        &[
            param!("adapter_id", "Adapter identifier", ["adapterId"]),
            param!("dry_run", "Preview without unregistering", ["dryRun"]),
            param!("yes", "Confirm unregistering this adapter"),
        ],
        None
    ),
    command!(
        "conversation.adapter.enable",
        "conversation.adapter.enable",
        "Enable a conversation adapter in plugin_enablements",
        Write,
        Friendly,
        false,
        asset_service::conversations::ConversationAdapterToggleParams,
        ServiceAsync => |service, params| service
            .conversations()
            .set_conversation_adapter_enabled(&params.adapter_id, true)
            .await,
        &[param!("adapter_id", "Adapter identifier", ["adapterId"])],
        Some("aiwc conversation adapter enable <adapter-id>")
    ),
    command!(
        "conversation.adapter.disable",
        "conversation.adapter.disable",
        "Disable a conversation adapter in plugin_enablements",
        Write,
        Friendly,
        false,
        asset_service::conversations::ConversationAdapterToggleParams,
        ServiceAsync => |service, params| service
            .conversations()
            .set_conversation_adapter_enabled(&params.adapter_id, false)
            .await,
        &[param!("adapter_id", "Adapter identifier", ["adapterId"])],
        Some("aiwc conversation adapter disable <adapter-id>")
    ),
    command!(
        "conversation.adapter.try-run",
        "conversation.adapter.try-run",
        "Run a conversation adapter manifest once and validate its NDJSON output",
        HighRiskWrite,
        Friendly,
        false,
        asset_service::conversations::ExternalAdapterTryRunParams,
        ServiceAsync => |service, params| service.conversations().try_run_conversation_adapter(params).await,
        &[
            param!("manifest_path", "Adapter manifest path", ["manifestPath"]),
            param!("method", "Adapter method to run"),
            param!("location", "Source location"),
            param!("session_id", "Optional external session identifier", ["sessionId"]),
            param!("yes", "Confirm executing this adapter"),
        ],
        None
    ),
    command!(
        "conversation.script.catalog",
        "conversation.script.catalog",
        "List downloadable conversation parser scripts from a catalog",
        Read,
        Friendly,
        false,
        asset_service::conversations::ConversationScriptCatalogParams,
        ServiceAsync => |service, params| service.conversations().list_conversation_script_catalog(params).await,
        &[param!(
            "catalog_url",
            "Optional catalog JSON URL or local path",
            ["catalogUrl"]
        )],
        None
    ),
    command!(
        "conversation.script.install",
        "conversation.script.install",
        "Download and register a trusted conversation parser script",
        HighRiskWrite,
        Friendly,
        true,
        asset_service::conversations::ConversationScriptInstallParams,
        ServiceAsync => |service, params| service.conversations().install_conversation_script(params).await,
        &[
            param!(
                "catalog_url",
                "Optional catalog JSON URL or local path",
                ["catalogUrl"]
            ),
            param!("item_id", "Catalog item identifier", ["itemId"]),
            param!("dry_run", "Preview install target without downloading", ["dryRun"]),
            param!("yes", "Confirm downloading and trusting this script"),
        ],
        None
    ),
    command!(
        "list_conversation_adapters",
        "conversation.adapter.list",
        "List conversation adapters",
        Read,
        App,
        false,
        NoParams,
        ServiceAsync => |service, _params| service.conversations().list_conversation_adapters().await,
        &[],
        None
    ),
    command!(
        "scaffold_conversation_adapter",
        "conversation.adapter.scaffold",
        "Create a system-runtime conversation adapter manifest scaffold",
        Write,
        App,
        false,
        asset_service::conversations::ExternalAdapterScaffoldParams,
        Service => |service, params| service.conversations().scaffold_conversation_adapter(params),
        &[
            param!("directory", "Directory where scaffold files will be created"),
            param!("id", "Adapter identifier"),
            param!("name", "Adapter display name"),
            param!("runtime_type", "Adapter runtime: node, python, bash, or executable", ["runtimeType"]),
            param!("runtime_entry", "Adapter entry path relative to the adapter directory", ["runtimeEntry"]),
            param!("runtime_version", "Runtime version requirement such as >=20 or >=3.10", ["runtimeVersion"]),
            param!("dry_run", "Preview without writing files", ["dryRun"]),
        ],
        None
    ),
    command!(
        "validate_conversation_adapter",
        "conversation.adapter.validate",
        "Validate a conversation adapter manifest",
        Read,
        App,
        false,
        asset_service::conversations::ExternalAdapterValidateParams,
        Service => |service, params| service.conversations().validate_conversation_adapter(params),
        &[param!("manifest_path", "Adapter manifest path", ["manifestPath"])],
        None
    ),
    command!(
        "list_conversation_adapter_runtime_statuses",
        "conversation.adapter.runtime-status",
        "List detected system runtimes for conversation adapters",
        Read,
        App,
        false,
        NoParams,
        ServiceAsync => |service, _params| service.conversations().list_conversation_adapter_runtime_statuses().await,
        &[],
        None
    ),
    command!(
        "register_conversation_adapter",
        "conversation.adapter.register",
        "Register a trusted conversation adapter script",
        HighRiskWrite,
        App,
        false,
        asset_service::conversations::ExternalAdapterRegisterParams,
        ServiceAsync => |service, params| service.conversations().register_conversation_adapter(params).await,
        &[
            param!("manifest_path", "Adapter manifest path", ["manifestPath"]),
            param!("dry_run", "Preview without persisting", ["dryRun"]),
            param!("yes", "Confirm trusting this adapter"),
        ],
        None
    ),
    command!(
        "unregister_conversation_adapter",
        "conversation.adapter.unregister",
        "Unregister an external conversation adapter",
        HighRiskWrite,
        App,
        false,
        asset_service::conversations::ConversationAdapterUnregisterParams,
        ServiceAsync => |service, params| service.conversations().unregister_conversation_adapter(params).await,
        &[
            param!("adapter_id", "Adapter identifier", ["adapterId"]),
            param!("dry_run", "Preview without unregistering", ["dryRun"]),
            param!("yes", "Confirm unregistering this adapter"),
        ],
        None
    ),
    command!(
        "try_run_conversation_adapter",
        "conversation.adapter.try-run",
        "Run a conversation adapter manifest once and validate its NDJSON output",
        HighRiskWrite,
        App,
        false,
        asset_service::conversations::ExternalAdapterTryRunParams,
        ServiceAsync => |service, params| service.conversations().try_run_conversation_adapter(params).await,
        &[
            param!("manifest_path", "Adapter manifest path", ["manifestPath"]),
            param!("method", "Adapter method to run"),
            param!("location", "Source location"),
            param!("session_id", "Optional external session identifier", ["sessionId"]),
            param!("yes", "Confirm executing this adapter"),
        ],
        None
    ),
    command!(
        "enable_conversation_adapter",
        "conversation.adapter.enable",
        "Enable a conversation adapter in plugin_enablements",
        Write,
        App,
        false,
        asset_service::conversations::ConversationAdapterToggleParams,
        ServiceAsync => |service, params| service
            .conversations()
            .set_conversation_adapter_enabled(&params.adapter_id, true)
            .await,
        &[param!("adapter_id", "Adapter identifier", ["adapterId"])],
        None
    ),
    command!(
        "disable_conversation_adapter",
        "conversation.adapter.disable",
        "Disable a conversation adapter in plugin_enablements",
        Write,
        App,
        false,
        asset_service::conversations::ConversationAdapterToggleParams,
        ServiceAsync => |service, params| service
            .conversations()
            .set_conversation_adapter_enabled(&params.adapter_id, false)
            .await,
        &[param!("adapter_id", "Adapter identifier", ["adapterId"])],
        None
    ),
    command!(
        "list_conversation_script_catalog",
        "conversation.script.catalog",
        "List downloadable conversation parser scripts from a catalog",
        Read,
        App,
        false,
        asset_service::conversations::ConversationScriptCatalogParams,
        ServiceAsync => |service, params| service.conversations().list_conversation_script_catalog(params).await,
        &[param!(
            "catalog_url",
            "Optional catalog JSON URL or local path",
            ["catalogUrl"]
        )],
        None
    ),
    command!(
        "register_conversation_adapter_local",
        "conversation.adapter_package.register_local",
        "Register an external conversation adapter package without copying its files",
        HighRiskWrite,
        App,
        false,
        asset_service::conversations::ConversationAdapterLocalRegisterParams,
        ServiceAsync => |service, params| service.conversations().register_conversation_adapter_local(params).await,
        &[
            param!("package_dir", "Existing local package directory", ["packageDir"]),
            param!("origin", "Local package origin"),
            param!("source_url", "Optional source URL", ["sourceUrl"]),
            param!("git_ref", "Optional Git ref", ["gitRef"]),
            param!("git_commit", "Optional Git commit", ["gitCommit"]),
            param!("dry_run", "Validate and preview registration", ["dryRun"]),
            param!("yes", "Confirm trusting and registering the package"),
        ],
        None
    ),
    command!(
        "refresh_conversation_adapter_catalogs",
        "conversation.adapter_package.refresh_catalogs",
        "Refresh conversation adapter Catalog v2 caches",
        Write,
        App,
        false,
        asset_service::conversations::ConversationAdapterCatalogRefreshParams,
        ServiceAsync => |service, params| service.conversations().refresh_conversation_adapter_catalogs(params).await,
        &[
            param!("catalog_url", "Optional Catalog v2 index URL or local path", ["catalogUrl"]),
            param!("force", "Ignore the 24 hour cache window"),
        ],
        None
    ),
    command!(
        "install_conversation_script",
        "conversation.script.install",
        "Download and register a trusted conversation parser script",
        HighRiskWrite,
        App,
        false,
        asset_service::conversations::ConversationScriptInstallParams,
        ServiceAsync => |service, params| service.conversations().install_conversation_script(params).await,
        &[
            param!(
                "catalog_url",
                "Optional catalog JSON URL or local path",
                ["catalogUrl"]
            ),
            param!("item_id", "Catalog item identifier", ["itemId"]),
            param!("dry_run", "Preview install target without downloading", ["dryRun"]),
            param!("yes", "Confirm downloading and trusting this script"),
        ],
        None
    ),
];
