/**
 * @file view.ts — Popup 视图（无重型前端框架依赖，纯 DOM 渲染）。
 */

import type { PopupRequest, PopupSnapshot } from "@/shared/messages";

export interface PopupActions {
  send(request: PopupRequest): Promise<void>;
}

const CONNECTION_LABEL: Record<PopupSnapshot["connection"], string> = {
  unpaired: "未配对",
  offline: "桌面端未启动",
  online: "已连接",
};

function element<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function formatTimestamp(value: string | null): string {
  if (!value) return "从未同步";
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date.toLocaleString();
}

export function renderPopup(
  root: HTMLElement,
  snapshot: PopupSnapshot,
  actions: PopupActions,
): void {
  root.replaceChildren();

  const header = element("header", "popup-header");
  header.append(element("h1", "popup-title", "AssetIWeave Web Companion"));
  header.append(
    element("span", `popup-status popup-status--${snapshot.connection}`, CONNECTION_LABEL[snapshot.connection]),
  );
  root.append(header);

  const settings = element("section", "popup-section");
  settings.append(element("h2", "popup-section-title", "本地桥接"));
  const portLabel = element("label", "popup-field");
  portLabel.append(element("span", "popup-field-label", "端口"));
  const portInput = element("input", "popup-input");
  portInput.type = "number";
  portInput.min = "1";
  portInput.max = "65535";
  portInput.value = String(snapshot.settings.port);
  portLabel.append(portInput);
  settings.append(portLabel);

  const intervalLabel = element("label", "popup-field");
  intervalLabel.append(element("span", "popup-field-label", "自动同步间隔（分钟，0 为关闭）"));
  const intervalInput = element("input", "popup-input");
  intervalInput.type = "number";
  intervalInput.min = "0";
  intervalInput.value = String(snapshot.settings.intervalMinutes);
  intervalLabel.append(intervalInput);
  settings.append(intervalLabel);

  const saveButton = element("button", "popup-button", "保存设置");
  saveButton.type = "button";
  saveButton.addEventListener("click", () => {
    void actions.send({
      type: "save-settings",
      settings: {
        port: Number(portInput.value) || snapshot.settings.port,
        intervalMinutes: Number(intervalInput.value) || 0,
      },
    });
  });
  settings.append(saveButton);
  root.append(settings);

  const pairing = element("section", "popup-section");
  pairing.append(element("h2", "popup-section-title", "配对"));
  if (snapshot.paired) {
    const unbind = element("button", "popup-button popup-button--danger", "解绑");
    unbind.type = "button";
    unbind.addEventListener("click", () => void actions.send({ type: "unpair" }));
    pairing.append(unbind);
  } else {
    const codeInput = element("input", "popup-input");
    codeInput.type = "text";
    codeInput.inputMode = "numeric";
    codeInput.placeholder = "1234-5678";
    codeInput.maxLength = 9;
    pairing.append(codeInput);
    const pairButton = element("button", "popup-button", "配对");
    pairButton.type = "button";
    pairButton.addEventListener("click", () => {
      const code = codeInput.value.trim();
      if (code) void actions.send({ type: "pair", code });
    });
    pairing.append(pairButton);
  }
  root.append(pairing);

  const accounts = element("section", "popup-section");
  accounts.append(element("h2", "popup-section-title", "已发现的 Gemini 账号"));
  const list = element("ul", "popup-account-list");
  if (snapshot.discoveredAccounts.length === 0) {
    list.append(element("li", "popup-account-empty", "暂无已登录账号"));
  } else {
    for (const account of snapshot.discoveredAccounts) {
      const item = element("li", "popup-account");
      item.append(element("span", "popup-account-name", account.display_name || account.account_identifier));
      item.append(element("span", "popup-account-id", account.account_identifier));
      list.append(item);
    }
  }
  accounts.append(list);
  root.append(accounts);

  const footer = element("section", "popup-section popup-section--footer");
  footer.append(element("p", "popup-last-sync", `最近同步：${formatTimestamp(snapshot.lastSyncAt)}`));
  if (snapshot.lastError) {
    footer.append(element("p", "popup-error", snapshot.lastError));
  }
  const syncNow = element("button", "popup-button popup-button--primary", "立即同步");
  syncNow.type = "button";
  syncNow.disabled = !snapshot.paired;
  syncNow.addEventListener("click", () => void actions.send({ type: "sync-now" }));
  footer.append(syncNow);
  root.append(footer);
}
