/**
 * Provider 控制面（独立 `control_plane.sqlite`）查询键工厂（#378）。
 *
 * 控制面状态与 app.db 的租户分片相互独立，因此 provider 键不带 tenant/epoch 段。
 * `stateDomains` 的 `providers` 域从这里派生失效前缀，`StateInvalidationBridge`
 * 据此在收到 `state-invalidated { domains: ["providers"] }` 时精准失效。
 */
export const providerKeys = {
  root: () => ["providers"] as const,
} as const;
