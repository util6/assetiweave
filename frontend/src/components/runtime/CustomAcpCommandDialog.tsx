import { useState } from "react";
import { DialogFrame } from "../foundation/DialogFrame";
import { Button } from "../ui/button";
import { Input } from "../ui/input";

/**
 * 登记本机自定义 ACP 命令（Issue 379）。
 *
 * 只用「可执行路径 + 字面量参数」两个输入：这是 ACP 启动向量的最小完备描述，
 * 额外的 env / 认证配置属于后续阶段，不在这里预埋半成品字段。
 */
export function CustomAcpCommandDialog({
  busy,
  error,
  onClose,
  onSubmit,
  open,
}: {
  busy: boolean;
  error: string | null;
  onClose: () => void;
  onSubmit: (input: {
    args: string[];
    displayName: string;
    executable: string;
  }) => void;
  open: boolean;
}) {
  const [displayName, setDisplayName] = useState("");
  const [executable, setExecutable] = useState("");
  const [args, setArgs] = useState("");
  const [touched, setTouched] = useState(false);

  if (!open) return null;

  const parsedArgs = args
    .split(/\s+/)
    .map((token) => token.trim())
    .filter(Boolean);
  const valid = displayName.trim().length > 0 && executable.trim().length > 0;

  return (
    <DialogFrame
      busy={busy}
      onClose={onClose}
      size="md"
      title="添加本地自定义 ACP 命令"
      description="登记一个本机已有的 ACP 可执行文件，保存后会立即出现在列表中，可直接探活。"
      footer={
        <div className="flex items-center justify-end gap-2">
          <Button onClick={onClose} type="button" variant="outline">
            取消
          </Button>
          <Button
            disabled={busy}
            onClick={() => {
              setTouched(true);
              if (!valid) return;
              onSubmit({
                args: parsedArgs,
                displayName: displayName.trim(),
                executable: executable.trim(),
              });
            }}
            type="button"
            variant="default"
          >
            {busy ? "登记中…" : "保存并登记"}
          </Button>
        </div>
      }
    >
      <div className="flex flex-col gap-3">
        <label className="flex flex-col gap-1.5">
          <span className="text-label-caps text-on-surface-variant">
            显示名称
          </span>
          <Input
            autoFocus
            onChange={(event) => setDisplayName(event.target.value)}
            placeholder="例如：本地自研 ACP"
            value={displayName}
          />
        </label>
        <label className="flex flex-col gap-1.5">
          <span className="text-label-caps text-on-surface-variant">
            可执行文件路径
          </span>
          <Input
            onChange={(event) => setExecutable(event.target.value)}
            placeholder="/usr/local/bin/my-acp"
            spellCheck={false}
            value={executable}
          />
        </label>
        <label className="flex flex-col gap-1.5">
          <span className="text-label-caps text-on-surface-variant">
            启动参数（空格分隔，可选）
          </span>
          <Input
            onChange={(event) => setArgs(event.target.value)}
            placeholder="--stdio"
            spellCheck={false}
            value={args}
          />
        </label>
        {touched && !valid ? (
          <p className="text-label-caps text-status-remove">
            显示名称与可执行文件路径都不能为空。
          </p>
        ) : null}
        {error ? (
          <p className="text-body-sm text-status-remove">{error}</p>
        ) : null}
      </div>
    </DialogFrame>
  );
}
