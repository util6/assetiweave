//! Engine 命令注册表：Unified Accounts 领域

use super::types::*;
use crate::backend::application::AppService;

pub(super) const COMMANDS: &[CommandSpec] = &[
    command!(
        "list_accounts",
        "account.list",
        "List unified accounts across web and acp domains",
        Read,
        App,
        false,
        crate::backend::application::accounts::AccountListParams,
        ServiceAsync => |service, params| service.list_accounts(params).await,
        &[
            param!("domain", "Optional account domain filter (web or acp)"),
            param!("provider", "Optional provider filter"),
            param!("site_id", "Optional web site identifier filter", ["siteId"]),
            param!("status", "Optional account status filter")
        ],
        Some("aiwc account list"),
        since: "0.7.0", deprecated: false
    ),
    command!(
        "get_account",
        "account.get",
        "Get one unified account with optional web sync configuration",
        Read,
        App,
        false,
        crate::backend::application::accounts::AccountVerifyParams,
        ServiceAsync => |service, params| service.get_account(&params.account_id).await,
        &[param!("account_id", "Unified account identifier", ["accountId"])],
        None,
        since: "0.7.0", deprecated: false
    ),
    command!(
        "create_account",
        "account.create",
        "Create a unified account",
        Write,
        App,
        false,
        crate::backend::application::accounts::AccountCreateParams,
        ServiceAsync => |service, params| service.create_account(params).await,
        &[
            param!("domain", "Account domain (web or acp)"),
            param!("provider", "Account provider identifier"),
            param!("auth_type", "Authentication type", ["authType"]),
            param!("display_name", "Account display name", ["displayName"]),
            param!("account_identifier", "Optional account identifier such as email", ["accountIdentifier"]),
            param!("avatar_url", "Optional avatar URL", ["avatarUrl"]),
            param!("metadata_json", "Optional serialized JSON metadata", ["metadataJson"]),
            param!("web", "Optional web sync configuration"),
            param!("credentials", "Optional credential snapshot")
        ],
        None,
        since: "0.7.0", deprecated: false
    ),
    command!(
        "update_account",
        "account.update",
        "Update mutable metadata of a unified account",
        Write,
        App,
        false,
        crate::backend::application::accounts::AccountUpdateParams,
        ServiceAsync => |service, params| service.update_account(params).await,
        &[
            param!("account_id", "Unified account identifier", ["accountId"]),
            param!("display_name", "Optional updated display name", ["displayName"]),
            param!("account_identifier", "Optional updated account identifier", ["accountIdentifier"]),
            param!("avatar_url", "Optional updated avatar URL", ["avatarUrl"]),
            param!("metadata_json", "Optional updated metadata JSON", ["metadataJson"])
        ],
        None,
        since: "0.7.0", deprecated: false
    ),
    command!(
        "set_account_enabled",
        "account.enabled.set",
        "Enable or disable a unified account and its bound conversation source",
        Write,
        App,
        false,
        crate::backend::application::accounts::AccountSetEnabledParams,
        ServiceAsync => |service, params| service.set_account_enabled(params).await,
        &[
            param!("account_id", "Unified account identifier", ["accountId"]),
            param!("enabled", "Whether the account is enabled")
        ],
        None,
        since: "0.7.0", deprecated: false
    ),
    command!(
        "verify_account",
        "account.verify",
        "Verify a unified account credential snapshot",
        Write,
        App,
        false,
        crate::backend::application::accounts::AccountVerifyParams,
        ServiceAsync => |service, params| service.verify_account(params).await,
        &[param!("account_id", "Unified account identifier", ["accountId"])],
        Some("aiwc account verify <account-id>"),
        since: "0.7.0", deprecated: false
    ),
    command!(
        "delete_account",
        "account.delete",
        "Delete or unbind a unified account",
        HighRiskWrite,
        App,
        false,
        crate::backend::application::accounts::AccountDeleteParams,
        ServiceAsync => |service, params| service.delete_account(params).await,
        &[
            param!("account_id", "Unified account identifier", ["accountId"]),
            param!("purge_history", "Also remove web conversation history and isolated profile", ["purgeHistory"])
        ],
        None,
        since: "0.7.0", deprecated: false
    ),
];
