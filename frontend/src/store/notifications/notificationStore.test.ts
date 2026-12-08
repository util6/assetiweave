import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  DEFAULT_ALERT_DURATION_MS,
  DEFAULT_INFO_DURATION_MS,
  notify,
  useNotificationStore,
} from "./notificationStore";

describe("notificationStore", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-08T12:00:00.000Z"));
    useNotificationStore.getState().clear();
  });

  afterEach(() => {
    useNotificationStore.getState().clear();
    vi.useRealTimers();
  });

  it("pushes notifications via imperative helpers with tone-based default durations and dismisses/clears them", () => {
    const onAction = vi.fn();

    const successId = notify.success("Saved changes");
    const infoActionId = notify.info(
      { messageKey: "status.scanOk", messageParams: { count: 4 } },
      { action: { label: "Undo", onClick: onAction } },
    );
    const warningId = notify.warning("Watch out", { durationMs: 2500 });
    const itemsAfterThree = useNotificationStore.getState().notifications;

    expect(itemsAfterThree).toHaveLength(3);
    expect(itemsAfterThree[0]).toMatchObject({
      id: warningId,
      tone: "warning",
      message: "Watch out",
      durationMs: 2500,
    });
    expect(itemsAfterThree[1]).toMatchObject({
      id: infoActionId,
      tone: "info",
      messageKey: "status.scanOk",
      messageParams: { count: 4 },
      durationMs: DEFAULT_ALERT_DURATION_MS,
    });
    expect(itemsAfterThree[2]).toMatchObject({
      id: successId,
      tone: "success",
      message: "Saved changes",
      durationMs: DEFAULT_INFO_DURATION_MS,
    });

    notify.dismiss(infoActionId);
    expect(
      useNotificationStore.getState().notifications.map((n) => n.id),
    ).toEqual([warningId, successId]);

    const errorId = notify.error("Request failed");
    expect(useNotificationStore.getState().notifications[0]).toMatchObject({
      id: errorId,
      tone: "error",
      durationMs: DEFAULT_ALERT_DURATION_MS,
    });

    notify.clear();
    expect(useNotificationStore.getState().notifications).toEqual([]);
  });

  it("caps visible notifications at 3 newest entries and generates unique IDs at the same timestamp", () => {
    const id1 = notify.info("First");
    const id2 = notify.info("Second");
    const id3 = notify.success("Third");
    const id4 = notify.error("Fourth");

    expect(new Set([id1, id2, id3, id4]).size).toBe(4);
    const current = useNotificationStore.getState().notifications;
    expect(current).toHaveLength(3);
    expect(current.map((item) => item.id)).toEqual([id4, id3, id2]);
    expect(current.map((item) => item.message)).toEqual([
      "Fourth",
      "Third",
      "Second",
    ]);
  });

  it("updates notifications in-place by dedupeKey, clears stale fields, and supports dismissByDedupeKey", () => {
    const topId = notify.success("Top notice");
    const dedupedId = notify.info("Syncing...", { dedupeKey: "sync-job" });
    const bottomId = notify.warning("Bottom warning");

    vi.advanceTimersByTime(1000);

    const updatedId = notify.show({
      dedupeKey: "sync-job",
      tone: "error",
      messageKey: "status.scanError",
      messageParams: { message: "timeout" },
    });

    expect(updatedId).toBe(dedupedId);
    const list = useNotificationStore.getState().notifications;
    expect(list.map((item) => item.id)).toEqual([bottomId, dedupedId, topId]);
    expect(list[1]).toMatchObject({
      id: dedupedId,
      dedupeKey: "sync-job",
      tone: "error",
      messageKey: "status.scanError",
      messageParams: { message: "timeout" },
      durationMs: DEFAULT_ALERT_DURATION_MS,
      revision: 2,
    });
    expect(list[1].message).toBeUndefined();
    expect(list[1].updatedAt).toBeGreaterThan(list[1].createdAt);

    notify.dismissByDedupeKey("sync-job");
    expect(
      useNotificationStore.getState().notifications.map((item) => item.id),
    ).toEqual([bottomId, topId]);
  });
});
