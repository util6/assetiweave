// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Translator } from "../../i18n/I18nProvider";
import type { CliToolsStatus } from "../../services/cliTools";
import { CliToolsInstallRow } from "./CliToolsInstallRow";

afterEach(() => {
  cleanup();
});

const t: Translator = (key, params) => {
  if (!params) return key;
  return `${key}:${JSON.stringify(params)}`;
};

function makeStatus(overrides: Partial<CliToolsStatus> = {}): CliToolsStatus {
  return {
    bundled: true,
    installed: true,
    path_configured: true,
    update_available: false,
    install_dir: "/Users/demo/.local/bin",
    path_entry: "/Users/demo/.local/bin",
    shim_path: "/Users/demo/.local/bin/aiwc",
    bundled_cli_path:
      "/Applications/AssetIWeave.app/Contents/Resources/bundled-cli/cli/aiwc",
    installed_version: "0.7.0",
    bundled_version: "0.7.0",
    shadowed_by: null,
    managed_by: "desktop",
    message: "aiwc is installed and reachable from PATH.",
    ...overrides,
  };
}

describe("CliToolsInstallRow", () => {
  it("renders ready state with installed version and repair action", () => {
    const onInstall = vi.fn();
    render(
      <CliToolsInstallRow
        installing={false}
        onInstall={onInstall}
        status={makeStatus()}
        t={t}
      />,
    );

    expect(screen.getByText("settings.cli.ready · v0.7.0")).toBeTruthy();
    expect(screen.getByText("~/.local/bin")).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "settings.cli.repair" }),
    );
    expect(onInstall).toHaveBeenCalledTimes(1);
  });

  it("renders shadowed_by conflict warning with abbreviated path", () => {
    const onInstall = vi.fn();
    render(
      <CliToolsInstallRow
        installing={false}
        onInstall={onInstall}
        status={makeStatus({
          path_configured: false,
          shadowed_by: "/Users/demo/custom-bin/aiwc",
        })}
        t={t}
      />,
    );

    expect(screen.getByText("settings.cli.shadowedTitle")).toBeTruthy();
    expect(
      screen.getByText(
        'settings.cli.shadowedHint:{"path":"~/custom-bin/aiwc"}',
      ),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "settings.cli.repair" }),
    ).toBeTruthy();
  });

  it("renders update-available state with version diff and syncUpdate button", () => {
    const onInstall = vi.fn();
    render(
      <CliToolsInstallRow
        installing={false}
        onInstall={onInstall}
        status={makeStatus({
          update_available: true,
          installed_version: "0.6.0",
          bundled_version: "0.7.0",
        })}
        t={t}
      />,
    );

    expect(screen.getByText("settings.cli.updateAvailable")).toBeTruthy();
    expect(screen.getByText("v0.6.0 → v0.7.0")).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "settings.cli.syncUpdate" }),
    );
    expect(onInstall).toHaveBeenCalledTimes(1);
  });

  it("renders installed-but-not-on-PATH state with repairPath button", () => {
    render(
      <CliToolsInstallRow
        installing={false}
        onInstall={vi.fn()}
        status={makeStatus({ path_configured: false })}
        t={t}
      />,
    );

    expect(screen.getByText("settings.cli.needsTerminalRestart")).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "settings.cli.repairPath" }),
    ).toBeTruthy();
  });

  it("renders not-installed and disables button when not bundled", () => {
    const { rerender } = render(
      <CliToolsInstallRow
        installing={false}
        onInstall={vi.fn()}
        status={makeStatus({ installed: false, path_configured: false })}
        t={t}
      />,
    );
    expect(screen.getByText("settings.cli.notInstalled")).toBeTruthy();
    const installBtn = screen.getByRole("button", {
      name: "settings.cli.install",
    }) as HTMLButtonElement;
    expect(installBtn.disabled).toBe(false);

    rerender(
      <CliToolsInstallRow
        installing={false}
        onInstall={vi.fn()}
        status={makeStatus({
          bundled: false,
          installed: false,
          path_configured: false,
        })}
        t={t}
      />,
    );
    expect(screen.getByText("settings.cli.notBundled")).toBeTruthy();
    expect(
      (
        screen.getByRole("button", {
          name: "settings.cli.install",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
  });
});
