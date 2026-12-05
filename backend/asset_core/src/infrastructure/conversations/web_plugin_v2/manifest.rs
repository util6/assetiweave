use super::super::external_manifest::validate_adapter_entry_path;
use super::super::io_utils::{
    adapter_execution_runtime, build_adapter_invocation_with_settings,
    build_adapter_runtime_invocation_with_settings, ensure_adapter_runtime_available,
    AdapterCommandInvocation, LEGACY_JAVASCRIPT_COMMAND_NODE_VERSION,
};
use super::super::prelude::*;
use super::super::runtime_requirements::validate_runtime_version_constraint;
use super::super::types::WebPluginManifestSection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const WEB_PLUGIN_PROTOCOL_V2: u32 = 2;
const STANDALONE_WEB_PLUGIN_FILE: &str = "web-plugin.json";
const HARVESTER_MANIFEST_FILE: &str = "harvester.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebPluginCapability {
    Login,
    Whoami,
    Sync,
}

impl WebPluginCapability {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "login" => Some(Self::Login),
            "whoami" => Some(Self::Whoami),
            "sync" => Some(Self::Sync),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Login => "login",
            Self::Whoami => "whoami",
            Self::Sync => "sync",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebPluginMode {
    Http,
    Headless,
    Interactive,
}

impl WebPluginMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "http" => Some(Self::Http),
            "headless" => Some(Self::Headless),
            "interactive" => Some(Self::Interactive),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Headless => "headless",
            Self::Interactive => "interactive",
        }
    }
}

#[derive(Debug, Clone)]
pub struct WebPluginManifest {
    pub plugin_id: String,
    pub protocol_version: u32,
    pub manifest_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub site_url: Option<String>,
    pub target_domains: Vec<String>,
    pub capabilities: BTreeSet<WebPluginCapability>,
    pub modes: BTreeSet<WebPluginMode>,
    pub runtime: Option<ConversationAdapterRuntime>,
    pub command: Vec<String>,
    pub adapter_manifest: Option<ConversationAdapterManifest>,
}

impl WebPluginManifest {
    pub fn supports_capability(&self, capability: WebPluginCapability) -> bool {
        self.capabilities.contains(&capability)
    }

    pub fn supports_mode(&self, mode: WebPluginMode) -> bool {
        self.modes.contains(&mode)
    }

    pub async fn prepare_invocation(
        &self,
        settings: &Value,
    ) -> InfraResult<AdapterCommandInvocation> {
        let invocation = if let Some(runtime) = self.runtime.as_ref() {
            validate_adapter_entry_path("web plugin runtime entry", &runtime.entry)?;
            if let Some(version) = runtime.version.as_deref() {
                validate_runtime_version_constraint(version)?;
            }
            let mut inv = build_adapter_runtime_invocation_with_settings(
                &self.manifest_dir,
                runtime,
                &[],
                settings,
            );
            resolve_program_if_bare(&mut inv)?;
            ensure_adapter_runtime_available(runtime, &inv).await?;
            inv
        } else if let Some(adapter_manifest) = self.adapter_manifest.as_ref() {
            let execution_runtime = adapter_execution_runtime(adapter_manifest);
            let mut inv = match execution_runtime.as_ref() {
                Some(rt) => build_adapter_runtime_invocation_with_settings(
                    &self.manifest_dir,
                    rt,
                    &[],
                    settings,
                ),
                None => build_adapter_invocation_with_settings(
                    &self.manifest_dir,
                    adapter_manifest,
                    settings,
                )?,
            };
            resolve_program_if_bare(&mut inv)?;
            if let Some(rt) = execution_runtime.as_ref() {
                ensure_adapter_runtime_available(rt, &inv).await?;
            }
            inv
        } else {
            return Err(InfraError::external(format!(
                "web plugin v2 {} has no runnable entrypoint",
                self.plugin_id
            )));
        };
        if !invocation.display_path.is_file() {
            return Err(InfraError::external(format!(
                "web plugin v2 entrypoint not found for {}: {}",
                self.plugin_id,
                invocation.display_path.display()
            )));
        }
        Ok(invocation)
    }
}

#[derive(Debug, Deserialize)]
struct StandaloneWebPluginManifest {
    #[serde(default, alias = "id")]
    plugin_id: Option<String>,
    #[serde(default, alias = "webPluginProtocol", alias = "protocolVersion")]
    web_plugin_protocol: Option<u32>,
    #[serde(default, alias = "siteUrl")]
    site_url: Option<String>,
    #[serde(default, alias = "targetDomains")]
    target_domains: Vec<String>,
    #[serde(default)]
    capabilities: Vec<String>,
    #[serde(default)]
    modes: Vec<String>,
    #[serde(default)]
    entry: Option<String>,
    #[serde(default)]
    entrypoint: Vec<String>,
    #[serde(default)]
    runtime: Option<ConversationAdapterRuntime>,
}

/// 解析给定适配器 / 工作目录的 v2 网页插件清单；未声明 v2 协议时返回 `Ok(None)`，
/// 以便上层安全回落至旧版 `harvester.json` 兼容执行链路。
pub fn resolve_web_plugin_v2_manifest(
    adapter: Option<&ConversationAdapter>,
    work_dir: Option<&Path>,
) -> InfraResult<Option<WebPluginManifest>> {
    if let Some(manifest_path_raw) = adapter.and_then(|a| a.manifest_path.as_deref()) {
        let manifest_path =
            crate::backend::infrastructure::path_utils::expand_path(manifest_path_raw)?;
        if manifest_path.is_file() {
            if let Some(parsed) = try_parse_adapter_manifest(&manifest_path)? {
                return Ok(Some(parsed));
            }
            if let Some(adapter_dir) = manifest_path.parent() {
                if let Some(parsed) = try_parse_dir_v2_manifests(adapter_dir, adapter)? {
                    return Ok(Some(parsed));
                }
            }
        }
    }

    if let Some(work_dir) = work_dir {
        if let Some(parsed) = try_parse_dir_v2_manifests(work_dir, adapter)? {
            return Ok(Some(parsed));
        }
        let adapter_manifest = work_dir.join("conversation-adapter.json");
        if adapter_manifest.is_file() {
            if let Some(parsed) = try_parse_adapter_manifest(&adapter_manifest)? {
                return Ok(Some(parsed));
            }
        }
    }

    Ok(None)
}

pub fn resolve_site_target_domains(adapter: Option<&ConversationAdapter>) -> Vec<String> {
    resolve_web_plugin_v2_manifest(adapter, None)
        .ok()
        .flatten()
        .map(|manifest| manifest.target_domains)
        .unwrap_or_default()
}

pub fn resolve_site_url(adapter: Option<&ConversationAdapter>) -> Option<String> {
    resolve_web_plugin_v2_manifest(adapter, None)
        .ok()
        .flatten()
        .and_then(|manifest| manifest.site_url)
}

fn try_parse_dir_v2_manifests(
    dir: &Path,
    adapter: Option<&ConversationAdapter>,
) -> InfraResult<Option<WebPluginManifest>> {
    for file_name in [STANDALONE_WEB_PLUGIN_FILE, HARVESTER_MANIFEST_FILE] {
        let candidate = dir.join(file_name);
        if candidate.is_file() {
            if let Some(parsed) = try_parse_standalone_manifest(&candidate, adapter)? {
                return Ok(Some(parsed));
            }
        }
    }
    Ok(None)
}

fn try_parse_adapter_manifest(manifest_path: &Path) -> InfraResult<Option<WebPluginManifest>> {
    let raw = fs::read_to_string(manifest_path).map_err(InfraError::external)?;
    let manifest: ConversationAdapterManifest =
        serde_json::from_str(&raw).map_err(InfraError::external)?;
    let section = manifest.web_plugin.as_ref();
    let protocol = manifest
        .web_plugin_protocol
        .or_else(|| section.and_then(|s| s.protocol));
    if protocol != Some(WEB_PLUGIN_PROTOCOL_V2) {
        return Ok(None);
    }
    let manifest_dir = manifest_path
        .parent()
        .ok_or_else(|| InfraError::external("adapter manifest has no parent directory"))?
        .to_path_buf();

    let runtime = resolve_runtime_from_adapter_manifest(&manifest, section)?;
    let target_domains = collect_domains(&manifest.target_domains, section);
    let site_url = clean_opt(
        section
            .and_then(|s| s.site_url.as_deref())
            .or(manifest.site_url.as_deref()),
    );
    let capabilities = parse_capabilities(
        section.map(|s| s.capabilities.as_slice()),
        &manifest.web_capabilities,
        &manifest.capabilities,
    );
    let modes = parse_modes(section.map(|s| s.modes.as_slice()), &manifest.web_modes);

    Ok(Some(WebPluginManifest {
        plugin_id: manifest.id.clone(),
        protocol_version: WEB_PLUGIN_PROTOCOL_V2,
        manifest_dir,
        manifest_path: manifest_path.to_path_buf(),
        site_url,
        target_domains,
        capabilities,
        modes,
        runtime,
        command: manifest.command.clone(),
        adapter_manifest: Some(manifest),
    }))
}

fn try_parse_standalone_manifest(
    manifest_path: &Path,
    adapter: Option<&ConversationAdapter>,
) -> InfraResult<Option<WebPluginManifest>> {
    let raw = fs::read_to_string(manifest_path).map_err(InfraError::external)?;
    let parsed: StandaloneWebPluginManifest =
        serde_json::from_str(&raw).map_err(InfraError::external)?;
    if parsed.web_plugin_protocol != Some(WEB_PLUGIN_PROTOCOL_V2) {
        return Ok(None);
    }
    let manifest_dir = manifest_path
        .parent()
        .ok_or_else(|| InfraError::external("web plugin manifest has no parent directory"))?
        .to_path_buf();
    let plugin_id = clean_opt(parsed.plugin_id.as_deref())
        .or_else(|| adapter.map(|a| a.id.clone()))
        .unwrap_or_else(|| "web-plugin".to_string());

    let runtime = if let Some(rt) = parsed.runtime {
        validate_adapter_entry_path("web plugin runtime entry", &rt.entry)?;
        Some(rt)
    } else if let Some(entry) = clean_opt(parsed.entry.as_deref()) {
        validate_adapter_entry_path("web plugin entry", &entry)?;
        Some(node_runtime_for_entry(entry, Vec::new()))
    } else if let Some((first, rest)) = parsed.entrypoint.split_first() {
        validate_adapter_entry_path("web plugin entrypoint", first)?;
        Some(node_runtime_for_entry(first.clone(), rest.to_vec()))
    } else {
        None
    };

    let capabilities = parse_capabilities(None, &parsed.capabilities, &[]);
    let modes = parse_modes(None, &parsed.modes);
    let target_domains = normalize_domains(&parsed.target_domains);

    Ok(Some(WebPluginManifest {
        plugin_id,
        protocol_version: WEB_PLUGIN_PROTOCOL_V2,
        manifest_dir,
        manifest_path: manifest_path.to_path_buf(),
        site_url: clean_opt(parsed.site_url.as_deref()),
        target_domains,
        capabilities,
        modes,
        runtime,
        command: Vec::new(),
        adapter_manifest: None,
    }))
}

fn resolve_runtime_from_adapter_manifest(
    manifest: &ConversationAdapterManifest,
    section: Option<&WebPluginManifestSection>,
) -> InfraResult<Option<ConversationAdapterRuntime>> {
    if let Some(rt) = section.and_then(|s| s.runtime.as_ref()) {
        validate_adapter_entry_path("web plugin runtime entry", &rt.entry)?;
        return Ok(Some(rt.clone()));
    }
    if let Some(rt) = manifest.web_runtime.as_ref() {
        validate_adapter_entry_path("web plugin runtime entry", &rt.entry)?;
        return Ok(Some(rt.clone()));
    }
    if let Some(entry) = section
        .and_then(|s| s.entry.as_deref())
        .or(manifest.web_entry.as_deref())
        .and_then(|v| clean_opt(Some(v)))
    {
        validate_adapter_entry_path("web plugin entry", &entry)?;
        return Ok(Some(node_runtime_for_entry(entry, Vec::new())));
    }
    Ok(adapter_execution_runtime(manifest))
}

fn node_runtime_for_entry(entry: String, args: Vec<String>) -> ConversationAdapterRuntime {
    ConversationAdapterRuntime {
        kind: ConversationAdapterRuntimeKind::Node,
        entry,
        args,
        version: Some(LEGACY_JAVASCRIPT_COMMAND_NODE_VERSION.to_string()),
    }
}

fn resolve_program_if_bare(invocation: &mut AdapterCommandInvocation) -> InfraResult<()> {
    if invocation.program.components().count() == 1 {
        let name = invocation.program.to_string_lossy().to_string();
        invocation.program =
            crate::backend::infrastructure::host_process::resolve_host_executable(&name)
                .ok_or_else(|| {
                    InfraError::external(format!("web plugin runtime program not found: {name}"))
                })?;
    }
    Ok(())
}

fn collect_domains(
    top_domains: &[String],
    section: Option<&WebPluginManifestSection>,
) -> Vec<String> {
    let raw = section
        .map(|s| s.target_domains.as_slice())
        .filter(|d| !d.is_empty())
        .unwrap_or(top_domains);
    normalize_domains(raw)
}

fn normalize_domains(raw: &[String]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for item in raw {
        let trimmed = item.trim().to_ascii_lowercase();
        if !trimmed.is_empty() {
            set.insert(trimmed);
        }
    }
    set.into_iter().collect()
}

fn parse_capabilities(
    section_caps: Option<&[String]>,
    web_caps: &[String],
    adapter_caps: &[String],
) -> BTreeSet<WebPluginCapability> {
    let mut out = BTreeSet::new();
    let candidate = section_caps
        .filter(|c| !c.is_empty())
        .unwrap_or(if !web_caps.is_empty() {
            web_caps
        } else {
            adapter_caps
        });
    for raw in candidate {
        if let Some(cap) = WebPluginCapability::parse(raw) {
            out.insert(cap);
        }
    }
    if out.is_empty() {
        out.insert(WebPluginCapability::Login);
        out.insert(WebPluginCapability::Whoami);
        out.insert(WebPluginCapability::Sync);
    }
    out
}

fn parse_modes(section_modes: Option<&[String]>, top_modes: &[String]) -> BTreeSet<WebPluginMode> {
    let mut out = BTreeSet::new();
    let candidate = section_modes.filter(|m| !m.is_empty()).unwrap_or(top_modes);
    for raw in candidate {
        if let Some(mode) = WebPluginMode::parse(raw) {
            out.insert(mode);
        }
    }
    if out.is_empty() {
        out.insert(WebPluginMode::Http);
        out.insert(WebPluginMode::Headless);
        out.insert(WebPluginMode::Interactive);
    }
    out
}

fn clean_opt(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;
