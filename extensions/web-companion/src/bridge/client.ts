/**
 * @file client.ts — 本地桥接服务（`127.0.0.1`）HTTP 客户端。
 *
 * 严格遵循 #410 / #411 锁定的线级契约：统一 `BridgeEnvelope<T>` 信封、
 * 五个端点路径与字段，HTTP 204 表示长轮询空闲。
 */

import {
  CLIENT_ID,
  DEFAULT_BRIDGE_PORT,
  PROTOCOL_VERSION,
  type BridgeEnvelope,
  type HelloResponse,
  type IngestRequest,
  type IngestResponse,
  type PairResponse,
  type PollRequest,
  type PollResponse,
  type TaskResultRequest,
  type TaskResultResponse,
} from "@/bridge/protocol";

export class BridgeError extends Error {
  readonly code: string;
  readonly status: number;

  constructor(code: string, message: string, status = 0) {
    super(message);
    this.name = "BridgeError";
    this.code = code;
    this.status = status;
  }
}

export interface BridgeClientOptions {
  fetchImpl: typeof fetch;
  port?: number;
  extensionVersion: string;
  browser: string;
  profileLabel?: string;
  getToken: () => string | null;
}

/**
 * 请求超时预算（毫秒）。
 *
 * `wait` 长轮询在服务端最长挂起 25 秒，所以它必须留出比 25 秒更宽的预算；
 * 其余端点都是短请求。没有超时的话，桥接侧一旦卡住，扩展的后台循环会被永久占住，
 * `chrome.alarms` 与长轮询都再也跑不起来。
 */
export const POLL_TIMEOUT_MS = 40_000;
export const DEFAULT_TIMEOUT_MS = 30_000;

export interface BridgeClient {
  baseUrl(): string;
  hello(): Promise<HelloResponse>;
  pair(code: string): Promise<PairResponse>;
  poll(request: PollRequest): Promise<PollResponse | null>;
  ingest(request: IngestRequest): Promise<IngestResponse>;
  reportTaskResult(taskId: string, request: TaskResultRequest): Promise<TaskResultResponse>;
}

export function createBridgeClient(options: BridgeClientOptions): BridgeClient {
  const port = options.port ?? DEFAULT_BRIDGE_PORT;
  const baseUrl = `http://127.0.0.1:${port}`;

  async function post<T>(
    path: string,
    body: unknown,
    authenticated: boolean,
    allowEmpty = false,
    timeoutMs = DEFAULT_TIMEOUT_MS,
  ): Promise<T | null> {
    const headers: Record<string, string> = { "Content-Type": "application/json" };
    if (authenticated) {
      const token = options.getToken();
      if (!token) {
        throw new BridgeError("not_paired", "Companion extension is not paired with the desktop app");
      }
      headers.Authorization = `Bearer ${token}`;
    }

    let response: Response;
    try {
      response = await options.fetchImpl(`${baseUrl}${path}`, {
        method: "POST",
        headers,
        body: JSON.stringify(body),
        signal: AbortSignal.timeout(timeoutMs),
      });
    } catch (error) {
      if (error instanceof DOMException && error.name === "TimeoutError") {
        throw new BridgeError(
          "bridge_timeout",
          `Local bridge did not respond within ${timeoutMs}ms at ${baseUrl}${path}`,
        );
      }
      throw new BridgeError(
        "bridge_offline",
        `Local bridge is unreachable at ${baseUrl}: ${(error as Error).message}`,
      );
    }

    if (response.status === 204 && allowEmpty) return null;

    let envelope: BridgeEnvelope<T>;
    try {
      envelope = (await response.json()) as BridgeEnvelope<T>;
    } catch {
      // 413 等非 JSON 错误体（axum 默认 2MiB 请求体上限）必须给出可判定的错误码，
      // 否则调用方只会看到含糊的 invalid_envelope。
      throw new BridgeError(
        response.status === 413 ? "payload_too_large" : "invalid_envelope",
        `Bridge returned a non-JSON body with status ${response.status}`,
        response.status,
      );
    }

    if (!envelope || typeof envelope !== "object" || !("ok" in envelope)) {
      throw new BridgeError("invalid_envelope", "Bridge response is not a BridgeEnvelope", response.status);
    }
    if (!envelope.ok) {
      throw new BridgeError(envelope.error.code, envelope.error.message, response.status);
    }
    return envelope.data;
  }

  return {
    baseUrl: () => baseUrl,

    hello() {
      return post<HelloResponse>(
        "/v1/hello",
        {
          client: CLIENT_ID,
          extension_version: options.extensionVersion,
          protocol_version: PROTOCOL_VERSION,
        },
        false,
      ) as Promise<HelloResponse>;
    },

    pair(code: string) {
      return post<PairResponse>(
        "/v1/pair",
        {
          code,
          browser: options.browser,
          ...(options.profileLabel ? { profile_label: options.profileLabel } : {}),
          extension_version: options.extensionVersion,
        },
        false,
      ) as Promise<PairResponse>;
    },

    poll(request: PollRequest) {
      return post<PollResponse>("/v1/ext/poll", request, true, true, POLL_TIMEOUT_MS);
    },

    ingest(request: IngestRequest) {
      return post<IngestResponse>("/v1/ext/ingest", request, true) as Promise<IngestResponse>;
    },

    reportTaskResult(taskId: string, request: TaskResultRequest) {
      return post<TaskResultResponse>(
        `/v1/ext/tasks/${encodeURIComponent(taskId)}/result`,
        request,
        true,
      ) as Promise<TaskResultResponse>;
    },
  };
}
