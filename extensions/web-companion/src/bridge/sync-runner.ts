/**
 * @file sync-runner.ts — 按 `sync_config` / 任务过滤执行站点驱动并分批回传 `/v1/ext/ingest`。
 */

import type { BridgeClient } from "@/bridge/client";
import type {
  BridgeTask,
  DiscoveredAccountReport,
  IngestRequest,
  SiteReport,
  SyncConfig,
} from "@/bridge/protocol";
import type { AccountCursor, DiscoveredAccount, SiteDriver } from "@/drivers/types";

export const DEFAULT_INGEST_BATCH_SIZE = 20;
/**
 * 单次 `/v1/ext/ingest` 的请求体字节预算。
 *
 * 只按条数分批是不够的：一条带思考过程与 Deep Research 报告的会话就可能上百 KB，
 * 20 条足以撞上桥接侧的请求体上限（axum 默认 2MiB）并吃一个 413。因此这里同时按
 * 条数与序列化字节数切批；单条超预算时仍单独成批，由桥接侧给出明确错误码。
 */
export const DEFAULT_INGEST_BATCH_BYTES = 1_000_000;

export interface SyncRunnerOptions {
  client: BridgeClient;
  drivers: SiteDriver[];
  batchSize?: number;
  batchBytes?: number;
  signal?: AbortSignal;
}

export interface SyncRunner {
  supportedSites(): string[];
  discoverAccounts(): Promise<DiscoveredAccountReport[]>;
  run(config: SyncConfig, task: BridgeTask | null): Promise<SiteReport[]>;
  runAndReport(config: SyncConfig, task: BridgeTask | null): Promise<SiteReport[]>;
}

interface SiteOutcome {
  report: SiteReport;
  attempted: number;
  failed: number;
}

function normalize(value: string): string {
  return value.trim().toLowerCase();
}

/** 同时按条数与序列化字节数切批；单条超预算时单独成批，不做无意义的空批。 */
function chunkByCountAndBytes<T>(items: T[], maxCount: number, maxBytes: number): T[][] {
  if (items.length === 0) return [];
  const batches: T[][] = [];
  let current: T[] = [];
  let currentBytes = 0;
  for (const item of items) {
    const size = JSON.stringify(item).length;
    const wouldOverflow = current.length >= maxCount || currentBytes + size > maxBytes;
    if (wouldOverflow && current.length > 0) {
      batches.push(current);
      current = [];
      currentBytes = 0;
    }
    current.push(item);
    currentBytes += size;
  }
  if (current.length > 0) batches.push(current);
  return batches;
}

function cursorFor(
  config: SyncConfig,
  siteId: string,
  accountIdentifier: string,
  task: BridgeTask | null,
): AccountCursor | null {
  if (task?.mode === "full") return null;
  const entry = config.cursors.find(
    (candidate) =>
      candidate.site_id === siteId &&
      normalize(candidate.account_identifier) === normalize(accountIdentifier),
  );
  return (entry?.cursor as AccountCursor | null) ?? null;
}

function isDisabled(config: SyncConfig, siteId: string, accountIdentifier: string): boolean {
  return config.disabled_accounts.some(
    (entry) =>
      entry.site_id === siteId &&
      normalize(entry.account_identifier) === normalize(accountIdentifier),
  );
}

function statusOf(outcomes: SiteOutcome[]): "succeeded" | "partial" | "failed" {
  const attempted = outcomes.reduce((sum, outcome) => sum + outcome.attempted, 0);
  const failed = outcomes.reduce((sum, outcome) => sum + outcome.failed, 0);
  if (failed === 0) return "succeeded";
  if (attempted > 0 && failed === attempted) return "failed";
  return "partial";
}

export function createSyncRunner(options: SyncRunnerOptions): SyncRunner {
  const batchSize = options.batchSize ?? DEFAULT_INGEST_BATCH_SIZE;
  const batchBytes = options.batchBytes ?? DEFAULT_INGEST_BATCH_BYTES;
  const driverBySite = new Map(options.drivers.map((driver) => [driver.siteId, driver]));

  async function ingestSessions(
    account: DiscoveredAccount,
    sessions: unknown[],
    cursor: AccountCursor | null,
    task: BridgeTask | null,
  ): Promise<number> {
    const batches = chunkByCountAndBytes(sessions, batchSize, batchBytes);
    let imported = 0;
    for (let index = 0; index < batches.length; index += 1) {
      const request: IngestRequest = {
        task_id: task?.task_id ?? null,
        site_id: account.site_id,
        account: {
          account_identifier: account.account_identifier,
          display_name: account.display_name,
          avatar_url: account.avatar_url,
        },
        sessions: batches[index],
      };
      if (index === batches.length - 1 && cursor) request.cursor = cursor;
      const response = await options.client.ingest(request);
      imported += response.imported_sessions;
    }
    return imported;
  }

  async function runSite(
    driver: SiteDriver,
    config: SyncConfig,
    task: BridgeTask | null,
  ): Promise<SiteOutcome> {
    const accounts = await driver.discoverAccounts(options.signal);
    const report: SiteReport = {
      site_id: driver.siteId,
      discovered_accounts: accounts.length,
      synced_accounts: 0,
      imported_sessions: 0,
    };
    let attempted = 0;
    let failed = 0;

    for (const account of accounts) {
      if (isDisabled(config, driver.siteId, account.account_identifier)) continue;
      if (
        task?.account_identifiers &&
        !task.account_identifiers.some(
          (identifier) => normalize(identifier) === normalize(account.account_identifier),
        )
      ) {
        continue;
      }

      attempted += 1;
      const result = await driver.syncAccountIncremental(
        account,
        cursorFor(config, driver.siteId, account.account_identifier, task),
        options.signal,
      );

      if (result.error_code) {
        failed += 1;
        report.error_code = report.error_code ?? result.error_code;
        report.error_message = report.error_message ?? result.error_message;
        continue;
      }

      report.synced_accounts += 1;
      report.imported_sessions += await ingestSessions(
        account,
        result.sessions,
        result.cursor,
        task,
      );
    }

    return { report, attempted, failed };
  }

  async function runAll(config: SyncConfig, task: BridgeTask | null): Promise<SiteOutcome[]> {
    const requested = task?.site_ids ?? config.enabled_sites;
    const outcomes: SiteOutcome[] = [];
    for (const siteId of requested) {
      if (!config.enabled_sites.includes(siteId)) continue;
      const driver = driverBySite.get(siteId);
      if (!driver) continue;
      outcomes.push(await runSite(driver, config, task));
    }
    return outcomes;
  }

  return {
    supportedSites: () => options.drivers.map((driver) => driver.siteId),

    async discoverAccounts(): Promise<DiscoveredAccountReport[]> {
      const reports: DiscoveredAccountReport[] = [];
      for (const driver of options.drivers) {
        const accounts = await driver.discoverAccounts(options.signal);
        for (const account of accounts) {
          reports.push({
            site_id: account.site_id,
            account_identifier: account.account_identifier,
            display_name: account.display_name,
            avatar_url: account.avatar_url,
          });
        }
      }
      return reports;
    },

    async run(config: SyncConfig, task: BridgeTask | null): Promise<SiteReport[]> {
      const outcomes = await runAll(config, task);
      return outcomes.map((outcome) => outcome.report);
    },

    async runAndReport(config: SyncConfig, task: BridgeTask | null): Promise<SiteReport[]> {
      let outcomes: SiteOutcome[];
      try {
        outcomes = await runAll(config, task);
      } catch (error) {
        if (task) {
          await options.client
            .reportTaskResult(task.task_id, { status: "failed", site_reports: [] })
            .catch(() => undefined);
        }
        throw error;
      }
      const reports = outcomes.map((outcome) => outcome.report);
      if (!task) return reports;
      await options.client.reportTaskResult(task.task_id, {
        status: statusOf(outcomes),
        site_reports: reports,
      });
      return reports;
    },
  };
}
