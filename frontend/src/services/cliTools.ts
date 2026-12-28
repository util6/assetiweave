import { invoke } from "@tauri-apps/api/core";

export interface CliToolsStatus {
  bundled: boolean;
  installed: boolean;
  path_configured: boolean;
  update_available: boolean;
  install_dir: string;
  path_entry: string;
  shim_path: string;
  bundled_cli_path: string | null;
  bundled_engine_path?: string | null;
  installed_version: string | null;
  bundled_version: string | null;
  shadowed_by: string | null;
  managed_by: string | null;
  message: string;
}

export async function getCliToolsStatus(): Promise<CliToolsStatus> {
  return invoke<CliToolsStatus>("get_cli_tools_status");
}

export async function installCliTools(): Promise<CliToolsStatus> {
  return invoke<CliToolsStatus>("install_cli_tools");
}
