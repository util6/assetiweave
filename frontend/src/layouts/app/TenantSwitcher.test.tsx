/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import type { ComponentProps } from "react";
import { useState } from "react";
import {
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
  vi,
} from "vitest";
import { NotificationBanner } from "../../components/notifications/NotificationBanner";
import { I18nProvider } from "../../i18n/I18nProvider";
import { useNotificationStore } from "../../store/notifications/notificationStore";
import { appSettingsKey } from "../../store/settings/settingsQueries";
import { defaultSettings } from "../../store/settings/settingsSchema";
import type { Tenant } from "../../types";
import { TenantSwitcher, TenantSwitcherDialog } from "./TenantSwitcher";

function createTestQueryClient() {
  const client = new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        staleTime: Infinity,
      },
    },
  });
  client.setQueryData(appSettingsKey, {
    config_dir: "/tmp/config",
    config_path: "/tmp/config/settings.json",
    conversation_adapter_dir: "/tmp/adapters",
    settings: defaultSettings,
  });
  return client;
}

beforeEach(() => {
  useNotificationStore.getState().clear();
});

afterEach(() => {
  cleanup();
  useNotificationStore.getState().clear();
});

describe("TenantSwitcher", () => {
  beforeAll(() => {
    window.HTMLElement.prototype.hasPointerCapture = vi.fn();
    window.HTMLElement.prototype.setPointerCapture = vi.fn();
    window.HTMLElement.prototype.releasePointerCapture = vi.fn();
    window.HTMLElement.prototype.scrollIntoView = vi.fn();
  });

  const defaultTenant = tenant("default", "Default Workspace");
  const clientTenant = tenant("client-a", "Client A");

  it("switches tenants from the selector", () => {
    const onSwitchTenant = vi.fn().mockResolvedValue(clientTenant);

    renderTenantManager({ onSwitchTenant });

    fireEvent.click(screen.getByRole("button", { name: "Tenants" }));
    const select = screen.getByRole("combobox", { name: "Switch tenant" });
    fireEvent.keyDown(select, { key: "ArrowDown" });
    fireEvent.click(screen.getByRole("option", { name: "Client A" }));

    expect(onSwitchTenant).toHaveBeenCalledWith("client-a");
  });

  it("creates an active tenant from the dialog", async () => {
    const onCreateTenant = vi.fn().mockResolvedValue(clientTenant);

    renderTenantManager({ onCreateTenant });
    fireEvent.click(screen.getByRole("button", { name: "Tenants" }));
    fireEvent.change(screen.getByLabelText("Tenant name *"), {
      target: { value: "Client A" },
    });
    fireEvent.change(screen.getByLabelText("Tenant slug"), {
      target: { value: "client-a" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Create tenant" }));

    await waitFor(() =>
      expect(onCreateTenant).toHaveBeenCalledWith({
        name: "Client A",
        set_active: true,
        slug: "client-a",
      }),
    );
  });

  it("renders the tenant dialog outside the side rail trigger container", () => {
    renderTenantManager();

    fireEvent.click(
      within(screen.getByTestId("side-rail-action")).getByRole("button", {
        name: "Tenants",
      }),
    );

    expect(
      within(screen.getByTestId("side-rail-action")).queryByRole("dialog"),
    ).toBeNull();
    expect(screen.getByRole("dialog")).not.toBeNull();
  });

  it("uses the side rail trigger as the permanent entry point", () => {
    const { rerender } = renderTenantSwitcher();

    expect(
      screen.getByRole("button", { name: "Tenants" }).getAttribute("title"),
    ).toBe("Tenants: Default Workspace");
    expect(screen.queryByText("Default Workspace")).toBeNull();

    rerender(
      <I18nProvider>
        <TenantSwitcher
          activeTenant={defaultTenant}
          busy={false}
          expanded
          loading={false}
          onOpen={vi.fn()}
          open={false}
        />
      </I18nProvider>,
    );

    expect(screen.getByRole("button", { name: "Tenants" })).not.toBeNull();
    expect(screen.getByText("Default Workspace")).not.toBeNull();
  });

  it("broadcasts switch tenant failures to NotificationBanner without rendering inline alerts", async () => {
    const onSwitchTenant = vi
      .fn()
      .mockRejectedValue(new Error("switch tenant failed"));

    renderTenantManager({ onSwitchTenant });

    fireEvent.click(screen.getByRole("button", { name: "Tenants" }));
    const select = screen.getByRole("combobox", { name: "Switch tenant" });
    fireEvent.keyDown(select, { key: "ArrowDown" });
    fireEvent.click(screen.getByRole("option", { name: "Client A" }));

    const region = await screen.findByRole("region", {
      name: "Notifications",
      hidden: true,
    });
    expect(region.textContent).toContain("switch tenant failed");
    expect(within(screen.getByRole("dialog")).queryByRole("alert")).toBeNull();
  });

  it("broadcasts create tenant failures to NotificationBanner and uses legal status-remove token for required asterisk", async () => {
    const onCreateTenant = vi
      .fn()
      .mockRejectedValue(new Error("duplicate tenant slug"));

    renderTenantManager({ onCreateTenant });

    fireEvent.click(screen.getByRole("button", { name: "Tenants" }));
    const dialog = screen.getByRole("dialog");
    const asterisk = within(dialog).getByText("*");
    expect(asterisk.className).toContain("text-status-remove");
    expect(asterisk.className).not.toContain("text-status-danger");

    fireEvent.change(screen.getByLabelText("Tenant name *"), {
      target: { value: "Client B" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Create tenant" }));

    const region = await screen.findByRole("region", {
      name: "Notifications",
      hidden: true,
    });
    expect(region.textContent).toContain("duplicate tenant slug");
    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(within(screen.getByRole("dialog")).queryByRole("alert")).toBeNull();
  });

  it("broadcasts external error prop changes to NotificationBanner without inline alerts or duplicate broadcasts on unchanged rerenders", async () => {
    const queryClient = createTestQueryClient();
    const renderTree = (error: string | null) => (
      <QueryClientProvider client={queryClient}>
        <I18nProvider>
          <TenantSwitcherDialog
            activeTenant={defaultTenant}
            busy={false}
            error={error}
            loading={false}
            onClose={vi.fn()}
            onCreateTenant={vi.fn().mockResolvedValue(defaultTenant)}
            onSwitchTenant={vi.fn().mockResolvedValue(defaultTenant)}
            tenants={[defaultTenant, clientTenant]}
          />
          <NotificationBanner />
        </I18nProvider>
      </QueryClientProvider>
    );

    const { rerender } = render(renderTree("failed to load tenants"));

    const region = await screen.findByRole("region", {
      name: "Notifications",
      hidden: true,
    });
    expect(region.textContent).toContain("failed to load tenants");
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).queryByRole("alert")).toBeNull();
    expect(within(dialog).queryByText("failed to load tenants")).toBeNull();

    useNotificationStore.getState().clear();
    rerender(renderTree("failed to load tenants"));
    expect(useNotificationStore.getState().notifications).toEqual([]);

    rerender(renderTree(null));
    rerender(renderTree("failed to load tenants"));

    await waitFor(() => {
      expect(useNotificationStore.getState().notifications).toHaveLength(1);
      expect(useNotificationStore.getState().notifications[0]).toMatchObject({
        tone: "error",
        message: "failed to load tenants",
        dedupeKey: "tenant-switcher-error",
      });
    });
  });

  function renderTenantSwitcher(
    overrides: Partial<ComponentProps<typeof TenantSwitcher>> = {},
  ) {
    return render(
      <I18nProvider>
        <TenantSwitcher
          activeTenant={defaultTenant}
          busy={false}
          loading={false}
          onOpen={vi.fn()}
          open={false}
          {...overrides}
        />
      </I18nProvider>,
    );
  }

  function renderTenantManager(
    overrides: Partial<ComponentProps<typeof TenantSwitcherDialog>> = {},
  ) {
    const queryClient = createTestQueryClient();
    function Fixture() {
      const [open, setOpen] = useState(false);
      return (
        <QueryClientProvider client={queryClient}>
          <I18nProvider>
            <aside data-testid="side-rail-action">
              <TenantSwitcher
                activeTenant={defaultTenant}
                busy={false}
                loading={false}
                onOpen={() => setOpen(true)}
                open={open}
              />
            </aside>
            <main data-testid="main-content-dialog-root">
              {open ? (
                <TenantSwitcherDialog
                  activeTenant={defaultTenant}
                  busy={false}
                  error={null}
                  loading={false}
                  onClose={() => setOpen(false)}
                  onCreateTenant={vi.fn().mockResolvedValue(defaultTenant)}
                  onSwitchTenant={vi.fn().mockResolvedValue(defaultTenant)}
                  tenants={[defaultTenant, clientTenant]}
                  {...overrides}
                />
              ) : null}
            </main>
            <NotificationBanner />
          </I18nProvider>
        </QueryClientProvider>
      );
    }

    return render(<Fixture />);
  }
});

function tenant(id: string, name: string): Tenant {
  return {
    id,
    slug: id,
    name,
    kind: "local_workspace",
    status: "active",
    created_at: "2026-06-27T00:00:00Z",
    updated_at: "2026-06-27T00:00:00Z",
  };
}
