import { useEffect, useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { FolderGit2, Sparkles, Trash2, Wrench } from "lucide-react";
import {
  skillAssetsQueryOptions,
  skillLocalPathRemappingsQueryOptions,
  sourcesQueryOptions,
} from "../../app/query/catalogQueries";
import { invalidateStateDomain } from "../../app/query/stateDomains";
import { useI18n } from "../../i18n/I18nProvider";
import {
  deleteSkillLocalPathRemapping,
  saveSkillLocalPathRemapping,
} from "../../services/skills/skills";
import { notify } from "../../store/notifications/notificationStore";
import { abbreviateHomePath } from "../../utils/path";
import { Badge } from "../foundation/Badge";
import { DialogFrame } from "../foundation/DialogFrame";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { Input } from "../ui/input";

function normalizeLocalKeyForComparison(raw: string): string {
  const unwrapped = raw.trim().replace(/^<|>$/g, "").trim();
  const unified = unwrapped.replace(/\\/g, "/");
  const isUnc = unified.startsWith("//");
  const isAbs = unified.startsWith("/");
  const segments = unified
    .split("/")
    .filter((segment) => segment.length > 0 && segment !== ".")
    .map((segment) => segment.toLowerCase());
  const joined = segments.join("/");
  if (isUnc) return `//${joined}`;
  if (isAbs) return `/${joined}`;
  return joined;
}

function stripSkillEntrySuffix(key: string): string {
  return key.endsWith("/skill.md") ? key.slice(0, -"/skill.md".length) : key;
}

export function SkillPathRemapDialog({
  currentSkillId = null,
  onClose,
  open,
  rawPath,
  rawPathKey = null,
  skillSlug,
}: {
  currentSkillId?: string | null;
  onClose: () => void;
  open: boolean;
  rawPath: string | null;
  rawPathKey?: string | null;
  skillSlug?: string | null;
}) {
  const { t } = useI18n();
  const queryClient = useQueryClient();
  const [search, setSearch] = useState("");
  const [selectedSkillId, setSelectedSkillId] = useState<string | null>(
    currentSkillId,
  );
  const [busy, setBusy] = useState(false);

  const assetsQuery = useQuery({
    ...skillAssetsQueryOptions(),
    enabled: open,
  });
  const sourcesQuery = useQuery({
    ...sourcesQueryOptions(),
    enabled: open,
  });
  const remappingsQuery = useQuery({
    ...skillLocalPathRemappingsQueryOptions(),
    enabled: open,
  });

  const sourceById = useMemo(
    () => new Map((sourcesQuery.data ?? []).map((src) => [src.id, src])),
    [sourcesQuery.data],
  );

  const trackedSkills = useMemo(() => {
    if (!sourcesQuery.isSuccess) return [];
    const assets = assetsQuery.data ?? [];
    return assets.filter((asset) => {
      if (asset.kind !== "skill") return false;
      const source = sourceById.get(asset.source_id);
      return Boolean(source?.enabled);
    });
  }, [assetsQuery.data, sourceById, sourcesQuery.isSuccess]);

  const existingMapping = useMemo(() => {
    const candidateRaw = rawPathKey || rawPath;
    if (!candidateRaw) return null;
    const normalized = normalizeLocalKeyForComparison(candidateRaw);
    const dirKey = stripSkillEntrySuffix(normalized);
    return (
      (remappingsQuery.data ?? []).find((entry) => {
        const entryKey = normalizeLocalKeyForComparison(entry.raw_path_key);
        const entryDir = stripSkillEntrySuffix(entryKey);
        return (
          entryKey === normalized ||
          (dirKey.length > 0 && (entryKey === dirKey || entryDir === dirKey))
        );
      }) ?? null
    );
  }, [rawPath, rawPathKey, remappingsQuery.data]);

  useEffect(() => {
    if (!open) return;
    setSearch("");
    setSelectedSkillId(currentSkillId ?? null);
  }, [currentSkillId, open, rawPath, rawPathKey]);

  const effectiveSelectedSkillId =
    selectedSkillId ?? existingMapping?.target_skill_id ?? null;

  const filteredSkills = useMemo(() => {
    const needle = search.trim().toLowerCase();
    const list = needle
      ? trackedSkills.filter((skill) => {
          const sourceName = sourceById.get(skill.source_id)?.name ?? "";
          return `${skill.name} ${skill.slug ?? ""} ${sourceName} ${skill.relative_path}`
            .toLowerCase()
            .includes(needle);
        })
      : trackedSkills;
    const slugLower = skillSlug?.trim().toLowerCase() ?? "";
    return [...list].sort((a, b) => {
      const aMatch =
        slugLower && (a.slug ?? a.name).toLowerCase() === slugLower ? 0 : 1;
      const bMatch =
        slugLower && (b.slug ?? b.name).toLowerCase() === slugLower ? 0 : 1;
      return aMatch - bMatch || a.name.localeCompare(b.name);
    });
  }, [search, skillSlug, sourceById, trackedSkills]);

  async function runRemapAction(
    action: () => Promise<string | null>,
    closeOnSuccess: boolean,
  ) {
    if (busy) return;
    setBusy(true);
    try {
      const toastMessage = await action();
      await invalidateStateDomain(queryClient, "skills");
      if (toastMessage) {
        notify.success(toastMessage);
      }
      if (closeOnSuccess) {
        onClose();
      }
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      notify.error(t("conversation.skillRemap.errorToast", { message }));
    } finally {
      setBusy(false);
    }
  }

  function handleSave() {
    const saveTarget = rawPathKey || rawPath;
    if (!saveTarget || !effectiveSelectedSkillId) return;
    void runRemapAction(async () => {
      await saveSkillLocalPathRemapping(saveTarget, effectiveSelectedSkillId);
      return t("conversation.skillRemap.savedToast");
    }, true);
  }

  function handleClear(keyToClear: string) {
    void runRemapAction(async () => {
      const removed = await deleteSkillLocalPathRemapping(keyToClear);
      if (!removed) {
        notify.warning(t("conversation.skillRemap.notFoundToast"));
        return null;
      }
      return t("conversation.skillRemap.clearedToast");
    }, Boolean(rawPath || rawPathKey));
  }

  if (!open) return null;

  const isManageMode = !rawPath && !rawPathKey;

  return (
    <DialogFrame
      busy={busy}
      closeLabel={t("common.close")}
      description={t("conversation.skillRemap.description")}
      footer={
        <div className="flex w-full items-center justify-between gap-2">
          <div>
            {!isManageMode && existingMapping ? (
              <Button
                disabled={busy}
                onClick={() => handleClear(existingMapping.raw_path_key)}
                type="button"
                variant="outline"
              >
                <Trash2 className="mr-1.5 size-4" />
                {t("conversation.skillRemap.clear")}
              </Button>
            ) : null}
          </div>
          <div className="flex items-center gap-2">
            <Button
              disabled={busy}
              onClick={onClose}
              type="button"
              variant="outline"
            >
              {t("common.cancel")}
            </Button>
            {!isManageMode ? (
              <Button
                disabled={busy || !effectiveSelectedSkillId}
                onClick={handleSave}
                type="button"
                variant="default"
              >
                {t("conversation.skillRemap.save")}
              </Button>
            ) : null}
          </div>
        </div>
      }
      icon={<Wrench className="size-4 text-status-conflict" />}
      onClose={onClose}
      size="lg"
      title={
        isManageMode
          ? t("conversation.skillRemap.existingTitle")
          : t("conversation.skillRemap.title")
      }
    >
      {isManageMode ? (
        <div className="flex max-h-[360px] flex-col gap-2 overflow-y-auto pr-1">
          {(remappingsQuery.data ?? []).length === 0 ? (
            <div className="rounded-2xl border border-theme-card-border bg-theme-control/45 p-6 text-center text-body-sm text-on-surface-variant">
              {t("conversation.skillRemap.emptySaved")}
            </div>
          ) : (
            (remappingsQuery.data ?? []).map((entry) => {
              const target = trackedSkills.find(
                (skill) => skill.id === entry.target_skill_id,
              );
              return (
                <div
                  className="flex items-center justify-between gap-3 rounded-2xl border border-theme-card-border bg-theme-card/80 px-3.5 py-2.5"
                  data-saved-remapping-key={entry.raw_path_key}
                  key={entry.raw_path_key}
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <Badge tone="primary">
                        {target?.name ?? entry.target_skill_id}
                      </Badge>
                    </div>
                    <div className="mt-1 font-mono text-caption text-on-surface-variant">
                      <TruncatedText>
                        {abbreviateHomePath(entry.raw_path_key)}
                      </TruncatedText>
                    </div>
                  </div>
                  <Button
                    className="shrink-0"
                    disabled={busy}
                    onClick={() => handleClear(entry.raw_path_key)}
                    size="sm"
                    type="button"
                    variant="outline"
                  >
                    <Trash2 className="mr-1.5 size-3.5" />
                    {t("conversation.skillRemap.removeRow")}
                  </Button>
                </div>
              );
            })
          )}
        </div>
      ) : (
        <div className="flex flex-col gap-3">
          <div className="rounded-2xl border border-status-conflict/35 bg-status-conflict/10 px-3.5 py-2.5">
            <div className="flex items-center gap-2 text-caption font-medium text-status-conflict">
              <span>{t("conversation.skillRemap.rawPathLabel")}</span>
              {skillSlug ? <Badge tone="conflict">{skillSlug}</Badge> : null}
            </div>
            <div className="mt-1 font-mono text-body-sm text-on-surface">
              <TruncatedText>
                {abbreviateHomePath(rawPath ?? rawPathKey ?? "")}
              </TruncatedText>
            </div>
          </div>

          <Input
            onChange={(event) => setSearch(event.target.value)}
            placeholder={t("conversation.skillRemap.searchPlaceholder")}
            value={search}
          />

          <div className="flex max-h-[280px] flex-col gap-1.5 overflow-y-auto pr-1">
            {filteredSkills.length === 0 ? (
              <div className="rounded-2xl border border-theme-card-border bg-theme-control/45 p-5 text-center text-body-sm text-on-surface-variant">
                {t("conversation.skillRemap.emptySkills")}
              </div>
            ) : (
              filteredSkills.map((skill) => {
                const selected = effectiveSelectedSkillId === skill.id;
                const sourceName =
                  sourceById.get(skill.source_id)?.name ?? skill.source_id;
                return (
                  <Button
                    className={`h-auto w-full flex-col items-stretch justify-start gap-1 rounded-2xl border px-3 py-2 text-left shadow-none ${
                      selected
                        ? "border-primary/55 bg-primary/10 text-on-surface"
                        : "border-theme-card-border/70 bg-theme-card/65 text-on-surface hover:border-primary/35 hover:bg-theme-control/60"
                    }`}
                    data-remap-candidate-id={skill.id}
                    key={skill.id}
                    onClick={() => setSelectedSkillId(skill.id)}
                    type="button"
                    variant="ghost"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="flex min-w-0 items-center gap-1.5 font-mono text-body-sm font-semibold">
                        <Sparkles className="size-3.5 shrink-0 text-primary" />
                        <TruncatedText>{skill.name}</TruncatedText>
                      </span>
                      <Badge tone="neutral">{sourceName}</Badge>
                    </div>
                    <div className="flex items-center gap-1.5 font-mono text-caption text-on-surface-variant">
                      <FolderGit2 className="size-3 shrink-0" />
                      <TruncatedText>
                        {abbreviateHomePath(
                          skill.display_path ?? skill.relative_path,
                        )}
                      </TruncatedText>
                    </div>
                  </Button>
                );
              })
            )}
          </div>
        </div>
      )}
    </DialogFrame>
  );
}
