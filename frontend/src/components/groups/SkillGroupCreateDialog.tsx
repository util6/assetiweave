import { Code2, FolderPlus } from "lucide-react";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { useForm } from "react-hook-form";
import { useI18n } from "../../i18n/I18nProvider";
import { DEFAULT_GROUP_COLOR_HEX } from "../../theme/themes";
import type { Asset, AssetGroupInput } from "../../types";
import { DialogFrame } from "../foundation/DialogFrame";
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

function generateRandomGroupColor(): string {
  const hue = Math.floor(Math.random() * 360);
  const saturation = 50 + Math.floor(Math.random() * 30);
  const lightness = 40 + Math.floor(Math.random() * 20);
  const s = saturation / 100;
  const l = lightness / 100;
  const a = s * Math.min(l, 1 - l);
  const f = (n: number) => {
    const k = (n + hue / 30) % 12;
    const color = l - a * Math.max(Math.min(k - 3, 9 - k, 1), -1);
    return Math.round(255 * color)
      .toString(16)
      .padStart(2, "0");
  };
  return `#${f(0)}${f(8)}${f(4)}`;
}

interface SkillGroupCreateDialogProps {
  assets: Asset[];
  busy: boolean;
  nextSortOrder: number;
  onClose: () => void;
  onSubmit: (input: AssetGroupInput, assetIds: string[]) => Promise<void>;
  open: boolean;
}

export function SkillGroupCreateDialog({
  assets,
  busy,
  nextSortOrder,
  onClose,
  onSubmit,
  open,
}: SkillGroupCreateDialogProps) {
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
      name: "",
      description: "",
      color: DEFAULT_GROUP_COLOR_HEX,
      displayIcon: "",
      iconSvg: null,
      enabled: true,
    },
  });

  const [query, setQuery] = useState("");
  const [selectedAssetIds, setSelectedAssetIds] = useState<Set<string>>(
    () => new Set(),
  );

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
  const selectedCount = useMemo(
    () => skillAssets.filter((asset) => selectedAssetIds.has(asset.id)).length,
    [selectedAssetIds, skillAssets],
  );

  useEffect(() => {
    if (!open) {
      return;
    }
    reset({
      name: "",
      description: "",
      color: generateRandomGroupColor(),
      displayIcon: "",
      iconSvg: null,
      enabled: true,
    });
    setQuery("");
    setSelectedAssetIds(new Set());
    resetSvgEditor();
  }, [open, reset, resetSvgEditor]);

  if (!open) {
    return null;
  }

  const onSubmitValid = async (values: GroupFormValues) => {
    const input = groupValuesToInput(values);
    await onSubmit(
      {
        ...input,
        sort_order: nextSortOrder,
        rules: { source_ids: [], relative_path_globs: [], name_contains: null },
      },
      [...selectedAssetIds],
    );
  };

  function toggleAsset(assetId: string) {
    setSelectedAssetIds((current) => {
      const next = new Set(current);
      if (next.has(assetId)) {
        next.delete(assetId);
      } else {
        next.add(assetId);
      }
      return next;
    });
  }

  function toggleAllVisible() {
    setSelectedAssetIds((current) => {
      const next = new Set(current);
      const allVisibleSelected =
        filteredAssets.length > 0 &&
        filteredAssets.every((asset) => next.has(asset.id));
      for (const asset of filteredAssets) {
        if (allVisibleSelected) {
          next.delete(asset.id);
        } else {
          next.add(asset.id);
        }
      }
      return next;
    });
  }

  const footer = (
    <div className="flex items-center justify-end gap-2">
      <Button disabled={busy} onClick={onClose} type="button" variant="outline">
        {t("group.dialog.cancel")}
      </Button>
      <Button disabled={busy} form={formId} type="submit">
        {t("group.createDialog.submit")}
      </Button>
    </div>
  );

  return (
    <>
      <DialogFrame
        busy={busy}
        closeLabel={t("group.dialog.close")}
        footer={footer}
        icon={<FolderPlus size={18} />}
        iconClassName="border-status-create/25 bg-status-create/15 text-status-create"
        initialFocusRef={nameInputRef}
        onClose={onClose}
        size="xl"
        title={t("group.createDialog.title")}
      >
        <form
          className="grid gap-4"
          id={formId}
          onSubmit={handleSubmit(onSubmitValid)}
        >
          <section className="grid gap-2 rounded-xl border border-theme-card-border bg-theme-card/65 p-3">
            <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)] items-end gap-2 max-[720px]:grid-cols-1">
              <GroupNameDescriptionFields
                busy={busy}
                errors={errors}
                nameInputRef={nameInputRef}
                register={register}
                t={t}
              />
            </div>

            <div className="grid grid-cols-[minmax(0,1fr)_auto_auto] items-end gap-3 max-[720px]:grid-cols-1">
              <GroupColorPickerField
                busy={busy}
                control={control}
                errors={errors}
                t={t}
              />

              <GroupField label={t("group.field.icon")}>
                <div className="flex h-10 items-center gap-2">
                  <GroupIconGlyphPreview
                    color={color}
                    displayIcon={displayIcon}
                    fallbackIcon={<FolderPlus size={16} />}
                    iconSvg={iconSvg}
                    size="sm"
                  />
                  <Input
                    {...register("displayIcon")}
                    aria-label={t("group.field.iconText")}
                    className="h-9 w-20 border-theme-control-border bg-theme-control font-mono text-code-md"
                    disabled={busy}
                    maxLength={4}
                    placeholder={t("group.field.iconHint")}
                  />
                  <Button
                    aria-label={t("group.icon.editSvg")}
                    className="h-9 shrink-0 px-2.5"
                    disabled={busy}
                    onClick={openSvgEditor}
                    title={t("group.icon.editSvg")}
                    type="button"
                    variant="outline"
                  >
                    <Code2 size={15} />
                  </Button>
                </div>
              </GroupField>

              <GroupEnabledSwitchField
                busy={busy}
                control={control}
                label={t("group.field.enabled")}
              />
            </div>
          </section>

          <section className="flex min-h-0 flex-1 flex-col gap-3">
            <AssetPickerHeader
              onQueryChange={setQuery}
              onToggleAll={toggleAllVisible}
              query={query}
              selectedCount={selectedCount}
              title={t("group.createDialog.assets")}
              totalCount={skillAssets.length}
            />

            <GroupAssetPickerList
              assets={filteredAssets}
              busy={busy}
              onToggleAsset={toggleAsset}
              selectedAssetIds={selectedAssetIds}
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
