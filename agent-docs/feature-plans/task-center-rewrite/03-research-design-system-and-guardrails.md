# 研究记录 03 · 设计系统原语、语义 token 与强制门禁

> 采集时间：2026-12-29 · 基线提交：`f9947247`（main）· 性质：事实与 API 细节，不做决策（决策见 `01-spec.md`）
> 行号对应采集当时的文件状态，代码演进后可能漂移。

## 1. 可复用原语 API

### DialogFrame — `components/foundation/DialogFrame.tsx`

- props 定义 26–52；默认值 57–79。**无 `open` prop**：内部 `<DialogPrimitive.Root modal open>`（277–285），由父级条件渲染控制
- `size`: `"sm" | "md" | "lg" | "xl" | "2xl"`（8），默认 `"md"`（79）；只映射 max-w：sm = max-w-md / md = max-w-xl / lg = max-w-2xl / xl = max-w-4xl / 2xl = max-w-5xl（11–17）。高度固定 `max-h-[92vh]`，需要 className 覆盖（180）
- `layer`: `"base" | "default" | "nested" | "top"`（9），默认 z-50 / z-40 / z-[60] / z-[70]（19–24）
- `hideHeader`（默认 false，70）：为 true 时不渲染 header，但传了 `title` 仍渲染 sr-only 的 Radix Title + Description（242–251）。`hasHeader = !hideHeader && (title || description || icon || headerActions || onClose)`（85–87）
- `headerClassName`（189–192，基础类含 `min-h-14 border-b ... px-5 py-3`）、`headerActions`（225）、`contentClassName`（252–256，基础 `min-h-0 flex-1 overflow-y-auto px-5 py-4`）、`footer` / `footerClassName`（260–269）、`containerClassName`（126–130）、`overlayClassName`（118–123）
- `busy`（默认 false）：阻断 Esc（134–138）、阻断外部 pointerdown（156–160）、禁用关闭按钮（227–232）、阻断 onOpenChange 关闭（279–283）
- `onClose` 驱动右上 X（226–239）与 Root onOpenChange；`closeLabel` 默认 `"Close"`（61，同时作 aria-label 与 title）；`closeButtonRef`（232）
- `onBackdropClick`：提供时阻止默认关闭并回调（171–174）
- `portal`（默认 true）+ `container`：仅在客户端 mounted 后走 Portal（112–113、286–292）
- `initialFocusRef`：`onOpenAutoFocus` 时 preventDefault 并 focus（139–144）；卸载时把焦点还给先前元素（88–110）
- **关键**：`onInteractOutside` / `onPointerDownOutside` 白名单 `[role="separator"], [data-separator], .ui-resize-handle, .ui-notification-shell, .ui-notification` 不触发关闭（145–175）——这是 ResizableColumns 可在 Dialog 内拖拽的前提
- 变体：`FullscreenDialogFrame`（4–28）= 去掉 size，强制 `size="2xl"` + `h-full max-h-none max-w-none rounded-none` + 顶部留 `--app-window-titlebar-height`

### PillTabs — `components/common/PillTabs.tsx`

- `PillTabItem<T>`：`{ id: T; label: string; count?: number; icon?: ReactNode; disabled?: boolean }`（11–17）
- props：`{ activeId: T; items; onSelect: (id, item) => void; ariaLabel?; className?; containerClassName?; fullWidth?; size?: "sm" | "md" }`（19–28），默认 `fullWidth=false`、`size="md"`（35–38）
- **纯受控**：`activeId` + `onSelect` 必填，无内部状态；`onSelect` 第二个参数回传 item（144）
- 尺寸：sm = `h-7 px-2.5 text-caption`、md = `h-8 px-3.5 text-body-sm`（136）；指示器 sm h-7 / md h-8（125）；`fullWidth` → 列表 `w-full` + 每项 `flex-1`（118、137）
- 视口容器 `overflow-x-auto`（110）；count 渲染为 `rounded-full bg-theme-control/80 px-1.5 text-[10px]`（154–158）

### Badge — `components/foundation/Badge.tsx` + `theme/recipes.ts:70-99`

- `tone`: `neutral | primary | create | update | remove | conflict`（74–81）；`size`: `xs | sm | md | auto`（82–87，默认 xs）；`emphasis`: `default | subtle`（88–91）
- 默认 tone=neutral / size=xs / emphasis=default（93–97）；Badge 额外写 `data-badge-size`（Badge.tsx:16）
- 高度契约常量 `BADGE_SIZE_MAX_HEIGHT_PX = { xs: 16, sm: 18, md: 20, auto: 20 }`（recipes.ts:48–53）；实际样式在 `styles/index.css:9-109`

### Button — `components/ui/button.tsx` + `surfaceButtonRecipe`（recipes.ts:130-160）

- `variant`: `default | destructive | outline | secondary | ghost | link`（134–146）；`size`: `default`(h-10 px-4 py-2) / `sm`(h-9 px-3.5) / `lg`(h-11 px-5) / `icon`(size-9) / `icon-sm`(size-8)（147–153）
- **className 可覆盖高度**：`cn(buttonVariants({ className, size, variant }))`（button.tsx:22），`cn = twMerge(clsx(...))`（lib/utils.ts:4-6），className 传在 cva 末位，tailwind-merge 后写者胜 → `className="h-8"` 可覆盖 h-10；另有 `asChild`（19）
- 其它 recipe：`iconButtonRecipe`（105–128，sm = size-8 / md = size-9，framed，danger）、`controlRecipe`（31–46，input / textarea / select = h-9 / frame）、`panelRecipe`（3–29，variant default | muted | inset | toolbar，padding none | sm | md | lg）、`toolbarSurfaceRecipe`（162–180）、`toolbarIconRecipe`（182–196）、`switchRecipe` / `switchThumbRecipe`（198–204）、`dialogRecipe`（101–103）、`badgeRecipe`

### TruncatedText / Tooltip

- `TruncatedText`：`lines?: 1 | 2 | 3 | false`（默认 1，13 / 74）、`as`（默认 "span"）、`inline`、`focusable`（17）、`tooltip`（默认 = children，114；`false` 关闭）、`tooltipSide` 默认 "top"、`tooltipAlign` 默认 "start"、`tooltipClassName`（20–23）；仅在真实溢出时才挂 tooltip（244–249）
- `LazyTooltip` props：`{ children(单个 ReactElement), content, align="start", side="top", className?, delayDuration?, disabled? }`（289–297），cloneElement 注入 hover / focus / esc 处理（456–524）
- `TooltipContent` 默认 `align="start" side="top" sideOffset=8 collisionPadding=12`、`z-[110]`、`max-w-[min(24rem,calc(100vw-2rem))]`（142–159）；`TooltipProvider` 默认 delay 300ms / skip 150ms（7–8）；`AnchoredTooltipPortal`（214–287）用 fixed 锚点 portal 到 body，规避祖先 transform / contain

### EmptyState / ErrorBoundary / Panel / Skeleton

- `EmptyState`（6–14）：`{ title(必填), description?, icon?, actions? }` + div 属性；内部是 `Panel variant="muted" padding="lg"` + `min-h-44`（18–27）
- `ErrorBoundary`（5–10）：class 组件，`{ children, fallback?: ReactNode | (error, reset) => ReactNode, onError?, onReset? }`；默认 fallback 为中文「组件渲染遇到问题」+ 重试按钮（49–73）
- `Panel`（7–21）：`panelRecipe({ padding, variant })` + div 属性，forwardRef
- Skeleton：`AppSkeleton`（必填非空 `label`，`layout` + `layoutProps`，`scope` 默认 "page"；label 为空会 throw，AppSkeleton.tsx:38-40）、`Skeleton`、`SkeletonText(lines=3)`、`SkeletonShell`、`SkeletonChrome`、`SkeletonCardGrid / Column / Columns / List / Surface`、`skeletonRecipes`；`Skeleton` 基础类 `ui-skeleton rounded-xl`（SkeletonPrimitive.tsx:17）

### ResizableColumns — `components/layout/ResizableColumns.tsx`

- props 40–54：`{ columns: ResizableColumnConfig[]; children; className?; handleClassName?; minimumWidth=0; responsiveClassName?; ariaLabel?; scrollBarLabel?; scrollLeftLabel?; scrollRightLabel?; scrollBarMode="always" | "auto" | "hidden"; separatorVariant="line" | "gap"; storageKey? }`
- `ResizableColumnConfig` 30–35：`{ defaultWeight; minSize?: number | string; maxSize?: number | string; minWidthScale? }`；未给 minSize 时用 `minimumWidth * (minWidthScale ?? 1)`（555–567）
- 持久化：优先读 `settings.columnLayouts[storageKey]`（124–132、152–192），用户交互后 `setColumnLayoutAsync` 写回 SQLite，**仅列数 2..16 且 `meta.isUserInteraction` 时**（322–344）；旧 localStorage 迁移 195–233
- 分隔条带 `.ui-resize-handle` 类（424）→ 与 DialogFrame 白名单匹配，**支持在 Dialog 内使用**
- 单子节点时退化为普通 grid 容器（403–416）；`scrollBarMode="always"` 会渲染底部自绘滚动条控件（495–550），Dialog 内建议 "hidden" / "auto"
- 导出工具：`resolveColumnMinWidths`（555）、`calculateScrollThumb`（581）

### 覆盖式右侧抽屉 / 检查器现状

- **无通用 SlideOver / Drawer / Sheet / Inspector 组件**。现有唯一「右侧抽屉」是 `components/memory/recent/MemoryRunsDrawer.tsx`：DialogFrame + `containerClassName="place-items-stretch justify-items-end p-0 sm:p-3"` + `className="h-full max-h-[96vh] max-w-4xl"`（221–230），内部 `md:grid-cols-[17rem_minmax(0,1fr)]`（246–249），`data-testid="memory-runs-drawer-body"`
- Popover 侧只有 hook：`components/common/useAnchoredPopover.ts` — `useAnchoredPopover({ width(必填), align="start" | "end", sideOffset=8, viewportPadding=12, dismissOnTouchStart=true, ignoreOutsideSelector?, ignoreScrollInsidePopover=false, repositionKey? })` 返回 `{ open, setOpen, toggle, position, triggerRef, popoverRef, updatePosition }`（21–46、92–101）；`computeAnchoredPopoverPosition` 纯函数（48）

## 2. 语义 token 与状态色

`frontend/tailwind.config.ts:11-61` 颜色全集（`rgb(var(--x) / <alpha-value>)`）：

- 基础：`background, surface, surface-lowest, surface-low, surface-card, surface-high, surface-highest, border, outline, outline-variant, on-surface, on-surface-variant, primary, primary-strong`
- 状态色（**仅这四个**）：`status-update, status-create, status-remove, status-conflict`（27–30）
- theme-*：`theme-card, theme-card-border, theme-card-header, theme-control, theme-control-hover, theme-control-border, theme-control-fg, theme-button-primary, theme-button-primary-hover, theme-button-primary-fg, theme-nav, theme-nav-hover, theme-nav-active, theme-nav-active-fg, theme-nav-active-border, theme-subnav, theme-toolbar, theme-switch, theme-switch-thumb, theme-switch-checked, theme-switch-checked-thumb`
- 字号（75–90）：`caption, body-xs, body-sm, body-md, code-xs, code-sm, code-md, label-xs, label-sm, label-caps, h2`。**没有 `title-sm` / `body-lg`**；颜色里**没有 `on-surface-muted`**
- ⚠️ `text-title-sm` 被 15 个文件、`text-on-surface-muted` 被 22 个文件使用，但 Tailwind / CSS 中均无定义 → 目前是**空操作类**，重写时不要指望它们生效
- 圆角（62–67 extend）：`rounded`(0.125rem)、`rounded-lg`(0.25rem)、`rounded-xl`(0.5rem)、`rounded-full`；`rounded-2xl` 来自 Tailwind 默认
- CSS 变量：`styles/index.css` 内定义 87 个 `--*`（如 `--theme-card-bg / -border / -header`、`--theme-control-*`、`--theme-scrim`、`--theme-shadow-card / -panel / -toolbar / -dialog / -control-inset / -active`、`--theme-glow`、`--theme-inset-highlight`、`--theme-panel-shadow`、`--theme-hover-lift`、`--theme-nav-indicator`，1357–1395），可直接 `rgb(var(--x)/α)` 使用
- 组件类集中在 `@layer components`（8+）：`.ui-badge*`、`.ui-rail / .ui-brand / .ui-nav-item*`、`.ui-pill-tabs-viewport / .ui-pill-tab / .ui-pill-indicator`、`.ui-menu`、`.ui-tooltip*`、`.ui-scrollbar-none`、`.ui-skeleton`、`.ui-resize-handle`

## 3. 强制门禁

### `frontend/src/architectureBoundaries.test.ts`（vitest，1212 行）

- 24–36：GlobalSettingsDialog 必须用 FullscreenDialogFrame，禁 `document.body.style.overflow` / `documentElement.style.overflow`
- 38–48：DialogFrame.tsx 禁 `style.overflow` / `previousDocumentOverflow` / `zIndexClasses` / `paddingClasses`，必须含 `layerClassName`
- 50–61：useConversationsController 禁 import `../components/`
- 63–76：ConversationsPage 禁若干 setter
- 78–138：turnJump 目录禁 import pages / components
- 140–237：ESLint 棘轮自检——业务代码禁裸截断类；白名单 `foundation/TruncatedText.tsx`、`ui/**`、`*.test.*`；`line-clamp-6/8` 允许
- 239–249：CSS 门禁——`frontend/src` 下所有 .css 禁 `text-overflow: ellipsis` 与 `-webkit-line-clamp:`
- 251–352：原生 `title=` 门禁 + 棘轮（基线 `scripts/native-title-baseline.json`）；每个文件出现数不得超过基线，**新文件上限 0**；允许 `DialogFrame title=`、`PageHeader title=`、`<svg><title>`
- 354–435：`rounded-sm` / `rounded-md` 门禁 + 棘轮（`scripts/rounded-corner-baseline.json`；未登记文件上限 0）
- 458–518：pages 禁直接用 CollapsibleHeader*；6 个 Prototype A 页面必须含 WorkspacePageShell；pages + components 禁 `onScrollCapture` / `data-collapsible-scroll` 等
- 541–561：**禁用未定义状态色**——拦截 `*-destructive` 与 `status-(danger|add|warning|success)`
- 563–595：退役组件名黑名单（含 `TaskSummaryBanner`、`MemoryRecentBanners`、`MemoryLastSyncBar` 等）
- 597–649：禁 `onNotify / onNotifyError / onNotifySuccess / onDismissNotification / showNotification / dismissNotification`
- 652–673：禁 `resolveAppIdentity(...)?.displayName` + `<Badge>` 组合（须用 AppBrandBadge）
- 675–712：WorkspacePageShell 页面相关约束（有 ToolbarSearch 必须配 DataToolbar；ResizableColumns 内禁放搜索框；禁 `grid-cols-[minmax(Npx,`）
- 716–732：**ADR-0010**——用 `useQuery / useInfiniteQuery / useAiBusinessBindings` 的 page 与 `*View.tsx` / `*Workspace.tsx` 必须渲染 `*Skeleton` 或 `ConversationLoadingState`
- 734–754：`<WorkspaceToolbarSlot>` 内禁 `<PageMetrics>`
- 756–802、1102–1132：未定义 theme token 门禁（`theme-border` 明确非法）
- 850–893、1134–1187：禁 `*StartedToast`；`await start*()` 或 `await *Sync / sync / refresh / install / upgrade / uninstall / checkUpdates / mutateAsync()` 的 async 函数体内禁 `notify.success()`（后台任务必须静默，进度归任务中心）
- 895–929、1189–1211：routeTree 路由需 `loader:` 与具名组件
- 另有 `ecosystemAdoption.test.ts`（禁 `isTauriRuntime` 重定义 / `__TAURI__` 探测、禁重新 import 若干模块）、`eslintConfig.test.ts`、`prettierConfig.test.ts`（tabWidth 2 / 双引号 / 分号）

### `eslint.config.mjs`

- 硬角规则 `assetiweave/no-hard-corners`（22–113）：在 `className` / `*ClassName` 属性与 `cn() / clsx() / cva()` 内匹配 `\brounded-(sm|md)\b`，按文件棘轮（未登记 = 0）；测试 / spec / `__fixtures__` 豁免（296–309）
- 裸截断规则（173–194）：`truncate | text-ellipsis | line-clamp-[123]` 出现在 className 属性或 `cn / clsx / cva` 内即 error；豁免 `foundation/TruncatedText.tsx`、`components/ui/**`、`*.test.*`（196–200）。**`line-clamp-4+` 不在拦截范围**
- 原生 title 规则（202–214）：白名单 `ui/**`、测试、`__fixtures__`、以及 baseline 里登记的旧文件
- Tauri 边界（167–171、216–242）：`@tauri-apps/api/*`、`@tauri-apps/plugin-*` 的静态导入与动态 import 仅限 `frontend/src/services/**`（类型导入允许）
- 通用：react-hooks rules-of-hooks = error、exhaustive-deps = warn、`no-explicit-any` = off、未用变量 warn（`^_` 忽略）。**没有**硬编码颜色 / 十六进制色规则，也**没有**「自创按钮」规则
- `pnpm lint:architecture` = 以 `ESLINT_ARCHITECTURE_ONLY=1` 只跑架构规则（scripts/lint-architecture.mjs:4-9）

### 行数上限（前端也有）

- `scripts/line-limits.mjs`：`SOFT_LINE_LIMIT=500`（仅提示）、`MAX_LINES=1000`（硬失败）（8–13）；基线棘轮：已登记文件以基线为硬上限，只许持平或下降（31–33、65–71）
- `scripts/check-frontend-line-limits.mjs` 扫描 `frontend/src` 下 .ts / .tsx / .css，排除 `.d.ts`、`*.test.ts(x)`、`.css`、`frontend/src/manuals/registry.ts`（9–38）
- `scripts/frontend-line-limits.baseline.json` 共 10 个登记文件，含 `frontend/src/components/tasks/TaskCenterModal.tsx = 1867`（当前实际 1414 行 → 还有 453 行余量）

### knip

- entry = `frontend/index.html`、`frontend/rendering-diagnostics.html`；project = `frontend/src/**/*.{ts,tsx}`；vitest entry = `frontend/src/**/*.test.{ts,tsx}`；`ignoreExportsUsedInFile: true`；`exclude: ["exports", "types", "duplicates"]`（27）→ 未使用导出 / 类型 / 重复不报，但**未使用文件与未使用依赖仍会报**（新文件必须被引用）；`ignoreDependencies: ["katex"]`
- `scripts/verify-changed.mjs:198-306` 前端计划含 `frontend:lint / knip / format / typecheck / test / artifacts-test / build / line-limits`；dev fast-track 只跑相关测试

### 前端测试约定

- vitest 4（`pnpm test` = `vitest run --config frontend/vite.config.ts`），`frontend/vite.config.ts:35-43` 仅配置 `pool: "forks"`，**无 environment / setupFiles** → 需要 DOM 的测试靠文件首行 docblock `/* @vitest-environment jsdom */`（全仓 145 个文件如此）
- @testing-library/react 16 + jsdom 29；测试与被测文件**同目录同名** `X.test.tsx`
- `data-testid` 无强制门禁，但已被 56 个 tsx 使用

## 4. i18n 约定

- 结构：`frontend/src/i18n/` — `messages.ts` 聚合 6 个域（catalog / common / conversations / memory / settings / agentSession）的中英资源（17–42）；`TranslationKey = keyof typeof zh`（26），`en` 必须 `Record<TranslationKey, string>`（30）→ **zh 增 key 则 en 必须同步**
- `types.ts`：`Translator = (key: TranslationKey, params?: Record<string, string | number>) => string`；`useI18n()` 返回 `{ locale, setLocale, t }`
- 资源为扁平点分 key（`resources/{zh,en}/*.ts`）。任务中心现有 key 全在 `common.ts`，前缀 `tasks.*`：`page.eyebrow | title | description`、`filter.all | running | completed | failed`、`action.clearCompleted | cancel | retry | clear`、`empty.title | description | select | noMatch`、`section.stages | activities | metrics | failures`、`status.queued | running | succeeded | failed | cancelled | partial`、`search.placeholder`；另有 `nav.rail.tasks`
- `i18n/messagesParity.test.ts` 强制 zh / en **键集合完全一致、值非空、值不得等于 key 本身、`{{param}}` 插值参数集合一致**（22–60）

## 5. 现成可复用的任务呈现工具

`components/tasks/taskPresentation.tsx`（186 行）：

- `formatTaskCategoryLabel(category?, kind?)`（42–60）：category 精确映射 + `TASK_KIND_LABELS` 兜底（23–40，**硬编码中文，未走 i18n**）
- `TaskStateBadge({ state, outcome?, className, ...spanProps })`（62–141）：**自绘 span，非 Badge 组件**；文案硬编码「排队中 / 运行中 / 取消中 / 部分成功 / 成功 / 已取消 / 失败」
- `TaskKindIcon({ kind, className="size-3.5" })`（143–170）
- `formatDuration(ms)`（172–176，< 1000ms 显示 `Nms`，否则 `x.xs`）、`formatTimeShort(dateStr?)`（178–186，`HH:MM:SS`，空值 `-`）

其它：`memoryRunsHelpers.ts:166 formatElapsed(ms)`、`memory/recent/recentModel.ts:639 formatShortTime(value)`、`conversations/conversationSearchHelpers.tsx:482 formatRelativeTime(iso)`、`utils/path.ts abbreviateHomePath`、`utils/error.ts formatErrorMessage`。

## 6. 关键风险（仅事实）

1. `TaskCenterModal.tsx` 在行数棘轮基线里（上限 1867，当前 1414）；新建拆分文件不受基线约束，但单个新文件 > 1000 行硬失败、> 500 行提示
2. 新文件若不被任何 import 引用，knip 会报未使用文件
3. `text-title-sm` / `text-on-surface-muted` 是未定义类（DialogFrame 自身 header 标题就用了 `text-title-sm`）
4. 任何原生 `title=` 属性在新文件里上限为 0；必须用 Tooltip / LazyTooltip / TruncatedText
5. 状态色只有 create / update / remove / conflict 四个合法
