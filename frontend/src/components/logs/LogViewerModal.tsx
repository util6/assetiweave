import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ChevronDown,
  Copy,
  FileText,
  FolderOpen,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { useI18n } from "../../i18n/I18nProvider";
import { notify } from "../../store/notifications/notificationStore";
import {
  getLogSnapshot,
  openLogDirectory,
  writeOperationLog,
  type LogSnapshot,
} from "../../services/logService";
import {
  clampLogLineLimit,
  DEFAULT_LOG_LINE_LIMIT,
  filterLogContent,
  MAX_LOG_LINE_LIMIT,
  MIN_LOG_LINE_LIMIT,
  type LogLevelFilter,
} from "../../utils/logViewer";
import { abbreviateHomePath } from "../../utils/path";
import { DialogFrame } from "../foundation/DialogFrame";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { SimpleSelect } from "../ui/select";
import "./LogViewerModal.css";

interface LogViewerModalProps {
  open: boolean;
  onClose: () => void;
}

const POLL_INTERVAL_MS = 1000;
const FEEDBACK_DURATION_MS = 1200;

export function LogViewerModal({ open, onClose }: LogViewerModalProps) {
  const { t } = useI18n();
  const logsLabel = t("logViewer.logs");
  const logDirLabel = t("logViewer.logDirectory");
  const levelOptions: Array<{ value: LogLevelFilter; label: string }> = useMemo(
    () => [
      { value: "ALL", label: t("logViewer.levels.all") },
      { value: "INFO", label: t("logViewer.levels.info") },
      { value: "WARN", label: t("logViewer.levels.warn") },
      { value: "ERROR", label: t("logViewer.levels.error") },
    ],
    [t],
  );

  const [lineLimit, setLineLimit] = useState(DEFAULT_LOG_LINE_LIMIT);
  const [lineLimitDraft, setLineLimitDraft] = useState(
    String(DEFAULT_LOG_LINE_LIMIT),
  );
  const [selectedFileName, setSelectedFileName] = useState("");
  const [levelFilter, setLevelFilter] = useState<LogLevelFilter>("ALL");
  const [snapshot, setSnapshot] = useState<LogSnapshot | null>(null);
  const [rawContent, setRawContent] = useState("");
  const [visibleRawContent, setVisibleRawContent] = useState("");
  const [loading, setLoading] = useState(false);
  const [copied, setCopied] = useState(false);
  const [pathCopied, setPathCopied] = useState(false);

  const viewRef = useRef<HTMLDivElement>(null);
  const shouldStickToBottomRef = useRef(true);
  const clearMarkerRef = useRef<string | null>(null);
  const lastLoadErrorRef = useRef<string | null>(null);

  const updatedAtText = useMemo(() => {
    if (!snapshot?.modified_at_ms) {
      return "-";
    }

    const date = new Date(snapshot.modified_at_ms);
    if (Number.isNaN(date.getTime())) {
      return "-";
    }

    return date.toLocaleString();
  }, [snapshot?.modified_at_ms]);

  const displayedContent = useMemo(
    () => filterLogContent(visibleRawContent, levelFilter),
    [levelFilter, visibleRawContent],
  );

  const applyLineLimit = useCallback(() => {
    const parsed = Number.parseInt(lineLimitDraft.trim(), 10);
    if (!Number.isFinite(parsed)) {
      setLineLimitDraft(String(lineLimit));
      return;
    }

    const next = clampLogLineLimit(parsed);
    setLineLimit(next);
    setLineLimitDraft(String(next));
  }, [lineLimit, lineLimitDraft]);

  const loadSnapshot = useCallback(
    async (showLoading: boolean) => {
      try {
        if (showLoading) {
          setLoading(true);
        }

        const next = await getLogSnapshot(
          selectedFileName || undefined,
          lineLimit,
        );
        setSnapshot(next);
        lastLoadErrorRef.current = null;
        setRawContent(next.content);

        const marker = clearMarkerRef.current;
        let nextVisible = next.content;
        if (marker !== null) {
          if (next.content === marker) {
            nextVisible = "";
          } else if (next.content.startsWith(marker)) {
            nextVisible = next.content.slice(marker.length).replace(/^\n+/, "");
          }

          if (nextVisible.length > 0) {
            clearMarkerRef.current = null;
          }
        }

        setVisibleRawContent(nextVisible);
      } catch (err) {
        const message = errorMessage(err);
        if (showLoading || lastLoadErrorRef.current !== message) {
          lastLoadErrorRef.current = message;
          notify.error(message, { dedupeKey: "log-viewer-load-error" });
        }
      } finally {
        if (showLoading) {
          setLoading(false);
        }
      }
    },
    [lineLimit, selectedFileName],
  );

  useEffect(() => {
    if (!open) {
      lastLoadErrorRef.current = null;
      return;
    }

    void loadSnapshot(true);
    const timer = window.setInterval(() => {
      void loadSnapshot(false);
    }, POLL_INTERVAL_MS);

    return () => {
      window.clearInterval(timer);
    };
  }, [loadSnapshot, open]);

  useEffect(() => {
    clearMarkerRef.current = null;
    lastLoadErrorRef.current = null;
  }, [selectedFileName]);

  useEffect(() => {
    if (!open) {
      clearMarkerRef.current = null;
      return;
    }

    const view = viewRef.current;
    if (!view || !shouldStickToBottomRef.current) {
      return;
    }
    view.scrollTop = view.scrollHeight;
  }, [displayedContent, open]);

  if (!open) {
    return null;
  }

  const activeFileName = selectedFileName || snapshot?.log_file_name || "";
  const hasFilteredOutContent =
    levelFilter !== "ALL" &&
    visibleRawContent.trim().length > 0 &&
    displayedContent.trim().length === 0;

  function handleClearOutput() {
    clearMarkerRef.current = rawContent;
    setVisibleRawContent("");
    void writeOperationLog("INFO", "log_viewer.clear", "清空日志窗口输出", {
      file: activeFileName,
      visible_chars: visibleRawContent.length,
    });
  }

  async function handleCopyLogs() {
    try {
      await navigator.clipboard.writeText(displayedContent);
      await writeOperationLog(
        "INFO",
        "log_viewer.copy_logs",
        "复制日志内容成功",
        {
          file: activeFileName,
          level: levelFilter,
          copied_chars: displayedContent.length,
        },
      ).catch(() => undefined);
      setCopied(true);
      window.setTimeout(() => setCopied(false), FEEDBACK_DURATION_MS);
    } catch (err) {
      await writeOperationLog(
        "ERROR",
        "log_viewer.copy_logs",
        "复制日志内容失败",
        {
          file: activeFileName,
          error: String(err),
        },
      ).catch(() => undefined);
      notify.error(errorMessage(err), { dedupeKey: "log-viewer-copy-error" });
    }
  }

  async function handleCopyPath() {
    if (!snapshot?.log_file_path) {
      return;
    }

    try {
      await navigator.clipboard.writeText(snapshot.log_file_path);
      await writeOperationLog(
        "INFO",
        "log_viewer.copy_path",
        "复制日志文件路径成功",
        {
          file: activeFileName,
          path: snapshot.log_file_path,
        },
      ).catch(() => undefined);
      setPathCopied(true);
      window.setTimeout(() => setPathCopied(false), FEEDBACK_DURATION_MS);
    } catch (err) {
      await writeOperationLog(
        "ERROR",
        "log_viewer.copy_path",
        "复制日志文件路径失败",
        {
          file: activeFileName,
          error: String(err),
        },
      ).catch(() => undefined);
      notify.error(errorMessage(err), {
        dedupeKey: "log-viewer-copy-path-error",
      });
    }
  }

  async function handleOpenDir() {
    try {
      await openLogDirectory();
    } catch (err) {
      notify.error(errorMessage(err), {
        dedupeKey: "log-viewer-open-dir-error",
      });
    }
  }

  async function handleManualRefresh() {
    await writeOperationLog("INFO", "log_viewer.refresh", "手动刷新日志窗口", {
      file: activeFileName,
      line_limit: lineLimit,
      level: levelFilter,
    }).catch(() => undefined);
    await loadSnapshot(true);
  }

  return (
    <DialogFrame
      className="max-w-[920px]"
      closeLabel={t("common.close")}
      contentClassName="flex min-h-0 flex-col gap-3"
      footer={
        <>
          <Button onClick={onClose} size="sm" type="button" variant="ghost">
            {t("common.close")}
          </Button>
          <Button
            onClick={() => void handleManualRefresh()}
            size="sm"
            type="button"
            variant="outline"
          >
            <RefreshCw size={15} />
            {t("common.refresh")}
          </Button>
          <Button
            onClick={handleClearOutput}
            size="sm"
            type="button"
            variant="outline"
          >
            <Trash2 size={15} />
            {t("logViewer.clear")}
          </Button>
          <Button
            onClick={() => void handleOpenDir()}
            size="sm"
            type="button"
            variant="outline"
          >
            <FolderOpen size={15} />
            {t("common.open")} {logDirLabel}
          </Button>
          <Button
            onClick={() => void handleCopyPath()}
            size="sm"
            type="button"
            variant="outline"
          >
            <Copy size={15} />
            {pathCopied
              ? t("common.success")
              : `${t("common.copy")} ${t("logViewer.filePath")}`}
          </Button>
          <Button onClick={() => void handleCopyLogs()} size="sm" type="button">
            <Copy size={15} />
            {copied ? t("common.success") : `${t("common.copy")} ${logsLabel}`}
          </Button>
        </>
      }
      footerClassName="flex-wrap"
      icon={<FileText size={18} />}
      iconClassName="border-status-update/25 bg-status-update/15 text-status-update"
      onClose={onClose}
      size="2xl"
      title={logsLabel}
    >
      <div className="log-viewer-meta">
        <div className="log-viewer-meta-item log-viewer-file-item">
          {snapshot?.available_files?.length ? (
            <SimpleSelect
              ariaLabel={t("logViewer.fileLabel")}
              className="max-w-[260px]"
              icon={<FileText size={14} />}
              onChange={(file) => {
                setSelectedFileName(file);
              }}
              options={snapshot.available_files.map((file) => ({
                label: file.log_file_name,
                value: file.log_file_name,
              }))}
              size="sm"
              triggerClassName="h-7 border-0 bg-transparent px-0 shadow-none hover:bg-transparent"
              value={activeFileName}
            />
          ) : (
            <>
              <FileText size={14} />
              <TruncatedText className="max-w-[280px] max-[900px]:max-w-[180px]">
                -
              </TruncatedText>
            </>
          )}
        </div>
        <div className="log-viewer-meta-item">
          <FolderOpen size={14} />
          <TruncatedText className="max-w-[280px] max-[900px]:max-w-[180px]">
            {snapshot?.log_dir_path
              ? abbreviateHomePath(snapshot.log_dir_path)
              : "-"}
          </TruncatedText>
        </div>
        <div className="log-viewer-meta-item">
          <RefreshCw size={14} />
          <span>{updatedAtText}</span>
        </div>
        <div className="log-viewer-toolbar">
          <div className="log-viewer-filter-wrap">
            <span className="log-viewer-line-limit-label">
              {t("logViewer.levelLabel")}
            </span>
            <div className="w-28">
              <SimpleSelect
                ariaLabel={t("logViewer.levelLabel")}
                onChange={(level) => setLevelFilter(level as LogLevelFilter)}
                options={levelOptions}
                size="sm"
                value={levelFilter}
              />
            </div>
          </div>
          <div className="log-viewer-line-limit-wrap">
            <span className="log-viewer-line-limit-label">
              {t("logViewer.lineLimit", { count: lineLimit })}
            </span>
            <input
              className="log-viewer-line-limit-input"
              type="number"
              min={MIN_LOG_LINE_LIMIT}
              max={MAX_LOG_LINE_LIMIT}
              value={lineLimitDraft}
              onChange={(event) => setLineLimitDraft(event.target.value)}
              onBlur={applyLineLimit}
              onKeyDown={(event) => {
                if (event.key === "Enter") {
                  applyLineLimit();
                }
              }}
            />
          </div>
        </div>
      </div>

      <div
        className="log-viewer-content"
        ref={viewRef}
        onScroll={(event) => {
          const target = event.currentTarget;
          const bottomDistance =
            target.scrollHeight - target.scrollTop - target.clientHeight;
          shouldStickToBottomRef.current = bottomDistance <= 24;
        }}
      >
        {loading && !displayedContent ? (
          <div className="log-viewer-placeholder">{t("common.loading")}</div>
        ) : displayedContent ? (
          <pre>{displayedContent}</pre>
        ) : (
          <div className="log-viewer-placeholder">
            {hasFilteredOutContent
              ? t("logViewer.noMatches")
              : t("common.none")}
          </div>
        )}
      </div>
    </DialogFrame>
  );
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
