import { AlertTriangle, FolderOpen, Link2, Sparkles } from "lucide-react";
import { useMemo, useState } from "react";
import type { Translator } from "../../../i18n/I18nProvider";
import type { MemoryCognitionBacklogView } from "../../../types/memory";
import { abbreviateHomePath } from "../../../utils/path";
import { SessionShortIdChip } from "../../conversations/SessionShortIdChip";
import { Badge } from "../../foundation/Badge";
import { DialogFrame } from "../../foundation/DialogFrame";
import { EmptyState } from "../../foundation/EmptyState";
import { Panel } from "../../foundation/Panel";
import { AppSkeleton } from "../../foundation/skeleton";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { Switch } from "../../ui/switch";

export interface MemoryGeneratePreviewDialogProps {
  activeProjectKey: string;
  activeProjectTitle: string | null;
  backlog: MemoryCognitionBacklogView | null;
  backlogError: string | null;
  backlogLoading: boolean;
  bindingIssueMessage: string | null;
  isRunning: boolean;
  onClose: () => void;
  onConfirm: (options: { projectSlug: string | null; noSync: boolean }) => void;
  onOpenBindings: () => void;
  t: Translator;
}

const MAX_SESSION_PREVIEWS_PER_PROJECT = 5;

export function MemoryGeneratePreviewDialog({
  activeProjectKey,
  activeProjectTitle,
  backlog,
  backlogError,
  backlogLoading,
  bindingIssueMessage,
  isRunning,
  onClose,
  onConfirm,
  onOpenBindings,
  t,
}: MemoryGeneratePreviewDialogProps) {
  const hasActiveProject = activeProjectKey !== "all";
  const [scope, setScope] = useState<"current" | "all">(
    hasActiveProject ? "current" : "all",
  );
  const [noSync, setNoSync] = useState(false);

  const visibleProjects = useMemo(() => {
    const allProjects = backlog?.projects ?? [];
    if (scope === "current" && hasActiveProject) {
      return allProjects.filter(
        (project) => project.projectSlug === activeProjectKey,
      );
    }
    return allProjects;
  }, [activeProjectKey, backlog?.projects, hasActiveProject, scope]);

  const effectiveProjectSlug =
    scope === "current" && hasActiveProject ? activeProjectKey : null;
  const confirmDisabled = isRunning || Boolean(bindingIssueMessage);

  return (
    <DialogFrame
      busy={isRunning}
      closeLabel={t("memory.recent.preview.cancel")}
      description={t("memory.recent.preview.description")}
      footer={
        <>
          <Button
            disabled={isRunning}
            onClick={onClose}
            type="button"
            variant="ghost"
          >
            {t("memory.recent.preview.cancel")}
          </Button>
          <Button
            data-testid="preview-confirm-generate-btn"
            disabled={confirmDisabled}
            onClick={() =>
              onConfirm({
                noSync,
                projectSlug: effectiveProjectSlug,
              })
            }
            type="button"
            variant="default"
          >
            <Sparkles size={14} />
            <span>
              {isRunning
                ? t("memory.recent.preview.confirmRunning")
                : t("memory.recent.preview.confirm")}
            </span>
          </Button>
        </>
      }
      icon={<Sparkles size={18} />}
      onClose={onClose}
      size="lg"
      title={t("memory.recent.preview.title")}
    >
      <div className="flex flex-col gap-4">
        {bindingIssueMessage && (
          <div
            className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-status-conflict/40 bg-status-conflict/10 p-3.5"
            data-testid="preview-binding-issue-banner"
            role="alert"
          >
            <div className="flex min-w-0 flex-1 items-start gap-2.5">
              <AlertTriangle
                className="mt-0.5 shrink-0 text-status-conflict"
                size={16}
              />
              <div className="min-w-0 flex-1">
                <p className="text-body-sm font-semibold text-on-surface">
                  {t("memory.recent.preview.bindingIssueTitle")}
                </p>
                <p className="mt-0.5 text-caption leading-relaxed text-on-surface-variant">
                  {bindingIssueMessage}
                </p>
              </div>
            </div>
            <Button
              data-testid="preview-open-bindings-btn"
              onClick={onOpenBindings}
              size="sm"
              type="button"
              variant="outline"
            >
              <Link2 size={14} />
              <span>{t("memory.recent.preview.openBindingsCta")}</span>
            </Button>
          </div>
        )}

        {hasActiveProject && (
          <div
            className="flex flex-wrap items-center gap-2"
            data-testid="preview-scope-toggle"
            role="group"
          >
            <Button
              aria-pressed={scope === "current"}
              className="rounded-full"
              onClick={() => setScope("current")}
              size="sm"
              type="button"
              variant={scope === "current" ? "secondary" : "outline"}
            >
              {t("memory.recent.preview.scopeCurrent", {
                project: activeProjectTitle || activeProjectKey,
              })}
            </Button>
            <Button
              aria-pressed={scope === "all"}
              className="rounded-full"
              onClick={() => setScope("all")}
              size="sm"
              type="button"
              variant={scope === "all" ? "secondary" : "outline"}
            >
              {t("memory.recent.preview.scopeAll")}
            </Button>
          </div>
        )}

        <Panel
          className="flex items-center justify-between gap-4"
          padding="sm"
          variant="inset"
        >
          <div className="min-w-0">
            <p className="text-body-sm font-medium text-on-surface">
              {t("memory.recent.preview.noSyncLabel")}
            </p>
            <p className="text-caption text-on-surface-muted">
              {t("memory.recent.preview.noSyncHint")}
            </p>
          </div>
          <Switch
            aria-label={t("memory.recent.preview.noSyncLabel")}
            checked={noSync}
            onCheckedChange={setNoSync}
          />
        </Panel>

        {backlogLoading ? (
          <AppSkeleton
            label={t("memory.recent.preview.loading")}
            layout="list"
          />
        ) : backlogError ? (
          <p className="rounded-xl border border-status-remove/35 bg-status-remove/10 px-3.5 py-2.5 text-caption text-on-surface">
            {backlogError}
          </p>
        ) : visibleProjects.length === 0 ? (
          <EmptyState
            description={t("memory.recent.preview.emptyScopeHint")}
            icon={<FolderOpen size={18} />}
            title={t("memory.recent.preview.emptyScopeHint")}
          />
        ) : (
          <div className="flex flex-col gap-3" data-testid="preview-project-list">
            {visibleProjects.map((project) => {
              const shownSessions = project.sessions.slice(
                0,
                MAX_SESSION_PREVIEWS_PER_PROJECT,
              );
              const remaining = Math.max(
                0,
                project.sessions.length - shownSessions.length,
              );
              return (
                <Panel
                  className="flex flex-col gap-2.5"
                  key={project.projectSlug}
                  padding="sm"
                  variant="muted"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex min-w-0 flex-1 items-center gap-2">
                      <FolderOpen
                        className="shrink-0 text-primary"
                        size={15}
                      />
                      <div className="min-w-0 flex-1">
                        <TruncatedText className="text-body-sm font-semibold text-on-surface">
                          {project.projectTitle}
                        </TruncatedText>
                        {project.projectPath && (
                          <TruncatedText className="font-mono text-caption text-outline">
                            {abbreviateHomePath(project.projectPath)}
                          </TruncatedText>
                        )}
                      </div>
                    </div>
                    <Badge tone="primary">
                      {t("memory.recent.preview.projectSummary", {
                        sessions: project.pendingSessionCount,
                        turns: project.pendingTurnCount,
                      })}
                    </Badge>
                  </div>

                  <ul className="space-y-1.5 border-t border-theme-card-border/45 pt-2">
                    {shownSessions.map((session) => (
                      <li
                        className="flex min-w-0 items-center justify-between gap-2 text-caption"
                        key={session.sessionId}
                      >
                        <div className="flex min-w-0 flex-1 items-center gap-2">
                          <SessionShortIdChip
                            sessionId={session.shortId}
                            size="sm"
                            t={t}
                          />
                          <TruncatedText className="min-w-0 flex-1 text-on-surface-variant">
                            {session.title}
                          </TruncatedText>
                        </div>
                        <span className="shrink-0 font-mono text-outline">
                          {t("memory.recent.preview.turnsDelta", {
                            from: session.currentWatermark,
                            to: session.turnCount,
                          })}
                        </span>
                      </li>
                    ))}
                  </ul>

                  {remaining > 0 && (
                    <p className="text-caption text-on-surface-muted">
                      {t("memory.recent.preview.sessionsPreviewMore", {
                        count: remaining,
                      })}
                    </p>
                  )}
                </Panel>
              );
            })}
          </div>
        )}
      </div>
    </DialogFrame>
  );
}
