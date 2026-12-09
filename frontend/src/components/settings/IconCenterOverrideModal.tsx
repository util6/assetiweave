import { AlertCircle, RotateCcw, Sparkles } from "lucide-react";
import { useEffect, useState } from "react";
import {
  useResetBrandIconOverride,
  useSetBrandIconOverride,
} from "../../app/query/brandIconQueries";
import { normalizeBrandKey } from "../../store/brandIcons/brandIconStore";
import type { BrandIconEntry } from "../../types/brandIcons";
import { AppBrandBadge } from "../apps/AppBrandBadge";
import { Badge } from "../foundation/Badge";
import { DialogFrame } from "../foundation/DialogFrame";
import { Panel } from "../foundation/Panel";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { Textarea } from "../ui/textarea";

function formatError(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

export interface IconCenterOverrideModalProps {
  open: boolean;
  entry: BrandIconEntry | null;
  initialBrandKey?: string;
  onClose: () => void;
}

/**
 * 图标中心单条品牌/运行时自定义编辑弹窗（Issue 394）。
 *
 * 严格遵循 AssetIWeave UI `DialogFrame(layer="nested")` 与标准 `h-10` 底栏按钮规范，
 * 所有 SVG 安全消毒与 Hex 校验由后端 `set_brand_icon_override` 裁决，拦截错误清晰回显。
 */
export function IconCenterOverrideModal({
  open,
  entry,
  initialBrandKey = "",
  onClose,
}: IconCenterOverrideModalProps) {
  const isCreateMode = entry === null;
  const setOverride = useSetBrandIconOverride();
  const resetOverride = useResetBrandIconOverride();

  const [brandKeyDraft, setBrandKeyDraft] = useState("");
  const [svgDraft, setSvgDraft] = useState("");
  const [clearSvg, setClearSvg] = useState(false);
  const [displayIconDraft, setDisplayIconDraft] = useState("");
  const [accentDraft, setAccentDraft] = useState("");
  const [errorText, setErrorText] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setBrandKeyDraft(entry?.brandKey ?? initialBrandKey);
    setSvgDraft("");
    setClearSvg(false);
    setDisplayIconDraft(entry?.customized ? entry.legacyIcon : "");
    setAccentDraft(entry?.accentColor ?? "");
    setErrorText(null);
  }, [entry, initialBrandKey, open]);

  const effectiveBrandKey = normalizeBrandKey(entry?.brandKey ?? brandKeyDraft);
  const busy = setOverride.isPending || resetOverride.isPending;

  const trimmedSvg = svgDraft.trim();
  const trimmedDisplayIcon = displayIconDraft.trim();
  const trimmedAccent = accentDraft.trim();

  const previewOverride = {
    svgContent: clearSvg ? null : trimmedSvg || entry?.svgContent || undefined,
    displayIcon: trimmedDisplayIcon || undefined,
    accentColor: trimmedAccent || undefined,
  };

  const handleSave = async () => {
    if (!effectiveBrandKey) {
      setErrorText("请输入品牌或自定义 ACP 运行时 ID（例如 my-acp）");
      return;
    }
    setErrorText(null);
    try {
      await setOverride.mutateAsync({
        brandKey: effectiveBrandKey,
        svgContent: clearSvg ? "" : trimmedSvg || undefined,
        displayIcon: trimmedDisplayIcon || (entry?.customized ? "" : undefined),
        accentColor: trimmedAccent || (entry?.accentColor ? "" : undefined),
      });
      onClose();
    } catch (error) {
      setErrorText(formatError(error));
    }
  };

  const handleReset = async () => {
    if (!effectiveBrandKey) return;
    setErrorText(null);
    try {
      await resetOverride.mutateAsync(effectiveBrandKey);
      onClose();
    } catch (error) {
      setErrorText(formatError(error));
    }
  };

  return open ? (
    <DialogFrame
      busy={busy}
      description="自定义当前租户下的品牌矢量 SVG、文字占位与品牌主色；非法脚本或跨站外链会被后端安全消毒器拦截。"
      footer={
        <div className="flex w-full items-center justify-between gap-3">
          <div>
            {entry?.customized ? (
              <Button
                className="h-10 gap-1.5"
                disabled={busy}
                onClick={handleReset}
                type="button"
                variant="outline"
              >
                <RotateCcw className="size-4" />
                恢复默认
              </Button>
            ) : null}
          </div>
          <div className="flex items-center gap-2.5">
            <Button
              className="h-10"
              disabled={busy}
              onClick={onClose}
              type="button"
              variant="outline"
            >
              取消
            </Button>
            <Button
              className="h-10"
              disabled={busy}
              onClick={handleSave}
              type="button"
              variant="default"
            >
              {setOverride.isPending ? "保存中…" : "保存"}
            </Button>
          </div>
        </div>
      }
      icon={<Sparkles className="size-4" />}
      layer="nested"
      onClose={onClose}
      size="lg"
      title={
        entry
          ? `自定义图标 · ${entry.displayName}`
          : "自定义品牌 / ACP 实例图标"
      }
    >
      <div className="flex flex-col gap-4">
        <Panel className="flex items-center justify-between gap-4" padding="md">
          <div className="flex items-center gap-4">
            <AppBrandBadge
              appKind={effectiveBrandKey || "custom"}
              className="size-14 shrink-0 rounded-2xl"
              displayName={
                entry?.displayName ?? (effectiveBrandKey || "Custom")
              }
              override={previewOverride}
              tone="brand"
            />
            <AppBrandBadge
              appKind={effectiveBrandKey || "custom"}
              className="size-14 shrink-0 rounded-2xl"
              displayName={
                entry?.displayName ?? (effectiveBrandKey || "Custom")
              }
              override={previewOverride}
              tone="theme"
            />
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <span className="text-body-sm font-semibold text-on-surface">
                  实时预览（品牌色 / 主题色）
                </span>
                {entry ? <Badge tone="neutral">{entry.brandKey}</Badge> : null}
              </div>
              <p className="mt-1 text-caption text-on-surface-variant">
                支持 `currentColor` 着色、多图元 `stroke` 与浮点
                `viewBox`，浅/深色主题自动适配。
              </p>
            </div>
          </div>
        </Panel>

        {isCreateMode ? (
          <div className="flex flex-col gap-1.5">
            <label
              className="text-body-sm font-medium text-on-surface"
              htmlFor="icon-center-brand-key"
            >
              品牌 / 自定义 ACP 运行时 ID
            </label>
            <Input
              id="icon-center-brand-key"
              onChange={(event) => setBrandKeyDraft(event.target.value)}
              placeholder="例如 my-custom-acp 或 cline"
              value={brandKeyDraft}
            />
          </div>
        ) : null}

        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <div className="flex flex-col gap-1.5">
            <label
              className="text-body-sm font-medium text-on-surface"
              htmlFor="icon-center-display-icon"
            >
              文字占位（1–2 字符，无 SVG 时生效）
            </label>
            <Input
              id="icon-center-display-icon"
              maxLength={4}
              onChange={(event) => setDisplayIconDraft(event.target.value)}
              placeholder={entry?.legacyIcon || "例如 AC"}
              value={displayIconDraft}
            />
          </div>

          <div className="flex flex-col gap-1.5">
            <label
              className="text-body-sm font-medium text-on-surface"
              htmlFor="icon-center-accent-color"
            >
              品牌强调色（#RRGGBB）
            </label>
            <Input
              id="icon-center-accent-color"
              maxLength={7}
              onChange={(event) => setAccentDraft(event.target.value)}
              placeholder="#RRGGBB"
              value={accentDraft}
            />
          </div>
        </div>

        <div className="flex flex-col gap-1.5">
          <div className="flex items-center justify-between gap-2">
            <label
              className="text-body-sm font-medium text-on-surface"
              htmlFor="icon-center-svg-input"
            >
              自定义 SVG 代码
            </label>
            <div className="flex items-center gap-2">
              {entry?.svgContent ? (
                <Button
                  className="h-7 px-2.5 text-caption"
                  onClick={() => {
                    setSvgDraft(entry.svgContent);
                    setClearSvg(false);
                  }}
                  type="button"
                  variant="ghost"
                >
                  载入当前 SVG
                </Button>
              ) : null}
              {entry?.customized ? (
                <Button
                  className="h-7 px-2.5 text-caption"
                  onClick={() => {
                    setSvgDraft("");
                    setClearSvg(true);
                  }}
                  type="button"
                  variant="ghost"
                >
                  清除自定义 SVG
                </Button>
              ) : null}
            </div>
          </div>
          <Textarea
            className="min-h-36 font-mono text-caption"
            id="icon-center-svg-input"
            onChange={(event) => {
              setSvgDraft(event.target.value);
              setClearSvg(false);
              setErrorText(null);
            }}
            placeholder={
              clearSvg
                ? "保存时将清除自定义矢量并回落到下层图标"
                : '粘贴 <svg viewBox="0 0 24 24">…</svg>（留空则保留现有矢量）'
            }
            value={svgDraft}
          />
        </div>

        {errorText ? (
          <div
            className="flex items-start gap-2 rounded-xl border border-status-remove/40 bg-status-remove/10 px-3.5 py-2.5 text-body-sm text-status-remove"
            role="alert"
          >
            <AlertCircle className="mt-0.5 size-4 shrink-0" />
            <span>{errorText}</span>
          </div>
        ) : null}
      </div>
    </DialogFrame>
  ) : null;
}
