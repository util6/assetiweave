import { RotateCcw } from "lucide-react";
import type { ReactNode } from "react";

import { Button } from "../../../ui/button";

/**
 * 单个运行参数行：标签 + 控件 + 独立重置按钮。
 *
 * 重置按钮只回退这一项到已保存值（T3 Code 的 per-field reset 语义），
 * 不影响同面板里其它未保存的改动。
 */
export function RuntimeParamsField({
  children,
  dirty,
  disabled,
  hint,
  id,
  label,
  onReset,
}: {
  children: ReactNode;
  dirty: boolean;
  disabled: boolean;
  hint?: string;
  id: string;
  label: string;
  onReset: () => void;
}) {
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex items-center justify-between gap-2">
        <label
          className="text-label-caps uppercase text-on-surface-variant"
          htmlFor={id}
        >
          {label}
        </label>
        <Button
          aria-label={`重置${label}`}
          disabled={disabled || !dirty}
          onClick={onReset}
          size="icon-sm"
          title={`重置${label}为已保存值`}
          variant="ghost"
        >
          <RotateCcw aria-hidden className="size-3.5" />
        </Button>
      </div>
      {children}
      {hint ? (
        <p className="text-label-caps text-on-surface-variant">{hint}</p>
      ) : null}
    </div>
  );
}
