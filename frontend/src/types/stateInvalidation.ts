/**
 * `state-invalidated` 事件线格式（#350 发射端 / #353 消费端）。
 *
 * ADR-0017 把广播分成两条硬隔离的轨道：`task-updated` 只承载后台任务进度，
 * `state-invalidated` 只承载跨域状态失效。本类型因此不出现任何任务字段。
 */
export interface StateInvalidatedEvent {
  /** 过渡期可选遗留字段；单机 Cockpit 模式下消费端忽略此字段，仅按 `domains` 失效。 */
  tenantId?: string;
  /**
   * 已推进的域 token，按存储域的稳定顺序排列，永不为空。
   * 开放字符串列表：消费端必须容忍未知 token（更新的宿主可能带来新域），
   * 且必须把整个列表当作一次聚合批次处理。
   */
  domains: string[];
}
