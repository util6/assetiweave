import { useEffect, useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { FolderGit2, Sparkles, Trash2, Wrench } from "lucide-react";
import {
  skillAssetsQueryOptions,
  skillLocalPathRemappingsQueryOptions,
  sourcesQueryOptions,
} from "../../app/query/catalogQueries";
import { STATE_DOMAIN_PREFIXES } from "../../app/query/stateDomains";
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

export async function invalidateSkillsStateDomain(
  queryClient: ReturnType<typeof useQueryClient>,
): Promise<void> {
  const target = STATE_DOMAIN_PREFIXES.skills();
  await Promise.all(
    target.prefixes.map((queryKey) =>
      queryClient.invalidateQueries({ queryKey: [...queryKey] }),
    ),
  );
}

function normalizeRemapKeyForMatch(raw: string): string {
  return raw
    .trim()
    .replace(/^<|>$/g, "")
    .replace(/\\/g, "/")
    .replace(/\/+/g, "/")
    .replace(/\/$/, "")
    .toLowerCase();
}

export function SkillPathRemapDialog({
  currentSkillId = null,
  onClose,
  onUpdated,
  open,
  rawPath,
  skillSlug,
}: {
  currentSkillId?: string | null;
  onClose: () => void;
  onUpdated?: () => void;
  open: boolean;
  rawPath: string | null;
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
    const assets = assetsQuery.data ?? [];
    return assets.filter((asset) => {
      if (asset.kind !== "skill") return false;
      const source = sourceById.get(asset.source_id);
      return source ? source.enabled : true;
    });
  }, [assetsQuery.data, sourceById]);

  const existingMapping = useMemo(() => {
    if (!rawPath) return null;
    const rawKeys = new Set([
      normalizeRemapKeyForMatch(rawPath),
      normalizeRemapKeyForMatch(abbreviateHomePath(rawPath)),
    ]);
    return (
      (remappingsQuery.data ?? []).find(
        (entry) =>
          rawKeys.has(normalizeRemapKeyForMatch(entry.raw_path_key)) ||
          rawKeys.has(
            normalizeRemapKeyForMatch(abbreviateHomePath(entry.raw_path_key)),
          ),
      ) ?? null
    );
  }, [rawPath, remappingsQuery.data]);

  useEffect(() => {
    if (!open) return;
    setSearch("");
    setSelectedSkillId(existingMapping?.target_skill_id ?? currentSkillId ?? null);
  }, [currentSkillId, existingMapping?.target_skill_id, open, rawPath]);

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
      const aMatch = slugLower && (a.slug ?? a.name).toLowerCase() === slugLower ? 0 : 1;
      const bMatch = slugLower && (b.slug ?? b.name).toLowerCase() === slugLower ? 0 : 1;
      return aMatch - bMatch || a.name.localeCompare(b.name);
    });
  }, [search, skillSlug, sourceById, trackedSkills]);

  async function handleSave() {
    if (!rawPath || !selectedSkillId || busy) return;
    setBusy(true);
    try {
      await saveSkillLocalPathRemapping(rawPath, selectedSkillId);
      await invalidateSkillsStateDomain(queryClient);
      notify.success(t("conversation.skillRemap.savedToast"));
      onUpdated?.();
      onClose();
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      notify.error(t("conversation.skillRemap.errorToast", { message }));
    } finally {
      setBusy(false);
    }
  }

  async function handleClear(pathToClear: string) {
    if (busy) return;
    setBusy(true);
    try {
      await deleteSkillLocalPathRemapping(pathToClear);
      await invalidateSkillsStateDomain(queryClient);
      notify.success(t("conversation.skillRemap.clearedToast"));
      onUpdated?.();
      if (rawPath) {
        onClose();
      }
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      notify.error(t("conversation.skillRemap.errorToast", { message }));
    } finally {
      setBusy(false);
    }
  }

  if (!open) return null;

  const isManageMode = !rawPath;

  return (
    <DialogFrame
      busy={busy}
      description={t("conversation.skillRemap.description")}
      footer={
        <div className="flex w-full items-center justify-between gap-2">
          <div>
            {rawPath && existingMapping ? (
              <Button
                className="h-10 rounded-xl"
                disabled={busy}
                onClick={() => void handleClear(rawPath)}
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
              className="h-10 rounded-xl"
              disabled={busy}
              onClick={onClose}
              type="button"
              variant="outline"
            >
              {t("conversation.skillRemap.cancel")}
            </Button>
            {!isManageMode ? (
              <Button
                className="h-10 rounded-xl"
                disabled={busy || !selectedSkillId}
                onClick={() => void handleSave()}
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
              {t("conversation.skillInvocations.emptyRemapping")}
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
                      <Badge tone="primary">{target?.name ?? entry.target_skill_id}</Badge>
                    </div>
                    <div className="mt-1 font-mono text-caption text-on-surface-variant">
                      <TruncatedText>
                        {abbreviateHomePath(entry.raw_path_key)}
                      </TruncatedText>
                    </div>
                  </div>
                  <Button
                    className="h-9 shrink-0 rounded-xl"
                    disabled={busy}
                    onClick={() => void handleClear(entry.raw_path_key)}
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
          <div className="rounded-2xl border border-status-conflict/35 bg-status-conflict/8 px-3.5 py-2.5">
            <div className="flex items-center gap-2 text-caption font-medium text-status-conflict">
              <span>{t("conversation.skillRemap.rawPathLabel")}</span>
              {skillSlug ? <Badge tone="conflict">{skillSlug}</Badge> : null}
            </div>
            <div className="mt-1 font-mono text-body-sm text-on-surface">
              <TruncatedText>{abbreviateHomePath(rawPath)}</TruncatedText>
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
                const selected = selectedSkillId === skill.id;
                const sourceName = sourceById.get(skill.source_id)?.name ?? skill.source_id;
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
                        {abbreviateHomePath(skill.display_path ?? skill.relative_path)}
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
