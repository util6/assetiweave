import { Code2, Save } from "lucide-react";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { useForm } from "react-hook-form";
import { useI18n } from "../../i18n/I18nProvider";
import type { SkillBackupTaskSnapshot } from "../../services/catalog";
import { DEFAULT_GROUP_COLOR_HEX } from "../../theme/themes";
import type { Asset, AssetGroup, AssetGroupDetail } from "../../types";
import { getBackupableSkillAssetsByIds } from "../../utils/skillBackup";
import {
  isSkillBackupRunning,
  SkillBackupButtonContent,
  SkillBackupInlineProgress,
} from "../backup/SkillBackupProgress";
import { DialogFrame } from "../foundation/DialogFrame";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import {
  filterGroupSkillAssets,
  GroupAssetPickerList,
  GroupColorPickerField,
  GroupEnabledSwitchField,
  GroupIconGlyphPreview,
  GroupIconSvgEditorDialog,
  GroupNameDescriptionFields,
  useGroupIconSvgEditorState,
} from "./SkillGroupFormFields";
import { AssetPickerHeader, GroupField } from "./SkillGroupFormPrimitives";
import {
  type GroupFormValues,
  groupFormResolver,
  groupValuesToInput,
} from "./groupFormSchema";

interface SkillGroupEditDialogProps {
  assets: Asset[];
  backupTask?: SkillBackupTaskSnapshot | null;
  busy: boolean;
  detail: AssetGroupDetail | null;
  onBackup?: (assetIds: string[]) => Promise<void>;
  onClose: () => void;
  onSubmit: (group: AssetGroup, manualAssetIds: string[]) => Promise<void>;
}

export function SkillGroupEditDialog({
  assets,
  backupTask,
  busy,
  detail,
  onBackup,
  onClose,
  onSubmit,
}: SkillGroupEditDialogProps) {
  const { t } = useI18n();
  const formId = useId();
  const nameInputRef = useRef<HTMLInputElement>(null);

  const {
    control,
    formState: { errors },
    handleSubmit,
    register,
    reset,
    setValue,
    watch,
  } = useForm<GroupFormValues>({
    resolver: groupFormResolver,
    defaultValues: {
      name: detail?.group.name ?? "",
      description: detail?.group.description ?? "",
      color: detail?.group.color ?? DEFAULT_GROUP_COLOR_HEX,
      displayIcon: detail?.group.display_icon ?? "",
      iconSvg: detail?.group.icon_svg ?? null,
      enabled: detail?.group.enabled ?? true,
    },
  });

  const [query, setQuery] = useState("");
  const [manualAssetIds, setManualAssetIds] = useState<Set<string>>(
    () => new Set(detail?.manual_asset_ids ?? []),
  );

  const name = watch("name");
  const description = watch("description");
  const color = watch("color");
  const displayIcon = watch("displayIcon");
  const iconSvg = watch("iconSvg");

  const {
    svgEditorOpen,
    svgDraft,
    svgError,
    setSvgDraft,
    openSvgEditor,
    closeSvgEditor,
    saveIconSvg,
    clearIconSvg,
    resetSvgEditor,
  } = useGroupIconSvgEditorState(iconSvg, setValue, t);

  const skillAssets = useMemo(
    () =>
      assets
        .filter((asset) => asset.kind === "skill")
        .sort((left, right) => left.name.localeCompare(right.name)),
    [assets],
  );
  const filteredAssets = useMemo(
    () => filterGroupSkillAssets(skillAssets, query),
    [query, skillAssets],
  );
  const ruleAssetIds = useMemo(
    () =>
      new Set(
        (detail?.members ?? [])
          .filter(
            (member) =>
              member.origin === "rule" || member.origin === "manual_and_rule",
          )
          .map((member) => member.asset_id),
      ),
    [detail?.members],
  );
  const skillAssetsById = useMemo(
    () => new Map(skillAssets.map((asset) => [asset.id, asset])),
    [skillAssets],
  );
  const draftMemberAssetIds = useMemo(() => {
    const memberIds = new Set<string>(manualAssetIds);
    for (const assetId of ruleAssetIds) {
      memberIds.add(assetId);
    }
    return [...memberIds];
  }, [manualAssetIds, ruleAssetIds]);
  const backupAssets = useMemo(
    () => getBackupableSkillAssetsByIds(skillAssetsById, draftMemberAssetIds),
    [draftMemberAssetIds, skillAssetsById],
  );

  useEffect(() => {
    if (!detail) {
      return;
    }
    reset({
      name: detail.group.name ?? "",
      description: detail.group.description ?? "",
      color: detail.group.color ?? DEFAULT_GROUP_COLOR_HEX,
      displayIcon: detail.group.display_icon ?? "",
      iconSvg: detail.group.icon_svg ?? null,
      enabled: detail.group.enabled ?? true,
    });
    setManualAssetIds(new Set(detail.manual_asset_ids ?? []));
    setQuery("");
    resetSvgEditor();
  }, [detail, reset, resetSvgEditor]);

  if (!detail) {
    return null;
  }
  const backupAssetCount = backupAssets.length;
  const backupActionLabel =
    backupAssetCount > 0
      ? t("backup.action.backupCount", { count: backupAssetCount })
      : t("backup.action.allInDirectory");

  const onSubmitValid = async (values: GroupFormValues) => {
    if (!detail) {
      return;
    }
    const input = groupValuesToInput(values);
    await onSubmit(
      {
        ...detail.group,
        ...input,
        color: input.color ?? detail.group.color,
      },
      [...manualAssetIds],
    );
  };

  function toggleManualAsset(assetId: string) {
    setManualAssetIds((current) => {
      const next = new Set(current);
      if (next.has(assetId)) {
        next.delete(assetId);
      } else {
        next.add(assetId);
      }
      return next;
    });
  }

  const footer = (
    <>
      <div className="max-[640px]:grid">
        {onBackup && (
          <>
            <Button
              className="max-[640px]:w-full"
              disabled={
                busy ||
                backupAssetCount === 0 ||
                isSkillBackupRunning(backupTask ?? null)
              }
              onClick={() =>
                void onBackup(backupAssets.map((asset) => asset.id))
              }
              type="button"
              variant="outline"
            >
              <SkillBackupButtonContent
                assetIds={backupAssets.map((asset) => asset.id)}
                defaultLabel={backupActionLabel}
                task={backupTask ?? null}
                t={t}
              />
            </Button>
            <SkillBackupInlineProgress
              assetIds={backupAssets.map((asset) => asset.id)}
              task={backupTask ?? null}
              t={t}
            />
          </>
        )}
      </div>
      <div className="flex items-center justify-end gap-2 max-[640px]:grid max-[640px]:grid-cols-2">
        <Button
          disabled={busy}
          onClick={onClose}
          type="button"
          variant="outline"
        >
          {t("group.dialog.cancel")}
        </Button>
        <Button disabled={busy} form={formId} type="submit">
          <Save size={16} />
          {t("group.editDialog.submit")}
        </Button>
      </div>
    </>
  );

  return (
    <>
      <DialogFrame
        busy={busy}
        closeLabel={t("group.dialog.close")}
        footer={footer}
        footerClassName="justify-between max-[640px]:flex-col max-[640px]:items-stretch"
        icon={<Save size={18} />}
        iconClassName="border-status-update/25 bg-status-update/15 text-status-update"
        initialFocusRef={nameInputRef}
        onClose={onClose}
        size="xl"
        title={t("group.editDialog.title")}
      >
        <form
          className="grid gap-4"
          id={formId}
          onSubmit={handleSubmit(onSubmitValid)}
        >
          <section className="grid gap-4 rounded-xl border border-theme-card-border bg-theme-card/65 p-4">
            <div className="grid grid-cols-[17rem_minmax(0,1fr)] gap-4 max-[760px]:grid-cols-1">
              <div className="grid gap-3 rounded-xl border border-theme-card-border bg-theme-card-header/45 p-4">
                <div className="grid grid-cols-[4rem_minmax(0,1fr)] items-center gap-3">
                  <GroupIconGlyphPreview
                    color={color}
                    displayIcon={displayIcon}
                    fallbackIcon={<Save size={24} />}
                    iconSvg={iconSvg}
                    size="lg"
                  />
                  <div className="min-w-0">
                    <TruncatedText
                      as="p"
                      className="text-title-sm font-bold text-on-surface"
                    >
                      {name.trim() || detail.group.name}
                    </TruncatedText>
                    <TruncatedText
                      as="p"
                      className="mt-1 text-body-sm text-on-surface-variant"
                    >
                      {description.trim() ||
                        detail.group.description ||
                        t("group.noDescription")}
                    </TruncatedText>
                  </div>
                </div>
                <GroupEnabledSwitchField
                  busy={busy}
                  className="flex h-10 w-full items-center justify-between gap-3 rounded-xl border border-theme-control-border bg-theme-control px-3"
                  control={control}
                  label={t("group.field.enabled")}
                />
              </div>

              <div className="grid min-w-0 gap-4">
                <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)] gap-3 max-[760px]:grid-cols-1">
                  <GroupNameDescriptionFields
                    busy={busy}
                    errors={errors}
                    nameInputRef={nameInputRef}
                    register={register}
                    t={t}
                  />
                </div>

                <div className="grid grid-cols-[minmax(0,1fr)_minmax(18rem,1.1fr)] items-end gap-3 max-[900px]:grid-cols-1">
                  <GroupColorPickerField
                    busy={busy}
                    control={control}
                    errors={errors}
                    t={t}
                  />

                  <GroupField label={t("group.field.icon")}>
                    <div className="flex h-10 min-w-0 items-center gap-2">
                      <Input
                        {...register("displayIcon")}
                        aria-label={t("group.field.iconText")}
                        className="h-10 min-w-0 flex-1 border-theme-control-border bg-theme-control font-mono text-code-md"
                        disabled={busy}
                        maxLength={4}
                        placeholder={t("group.field.iconHint")}
                      />
                      <Button
                        aria-label={t("group.icon.editSvg")}
                        aria-pressed={Boolean(iconSvg)}
                        className="h-10 shrink-0 px-3"
                        disabled={busy}
                        onClick={openSvgEditor}
                        title={t("group.icon.editSvg")}
                        type="button"
                        variant="outline"
                      >
                        <Code2 size={15} />
                        <span>{t("group.field.iconCode")}</span>
                      </Button>
                    </div>
                  </GroupField>
                </div>
              </div>
            </div>
          </section>

          <section className="grid gap-3 rounded-xl border border-theme-card-border bg-theme-card/65 p-3">
            <AssetPickerHeader
              onQueryChange={setQuery}
              query={query}
              selectedCount={draftMemberAssetIds.length}
              title={t("group.editDialog.assets")}
              totalCount={skillAssets.length}
            />

            <GroupAssetPickerList
              assets={filteredAssets}
              busy={busy}
              onToggleAsset={toggleManualAsset}
              ruleAssetIds={ruleAssetIds}
              selectedAssetIds={manualAssetIds}
              t={t}
            />
          </section>
        </form>
      </DialogFrame>

      <GroupIconSvgEditorDialog
        onClear={clearIconSvg}
        onClose={closeSvgEditor}
        onDraftChange={setSvgDraft}
        onSave={saveIconSvg}
        open={svgEditorOpen}
        svgDraft={svgDraft}
        svgError={svgError}
        t={t}
      />
    </>
  );
}
