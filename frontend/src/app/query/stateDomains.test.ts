import { describe, expect, it } from "vitest";
import { aiBusinessBindingsKey } from "../../store/settings/aiBindings";
import { appSettingsKey } from "../../store/settings/settingsQueries";
import { accountKeys } from "./accountQueries";
import {
  brandIconRegistryKey,
  iconRegistrySettingsKey,
} from "./brandIconQueries";
import { catalogKeys } from "./catalogQueries";
import { conversationKeys } from "./conversationQueries";
import { providerKeys } from "./providerQueries";
import { tenantKeys } from "./QueryScopeProvider";
import { usageKeys } from "./usageQueries";
import {
  queryKeyMatchesPrefix,
  queryKeyMatchesStateDomain,
  resolveStateDomains,
  STATE_DOMAINS,
  STATE_DOMAIN_PREFIXES,
  stateDomainOfQueryKey,
} from "./stateDomains";

const scope = { tenantId: "tenant-a", epoch: 3 };

describe("stateDomains", () => {
  it("declares the six storage-backed domains plus the control-plane providers domain", () => {
    expect([...STATE_DOMAINS].sort()).toEqual([
      "accounts",
      "adapters",
      "asset_sources",
      "conversations",
      "providers",
      "settings",
      "tenants",
    ]);
  });

  it("maps each domain to the prefixes produced by the real query key factories", () => {
    const cases = [
      {
        domain: "conversations" as const,
        key: conversationKeys.sessions(scope, "session", "", 1, 100, null),
      },
      {
        domain: "conversations" as const,
        key: usageKeys.root(scope),
      },
      {
        domain: "adapters" as const,
        key: conversationKeys.adapters(scope, "session"),
      },
      {
        domain: "adapters" as const,
        key: conversationKeys.adapterPackages(scope),
      },
      {
        domain: "accounts" as const,
        key: accountKeys.list(scope, { domain: "web" }),
      },
      { domain: "asset_sources" as const, key: catalogKeys.sources(scope) },
      { domain: "settings" as const, key: appSettingsKey },
      { domain: "settings" as const, key: brandIconRegistryKey },
      { domain: "settings" as const, key: iconRegistrySettingsKey },
      { domain: "tenants" as const, key: tenantKeys.list() },
      { domain: "providers" as const, key: providerKeys.root() },
    ];

    for (const { domain, key } of cases) {
      const target = STATE_DOMAIN_PREFIXES[domain](scope);
      expect(queryKeyMatchesStateDomain(key, target)).toBe(true);
      expect(stateDomainOfQueryKey(key)).toBe(domain);
    }
  });

  it("keeps adapters out of the conversations domain so the two never overlap", () => {
    const conversations = STATE_DOMAIN_PREFIXES.conversations(scope);
    const adapters = STATE_DOMAIN_PREFIXES.adapters(scope);

    expect(
      queryKeyMatchesStateDomain(
        conversationKeys.adapters(scope, "web"),
        conversations,
      ),
    ).toBe(false);
    expect(
      queryKeyMatchesStateDomain(
        conversationKeys.sessions(scope, "session", "", 1, 100, null),
        adapters,
      ),
    ).toBe(false);
    expect(
      queryKeyMatchesStateDomain(
        conversationKeys.detail(scope, "session", "s1"),
        conversations,
      ),
    ).toBe(true);
  });

  it("maps settings and tenants without a tenant prefix", () => {
    // 图标中心（#391）复用 `settings` 域，同一份不带租户分片的缓存。
    expect(STATE_DOMAIN_PREFIXES.settings(scope).prefixes).toEqual([
      ["app-settings"],
      ["brand-icon-registry"],
      ["icon-registry-settings"],
      ["ai-business-bindings"],
      ["settings", "web-bridge", "status"],
      ["settings", "web-bridge", "instances"],
    ]);
    expect(STATE_DOMAIN_PREFIXES.tenants(scope).prefixes).toEqual([
      ["tenants"],
    ]);

    // 别的租户的 settings 缓存同一份，不带租户分片。
    expect(
      queryKeyMatchesStateDomain(
        ["app-settings"],
        STATE_DOMAIN_PREFIXES.settings(scope),
      ),
    ).toBe(true);
    expect(
      queryKeyMatchesStateDomain(
        ["brand-icon-registry"],
        STATE_DOMAIN_PREFIXES.settings(scope),
      ),
    ).toBe(true);
    expect(
      queryKeyMatchesStateDomain(
        ["tenants", "active"],
        STATE_DOMAIN_PREFIXES.tenants(scope),
      ),
    ).toBe(true);
  });

  it("reverse-maps keys to their owning domain and leaves non-state keys unmapped", () => {
    expect(stateDomainOfQueryKey(["tenant", "t", 1, "accounts", "list"])).toBe(
      "accounts",
    );
    expect(stateDomainOfQueryKey(["tenant", "t", 1, "catalog", "assets"])).toBe(
      "asset_sources",
    );
    expect(
      stateDomainOfQueryKey(["tenant", "t", 1, "conversations", "adapters"]),
    ).toBe("adapters");
    expect(
      stateDomainOfQueryKey(["tenant", "t", 1, "conversations", "sessions"]),
    ).toBe("conversations");
    expect(stateDomainOfQueryKey(["tenant", "t", 1, "memory", "recent"])).toBe(
      null,
    );
    expect(
      stateDomainOfQueryKey(["tenant", "t", 1, "usage", "dashboard"]),
    ).toBe("conversations");
    expect(stateDomainOfQueryKey(["tenant", "t", 1, "tasks", "x"])).toBe(null);
    expect(stateDomainOfQueryKey(providerKeys.root())).toBe("providers");
    expect(stateDomainOfQueryKey(["providers", "instances"])).toBe("providers");
    expect(stateDomainOfQueryKey("not-an-array")).toBe(null);
  });

  it("resolves canonical domain tokens cleanly and drops unknown or retired tokens", () => {
    expect(resolveStateDomains(["conversations"])).toEqual(["conversations"]);
    expect(resolveStateDomains(["plugins", "adapters"])).toEqual(["adapters"]);
    expect(resolveStateDomains(["providers"])).toEqual(["providers"]);
    expect(resolveStateDomains(["future_domain", 42, null])).toEqual([]);
  });

  it("matches prefixes structurally without matching sibling domains", () => {
    expect(
      queryKeyMatchesPrefix(
        ["tenant", "t", 1, "accounts", "list"],
        ["tenant", "t", 1, "accounts"],
      ),
    ).toBe(true);
    expect(
      queryKeyMatchesPrefix(
        ["tenant", "t", 1, "accounts2"],
        ["tenant", "t", 1, "accounts"],
      ),
    ).toBe(false);
    expect(queryKeyMatchesPrefix(["tenant", "t"], ["tenant", "t", 1])).toBe(
      false,
    );
  });
});

describe("AI business bindings read model", () => {
  it("is invalidated by both the settings and the providers state domains", () => {
    // 写绑定推进 `settings` 修订；能力门控结论随控制面探活/停用变化，落在 `providers` 域。
    // 两边都必须命中，否则写完绑定或探活完成后视图会一直读旧快照。
    expect(
      queryKeyMatchesStateDomain(
        aiBusinessBindingsKey,
        STATE_DOMAIN_PREFIXES.settings(scope),
      ),
    ).toBe(true);
    expect(
      queryKeyMatchesStateDomain(
        aiBusinessBindingsKey,
        STATE_DOMAIN_PREFIXES.providers(scope),
      ),
    ).toBe(true);
  });
});
