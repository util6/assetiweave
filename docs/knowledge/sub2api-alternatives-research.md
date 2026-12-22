# sub2API 同类高星开源项目调研

> **调研日期**：2026-12-18（UTC）
> **数据口径**：全部 star / fork / 语言 / 协议 / 最近推送时间均通过 GitHub REST API（`gh api repos/OWNER/REPO`，本机已登录账号 `util6`）实时读取，采样时间 **2026-12-18T01:23:56Z**。star 数为采样瞬间快照，会随时间变化，引用时请注明获取日期。
> **基准项目**：[Wei-Shaw/sub2api](https://github.com/Wei-Shaw/sub2api) — 47,681 stars · 10,392 forks · Go · LGPL-3.0 · 最近推送 2026-12-17 · 未归档
> **官方简介**：一站式开源中转服务，让 Claude、OpenAI、Gemini、Grok 订阅统一接入，支持拼车共享，更高效分摊成本，原生工具无缝使用。

---

## 0. 一句话结论

sub2API 的本质是 **「订阅账号池 + 多租户 API Key 分发 + Token 级计费/支付 + 智能调度」** 四合一。市面上的同类项目基本只在其中 1~2 个维度上高度重合：

- **最像 sub2API（订阅账号 → 统一 API）**：[CLIProxyAPI](https://github.com/router-for-me/CLIProxyAPI)（60.9k，热度更高，但**无多租户计费/支付**）、[claude-relay-service](https://github.com/Wei-Shaw/claude-relay-service)（12.9k，**同作者**作品）、[AIClient2API](https://github.com/justlovemaki/AIClient2API)（9.1k）。
- **最像 sub2API（多租户计费与分发）**：[new-api](https://github.com/QuantumNous/new-api)（53.7k）、[one-api](https://github.com/songquanpeng/one-api)（37.6k，但已明显放缓）、[LiteLLM](https://github.com/BerriAI/litellm)（65.2k）。
- **两者都要（订阅池 + 统一调度/计费但偏轻）**：[GPT-Load](https://github.com/tbphp/gpt-load)（7.3k）、[Manifest LLM Gateway](https://github.com/mnfst/llm-gateway)（7.7k）。
- **编程 Agent 本地代理/协议转换**：[claude-code-router](https://github.com/musistudio/claude-code-router)（38.6k）、[opencodex](https://github.com/lidge-jun/opencodex)（19.1k）、[copilot-api](https://github.com/ericc-ch/copilot-api)（4.2k）等。

---

## 1. 基准画像：sub2API 到底做了什么

据其 README（[中文版](https://github.com/Wei-Shaw/sub2api/blob/main/README_CN.md)）：

- **项目概述**：「Sub2API 是一个 AI API 网关平台，用于分发和管理 AI 产品订阅的 API 配额。用户通过平台生成的 API Key 调用上游 AI 服务，平台负责鉴权、计费、负载均衡和请求转发。」
- **核心能力**：多账号管理（OAuth / API Key 多类型上游）· 面向终端用户的 API Key 分发 · Token 级精确计费与成本计算 · 智能调度与粘性会话 · 用户级/账号级并发与速率限制 · **内置支付系统**（易支付、支付宝官方、微信官方、Stripe）· Web 管理后台 · iframe 嵌入外部系统。
- **技术栈**：Go 1.27 + Gin + Ent；Vue 3 前端；PostgreSQL 15+；Redis 7+。
- **定位关键词**：「Subscription Quota Distribution」——**面向"拼车/共享订阅号池"的商用化运营后台**，而不只是开发者本地的协议转换器。

> 对比维度说明：下文每个项目都标注与 sub2API 的「相似点 / 差异」，重点看四件事：
> ① 是否依赖**订阅/OAuth 账号**（而非纯 API Key）；② 是否有**多租户 + 计费/支付**；③ 是否只做**协议转换/代理**；④ 是否适合**对外运营分发**（多用户授权、配额、封禁、支付）。

---

## 2. 类别 A：订阅/账号转 API 的中转站（与 sub2API 最直接同类）

| 项目 | Stars | 语言 | License | 最近推送 | 一句话定位 | 与 sub2API 的相似 / 差异 |
|---|---:|---|---|---|---|---|
| [Wei-Shaw/sub2api](https://github.com/Wei-Shaw/sub2api)（基准） | 47,681 | Go | LGPL-3.0 | 2026-12-17 | 订阅配额分发平台，拼车共享 + 计费 + 支付 + 后台 | — |
| [router-for-me/CLIProxyAPI](https://github.com/router-for-me/CLIProxyAPI) | **60,868** | Go | MIT | 2026-12-17 | 把 Antigravity、ChatGPT Codex、Claude Code、Grok Build、Muse Code、Devin 封装成 OpenAI/Gemini/Claude/Codex 兼容 API | **最直接同类且 star 更高**：OAuth 登录、多账号轮询、多协议与 WebSocket。**差异**：偏开发者自托管代理，v6.10.0 起移除内置用量统计（需外挂面板），无多租户计费/支付/拼车运营体系 |
| [Wei-Shaw/claude-relay-service](https://github.com/Wei-Shaw/claude-relay-service) | 12,871 | JavaScript | MIT | 2026-12-17 | 「CRS-自建 Claude Code 镜像」，Claude/OpenAI/Gemini/Droid 订阅统一接入、拼车共享 | **同作者同源作品**，定位描述与 sub2API 几乎逐字一致；**差异**：Node.js 技术栈、更轻量，能力边界小于 sub2API 的完整计费/支付后台 |
| [justlovemaki/AIClient2API](https://github.com/justlovemaki/AIClient2API) | 9,055 | JavaScript | GPL-3.0 | 2026-12-12 | 多协议自托管 AI 代理：Antigravity、Codex、Grok、Kiro、OpenAI、Claude 与自定义供应商；Provider 池、智能路由、自动故障转移 | **相似**：多订阅账号池化 + OpenAI/Claude/Gemini 协议互转。**差异**：无多租户计费/支付；GPL-3.0 对二次商用分发有传染性。注：旧地址 `justlovemaki/AIClient-2-API` 会重定向到 `AIClient2API` |
| [basketikun/chatgpt2api](https://github.com/basketikun/chatgpt2api) | 7,145 | Go | MIT | 2026-12-08 | ChatGPT 官网接口纯协议逆向（Go），号池管理，兼容 OpenAI 协议，支持导入 CPA、sub2api 号池 | **相似**：号池 + OpenAI 兼容；**差异**：针对 ChatGPT Web 逆向而非订阅配额分发，无计费/支付；与 sub2api 可**互相导号池**（生态互补） |
| [KarpelesLab/teamclaude](https://github.com/KarpelesLab/teamclaude) | 565 | JavaScript | MIT | 2026-12-16 | 面向 Claude Code / Codex 的多账号代理：池化 Claude Max、ChatGPT/Codex、API Key 与第三方后端，按配额轮换 | **相似**：订阅号池 + 按额度轮换；**差异**：面向小团队自用，无计费/支付/多租户运营 |
| [wenyi401/ikik-api](https://github.com/wenyi401/ikik-api) | 225 | Go | LGPL-3.0 | 2026-09-17 | **基于 Sub2API 二开**：共享私有账号池、拼车池、免费模型清单，新增 Kiro 订阅接入 | **相似**：直接 fork 衍生，几乎 1:1；**差异**：star 很低、最近推送停在 2026-09，仅适合作为「二次开发参考样本」 |

> 备注：用户提到的 **`sub2claude`** 在 GitHub 搜索仅命中 `congwa/sub2claude`（4 stars），未形成高星同类项目；GitHub 上另有一个同名易混淆仓库 [PlaygrndLabs/sub2api](https://github.com/PlaygrndLabs/sub2api)（22 stars，Cloudflare Worker 版 CLIProxyAPI 部署），**并非** `Wei-Shaw/sub2api`。检索时需按 owner 区分。

---

## 3. 类别 B：通用 LLM API 网关 / 多模型分发与计费

| 项目 | Stars | 语言 | License | 最近推送 | 一句话定位 | 与 sub2API 的相似 / 差异 |
|---|---:|---|---|---|---|---|
| [BerriAI/litellm](https://github.com/BerriAI/litellm) | **65,237** | Python | MIT（`litellm/enterprise/` 除外，GitHub 标 NOASSERTION） | 2026-12-18 | 100+ LLM API 统一为 OpenAI 格式；成本追踪、护栏、负载均衡、日志、虚拟 Key | **相似**：虚拟 Key 分发、预算、负载均衡、成本核算。**差异**：上游是**官方 API Key**（不玩订阅号池/OAuth 拼车）；无支付宝/微信等支付体系；企业级 SDK 生态。适合生产网关，不是拼车站 |
| [QuantumNous/new-api](https://github.com/QuantumNous/new-api) | **53,684** | Go | AGPL-3.0 | 2026-12-17 | 自托管 AI 网关：OpenAI/Claude/Gemini 兼容、模型路由、访问控制、用量与成本核算 | **相似**：多租户、渠道管理、令牌/额度、计费与充值（one-api 系最强演进版）。**差异**：上游默认是 API Key 渠道（新版可接部分反代渠道/插件），不是以订阅号池为核心；AGPL-3.0。注意：旧地址 `Calcium-Ion/new-api` 已重定向至 `QuantumNous/new-api` |
| [songquanpeng/one-api](https://github.com/songquanpeng/one-api) | 37,587 | JavaScript（后端 Go，API 统计归为 JS/Vue） | MIT | 2026-01-09 | 经典 LLM API 管理与 Key 二次分发系统，单二进制 + Docker | **相似**：令牌分发、渠道负载均衡、额度计费，是 sub2API 这类平台的「前辈」。**差异**：纯 API Key 上游，无订阅号池/拼车；**最近推送已停约 11 个月**，适合作为历史基线或 fork 底座 |
| [Portkey-AI/gateway](https://github.com/Portkey-AI/gateway) | 13,522 | TypeScript | MIT | 2026-11-20 | 高速 AI Gateway，路由 1,600+ LLM，内置 50+ Guardrails | **相似**：统一 API、路由/回退/负载均衡。**差异**：面向生产应用的可观测与护栏，无订阅账号池、无用户充值/支付；偏企业基础设施 |
| [maximhq/bifrost](https://github.com/maximhq/bifrost) | 10,510 | Go | Apache-2.0 | 2026-12-18 | 高性能 AI 网关（LLM + MCP + Agent 网关），10,000+ 模型、故障转移、语义缓存、虚拟 Key、预算 | **相似**：虚拟 Key、预算/限流、负载均衡。**差异**：官方 API 上游为主，主打极低开销（标称 5k RPS 下 <200µs），无拼车/支付 |
| [higress-group/higress](https://github.com/higress-group/higress) | 9,989 | Go | Apache-2.0 | 2026-12-10 | 云原生 AI Native API Gateway（基于 Envoy 生态） | **相似**：多模型代理、限流、可观测。**差异**：K8s/网关基础设施层产品，不是「账号运营/计费站」，不管理订阅账号池 |
| [coaidev/coai](https://github.com/coaidev/coai) | 9,338 | TypeScript | Apache-2.0 | 2026-03-12 | 多租户 AI 一站式方案：内置管理与**计费/充值/订阅**、200+ 模型、35+ 供应商、聊天前台 | **相似**：多租户 + 信用/订阅计费 + 成本管理，最接近 sub2API 的「运营平台」形态。**差异**：侧重对外的 Chat 门户与计费，渠道以 API 供应商为主；**最近推送约 9 个月前**，活跃度需核实 |
| [mnfst/llm-gateway](https://github.com/mnfst/llm-gateway) | 7,713 | TypeScript | MIT | 2026-12-17 | Manifest LLM Gateway：把 API Key、**订阅（Subscriptions）**、本地模型接到一个 OpenAI 兼容端点，按 tag 分账/预算、失败回退 | **相似**：明确支持「订阅接入 + 统一 OpenAI 端点 + 成本追踪 + 预算上限」。**差异**：面向开发者/团队自托管，无对外用户充值/支付皮肤与拼车运营 |
| [tbphp/gpt-load](https://github.com/tbphp/gpt-load) | 7,272 | Go | MIT | 2026-12-14 | 自托管 AI 网关：多渠道多凭据（**API Key 与订阅账号同机制**：Codex、Claude、Antigravity、Grok），调度、容错、日志与用量 | **相似**：订阅号池 + 多凭据调度 + 会话亲和 + 用量成本估算，最接近 sub2API 的「号池调度内核」。**差异**：无多租户充值/支付后台；面向团队自托管 |
| [looplj/axonhub](https://github.com/looplj/axonhub) | 5,559 | Go | Apache-2.0 | 2026-12-17 | 开源 AI Gateway：任意 SDK 调 100+ LLM，故障转移、负载均衡、成本控制、端到端追踪 | **相似**：统一网关 + 负载均衡 + 成本。**差异**：偏可观测/追踪的 API Key 网关，无订阅拼车与支付 |
| [cita-777/metapi](https://github.com/cita-777/metapi) | 3,350 | TypeScript | MIT | 2026-12-17 | **元聚合网关**：把分散在 New API / One API / OneHub / DoneHub / Veloera / AnyRouter / **Sub2API** 等站点汇聚成一个 API Key 入口，自动发现模型、智能路由、成本最优 | **相似**：路由与成本最优调度。**差异**：它是「中转站之上的聚合层」，消费而非替代 sub2API，可与 sub2API 组合使用 |
| [MartialBE/one-hub](https://github.com/MartialBE/one-hub) | 2,895 | Go | Apache-2.0 | 2026-02-19 | one-api 衍生版：更多模型、统计页面、完善的函数调用 | **相似**：one-api 系分发与计费。**差异**：同为 API Key 上游；最近推送约 10 个月前，活跃度下降 |
| [yym68686/uni-api](https://github.com/yym68686/uni-api) | 1,278 | Rust | Apache-2.0 | 2026-12-17 | 统一管理多个 LLM API，统一转 OpenAI 格式，支持负载均衡 | **相似**：多上游统一接口 + 负载均衡。**差异**：轻量个人向、Rust 单二进制，无多租户/计费/订阅池 |
| [deanxv/done-hub](https://github.com/deanxv/done-hub) | 817 | Go | Apache-2.0 | 2026-11-10 | 基于 one-hub 二开：新增 Claude Code / Gemini CLI / Codex / Antigravity 反代渠道，邀请返利、数据分析 | **相似**：在传统计费网关里补上「订阅客户端反代渠道 + 邀请返利」。**差异**：体量小（817），定位为 one-hub 增强分支 |

---

## 4. 类别 C：编程 Agent 代理 / 协议转换

| 项目 | Stars | 语言 | License | 最近推送 | 一句话定位 | 与 sub2API 的相似 / 差异 |
|---|---:|---|---|---|---|---|
| [musistudio/claude-code-router](https://github.com/musistudio/claude-code-router) | **38,626** | TypeScript | MIT | 2026-11-21 | 面向编程 Agent 的本地模型网关/控制面：为 Claude Code、Codex、Grok CLI 等提供统一本地端点，路由、重试、凭据池、Key 轮换、回退 | **相似**：凭据池 + 路由 + 故障转移 + 用量/成本估算。**差异**：单机开发者工具，重「把请求转到不同模型供应商」，不是对外运营的多租户中转站 |
| [lidge-jun/opencodex](https://github.com/lidge-jun/opencodex) | 19,118 | TypeScript | MIT | 2026-12-18 | 通用 Provider 代理：让 Codex CLI/App、Claude Code 等用任意 LLM（Claude/Gemini/Grok/GLM/DeepSeek/Kimi/Qwen/Ollama…），接受 Responses/Chat/Anthropic 三种 API 并互转 | **相似**：多协议互转 + 多 Provider 账号管理 + 本地 Dashboard。**差异**：个人本地网关，无计费/支付/拼车 |
| [snailyp/gemini-balance](https://github.com/snailyp/gemini-balance) | 5,759 | Python | **CC BY-NC 4.0**（非商业） | 2025-09-30 | Gemini Key 轮询代理服务 | **相似**：Key 池轮询/负载均衡。**差异**：仅 Gemini、仅 Key 轮换，无计费/多租户；**非商业协议**且停更约 15 个月 |
| [ericc-ch/copilot-api](https://github.com/ericc-ch/copilot-api) | 4,167 | TypeScript | MIT | 2025-11-10 | 把 GitHub Copilot 变成 OpenAI/Anthropic 兼容服务，可接 Claude Code | **相似**：单一订阅（Copilot）→ 标准 API。**差异**：仅 Copilot 单账号体系，无计费；停更约 13 个月（社区已有活跃分支，见 `caozhiyuan/copilot-api`） |
| [badrisnarayanan/antigravity-claude-proxy](https://github.com/badrisnarayanan/antigravity-claude-proxy) | 4,147 | JavaScript | MIT | 2026-12-15 | 暴露 Google Antigravity 提供的 Claude / Gemini 模型，供 Claude Code、OpenClaw 调用 | **相似**：订阅账号 → 兼容 API。**差异**：单一上游（Antigravity），本地个人使用，无计费/多租户 |
| [BenedictKing/ccx](https://github.com/BenedictKing/ccx) | 3,979 | Go | MIT | 2026-12-14 | Claude / OpenAI Chat·Images·Embeddings / Codex Responses / Gemini 协议翻译与代理网关；Web 管理台、渠道编排、优先级调度、故障转移、多 Key 轮换 | **相似**：多协议入口 + 渠道编排 + 容错。**差异**：偏 API Key/渠道级代理，无用户充值/支付/多租户账务 |
| [1rgs/claude-code-proxy](https://github.com/1rgs/claude-code-proxy) | 3,773 | Python | 无 LICENSE 文件 | 2026-06-23 | 让 Claude Code 跑在 OpenAI 模型上的轻量代理 | **相似**：仅协议转换（Anthropic → OpenAI）。**差异**：无账号池/计费；**无开源许可证**，二次使用需谨慎 |
| [dwgx/WindsurfAPI](https://github.com/dwgx/WindsurfAPI) | 3,160 | JavaScript | MIT（README 附作者「非商用/需 Star」声明） | 2026-12-17 | 把 Windsurf / Devin Desktop 的 100+ 模型转成 OpenAI / Anthropic / Gemini / Responses 四套兼容 API，零 npm 依赖 | **相似**：订阅（Windsurf/Devin）→ 多套标准 API，多账号用于故障切换/限流隔离。**差异**：README 明确定位 BYO-account、不做公共共享号池与订阅转售；附加声明与 MIT 存在张力 |
| [fuergaosi233/claude-code-proxy](https://github.com/fuergaosi233/claude-code-proxy) | 2,797 | Python | MIT | 2026-03-12 | Claude Code → OpenAI API 的代理 | **相似**：协议转换。**差异**：无账号池/计费；停更约 9 个月 |
| [jwadow/kiro-gateway](https://github.com/jwadow/kiro-gateway) | 2,370 | Python | AGPL-3.0 | 2026-05-18 | Kiro IDE/CLI（Amazon Q Developer / AWS CodeWhisperer）的 API 代理网关，可借免费 Claude 模型供任意客户端 | **相似**：订阅账号 → 兼容 API。**差异**：单一上游（Kiro），无计费/多租户；AGPL-3.0 |
| [rynfar/meridian](https://github.com/rynfar/meridian) | 2,235 | TypeScript | MIT | 2026-12-09 | 本地 API 桥：让 Pi、OpenCode 等客户端使用 Claude 与 Antigravity，带用量看板与 Mac App | **相似**：订阅（Claude/Antigravity）→ 统一接口。**差异**：本地个人工具，无计费/支付 |
| [icebear0828/codex-proxy](https://github.com/icebear0828/codex-proxy) | 1,884 | TypeScript | 自定义「非商业许可」 | 2026-12-13 | ChatGPT Codex Responses API 的 OpenAI 兼容代理 | **相似**：Codex 订阅 → OpenAI API。**差异**：单一上游、无计费；**非商业许可证**限制商用运营 |
| [Quorinex/Kiro-Go](https://github.com/Quorinex/Kiro-Go) | 1,212 | Go | MIT | 2026-07-29 | 把 Kiro 账号转成 OpenAI/Anthropic API：多账号池、流式、自动刷新 Token、Web 管理面板 | **相似**：号池 + 管理面板，接近 sub2API 的「单上游精简版」。**差异**：仅 Kiro，无计费/支付/多租户 |
| [caozhiyuan/copilot-api](https://github.com/caozhiyuan/copilot-api) | 1,160 | TypeScript | MIT | 2026-12-17 | 通用本地 AI 网关 + 桌面应用：统一 GitHub Copilot、Codex、xAI、Gemini 及第三方，暴露 OpenAI/Anthropic/Gemini API | **相似**：多订阅统一网关。**差异**：桌面/本地形态，无多租户计费 |

---

## 5. 类别 D：逆向 / 免费额度聚合服务

| 项目 | Stars | 语言 | License | 最近推送 | 一句话定位 | 与 sub2API 的相似 / 差异 |
|---|---:|---|---|---|---|---|
| [xtekky/gpt4free](https://github.com/xtekky/gpt4free) | **67,223** | Python | GPL-3.0 | 2026-12-17 | 聚合大量逆向 Web 提供方的模型访问库/服务 | **相似**：把多种「非官方渠道」统一成可调用模型。**差异**：逆向网页免费站点，不管理用户自己的订阅账号、无计费/拼车；合规与稳定性风险最高 |
| [CJackHwang/ds2api](https://github.com/CJackHwang/ds2api) | 4,676 | Go | AGPL-3.0 | 2026-05-10 | DeepSeek 兼容中间层/Web 协议转标准格式的参考实现 | **相似**：协议适配 + 号池。**差异**：**已归档（archived=true）**，仅可作技术参考 |
| [lanqian528/chat2api](https://github.com/lanqian528/chat2api) | 3,837 | Python | MIT | 2025-05-17 | 将 ChatGPT 网页版转成 OpenAI API 格式 | **相似**：Web 账号 → API。**差异**：仅聊天网页逆向，无计费/多租户；停更约 19 个月 |

---

## 6. 类别 E：生态周边（不是 sub2API 的替代品，但常与其配合）

| 项目 | Stars | 语言 | License | 最近推送 | 定位 |
|---|---:|---|---|---|---|
| [qixing-jk/all-api-hub](https://github.com/qixing-jk/all-api-hub) | 5,139 | TypeScript | AGPL-3.0 | 2026-12-17 | 一站式 New-API / **Sub2API** 等中转站账号管理客户端（余额/用量看板、自动签到、密钥一键使用、比价、健康检查） |
| [Draculabo/AntigravityManager](https://github.com/Draculabo/AntigravityManager) | 2,711 | TypeScript | Other（需核对） | 2026-12-16 | Antigravity 客户端多账号管理桌面应用 |
| [cita-777/metapi](https://github.com/cita-777/metapi) | 3,350 | TypeScript | MIT | 2026-12-17 | 中转站聚合网关（详见类别 B） |

---

## 7. 全量汇总对比表（按 Stars 降序，获取于 2026-12-18）

| # | 项目 | Stars | Forks | 语言 | License | 最近推送 | 归档 | 类别 |
|---:|---|---:|---:|---|---|---|---|---|
| 1 | [xtekky/gpt4free](https://github.com/xtekky/gpt4free) | 67,223 | 13,408 | Python | GPL-3.0 | 2026-12-17 | 否 | D 逆向聚合 |
| 2 | [BerriAI/litellm](https://github.com/BerriAI/litellm) | 65,237 | 14,181 | Python | MIT* | 2026-12-18 | 否 | B 通用网关 |
| 3 | [router-for-me/CLIProxyAPI](https://github.com/router-for-me/CLIProxyAPI) | 60,868 | 9,317 | Go | MIT | 2026-12-17 | 否 | A 订阅转 API |
| 4 | [QuantumNous/new-api](https://github.com/QuantumNous/new-api) | 53,684 | 13,178 | Go | AGPL-3.0 | 2026-12-17 | 否 | B 通用网关 |
| 5 | [Wei-Shaw/sub2api](https://github.com/Wei-Shaw/sub2api)（基准） | 47,681 | 10,392 | Go | LGPL-3.0 | 2026-12-17 | 否 | A 订阅转 API |
| 6 | [musistudio/claude-code-router](https://github.com/musistudio/claude-code-router) | 38,626 | 3,273 | TypeScript | MIT | 2026-11-21 | 否 | C Agent 代理 |
| 7 | [songquanpeng/one-api](https://github.com/songquanpeng/one-api) | 37,587 | 6,880 | JavaScript | MIT | 2026-01-09 | 否 | B 通用网关 |
| 8 | [lidge-jun/opencodex](https://github.com/lidge-jun/opencodex) | 19,118 | 1,570 | TypeScript | MIT | 2026-12-18 | 否 | C Agent 代理 |
| 9 | [Portkey-AI/gateway](https://github.com/Portkey-AI/gateway) | 13,522 | 1,445 | TypeScript | MIT | 2026-11-20 | 否 | B 通用网关 |
| 10 | [Wei-Shaw/claude-relay-service](https://github.com/Wei-Shaw/claude-relay-service) | 12,871 | 1,891 | JavaScript | MIT | 2026-12-17 | 否 | A 订阅转 API |
| 11 | [maximhq/bifrost](https://github.com/maximhq/bifrost) | 10,510 | 1,787 | Go | Apache-2.0 | 2026-12-18 | 否 | B 通用网关 |
| 12 | [higress-group/higress](https://github.com/higress-group/higress) | 9,989 | 1,436 | Go | Apache-2.0 | 2026-12-10 | 否 | B 通用网关 |
| 13 | [coaidev/coai](https://github.com/coaidev/coai) | 9,338 | 1,222 | TypeScript | Apache-2.0 | 2026-03-12 | 否 | B 通用网关 |
| 14 | [justlovemaki/AIClient2API](https://github.com/justlovemaki/AIClient2API) | 9,055 | 1,404 | JavaScript | GPL-3.0 | 2026-12-12 | 否 | A 订阅转 API |
| 15 | [mnfst/llm-gateway](https://github.com/mnfst/llm-gateway) | 7,713 | 546 | TypeScript | MIT | 2026-12-17 | 否 | B 通用网关 |
| 16 | [tbphp/gpt-load](https://github.com/tbphp/gpt-load) | 7,272 | 803 | Go | MIT | 2026-12-14 | 否 | B 通用网关 |
| 17 | [basketikun/chatgpt2api](https://github.com/basketikun/chatgpt2api) | 7,145 | 1,816 | Go | MIT | 2026-12-08 | 否 | A 订阅转 API |
| 18 | [snailyp/gemini-balance](https://github.com/snailyp/gemini-balance) | 5,759 | 1,145 | Python | CC BY-NC 4.0 | 2025-09-30 | 否 | C Agent 代理 |
| 19 | [looplj/axonhub](https://github.com/looplj/axonhub) | 5,559 | 790 | Go | Apache-2.0 | 2026-12-17 | 否 | B 通用网关 |
| 20 | [qixing-jk/all-api-hub](https://github.com/qixing-jk/all-api-hub) | 5,139 | 362 | TypeScript | AGPL-3.0 | 2026-12-17 | 否 | E 生态周边 |
| 21 | [CJackHwang/ds2api](https://github.com/CJackHwang/ds2api) | 4,676 | 1,610 | Go | AGPL-3.0 | 2026-05-10 | **是** | D 逆向聚合 |
| 22 | [ericc-ch/copilot-api](https://github.com/ericc-ch/copilot-api) | 4,167 | 671 | TypeScript | MIT | 2025-11-10 | 否 | C Agent 代理 |
| 23 | [badrisnarayanan/antigravity-claude-proxy](https://github.com/badrisnarayanan/antigravity-claude-proxy) | 4,147 | 588 | JavaScript | MIT | 2026-12-15 | 否 | C Agent 代理 |
| 24 | [BenedictKing/ccx](https://github.com/BenedictKing/ccx) | 3,979 | 320 | Go | MIT | 2026-12-14 | 否 | C Agent 代理 |
| 25 | [lanqian528/chat2api](https://github.com/lanqian528/chat2api) | 3,837 | 729 | Python | MIT | 2025-05-17 | 否 | D 逆向聚合 |
| 26 | [1rgs/claude-code-proxy](https://github.com/1rgs/claude-code-proxy) | 3,773 | 484 | Python | 无 | 2026-06-23 | 否 | C Agent 代理 |
| 27 | [cita-777/metapi](https://github.com/cita-777/metapi) | 3,350 | 535 | TypeScript | MIT | 2026-12-17 | 否 | B 通用网关 |
| 28 | [dwgx/WindsurfAPI](https://github.com/dwgx/WindsurfAPI) | 3,160 | 624 | JavaScript | MIT† | 2026-12-17 | 否 | C Agent 代理 |
| 29 | [MartialBE/one-hub](https://github.com/MartialBE/one-hub) | 2,895 | 495 | Go | Apache-2.0 | 2026-02-19 | 否 | B 通用网关 |
| 30 | [fuergaosi233/claude-code-proxy](https://github.com/fuergaosi233/claude-code-proxy) | 2,797 | 420 | Python | MIT | 2026-03-12 | 否 | C Agent 代理 |
| 31 | [Draculabo/AntigravityManager](https://github.com/Draculabo/AntigravityManager) | 2,711 | 315 | TypeScript | Other | 2026-12-16 | 否 | E 生态周边 |
| 32 | [jwadow/kiro-gateway](https://github.com/jwadow/kiro-gateway) | 2,370 | 557 | Python | AGPL-3.0 | 2026-05-18 | 否 | C Agent 代理 |
| 33 | [rynfar/meridian](https://github.com/rynfar/meridian) | 2,235 | 261 | TypeScript | MIT | 2026-12-09 | 否 | C Agent 代理 |
| 34 | [icebear0828/codex-proxy](https://github.com/icebear0828/codex-proxy) | 1,884 | 249 | TypeScript | 自定义非商业 | 2026-12-13 | 否 | C Agent 代理 |
| 35 | [yym68686/uni-api](https://github.com/yym68686/uni-api) | 1,278 | 158 | Rust | Apache-2.0 | 2026-12-17 | 否 | B 通用网关 |
| 36 | [Quorinex/Kiro-Go](https://github.com/Quorinex/Kiro-Go) | 1,212 | 377 | Go | MIT | 2026-07-29 | 否 | C Agent 代理 |
| 37 | [caozhiyuan/copilot-api](https://github.com/caozhiyuan/copilot-api) | 1,160 | 267 | TypeScript | MIT | 2026-12-17 | 否 | C Agent 代理 |
| 38 | [deanxv/done-hub](https://github.com/deanxv/done-hub) | 817 | 155 | Go | Apache-2.0 | 2026-11-10 | 否 | B 通用网关 |
| 39 | [KarpelesLab/teamclaude](https://github.com/KarpelesLab/teamclaude) | 565 | 162 | JavaScript | MIT | 2026-12-16 | 否 | A 订阅转 API |
| 40 | [wenyi401/ikik-api](https://github.com/wenyi401/ikik-api) | 225 | 20 | Go | LGPL-3.0 | 2026-09-17 | 否 | A 订阅转 API |

\* LiteLLM：GitHub 识别为 `NOASSERTION`，LICENSE 声明除 `litellm/enterprise/` 目录外为 MIT。
† WindsurfAPI：代码为 MIT，但 README 附有作者个人「未 Star 不得商用」声明，两者存在张力。

---

## 8. 关键差异维度矩阵

| 项目 | 依赖订阅/OAuth 账号 | 号池/拼车 | 多租户用户体系 | 计费/充值/支付 | 协议转换 | 面向对外运营 |
|---|---|---|---|---|---|---|
| **sub2api** | ✅ | ✅ | ✅ | ✅（Token 级 + 内置支付） | ✅ | ✅✅ |
| CLIProxyAPI | ✅ | ✅ | ❌ | ❌（统计外挂） | ✅ | ❌ |
| claude-relay-service | ✅ | ✅ | ✅（账户管理） | 部分（额度/统计） | ✅ | ✅ |
| AIClient2API | ✅ | ✅ | ❌ | ❌ | ✅ | ❌ |
| chatgpt2api | ✅（Web 逆向号池） | ✅ | 部分 | ❌ | ✅ | 部分 |
| teamclaude | ✅ | ✅ | ❌ | ❌ | ✅ | ❌ |
| new-api | 部分（反代渠道/插件） | 部分 | ✅ | ✅ | ✅ | ✅✅ |
| one-api | ❌ | ❌ | ✅ | ✅ | ✅ | ✅ |
| LiteLLM | ❌ | ❌ | 虚拟 Key | 预算/成本（无支付） | ✅ | 企业内 |
| GPT-Load | ✅ | ✅ | ❌ | 用量/成本估算 | ✅ | ❌ |
| Manifest llm-gateway | ✅ | 部分 | 虚拟 Key/分账 | 预算（无支付） | ✅ | 团队内 |
| coai | ❌ | ❌ | ✅ | ✅（信用/订阅计费） | ✅ | ✅✅ |
| claude-code-router | 部分 | ✅ 凭据池 | ❌ | 成本估算 | ✅ | ❌ |
| ccx | 部分 | 渠道池 | ❌ | 流量统计 | ✅ | ❌ |
| Kiro-Go / kiro-gateway 等单上游代理 | ✅ | ✅（Kiro-Go） | ❌ | ❌ | ✅ | ❌ |

> 结论：**很少有一个项目同时覆盖「订阅号池 + 拼车 + 多租户计费 + 支付 + 原生工具兼容」**。sub2API 的真正护城河是「完整运营闭环」；纯技术内核（多协议代理 + 账号调度）在 CLIProxyAPI、AIClient2API、GPT-Load 中已高度成熟且许可更宽松。

---

## 9. 按相似度与热度的 Top 推荐

| 排名 | 项目 | Stars | 推荐理由 | 需要接受的差异 |
|---:|---|---:|---|---|
| 1 | [CLIProxyAPI](https://github.com/router-for-me/CLIProxyAPI) | 60,868 | 热度比 sub2API 更高（+27%），同类中生态最完整（管理面板、SDK、多上游），MIT 协议宽松 | 无多租户计费/支付/拼车后台；统计需外挂 |
| 2 | [claude-relay-service](https://github.com/Wei-Shaw/claude-relay-service) | 12,871 | **sub2API 同作者**的"兄弟项目"，定位描述几乎一致，轻量、易部署 | Node.js 栈，运营能力弱于 sub2API；想找「sub2API 简化版」首选 |
| 3 | [new-api](https://github.com/QuantumNous/new-api) | 53,684 | 若核心诉求是「多租户分发 + 计费 + 渠道管理」，它是该赛道事实标准，热度高于 sub2API | 默认上游是 API Key 而非订阅号池；AGPL-3.0 |
| 4 | [AIClient2API](https://github.com/justlovemaki/AIClient2API) | 9,055 | 多订阅池 + 智能路由 + 自动故障转移，覆盖 Antigravity/Codex/Grok/Kiro 最全 | 无计费/支付；GPL-3.0 |
| 5 | [GPT-Load](https://github.com/tbphp/gpt-load) | 7,272 | 「订阅账号与 API Key 同机制」+ 调度容错 + 用量成本，形态最接近 sub2API 的调度内核 | 无对外充值与支付；团队自托管导向 |
| 6 | [LiteLLM](https://github.com/BerriAI/litellm) | 65,237 | 通用网关热度最高，虚拟 Key/预算/成本/护栏最成熟，适合作为生产侧统一入口 | 完全不做订阅拼车与支付 |
| 7 | [Manifest LLM Gateway](https://github.com/mnfst/llm-gateway) | 7,713 | 明确支持「订阅 + API Key + 本地模型」统一端点，按标签分账 | 团队自托管工具，无运营前台 |

**分场景选择建议**

- **想要 sub2API 的能力、但更轻、更开放**：优先评估 **CLIProxyAPI + 外部计费/管理面板**，或 **GPT-Load**。
- **想直接对外开站收钱**：**new-api**（API Key 渠道）或 **sub2API / claude-relay-service**（订阅号池）二选一，取决于上游是「采购的 API Key」还是「自有订阅账号」。
- **只想在本地把订阅账号给 Claude Code / Codex / 桌面客户端用**：**claude-code-router**、**opencodex**、**ccx**、**Kiro-Go / kiro-gateway / antigravity-claude-proxy** 等单点工具更合适。
- **已经在用多个中转站，想统一收口**：可以在 sub2API 之上再叠 **metapi**；管理侧用 **all-api-hub**。

---

## 10. 风险与注意事项

1. **Star 是瞬时值**：所有数字获取于 **2026-12-18T01:23:56Z**（UTC），会随时间变化；不同日期的引用会出现差异，属正常现象。本报告未做任何估算或补全。
2. **上游 ToS 风险**：类别 A、C、D 中大量项目依赖把 Claude Code / Codex / Antigravity / Kiro / Windsurf 等**订阅或客户端会话**转成 API，sub2API README 自身也明确提示「可能违反 Anthropic 等上游服务条款」。对外运营/转售的合规风险需自行评估。
3. **许可证差异大**：
   - 宽松：MIT（CLIProxyAPI、claude-relay-service、gpt-load、bifrost 等）、Apache-2.0（new-api 之外多数网关）。
   - 传染性：GPL-3.0（AIClient2API、gpt4free）、AGPL-3.0（new-api、ds2api、kiro-gateway、all-api-hub）、LGPL-3.0（sub2API、ikik-api）。
   - **非商业/无协议**：`gemini-balance`（CC BY-NC 4.0）、`icebear0828/codex-proxy`（自定义非商业）、`1rgs/claude-code-proxy`（无 LICENSE）、`dwgx/WindsurfAPI`（MIT + README 个人附加声明）。**若计划商用，这几项应直接排除或寻求授权**。
   - `BerriAI/litellm` 为 MIT + `litellm/enterprise/` 单独授权，商用前请核对目录边界。
4. **活跃度**：`one-api`（2026-01）、`coai`（2026-03）、`one-hub`（2026-02）、`chat2api`（2025-05）、`gemini-balance`（2025-09）、`ericc-ch/copilot-api`（2025-11）已明显停更或放缓；`ds2api` 已归档（`archived=true`）。同类中 `tensorzero/tensorzero`（11,703 stars）亦已归档——高 Star 不等于持续维护，选型前请以仓库 `pushed_at`/发版节奏为准。
5. **名称混淆**：`PlaygrndLabs/sub2api`（22 stars，Cloudflare Worker 版 CLIProxyAPI 部署）与 `Wei-Shaw/sub2api` 并非同一项目；`sub2claude` 无高星同名仓库（仅 `congwa/sub2claude`，4 stars）。
6. **仓库迁移/重定向**：
   - `Calcium-Ion/new-api` → [`QuantumNous/new-api`](https://github.com/QuantumNous/new-api)
   - `justlovemaki/AIClient-2-API` → [`justlovemaki/AIClient2API`](https://github.com/justlovemaki/AIClient2API)

---

## 附录：数据复现方式

```bash
# 单个仓库全字段
gh api repos/router-for-me/CLIProxyAPI \
  --jq '{full_name,stargazers_count,forks_count,language,license:.license.spdx_id,updated_at,pushed_at,archived,description}'

# 按主题发现候选（按 star 排序）
gh api -X GET search/repositories \
  -f q='sub2api in:name,description' -f sort=stars -f per_page=15 \
  --jq '.items[] | "\(.stargazers_count)\t\(.full_name)\t\(.description)"'

# 许可证细则（NOASSERTION 项需单独查看）
gh api repos/BerriAI/litellm/license --jq '.content' | base64 -d | head -20
```

- 采样时间：2026-12-18T01:23:56Z（UTC）
- 工具：GitHub CLI（`gh`，已登录）+ GitHub REST API `repos/{owner}/{repo}`、`search/repositories`、`repos/{owner}/{repo}/readme`、`repos/{owner}/{repo}/license`
- 一手来源：各仓库 GitHub 页面 / README（含 [sub2api README_CN](https://github.com/Wei-Shaw/sub2api/blob/main/README_CN.md)、[CLIProxyAPI README](https://github.com/router-for-me/CLIProxyAPI)、[GPT-Load README](https://github.com/tbphp/gpt-load)、[Manifest LLM Gateway README](https://github.com/mnfst/llm-gateway)、[WindsurfAPI README](https://github.com/dwgx/WindsurfAPI) 等）
