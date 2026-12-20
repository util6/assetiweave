/**
 * Local-first 桌面应用的统一查询缓存策略。
 *
 * 桌面端数据来自本机 SQLite/Tauri Command，读取成本远低于网络请求，
 * 但用户在工作区之间来回切换非常频繁。因此这里的默认口径是
 * “缓存先给、后台再刷”，用较长的 staleTime 换取切回即见，用较长的
 * gcTime 保证页面卸载数分钟后仍能命中缓存而不是重新走骨架屏。
 */

/** Catalog / 会话列表 / 近期记忆 / 用量看板等列表读缓存。 */
export const LOCAL_READ_STALE_TIME_MS = 5 * 60 * 1000;

/** 单会话详情 / 项目全量记忆状态等体积较大、变化较慢的读缓存。 */
export const CONVERSATION_DETAIL_STALE_TIME_MS = 10 * 60 * 1000;

/** 账号列表与详情（登录态、同步水位变化相对频繁）。 */
export const ACCOUNT_STALE_TIME_MS = 2 * 60 * 1000;

/** 全局回收窗口（轻量元数据）：避免用户切走几分钟后缓存就被回收。 */
export const LOCAL_GC_TIME_MS = 30 * 60 * 1000;

/** 重型查询回收窗口（会话列表/详情、记忆快照/全量状态、用量看板）：5 分钟后及时释放内存。 */
export const HEAVY_QUERY_GC_TIME_MS = 5 * 60 * 1000;

/** 会话详情缓存中允许保留的非活跃条目上限（超出按最久未更新淘汰）。 */
export const CONVERSATION_DETAIL_MAX_CACHED = 6;
