use super::render_ok_json;
use crate::args::OutputFormat;
use crate::view_models::{
    format_account_timestamp, AccountListItemViewModel, AccountVerifyViewModel,
};
use asset_service::accounts::{AccountAuthType, AccountStatus};
use comfy_table::{presets::UTF8_FULL, Cell, Color, ContentArrangement, Table};

fn status_cell(status: AccountStatus) -> Cell {
    let label = status.as_str();
    match status {
        AccountStatus::Active => Cell::new(label).fg(Color::Green),
        AccountStatus::Expiring => Cell::new(label).fg(Color::Yellow),
        AccountStatus::NeedsReauth | AccountStatus::Error => Cell::new(label).fg(Color::Red),
        AccountStatus::Disabled => Cell::new(label).fg(Color::DarkGrey),
    }
}

pub fn render_accounts(accounts: &[AccountListItemViewModel], format: OutputFormat) {
    match format {
        OutputFormat::Json => {
            render_ok_json(accounts);
        }
        OutputFormat::Table => {
            if accounts.is_empty() {
                println!("No accounts found.");
                return;
            }
            let mut table = Table::new();
            table.load_preset(UTF8_FULL);
            table.set_content_arrangement(ContentArrangement::Dynamic);
            table.set_header(vec![
                Cell::new("ID").fg(Color::Cyan),
                Cell::new("Domain").fg(Color::Cyan),
                Cell::new("Platform").fg(Color::Cyan),
                Cell::new("Identifier").fg(Color::Cyan),
                Cell::new("Status").fg(Color::Cyan),
                Cell::new("Last Verified").fg(Color::Cyan),
            ]);
            for item in accounts {
                table.add_row(vec![
                    Cell::new(&item.id),
                    Cell::new(item.domain.as_str()),
                    Cell::new(item.platform_label()),
                    Cell::new(item.identity_label()),
                    status_cell(item.status),
                    Cell::new(format_account_timestamp(item.last_verified_at.as_deref())),
                ]);
            }
            println!("{table}");
            println!("\nTotal: {} accounts", accounts.len());
        }
    }
}

pub fn render_account_verify(summary: &AccountVerifyViewModel, format: OutputFormat) {
    match format {
        OutputFormat::Json => {
            render_ok_json(summary);
        }
        OutputFormat::Table => {
            let mut table = Table::new();
            table.load_preset(UTF8_FULL);
            table.set_content_arrangement(ContentArrangement::Dynamic);
            table.set_header(vec![
                Cell::new("Field").fg(Color::Cyan),
                Cell::new("Value").fg(Color::Cyan),
            ]);
            table.add_row(vec![
                Cell::new("Account ID"),
                Cell::new(&summary.account_id),
            ]);
            table.add_row(vec![
                Cell::new("Domain"),
                Cell::new(summary.domain.as_str()),
            ]);
            table.add_row(vec![
                Cell::new("Platform"),
                Cell::new(summary.platform_label()),
            ]);
            table.add_row(vec![
                Cell::new("Display Name"),
                Cell::new(&summary.display_name),
            ]);
            table.add_row(vec![
                Cell::new("Identifier"),
                Cell::new(summary.account_identifier.as_deref().unwrap_or("—")),
            ]);
            table.add_row(vec![Cell::new("Status"), status_cell(summary.status)]);
            table.add_row(vec![
                Cell::new("Verified"),
                if summary.verified {
                    Cell::new("yes").fg(Color::Green)
                } else {
                    Cell::new("no").fg(Color::Red)
                },
            ]);
            table.add_row(vec![
                Cell::new("Last Verified"),
                Cell::new(format_account_timestamp(
                    summary.last_verified_at.as_deref(),
                )),
            ]);
            if let Some(code) = summary.error_code.as_deref() {
                table.add_row(vec![
                    Cell::new("Error Code"),
                    Cell::new(code).fg(Color::Red),
                ]);
            }
            let diagnostic = summary
                .message
                .as_deref()
                .unwrap_or(if summary.is_healthy() {
                    if summary.auth_type == AccountAuthType::CompanionBridge {
                        "Browser companion bridge configuration passed verification."
                    } else {
                        "Account credentials and configuration passed verification."
                    }
                } else if summary.status == AccountStatus::Disabled {
                    "Account is currently disabled."
                } else {
                    "Verification did not pass."
                });
            table.add_row(vec![Cell::new("Diagnostic"), Cell::new(diagnostic)]);
            println!("{table}");
        }
    }
}
