/* @vitest-environment jsdom */

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TaskCenterProvider } from "../../../app/backgroundTasks/TaskCenterProvider";
import { I18nProvider, useI18n } from "../../../i18n/I18nProvider";
import { defaultSettings } from "../../../store/settings/settingsSchema";
import type {
  AccountView,
  SystemBrowserProfileView,
} from "../../../types/accounts";
import type { TaskView } from "../../../types/taskCenter";
import { useNotificationStore } from "../../../store/notifications/notificationStore";
import { WebAccountAddWizard } from "./WebAccountAddWizard";

const taskUpdatedListenerRef = vi.hoisted(() => ({
  callback: null as null | ((task: TaskView) => void),
}));

vi.mock("../../../services/accounts", async () => {
  const actual = await vi.importActual<
    typeof import("../../../services/accounts")
  >("../../../services/accounts");
  return {
    importWebAccountFromBrowserProfile: vi.fn(),
    importWebAccountFromManualInput: vi.fn(),
    listSystemBrowserProfiles: vi.fn(),
    startWebAccountLogin: vi.fn(),
    // 保留真实守卫实现，确保组件用真实窄化逻辑消费任务结果。
    decodeWebAccountLoginResult: actual.decodeWebAccountLoginResult,
  };
});

vi.mock("../../../services/taskCenterService", () => ({
  cancelPublicTask: vi.fn(),
  clearTerminalTasks: vi.fn(),
  listPublicTasks: vi.fn(),
  retryPublicTask: vi.fn(),
  subscribeTaskUpdated: (callback: (task: TaskView) => void) => {
    taskUpdatedListenerRef.callback = callback;
    return Promise.resolve(() => {
      if (taskUpdatedListenerRef.callback === callback) {
        taskUpdatedListenerRef.callback = null;
      }
    });
  },
}));

vi.mock("../../../store/settings/useAppSettings", async () => {
  const actual = await vi.importActual<
    typeof import("../../../store/settings/useAppSettings")
  >("../../../store/settings/useAppSettings");
  return {
    ...actual,
    useAppSettings: () => ({
      resetSettings: vi.fn(),
      retrySave: vi.fn(),
      setColumnLayout: vi.fn(),
      setColumnLayoutAsync: vi.fn(),
      settings: defaultSettings,
      settingsError: null,
      settingsLoaded: true,
      storageInfo: {},
      updateSetting: vi.fn(),
    }),
  };
});

import {
  importWebAccountFromBrowserProfile,
  importWebAccountFromManualInput,
  listSystemBrowserProfiles,
  startWebAccountLogin,
} from "../../../services/accounts";
import {
  cancelPublicTask,
  listPublicTasks,
} from "../../../services/taskCenterService";

const startLoginMock = vi.mocked(startWebAccountLogin);
const listProfilesMock = vi.mocked(listSystemBrowserProfiles);
const importBrowserMock = vi.mocked(importWebAccountFromBrowserProfile);
const importManualMock = vi.mocked(importWebAccountFromManualInput);
const listTasksMock = vi.mocked(listPublicTasks);
const cancelTaskMock = vi.mocked(cancelPublicTask);

function makeAccount(id: string): AccountView {
  return {
    account: {
      id,
      domain: "web",
      provider: "openai",
      auth_type: "browser_profile",
      display_name: `Account ${id}`,
      account_identifier: `${id}@example.com`,
      avatar_url: null,
      status: "active",
      last_verified_at: null,
      expires_at: null,
      last_error_code: null,
      last_error_message: null,
      metadata_json: null,
      created_at: "2026-11-25T09:00:00Z",
      updated_at: "2026-11-25T10:00:00Z",
    },
    web_sync: {
      account_id: id,
      site_id: "chatgpt-web",
      browser_engine: "chrome",
      browser_binary_stored_path: null,
      profile_stored_path: `/tmp/${id}`,
      source_id: `src-${id}`,
      keep_alive_enabled: false,
      keep_alive_interval_hours: 24,
      last_synced_at: null,
    },
  };
}

function makeTask(overrides: Partial<TaskView> = {}): TaskView {
  return {
    id: "task-login",
    kind: "webaccountlogin",
    title: "Login",
    state: "running",
    stages: [],
    metrics: [],
    failures: [],
    capabilities: { cancellable: true, retryable: false, clearable: false },
    revision: 1,
    ...overrides,
  };
}

function makeProfile(
  overrides: Partial<SystemBrowserProfileView> = {},
): SystemBrowserProfileView {
  return {
    browser_engine: "chrome",
    profile_id: "Default",
    profile_name: "Personal",
    account_email: "personal@gmail.com",
    avatar_hint: null,
    is_default_browser: true,
    is_last_used: true,
    ...overrides,
  };
}

function Harness({
  onCompleted = vi.fn(),
}: {
  onCompleted?: () => void | Promise<void>;
}) {
  const { t } = useI18n();
  return (
    <WebAccountAddWizard
      onClose={vi.fn()}
      onCompleted={onCompleted}
      open
      t={t}
    />
  );
}

let queryClient: QueryClient;

function renderWizard(props: Parameters<typeof Harness>[0] = {}) {
  return render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider>
        <TaskCenterProvider>
          <Harness {...props} />
        </TaskCenterProvider>
      </I18nProvider>
    </QueryClientProvider>,
  );
}

async function flush() {
  await act(async () => {
    await Promise.resolve();
  });
}

function createMockLocalStorage(): Storage {
  const values = new Map<string, string>();
  return {
    get length() {
      return values.size;
    },
    clear: () => values.clear(),
    getItem: (key: string) => values.get(key) ?? null,
    key: (index: number) => Array.from(values.keys())[index] ?? null,
    removeItem: (key: string) => {
      values.delete(key);
    },
    setItem: (key: string, value: string) => {
      values.set(key, value);
    },
  };
}

describe("WebAccountAddWizard", () => {
  beforeEach(() => {
    useNotificationStore.getState().clear();
    vi.stubGlobal("localStorage", createMockLocalStorage());
    localStorage.setItem("assetiweave.locale", "zh");
    queryClient = new QueryClient({
      defaultOptions: {
        queries: { retry: false, gcTime: 0, staleTime: 0 },
      },
    });
    taskUpdatedListenerRef.callback = null;
    startLoginMock.mockReset();
    listProfilesMock.mockReset();
    importBrowserMock.mockReset();
    importManualMock.mockReset();
    listTasksMock.mockReset().mockResolvedValue([]);
    cancelTaskMock
      .mockReset()
      .mockResolvedValue(makeTask({ state: "canceled" }));
  });

  afterEach(() => {
    useNotificationStore.getState().clear();
    cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("starts a browser login, follows the task center and reports success once", async () => {
    const onCompleted = vi.fn();
    startLoginMock.mockResolvedValue(makeTask({ id: "task-login" }));

    renderWizard({ onCompleted });

    fireEvent.click(screen.getByRole("button", { name: "启动登录" }));
    await flush();

    expect(startLoginMock).toHaveBeenCalledWith({ site_id: "chatgpt-web" });
    // 等待态尚不知道锁定内核，文案必须中性、不得写死 Chrome。
    expect(screen.getByText(/请在弹出的浏览器窗口中完成登录/)).toBeDefined();
    expect(screen.queryByText(/请在弹出的 Chrome 窗口中完成登录/)).toBeNull();
    expect(onCompleted).not.toHaveBeenCalled();

    await waitFor(() => {
      expect(listTasksMock).toHaveBeenCalledTimes(1);
      expect(taskUpdatedListenerRef.callback).not.toBeNull();
    });
    await flush();
    const succeeded = makeTask({
      id: "task-login",
      state: "succeeded",
      result: { account: makeAccount("acc-9"), created: true },
    });
    await act(async () => {
      taskUpdatedListenerRef.callback?.(succeeded);
    });
    // 任务中心可能重复推送同一终态快照，结果只处理一次。
    await act(async () => {
      taskUpdatedListenerRef.callback?.({ ...succeeded, revision: 2 });
    });

    await waitFor(() => expect(onCompleted).toHaveBeenCalledTimes(1));
    expect(screen.getByText("登录成功，账号已加入列表。")).toBeDefined();
    expect(screen.getByText("acc-9@example.com")).toBeDefined();
  });

  it("shows a gentle warning when the login task result is unrecognizable", async () => {
    const onCompleted = vi.fn();
    startLoginMock.mockResolvedValue(makeTask({ id: "task-login" }));

    renderWizard({ onCompleted });

    fireEvent.click(screen.getByRole("button", { name: "启动登录" }));
    await flush();

    await waitFor(() => expect(taskUpdatedListenerRef.callback).not.toBeNull());
    const succeededWithBadResult = makeTask({
      id: "task-login",
      state: "succeeded",
      // 契约漂移：account 缺失，旧代码的 unchecked cast 会在此 TypeError。
      result: { account: null, created: true },
    });
    await act(async () => {
      taskUpdatedListenerRef.callback?.(succeededWithBadResult);
    });

    const warningNode = await screen.findByText("登录结果不可识别，请重试。");
    expect(warningNode).toBeDefined();
    expect(warningNode.className).toContain("text-status-conflict");
    expect(warningNode.className).not.toContain("status-warning");
    expect(screen.queryByText("登录成功，账号已加入列表。")).toBeNull();
    // 任务已完成，仍应触发刷新回调。
    expect(onCompleted).toHaveBeenCalledTimes(1);
  });

  it("resets login tab on terminal task failure without pushing duplicate top-right errors, while submit failures notify top-right", async () => {
    startLoginMock.mockResolvedValueOnce(makeTask({ id: "task-login" }));

    renderWizard();

    fireEvent.click(screen.getByRole("button", { name: "启动登录" }));
    await flush();

    await waitFor(() => expect(taskUpdatedListenerRef.callback).not.toBeNull());
    await act(async () => {
      taskUpdatedListenerRef.callback?.(
        makeTask({
          id: "task-login",
          state: "failed",
          error_summary: "browser closed unexpectedly",
        }),
      );
    });

    await waitFor(() =>
      expect(screen.getByRole("button", { name: "启动登录" })).toBeDefined(),
    );
    expect(useNotificationStore.getState().notifications).toEqual([]);

    startLoginMock.mockRejectedValueOnce(new Error("cannot launch browser"));
    fireEvent.click(screen.getByRole("button", { name: "启动登录" }));

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        tone: "error",
        message: "cannot launch browser",
      });
    });
  });

  it("cancels the running login task", async () => {
    startLoginMock.mockResolvedValue(makeTask({ id: "task-login" }));
    cancelTaskMock.mockResolvedValue(makeTask({ state: "canceled" }));

    renderWizard();

    fireEvent.click(screen.getByRole("button", { name: "启动登录" }));
    await flush();

    fireEvent.click(
      within(screen.getByRole("status")).getByRole("button", { name: "取消" }),
    );
    await flush();

    expect(cancelTaskMock).toHaveBeenCalledWith("task-login");
    expect(screen.getByRole("button", { name: "启动登录" })).toBeDefined();
  });

  it("enumerates browser profiles only once when the import tab is revisited", async () => {
    listProfilesMock.mockResolvedValue([makeProfile()]);

    renderWizard();

    fireEvent.click(
      screen.getByRole("button", { name: /从 Chrome 或 Edge 导入/ }),
    );
    await flush();

    expect(listProfilesMock).toHaveBeenCalledTimes(1);
    expect(importBrowserMock).not.toHaveBeenCalled();
    expect(screen.getByText("Personal")).toBeDefined();
    expect(screen.getByText("personal@gmail.com")).toBeDefined();

    fireEvent.click(screen.getByRole("button", { name: /浏览器登录/ }));
    fireEvent.click(
      screen.getByRole("button", { name: /从 Chrome 或 Edge 导入/ }),
    );
    await flush();

    expect(listProfilesMock).toHaveBeenCalledTimes(1);
  });

  it("imports the selected profile and retries only the failed sites", async () => {
    const onCompleted = vi.fn();
    listProfilesMock.mockResolvedValue([makeProfile()]);
    importBrowserMock.mockResolvedValue({
      browser_engine: "chrome",
      profile_id: "Default",
      items: [
        {
          site_id: "chatgpt-web",
          status: "created",
          account: makeAccount("acc-3"),
          retryable: false,
        },
        {
          site_id: "gemini-web",
          status: "failed",
          error_code: "cookie_missing",
          error_message: "cookie missing",
          recovery_hint: "re-login in Chrome",
          retryable: true,
        },
      ],
      created_count: 1,
      merged_count: 0,
      failed_count: 1,
    });

    renderWizard({ onCompleted });

    fireEvent.click(
      screen.getByRole("button", { name: /从 Chrome 或 Edge 导入/ }),
    );
    await flush();

    fireEvent.click(screen.getByRole("button", { name: "开始导入" }));

    await waitFor(() => {
      expect(importBrowserMock).toHaveBeenCalledTimes(1);
    });
    expect(importBrowserMock).toHaveBeenCalledWith({
      browser_engine: "chrome",
      profile_id: "Default",
      site_ids: ["chatgpt-web", "gemini-web", "qwen-web"],
      keep_alive_enabled: false,
    });
    await waitFor(() => expect(onCompleted).toHaveBeenCalledTimes(1));
    expect(
      await screen.findByText("部分站点导入失败，可重试失败的站点。"),
    ).toBeDefined();
    expect(screen.getByText("cookie missing")).toBeDefined();
    expect(screen.getByText("re-login in Chrome")).toBeDefined();

    importBrowserMock.mockResolvedValue({
      browser_engine: "chrome",
      profile_id: "Default",
      items: [
        {
          site_id: "gemini-web",
          status: "merged",
          account: makeAccount("acc-gemini"),
          retryable: false,
        },
      ],
      created_count: 0,
      merged_count: 1,
      failed_count: 0,
    });

    fireEvent.click(screen.getByRole("button", { name: "重试失败站点" }));

    await waitFor(() => {
      expect(importBrowserMock).toHaveBeenCalledTimes(2);
    });
    expect(importBrowserMock).toHaveBeenLastCalledWith({
      browser_engine: "chrome",
      profile_id: "Default",
      site_ids: ["gemini-web"],
      keep_alive_enabled: false,
    });
  });

  it("shows the authorization hint and routes permission-denied import errors to global notifications without an inline alert", async () => {
    listProfilesMock.mockResolvedValue([makeProfile()]);
    importBrowserMock.mockRejectedValue(
      new Error("permission denied while reading Chromium cookies (EPERM)"),
    );

    renderWizard();

    fireEvent.click(
      screen.getByRole("button", { name: /从 Chrome 或 Edge 导入/ }),
    );
    await flush();

    expect(
      screen.getByText("导入时可能触发一次系统读取授权，请在系统弹窗中允许。"),
    ).toBeDefined();
    expect(importBrowserMock).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "开始导入" }));

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]?.tone).toBe("error");
      expect(notifications[0]?.message).toContain(
        "permission denied while reading Chromium cookies (EPERM)",
      );
      expect(notifications[0]?.message).toContain(
        "系统拒绝读取浏览器数据，请在系统设置中授权后重试。",
      );
    });
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).queryByRole("alert")).toBeNull();
  });

  it("routes browser profile enumeration errors to global notifications without inline alerts or empty state", async () => {
    listProfilesMock.mockRejectedValueOnce(new Error("profile scan failed"));

    renderWizard();

    fireEvent.click(
      screen.getByRole("button", { name: /从 Chrome 或 Edge 导入/ }),
    );
    await flush();

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        tone: "error",
        message: "profile scan failed",
      });
    });
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).queryByRole("alert")).toBeNull();
    expect(screen.queryByText("未检测到 Chrome 或 Edge 配置文件。")).toBeNull();
  });

  it("rejects masked manual credentials inline without calling the service", async () => {
    renderWizard();

    fireEvent.click(
      screen.getByRole("button", { name: /手动粘贴 Cookie 或 cURL/ }),
    );
    auditTextarea("cookie: abc•••def");
    fireEvent.click(screen.getByRole("button", { name: "导入账号" }));
    await flush();

    expect(screen.getByText("输入内容已脱敏，请粘贴原始凭据。")).toBeDefined();
    expect(importManualMock).not.toHaveBeenCalled();
    expect(useNotificationStore.getState().notifications).toEqual([]);
  });

  it("routes backend manual import errors to global notifications without an inline error box", async () => {
    importManualMock.mockRejectedValue(
      new Error("unrecognized credential format"),
    );

    renderWizard();

    fireEvent.click(
      screen.getByRole("button", { name: /手动粘贴 Cookie 或 cURL/ }),
    );
    auditTextarea("curl 'https://chatgpt.com'");
    fireEvent.click(screen.getByRole("button", { name: "导入账号" }));

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]?.tone).toBe("error");
      expect(notifications[0]?.message).toContain(
        "unrecognized credential format",
      );
      expect(notifications[0]?.message).toContain("无法识别输入格式");
    });
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).queryByRole("alert")).toBeNull();
  });

  it("imports manual credentials, notifies and clears the input", async () => {
    const onCompleted = vi.fn();
    importManualMock.mockResolvedValue({
      account: makeAccount("acc-5"),
      created: true,
      format: "curl",
    });

    renderWizard({ onCompleted });

    fireEvent.click(
      screen.getByRole("button", { name: /手动粘贴 Cookie 或 cURL/ }),
    );
    const textarea = auditTextarea("curl 'https://chatgpt.com'");
    fireEvent.click(screen.getByRole("button", { name: "导入账号" }));

    await waitFor(() => {
      expect(importManualMock).toHaveBeenCalledWith({
        site_id: "chatgpt-web",
        input: "curl 'https://chatgpt.com'",
      });
      expect(onCompleted).toHaveBeenCalledTimes(1);
    });
    expect(useNotificationStore.getState().notifications[0]).toMatchObject({
      tone: "success",
      message: "已导入账号 acc-5@example.com。",
    });
    expect((textarea as HTMLTextAreaElement).value).toBe("");
  });
});

function auditTextarea(value: string): HTMLElement {
  const textarea = screen.getByRole("textbox");
  fireEvent.change(textarea, { target: { value } });
  return textarea;
}
