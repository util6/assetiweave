use crate::backend::domain::{
    ConversationAdapter, ConversationAdapterPackage, ConversationAdapterPackageVersion,
};
use crate::backend::infrastructure::path_utils::normalize_path_for_storage;
use crate::backend::infrastructure::InfraResult;

pub fn normalize_conversation_adapter_paths(adapter: &mut ConversationAdapter) -> InfraResult<()> {
    adapter.manifest_path = adapter
        .manifest_path
        .as_deref()
        .map(normalize_path_for_storage)
        .transpose()?;
    adapter.executable_path = adapter
        .executable_path
        .as_deref()
        .map(normalize_path_for_storage)
        .transpose()?;
    Ok(())
}

pub fn normalize_conversation_adapter_package_paths(
    package: &mut ConversationAdapterPackage,
) -> InfraResult<()> {
    package.install_dir = normalize_path_for_storage(&package.install_dir)?;
    package.manifest_path = normalize_path_for_storage(&package.manifest_path)?;
    package.adapter_manifest_path = normalize_path_for_storage(&package.adapter_manifest_path)?;
    // `source_url` 既可能是本地目录（local_directory / 工作区提升），也可能是 https 或 git 地址。
    // 折叠对 URL 是无操作（不匹配锚点前缀、不含反斜杠），因此统一走归一化。
    package.source_url = package
        .source_url
        .as_deref()
        .map(normalize_path_for_storage)
        .transpose()?;
    Ok(())
}

pub fn normalize_conversation_adapter_version_paths(
    version: &mut ConversationAdapterPackageVersion,
) -> InfraResult<()> {
    version.install_dir = normalize_path_for_storage(&version.install_dir)?;
    Ok(())
}

#[cfg(test)]
#[path = "path_normalization_tests.rs"]
mod tests;
