import { create, type StoreApi, type UseBoundStore } from "zustand";
import type { TranslationKey, TranslationParams } from "../../i18n/messages";

export const STARTUP_NOTIFICATION_ID = "mvp-notification-outlet";
export const MAX_VISIBLE_NOTIFICATIONS = 3;
export const DEFAULT_INFO_DURATION_MS = 4000;
export const DEFAULT_ALERT_DURATION_MS = 8000;

export type NotificationTone = "success" | "info" | "warning" | "error";

export type NotificationAction = (
  | { label: string; labelKey?: never; labelParams?: never }
  | { label?: never; labelKey: TranslationKey; labelParams?: TranslationParams }
) & {
  onClick: () => void | Promise<void>;
};

export interface NotificationOptions {
  id?: string;
  dedupeKey?: string;
  durationMs?: number;
  action?: NotificationAction;
}

export interface NotificationContent {
  message?: string;
  messageKey?: TranslationKey;
  messageParams?: TranslationParams;
}

export type NotificationToneInput = NotificationContent & NotificationOptions;

export type NotificationInput = NotificationToneInput & {
  tone: NotificationTone;
};

export type NotificationMessage = NotificationInput & {
  id: string;
};

export type NotificationRecord = NotificationMessage & {
  durationMs: number;
  createdAt: number;
  updatedAt: number;
  revision: number;
};

export interface NotificationStoreState {
  notifications: NotificationRecord[];
  push: (input: NotificationInput) => string;
  dismiss: (id: string) => void;
  dismissByDedupeKey: (dedupeKey: string) => void;
  clear: () => void;
}

let notificationSequence = 0;

function createNotificationId(now: number): string {
  notificationSequence += 1;
  return `notification-${notificationSequence}-${now}`;
}

function normalizeDedupeKey(dedupeKey: string | undefined): string | undefined {
  return typeof dedupeKey === "string" && dedupeKey.length > 0
    ? dedupeKey
    : undefined;
}

export function resolveNotificationDurationMs(
  input: Pick<NotificationInput, "tone" | "durationMs" | "action">,
): number {
  if (
    typeof input.durationMs === "number" &&
    Number.isFinite(input.durationMs)
  ) {
    return Math.max(0, input.durationMs);
  }
  if (input.action || input.tone === "warning" || input.tone === "error") {
    return DEFAULT_ALERT_DURATION_MS;
  }
  return DEFAULT_INFO_DURATION_MS;
}

function buildRecordFields(
  input: NotificationInput,
  dedupeKey: string | undefined,
): Omit<
  NotificationRecord,
  "id" | "durationMs" | "createdAt" | "updatedAt" | "revision"
> {
  return {
    tone: input.tone,
    ...(input.message !== undefined ? { message: input.message } : {}),
    ...(input.messageKey !== undefined ? { messageKey: input.messageKey } : {}),
    ...(input.messageParams !== undefined
      ? { messageParams: input.messageParams }
      : {}),
    ...(input.action !== undefined ? { action: input.action } : {}),
    ...(dedupeKey !== undefined ? { dedupeKey } : {}),
  };
}

export const useNotificationStore: UseBoundStore<
  StoreApi<NotificationStoreState>
> = create<NotificationStoreState>()((set) => ({
  notifications: [],
  push: (input) => {
    const now = Date.now();
    const normalizedDedupeKey = normalizeDedupeKey(input.dedupeKey);
    let resolvedId = input.id ?? "";

    set((state) => {
      const existingIndex = state.notifications.findIndex(
        (item) =>
          (normalizedDedupeKey !== undefined &&
            item.dedupeKey === normalizedDedupeKey) ||
          (input.id !== undefined && item.id === input.id),
      );

      if (existingIndex !== -1) {
        const existing = state.notifications[existingIndex];
        resolvedId = input.id ?? existing.id;
        const nextRecord: NotificationRecord = {
          id: resolvedId,
          ...buildRecordFields(
            input,
            normalizedDedupeKey ?? existing.dedupeKey,
          ),
          durationMs: resolveNotificationDurationMs(input),
          createdAt: existing.createdAt,
          updatedAt: now,
          revision: existing.revision + 1,
        };
        const nextNotifications = [...state.notifications];
        nextNotifications[existingIndex] = nextRecord;
        return { notifications: nextNotifications };
      }

      resolvedId = input.id ?? createNotificationId(now);
      const nextRecord: NotificationRecord = {
        id: resolvedId,
        ...buildRecordFields(input, normalizedDedupeKey),
        durationMs: resolveNotificationDurationMs(input),
        createdAt: now,
        updatedAt: now,
        revision: 1,
      };
      return {
        notifications: [nextRecord, ...state.notifications].slice(
          0,
          MAX_VISIBLE_NOTIFICATIONS,
        ),
      };
    });

    return resolvedId;
  },
  dismiss: (id) =>
    set((state) => {
      const next = state.notifications.filter((item) => item.id !== id);
      return next.length === state.notifications.length
        ? state
        : { notifications: next };
    }),
  dismissByDedupeKey: (dedupeKey) =>
    set((state) => {
      const normalized = normalizeDedupeKey(dedupeKey);
      if (!normalized) {
        return state;
      }
      const next = state.notifications.filter(
        (item) => item.dedupeKey !== normalized,
      );
      return next.length === state.notifications.length
        ? state
        : { notifications: next };
    }),
  clear: () =>
    set((state) =>
      state.notifications.length === 0 ? state : { notifications: [] },
    ),
}));

function normalizeToneInput(
  tone: NotificationTone,
  messageOrInput: string | NotificationToneInput,
  options?: NotificationOptions,
): NotificationInput {
  if (typeof messageOrInput === "string") {
    return {
      ...options,
      message: messageOrInput,
      tone,
    };
  }
  return {
    ...messageOrInput,
    ...options,
    tone,
  };
}

export const notify = {
  show: (input: NotificationInput): string =>
    useNotificationStore.getState().push(input),
  success: (
    messageOrInput: string | NotificationToneInput,
    options?: NotificationOptions,
  ): string =>
    useNotificationStore
      .getState()
      .push(normalizeToneInput("success", messageOrInput, options)),
  info: (
    messageOrInput: string | NotificationToneInput,
    options?: NotificationOptions,
  ): string =>
    useNotificationStore
      .getState()
      .push(normalizeToneInput("info", messageOrInput, options)),
  warning: (
    messageOrInput: string | NotificationToneInput,
    options?: NotificationOptions,
  ): string =>
    useNotificationStore
      .getState()
      .push(normalizeToneInput("warning", messageOrInput, options)),
  error: (
    messageOrInput: string | NotificationToneInput,
    options?: NotificationOptions,
  ): string =>
    useNotificationStore
      .getState()
      .push(normalizeToneInput("error", messageOrInput, options)),
  dismiss: (id: string): void => useNotificationStore.getState().dismiss(id),
  dismissByDedupeKey: (dedupeKey: string): void =>
    useNotificationStore.getState().dismissByDedupeKey(dedupeKey),
  clear: (): void => useNotificationStore.getState().clear(),
};
