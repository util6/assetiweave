//! 门禁 3 的入口侧校验：用户模式全新适配器必须显式确认（#322）。
//!
//! 判定发生在任何写盘之前，并且与门槛 4/5 完全解耦：即使后续校验必然失败，
//! 这里也不会留下受管目录残留。

use super::*;
use crate::backend::application::conversations::service::ConversationsService;
use crate::backend::application::prelude::*;

/// 用户模式下「从未安装过」的适配器必须先预检或显式确认。
///
/// 开发模式放行（仓库目录本身就是可编辑工作区），`--dry-run` 只预览。
pub async fn require_confirmation_for_new_adapters(
    service: &ConversationsService,
    package_dirs: &[PathBuf],
    developer: bool,
    dry_run: bool,
    yes: bool,
) -> AppResult<()> {
    if developer || dry_run || yes {
        return Ok(());
    }
    for package_dir in package_dirs {
        let Ok(validation) =
            crate::backend::infrastructure::conversations::validate_conversation_adapter_package_dir(
                package_dir,
            )
        else {
            // 结构问题留给正式门禁报错，这里只负责「新适配器确认」。
            continue;
        };
        let adapter_id = validation.adapter_validation.manifest.id.clone();
        if service
            .load_conversation_adapter_package_by_adapter(&adapter_id)
            .await?
            .is_some()
        {
            continue;
        }
        let candidate = NewAdapterConfirmation {
            adapter_id: &adapter_id,
            package_id: &validation.manifest.package_id,
            version: &validation.manifest.version,
            source_dir: package_dir,
        };
        require_new_adapter_confirmation(dry_run, yes, &candidate)?;
    }
    Ok(())
}
