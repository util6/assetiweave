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
import { memoryKeys } from "./memoryQueries";
import { orchestrationKeys } from "./orchestrationQueries";
import { providerKeys } from "./providerQueries";
import { usageKeys } from "./usageQueries";
import {
  queryKeyMatchesPrefix,
  queryKeyMatchesStateDomain,
  resolveStateDomains,
  STATE_DOMAINS,
  STATE_DOMAIN_PREFIXES,
  stateDomainOfQueryKey,
} from "./stateDomains";

describe("stateDomains", () => {
  it("declares the six storage-backed domains plus the control-plane providers domain", () => {
    expect([...STATE_DOMAINS].sort()).toEqual([
      "accounts",
      "adapters",
      "conversations",
      "orchestration",
      "providers",
      "settings",
      "skills",
    ]);
  });

  it("maps each domain to the prefixes produced by the real query key factories", () => {
    const cases = [
      {
        domain: "conversations" as const,
        key: conversationKeys.sessions("session", "", 1, 100, null),
      },
      {
        domain: "conversations" as const,
        key: usageKeys.root(),
      },
      {
        domain: "adapters" as const,
        key: conversationKeys.adapters("session"),
      },
      {
        domain: "adapters" as const,
        key: conversationKeys.adapterPackages(),
      },
      {
        domain: "accounts" as const,
        key: accountKeys.list({ domain: "web" }),
      },
      { domain: "skills" as const, key: catalogKeys.sources() },
      { domain: "settings" as const, key: appSettingsKey },
      { domain: "settings" as const, key: brandIconRegistryKey },
      { domain: "settings" as const, key: iconRegistrySettingsKey },
      { domain: "orchestration" as const, key: orchestrationKeys.runs() },
      { domain: "orchestration" as const, key: orchestrationKeys.gates() },
      { domain: "orchestration" as const, key: memoryKeys.recent({ window: "48h" }) },
      { domain: "orchestration" as const, key: memoryKeys.projectState("assetiweave") },
      { domain: "providers" as const, key: providerKeys.root() },
    ];

    for (const { domain, key } of cases) {
      const target = STATE_DOMAIN_PREFIXES[domain]();
      expect(queryKeyMatchesStateDomain(key, target)).toBe(true);
      expect(stateDomainOfQueryKey(key)).toBe(domain);
    }
  });

  it("keeps adapters out of the conversations domain so the two never overlap", () => {
    const conversations = STATE_DOMAIN_PREFIXES.conversations();
    const adapters = STATE_DOMAIN_PREFIXES.adapters();

    expect(
      queryKeyMatchesStateDomain(
        conversationKeys.adapters("web"),
        conversations,
      ),
    ).toBe(false);
    expect(
      queryKeyMatchesStateDomain(
        conversationKeys.sessions("session", "", 1, 100, null),
        adapters,
      ),
    ).toBe(false);
    expect(
      queryKeyMatchesStateDomain(
        conversationKeys.detail("session", "s1"),
        conversations,
      ),
    ).toBe(true);
  });

  it("maps settings without a tenant prefix", () => {
    expect(STATE_DOMAIN_PREFIXES.settings().prefixes).toEqual([
      ["app-settings"],
      ["brand-icon-registry"],
      ["icon-registry-settings"],
      ["ai-business-bindings"],
      ["settings", "web-bridge", "status"],
      ["settings", "web-bridge", "instances"],
    ]);

    expect(
      queryKeyMatchesStateDomain(
        ["app-settings"],
        STATE_DOMAIN_PREFIXES.settings(),
      ),
    ).toBe(true);
    expect(
      queryKeyMatchesStateDomain(
        ["brand-icon-registry"],
        STATE_DOMAIN_PREFIXES.settings(),
      ),
    ).toBe(true);
  });

  it("reverse-maps keys to their owning domain and leaves non-state keys unmapped", () => {
    expect(stateDomainOfQueryKey(["accounts", "list"])).toBe("accounts");
    expect(stateDomainOfQueryKey(["catalog", "assets"])).toBe("skills");
    expect(stateDomainOfQueryKey(["conversations", "adapters"])).toBe(
      "adapters",
    );
    expect(stateDomainOfQueryKey(["conversations", "sessions"])).toBe(
      "conversations",
    );
    expect(stateDomainOfQueryKey(["memory", "recent"])).toBe("orchestration");
    expect(
      queryKeyMatchesStateDomain(
        memoryKeys.backlog(null),
        STATE_DOMAIN_PREFIXES.conversations(),
      ),
    ).toBe(true);
    expect(
      queryKeyMatchesStateDomain(
        memoryKeys.backlog(null),
        STATE_DOMAIN_PREFIXES.orchestration(),
      ),
    ).toBe(true);
    expect(
      queryKeyMatchesStateDomain(
        memoryKeys.recent({ window: "48h" }),
        STATE_DOMAIN_PREFIXES.conversations(),
      ),
    ).toBe(false);
    expect(stateDomainOfQueryKey(["memory", "recallSession", "s1"])).toBe(null);
    expect(stateDomainOfQueryKey(["usage", "dashboard"])).toBe("conversations");
    expect(stateDomainOfQueryKey(["tasks", "x"])).toBe(null);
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
    expect(queryKeyMatchesPrefix(["accounts", "list"], ["accounts"])).toBe(
      true,
    );
    expect(queryKeyMatchesPrefix(["accounts2"], ["accounts"])).toBe(false);
    expect(queryKeyMatchesPrefix(["catalog"], ["catalog", "assets"])).toBe(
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
        STATE_DOMAIN_PREFIXES.settings(),
      ),
    ).toBe(true);
    expect(
      queryKeyMatchesStateDomain(
        aiBusinessBindingsKey,
        STATE_DOMAIN_PREFIXES.providers(),
      ),
    ).toBe(true);
  });
});

describe("conversation detail Skill pill resolution cache", () => {
  it("is invalidated by both conversations and skills state domains without affecting adapters", () => {
    const detailKey = conversationKeys.detail("session", "s-skill");
    expect(
      queryKeyMatchesStateDomain(
        detailKey,
        STATE_DOMAIN_PREFIXES.conversations(),
      ),
    ).toBe(true);
    expect(
      queryKeyMatchesStateDomain(detailKey, STATE_DOMAIN_PREFIXES.skills()),
    ).toBe(true);
    expect(
      queryKeyMatchesStateDomain(detailKey, STATE_DOMAIN_PREFIXES.adapters()),
    ).toBe(false);
    expect(
      queryKeyMatchesStateDomain(
        conversationKeys.sessions("session", "", 1, 100, null),
        STATE_DOMAIN_PREFIXES.skills(),
      ),
    ).toBe(false);
    const skillOverviewKey = conversationKeys.skillInvocationOverview(
      "",
      "all",
    );
    expect(
      queryKeyMatchesStateDomain(
        skillOverviewKey,
        STATE_DOMAIN_PREFIXES.conversations(),
      ),
    ).toBe(true);
    expect(
      queryKeyMatchesStateDomain(
        skillOverviewKey,
        STATE_DOMAIN_PREFIXES.skills(),
      ),
    ).toBe(true);
    expect(
      queryKeyMatchesStateDomain(
        conversationKeys.skillInvocationSessions("sk-1", null, "", true),
        STATE_DOMAIN_PREFIXES.skills(),
      ),
    ).toBe(true);
    const skillStatsKey = conversationKeys.skillInvocationStats();
    expect(
      queryKeyMatchesStateDomain(
        skillStatsKey,
        STATE_DOMAIN_PREFIXES.conversations(),
      ),
    ).toBe(true);
    expect(
      queryKeyMatchesStateDomain(skillStatsKey, STATE_DOMAIN_PREFIXES.skills()),
    ).toBe(true);
    expect(
      queryKeyMatchesStateDomain(
        ["catalog", "sources"],
        STATE_DOMAIN_PREFIXES.conversations(),
      ),
    ).toBe(false);
  });
});
