import { describe, expect, it } from "vitest";
import { createCompanionStore, DEFAULT_SETTINGS } from "@/bridge/store";
import type { StorageArea } from "@/shared/browser";

function memoryStorage(initial: Record<string, unknown> = {}): StorageArea & {
  data: Record<string, unknown>;
} {
  const data: Record<string, unknown> = { ...initial };
  return {
    data,
    async get(keys) {
      if (keys === null) return { ...data };
      const list = Array.isArray(keys) ? keys : [keys];
      const result: Record<string, unknown> = {};
      for (const key of list) {
        if (key in data) result[key] = data[key];
      }
      return result;
    },
    async set(items) {
      Object.assign(data, items);
    },
    async remove(keys) {
      const list = Array.isArray(keys) ? keys : [keys];
      for (const key of list) delete data[key];
    },
  };
}

describe("companion store pairing", () => {
  it("round-trips the pairing token and instance", async () => {
    const storage = memoryStorage();
    const store = createCompanionStore(storage);

    await store.savePairing({ token: "t1", instance_id: "i1", server_id: "s1" });

    expect(await store.loadPairing()).toEqual({
      token: "t1",
      instance_id: "i1",
      server_id: "s1",
    });
  });

  it("reports no pairing when nothing is stored", async () => {
    expect(await createCompanionStore(memoryStorage()).loadPairing()).toBeNull();
  });

  it("clears the pairing on unbind", async () => {
    const storage = memoryStorage();
    const store = createCompanionStore(storage);
    await store.savePairing({ token: "t1", instance_id: "i1", server_id: "s1" });

    await store.clearPairing();

    expect(await store.loadPairing()).toBeNull();
  });

  it("ignores a corrupted pairing payload", async () => {
    const storage = memoryStorage({ "bridge.pairing": { token: 42 } });
    expect(await createCompanionStore(storage).loadPairing()).toBeNull();
  });
});

describe("companion store settings", () => {
  it("defaults to port 47329 and a 30 minute interval", async () => {
    expect(await createCompanionStore(memoryStorage()).loadSettings()).toEqual({
      port: 47329,
      intervalMinutes: 30,
    });
    expect(DEFAULT_SETTINGS.port).toBe(47329);
  });

  it("persists a custom port and disabled interval", async () => {
    const storage = memoryStorage();
    const store = createCompanionStore(storage);

    await store.saveSettings({ port: 50000, intervalMinutes: 0 });

    expect(await store.loadSettings()).toEqual({ port: 50000, intervalMinutes: 0 });
  });
});

describe("companion store status", () => {
  it("persists discovered accounts and the last sync time", async () => {
    const storage = memoryStorage();
    const store = createCompanionStore(storage);

    await store.saveStatus({
      connection: "online",
      lastSyncAt: "2023-11-14T22:13:20.000Z",
      lastError: null,
      discoveredAccounts: [{ site_id: "gemini-web", account_identifier: "alice@x.com" }],
    });

    const status = await store.loadStatus();
    expect(status.connection).toBe("online");
    expect(status.discoveredAccounts).toHaveLength(1);
    expect(status.lastSyncAt).toBe("2023-11-14T22:13:20.000Z");
  });
});
