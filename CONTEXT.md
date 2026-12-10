# AssetIWeave

AssetIWeave 是本地优先的 AI 文件资产挂载管理器。它把可发现的资产、目标应用和持久化的挂载意图组织为可审阅、可执行的本地工作流。

## 资产与场景装配

**资产（Asset）**：
由来源发现并纳入管理的能力单元（如 Skill、Rule、Prompt），是可供 Agent 按需装配的基本砖块。
_Avoid_: 文件、条目、插件、工具包

**来源（Source）**：
提供资产的外部或应用自有目录；其内容默认只读，目录数据不承载 AssetIWeave 元数据。
_Avoid_: 文件夹、仓库

**便携路径锚点（Portable Path Anchor）**：
以 `~/`、`@config/`、`@local-data/` 等锚点前缀替代主机物理前缀的路径持久化形态，仅在读取 I/O 前展开为当前主机的真实路径；`sources.root_path` 与 `assets.stored_path` 一律以此形态存储。
_Avoid_: 相对路径、绝对路径、波浪线路径

**目标 Profile（Profile）**：
宿主 Agent（如 Codex、Claude Code、Cursor、Pi Agent）的运行环境投射点，定义其支持的资产类型与挂载路径。
_Avoid_: 目标、配置文件、环境

**资产分组（Asset Group）**：
面向特定工作场景（如“前端开发”、“系统排障”）聚合一组资产的逻辑单元，作为批量装配与场景切换的基本颗粒度。
_Avoid_: 文件夹、分类标签、插件包

**挂载意图（Asset Mount）**：
将特定资产与目标 Profile 绑定的持久化期望状态，是 Agent 当前激活能力的唯一业务事实。
_Avoid_: 快捷挂载状态、软链接记录

**部署策略（Deployment Strategy）**：
将挂载意图落实为目标 Profile 可用状态的规则，包含部署结果的判定与撤销语义；它与挂载意图本身分离。
_Avoid_: 挂载意图、软链接记录、任务调度策略

**互斥挂载（Exclusive Mount）**：
将指定分组部署至目标 Profile 并自动剥离所有未入组的同类资产，用于实现 Agent 上下文的纯净场景切换。
_Avoid_: 独占模式、覆盖挂载、单选挂载

## 技能（Skill）与跨 Agent 共享

**Skill（技能资产）**：
以目录为形态、以 `SKILL.md` 为入口定义 AI 工作流与操作范式的多文件能力资产。
_Avoid_: 插件、单脚本、指令包

**Skill 本地库（Skill Library）**：
独立于任何单一宿主 Agent 的中立本地资产中心，用于沉淀可跨 Agent 共享、调度的 Skill 资产。
_Avoid_: 备份目录、下载区、私有配置

**内置 Skill（Built-in Skill）**：
由特定宿主应用原生提供或 AssetIWeave 系统预置的固有 Skill；具有明确的源头从属性，防止向原宿主产生重复或自环挂载。
_Avoid_: 第三方扩展、共享副本

**远程 Skill（Remote Skill）**：
从外部代码库检索发现的扩展定义；作为预留的远端发现地基，需显式导入本地库后方可参与装配。
_Avoid_: 在线市场包、云端插件、自动安装项

## 对话记录（Conversation）

**会话（Conversation Session）**：
第三方 Agent（如 Codex、Claude Code、Cursor 等）一次完整会话的资产边界。
_Avoid_: 对话、线程、日志文件

**子代理会话（Subagent Session）**：
由父会话在某轮执行过程中派生、承接特定委派任务并汇报结果的从属会话。它默认不出现在顶层会话列表中，但其内部同样由标准的交互轮次与内容事实构成。
_Avoid_: 子轮次、伪轮次、内联子代理轮次

**交互轮次（Conversation Turn）**：
会话快照中按序号定位的一次原始用户交互轮次，是跨宿主同步与增量识别的基础结构单元。轮次身份由所属会话与会话内序号共同决定，开始时间记录该轮交互真实发生时刻（回滚重聊后的新轮次凭开始时间与旧轮次区分）；同步版本水位由会话观测统一承载，轮次本身只保存内容事实与时间属性。轮次起始的触发输入统一称为 **Prompt**（中性概念，不绑定 User，块 ID 为 `{turn_id}-prompt`），既可能来自人类输入，也可能来自父代理委派简报或运行时注入的系统通知。
_Avoid_: 逻辑问题、单条消息、步骤、源消息 ID、子代理伪轮次、续接伪轮次

**轮次用量（Turn Usage）**：
交互轮次自身携带的 Token 消耗事实（输入、缓存读、缓存写、推理、输出，可选提供方与宿主上报费用），以紧凑 JSON 存放于 `conversation_turns.usage_json`，是成本统计的唯一真相源。五项 Token 全为零时不写入该列；历史日汇总不迁移、不保留。
_Avoid_: 用量事件、日汇总表、扫描水位

**内容事实（Conversation Part）**：
Turn 内不可再分的标准化内容事实块，是会话内容的最小持久化单元（承载角色、类型、命令、文本与卡片元数据）。
_Avoid_: 消息块、文本段、独立卡片表

**子代理委派锚点（Subagent Dispatch Anchor）**：
父会话交互轮次在执行过程中派发子代理会话时留下的过程事实，承载委派角色、任务简述、执行状态、结果摘要及目标子代理会话引用，使父会话在不拆裂轮次的前提下关联并跳转至对应的子代理会话。
_Avoid_: 子代理轮次、内联全量委派提示词

**内容节点（Content Node）**：
由单个 Part 根据适配器契约在读取时生成的、可追溯到 Turn、Part 和节点顺序的展示与语义投影。一个 Part 可以生成零个、一个或多个 Content Node。
_Avoid_: 独立持久化卡片、数组索引身份

**卡片（Conversation Card / Card）**：
前端用于呈现 Content Node 的展示组件，不是后端领域实体或独立持久化数据库实体；卡片身份必须使用 Content Node locator，不得替代 Part 身份。
_Avoid_: 数据库卡片实体、独立卡片表

**对话来源（Conversation Source）**：
指向外部宿主存储会话记录的只读本地目录或数据库连接。
_Avoid_: 对话目录、日志仓库

**对话适配器（Conversation Adapter）**：
负责将不同宿主的专有记录格式解析并规范化为会话与轮次标准的扩展协议包。
_Avoid_: 读取插件、解析脚本

## 记忆（Memory）

**项目目录（Project Directory）**：
Conversation Session 的工作目录归属，也是 Memory 聚合同一项目下多个宿主 Agent 对话的边界。
_Avoid_: 工作线、主题线

**近期工作（Recent Work）**：
按项目目录聚合多个宿主 Agent 的近期 Conversation Session 后形成的工作概览。
_Avoid_: 工作线、Dream、会话列表

**回忆 Agent（Recall Agent）**：
多 Agent 对话系统中专门根据用户的碎片化线索检索 Conversation 事实，并返回回答与可定位内容引用的 Agent。
_Avoid_: 搜索框、Recall 页面、检索器

## 扩展生态与运行时（Extension & Runtime）

**能力契约（Capability Contract）**：
宿主与能力实现之间的标准化业务协议边界。核心业务流程仅依赖能力契约与领域事件协同，不绑定具体提供方。
_Avoid_: 内部方法调用、硬编码实现、脚本回调

**应用插件（Application Plugin）**：
遵循特定能力契约、向宿主提供可替换业务能力的应用扩展。按交付形态分为两类：连接外部智能体生态的桥梁插件（如可执行 AI 智能体与对话适配器）通过插件市场独立分发与治理；核心业务能力（如记忆提炼、多智能体协同）可作为内置插件共享同一能力契约与生命周期语义。它不是被 AssetIWeave 管理或挂载的 Skill、Rule 等资产。
_Avoid_: 资产、技能资产、插件资产

**扩展内核（Extension Kernel）**：
负责应用插件身份标识、信任准入、能力注册与生命周期回滚的共享基座；外部桥梁插件与内置插件均挂接于该基座之上。
_Avoid_: 领域业务服务、任务调度器

**插件市场（Extension Market）**：
统一发现、安装、升级与回滚外部桥梁插件（涵盖 Agent 市场与对话适配器市场）的声明式目录与分发通道。
_Avoid_: 资产市场、模型市场

**Agent 市场（Agent Market）**：
插件市场中面向可执行 AI 智能体（Agent Package）的领域视图与分发通道。
_Avoid_: 模型市场、插件商店

**对话适配器市场（Adapter Market）**：
插件市场中面向各宿主对话解析插件（Adapter Package）的领域视图与分发通道。
_Avoid_: 解析器市场、适配器仓库

**运行角色（RuntimeRole）**：
宿主进程在引导运行时时的身份：`ResidentHost`（桌面常驻进程）与 `Cli`（进程内直连的命令行短命进程）。它描述的是**哪个进程**拥有运行时，与 AI 单轮无状态执行模式 `AgentExecutionMode::OneShot` 完全无关，两者曾长期撞名。
_Avoid_: OneShot CLI、OneShot 进程角色、单轮模式

## 后台任务与调度（Background Task & Scheduling）

**任务中心（Task Center）**：
AssetIWeave 管理长时间运行操作与工作流的纯内存统一调度与可观测中台，统一协调并发去重、资源域排队、多阶段生命周期进度、结构化失败回滚与前台只读投影（不做历史事件流持久化落盘）。
_Avoid_: 任务历史数据库、通用消息队列、应用插件

**准入策略（Task Admission）**：
任务提交时的运行托管与可见性决策语义：`Managed`（受控后台并发并向 UI 广播）、`Shadow`（静默后台维护且不对用户展示）、`Direct`（内联直通当前上下文执行，不创建后台可见实体）。
_Avoid_: 权限控制、用户确认策略

**资源域（Resource Pool）**：
按底层稀缺物理资源（如数据库串行写、本地磁盘 I/O、外部网络、LLM 推理等）划分的并发信号量池；任务在获取目标资源域许可前处于排队状态，采用非抢占 FIFO 公平准入并支持排队期瞬时取消。
_Avoid_: 线程池实现、部署策略、优先级抢占队列
