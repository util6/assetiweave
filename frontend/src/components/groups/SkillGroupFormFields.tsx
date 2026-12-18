import { type ReactNode, type RefObject, useCallback, useState } from "react";
import {
  type Control,
  Controller,
  type FieldErrors,
  type UseFormRegister,
  type UseFormSetValue,
} from "react-hook-form";
import { Code2 } from "lucide-react";
import type { Translator } from "../../i18n/I18nProvider";
import { isHexColor } from "../../theme/colorValidation";
import { DEFAULT_GROUP_COLOR_HEX } from "../../theme/themes";
import type { Asset, AssetGroupIconSvg } from "../../types";
import { DialogFrame } from "../foundation/DialogFrame";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { Switch } from "../ui/switch";
import { AssetPickerText, GroupField } from "./SkillGroupFormPrimitives";
import {
  type GroupFormValues,
  parseGroupIconSvgInput,
} from "./groupFormSchema";

export function filterGroupSkillAssets(assets: Asset[], query: string) {
  const normalizedQuery = query.trim().toLowerCase();
  if (!normalizedQuery) {
    return assets;
  }

  return assets.filter((asset) =>
    [asset.name, asset.description ?? "", asset.relative_path]
      .join(" ")
      .toLowerCase()
      .includes(normalizedQuery),
  );
}

export function useGroupIconSvgEditorState(
  iconSvg: AssetGroupIconSvg | null | undefined,
  setValue: UseFormSetValue<GroupFormValues>,
  t: Translator,
) {
  const [svgEditorOpen, setSvgEditorOpen] = useState(false);
  const [svgDraft, setSvgDraft] = useState("");
  const [svgError, setSvgError] = useState("");

  const openSvgEditor = useCallback(() => {
    setSvgDraft(iconSvg ? JSON.stringify(iconSvg, null, 2) : "");
    setSvgError("");
    setSvgEditorOpen(true);
  }, [iconSvg]);

  const closeSvgEditor = useCallback(() => {
    setSvgEditorOpen(false);
    setSvgDraft("");
    setSvgError("");
  }, []);

  const saveIconSvg = useCallback(() => {
    const input = svgDraft.trim();
    if (!input) {
      setValue("iconSvg", null, { shouldDirty: true });
      closeSvgEditor();
      return;
    }

    const result = parseGroupIconSvgInput(input);
    if (result) {
      setValue("iconSvg", result, { shouldDirty: true });
      closeSvgEditor();
      return;
    }

    setSvgError(t("group.icon.svgError"));
  }, [closeSvgEditor, setValue, svgDraft, t]);

  const clearIconSvg = useCallback(() => {
    setValue("iconSvg", null, { shouldDirty: true });
    closeSvgEditor();
  }, [closeSvgEditor, setValue]);

  const resetSvgEditor = useCallback(() => {
    setSvgEditorOpen(false);
    setSvgDraft("");
    setSvgError("");
  }, []);

  return {
    svgEditorOpen,
    svgDraft,
    svgError,
    setSvgDraft,
    openSvgEditor,
    closeSvgEditor,
    saveIconSvg,
    clearIconSvg,
    resetSvgEditor,
  };
}

export function GroupNameDescriptionFields({
  busy,
  errors,
  nameInputRef,
  register,
  t,
}: {
  busy: boolean;
  errors: FieldErrors<GroupFormValues>;
  nameInputRef: RefObject<HTMLInputElement | null>;
  register: UseFormRegister<GroupFormValues>;
  t: Translator;
}) {
  const { ref: nameFormRef, ...nameRegisterRest } = register("name");

  return (
    <>
      <GroupField
        error={errors.name ? t("group.form.error.nameRequired") : undefined}
        label={t("group.field.name")}
      >
        <Input
          {...nameRegisterRest}
          disabled={busy}
          ref={(element) => {
            nameFormRef(element);
            nameInputRef.current = element;
          }}
        />
      </GroupField>
      <GroupField label={t("group.field.description")}>
        <Input {...register("description")} disabled={busy} />
      </GroupField>
    </>
  );
}

export function GroupColorPickerField({
  busy,
  control,
  errors,
  t,
}: {
  busy: boolean;
  control: Control<GroupFormValues>;
  errors: FieldErrors<GroupFormValues>;
  t: Translator;
}) {
  return (
    <Controller
      control={control}
      name="color"
      render={({ field }) => (
        <GroupField
          error={
            errors.color ? t("group.form.error.colorInvalid") : undefined
          }
          label={t("group.field.colorCode")}
        >
          <div className="flex h-10 items-center gap-2 rounded-xl border border-theme-control-border bg-theme-control px-2 transition-[background-color,border-color,box-shadow,color] duration-200 focus-within:border-primary-strong/60">
            <input
              aria-label={t("group.field.color")}
              className="size-5 shrink-0 cursor-pointer rounded-xl border-0 bg-transparent p-0"
              disabled={busy}
              onChange={(event) => {
                field.onChange(event.target.value.toLowerCase());
              }}
              type="color"
              value={
                isHexColor(field.value) ? field.value : DEFAULT_GROUP_COLOR_HEX
              }
            />
            <Input
              aria-label={t("group.field.colorCode")}
              className="h-auto min-w-0 flex-1 border-0 bg-transparent p-0 font-mono text-code-md focus:border-transparent"
              disabled={busy}
              maxLength={7}
              onBlur={field.onBlur}
              onChange={(event) => field.onChange(event.target.value)}
              value={field.value}
            />
          </div>
        </GroupField>
      )}
    />
  );
}

export function GroupEnabledSwitchField({
  busy,
  className = "flex h-10 items-center gap-2 self-end rounded-xl border border-theme-control-border bg-theme-control px-3",
  control,
  label,
}: {
  busy: boolean;
  className?: string;
  control: Control<GroupFormValues>;
  label: string;
}) {
  return (
    <Controller
      control={control}
      name="enabled"
      render={({ field }) => (
        <label className={className}>
          <Switch
            checked={field.value}
            disabled={busy}
            onCheckedChange={field.onChange}
          />
          <span className="whitespace-nowrap text-body-sm text-on-surface-variant">
            {label}
          </span>
        </label>
      )}
    />
  );
}

export function GroupIconGlyphPreview({
  color,
  displayIcon,
  fallbackIcon,
  iconSvg,
  size = "sm",
}: {
  color: string;
  displayIcon: string;
  fallbackIcon: ReactNode;
  iconSvg?: AssetGroupIconSvg | null;
  size?: "sm" | "lg";
}) {
  const containerClassName =
    size === "lg"
      ? "grid size-16 shrink-0 place-items-center rounded-xl border text-title-md font-bold shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.5)]"
      : "grid size-9 shrink-0 place-items-center rounded-xl border text-[13px] font-bold";
  const svgClassName = size === "lg" ? "size-8" : "size-4";

  return (
    <span
      aria-hidden="true"
      className={containerClassName}
      style={{
        borderColor: `${color}66`,
        backgroundColor: `${color}${size === "lg" ? "1f" : "18"}`,
        color,
      }}
    >
      {iconSvg && iconSvg.paths.length > 0 ? (
        <svg
          aria-hidden="true"
          className={svgClassName}
          fill="currentColor"
          viewBox={iconSvg.view_box ?? "0 0 24 24"}
        >
          {iconSvg.paths.map((path, index) => (
            <path
              clipRule={path.clip_rule}
              d={path.d}
              fillRule={path.fill_rule}
              key={`${path.d}-${index}`}
            />
          ))}
        </svg>
      ) : displayIcon.trim() ? (
        displayIcon.trim().slice(0, 4)
      ) : (
        fallbackIcon
      )}
    </span>
  );
}

export function GroupAssetPickerList({
  assets,
  busy,
  onToggleAsset,
  ruleAssetIds,
  selectedAssetIds,
  t,
}: {
  assets: Asset[];
  busy: boolean;
  onToggleAsset: (assetId: string) => void;
  ruleAssetIds?: Set<string>;
  selectedAssetIds: Set<string>;
  t: Translator;
}) {
  return (
    <div className="grid max-h-72 gap-2 overflow-y-auto">
      {assets.length === 0 ? (
        <div className="rounded-xl border border-theme-card-border bg-theme-card/35 px-4 py-8 text-center text-body-sm text-on-surface-variant">
          {t("group.assets.empty")}
        </div>
      ) : (
        assets.map((asset) => {
          const isRule = ruleAssetIds?.has(asset.id) ?? false;
          const selected = selectedAssetIds.has(asset.id) || isRule;
          return (
            <label
              className="flex cursor-pointer items-center justify-between gap-3 rounded-xl border border-theme-card-border bg-theme-card/65 px-3 py-2 transition-[background-color,border-color,box-shadow,color] duration-200 hover:border-primary-strong/45"
              key={asset.id}
            >
              <span className="flex items-center gap-3">
                <input
                  checked={selected}
                  className="size-4 rounded-xl border-theme-control-border accent-primary"
                  disabled={busy}
                  onChange={() => onToggleAsset(asset.id)}
                  type="checkbox"
                />
                <AssetPickerText asset={asset} />
              </span>
              {isRule && (
                <span className="rounded-full border border-primary-strong/35 bg-primary/10 px-2.5 py-0.5 text-label-sm font-semibold uppercase text-primary">
                  {t("group.origin.rule")}
                </span>
              )}
            </label>
          );
        })
      )}
    </div>
  );
}

export function GroupIconSvgEditorDialog({
  onClear,
  onClose,
  onDraftChange,
  onSave,
  open,
  svgDraft,
  svgError,
  t,
}: {
  onClear: () => void;
  onClose: () => void;
  onDraftChange: (value: string) => void;
  onSave: () => void;
  open: boolean;
  svgDraft: string;
  svgError: string;
  t: Translator;
}) {
  if (!open) {
    return null;
  }

  return (
    <DialogFrame
      closeLabel={t("group.icon.closeSvg")}
      containerClassName="px-6"
      footer={
        <>
          <Button onClick={onClear} type="button" variant="ghost">
            {t("group.icon.clearSvg")}
          </Button>
          <div className="flex items-center gap-2">
            <Button onClick={onClose} type="button" variant="outline">
              {t("group.icon.cancelSvg")}
            </Button>
            <Button onClick={onSave} type="button">
              {t("group.icon.saveSvg")}
            </Button>
          </div>
        </>
      }
      footerClassName="justify-between"
      icon={<Code2 size={18} />}
      iconClassName="border-primary-strong/25 bg-primary/15 text-primary"
      layer="nested"
      onClose={onClose}
      size="xl"
      title={t("group.icon.svgEditorTitle")}
    >
      <div className="flex min-h-0 flex-col gap-3">
        <p className="text-body-sm text-on-surface-variant">
          {t("group.icon.svgEditorDescription")}
        </p>
        <label className="flex min-h-0 flex-1 flex-col gap-2">
          <span className="text-label-caps uppercase text-outline">
            {t("group.icon.svgInput")}
          </span>
          <textarea
            aria-label={t("group.icon.svgInput")}
            className="min-h-80 resize-y rounded-xl border border-theme-control-border bg-theme-control px-3 py-3 font-mono text-code-md text-on-surface outline-none transition-[background-color,border-color,box-shadow,color] duration-200 placeholder:text-outline focus:border-primary-strong/60"
            onChange={(event) => onDraftChange(event.target.value)}
            placeholder={t("group.icon.svgPlaceholder")}
            spellCheck={false}
            value={svgDraft}
          />
        </label>
        {svgError && (
          <p className="text-body-sm text-status-remove">{svgError}</p>
        )}
      </div>
    </DialogFrame>
  );
}
