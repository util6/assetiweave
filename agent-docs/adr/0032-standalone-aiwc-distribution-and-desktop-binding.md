# ADR-0032: AIWC 独立原子化分发、依赖边界净化与桌面端强绑定自动同步

- **状态**: Accepted（2026-12-29，Spec #565 全部落地：#566–#573）
- **日期**: 2026-12-29
- **修订关系**:
  - 延续 [ADR-0029](./0029-pure-kernel-vertical-slices-and-asset-service.md)（纯内核 `asset_core`、纵切多 Crate DAG 与 `asset_service` 组合根；在组合根引入 `desktop-slices` 默认特性，隔离纯桌面切片）。
  - 延续 [ADR-0027](./0027-single-machine-cockpit-de-tenantization.md)（单机本地 Cockpit 零租户约束）。
  - 延续 [ADR-0009](./0009-auroraqua-ui-frontend-architecture.md)（前端设置项组件与圆角/主题规范）。

---

## 1. 背景与痛点（Context）

在此前的架构与分发链路上，`aiwc`（AssetIWeave Native CLI）存在四项核心问题：

1. **桌面切片与 GUI 依赖反向污染 CLI**：`backend/asset_service` 无条件引入 `brand_icons` 与 `web_bridge`，且 `.config/hakari.toml` 未排除桌面壳 `assetiweave`，导致 `workspace-hack` 存在把桌面 GUI 依赖特性并集反向传播至纯后端与 `cli` 的风险；无头 Linux 分发场景缺乏硬性零 GUI 链接门禁。
2. **遗留 `assetiweave-engine` 与 `.cmd` 垫片残留**：`scripts/install.js`、`scripts/bundle-cli.js`、`desktop/src/adapters/cli_tools.rs` 仍保留已退役的独立 `assetiweave-engine` 打包、Windows `.cmd` shim 以及开发态默认 profile 漂移。
3. **桌面安装/升级与 Windows PATH 适配缺失**：桌面端安装与升级后未自动静默同步用户目录下的 `aiwc`；Windows 缺少 NSIS 安装/卸载钩子与原生 Win32 注册表（保留 `REG_EXPAND_SZ` + `WM_SETTINGCHANGE` 广播）管理；macOS 未检测真实登录 Shell `$PATH` 并处理路径遮蔽（`shadowed_by`）。
4. **独立发版与自更新未闭环**：`aiwc update` 与 `aiwc version --check-updates` 仅为占位假实现且错误路由为 `StartupIntent::WRITABLE`（无数据库环境无法运行）；发布流水线 `.github/workflows/release.yml` 未并行产出 5 平台独立原子化单二进制归档、`cli-manifest.json` 与跨平台一键安装脚本。

---

## 2. 核心架构决策（Decisions）

### 决策 1：依赖边界净化与特性隔离（#566）

- `backend/asset_service/Cargo.toml` 声明 `default = ["desktop-slices"]` 与 `desktop-slices = ["dep:brand_icons", "dep:web_bridge"]`；`backend/cli/Cargo.toml` 均以 `default-features = false` 依赖 `asset_service`。
- `.config/hakari.toml` 新增 `[traversal-excludes] workspace-members = ["assetiweave"]`，并将 `workspace-hack` 从 `desktop/Cargo.toml` 与 `scripts/workspace-dep-policy.json`（`allowedWorkspaceDeps["assetiweave"]`）移除，彻底杜绝桌面 GUI 依赖污染纯后端与 CLI。
- `scripts/install.js`、`scripts/bundle-cli.js`、`scripts/build-cli.js`、`scripts/run.js` 退役 `assetiweave-engine` 与 `.cmd` shim，`pnpm cli:install` 默认按 `--release` 构建单二进制 `aiwc`（开发快轨通过 `CARGO_PROFILE=debug` 启用）（#567）。

### 决策 2：双模式分发与锁步版本模型

`aiwc` 同时具备两种分发形态，共享同一版本号（与桌面端锁步发布，`package.json` / `desktop/tauri.conf.json` / `desktop/Cargo.toml` / `backend/cli/Cargo.toml` 强制一致）：

1. **桌面强绑定自动同步**：桌面客户端内置 `bundled-cli/cli/aiwc(.exe)`，非开发态启动（排除 `--startup-self-check`）在后台 `spawn_blocking` 中调用 `cli_tools::sync_on_startup`（#569），以同目录 `.aiwc-install.lock`（Rust 1.96 `std::fs::File::lock()`）和 SHA256 比对原子覆盖用户目录 `aiwc`（即使先前曾独立安装过）。设置界面通过独立的 `CliToolsInstallRow.tsx` 呈现安装状态、版本差异与 `shadowed_by` 提示（#570）。
2. **独立原子化单二进制产品**：面向无头 Linux 服务器与纯终端用户，通过发布仓 5 平台压缩包 + `cli-manifest.json` + 一键安装脚本独立分发与自更新。

### 决策 3：统一固定路径、跨平台 PATH 入侵边界与托管元数据契约（#568 / #569）

- **固定安装路径**：
  - macOS / Linux：`~/.local/bin/aiwc`，并建立相对软链接 `assetiweave-cli -> aiwc`。
  - Windows：`%LOCALAPPDATA%\AssetIWeave\bin\aiwc.exe`（不再生成 `.cmd` shim）。
- **PATH 入侵边界**：
  - macOS / Linux：通过 `$SHELL -lic` 检测真实登录 Shell `$PATH`；若缺失且 `path_auto_configured_once == false`，仅首次静默追加带标记的幂等配置块并将 `path_auto_configured_once` 置 `true`；用户后续手动移除后不再强行写回（设置页手动修复按钮始终强制配置）。
  - Windows：采用原生 Win32 `winreg` 读取/写入 `HKCU\Environment\Path`，严格保留 `REG_EXPAND_SZ`（避免 `%USERPROFILE%` 展开与 `setx` 1024 字符截断），并调用 `SendMessageTimeoutW(WM_SETTINGCHANGE)` 广播生效；安装包同步注册 `desktop/windows/nsis/installer-hooks.nsh`（`NSIS_HOOK_POSTINSTALL` / `NSIS_HOOK_POSTUNINSTALL`，卸载钩子受 `$UpdateMode != 1` 门禁保护，避免覆盖升级误删）。
- **托管元数据契约（`backend/asset_core/src/contracts/cli_install_meta.rs`）**：
  - 文件位置：`$ASSETIWEAVE_HOME/cli-install-meta.json`（`schema_version: 1`）。
  - 字段：`managed_by`（`desktop` | `standalone`）、`installed_version`、`installed_sha256`、`install_path`、`desktop_app_path`（可选）、`path_auto_configured_once`、`updated_at`。

### 决策 4：独立 `aiwc update` 与 `version --check-updates`（#571）

- `Commands::Version(_)`（含 `--check-updates`）与 `Commands::Update(_)` 统一路由至 `StartupIntent::STATIC`，零数据库启动、无需 `app.db` 即可运行。
- 拉取 `cli-manifest.json`（默认 `https://github.com/util6/assetiweave-releases/releases/latest/download/cli-manifest.json`，支持 `--manifest-url` / `ASSETIWEAVE_CLI_MANIFEST_URL` 覆写），使用 `semver` 对比版本。
- **安全与一致性**：未传 `--yes` 仅检查不改盘；下载流式写入同目录临时文件并校验 64 位 SHA256；解压严格拦截绝对路径、`..`、反斜杠及符号链接/硬链接（防 Tar Slip / Zip Slip）；在 `.aiwc-install.lock` 锁保护下原子替换（Unix `0o755` + `rename`，Windows `.old` 重命名热替换），回写 `managed_by: "standalone"`。
- **桌面托管防倒挂保护**：当 `managed_by == desktop` 且 `desktop_app_path` 仍然存在时，`aiwc update --yes` 默认非破坏性拒绝并提示通过桌面端升级；传 `--yes --force` 可强制切换为独立管理。若 `desktop_app_path` 已不存在（桌面端已卸载），自动放行独立更新。

### 决策 5：5 平台独立 CLI 发布流水线与 Linux 无头门禁（#572）

- `.github/workflows/release.yml` 新增与 `desktop-installers` 并行的 `cli-binaries` job，覆盖 5 个目标：`x86_64-unknown-linux-gnu`、`aarch64-unknown-linux-gnu`、`aarch64-apple-darwin`、`x86_64-apple-darwin`、`x86_64-pc-windows-msvc`。
- Linux `cli-binaries` **不安装任何 GTK / WebKit / X11 / Wayland apt 依赖**，构建后强制执行：
  1. `ldd` 断言零 `not found|lib(gtk|gdk|webkit|javascriptcoregtk|ayatana|appindicator|X11|wayland)`；
  2. `env -u DISPLAY -u WAYLAND_DISPLAY` 无头冒烟测试（`version --format json` 与 `skill builtin list --format json`）。
- `publish-release` 通过 `scripts/cli-manifest.mjs` 生成并强校验 `cli-manifest.json`（5 目标齐全、SHA256 一致）与 `SHA256SUMS.txt`，并上传 `scripts/install-aiwc.sh`（POSIX / bash 3.2 兼容，JSON 解析支持 `jq` → `python3` → `node` → `awk` 降级）与 `scripts/install-aiwc.ps1`（原生 Registry + `SendMessageTimeoutW`，禁用 `setx`）。

---

## 3. 实测验证数据（Verification & Measurements）

在 macOS arm64（Rust 1.96.0、`lto = "thin"`、`strip = true`）下实测 `cargo build --release -p cli --bin aiwc`：

- **产物体积**：`target/release/aiwc` = **51M**（内含完整进程内 `sqlx`/SQLite、`tantivy`+`jieba` 全文检索引擎、`rquickjs` 内嵌 JS 运行时、`acp` 协议栈及 `reqwest`/rustls 自更新模块）。
- **动态链接库（`otool -L target/release/aiwc`）**：仅链接 4 个 macOS 系统库：
  - `/System/Library/Frameworks/Security.framework/Versions/A/Security`
  - `/usr/lib/libiconv.2.dylib`
  - `/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation`
  - `/usr/lib/libSystem.B.dylib`
- **依赖树纯净度（`cargo tree -p cli`）**：零 `web_bridge`、`brand_icons`、`axum`、`quick-xml`、`tauri`、`objc2`、`swift-rs`。
- **残留审计**：`scripts/install.js`、`scripts/bundle-cli.js`、`desktop/src/adapters/cli_tools/` 中零 `assetiweave-engine` 打包、零 `.cmd` shim、零 `powershell` PATH 调用（仅 `desktop/src/adapters/cli_tools/mod.rs:57` 保留前端兼容字段说明注释）。

---

## 4. 守卫与回归基线

- `scripts/release-audit.js`、`scripts/ci-workflow-consistency.test.mjs`、`scripts/check-cross-platform-guards.mjs`、`scripts/cli-manifest.test.mjs`、`scripts/install-aiwc.test.mjs` 已统一接入 `pnpm guards:test` 与 CI，防止以下退化：
  - 桌面 GUI 依赖或 `workspace-hack` 回流至 `assetiweave` / `cli`；
  - `release.yml` 缺失 5 平台矩阵、Linux `ldd` 门禁或 `cli-manifest.mjs` 校验；
  - `desktop/tauri.windows.conf.json` 丢失 `installerHooks` 或 `.nsh` 行尾漂移；
  - `install-aiwc.ps1` 引入 `setx` 或 `.sh` 脚本使用裸执行/非 POSIX 语法。
