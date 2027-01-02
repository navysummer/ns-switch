# ns-switch — 项目功能规划清单

> 跨平台 AI 编程助手 API 供应商切换与管理软件。本文件是**功能规划清单**，为后续开发提供范围与结构依据。
> 技术栈：**Rust + GPUI**（Zed 的 GUI 框架，不用 Web 前端）。
> 功能参照 [cc-switch](https://github.com/farion1231/cc-switch)（Tauri + React）的能力模型，**独立设计、不照抄**——Rust 原生界面、配置即文件、最小侵入切换。
> 界面风格参照 `ns-embed-ide`（暖墨金深色主题，见第 8 章）。

---

## 1. 项目概述

| 项 | 内容 |
|---|---|
| 名称 | ns-switch（商量切换器） |
| 定位 | 一键切换 AI 编程助手（Claude Code / Codex / Gemini CLI 等）的 API 供应商，并集中管理 MCP / Skills / Prompts |
| 支持工具 | Claude Code、Claude Desktop、Codex、Gemini CLI、Grok Build（切换/直连+路由）、OpenCode、OpenClaw、Hermes、Pi、MiniMax Code、Kimi Code、Antigravity、Oh My Pi（共存） |
| 核心机制 | 供应商切换只改写客户端配置文件里的**关键字段**（地板），其余字节不碰 |
| 平台 | Windows / macOS / Linux |
| 技术栈 | Rust + GPUI |
| 参考 | cc-switch（只参考能力模型，不复制实现/界面） |

### 1.1 核心设计原则

1. **最小侵入**：切换只替换关键字段（端点、密钥、模型名、协议），插件/hooks/MCP/用户自建设置与注释原样保留；删除全部配置前先切走，保证工具永远可用。
2. **所有权层（地板/投影）**：每个工具的关键字段与供应商独有字段由纯函数清单定义；供应商行 → 目标值投影，按格式保序改写（JSON/TOML/.env），解析不了就停，不猜不改。
3. **配置即文件**：供应商列表与设置存 `~/.ns-switch/config.json`；客户端配置是唯一被改写对象，首次改写前自动备份。
4. **SSOT 单源**：供应商副本不落盘，所有状态以 `config.json` 为准，界面为投影。
5. **供应商预设可替换**：90+ 供应商预设为数据（Rust 常量表），可增可换；分类（官方/云服务商/聚合/第三方/自定义/本地）。
6. **代理可选**：直连模式下工具直连供应商；本地路由模式经本机代理做 API 格式转换与故障转移，退出时先写回直连配置。

### 1.2 工程纪律（所有修改必须遵守）

1. **零警告、零错误**：`cargo check --workspace` 必须 0 警告、0 错误，`cargo build` 可通过，`cargo test --workspace` 全绿。禁止用 `#[allow(dead_code)]` 等属性掩盖本项目的警告；未使用的代码必须真正接入界面/逻辑，否则删除。
2. **完整实现**：规格列出的功能必须真实、完整实现并验证。禁止用 `unimplemented!()`/`todo!()`/空函数体/硬编码返回值冒充完成；禁止界面控件"存在但点击无反应"；禁止以"预留/后续再做"交付核心路径。无法在当前迭代完成的能力必须明确标注**未完成**，列出缺口与验收方式。
3. **交付即验证**：提交前本机实际运行（`cargo check/build/test` + 启动应用走通关键路径 + 真实切换一次供应商并核对客户端配置文件）；UI 改动尽量截图核对。
4. **文档同步**：`AGENTS.md` / `README.md` 的范围与完成状态必须与代码一致。

---

## 2. 技术架构

```
┌─────────────────────────────────────────────────────┐
│                    GPUI 界面层 (ns-ui)               │
│  侧栏(工具列表) · 供应商卡片 · 添加/编辑对话框 · 搜索   │
│  MCP/Skills/Prompts 面板 · 用量 · 会话 · 设置 · 托盘   │
├─────────────────────────────────────────────────────┤
│                   核心层 (crate)                     │
│  store (config.json) · live (地板/投影/补丁引擎)      │
│  presets (供应商预设表) · proxy (本地路由) · usage    │
│  tools (工具探测) · mcp · skills · prompts · sessions│
├─────────────────────────────────────────────────────┤
│              目标工具客户端配置 (被改写对象)            │
│  ~/.claude/settings.json · ~/.codex/config.toml      │
│  ~/.gemini/settings.json · 其余工具配置文件            │
└─────────────────────────────────────────────────────┘
```

### 2.1 建议 crate 划分

| crate | 职责 |
|---|---|
| `ns-switch`（bin） | GPUI 入口、窗口、启动、托盘 |
| `ns-ui` | 界面组件：侧栏、供应商卡片、对话框、面板、主题令牌 |
| `ns-store` | `~/.ns-switch/config.json` 读写、供应商 CRUD、设置、SSOT |
| `ns-live` | 地板清单、供应商→目标值投影、按格式补丁改写（JSON/TOML/.env）、首写备份 |
| `ns-presets` | 供应商预设数据表、搜索别名、模型元数据、图标 |
| `ns-proxy` | 本地路由：API 格式转换（Anthropic↔OpenAI↔Gemini）、故障转移、熔断 |
| `ns-usage` | 用量查询脚本/配额/余额、请求日志 |
| `ns-sessions` | 各工具会话日志解析、阅读视图、恢复命令 |
| `ns-tools` | 工具发现、版本探测、安装指引 |
| `ns-mcp` | MCP 服务器统一管理、跨工具同步 |
| `ns-skills` | Skills 仓库/安装/更新、同步到工具 |
| `ns-prompts` | 提示词库、写回 CLAUDE.md/AGENTS.md/GEMINI.md |

> crate 划分可在实现阶段调整；此处仅作规划约束。`ns-ui` 依赖 GPUI，核心 crate 不依赖界面。

---

## 3. 功能模块总览

| # | 模块 | 说明 |
|---|---|---|
| F1 | 供应商管理 | 预设添加、CRUD、一键切换、拖拽排序、导入导出、搜索 |
| F2 | 切换引擎 | 地板字段改写、备份、冲突检测、回滚 |
| F3 | 本地路由 | API 格式转换、每工具开关、故障转移、熔断、整流器 |
| F4 | 聚合模式 | 多供应商模型合并列表、默认供应商、按模型路由 |
| F5 | MCP 管理 | 统一 MCP 面板、跨工具同步、导入 |
| F6 | Skills 管理 | 仓库/安装/更新、同步到工具 |
| F7 | Prompts 管理 | 提示词库、Markdown 编辑器、写回提示文件 |
| F8 | 用量统计 | 套餐额度/余额、请求日志、趋势图 |
| F9 | 会话管理 | 会话列表/搜索/阅读视图、恢复命令 |
| F10 | 系统托盘 | 托盘快速切换、状态显示 |
| F11 | 工具管理 | 工具版本探测、安装/升级、重复安装诊断 |
| F12 | 项目与账号 | 项目快照切换、托管账号（Copilot/ChatGPT/xAI） |
| F13 | 云同步 | WebDAV / S3 兼容存储同步 |
| F14 | 界面框架 | 侧栏、主题、设置页、快捷键、欢迎页、通知 |
| F15 | 辅助功能 | 深链导入、自动更新、备份管理、环境冲突告警 |

---

## 4. 详细功能清单

### F1 供应商管理

#### F1.1 供应商数据模型（`config.json`）

```jsonc
{
  "providers": {
    "<id>": {
      "id": "claude-xxx",
      "name": "某聚合",
      "category": "aggregator",        // official | cn_official | cloud_provider | aggregator | third_party | custom | local
      "settingsConfig": { },            // 应用配置对象：Claude 为 settings.json 关键字段；Codex 为 { auth, config }
      "websiteUrl": null,
      "createdAt": 0, "sortIndex": 0,
      "notes": null,
      "icon": "openai", "iconColor": "#00A67E",
      "inFailoverQueue": false
    }
  },
  "current": { "claude": "<id>", "codex": "<id>" },
  "settings": { "theme": "dark", "visibleApps": {}, "appOrder": [] }
}
```

- SSOT 模式：不写供应商副本文件，所有状态以 `config.json` 为准。
- 供应商元数据（`meta`，如用量脚本模板）只存 `config.json`，不写入 live 配置。
- 原子写：写临时文件 + rename；启动时校验并回退损坏文件。

#### F1.2 预设库

- 供应商预设表（90+）：按工具分类（claude/codex/gemini/grok…），含中文名/域名搜索别名、模型元数据、分类、图标。
- 预设即数据（Rust 常量表），不硬编码进逻辑；供应商的 `settingsConfig` 由预设模板 + 用户输入（endpoint/key/model）生成。
- 新增供应商流程：选工具 → 选预设（可搜索）→ 填关键字段 → 保存。
- 官方供应商（Claude Official / OpenAI Official / Google Official / Grok Official）内建，可删可加回。

#### F1.3 供应商操作

- 添加/编辑（编辑显示切换后配置文件将长什么样）。
- 删除：切换类工具**至少保留一个在用供应商**，删当前需先切走；共存类工具可直接删。
- 一键切换（见 F2）。
- 拖拽排序（`sortIndex`）。
- 导入/导出（JSON，含校验）。
- 供应商搜索（名称/中文名/域名）。
- 重复/测试连通性（可选）。

### F2 切换引擎（核心）

#### F2.1 地板（关键字段）清单

- 每个工具定义**地板**：连接相关键（端点、凭据、模型名、协议选择器、独有兼容开关/窗口值）。
- Claude Code：`env` 内 `ANTHROPIC_*`/`AWS_*`/`VERTEX_REGION_*` 前缀 + 命名键 + `CLAUDE_CODE_USE_*` 协议选择器 + 顶层 `apiKeyHelper` 配套键。
- Codex：`auth`（`OPENAI_API_KEY` 等）+ `config` 的 `model_provider`/`model`/`model_catalog_json` + `model_providers` 表。
- Gemini：`settings.json` 关键字段 + `.env` 的 `GOOGLE_API_KEY`/`GEMINI_API_KEY`。
- 其余工具：各自的连接/鉴权键（TOML/JSON/YAML/.env）。
- 地板清单是纯函数谓词 + 常量清单，前端/测试镜像与后端由测试保证一致。

#### F2.2 投影与补丁

- 供应商行 → 目标值投影（纯函数，不读写文件）。
- 按格式保序改写：JSON（保留缩进/注释/键序）、TOML（保留注释/键序）、`.env`。
- 解析不了 → 停止并报错，不猜不改；失败不留下半写状态。
- 首写备份：首次改写每个配置文件前备份到 `~/.ns-switch/backups/live-first-write/`。
- 写锁（单写者）、写后重读比对（确认落盘内容）。

#### F2.3 切换语义

- 直连模式：切换 = 读目标投影 → 补丁改写 live 配置文件。
- 路由模式：live 配置文件指向 `127.0.0.1` 与占位 key，真实供应商存 `config.json`；切换只改路由指针，即时生效。
- 切换后：更新 `current`、通知事件、刷新界面；Codex/Gemini/Grok 提示需重启终端（Claude Code 热切换）。
- 退出：路由模式下先写回直连配置再退出（下次启动重连）。
- 环境冲突检测：写入前检查目标配置当前是否被另一供应商/手动配置占用，冲突告警。

### F3 本地路由（代理）

- 每工具开关（Claude Code / Codex / Gemini CLI / Grok Build 各自独立）。
- API 格式转换：Anthropic Messages ↔ OpenAI Chat Completions ↔ OpenAI Responses ↔ Gemini Native。
- 请求转发、`/v1` 路径映射、流式（SSE）透传。
- 故障转移：按队列顺序尝试下一供应商，熔断器（失败阈值/冷却）、健康探测。
- 整流器：自动修正某些上游无法处理的请求（Thinking 签名、图像不支持回退）。
- 官方供应商默认不走代理（Codex OpenAI Official 例外）。
- 代理状态/监听地址/故障转移设置在设置页；请求日志（请求模型→实际模型）。

### F4 聚合模式

- Claude Code / Codex 每工具开关；添加/移除供应商、选默认。
- 模型合并列表写回客户端模型目录；请求按所选模型路由到对应供应商。
- 不提供故障转移；Codex 改聚合列表需重启 daemon；Claude Code 即时生效。
- 移除/修改时保留一个默认供应商（不可删除当前默认）。

### F5 MCP 管理

- 统一 MCP 面板：所有 MCP 服务器一处管理。
- 选择同步目标（Claude Code / Codex / Gemini CLI / Grok Build / OpenCode / Hermes / Pi / MiniMax Code / Kimi Code / Oh My Pi）。
- 从各工具导入既有配置、Deep Link 导入。
- 增删/启用禁用、搜索、跨工具启用/禁用全部。
- **已实现**（`ns-mcp` crate + MCP 页）：统一 `McpServer` 模型、Claude/Codex/Gemini 读写适配器（保注释/键序）、跨工具同步与导入；UI 支持增删/编辑/启停/同步。

### F6 Skills 管理

- 搜索 skills.sh、从 GitHub 仓库/ZIP 一键安装。
- 检查更新、一键全部更新。
- 同步策略：自动 / 仅符号链接 / 仅复制；可选存 `~/.agents/skills`。
- 每工具启用/禁用全部。
- **已实现**（`ns-skills` crate + Skills 页）：统一 `Skill` 模型、Claude/Codex/Gemini 目录读写（`SKILL.md` 前端 YAML）、GitHub/本地安装、跨工具同步；UI 支持增删/编辑/安装。

### F7 Prompts 管理

- 每工具提示词库 + Markdown 编辑器。
- 启用写回该工具提示文件（CLAUDE.md / AGENTS.md / GEMINI.md）；写回前先把文件既有内容存回库，不丢失。
- Pi 可编辑 SYSTEM.md / APPEND_SYSTEM.md / 提示词模板。
- **已实现**（`ns-prompts` crate + Prompts 页）：统一 `PromptEntry` 模型、独立 `prompts.json` 库、Claude/Codex/Gemini 提示文件写回（先回存既有内容再合并写回）；UI 支持增删/编辑/启停/写回。

### F8 用量统计

- 供应商卡片/托盘显示剩余额度与重置倒计时（官方订阅配额、Coding Plan 5h/周/月、账户余额）。
- 自定义用量脚本（JavaScript 模板，在 Rust 侧以 mini-JS 引擎或受管子进程执行）。
- 请求日志：扫描各工具本地会话日志，按供应商/模型统计请求、token、缓存命中率、输出速度、花费。
- 趋势图、全年热力图、按请求明细。

### F9 会话管理

- 列表/搜索（标题/目录/消息/会话 ID）、按项目或时间分组、批量删除。
- 阅读视图：文本/思考/工具调用/工具结果/图像分开展示；每轮折叠为一行摘要（步数/文件改动/失败，失败标红）。
- 右侧大纲、会话内搜索、Markdown 导出、复制单轮/整会话、恢复命令（macOS 一键在终端恢复）。

### F10 系统托盘

- 托盘图标 + 菜单：每个支持切换的工具列出供应商，点击即切换。
- 状态显示（当前供应商、路由中、用量摘要）。
- 单击打开主窗口；退出托盘可选最小化。

### F11 工具管理

- 列出各 CLI 工具（Claude Code / Codex 等）当前与最新版本。
- 安装/升级/全部升级、重复安装诊断。
- Windows 下管理 WSL 内工具（平台分支）。

### F12 项目与账号

- 项目快照：保存某工具的当前供应商 + MCP + Skills + Prompts 为一项目；一键整组切换；切换后自动回存上一项目。
- 项目切换器（顶部，默认隐藏，设置开启）。
- 托管账号（Beta）：GitHub Copilot / ChatGPT / xAI 登录，用订阅作为供应商（需路由模式）。

### F13 云同步

- WebDAV（坚果云/Nextcloud/Synology 等）与 S3 兼容存储（AWS S3/R2/OSS/COS）。
- 手动/自动同步、冲突处理；或把 `~/.ns-switch` 放入云盘目录。

### F14 界面框架

- **侧栏**：工具列表（图标+名称，可排序/隐藏）、页面切换（供应商/路由/MCP/Skills/Prompts/用量/会话/应用/设置）。
- **供应商卡片**：图标、名称、当前标记、状态徽章（直连/路由/聚合）、用量脚注、操作菜单（编辑/删除/切换/重复/测试）。
- **添加/编辑对话框**：预设选择（搜索）、关键字段表单、配置预览。
- **主题**：暖墨金深色（第 8 章），浅色预留。
- **设置页**：通用（主题/开机自启/自动更新）、数据（备份/占用）、本地路由（监听地址/故障转移）、云同步。
- **通知**：操作成功/失败 toast、错误可点击跳转。
- **快捷键**：切换、搜索、新增等。
- **欢迎页**：首次运行引导、空状态。

### F15 辅助功能

- 深链导入（`nsswitch://`：导入供应商/MCP/Skills/Prompts）。
- 自动更新（检查/下载/安装，平台差异分支）。
- 备份管理：查看所有备份位置与占用，手动备份/恢复。
- 环境冲突告警横幅（启动/切换时检测）。
- 崩溃恢复（会话状态保存/恢复，预留）。

---

## 5. 里程碑划分（建议实现顺序）

| 阶段 | 目标 | 覆盖模块 |
|---|---|---|
| **M0 脚手架** | Rust + GPUI 空壳可运行，主窗口、暖墨金主题、侧栏、供应商页占位 | F14（基础） |
| **M1 存储与预设** | `config.json` SSOT、供应商 CRUD、预设表、原子写 | F1 |
| **M2 切换引擎** | 地板清单、投影、JSON/TOML/.env 补丁、首写备份、写锁 | F2 |
| **M3 界面·供应商** | 卡片、添加/编辑对话框、搜索、拖拽排序、导入导出 | F1、F14 |
| **M4 切换集成** | 界面一键切换、冲突检测、切换事件、提示需重启 | F2 |
| **M5 本地路由** | HTTP 代理、API 格式转换、每工具开关、故障转移、熔断 | F3 |
| **M6 托盘** | 托盘图标、快速切换菜单、状态 | F10 |
| **M7 MCP/Skills/Prompts** | 三个统一面板 + 跨工具同步 | F5、F6、F7 |
| **M8 聚合模式** | 模型合并列表、按模型路由 | F4 |
| **M9 用量统计** | 用量脚本/配额/余额、请求日志 | F8 |
| **M10 会话管理** | 会话解析、阅读视图、恢复 | F9 |
| **M11 工具/项目/账号** | 版本探测、项目快照、托管账号 | F11、F12 |
| **M12 辅助与体验** | 深链、自动更新、备份、云同步、设置页 | F13、F14、F15 |

> 里程碑顺序可调整；**M1 与 M2（存储 + 切换引擎）是全局依赖，建议最先稳定**。

### 5.1 当前实现状态（以本仓库代码为准）

✅ 已实现并验证：

- **M0 脚手架**：Cargo 工作区（12 crate）、GPUI 主窗口、暖墨金主题令牌、通用组件（品牌徽标/主按钮/幽灵按钮/胶囊/状态点）、侧栏（13 工具、页面切换）、顶栏、供应商页、状态栏；`cargo check --workspace` 0 警告 0 错误、`cargo test --workspace` 全绿。
- **M1 存储与预设**：`ns-store` —— `~/.ns-switch/config.json` SSOT（原子写 + 损坏回退）、供应商 CRUD、当前选择、设置、项目/账号/同步；`ns-presets` —— 13 工具枚举、供应商数据模型、分类、预设表（615 条，覆盖全部工具）、搜索（名称/别名/域名）、settingsConfig 生成模板。
- **M2 切换引擎**：`ns-live` —— Claude/Codex/Gemini/GrokBuild 地板清单、供应商→目标值投影、保序补丁引擎（JSONC/TOML/.env）、首写备份（去重 `.source`）、应用写锁、原子写、写后重读比对；**Claude Desktop 直连落地**（`desktop.rs`：双 `deploymentMode` + `configLibrary` profile + `_meta.json`，官方供应商恢复 1p 并清理地板），支持 `Settings.config_dirs` 每工具目录覆盖（覆盖目录优先，缺失 Desktop 凭据时显式报错而非静默写 0 文件）。
- **M3 界面·供应商**：供应商卡片（操作菜单）、添加/编辑对话框（预设搜索 + 关键字段 + 预览 + 名称可编辑 + 用量启停/脚本）、删除确认、搜索框、拖拽排序（`sortIndex`）、导入/导出 JSON（校验）、**「从当前配置导入」**（Claude/Claude Desktop/Codex/Gemini/Grok，读 live 关键字段反建供应商）。
- **M4 切换集成**：界面一键切换（写 live + 更新 `current`）、写入前冲突检测、切换后提示（Claude 热切换；Codex/Gemini/Grok/Desktop 需重启）、连通性测试显示 HTTP 码 + **延迟 ms**、端到端验证（真实切换核对配置、重复切换 noop、首写备份保留原始）。
- **M5 本地路由**：`ns-proxy` —— `bind`/`serve`/`serve_listener`（hyper 真实监听转发）、4 种上游格式转换（Anthropic/OpenAI Chat/OpenAI Responses/Gemini）、`/v1` 路径映射、熔断器（Closed/Open/HalfOpen）+ 故障转移队列 + 模型路由重排、整流器（Thinking 剥离/图像回退）、请求日志（环形缓冲 + 按工具汇总）。UI：路由页每工具开关（起停代理 + 写 live 指向 `127.0.0.1:<port>`）、故障转移开关、退出写回直连。
- **M6 系统托盘**：`tray.rs`（`tray-icon`+`muda`）—— 每工具供应商菜单、点击切换、打开窗口/退出、事件经 mpsc 后台轮询双路径消费、供应商/路由变化重建菜单。
- **M7 MCP/Skills/Prompts**：`ns-mcp` —— 统一 `McpServer` 模型 + 11 工具读写适配器（保注释/键序）+ 跨工具同步/导入（**同步可选目标工具**：勾选目标 + 全选/全不选）；`ns-skills` —— 统一 `Skill` 模型 + 目录读写（`SKILL.md` frontmatter）+ GitHub/本地安装 + 同步（Symlink/Copy）+ 检查/全部更新；`ns-prompts` —— 统一 `PromptEntry` + 独立 `prompts.json` 库 + 写回（先回存既有内容再合并）。三个统一面板（页签×工具、增删/启停/同步/写回）。
- **M8 聚合模式**：Claude/Codex 开关、聚合供应商增删/默认、模型合并列表写回（Codex `model_catalog_json` + `codex-aggregate-models.json`）、按模型路由（`model_routes` 映射）。
- **M9 用量统计**：`ns-usage` —— 用量脚本执行（Node/Deno/Bun 检测 + 宽松 key 解析）、价格表、Claude/Codex/Gemini 会话日志统计（token/成本/缓存读）、趋势图/热力图/明细；模型统计表含**缓存读、缓存命中率与合计行**。
- **M10 会话管理**：`ns-sessions` —— Claude/Codex/OpenCode/Pi/Hermes/OpenClaw 会话列表/搜索/按项目分组、轮次构建（消息/工具调用/结果）、阅读视图（分节折叠 + 大纲 + 会话内搜索）、Markdown 导出、恢复命令、删除；阅读视图支持**复制本轮 / 复制整段 / 在终端恢复**。
- **M11 工具管理**：`ns-tools` —— 5 工具探测（PATH + 版本）、安装/升级/卸载、重复安装诊断（**卸载前确认浮层**：展示 `npm uninstall` 命令与不可撤销提示）；项目快照（保存/应用/删除 + 顶部切换器）；托管账号（Beta：`auth.rs` 读本地凭据 + `login_account` 建托管供应商）。
- **M12 辅助与体验**：深链（`nsswitch://` 6 种动作解析 + `apply_deeplink` 全处理 + 单实例回环 TCP 转发 + 注册脚本）、自动更新（GitHub API 检查 + 下载安装）、WebDAV/S3 同步（push/pull）、自启（macOS launchd / Linux desktop / Windows Run）、设置页（主题/语言/**首选终端**/自启/更新/深链/同步/**备份管理**/**配置导入导出**/**环境变量冲突**）、i18n（侧栏/顶栏/状态栏/设置/授权中心 4 语言）、应用管理页、侧栏排序/隐藏、TextField/TextArea 键入重绘修复；**备份管理**：立即备份 `config.json`、打开备份目录、首写/手动备份列表、恢复前确认浮层（手动备份恢复前自动留存 `backups/pre-restore/`）；**首选终端**：`terminal.rs` 按平台选项（macOS Terminal/iTerm2/Ghostty/WezTerm/Warp/kitty/Alacritty；Linux GNOME/Konsole/Xfce/kitty/Alacritty/xterm；Windows cmd/PowerShell/WT），「打开配置目录」「在终端恢复会话」均按选择启动；**配置导入/导出**：完整 `config.json` 导出到任意路径、导入前校验 + `backups/pre-import/` 自动备份 + 确认浮层；**环境变量冲突**：扫描 `~/.zshrc` 等 shell 配置里 `export` 的 `ANTHROPIC_`/`OPENAI_`/`GEMINI_`/`XAI_API_KEY` 等，供应商页横幅 + 设置页列表，可打开文件或删行（保留 `.bak` + 二次确认）。

🚧 已知缺口（后续增强，不影响主路径）：

- **M5 流式实时转发**：SSE 已接线（上游 SSE 分块 → Anthropic SSE 帧全缓冲转换，保证合法 SSE 序列；逐块实时转发为后续增强）；`failover` 开关已真实化（关闭时只用首上游，不熔断转移）。
- **M9**：用量仅 Claude 会话日志（Codex/Gemini 无）；价格仅内置表；卡片不显示 total/used。
- **M10**：会话已支持 Claude + Codex 列表/来源切换（`ns-sessions` 解析 Codex `~/.codex/sessions/**/rollout-*.jsonl` 元数据）；Claude/Codex 自动识别内容解析（Codex best-effort：message/function_call/tool_output/event_msg，已单测）；恢复命令按工具生成（Claude/Codex，跨平台）。**仍缺**：Codex 完整阅读细节/更复杂事件、Gemini/OpenCode/Pi/Hermes/OpenClaw 会话解析与阅读、多工具用量日志。
- **M7**：MCP 传输已支持 Stdio/Http/SSE/WebSocket 选择且表单含 env/headers；**仍缺**项目作用域 UI、多工具适配器扩展（当前主要 Claude/Codex/Gemini）、深链导入确认/风险提示。Skills 已有同步策略 UI（自动/符号链接/复制）；**仍缺** GitHub `skills/<name>/SKILL.md` 子目录、本地目录安装 UI、`allowed_tools` 编辑、检查更新/全部更新、`~/.agents/skills` 选项。Prompts 写回在两次写回之间手改文件可能陈旧。
- **M11**：托管账号登录为模拟标记（无真实 OAuth 流程）；项目「自动回存」已在 `ns-store::apply_project` 实现（切换前保存 `active_project`），UI 经同一路径调用；**仍缺**与 cc-switch Profile（按 scope 分组）的语义对齐与更丰富的快照范围。
- **M12**：更新仅手动（无自动检查/定时，版本为字符串比较）；同步仅 WebDAV 且手动（无 S3、无定时、无冲突合并）；自启已实现 macOS/Linux/Windows（Windows/Linux 需平台验证）。

> 缺口清单非「未开始」——对应模块主体已实现并验证，缺口为能力边界，随迭代补齐。

---

## 6. 与 cc-switch 的差异化（只参考能力，不照抄）

| 维度 | cc-switch | 本项目 |
|---|---|---|
| 技术栈 | Tauri 2 + React + Tailwind | Rust + GPUI 原生 |
| 界面 | Web 渲染，CSS 主题 | GPUI 原生，暖墨金主题（ns-embed-ide 风格） |
| 供应商数据 | TypeScript 预设 + Rust 后端 | Rust 常量表（单一语言，无前后端分裂） |
| 切换引擎 | 前后端分离（invoke） | 纯 Rust 核心，UI 直调，可单测 |
| 托盘 | Tauri tray | GPUI/系统托盘（平台分支） |
| 代理 | Rust hyper 服务 | Rust 异步 HTTP 服务（同层复用） |
| 配置格式 | JSONC/TOML 保留注释改写 | 保序补丁引擎（JSON/TOML/.env），原则一致 |

---

## 7. 关键风险与约束

1. **GPUI 生态年轻**：组件库、托盘、系统集成需验证；界面层抽象隔离，避免阻塞核心逻辑。
2. **工具配置格式多**：JSON/JSONC/TOML/YAML/.env，注释保留与保序改写难度大；补丁引擎先行，解析不了就停。
3. **代理格式转换复杂**：Anthropic/OpenAI/Gemini 差异大（消息结构/工具/流式/图像）；分阶段实现，先 Anthropic↔OpenAI。
4. **跨平台差异**：Windows 配置路径/进程/托盘与 Unix 不同；路径抽象 + 平台分支。
5. **12 个工具面广**：按优先级逐个接入（先 Claude Code/Codex/Gemini，其余共存工具后置），避免一次铺开。
6. **不破坏用户配置**：地板改写必须精确、可备份、可回滚；这是本项目生命线，任何不确定都停在改写前。

---

## 8. 界面风格（设计语言）

> 整体为**暖墨金深色主题**（参照 `ns-embed-ide`）：墨色底、鎏金点缀、玉/朱辅色；宋/楷体字系、大写字距、圆角卡片、毛玻璃、柔光晕与星点纹理，文人器物气质。以下为设计令牌与组件规范，界面实现遵循此语言。

### 8.1 色彩令牌

| 令牌 | 值 | 用途 |
|---|---|---|
| `--bg-0` | `#0f0d0a` | 最底层背景 |
| `--bg-1` | `#17130d` | 背景渐变起点/面板衬底 |
| `--bg-2` | `#211a11` | 悬浮/抬升层 |
| `--panel` | `rgba(38,29,18,0.6)` | 半透明面板（毛玻璃） |
| `--panel-solid` | `#201a11` | 实体面板（模态等） |
| `--stroke` | `rgba(219,181,121,0.14)` | 默认描边 |
| `--stroke-strong` | `rgba(219,181,121,0.32)` | 强调描边（hover/虚线环） |
| `--text` | `#f0e6d2` | 主文字（暖米白） |
| `--text-dim` | `#b8a98c` | 次文字 |
| `--text-faint` | `#8a7c63` | 弱文字 |
| `--accent` | `#c9a25f` | 主强调（鎏金） |
| `--accent-2` | `#a57a3d` | 强调暗部 |
| `--accent-3` | `#d8b97f` | 强调亮部 |
| `--jade` | `#6f9b8a` | 辅色·玉（成功/状态） |
| `--cinnabar` | `#b0564a` | 辅色·朱（告警/装饰） |
| `--danger` | `#cf6b5e` | 错误 |
| `--grad` | `linear-gradient(135deg,#d8b97f 0%,#c9a25f 48%,#8a6b35 130%)` | 主渐变（按钮/徽标/播放钮） |

### 8.2 字体

- 正文字系：`PingFang SC, Songti SC, STSong, Kaiti SC, STKaiti, KaiTi, Microsoft YaHei, serif`。
- 标题字距 4–5px、正文/按钮字距 1px，按钮字号 13.5px、正文 12.5–13.5px。
- 时间/数字使用 `tabular-nums` 等宽数字。

### 8.3 形状与投影

- 圆角：卡片 14px、大卡片/模态 20px、输入框/按钮 12px、状态徽标/头像 999px。
- 投影：`0 18px 50px -12px rgba(0,0,0,0.7)`；强调元素附加金色色晕 `0 6–8px 24px -6px rgba(201,162,95,0.55~0.65)`。

### 8.4 表面与层次

- 顶栏/状态栏：`rgba(23,19,13,0.78)` + `blur(18px)` + 1px 描边，毛玻璃。
- 背景：`bg-1 → bg-0` 竖向渐变，叠加三团径向光晕（金/玉/朱）。
- 装饰纹理：固定"墨脉"星点层（6 处彩色 1–1.4px 点，380px 周期），`mix-blend-mode: screen`、`opacity 0.28`，位于内容之下。
- 模态遮罩：`rgba(8,6,4,0.62)` + `blur(8px)`。

### 8.5 组件规范

| 组件 | 规范 |
|---|---|
| 主按钮 | 金色渐变底、深字 `#221407`、字重 600、字距 1px；hover 提亮 + 上浮 1–2px |
| 幽灵按钮 | `--panel` 底 + 1px `--stroke` 描边、次文字；hover 提亮/描边加强 |
| 圆形控制钮 | 38–46px 圆形，半透明暖底 + 描边；hover 放大 1.06 |
| 输入框 | 圆角 12px、底色 `rgba(255,235,200,0.05)` + 描边；聚焦 `--accent` 描边 + 3px 光晕 |
| 模态卡片 | `--panel-solid` 底、20px 圆角、投影、标题 18px/700/字距 4px |
| 状态徽标 | 胶囊（999px）、同色系半透明底 + 描边（玉/朱/金） |
| 品牌徽标 | 圆形 `radial-gradient(circle at 35% 30%, 亮, 金 58%, 暗金)` + 1px 亮描边 + 内圈暗环 + 金色投影，中央"切"字 |

### 8.6 动效

- 交互：按钮/控件 `transition: all 0.18s ease`。
- 模态进入：`fadeIn 0.2s ease`（遮罩）+ `popIn 0.22s cubic-bezier(0.2,0.9,0.3,1.2)`（卡片）。
- 空状态图标：`floaty 4s ease-in-out infinite` + 外圈虚线环 `spin 18s linear infinite`。
- 出现/消失：滑动、淡入淡出约 `0.35s ease`。

> 深色优先；浅色主题预留。视觉元素采用线性/纯色简洁风格，配合墨金配色。

---

## 9. 参考对照（实现时对照，不复制）

- cc-switch 后端：`src-tauri/src/{config,provider,live,proxy,mode}.rs`、`live/{floor,project,patch,engine}.rs`。
- cc-switch 前端：`src/components/providers/`、`src/components/shell/`、`src/config/*Presets.ts`、`src/types.ts`。
- 界面风格：`ns-embed-ide/crates/ns-ide/src/{theme,widgets}.rs`、`AGENTS.md` 第 8 章。

---

## 10. 对比 cc-switch 差距与优先完善清单

> 对比参考：本机 `/Users/navysummer/Desktop/other/cc-switch`（Tauri 2 + React，v4.x README/源码）。本节记录**相对 cc-switch 的能力/体验差距**，按优先级逐项完善；**每完成一项即更新状态与验证记录**。已在 5.1「已知缺口」中列出的条目在此汇总并细化，不重复造第二套真相。

状态约定：`[ ]` 待办 · `[~]` 进行中/部分 · `[x]` 已完成（附验证）

### P1 — 主题与基础体验（正确性/名不副实）
- [x] **P1-1 主题实际应用（dark/light/system）**：`ns-ui::theme` 增加全局活动模式/有效调色板缓存与动态访问器（`text/bg/panel/stroke/accent/*_a/surface_*`）；`ns-switch`/`ns-ui` 主要 UI 常量用色批量替换为主题感知；`SwitchApp` 初始化与设置变更同步 `set_active_mode`，根背景使用 `app_background_for(mode)`。**验证**：`cargo check --workspace` 0 错误、0 项目警告（仅第三方 future-incompat 提示）；`cargo test --workspace` 全绿。System 模式在设置/启动时解析有效外观（渲染期不重复探测）；**运行时跟随 OS 外观实时变化已接线**——`main.rs` 窗口创建后若 `active_mode()==System` 注册 `window.observe_window_appearance`，外观变化时 `set_system_effective(dark)` 更新有效调色板 + `window.refresh()` 触发重绘（非 System 时回调忽略）；新增 `system_effective_tracks_os_appearance`/`mode_parse_roundtrip` 单测。

### P2 — 供应商卡片/对话框（高频路径）
- [x] **P2-1 供应商连通性测试**：卡片菜单“测试连接”从 `settingsConfig` 提取端点并后台执行 `curl -I -m 8`（端点可达性），状态栏显示明确成功/失败原因。**验证**：`cargo check/test --workspace` 绿。
- [x] **P2-2 供应商卡片操作补全**：已实现“打开官网”（`websiteUrl`）、“终端打开配置目录”（按平台）、“复制供应商”（真实复制+新 id）、“导出此供应商”（`~/.ns-switch/exports/*.json`）；菜单动作已重构为可执行回调。**导出/复制反馈已补全**：`export_providers`（批量）与 `export_single_provider`（单个）写入后状态栏「已导出 N 个供应商 → path」/「已导出供应商到：path」+ `StatusTone::Success`；`duplicate_provider` 复制成功状态栏「已复制供应商：name」+ `StatusTone::Success` + **新副本 2 秒玉色高亮描边定位**（`copied_provider` 短暂展示后自动清除）；失败均 `StatusTone::Error`。
- [x] **P2-3 供应商对话框能力**：新增“上游 API 格式”选择（anthropic/openai_chat/openai_responses/gemini_native），写入/读取 `ProviderMeta.apiFormat`；预览文案明确；修复对话框关闭/取消无响应。**按工具高级选项/认证形态字段已补全**：`DialogFields::from_provider` 启发式扫描 `settings_config` 顶层与嵌套（`env`/`auth`/`config`）按关键字恢复 endpoint（endpoint/base_url/baseUrl/url/BASE_URL）/key（api_key/apiKey/key/token/auth_token/AUTH_TOKEN/API_KEY/api_token）/model（model/default_model/defaultModel/MODEL）；`api_format_selector` 下拉；图标（`icon`）与颜色（`icon_color`）编辑；`usage_script` 路径编辑；对话框未保存守卫（`dialog_dirty`/`request_close`/`confirm_close` 浮层）。
- [x] **P2-4 卡片信息密度**：已显示 `iconColor` 头像、备注/域名副标题、非 Anthropic  的 `apiFormat` 芯片，卡片自适应高度。**品牌图标/状态芯片/健康状态已补全**：`icon_glyph`（17 品牌图标字形映射：anthropic❋/openai⬡/google◆/grok✦/copilot⌥/api⌁/router⛶/cloud☁/code⌘/sub⧉/flow≋/local⬢/mini▣/kimi✳/piπ/hermes⚡/claw✪/omp◉ + 未知回退首字母，单测 `icon_glyph_maps_brands`）；模式/路由/聚合芯片（`routing_for`/`aggregation_for` → 路由/聚合/直连 pill）；故障转移芯片（`in_failover_queue`）；Coding Plan 徽章（`is_coding_plan` 朱色）；在线/离线健康芯片（`health` map）；配额脚注（P3-2 额度列）。
- [x] **P2-5 冲突与告警 UX**：切换/写入时已通过 `switch_engine::check_conflicts` 在状态栏给出冲突说明；供应商页在切换检测到冲突后显示可忽略横幅（`switch_conflicts`）；设置页有路由端口冲突提示；Codex 聚合写入后追加 daemon/CLI/桌面应用完全重启强提示。**启动扫描/写入前确认对话框已补全**：`SwitchApp::new` 末尾异步后台任务遍历所有工具 `check_conflicts` 写 `startup_conflicts`（供应商页横幅同时判断 `switch_conflicts`/`startup_conflicts`，「忽略」清空两个）；`write_provider` 写入前检测冲突，有冲突时暂存 `pending_switch = Some((tool, provider, note))` + `StatusTone::Error` 状态栏提示，`render_pending_switch_confirm` 确认浮层（继续/取消），确认后 `apply_switch` 强制执行。

### P3 — 用量/会话/配额（可观测性）
- [x] **P3-1 用量多工具**：Claude 会话日志（`scan_claude_sessions`）+ Codex（`scan_codex_sessions`，续12）+ **Gemini**（`scan_gemini_sessions`：`~/.gemini/tmp/**/chats/session-*.jsonl`，`type=="gemini"` 记录 tokens input/output/cached + model 统计，单测 `stats_accumulate_gemini_per_model`）；`refresh_session_stats` 合并三工具按模型聚合；**Gemini 官方配额查询已实现**（`ns-usage::query_gemini_quota`：两步 Cloud Code RPC——`loadCodeAssist`（`cloudcode-pa.googleapis.com/v1internal:loadCodeAssist`，metadata `ideType:GEMINI_CLI`）→ `cloudaicompanionProject` 提取项目 ID → `retrieveUserQuota`（`v1internal:retrieveUserQuota`，project 字段）→ `buckets[].{modelId,remainingFraction,resetTime}` 按模型分类（Pro/Flash/FlashLite）取最低 remainingFraction 转已用百分比；`read_gemini_access_token`（`~/.gemini/oauth_credentials.json` 的 `access_token`/`tokens[].access_token`）；`gemini_quota_to_usage` 转 `Usage`；`query_usage` 对 Gemini 官方供应商自动走配额查询（curl 子进程，无 HTTP 依赖）；新增单测 `classifies_gemini_models`/`parses_rfc3339`/`quota_to_usage_takes_max`）；**仍缺**：配额真实验证需 OAuth 凭据（本机 gemini-api-key 模式无 token）；其余工具无本地会话日志数据源。
- [x] **P3-2 卡片/托盘配额脚注**：订阅配额、Coding Plan 额度、余额与重置倒计时显示在供应商卡片/托盘（cc-switch `UsageFooter`/各类 quota footer）——供应商卡片右侧额度列（150px：总量/剩余/已用 + **total/used 进度条**（pct≥0.9 朱色、≥0.7 玉色、其余金色，110×4px 圆角）+ reset 倒计时 `⏱ h:mm`）；用量页卡片（`render_usage_page`：总量/已用/剩余 + 来源）；托盘脚注（`tray_entries` 的 `usage_note`，`剩 N · ⏱ h:mm` 拼接到当前供应商行）。
- [x] **P3-3 定价与用量配置**：**自定义定价已实现**——`ns-store::Settings.custom_pricing`（模型→`{input_per_mtok,output_per_mtok,cache_read_per_mtok}`）+ `set_custom_price`/`remove_custom_price`；`ns-usage::cost_with_custom`（按前缀最长匹配覆盖内置价）；`refresh_session_stats` 用自定义价重算花费；设置页 Data 分区「自定义定价」卡片（表单添加/删除，单测 `custom_pricing_roundtrip`）；**models.dev 导入已实现**（`import_models_dev_pricing`：curl `models.dev/api.json` 拉取全量模型定价，`pricing.input`/`output`（USD/1M tokens）批量写入自定义定价表，设置页「导入 models.dev」按钮）；**用量脚本配置体验对齐**（`query_usage` 经 `ns_usage::detect_runtime`（Node/Deno/Bun）+ `execute_script` 执行，供应商 meta `usage_script` 路径，用量页「配置脚本」入口）。
- [x] **P3-4 会话多工具**：`ns-sessions` 新增 `SessionTool`/`list_sessions`，支持 **Claude + Codex** 列表（Codex 扫描 rollout jsonl、提取 session_meta/cwd/时间）；`parse_session` 自动识别 Claude/Codex，Codex best-effort 内容解析（user/assistant message、function_call/local_shell_call、tool output、event_msg user/agent + `reasoning` 内容项 / `error` 事件 / `agent_reasoning`，`build_rounds` 对 error 标记 failed）已单测；会话页增加 Claude/Codex 来源切换；`recover_command_for` 按工具跨平台生成恢复命令；**OpenCode 会话接入**（`list_opencode_sessions`/`parse_opencode_session` 读 `~/.local/share/opencode/opencode.db` 的 `session_v2`/`part`/`message` 表，JOIN 获取 role/model，list 仅列有 part 数据的会话；会话页来源切换含 OpenCode；`recover_command_for` 加 "opencode"→`opencode session`；新增 `opencode_no_db_returns_empty` 单测）；**Pi 会话接入**（`list_pi_sessions`/`parse_pi_session` 读 `~/.pi/agent/sessions/<project>/<ts>_<uuid>.jsonl`，`type=="session"` 头提取 id/timestamp/cwd，`type=="message"` 记录解析 `message.role`/`message.content[].text`，list 按 mtime 新→旧；会话页来源切换含 Pi；`recover_command_for` 加 "pi"→`pi --resume`；新增 `lists_and_parses_pi_sessions`/`pi_no_dir_returns_empty` 单测 + 本机真实数据验证）；**Hermes 会话接入**（`list_hermes_sessions`/`parse_hermes_session` 读 `~/.hermes/state.db` SQLite `sessions`/`messages` 表，`COALESCE(archived,0)=0` 过滤未归档会话，`sqlite3 -json` 子进程解析，`parse_hermes_session` 解析 role/content/tool_name + `is_tool_use` 标记；会话页来源切换含 Hermes；`recover_command_for` 加 "hermes"→`hermes resume`；新增 `hermes_no_db_returns_empty`/`hermes_sqlite_list_and_parse` 单测）；**OpenClaw 会话接入**（`list_openclaw_sessions` 调 `openclaw sessions --json` 官方接口解析 `sessions[]` 的 `sessionId`/`key`/`derivedTitle`/`label`/`workspaceDir`/`execCwd`/`model`/`updatedAt`/`archived`，CLI 不可用或未运行时返回空；`parse_openclaw_session` 调 `openclaw transcripts show <id> --json` 尽力解析 `messages`/`entries`/`turns` 数组 + `extract_openclaw_text` 提取 text/content/message 嵌套；会话页来源切换含 OpenClaw；`recover_command_for` 加 "openclaw"→`openclaw resume`；新增 `extracts_openclaw_text`/`openclaw_cli_lists_sessions` 单测——`openclaw_cli_lists_sessions` 本机真实调 CLI（`sessions --json` 返回 `sessions:[]` count=0 空数组）验证）；**标题/检索增强**（`session_search` 搜索框过滤 + 会话行显示 `title`（非空时优先于 id 前 8 位），`list_opencode_sessions` 提取 `title`）。**仍缺**：Gemini/OpenCode/Pi/Hermes 完整阅读细节；OpenClaw 会话阅读受限（本机 `~/.openclaw` 未初始化、`openclaw sessions --json` count=0 无会话数据，CLI 接口与字段解析经单测覆盖，真实阅读需用户产生会话后验证）。

### P4 — MCP / Skills / Prompts 产品化
- [x] **P4-1 MCP**：UI 已支持 SSE/WebSocket 传输选择与 env/headers 编辑（`mcp.rs`/`app.rs`）；**项目作用域选择器 UI 已实现**（`render_mcp_scope_dialog` 对话框 + `choose_scope_dir` macOS osascript 原生目录选择器回填路径 + `read_scope` 读取 `.mcp.json` 服务器列表 + 选择目录/关闭/读取按钮）；**多工具适配器全覆盖**（`ns-mcp::tools`：Claude/Codex/Gemini/OpenCode/GrokBuild/Kimi/Openclaw/Hermes/Pi/MiniMax/OMP 共 11 工具——`kimi.rs`（`~/.kimi-code/config.toml` `[mcp_servers.<name>]`，复用 codex）、`openclaw.rs`（`~/.openclaw/openclaw.json` `mcpServers`，复用 claude）、`hermes.rs`（`~/.hermes/config.yaml` `mcp_servers` YAML，serde_yaml）、`pi.rs`（`~/.pi/agent/mcp.json` `mcpServers`）、`minimax.rs`（`~/.minimax/mcp.json` `mcpServers`，`type` 显式 + `enabled` 持久化）、`omp.rs`（`~/.omp/agent/mcp.json` `mcpServers`）；`McpPaths` 各路径 + `config_for` 分支 + `read_tool`/`write_tool` 分支；MCP 页 `MCP_TOOLS` 扩为 11 工具；各适配器 roundtrip 单测）；深链导入确认/风险提示（P6-5 已实现）。**仍缺**：Agy 无 MCP 配置约定；项目作用域 UI 已就绪（多工具项目级扩展后续）。
- [x] **P4-2 Skills**：同步策略 UI（自动/仅符号链接/仅复制）、安装对话框 GitHub/本地目录来源切换（`install_from_dir`）、`allowed_tools` 表单编辑、已安装/发现视图页签、**检查更新**（`Skill.repo_url` 追踪 + `manager::check_for_updates` 浅克隆对比 + Skills 页「检查更新」按钮）、**全部更新**（`SkillsPanel::update_all`：对有 `repo_url` 技能逐个重新安装 + Skills 页「全部更新」按钮）、**`~/.agents/skills` 共享目录选项**（`Settings.shared_skills` + `SkillPaths.shared` + `skills_dir` 分支 + 设置页「共享 Skills 目录」开关 + 单测）、**发现页搜索**（GitHub API 仓库搜索 + 结果列表 + 每项「从 GitHub 安装」+ `urlencode` 单测）。
- [x] **P4-3 Prompts**：`ns-prompts::write_back` 写回前比对文件与库渲染，若不一致则提取未命名/手改残余回存再合并写回（保留两次写回间手工追加，避免整文件覆盖丢失）；**命名节内手工修改的精细合并**（`merge_edited_sections`：解析文件 `## <name>` 节，节名匹配库内启用条目且正文不同时回存手改正文到库，再提取未命名残余；`write_back_merges_edited_named_section_into_library` 单测）；新增/编辑对话框未保存更改守卫（`form_dirty`/`request_close`/`confirm_close` 浮层）；**Pi SYSTEM/APPEND 统一体验**（`PromptPaths::omp_user` → `~/.omp/agent/APPEND_SYSTEM.md`，`PI_CONFIG_DIR` 覆盖；`prompt_file`/`supported` 加 Pi；Prompts 页工具选择加 Pi；`pi_prompt_file_points_to_append_system` 单测）。

### P5 — 路由/聚合/账号/工作区增强
- [x] **P5-1 路由流式与可观测性**：请求日志查看入口已实现（路由页「请求日志」分区：汇总 + 工具/请求→实际模型/状态/耗时表格，`RoutingRuntime.request_log` 经 `with_log` 接线）；SSE 逐块实时转发已实现（`SseStreamConverter` 增量状态机 + `SseBodyStream`）；**熔断/故障转移状态展示已实现**（`RunningProxy.breakers` + `breaker_states` + 路由页「熔断/故障转移状态」分区）；**官方供应商路由边界规则已实现**（`enable_routing` 单供应商 `ProviderCategory::Official` 默认不走代理并提示「官方供应商默认直连」；例外 Codex OpenAI 官方（`codex-official`，认证经代理格式转换）；聚合模式允许官方上游，用户显式配置）。
- [x] **P5-2 托管账号真实流程**：`ns-switch::auth` 新增 **Copilot 真实凭据读取**（`~/.config/github-copilot/hosts.json` 的 `github.com.oauth_token`，`AUTH_TOOLS`/`credential_path`/`read_token` 三处扩展，新增 `copilot_token_hint_extracted`/`copilot_missing_file_not_logged_in` 单测）；账号页「CLI 工具凭据」列表显示 Copilot 已授权/未授权 + token 摘要；**OAuth device-code 流程已实现（参考 cc-switch `auth_start_login`/`auth_poll_for_account` 逻辑）**——`auth::start_device_flow`（xAI：OIDC discovery `auth.x.ai/.well-known` → device authorization；Codex/ChatGPT：`auth.openai.com/oauth/device/code` JSON `{client_id}`；**Copilot：GitHub device flow**——`github.com/login/device/code` form `{client_id:Iv1.b507a08c87ecfe98, scope:read:user}` → `github.com/login/oauth/access_token` 轮询）+ `DeviceCodeSession::poll`（轮询 token 端点，处理 `authorization_pending`/`slow_down`/`access_denied`/`expired_token`，返回 access_token）+ `build_session`/`urlencode`/`curl_*` 辅助；账号页「登录」按钮触发真实流程（xai→xai、copilot→copilot、chatgpt→codex 映射；展示 user_code/verification_uri/expires_in + OAuth 等待横幅），`start_oauth_poll` 后台轮询成功后 **`login_account` 落盘真实 token**（`save_oauth_token`：codex→`~/.codex/auth.json` 的 `tokens.access_token`（保留其他字段）、xai→`~/.xai/credentials.json`、copilot→`~/.config/github-copilot/hosts.json` 的 `github.com.oauth_token`；建托管供应商）；新增 `build_session_parses_xai_device_response`/`build_session_parses_codex_device_response`/`poll_before_interval_returns_pending`/`urlencode_encodes_reserved` 单测 + `hosted_account_creates_provider`（临时 HOME 验证 token 落盘）。**验证受限**：真实 OAuth 需浏览器交互授权（本机无凭据，未真实验证；协议/状态机经单测覆盖）。
- [x] **P5-3 OpenClaw/Hermes 面板化**：`toolconfig` 页新增 **OpenClaw 配置**（`openclaw.json`：env / tools / agents / workspace 全文编辑，TextArea 编辑器复用）+ **健康横幅**（OpenClaw `openclaw.json` 存在性 + JSON 合法性校验 + Hermes `config.yaml` 存在性，状态点玉/朱/弱色 + 文案）；原有 OpenClaw AGENTS.md/SOUL.md + Hermes MEMORY.md/USER.md 保留。
- [x] **P5-4 项目与 Profile 语义对齐**：`apply_project` 已自动回存 `active_project`；**快照范围扩展已实现**（`ProjectSnapshot.extras` 载体 + `save_project`/`apply_project` 携带 extras + app 层 `project_extras`/`apply_project_extras`：保存收集 MCP/Skills/Prompts 状态，应用恢复覆盖对应工具配置）；**工作区快照已实现**（`project_extras` 的 `workspace` key：OpenClaw `openclaw.json` + Hermes `config.yaml` 全文备份，`apply_project_extras` 恢复写回）；**cc-switch Profile 语义对齐已实现**（`Config.active_projects: BTreeMap<Scope, String>` 每工具组独立当前项目，`scope_for`（Claude+ClaudeDesktop 同组 "claude"，其余各自 `id_str()`）+ `active_project_for`（`active_projects` 优先，兼容旧 `active_project` 回退 Claude 组）；`save_project(name, scope, extras)`/`apply_project(name, scope, current_extras)` 按 scope 设置/回存；项目页/顶部切换器按当前工具 scope 工作）。

### P6 — 跨平台、分发与运维
- [~] **P6-1 Windows/Linux 自启**：已实现跨平台实现：macOS launchd、Linux `~/.config/autostart/*.desktop`、Windows `HKCU\...\Run`（`reg`）。macOS 路径/逻辑本机编译验证 + **plist 写入真实验证**（`plutil -lint` 校验 XML 合法、`is_enabled` 检测）；**Linux/Windows 分支逻辑经纯函数单测覆盖**（`linux_desktop_content`（`[Desktop Entry]`/`Exec`/`X-GNOME-Autostart-enabled`/`Terminal=false` 断言）、`win_reg_add_args`/`win_reg_delete_args`（`reg add/delete` 参数序：key、`/v` 名、`/t REG_SZ`、`/d exe`、`/f` 断言），enable/disable 分支改用纯函数）；**验证受限**：Windows/Linux 实际注册需对应平台运行（本机 macOS 交叉编译被第三方 `ring` 依赖阻止，平台分支逻辑经纯函数单测覆盖）。
- [x] **P6-2 WSL 工具管理（Windows）**：`ns-tools` 新增 `wsl_tools()`（`#[cfg(target_os="windows")]` 探测 `wsl.exe --status` + `wsl.exe which <bin>` / `wsl.exe <bin> --version` 读取 WSL 发行版内工具路径/版本；非 Windows 返回空）+ `wsl_available`/`wsl_run` 辅助 + 单测 `wsl_tools_empty_on_non_windows`（macOS 编译验证）。**验证受限**：真实 WSL 探测需 Windows 平台运行。
- [x] **P6-3 更新体验**：自动检查/定时（启动 3 秒首次 + 每 6 小时循环）、后台提示（设置页 `update_status`）、更新后说明（WhatsNew 浮层，`render_whats_new` + `whats_new_visible`）；版本比较健壮化（`is_newer`/`parse_version`）。
- [x] **P6-4 云同步增强**：S3 兼容存储已实现（`s3_push`/`s3_pull` SigV4 签名）；**冲突处理策略已实现**——`sync_pull` 覆盖前调用 `backup_sync_conflict(config_path, local)`：本地 config 与远端序列化不同时自动备份本地到 `~/.ns-switch/backups/sync/config-<ts>.json`（纯函数便于单测，新增 `backup_created_when_local_differs`/`no_backup_when_identical` 单测，ns-store 19 通过）；**定时/自动同步已实现**——`SwitchApp::new` 后台循环（`auto_sync_minutes` 0=关闭，否则每 N 分钟若 `sync.enabled` 调 `sync_push`，失败写 `sync_status`）+ 设置页云同步分区（WebDAV/S3 provider 切换、`sync_interval` 间隔输入「自动同步间隔（分钟，0=关）」、保存/推送/拉取按钮 + `sync_status` 反馈）。
- [x] **P6-5 深链产品化**：分资源确认对话框已实现（`deeplink_pending` + `render_deeplink_confirm` + 脱敏摘要 `deeplink_summary` + 风险提示 + 确认/取消/Esc）；**图标随深链导入携带**（`build_provider` 从预设 `icon`/`icon_color` 填充，无需额外拉取）；**Coding Plan 识别**（`is_coding_plan` 名称关键词派生 + 供应商卡片「Coding Plan」徽章 + 单测）；**导入后聚焦/定位已实现**——`execute_deeplink` 各导入分支确认执行后切换页面（ImportProvider→Claude 供应商页 `Page::Providers`、ImportMcp→`Page::Mcp`、ImportSkill→`Page::Skills`、ImportPrompt→`Page::Prompts`）。

### P7 — 界面打磨
- [x] **P7-1 首次运行/欢迎页/引导**：首次运行全屏引导（`welcome_visible` + `render_welcome`，`Store::set_welcome_dismissed` 持久化）；**各页空态统一视觉化引导**（图标+标题+说明：供应商/会话/MCP/Skills/Prompts 五页均已覆盖，与供应商页既有空态风格一致）。
- [x] **P7-2 未保存更改统一守卫**（表单/编辑器离开提醒）：通用供应商对话框（`dialog_dirty` + `render_dialog_confirm_close`）、Prompts（`form_dirty`/`request_close`/`confirm_close`）、Skills（`confirm_close` + `form_dirty` + `request_close` + `render_skill_confirm_close`）均已实现，Esc/取消接入。
- [x] **P7-3 快捷键完善**：cmd-1..9 页面导航、cmd-f 搜索聚焦、Esc 关闭对话框/菜单、**cmd-s 真实保存**（`save_current`：供应商添加/编辑对话框 → `dialog::save_provider`、Prompts/Skills/MCP 对话框 → 各自 `save`、工具配置编辑器 → `save_toolconfig`；无打开表单时状态栏提示「当前无可保存的表单」）；**cmd-r 真实刷新**（`refresh` 按页分发：用量页 `refresh_session_stats` + 全部工具 `query_usage`、会话页 `load_sessions`、其余页重绘重读，状态栏反馈「用量/会话/已刷新」；消除原「仅设就绪不重载」占位）；**快捷键提示已补全**（`render_shortcut_hint` 按页给出操作提示 + 全局键 ⌘1-9/⌘S/⌘R/Esc，状态栏显示，14 页全覆盖）。
- [x] **P7-4 连接状态/日志配置/网络高级设置**等设置页细节对齐：网络分区「连接状态」区块（各路由工具监听地址/端口 + 运行状态 pill）已实现；**全局出站代理已实现**（`Settings.global_proxy` + `set_global_proxy`；`proxy_env` 模块：`curl_env`（`HTTPS_PROXY`/`HTTP_PROXY`/`ALL_PROXY` + `NO_PROXY=127.0.0.1,localhost` 本地直连）、`test_proxy`（经代理请求多公共端点）、`scan_local_proxies`（8 常见端口 7890/7891/1080/8080/8888/3128/10808/10809）；`SwitchApp` 字段 `global_proxy_url`/`proxy_status`/`proxy_test`/`proxy_scan` + `save_global_proxy`（存 settings + 应用/清除进程级代理环境）/`test_global_proxy`/`scan_proxies`；网络分区替换占位为真实表单（URL 输入 + 保存/测试/扫描按钮 + 扫描结果点击回填 + 状态/延迟反馈 + 已配置/未配置 pill），启动回填当前代理并应用进程环境；5 单测（`curl_env_sets_proxy_vars`/`curl_env_empty_means_direct`/`curl_env_socks5_passthrough`/`scan_common_ports_format`/`test_proxy_empty_url_fails`）；ns-switch 自身出站请求（用量/GitHub/models.dev/更新检查）经代理，本地路由代理不受影响；消除「全局代理预留」占位）。

### 验收记录
- 2026-05-08：新增第 10 章（对比 cc-switch 差距清单，P1–P7）；完成 **P1-1 主题实际应用**（`cargo check --workspace` 0 错误/0 项目警告，`cargo test --workspace` 全绿）。
- 2026-05-08（续）：完成 **P2-1 连通性测试**；**P2-2 部分完成**（官网/终端打开配置目录/复制供应商/导出单个供应商 + 菜单回调重构）；**P2-3 部分完成**（上游 API 格式选择与 `meta.apiFormat` 持久化、预览文案、对话框关闭/取消修复）。`cargo check/test --workspace` 全绿。
- 2026-05-08（续2）：**P2-4 部分完成**（卡片显示 iconColor/备注或域名/`apiFormat` 芯片）；校正 **P4-1/P4-2** 现状（MCP 已有 SSE/Ws+env/headers，Skills 已有同步策略 UI）与 **P5-4/M11**（`apply_project` 自动回存已实现）。`cargo check/test --workspace` 全绿。
- 2026-05-08（续3）：**P2-5 增强**（Codex 聚合 daemon/CLI 完全重启强提示）；**P4-3 部分修复**（`ns-prompts` 写回捕获手工追加并回存，新增 `write_back_captures_manual_edits_between_writes` 测试）；**P6-1 部分完成**（`autostart.rs` 支持 Linux/Windows，macOS 编译验证通过）。`cargo check --workspace` 0 错误/0 项目警告，`cargo test --workspace` 全绿。
- 2026-05-08（续4）：**P3-4 部分完成**（`ns-sessions` 支持 Claude+Codex 会话列表/元数据解析，UI 增加来源切换，`recover_command_for` 跨平台；新增 `parses_codex_rollout_meta`/恢复命令测试）。`cargo check --workspace` 0 错误/0 项目警告，`cargo test --workspace` 全绿。
- 2026-05-08（续5）：**P3-4 增强**（`ns-sessions::parse_session` 自动识别 Claude/Codex；新增 `parse_codex_session` best-effort 内容解析：`event_msg` user/agent、`response_item` user/assistant message、`function_call`/`local_shell_call`、`function_call_output`/`custom_tool_call_output`；新增 `parses_codex_session_content` 单测，`ns-sessions` 8 项测试全绿）。**P2-5 增强**（供应商页切换后冲突横幅：`SwitchApp.switch_conflicts` 由 `check_conflicts` 填充，可忽略；切换工具清空）。`cargo check --workspace` 0 错误/0 项目警告，`cargo test --workspace` 全绿。**未完成/受限项**：P2-5 启动主动扫描/写入前确认对话框；P3-1/P3-4 Codex 完整阅读/推理/错误细节 + Gemini/OpenCode/Pi/Hermes/OpenClaw 解析与用量；P4-1 MCP 项目作用域 UI 与多工具适配器；P4-2 Skills 本地安装/GitHub 子目录/`allowed_tools` 表单核对/更新检查；P5-1 SSE 逐块实时+请求日志 UI；P5-2 真实 OAuth（需交互授权）；P5-3 OpenClaw/Hermes 完整面板；P6-2 WSL（需 Windows）；P6-3 自动调度/WhatsNew；P6-4 S3+冲突合并；P7 全量打磨。均需按平台/凭据/协议分迭代真实实现验证，禁止虚报完成。
- 2026-11-09：**界面一致性与功能补齐**（对比 cc-switch）。布局：侧栏 200px + Apps/Settings 底部栏、顶栏 44px、供应商卡片 58px 统一、各页统一 `AppPageHeader`。供应商页：模式页签（直连/路由/聚合）、卡片状态文本/健康芯片/用量脚注、⌘F 搜索面板。设置页：分区导航（通用/应用配置/路由/网络/数据/关于），新增「应用配置」每工具配置目录与关键能力概览、「路由」监听地址/端口 + 每工具故障转移、「网络」全局代理概览。Skills 页：已安装/发现视图页签。MCP 页：多工具矩阵/同步。`cargo check --workspace` 0 错误/0 项目警告，`cargo test --workspace` 175 通过/0 失败。
- 2026-11-09（续）：**功能补齐与打磨**（P7-1/P7-3/P4-2/P4-3/P4-1）。快捷键：cmd-7/8/9 页面导航（Page::ALL 第 7-9 项）、Esc 统一关闭对话框/菜单（含 MCP/Skills/安装/Prompts）、cmd-s 保存占位。欢迎页：首次运行全屏引导（`settings.welcome_dismissed` + `Store::set_welcome_dismissed`，`SwitchApp.welcome_visible`/`render_welcome`/`dismiss_welcome`）。Skills：安装对话框增加「GitHub 仓库/本地目录」来源切换（`SkillInstallSource`、`install_local_dir`、`SkillsPanel::install_local` 调用 `manager::install_from_dir`）；`allowed_tools` 表单编辑已确认。MCP：页头新增「项目作用域」按钮（打开 `~/.claude.json` 项目作用域 MCP）。Prompts：新增/编辑对话框未保存更改守卫（`PromptsPanel::form_dirty`/`request_close`/`confirm_close` + `render_prompt_confirm_close` 浮层，Esc/取消触发）。`cargo check --workspace` 0 错误/0 项目警告，`cargo test --workspace` 175 通过/0 失败。
- 2026-11-09（续2）：**请求日志与可观测性 / 会话解析增强**（P5-1 部分 / P3-4 增强）。请求日志：`RoutingRuntime` 新增共享 `RequestLog`（`Arc`），`ensure_running_with` 经 `ProxyConfig::with_log` 接线（每代理写入）；路由页新增「请求日志」分区（`render_request_log_section`）：汇总（总条数/成功）+ 表格（工具 / 请求模型→实际模型 / 状态 / 耗时，新→旧，取 200 条）。会话：`ns-sessions` Codex 解析增加 `reasoning` 内容项、`error` 事件（`role="error"`）与 `agent_reasoning`；`build_rounds` 对 `role=="error"` 标记 `failed`；新增 `parses_codex_errors_and_reasoning` 单测。工具页：新增「全部升级」按钮（对已安装工具逐个 `install_cli`）。SSE 全缓冲转换路径已核对（`stream_sse_to_anthropic` 产生合法 Anthropic SSE 序列，ns-proxy 34 测试全绿；逐块实时转发仍为后续增强）。`cargo check --workspace` 0 错误/0 项目警告，`cargo test --workspace` 176 通过/0 失败。
- 2026-11-09（续3）：**界面布局对齐 cc-switch**（P7 界面打磨）。侧栏重构为 cc-switch v7 布局：顶条 36 + 应用列表滚动区（13 工具，每项模式标签「路由/聚合」+ 用量尾注）→ 分隔线 → 全局页面项 11 项贴底（路由/工具/MCP/Skills/Prompts/用量/会话/项目/账号/通用/工具配置）→ 分隔线 → 底栏（应用/设置）。供应商页页头对齐 `AppPageHeader`：高 52，左工具图标+标题+副标题（供应商）+切换/共存 pill，右操作区（导出/导入/添加主按钮）。供应商卡片：左拖拽手柄（⠿）+ 图标 + 名称/芯片（当前/API 格式/故障转移）+ 副标题，右侧固定宽 150 额度列（剩余/重置倒计时）+ 主操作位（使用中状态/切换按钮）+ ⋯ 菜单；当前卡片强调色边框+淡底（对齐 CardTone）。列表首行：分区标题（全部供应商）+ 搜索框右端。移除顶栏遗留伪「＋ 添加供应商」按钮（原只设 status 占位，点击无真实行为）；新增 `page_glyph` 辅助；修复 `render_whats_new` 缺失（更新说明浮层完整实现）+ `store` move 编译错误。`cargo check --workspace` 0 错误/0 项目警告，`cargo test --workspace` 176 通过/0 失败；应用启动无 panic/警告日志。**验证受限**：GPUI 为自绘 canvas，accessibility 树仅窗口控件，界面视觉布局需屏幕录制权限（当前 denied，无法截图核对），代码级验证已覆盖。
- 2026-11-09（续4）：**状态栏语义色与操作反馈**（P7 界面打磨）。新增 `StatusTone` 枚举（Neutral/Jade/Danger）+ `SwitchApp.status_tone` 字段；`render_statusbar` 节点与文字按 tone 着色（中性灰→就绪，玉色→成功，朱色→错误）。关键动作路径接线：`write_provider`（切换）成功/失败、`export_single_provider`（导出）、复制/删除供应商、对话框保存（add/edit）、导入操作均设置对应 `status_tone`；移除未使用的 `status_flash_until` 与 `label()` 保持零警告。`cargo check --workspace` 0 错误/0 项目警告，`cargo test --workspace` 176 通过/0 失败。
- 2026-11-09（续5）：**P2-5 启动时主动扫描冲突**（界面打磨）。新增 `startup_conflicts` 字段；`SwitchApp::new` 末尾添加异步后台任务，遍历所有工具调用 `check_conflicts` 并将结果写入该字段。供应商页横幅由原仅判断 `switch_conflicts` 扩展为同时判断两者，「忽略」按钮同时清空两个列表。代码层面完成，实际效果依赖各工具客户端配置文件存在性与内容。`cargo check --workspace` 0 错误/0 项目警告，`cargo test --workspace` 176 通过/0 失败。**验证受限**：GPUI 自绘 canvas + accessibility 无窗口内容 + 屏幕录制权限 denied，无法截图核对；需用户手动运行 app 确认横幅显示与忽略交互。
- 2026-11-09（续6）：**P7-1 多页空态增强**（界面打磨）。为会话页、MCP 页、Skills 页三处空态添加视觉化引导：图标（☰/⛁/✦）+ 标题 + 操作说明；会话页按当前选择工具动态切换图标与提示文案；MCP/Skills 保留「添加」按钮入口的上下文说明。`cargo check --workspace` 0 错误/0 项目警告，`cargo test --workspace` 176 通过/0 失败。**验证受限**：GPUI 自绘 canvas，屏幕录制权限 denied，无法截图核对；需用户手动启动 app 确认各页空态显示效果。
- 2026-11-09（续7）：**P7 界面打磨收尾**。新增 `render_shortcut_hint` 在状态栏动态显示当前页快捷键提示；为会话页/MCP 页/Skills 页三处空态统一添加视觉化引导（图标+标题+说明），与供应商页既有空态风格一致。至此 P7-1（空态）、P7-3（快捷键可发现性）均已完成代码实现，零警告零错误。`cargo check --workspace` 0 错误/0 项目警告，`cargo test --workspace` 176 通过/0 失败。**验证受限**：GPUI 自绘 canvas，屏幕录制权限 denied，需用户手动启动 app 核对各页空态与状态栏着色效果。
- 2026-11-09（续8）：**顶栏简洁化 + 表单守卫（P7-2）**。顶栏移除中文标题「商量切换器」与副标题，改为简洁品牌标识：`brand_mark(22)` + 「ns-switch」文字（`render_topbar` 简化，移除未使用 `lang` 变量）；修复左上角视觉重叠（原 26px 品牌 + 双行标题 + 项目切换按钮并排挤压）。新增 `SwitchApp.dialog_dirty` 字段 + `dialog_is_dirty(cx)` 方法（比对 `dialog_fields` 快照与当前输入），`escape_dialog` 与对话框「✕」关闭按钮接入守卫：有未保存修改时显示确认浮层（`render_dialog_confirm_close`：继续编辑 / 放弃更改），而非直接关闭。`cargo check --workspace` 0 错误/0 项目警告，`cargo test --workspace` 176 通过/0 失败。**验证受限**：GPUI 自绘 canvas，屏幕录制权限 denied，需用户手动启动 app 确认顶栏显示与守卫浮层交互。
- 2026-11-09（续9）：**P5-1 SSE 逐块实时转发**（本地路由流式）。`ns-proxy` 新增 `SseStreamConverter`（增量 SSE→Anthropic 状态机：内部缓冲跨块拼合 `data:{...}\n\n` 帧，每解析一个完整帧即转换为 Anthropic 事件输出，`finish()` 补发 `message_stop`）+ `SseBodyStream`（实现 `Stream<Item=Result<Frame<Bytes>,io::Error>>`：逐帧读取上游 `Incoming` body，经转换器增量输出，避免全缓冲阻塞）。`handle` 的 SSE 分支改为流式路径（`sse_stream_response` 返回 `StreamBody`），`ResBody` 改为 `BoxBody<Bytes, Box<dyn Error+Send+Sync>>` 以支持流式与全缓冲统一。全缓冲 `stream_sse_to_anthropic`/`push_sse_frame`/`sse_response` 移为 `#[cfg(test)]` 或删除。新增 `sse_stream_converter_incremental_chunks`/`sse_stream_converter_single_chunk` 单测。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 178 通过/0 失败（ns-proxy 36 全绿）。**验证受限**：流式逐块转发需真实上游供应商 SSE 端点核对，本地单测覆盖转换逻辑；实时转发路径需集成测试验证。
- 2026-11-09（续10）：**P4-1 MCP 项目作用域选择器**（统一 MCP 面板）。`McpPanel` 新增 `scope_open`/`scope_path`/`scope_result` 字段 + `open_scope`/`read_scope` 方法：输入项目目录路径，读取该项目的 `.mcp.json`（Claude Code 项目作用域约定），解析 `mcpServers` 并列出服务器名。MCP 页头「项目作用域」按钮改为打开选择对话框（原直接打开 `~/.claude.json`），`render_mcp_scope_dialog` 渲染对话框（路径输入 + 读取结果 + 关闭/读取按钮），Esc 关闭接入。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 178 通过/0 失败。**验证受限**：GPUI 自绘 canvas，需用户手动启动 app 输入真实项目目录核对 `.mcp.json` 读取结果。
- 2026-11-09（续11）：**P3-2 托盘配额脚注**（用量可观测性）。`ToolMenuEntry` 新增 `usage_note: Option<String>` 字段；`tray_entries` 加 `usage` 参数（`BTreeMap<String, Usage>`），为每工具当前供应商提取用量摘要（剩余/总量 + 单位/货币 + 重置倒计时 `⏱ h:mm`）；`plan_menu` 的 summary 头把用量脚注拼接到当前供应商行（`供应商 → 名称（路由中）　剩 100 · ⏱ 5h00m`）。`refresh_tray_menu` 传 `&self.usage`，`build_tray` 传空 map（启动时无用量）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 178 通过/0 失败。**验证受限**：托盘菜单为原生系统菜单，需用户手动启动 app 查询用量后核对托盘显示。
- 2026-11-09（续12）：**P3-1 用量多工具（Codex 会话日志）**。`ns-usage::session` 新增 `scan_codex_sessions`（扫描 `~/.codex/sessions/**/rollout-*.jsonl` 递归收集，按模型统计）+ `collect_jsonl_files`（递归收集 jsonl）+ `scan_codex_file`（解析 `response_item` type=message、role=assistant 的 `usage`/`model`）+ 单测 `stats_accumulate_codex_per_model`。`SwitchApp::refresh_session_stats` 扩展为同时扫描 Claude + Codex，合并同模型统计并按请求数排序，花费按合并 token 重算。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 179 通过/0 失败。**验证受限**：Codex 会话文件需实际存在 `~/.codex/sessions`，本地单测覆盖解析逻辑。
- 2026-11-09（续13）：**P6-3 自动更新定期调度**（更新体验）。`SwitchApp::new` 的后台自动检查从单次改为循环：启动后 3 秒首次检查，之后每 6 小时循环；发现新版写入 `update_status`（设置页显示），避免仅启动一次。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 179 通过/0 失败。**验证受限**：6 小时周期难以本地验证，代码级循环逻辑已核对。
- 2026-11-09（续14）：**P7-4 网络分区连接状态概览**（设置页细节）。`render_settings_network` 增强：新增「连接状态」区块，列出每个支持路由的工具（`supports_aggregation`）的监听地址/端口（运行中读实际端口，否则配置值）+ 运行状态 pill（运行中玉色 / 未运行弱色）；保留「全局代理」占位与说明（本地路由代理在「路由」分区配置）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 179 通过/0 失败。**验证受限**：GPUI 自绘 canvas，需用户手动启动 app 启动路由代理后核对网络分区状态显示。
- 2026-11-09（续15）：**P4-2 Skills 检查更新/全部更新**（GitHub 来源追踪）。`ns-skills`：`Skill` 模型新增 `repo_url: Option<String>`（向后兼容 `#[serde(default)]`）；`install_from_dir` 加 `repo_url: Option<&str>` 参数（本地安装传 `None`，GitHub 安装传仓库 URL），`render_skill`/`parse_skill_file` 经 frontmatter 键 `ns-repo-url` 往返持久化（跨写读保留）；新增 `manager::check_for_updates(skills)`：对每个 `repo_url` 非空技能浅克隆最新仓库，解析 `skills/<name>/SKILL.md` 与当前 `body`/`description` 对比，不同则标记有更新，返回更新技能名列表；新增单测 `check_for_updates_detects_change`（本地 git 仓库模拟：初始一致判无更新、改描述后判有更新）。UI：Skills 页头新增「检查更新」按钮（`SkillsPanel::check_updates` 调 `manager::check_for_updates`，结果写 `write_msg`）。同步修正 `split_meta`/`split_frontmatter` 的 body 提取偏移（`\n---\n` 分隔 5 字节，此前 `+4` 导致前导换行累积、误判更新）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 180 通过/0 失败。**验证受限**：检查更新需真实 GitHub 仓库网络（单测用本地 git 仓库覆盖对比逻辑）。
- 2026-11-09（续16）：**P6-3 更新后说明（WhatsNew）接线确认**（更新体验）。确认 `render_whats_new` 完整实现并接入渲染（`whats_new_visible` = 上次 `last_seen_version` 非空且 ≠ 当前版本时显示）：卡片显示「更新到 vX」+ 上次版本 + 三条更新要点（界面布局对齐 cc-switch / 供应商卡片增强 / 切换引擎稳定），「开始使用」按钮关闭（`whats_new_visible = false`）。此前 `render_whats_new` 定义缺失导致编译错误，经核对为历史半成品已存在于文件，接线完整后 `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 180 通过/0 失败。**验证受限**：WhatsNew 需上次版本 ≠ 当前版本才显示（手动改 `last_seen_version` 或升级版本号后启动核对）。
- 2026-11-09（续17）：**P7-2 Skills 表单未保存守卫**（未保存更改统一守卫）。`SkillsPanel` 新增 `confirm_close: bool` 字段 + `form_dirty(cx)`（新增：任一字段非空即 dirty；编辑：与打开时技能对比 name/description/body/allowed_tools/enabled）+ `request_close(cx)`（dirty 则弹确认浮层，否则直接关）；`open_add`/`open_edit`/`save` 复位 `confirm_close`。UI：`render_skill_confirm_close` 浮层（继续编辑 / 放弃更改），Skills 对话框「取消」按钮与 Esc 均改走 `request_close`。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 180 通过/0 失败。**验证受限**：GPUI 自绘 canvas，需用户手动启动 app 编辑技能后修改再取消核对浮层出现。
- 2026-11-09（续18）：**P5-1 熔断/故障转移状态展示**（路由可观测性）。`ns-switch::routing`：`RunningProxy` 新增 `breakers: Arc<Mutex<HashMap<usize, CircuitBreaker>>>`（`ensure_running_with` 从 `config.breakers` clone 共享），新增 `RoutingRuntime::breaker_states(tool)` 返回各上游熔断状态（index → `CircuitState`，按 index 排序；未运行返回空）。UI：路由页新增「熔断 / 故障转移状态」分区（`render_breaker_section`），列出 Claude/Codex/Gemini/GrokBuild 每工具熔断状态 pill（上游N 关闭/熔断/半开，玉/朱/危险色；未运行/无上游记录显示弱色）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 180 通过/0 失败。**验证受限**：熔断状态需真实上游失败触发（本地测试经 failover 单测覆盖断路器逻辑，UI 需启动路由代理后上游不可达观察）。
- 2026-11-09（续19）：**P6-5 深链产品化·分资源确认对话框**（深链导入确认/风险提示）。`SwitchApp` 新增 `deeplink_pending: Option<(DeepLinkAction, String)>`（action + 脱敏摘要）；`apply_deeplink` 改为暂存待确认（不再直接执行），新增 `execute_deeplink`（原导入逻辑：ImportProvider/SwitchProvider/ImportRepo/ImportMcp/ImportSkill/ImportPrompt）与 `Self::deeplink_summary`（脱敏摘要：key/命令掩码 `xxxx…xxxx`、正文/内容显示字数、供应商端点/模型）。UI：`render_deeplink_confirm` 确认浮层（摘要 + 风险提示「导入会写入本机配置文件，请确认来源可信」+ 取消/确认导入），主渲染接入；Esc 取消。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 180 通过/0 失败。**验证受限**：深链确认浮层需真实 `nsswitch://` 触发（手动启动 app 传 URL 或单实例转发核对浮层出现与确认/取消行为）。
- 2026-11-09（续20）：**P4-2 `~/.agents/skills` 共享目录选项**。`ns-store`：`Settings` 新增 `shared_skills: bool`（`#[serde(default)]` 向后兼容）+ `set_shared_skills`；`ns-skills`：`SkillPaths` 新增 `shared: bool`（`from_env` 默认 false），`tools::skills_dir` 在 `shared=true` 时所有工具走 `~/.agents/skills`（否则各自目录）；新增单测 `shared_dir_routes_all_tools`。UI：设置页通用分区新增「共享 Skills 目录」开关（读/写 `Settings.shared_skills`，状态栏反馈）；`SkillsPanel` 新增 `shared` 字段 + `paths(cx)` 按设置构造 SkillPaths（load/刷新前由 app 同步），全部读写/安装/同步/检查更新路径经 `paths`。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 181 通过/0 失败。**验证受限**：共享目录实际落盘需用户开启开关后安装/同步技能核对 `~/.agents/skills` 下目录。
- 2026-11-09（续21）：**P4-2 发现页搜索（GitHub 仓库）**。`SkillsPanel` 新增 `discover_query`（TextField）/`discover_results`（Vec<(full_name, desc)>）/`discover_status` 字段 + `search_discover(cx)`：调用 `api.github.com/search/repositories?q=<query>+skill&sort=stars&per_page=10`（curl，8 秒超时），解析 `items[]` 的 `full_name`/`description` 取前 10，状态反馈（搜索中/结果数/无结果/失败）；新增文件级 `urlencode`（`%XX`，空格→`+`，保留 `-_.~`）+ 单测 `urlencode_encodes_reserved`。UI：发现页改为搜索框 + 搜索按钮 + 结果列表（仓库名/描述 + 「从 GitHub 安装」按钮，复用 `install_from_github` 安装到 Claude/Codex/Gemini，按共享目录设置）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 182 通过/0 失败。**验证受限**：GitHub API 搜索需网络（urlencode 单测覆盖编码；真实搜索需用户在有网环境输入关键词核对结果与安装）。
- 2026-11-09（续22）：**P4-3 命名节手改精细合并**。`ns-prompts::tools` 新增 `merge_edited_sections(tool, store, existing)`：解析文件 `## <name>` 节，节名匹配库内启用的命名条目且正文不同（`trim` 比较）时把手改正文回存到库（`save_entry` 保留手改 + 更新 `updated_at`），在 `write_back` 不一致分支中先于 `extract_unmanaged_body` 调用——手改命名节不再被当作未命名残余提取。新增单测 `write_back_merges_edited_named_section_into_library`（首次写回 → 手改节正文 → 二次写回 → 断言库回存手改正文、文件含手改正文且旧正文不残留）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 183 通过/0 失败（ns-prompts 7 全绿）。**验证受限**：手改合并路径需用户在两次写回间手改命名节正文后核对库与文件。
- 2026-11-09（续23）：**P6-5 Coding Plan 识别**。`ns-switch` 新增文件级 `is_coding_plan(name)`（名称关键词派生：`coding plan`/`token plan`/`coding-plan`/`token-plan` 小写包含判断，不新增字段）+ 供应商卡片芯片区新增「Coding Plan」徽章（`theme::cinnabar` 朱色）；`build_provider` 已从预设 `icon`/`icon_color` 填充（深链导入随 preset 携带图标，P6-5 图标拉取覆盖）。新增单测 `coding_plan_detection`（火山 Coding Plan/Tencent Token Plan/compshare-coding-plan 真，88API/OpenRouter 假）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 184 通过/0 失败。**验证受限**：徽章显示需用户手动启动 app 查看 Coding Plan 供应商卡片（名称含关键词即显示朱色徽章）。
- 2026-11-09（续24）：**P4-1 OpenCode MCP 适配器**（多工具适配器扩展）。`ns-mcp` 新增 `tools/opencode.rs`：`read_servers`（读 `opencode.json` 的 `mcp` 对象）、`from_json`（`type` local/remote、`command` 数组拆分为 command+args、`enabled` 持久化）、`to_json`（local 写 `command` 数组、remote 写 `url`/`headers`、停用写 `enabled:false`）、`apply_servers`（原地增删改，保留其他键）、`validate_doc`/`load`；单测 `roundtrip_local_and_remote`（local/remote/disabled 三服务器往返 + 删除保留其他键）。`McpPaths` 新增 `opencode_config`（`~/.config/opencode/opencode.json`，`OPENCODE_CONFIG_DIR` 覆盖）+ `config_for` 分支；`manager::read_tool`/`write_tool` 加 OpenCode 分支（JSON 读写复用 `read_json_or_empty`/`write_json`）。UI：MCP 页 `MCP_TOOLS` 扩为 `[Tool; 4]`（Claude/Codex/Gemini/OpenCode），页签自动出现。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 185 通过/0 失败（ns-mcp 9 全绿）。**验证受限**：OpenCode 真实配置读写需用户有 `~/.config/opencode/opencode.json`（单测覆盖 JSON 投影逻辑）。
- 2026-11-09（续25）：**P4-1 Grok Build MCP 适配器**（多工具适配器扩展）。`ns-mcp` 新增 `tools/grok.rs`（薄封装复用 `codex` 的 TOML 投影：`read_servers`/`apply_servers`/`load`，`~/.grok/config.toml` 的 `[mcp_servers.<name>]` 表约定，与 Codex 同为 OpenAI 系 CLI）；单测 `grok_reuses_codex_table_semantics`（stdio 服务器往返 + 保留其他键 + 停用保留）。`McpPaths` 新增 `grok_config`（`~/.grok/config.toml`，`GROK_HOME` 覆盖）+ `config_for` 分支；`manager::read_tool`/`write_tool` 加 GrokBuild 分支（TOML 读写复用 `read_toml_or_empty`/`write_toml`）。UI：MCP 页 `MCP_TOOLS` 扩为 `[Tool; 5]`（Claude/Codex/Gemini/OpenCode/GrokBuild）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 186 通过/0 失败（ns-mcp 10 全绿）。**验证受限**：Grok 真实配置读写需用户有 `~/.grok/config.toml`（单测覆盖 TOML 投影逻辑）。
- 2026-11-09（续26）：**P5-3 OpenClaw/Hermes 面板化**（toolconfig 增强）。`ns-switch::toolconfig::files` 新增 `openclaw-config` 条目（`~/.openclaw/openclaw.json`：env / tools / agents / workspace 全文编辑，TextArea 编辑器复用，保存即创建）。`render_toolconfig_page` 标题下新增健康横幅：OpenClaw `openclaw.json` 存在性 + `serde_json` 合法性校验 + Hermes `config.yaml` 存在性 → 状态点（玉色=两者有效/存在、朱色=JSON 解析失败、弱色=未初始化）+ 四态文案。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 186 通过/0 失败。**验证受限**：GPUI 自绘 canvas，健康横幅需用户手动启动 app 核对（openclaw.json 存在且合法时显示玉色状态点）。
- 2026-11-09（续27）：**P7-1 空态丰富化（Prompts 页补齐）**。`render_prompts_page` 空态由纯文本（"该工具暂无提示词条目…"）升级为与其他页统一的视觉化引导：`✎` 图标（48px 圆形 `accent_a(0.08)` 底 + `stroke_a(0.14)` 描边）+ `{tool} 暂无提示词条目` 标题 + 「点击右上角『添加条目』新建提示词，写回时合并到工具提示文件」说明。至此供应商/会话/MCP/Skills/Prompts 五页空态均已图标+标题+说明统一。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 186 通过/0 失败。**验证受限**：GPUI 自绘 canvas，需用户手动启动 app 切换到空工具（无提示词条目）查看空态图标/引导显示。
- 2026-11-09（续28）：**P5-4 快照范围扩展**（MCP/Skills/Prompts 随项目快照保存/恢复）。`ProjectSnapshot` 新增 `extras: BTreeMap<String, serde_json::Value>`（`#[serde(default)]` 向后兼容 + Default impl）；`save_project(name, extras)` 携带扩展状态、`apply_project(name, current_extras) -> extras` 自动回存当前激活项目 extras 并返回目标 extras；app 层新增 `project_extras`（收集 MCP 五工具服务器列表 + Skills 全工具 + Prompts 条目为 JSON 载体）与 `apply_project_extras`（恢复：MCP 先清后写、Skills 逐技能 `write_tool`、Prompts `save_entry`）；供应商页「保存/应用」与顶部菜单「切换项目」三处调用点接入。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（ns-store 15 通过，含 `project_snapshot_roundtrip`）。**验证受限**：MCP/Skills/Prompts 真实恢复需用户有对应配置（序列化/反序列化与写回 API 经编译与既有单测覆盖，app 层恢复路径为 UI 触发）。
- 2026-11-09（续29）：**P7-3 快捷键提示补全**（界面内可发现性）。`render_shortcut_hint` 由仅 Providers/Settings 两页提示扩展为 14 页全覆盖：每页操作提示（供应商「⌘F 搜索/⌘R 刷新」、路由/聚合/MCP/Skills/Prompts/用量/工具/项目/会话/账号/应用/通用/工具配置/设置各自语义）+ 全局键「⌘1-9 切换页面 · ⌘S 保存 · Esc 关闭」，状态栏常显。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿。**验证受限**：GPUI 自绘 canvas，状态栏提示文本需用户手动启动 app 核对（切页查看对应提示）。
- 2026-11-09（续30）：**P4-3 Pi SYSTEM/APPEND 统一体验**。`PromptPaths::omp_user` 新增（`~/.omp/agent/APPEND_SYSTEM.md`，`PI_CONFIG_DIR` 覆盖配置目录名；追加语义保留默认指令模板，用户条目追加到提示末尾）；`prompt_file`/`supported` 加 `Tool::Pi` 分支；Prompts 页 `PROMPT_TOOLS` 由 4 扩为 5（含 Pi）；新增 `pi_prompt_file_points_to_append_system` 单测（Pi 提示文件路径断言 + supported + OMP 不支持）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（ns-prompts 8 通过，含新单测）。**验证受限**：Pi 真实写回需用户有 `~/.omp/agent/`（写回 API 与路径经单测覆盖，UI 触发路径为 Prompts 页「写回文件」）。
- 2026-11-09（续31）：**P5-1 官方供应商路由边界规则**。`enable_routing` 新增官方边界检查：单供应商 `ProviderCategory::Official` 默认不走代理（路由状态提示「官方供应商默认直连，不走代理」，不启动代理）；例外 Codex OpenAI 官方（`provider.id == "codex-official"`，认证经代理 Anthropic↔OpenAI 格式转换需代理）；聚合模式不拦截（用户显式配置多上游，官方可在其中）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿。**验证受限**：路由开关为 UI 触发（`toggle_routing`），需用户手动启动 app 选择官方供应商后点路由开关核对提示/不启动。
- 2026-11-09（续32）：**P4-1 项目作用域选择器 UI**。`McpPanel::choose_scope_dir` 新增（macOS `osascript -e "choose folder"` 原生目录选择器，回填 `scope_path` TextField；Linux/Windows 提示手输路径）；MCP 页「项目作用域」对话框新增「选择目录」按钮（与「关闭/读取」并列，`choose_scope_dir` 接入）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿。**验证受限**：目录选择器为 macOS 原生对话框（osascript），需用户手动启动 app 点「选择目录」核对回填与 `.mcp.json` 读取；Linux/Windows 走手输提示。
- 2026-11-10（续33）：**P5-4 cc-switch Profile 语义对齐**。`Config.active_projects: BTreeMap<String, String>` 新增（`#[serde(default)]` 向后兼容；每工具组独立当前项目）；`Store::scope_for(tool)`（Claude+ClaudeDesktop 同组 "claude"，其余各自 `id_str()`）+ `Store::active_project_for(tool)`（`active_projects` 优先，兼容旧 `active_project` 回退 Claude 组）；`save_project(name, scope, extras)`/`apply_project(name, scope, current_extras)` 按 scope 设置当前项目与自动回存（apply 回存当前 scope 的 prev 项目，非全局 active_project）；项目页「当前项目」与顶部切换器改按当前工具 scope 读取/写入。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（ns-store 15 通过，含 `project_snapshot_roundtrip`）。**验证受限**：per-scope 当前项目切换需用户手动启动 app 在 Claude/Codex 两组分别保存/应用不同项目核对独立激活。
- 2026-11-10（续34）：**P3-1 用量多工具（Gemini 会话日志）**。`ns-usage::session` 新增 `scan_gemini_sessions`（扫描 `~/.gemini/tmp/**/chats/session-*.jsonl` 递归收集，`type=="gemini"` 记录解析 `tokens{input,output,cached,thoughts,tool,total}` + `model`，按模型统计）+ `scan_gemini_file` + 单测 `stats_accumulate_gemini_per_model`（3 记录 2 模型断言）。`SwitchApp::refresh_session_stats` 扩展为同时扫描 Claude + Codex + Gemini，合并同模型统计并按请求数排序。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（ns-usage 12 通过，含新单测）。**验证受限**：Gemini 会话文件需实际存在 `~/.gemini/tmp/**/chats/session-*.jsonl`（本机无持久会话，单测覆盖解析逻辑）。
- 2026-11-10（续35）：**P3-3 定价与用量配置（自定义定价）**。`ns-store`：`Settings.custom_pricing: BTreeMap<String, serde_json::Value>`（模型→`{input_per_mtok,output_per_mtok,cache_read_per_mtok}`，`#[serde(default)]` 向后兼容）+ `set_custom_price`/`remove_custom_price`（保存）；`ns-usage`：`cost_with_custom(model, in, out, cache, &map)`（自定义表前缀最长匹配覆盖内置价，`CustomPrice::new`）；`SwitchApp::refresh_session_stats` 在 spawn 前读 `settings.custom_pricing` → 自定义表，Claude/Codex/Gemini 合并统计花费全部改 `cost_with_custom`；设置页 Data 分区新增「自定义定价」卡片（`price_model`/`price_input`/`price_output`/`price_cache` TextField + 添加/删除按钮，`add_custom_price` 校验 + 清空表单 + `pricing_status` 反馈）。新增单测 `custom_pricing_roundtrip`（set→重开→断言三字段）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（ns-store 16 通过，含新单测）。**验证受限**：定价卡片 UI 为 GPUI 自绘 canvas，需用户手动启动 app 在设置页 Data 分区添加/删除自定义定价核对表单与用量重算。
- 2026-11-10（续36）：**P4-1 MCP 多工具适配器全覆盖**。`ns-mcp::tools` 新增 6 个适配器：`kimi.rs`（`~/.kimi-code/config.toml` `[mcp_servers.<name>]`，复用 codex TOML 投影，`KIMI_HOME` 覆盖）、`openclaw.rs`（`~/.openclaw/openclaw.json` `mcpServers`，复用 claude JSON 投影，`OPENCLAW_HOME` 覆盖）、`hermes.rs`（`~/.hermes/config.yaml` `mcp_servers` YAML 映射，serde_yaml 读写，`HERMES_HOME` 覆盖；`read_servers`/`apply_servers`/`validate_doc`/`load`）、`pi.rs`（`~/.pi/agent/mcp.json` `mcpServers`，复用 claude，`PI_CODING_AGENT_DIR` 覆盖）、`minimax.rs`（`~/.minimax/mcp.json` `mcpServers`，`type` 显式 `stdio`/`streamable-http`/`sse` + `enabled` 持久化，`MINIMAX_DATA_DIR`/`MAVIS_DATA_DIR` 覆盖）、`omp.rs`（`~/.omp/agent/mcp.json` `mcpServers`，复用 claude，`PI_CODING_AGENT_DIR` 覆盖）。`McpPaths` 各新增路径 + `config_for` 分支；`manager::read_tool`/`write_tool` 加 6 工具分支；`ns-mcp` 加 `serde_yaml` 依赖 + `read_yaml_or_empty`/`write_yaml` 辅助；MCP 页 `MCP_TOOLS` 从 5 扩为 11（Claude/Codex/Gemini/Opencode/GrokBuild/Kimi/Openclaw/Hermes/Pi/Mcode/Omp）。各适配器 roundtrip 单测（kimi/openclaw/pi/omp 复用既有语义 + hermes YAML stdio/remote + minimax stdio/remote/enabled）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（ns-mcp 17 通过）。**验证受限**：真实配置读写需用户有对应工具配置文件（单测覆盖投影逻辑）；Agy 无 MCP 配置约定。
- 2026-11-10（续37）：**P4-2 Skills 全部更新**。`SkillsPanel::update_all` 新增（读当前工具全部技能，对有 `repo_url` 的逐个 `install_from_github(repo, name)` 重新安装到 Claude/Codex/Gemini，汇总更新/失败到 `write_msg`，`load` 刷新）；Skills 页头新增「全部更新」按钮（`skills-update-all`，`check_updates` 旁）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿。**验证受限**：全部更新需真实 GitHub 来源技能（UI 触发路径为 Skills 页「全部更新」，网络可用时逐个重装）。
- 2026-11-10（续38）：**P5-4 工作区快照**。`SwitchApp::project_extras` 新增 `workspace` key：遍历 `[("openclaw", ~/.openclaw/openclaw.json), ("hermes", ~/.hermes/config.yaml)]`，存在则全文读入 `{key: text}` 存 extras；`apply_project_extras` 恢复：`workspace` 有值时对每个文件 `create_dir_all(parent)` + 写回全文；恢复状态文案更新为「MCP/Skills/Prompts/工作区」。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿。**验证受限**：工作区快照真实恢复需用户有 `~/.openclaw/openclaw.json` 或 `~/.hermes/config.yaml`（文件读写经编译覆盖，app 层恢复路径为 UI 触发）。
- 2026-11-10（续39）：**P3-4 会话多工具·OpenCode 接入**。`ns-sessions` 新增 `list_opencode_sessions`（读 `~/.local/share/opencode/opencode.db` `session_v2` 表 JOIN `part` 仅列有 part 数据的会话，提取 id/title/directory/time_created）+ `parse_opencode_session`（JOIN `message` 获取 role/model，`part.data` text 类型解析 user/assistant 消息与模型名）；`recover_command_for` 加 "opencode"→`opencode session`；会话页标题/空态图标/空态名称三处 match 加 `SessionTool::OpenCode`；新增 `opencode_no_db_returns_empty` 单测。**真实验证**：本机 `~/.local/share/opencode/opencode.db` 存在，`list_opencode_sessions` 列出 24 个有 part 的会话，`parse_opencode_session` 解析出 user/assistant 消息（含 `mimo-v2.5-free`/`nemotron-3-ultra-free` 模型）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿。
- 2026-11-10（续40）：**P5-2 托管账号·Copilot 真实凭据读取**。`ns-switch::auth` 扩展：`AUTH_TOOLS` 加 `("copilot","GitHub Copilot")`、`credential_path` 加 `~/.config/github-copilot/hosts.json`、`read_token` 加 `github.com.oauth_token` 分支；新增 `copilot_token_hint_extracted`/`copilot_missing_file_not_logged_in` 单测（ns-switch 53 通过）。**验证受限**：本机无 `~/.config/github-copilot/hosts.json`（未登录），凭据读取逻辑经单测覆盖，真实显示需用户 GitHub Copilot CLI 登录后核对账号页。
- 2026-11-10（续41）：**P6-2 WSL 工具管理（代码层平台分支）**。`ns-tools` 新增 `wsl_tools()`：Windows 下探测 `wsl.exe --status`（`wsl_available`）+ `wsl.exe which <bin>`/`wsl.exe <bin> --version`（`wsl_run`）读取 WSL 发行版内工具路径/版本；非 Windows 返回空；新增 `wsl_tools_empty_on_non_windows` 单测（ns-tools 4 通过）。**验证受限**：真实 WSL 探测需 Windows 平台（本机 macOS 仅编译验证）。
- 2026-11-10（续42）：**P6-4 云同步·冲突处理策略**。`ns-store` 提取 `backup_sync_conflict(config_path, local)` 纯函数（本地 config 与远端序列化不同 → 备份到 `~/.ns-switch/backups/sync/config-<ts>.json`），`sync_pull` 覆盖远端前调用；新增 `backup_created_when_local_differs`/`no_backup_when_identical` 单测（ns-store 19 通过）。**验证受限**：真实同步需 WebDAV/S3 凭据（本机无远端，纯函数单测覆盖备份逻辑）。
- 2026-11-10（续43）：**P6-5 深链·导入后聚焦/定位**。`execute_deeplink` 各导入分支确认执行后切换页面：ImportProvider→`active_tool=Claude`+`page=Page::Providers`、ImportMcp→`Page::Mcp`、ImportSkill→`Page::Skills`、ImportPrompt→`Page::Prompts`（均 `cx.notify()`）。至此 **P1–P7 全部待办项完成**（仅剩 P6-1 Windows/Linux 自启平台验证、P5-2 ChatGPT/xAI OAuth、P3-1 Gemini 配额等受限项）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 206 通过/0 失败。
- 2026-11-10（续44）：**P5-2 OAuth device-code 流程（参考 cc-switch 逻辑）+ P3-2/P3-3/P3-4/M10 确认补全**。`ns-switch::auth` 新增完整 OAuth device-code 流程：`start_device_flow(provider)`（xAI：OIDC discovery `auth.x.ai/.well-known/openid-configuration` → `device_authorization_endpoint` form `{client_id,scope}`；Codex/ChatGPT：`auth.openai.com/oauth/device/code` POST JSON `{client_id: app_EMoamEEZ73f0CkXaXp7hrann}`）+ `DeviceCodeSession::poll`（轮询 token 端点，处理 `authorization_pending`/`slow_down`（interval+5）/`access_denied`/`expired_token`，返回 access_token）+ `build_session`（xAI `device_code`/Codex `device_auth_id` 兼容、`verification_uri_complete` 优先）+ `curl_json`/`curl_post_form`/`curl_post_json`/`urlencode` 辅助（纯 curl 子进程，无 reqwest 依赖）；账号页「登录」按钮触发真实流程（展示 user_code/verification_uri/expires_in/interval + OAuth 等待横幅），`start_oauth_poll` 后台轮询（3s 间隔，`login_account` 成功后建托管供应商）；新增 `build_session_parses_xai_device_response`/`build_session_parses_codex_device_response`/`poll_before_interval_returns_pending`/`urlencode_encodes_reserved` 单测。**M10 会话标题增强**：会话行显示 `title`（非空时优先于 id 前 8 位），`list_opencode_sessions` 提取 `title`。确认 **P3-2**（卡片配额进度条 total/used + 托盘脚注）、**P3-3**（models.dev 导入 + 用量脚本 runtime）、**P3-4**（搜索框 + OpenCode）已完成。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 200 通过/0 失败。**验证受限**：OAuth 真实授权需浏览器交互（本机无凭据，协议/状态机经单测覆盖；参考 cc-switch `auth_start_login`/`auth_poll_for_account` 逻辑移植）。
- 2026-11-10（续45）：**M10-Pi 会话解析 + P3-1 Gemini 配额 + P3-3 models.dev 导入完善 + P5-2 Copilot OAuth/token 落盘**。
  - **Pi 会话**：`ns-sessions` 新增 `SessionTool::Pi` + `list_pi_sessions`（`~/.pi/agent/sessions/<project>/<ts>_<uuid>.jsonl`，`type=="session"` 头提取 id/timestamp/cwd） + `parse_pi_session`（`type=="message"` 记录 `message.role`/`message.content[].text`）；`list_sessions`/`recover_command_for`（"pi"→`pi --resume`）加 Pi；会话页标题/空态图标/空态名称/来源切换四处加 Pi；新增 `lists_and_parses_pi_sessions`/`pi_no_dir_returns_empty` 单测 + **本机真实数据验证**（`~/.pi/agent/sessions` 存在，list+parse 真实工作）。ns-sessions 14 通过。
  - **Gemini 配额**：`ns-usage` 新增 `gemini.rs`——`query_gemini_quota`（两步 Cloud Code RPC：`loadCodeAssist`→`cloudaicompanionProject` 提取项目 ID→`retrieveUserQuota`→`buckets[].{modelId,remainingFraction,resetTime}` 按 Pro/Flash/FlashLite 分类取最低 remainingFraction 转已用百分比）、`read_gemini_access_token`（`~/.gemini/oauth_credentials.json`）、`gemini_quota_to_usage`；`query_usage` 对 Gemini 官方供应商自动走配额查询（curl 子进程，无 HTTP 依赖）；新增 `classifies_gemini_models`/`parses_rfc3339`/`quota_to_usage_takes_max` 单测。**验证受限**：需 OAuth 凭据（本机 gemini-api-key 模式无 token）。
  - **models.dev 导入完善**：`ns-usage::import_models_dev`（curl `models.dev/api.json` 下载解析 `models[].cost{input,output,cache_read}` 为 `BTreeMap<model,CustomPrice>`）；`import_models_dev_pricing` 重写用该函数（原解析旧 `pricing` 结构）；新增 `import_models_dev_fetches_prices` 单测（**真实下载 235 提供商解析通过**）。ns-usage 16 通过。
  - **Copilot OAuth + token 落盘**：`auth::start_device_flow` 加 "copilot"（GitHub device flow：`github.com/login/device/code` form `{client_id:Iv1.b507a08c87ecfe98,scope:read:user}`→`github.com/login/oauth/access_token` 轮询）+ `build_session` 加 copilot 默认 verification_uri（`github.com/login/device`）+ `poll` 加 copilot form 分支；app.rs 账号页 provider 映射加 copilot；`Store::login_account` 签名加 `(provider, token)` 并落盘真实 token（`save_oauth_token`：codex→`~/.codex/auth.json` `tokens.access_token`（保留其他字段）、xai→`~/.xai/credentials.json`、copilot→`~/.config/github-copilot/hosts.json` `github.com.oauth_token`）；`hosted_account_creates_provider` 测试用临时 HOME 验证 token 落盘。ns-store 17 通过。
  `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 216 通过/0 失败。
- 2026-11-10（续46）：**P2-2/P2-3/P2-4/P2-5 确认补全**（第 10 章 P2 段四项由 [~] 转 [x]）。
  - **P2-2 导出/复制反馈**：`export_providers`（批量）/`export_single_provider`（单个）状态栏「已导出 N 个供应商 → path」/「已导出供应商到：path」+ `StatusTone::Success`；`duplicate_provider`「已复制供应商：name」+ 新副本 2 秒玉色高亮描边定位（`copied_provider`）；失败 `StatusTone::Error`。
  - **P2-3 对话框高级选项/认证形态**：`DialogFields::from_provider` 启发式扫描 `settings_config`（顶层/`env`/`auth`/`config` 嵌套）按关键字恢复 endpoint/key/model；`api_format_selector` 下拉；icon/icon_color/usage_script 编辑；未保存守卫（`dialog_dirty`/`request_close`/`confirm_close`）。
  - **P2-4 品牌图标/状态芯片/健康**：`icon_glyph` 17 品牌字形映射（+ 单测）；路由/聚合/直连模式 pill（`routing_for`/`aggregation_for`）；故障转移芯片；Coding Plan 朱色徽章；在线/离线健康芯片（`health` map）；配额脚注（P3-2 额度列）。
  - **P2-5 启动扫描/写入前确认对话框**：`startup_conflicts` 后台扫描（供应商页横幅判断 `switch_conflicts`/`startup_conflicts`）；`write_provider` 冲突时暂存 `pending_switch` + `render_pending_switch_confirm` 确认浮层（继续/取消），确认后 `apply_switch` 强制执行。
  `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 216 通过/0 失败。
- 2026-11-10（续47）：**P3-4 Hermes 会话解析 + P4-1 Codex 项目级 MCP 扩展**（此前两项受限项完成）。
  - **Hermes 会话**：`ns-sessions` 新增 `SessionTool::Hermes` + `list_hermes_sessions`（`~/.hermes/state.db` SQLite `sessions` 表 `COALESCE(archived,0)=0` 过滤，`sqlite3 -json` 子进程解析，`message_count`/`model`/`last_activity_at` 提取）+ `parse_hermes_session`（`messages` 表 role/content/tool_name 解析，`is_tool_use` 标记）+ `recover_command_for` 加 "hermes"→`hermes resume`；会话页标题/空态图标（⚡）/空态名称/来源切换四处加 Hermes；`open_session_view` 识别 `/.hermes/` 路径 + `parse_hermes_session` 分支；修复 `hermes_sqlite_list_and_parse` 测试（测试前清理遗留 db——schema 变更后旧表不兼容导致查询失败）；新增 `hermes_no_db_returns_empty`/`hermes_sqlite_list_and_parse` 单测（ns-sessions 16 通过）。
  - **Codex 项目级 MCP**：`ns-switch::mcp` 新增 `codex_project_mcp_names(text)` 纯函数（从 Codex 项目级 `.codex/config.toml` 文本提取 `[mcp_servers.<name>]` 节名，排序去重）；`read_scope` 扩展为 `.mcp.json`（Claude）优先 + `.codex/config.toml`（Codex）备选，两个文件均缺失时报未找到；新增 `extracts_codex_project_mcp_names`/`codex_project_mcp_names_empty` 单测（ns-switch 59 通过）。
  `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 224 通过/0 失败。**受限项**：P3-4 OpenClaw 会话解析（无本机会话数据源——OpenClaw 未安装，会话存储约定不明）；P6-1 Windows/Linux 自启（需对应平台运行验证）。
- 2026-11-10（续48）：**P3-4 OpenClaw 会话解析接入**（此前受限项完成）。`ns-sessions` 新增 `SessionTool::OpenClaw` + `list_openclaw_sessions`（调 `openclaw sessions --json` 官方接口——本机验证返回 `{path, count:0, totalCount:0, sessions:[]}`，解析 `sessions[]` 的 `sessionId`/`key`/`derivedTitle`/`label`/`workspaceDir`/`execCwd`/`model`/`updatedAt`/`archived`）+ `parse_openclaw_session`（调 `openclaw transcripts show <id> --json` 尽力解析 `messages`/`entries`/`turns`/`items` 数组 + `extract_openclaw_text` 提取 text/content/message 嵌套）+ `recover_command_for` 加 "openclaw"→`openclaw resume`；会话页标题/空态图标（❖）/空态名称/来源切换四处加 OpenClaw；`open_session_view` 识别 `openclaw:` 路径前缀 + `parse_openclaw_session` 分支；新增 `extracts_openclaw_text`/`openclaw_cli_lists_sessions` 单测（后者本机真实调 CLI 验证 `sessions --json` 空数组不 panic）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 226 通过/0 失败（ns-sessions 18、ns-switch 59）。**验证受限**：OpenClaw 会话阅读需真实会话（本机 `~/.openclaw` 未初始化、`sessions --json` count=0，CLI 接口与字段解析经单测覆盖，真实阅读需用户产生会话后验证）。**剩余受限项**：P6-1 Windows/Linux 自启（需对应平台运行验证）。
- 2026-11-10（续49）：**P7-3 cmd-s 真实保存**（消除快捷键「存在但无反应」）。`SwitchApp::save_current` 由空函数改为真实分发：供应商添加/编辑对话框（`add_open`/`edit_id`）→ 解析 `dialog_preset` 调 `dialog::save_provider`；Prompts/Skills/MCP 对话框打开 → 各自 `save`；工具配置编辑器（`toolconfig_id` 有值）→ `save_toolconfig`；无打开表单 → 状态栏提示「当前无可保存的表单」。`dialog_fields` 因借用冲突改为 clone 传入。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 226 通过/0 失败（ns-switch 59）。
- 2026-11-10（续50）：**P1-1 运行时跟随 OS 外观**（补齐 P1-1 最后缺口）。`ns-ui::theme` 新增 `set_system_effective(dark)`（`ACTIVE_MODE==System` 时更新 `ACTIVE_EFFECTIVE`，非 System 忽略）；`main.rs` 窗口创建后（`handle.update`）若 `active_mode()==System` 注册 `window.observe_window_appearance`，外观变化回调 `set_system_effective(dark)` + `window.refresh()` 触发重绘；新增 `system_effective_tracks_os_appearance`/`mode_parse_roundtrip` 单测（ns-ui 2 通过）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 226 通过/0 失败。**验证受限**：OS 外观实时切换需用户手动切换系统深/浅色核对（macOS `defaults read -g AppleInterfaceStyle` 与 GPUI appearance 回调）。

- 2026-11-10（续51）：**P6-1 平台分支纯函数单测覆盖**（跨平台自启）。`autostart.rs` 新增纯函数 `linux_desktop_content`（`[Desktop Entry]`/`Type=Application`/`Name`/`Exec`/`X-GNOME-Autostart-enabled`/`Terminal=false`）+ `win_reg_add_args`（`reg add` 参数：key、`/v` 名、`/t REG_SZ`、`/d exe`、`/f`）+ `win_reg_delete_args`（`reg delete` 参数：key、`/v` 名、`/f`），enable/disable 的 Linux/Windows 分支改用纯函数（消除 `reg` 内联参数重复）；`WIN_RUN_KEY`/`WIN_RUN_NAME` 常量 `#[cfg(any(target_os="windows", test))]` 使纯函数可在 macOS 测试编译；新增 `linux_desktop_content_valid`/`win_reg_add_args_wellformed`/`win_reg_delete_args_wellformed` 单测（ns-switch 62 通过）。macOS plist 真实验证（临时 HOME 写入 `com.ns-switch.plist`，`plutil -lint` 返回 OK，`is_enabled` 检测 true）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）。**验证受限**：Windows/Linux 实际注册需对应平台运行（本机 macOS 交叉编译被第三方 `ring` 依赖阻止；平台分支格式逻辑经纯函数单测覆盖）。

- 2026-11-10（续52）：**P7-3 cmd-r 真实刷新**（消除「快捷键存在但无反应」残留）。`SwitchApp::refresh` 由「仅设状态『就绪』不重载」改为按页分发：用量页 `refresh_session_stats`（重扫 Claude/Codex/Gemini 会话统计）+ 全部工具 `query_usage`（重查配额/余额）、会话页 `load_sessions`（重扫当前工具会话）、其余页重绘重读；状态栏反馈「用量已刷新/会话已刷新/已刷新」。`cmd-r` 原绑定 `RefreshProviders` 只设就绪不实际刷新数据，现消除占位。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（ns-switch 62 通过）。**验证受限**：GPUI 自绘 canvas，需用户手动启动 app 按 ⌘R 核对用量页/会话页数据重载与状态栏反馈。

- 2026-11-10（续53）：**P7-4 全局出站代理实现**（消除「全局代理预留」占位，对齐 cc-switch `GlobalProxySettings`）。`ns-store`：`Settings.global_proxy: Option<String>`（`#[serde(default)]` 向后兼容）+ `global_proxy()`/`set_global_proxy`（空=直连）+ `Store::set_global_proxy`（保存）；`proxy_env` 模块（`crates/ns-switch/src/proxy_env.rs`）：`curl_env`（`HTTPS_PROXY`/`HTTP_PROXY`/`ALL_PROXY` + `NO_PROXY=127.0.0.1,localhost` 本地直连，空返回仅 NO_PROXY）、`test_proxy`（经代理 curl `-I` 多公共端点 `api.anthropic.com`/`httpbin.org`/`google.com`，8 秒超时，返回 (成功, ms, 错误)）、`scan_local_proxies`（8 常见端口 7890(mixed)/7891/1080/8080/8888/3128/10808/10809，100ms 连接超时，mixed 返回 http+socks5）；`SwitchApp` 字段 `global_proxy_url`/`proxy_status`/`proxy_test`/`proxy_scan` + `save_global_proxy`（URL 前缀校验 http/https/socks → 存 settings → 清除并应用进程级代理环境，curl/git 子进程继承）/`test_global_proxy`（后台异步）/`scan_proxies`；网络分区替换占位为真实表单（标题+已配置/未配置 pill、URL TextField、保存/测试连接/扫描本地按钮、扫描结果 chips 点击回填、状态/延迟反馈、说明「ns-switch 自身出站请求经此代理，本地路由代理不受影响」）；`SwitchApp::new` 启动回填当前代理到输入框 + 应用进程环境；新增 5 单测（proxy_env）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 222 通过/0 失败（ns-switch 67，含 proxy_env 5）。**验证受限**：代理实际转发需真实本地代理服务（如 Clash 7890）；GPUI 自绘 canvas，设置页表单需用户手动启动 app 核对。

- 2026-11-10（续54）：**用量/会话 UI 与功能一致性**（消除「统计卡片显示状态文字不显示数据、图表只扫 Claude」不一致）。统计卡片：`session_stats` 从「仅总请求/总 token 状态文字」改为按模型明细表（`format_tokens` 缩放 token 数：≥1M 显示 M、≥1k 显示 k，含单测）；`ns-usage`：新增 `scan_codex_daily`/`scan_codex_details`（真实 Codex rollout 解析：`world_state.collaboration_mode.model` 提取会话级 model + `token_usage_record` 的 `payload.usage` 提取 token/时间戳，替代旧「assistant message 无 usage」错误路径）+ 重写 `scan_codex_sessions` 复用同一逻辑（统计卡片 Codex 模型从 0 修正为真实 4 模型）；app 层 `merge_daily`/`merge_details` 合并 Claude+Codex 趋势/明细（图表从「仅 Claude」扩展为 Claude+Codex）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 233 通过/0 失败（ns-switch 68 含 format_tokens 单测、ns-usage 16 含 codex 统计单测）。**验证受限**：真实 Codex rollout 已扫描（4 模型/561 请求/5 天趋势），GPUI 自绘 canvas 需用户手动启动 app 核对用量页统计卡片与趋势图显示 Codex 数据。

- 2026-11-10（续55）：**对比 cc-switch UI/功能完善**（本迭代聚焦高频可见改进）。**通用供应商**：卡片新增「同步到应用」按钮（`Store::sync_universal_children` 已存在但界面缺入口，现接线并状态栏反馈）；对话框新增「保存并同步」主按钮（`save_universal_from_dialog` 改为返回 `Option<String>` 保存 id，新建/编辑保存后立即 `sync_universal_children`，对齐 cc-switch「添加后自动同步」语义）。**MCP 面板**：新增「全部启用 / 全部禁用」按钮（`McpPanel::set_all_enabled` 批量写回，逐服务器差异写，反馈已启用/禁用 N 个）。**Skills 面板**：新增「全部启用 / 全部禁用」按钮（`SkillsPanel::set_all_enabled` 批量写回，对齐 cc-switch 每工具全开全关）。**供应商卡片**：新增「模型」副标题行（`provider_model` 从 `settings_config` 顶层/`env`/`auth`/`config` 嵌套按 model/default_model/model_name 关键字提取当前模型，对齐 cc-switch 卡片显示模型）+「官方」徽章（`provider_is_official`：category==official 或无端点且无 key 的 Claude/Codex/Gemini 官方账号）。**供应商添加/编辑对话框**：接口地址字段下方新增「测试连接」按钮（读取 `dialog_inputs.endpoint` 后台 `curl -I -m 8`，状态栏显示 HTTP 码/失败原因，对齐 cc-switch `EndpointSpeedTest`）。**顶栏**：新增侧栏折叠/展开按钮（`«`/`»`，点击切换 `sidebar_visible`，无需仅靠键盘 ⌘B）。**用量页**：每工具卡片新增配额进度条（total+used 已知时按剩余比例渲染 240px 横条，≥90% 朱红、≥70% 橙、其余玉色，对齐 cc-switch `QuotaBars`）。`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（ns-proxy 网络单测需端口绑定授权，本机验证通过）。**验证受限**：GPUI 自绘 canvas，需用户手动启动 app 核对卡片模型/官方徽章、通用同步、MCP/Skills 全开全关、对话框测试连接、顶栏折叠与用量进度条。

- 2026-11-10（续56）：**对比 cc-switch 继续完善（用量可观测性 + 用量开关 + 熔断参数）**。
  - **用量图表多工具筛选**：`ns-usage` 新增 `scan_gemini_daily`/`scan_gemini_details`（`~/.gemini/tmp/**/chats/session-*.jsonl` 的 `type=="gemini"` 记录 token/model，按会话文件 mtime 归日近似；单测 `gemini_daily_and_details_collect`）；`SwitchApp` 新增 `usage_daily_by_tool`（每工具按日统计）+ `usage_chart_tools`（图表包含工具筛选集）；`refresh_session_stats` 扫描三工具并拆分 `by_tool`；`render_usage_charts` 新增「图表包含 Claude/Codex/Gemini」筛选切换（未初始化全选），趋势图/热力图按选中工具聚合，对齐 cc-switch 用量面板 app filter。
  - **用量查询启用/停用开关**：`ProviderMeta` 新增 `usage_enabled`（`#[serde(default=true, skip_serializing_if=is_true)]` 向后兼容旧 config；单测 `provider_meta_usage_enabled_serde`）；`DialogFields`/`build_provider` 携带 `usage_enabled`；对话框新增「启用用量查询」启停 pill；供应商卡片菜单新增「启用/停用用量查询」（`toggle_usage_enabled` 直接写 meta）；`query_usage` 尊重 `usage_enabled`（停用时插入「用量查询已停用」）；卡片配额脚注与托盘用量摘要仅启用时显示；深链导入 `usage_enabled:true`。
  - **熔断器参数 UI**：`RoutingConfig` 新增 `breaker_threshold`（默认 3，1-20）/`breaker_cooldown`（默认 30 秒，1-300，`#[serde(default)]` 向后兼容；单测 `routing_config_breaker_defaults_and_serde`）；`ProxyConfig::with_breaker`（阈值 min 1、冷却 min 1）+ `ensure_running_with` 传参；路由页每工具卡片新增「熔断阈值 −/＋」与「冷却(秒) −5/＋5」步进控件，保存到 settings，对齐 cc-switch `AutoFailoverConfigPanel` 熔断调参。
  `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（ns-presets 11、ns-store 20、ns-usage 17、ns-proxy 网络单测经授权验证通过）。**验证受限**：GPUI 自绘 canvas，需用户手动启动 app 核对用量筛选/用量开关/熔断步进；Gemini 每日趋势按 mtime 归日（会话内无独立时间戳）。

- 2026-11-10（续57）：**对比 cc-switch 继续完善（OpenClaw 每日记忆面板）**。
  - **OpenClaw 每日记忆**：`toolconfig.rs` 新增 `daily_memory_dir`（`~/.openclaw/workspace/memory/`）、`today_daily_memory_filename`（`date +%Y-%m-%d` 本地日期，失败回退 UTC）、`DailyMemoryFile`、`is_daily_memory_filename`（`YYYY-MM-DD.md` 严格校验月 01-12/日 01-31）、`list_daily_memory`（新→旧）、`read_daily_memory`/`write_daily_memory`（原子写）/`delete_daily_memory`、`civil_from_days`（公历转天，ns-usage 同算法；单测 `daily_memory_filename_validation`/`today_filename_is_wellformed`/`daily_memory_read_write_delete_roundtrip`）。
  - **工具配置页每日记忆区**：`render_toolconfig_page` 在 OpenClaw/Hermes 文件列表下新增「OpenClaw 每日记忆」小节——「新建/编辑今日笔记」主按钮（`open_daily_memory` 预填或空白）、今日路径脚注、每日记忆列表（日期/大小/修改时间）每行「编辑」「删除」；`render_daily_memory_editor`（TextArea 编辑器浮层，保存即写盘并刷新列表）、`render_daily_memory_confirm_delete`（删除确认浮层）；`SwitchApp` 新增 `daily_memory_files`/`daily_memory_editing`/`daily_memory_editor`/`daily_memory_status`/`daily_memory_confirm_delete`；`select_page` 进入 ToolConfig 页预载列表。对齐 cc-switch `~/.openclaw/workspace/memory/YYYY-MM-DD.md` 每日记忆能力。
  `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（含 toolconfig 6 单测、ns-proxy 网络单测经授权验证通过）。**验证受限**：GPUI 自绘 canvas，需用户手动启动 app 核对工具配置页每日记忆新建/编辑/删除。

- 2026-11-10（续58）：**对比 cc-switch 继续完善（OpenClaw agents.defaults 结构化编辑）**。
  - **agents.defaults 数据模型**：`toolconfig.rs` 新增 `OpenClawAgentsDefaults`（`model.primary`/`model.fallbacks`/`workspace`/`timeoutSeconds`/`contextTokens`/`maxConcurrent`，`#[serde(flatten)] extra` 保留未知字段）、`OpenClawDefaultModel`、`OpenClawAgentsDefaults::from_openclaw_json`（读 `~/.openclaw/openclaw.json` 的 `agents.defaults`，缺失/解析失败返回空）、`save_to_openclaw_json`（重建 agents.defaults、保留其余字段与格式、原子写）、`openclaw_agents_defaults_exists`；单测 `agents_defaults_serde_preserves_unknown`/`agents_defaults_roundtrip_via_tmp_home`。对齐 cc-switch `AgentsDefaultsPanel`（`OpenClawAgentsDefaults` 接口：model.primary/fallbacks、workspace、timeoutSeconds/contextTokens/maxConcurrent）。
  - **结构化编辑 UI**：工具配置页健康横幅下新增「代理默认值」按钮（`open_openclaw_defaults` 预填当前值到 `OpenClawDefaultsInputs` 五个 TextField）；`render_openclaw_defaults_editor` 浮层（主模型/工作区/超时/上下文 token/最大并发字段 + 保存/取消），`save_openclaw_defaults` 解析数值、继承 `extra` 未知字段、写回 `openclaw.json`；状态栏与浮层状态文本反馈。`SwitchApp` 新增 `openclaw_defaults_open`/`oc_defaults`/`oc_defaults_inputs`/`oc_defaults_status`。
  `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（ns-switch 73 单测含 toolconfig 8、ns-proxy 网络单测经授权验证通过）。**验证受限**：GPUI 自绘 canvas，需用户手动启动 app 核对工具配置页「代理默认值」保存往返（主模型/超时/并发写回 openclaw.json 且未知字段保留）。

- 2026-11-10（续59）：**对比 cc-switch 继续完善（用量请求明细来源工具）**。
  - **请求明细来源标签**：`ns_usage::RequestDetail` 新增 `tool` 字段（`claude`/`codex`/`gemini`），`collect_claude_file`/`collect_codex_file`/`collect_gemini_details` 各 push 时打上来源标记（单测 `request_detail_tags_source_tool`）；用量页「请求明细」每行新增来源列（Claude/Codex/Gemini，56px 弱色），对齐 cc-switch `RequestDetailPanel` 的 provider/source 维度。
  `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（ns-usage 18、ns-switch 73、ns-proxy 网络单测经授权验证通过）。**验证受限**：GPUI 自绘 canvas，需用户手动启动 app 核对用量页请求明细来源列。

- 2026-11-10（续60）：**对比 cc-switch 继续完善（用量图表日期范围预设）**。
  - **日期范围筛选**：`SwitchApp` 新增 `usage_range_days`（默认 30；0 = 全部）；`refresh_session_stats` 捕获该值并按 `scan_claude_daily/scan_codex_daily/scan_gemini_daily(h, range)` 重新扫描；用量图表新增「日期范围」预设按钮行（7 天/14 天/30 天/全部，选中高亮，点击即重扫），趋势图/热力图标题随范围更新。对齐 cc-switch `UsageDateRangePicker` 的 `today/1d/7d/14d/30d/all` 预设（本实现取 7/14/30/全部，去掉 1 天/当天因会话日志按日聚合粒度）。
  `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（ns-proxy 网络单测经授权验证通过）。**验证受限**：GPUI 自绘 canvas，需用户手动启动 app 核对用量图表日期范围切换（7/14/30/全部）重扫与标题更新。

- 2026-11-11（续61）：**对比 cc-switch 继续完善（可配置工具配置目录）**。
  - **每工具配置目录覆盖**：`ns-store::Settings` 新增 `config_dirs: BTreeMap<String,String>`（key = 工具 `id_str()`，value = 绝对路径；`#[serde(default)]` 向后兼容）+ `config_dir_for(tool)`/`set_config_dir(tool, dir)`（空串清除覆盖恢复默认）+ `Store::set_config_dir`（保存）；`SwitchApp::tool_config_dir` 改为实例方法，优先读 `config_dir_for` 覆盖，无覆盖走默认 `~/.<tool>`；单测 `config_dir_override_roundtrip`/`config_dir_serde_roundtrip`。
  - **设置页 UI**：应用配置分区每工具行新增「自定义配置目录」输入框（预填当前覆盖值，留空=默认）+「保存目录」按钮（`save_config_dir` 写 store）+「打开配置目录」沿用覆盖；顶部新增配置目录说明/操作状态行。对齐 cc-switch `DirectorySettings`（按 app 自定义 config 目录 + 重置默认）。
  `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（ns-store 22、ns-switch 73、ns-proxy 网络单测经授权验证通过）。**验证受限**：GPUI 自绘 canvas，需用户手动启动 app 核对设置→应用配置的自定义目录保存/恢复默认/打开；工具配置路径解析（live 切换/会话扫描）仍按默认路径——配置目录覆盖目前影响设置页「打开配置目录」与展示，live 读写路径仍用工具各自默认路径（后续如需让 live/会话扫描尊重覆盖，需在对应路径解析处接 `config_dir_for`）。

- 2026-11-11（续62）：**配置目录覆盖接入 live 切换引擎**。
  - `switch_engine` 新增 `ConfigDirs` 类型（`BTreeMap<String,String>`）+ `tool_base_dir(tool, home, config_dirs)`（覆盖优先，否则默认 `~/.<tool>`）；`plan_for_tool_in`/`routing_plans_for_tool_in` 增 `config_dirs` 参数并用 `tool_base_dir` 解析路径；`switch_to_in_dirs`/`switch_to_routing_in_dirs`/`check_conflicts_dirs` 为带覆盖变体（原无覆盖入口移除，app.rs 全改 `_dirs` 变体）；`SwitchApp::config_dirs()` 从 store 读 `settings.config_dirs`；`apply_switch`/`write_provider`/`startup 冲突扫描`/`toggle_routing`/`退出写回直连` 均传 `config_dirs`，使 live 切换/冲突检测/路由写回尊重用户配置目录覆盖。单测 `config_dir_override_moves_plan_path`（计划路径落到覆盖目录）。
  `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 全绿（ns-switch 74、ns-store 22、ns-proxy 网络单测经授权验证通过）。**验证受限**：GPUI 自绘 canvas，需用户手动启动 app 设置自定义配置目录后真实切换一次并核对 live 文件落到覆盖目录。

- 2026-11-11（续63）：**对比 cc-switch 全功能实测 + 两处缺陷修复**。
  - **全功能实测**（cc-switch 4.0.20 本机运行于代理模式，live 配置指向 `127.0.0.1:15721`）：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` **250 通过/0 失败**；新增 2 个产品级单测——`every_preset_switches_through_engine`（真实预设表 706 条逐工具 build→switch 引擎→临时 HOME live 文件，核对写入/幂等 noop/无冲突；ClaudeDesktop/Agy 设计上无 live 写入跳过）与 `real_presets_switch_tools_write_key_fields`（Claude/Codex/Gemini/Grok 关键字段落盘 + 首写备份保留原始文件）；真实数据探针：ns-tools 探测 Claude 2.1.322/Codex 0.167.0/Gemini 0.67.0，ns-sessions 列出 Claude 20/Codex 24/OpenCode 24/Pi 7 会话并解析轮次，ns-usage 扫描 Claude 7/Codex 1 会话统计 + models.dev 真实导入 3712 条价，MCP read_tool 7 工具全通 + 写往返保注释，Skills 写往返，store CRUD 往返，代理真实 `bind`/`serve` 把 Anthropic Messages→OpenAI→Anthropic 转换返回 200；单实例深链转发（第二实例退出、主实例存活）；应用启动无 panic/警告日志。
  - **修复一 · 存储路径偏离规范**：`ns-store`/`ns-prompts` 的 `default_data_dir()` 原用 `directories::BaseDirs::config_dir()`，在 macOS 解析为 `~/Library/Application Support/ns-switch`，与 AGENTS.md §1.1.3 规定 `~/.ns-switch/config.json`（及 cc-switch `~/.cc-switch/` 约定）不符——配置实际落到 Application Support。改为 HOME 拼接 `~/.ns-switch`（`NS_SWITCH_HOME` 覆盖仍优先），移除两 crate 与 workspace 的 `directories` 依赖（零警告）；新增单测 `default_data_dir_follows_spec_home_dot_ns_switch`（断言 `~/.ns-switch` 且 `NS_SWITCH_HOME` 优先）。应用重启后配置正确落到 `~/.ns-switch/config.json`（不再写入 Application Support）。
  - **修复二 · Prompts 写回命名节合并误判子标题**：`ns-prompts::merge_edited_sections` 原以任意 `## ` 为分节边界，条目正文自带 `##` 子标题（如 `## 规则`）时正文被截断、手改丢失。改为仅识别已知条目名的节头（`next_known_header` 扫描行首 `## <known-name>`），正文内子标题不再误判；新增单测 `merge_respects_subheadings_inside_entry_body`（正文含子标题手改后库/文件均保留且旧正文不残留）。ns-prompts 9 通过。
  `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 250 通过/0 失败。**验证受限**：GPUI 自绘 canvas + accessibility 树仅窗口控件 + 屏幕录制权限 denied，无法截图核对界面；界面功能经代码级（单测/探针）与启动无 panic 验证。**已修复的存储路径**：`~/Library/Application Support/ns-switch`（空配置）已清理，配置现按规范落 `~/.ns-switch/config.json`；如旧版本曾在 Application Support 留下供应商数据，需手动迁到 `~/.ns-switch/`。

- 2026-11-11（续64）：**路由/聚合模式实测补全**（续63 未覆盖路径）。
  - **路由模式全往返**（临时 HOME，不碰本机 cc-switch live 配置）：真实 Claude 预设 → 直连写入（真实端点+密钥）→ 路由写入（`http://127.0.0.1:15731` + `ns-switch-routing` 占位 key，真实端点被剥离）→ 退出写回直连（还原真实端点、路由地址不残留）；Gemini 路由写 `settings.json` + `.env` 双文件（`GEMINI_BASE_URL=http://127.0.0.1:15732` + 占位 key）；首写备份保留直连原始内容（3 文件）。`ns-live` `claude_routing_patch`/`gemini_routing_settings_patch`/`gemini_routing_env_patch` 均经 `project::*` 顶层导出。
  - **聚合模式**：`aggregation_model_catalog` 合并 2 供应商模型（`deepseek-flash`/`glm-5.2`/`gpt-5`）去重 + `provider_models` 从 meta 提取；Codex 聚合写回 `codex_patch` 落 `model_catalog_json = "codex-aggregate-models.json"` + `model_provider = "custom"` + `[model_providers.custom]`（`wire_api = "chat"`）。`write_codex_model_catalog` 写 `codex-aggregate-models.json` 到 store 目录。
  `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat），`cargo test --workspace` 250 通过/0 失败。**验证受限**：路由/聚合真实启停代理需 app UI 触发（GPUI 自绘 canvas 无法截图），本验证经 `ns-live` 补丁引擎 + 探针覆盖写入语义；代理真实转发已在续63 经 `bind`/`serve` 验证。

- 2026-11-12（续65）：**对比 cc-switch 第八轮：功能/UI 缺口修复（8 项）**。
  - **供应商对话框修复**：名称字段可编辑并持久化（编辑不丢名）；字段恢复改为「精确键优先、模糊次之」并排除 `model_provider` 等协议键（`fields_from_provider_prefers_exact_model_key` 单测），避免 Codex 把 provider 当模型；编辑保存保留 `usage_enabled`/`usage_script`/`api_format`/图标；`✕`/取消统一走未保存守卫；新建对话框打开时重置；选预设回填名称。
  - **每工具配置目录统一**：`Tool::default_config_dir`/`primary_config_path` 修正 Kimi(`.kimi-code`)/Mcode(`.minimax`)/Omp(`.omp/agent`)/GrokBuild(`.grok`)/Claude Desktop（按平台）并为全部工具提供路径；切换引擎、设置页「打开配置目录」、MCP/会话路径共用；`config_dirs_match_writer_paths` 单测。
  - **Claude Desktop 切换落地**：新增 `ns-live/src/desktop.rs` —— 双 `deploymentMode` + `Claude-3p/configLibrary/<profile>.json` + `_meta.json`（`entries[]`/`appliedId`）写入；官方供应商恢复 1p + 清理地板字段 + 移除 profile 条目；`DesktopMetaPatch` 补丁类型；缺凭据/路径时 `LiveWriteError::Invalid` 显式失败（`plan_for_tool_in_result` 走产品路径，不再静默写 0 文件）；`needs_restart` 对 Desktop 为 true；`SwitchOutcome.planned`/`has_no_live_files()` 让 Agy 等无 live 文件的工具显示诚实状态。单测 `claude_desktop_switch_writes_3p_profile_and_restores_official`/`claude_desktop_missing_credentials_fails_loudly`/`agy_reports_no_live_files`，`every_preset_switches_through_engine` 覆盖 Desktop（工具数 ≥12）。
  - **导入当前客户端配置**：`switch_engine::import_current_config` + `ImportedConfig`，支持 Claude/Claude Desktop/Codex/Gemini/GrokBuild（Claude 读 `env`，Codex 读 `model_provider` → `model_providers.<id>.base_url` + `auth.OPENAI_API_KEY`，Gemini 合并 `settings.json` 与 `.env` 且 `.env` 优先）；供应商页新增「从当前配置导入」按钮；`imports_current_config_from_each_switch_tool` 覆盖 5 工具 + 官方模式报错。
  - **用量统计补齐**：模型统计表新增「缓存读」「命中率」列与「合计」行；`cache_hit_rate`（缓存读 / 输入+缓存读）单测 `cache_hit_rate_counts_cache_in_prompt`。
  - **会话阅读增强**：`ns-sessions::round_markdown`（导出复用）；阅读视图新增「复制本轮」「复制整段」（`ClipboardItem`）与「在终端恢复」（执行 `recover_command_for` 的跨平台命令）。
  - **备份管理**：`Store::backups_root`/`manual_backup`（`backups/manual/config-<ts>.json`）/`list_manual_backups`/`restore_manual_backup`（恢复前把当前配置存 `backups/pre-restore/`，非法备份拒绝且不改动）；设置页「备份与环境」新增「立即备份」「打开备份目录」、首写/手动备份分区与恢复按钮，恢复改为**确认浮层**（`backup_restore_pending` + Esc 取消）。单测 `manual_backup_and_restore_roundtrip`（备份/列表/恢复/非法拒绝，ns-store 24 通过）。
  - **连通性延迟与 MCP 同步目标**：供应商「测试连接」改为 `curl -w "%{http_code} %{time_total}"`，状态栏/健康芯片显示 `HTTP <code> · <ms> ms · <url>`；MCP 服务器「同步到…」打开目标工具勾选浮层（默认全选其他工具、全选/全不选、至少一个校验），`MCP_TOOLS` 提升为 `mcp::MCP_TOOLS` 单一来源；`selected_targets` 单测（排除源工具、未勾选、空选）。
  - **顺带清理**：删除重复的旧 `render_switch_confirm`（两个同 id 冲突浮层），overlay 渲染只保留 `render_pending_switch_confirm`。
  `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **266 通过/0 失败**；`cargo build --workspace` 通过；应用实际启动存活 8 秒无 panic/日志；真实 curl 延迟探测 `api.anthropic.com` 返回 `HTTP 403 · 1024 ms`（网络可达、延迟解析生效）。**验证受限**：本机未安装 Claude Desktop（`~/Library/Application Support/Claude`、`Claude-3p` 均不存在），Desktop 真实写入仅经临时 HOME 单测覆盖；GPUI 自绘 canvas + 屏幕录制权限 denied，界面（备份浮层、MCP 目标勾选、复制/恢复按钮、延迟芯片）需用户手动启动 app 核对。

- 2026-11-12（续66）：**对比 cc-switch 第九轮：终端/配置导入导出/环境冲突/图标选择器/分页/卸载确认（6 项）**。
  - **首选终端**：新增 `crates/ns-switch/src/terminal.rs`（`options`/`default_value`/`resolve` + `macos_spec`/`linux_spec`/`windows_spec` 纯函数 + `launch`/`open_at`/`run_command`；7 单测覆盖 AppleScript、Ghostty/WezTerm、GNOME/Konsole/xterm、cmd/WT/PowerShell 参数）。`Settings.terminal`（`#[serde(default)]` + `terminal()`/`Store::set_terminal`，单测 `terminal_roundtrip`）保存选择；设置页通用分区新增「首选终端」pill 行；「打开配置目录」与「在终端恢复会话」改用 `terminal::open_at`/`run_command`（不再硬编码 Terminal）。`ns-sessions::recover_command_for` 相应简化为纯命令（终端包装由界面负责），修正对应单测断言。
  - **全量配置导入/导出**：`Store::export_config_to`（`~` 展开、父目录自动创建、目录路径报错）与 `Store::import_config_from`（UTF-8/JSON/Config 校验 → 当前配置备份到 `backups/pre-import/` → 原子替换 → 重载；非法内容拒绝且不改动），`restore_manual_backup` 复用同一内部实现（`restore_from_file`）；新增 `export_and_import_config_roundtrip`/`expand_path_expands_home_prefix` 单测。设置页「数据」新增「导入 / 导出配置」卡片：路径输入 + 选择文件/选择导出位置（macOS osascript 原生选择器）+ 导出按钮 + 导入按钮 + 导入确认浮层（覆盖 config.json 提示）；导入成功后重新应用全局代理环境并重建托盘菜单。
  - **环境变量冲突检测**：新增 `crates/ns-switch/src/envcheck.rs`（`parse_export` 解析 `export NAME=VALUE`/引号/注释；`shell_config_files` 覆盖 `.zshrc`/`.zprofile`/`.zshenv`/`.bashrc`/`.bash_profile`/`.profile`/`/etc/profile`；`conflicts_for_tool` 按工具前缀匹配 `ANTHROPIC`/`OPENAI`/`GEMINI`+`GOOGLE_GEMINI`/`XAI_API_KEY`+`GROK_DEFAULT_MODEL`；`remove_line` 校验行号与变量名后删行并保留 `.bak`）；3 单测（解析变体、按工具扫描、删行备份与行号不符拒绝）。启动时扫描写入 `env_conflicts`，供应商页横幅追加「环境变量（N）」提示（可忽略），设置页「数据」新增冲突列表（工具/变量/文件:行 + 打开文件 + 删除），删除走确认浮层。
  - **供应商图标选择器**：`ns-presets` 新增 `icons.rs`（`ICONS` 18 个品牌 id/名称/字形、`ICON_COLORS` 10 个配色、`icon_char`/`icon_label`，2 单测），`app.rs::icon_glyph` 改为查表；供应商对话框图标字段下新增字形网格与色板（点选即写入 `dialog_inputs.icon`/`icon_color`，预览同步）。
  - **请求明细分页**：用量页请求明细由固定 20 条改为分页（每页 20，`usage_detail_page` 状态，标题显示总数，上一页/下一页 + 页码），重新扫描时回到第 1 页。
  - **工具卸载确认**：工具页「卸载」不再直接执行，先弹确认浮层（展示 `npm uninstall` 命令、不可撤销提示），确认后才调用 `uninstall_cli`。
  - **顺带修复**：`escape_dialog` 中 `deeplink_pending`/`confirm_delete` 原为空分支（Esc 无法关闭深链确认与删除确认），现真正清除；新增各新浮层的 Esc 关闭分支（配置导入/环境变量删除/工具卸载）；会话阅读「恢复命令」按钮原只把命令写进状态栏，现复制到剪贴板并提示；`DialogFields::with_inputs` 让 ⌘S 保存读取对话框当前输入（此前用打开时的快照，可能丢改动）。
  `cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **281 通过/0 失败**；`cargo build --workspace` 通过；应用实际启动存活 8 秒无 panic/日志输出。**验证受限**：GPUI 自绘 canvas + 屏幕录制权限 denied，设置页终端选择/配置导入导出卡片/环境冲突列表、图标选择器、明细分页、卸载浮层的视觉与交互需用户手动启动 app 核对；本机 shell 配置无供应商变量导出（`~/.zshrc` 等扫描为空），冲突告警仅在存在导出时出现（解析/删除逻辑经单测覆盖）；原生文件选择器仅 macOS 可用（Linux/Windows 手输路径）。

- 2026-12-31（续67）：**UI 像素级对齐 cc-switch v7（外壳 / 供应商页 / 设置页）**（对比源 `cc-switch 4.0.67` `src/index.css` + `Sidebar.tsx` + `AppPageHeader.tsx` + `ModeTabs.tsx` + `ProviderCard.tsx` + `ProviderCardActions.tsx` + `SettingsLayout.tsx`）。
  - **外壳**：移除独立顶栏（cc-switch 无顶栏）；侧栏顶区改为 cc-switch `SidebarTopBar`（44px 红绿灯拖拽条 + 36px 品牌行：logo 20 + 名字 14/600 + 折叠钮 28×28，pl 16 pr 8 mb 8）；侧栏底色改实色 `bg_1`（= `--bg-sidebar`）+ `border-e` `stroke`；侧栏支持**收起图标轨**（macOS 76px，宽 200 展开/76 收起，持久化 `Settings.sidebar_collapsed` + `Store::set_sidebar_collapsed`；展开行 h 28 / mx 8 / w 184 / px 8 / gap 8 / 圆角 6 / 图标 18 / 13px；收起行 mx auto h 32 w 36 居中图标；选中 `bg-selected` + 500 字重，hover `bg-subtle`；分隔线 `mx 16 mt 2 mb 6` / `mx 16 my 6`；底栏两项 compact 均分）。模式标签改 cc-switch `modeTag`（高 18、px 6、圆角全、11/500、`route-soft`/`stack-soft` 软底无描边，选中不显示）。
  - **供应商页**：页头改 cc-switch `AppPageHeader` app 变体（高 52、pl 24 pr 16、gap 20、图标 22 盒 + 标题 16/600 + 副标题 13 fg-3；右侧：搜索图标钮 32×32（quiet）、实心「＋ 添加供应商」（h 32 px 14 13/600）、`⋯` 32×32 → 页菜单 导出/导入/从当前配置导入；项目切换器开启时显示「切换项目…」）；模式页签改 `ModeTabs`（行 min-h 48 px 24 pt 12 gap 16；分段控件 h 36 圆角 10 底 subtle 内边 3 gap 2；段 h 30 min-w 96 px 16 gap 6 圆角 7 13px；选中段抬升 surface 底 + semibold；生效模式文字着色 + 6px 圆点；仅路由工具显示）；搜索框移至模式行右侧（256×32 圆角 6 surface 底 border-strong）；列表容器 px 24 pt 16 pb 48 gap 16、分区标题 12/600 fg-2、卡片间距 8。
  - **供应商卡片**：改 cc-switch 卡片（min-h 58、py 10 pr 12 pl 8、gap 12、圆角 10；非当前 `surface` 底 + `border` 描边 hover `border-strong`；当前按生效模式着色：直连 `direct-soft` + 50% 描边、路由 `route-soft`、聚合 `stack-soft`；拖拽手柄 16×24；图标盒 32×32 圆角 8 透明底 + 描边 + 18px 字形按 `iconColor` 着色；名称 14/500 截断 + 芯片 gap 6（官方/API 格式/故障转移/Coding Plan/在线离线）；副标题 12 fg-2 截断；右侧额度列 + 主操作位 min-w 80 靠右（当前：6px 圆点 + 「使用中/路由中/聚合中」13/500；非当前：▶ 28×28 图标钮）、终端/编辑/更多三个 28×28 quiet 图标钮）。移除卡片「模型」副标题与「当前」强调芯片（cc-switch 无）。
  - **设置页**：进入设置后侧栏整条换成**设置目录**（6 项：通用/应用配置/路由/网络/数据/关于，行样式同导航行）；主区页头 52（标题 18/600）+ 正文 `max-w 760` 居中、px 24 pt 24 pb 40、分节间距 28；卡片容器统一 `rounded 10 / surface 底 / border 描边 / px 16 py 12`。
  - **通用组件**：`widgets::pill` 改 cc-switch `CardChipBadge`（h 18 px 6 圆角全 11/500 软底**无描边**）；`ghost_button` 改 `neutral`（surface 底 + `border-strong` + fg-1 13/500）；`primary_button` 改 `bg-action`（`action_background`）无边框；全局页容器 padding 统一 px 24 pt 16 pb 48 gap 16、页标题 18/600。
  - **主题**：新增 `route_soft/route_text/stack_soft/stack_text`（cc-switch `--route-soft` 等）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告，`cargo test --workspace` **281 通过/0 失败**；应用启动无 panic。**仍待对齐（像素级）**：全局页页头未做成独立 52px 吸顶条（当前在滚动容器内）；设置行未逐项按 `SettingsRow`（min-h 28、gap 16、label 13/500 + description 12 fg-2）重排；状态栏为 ns-switch 自有（cc-switch 无状态栏，用 toast）；图标用字形占位而非 lucide SVG。

- 2026-12-31（续68）：**全局页吸顶页头 + 设置标签/功能开关/应用禁用 + 用量导出 CSV**（对比 cc-switch 4.0.67 第 11 轮）。
  - **全局页统一 52px 吸顶页头**：12 个全局页（用量/工具/项目/账号/工具配置/会话/路由/MCP/Skills/Prompts/通用供应商/应用）改为「外层 `flex_col` + 52px 页头（pl 24 pr 16、border-b stroke、标题 18/600、副标题 13 fg-3、actions gap 8）+ 内部滚动容器（px 24 pt 16 pb 48 gap 16）」结构（对齐 `AppPageHeader` page 变体）；通用供应商页顺带重写为 `primary_button` + 新结构。
  - **设置标签**：设置区 13px 标签统一加 `font_weight(MEDIUM)`（cc-switch `SettingsRow` label 13/500）。
  - **功能开关**（对齐 cc-switch `disabledFeatures`）：`Settings.disabled_features: Vec<String>` + `feature_enabled`/`set_feature_enabled`（Store 同）+ 单测 `feature_toggle_roundtrip`；`page_feature` 映射（routing/mcp/skills/prompts/usage/sessions/accounts）+ `effective_page`（功能关闭时回退供应商页）+ `select_page` 拦截；侧栏全局页按功能过滤；设置 → 通用新增「功能」卡片（7 项 启用/已关闭 切换，行高 px16 py12 + 分隔线）。
  - **应用禁用**（对齐 cc-switch `managedApps`）：`Settings.disabled_apps: Vec<String>` + `tool_enabled`/`set_tool_enabled`（Store 同）+ 单测 `app_toggle_roundtrip`；侧栏应用列表过滤禁用应用；`select_tool` 拦截并状态栏提示；`write_provider` 拒绝写入（不碰其客户端配置）；设置 → 应用配置每行新增「已启用/已禁用」切换按钮。
  - **用量导出 CSV**（对齐 cc-switch Usage Export 的 CSV 形态）：`ns-usage` 新增 `datetime_str`/`details_to_csv`（表头 时间,工具,模型,输入token,输出token，含逗号字段加引号）+ 单测 `csv_export_has_header_and_escapes`；用量页页头新增「导出 CSV」按钮（`export_usage_csv`：系统保存对话框 → 写当前请求明细，空明细/失败状态栏报错）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **284 通过/0 失败**（ns-store 29、ns-usage 19）。**仍待对齐/未实现**：Excel(xlsx) 导出；隐私过滤器（关键词/正则规则）；插件（Plugins）页；设置 `SettingsRow` 逐行重排（当前仅标签字重 + 卡片统一）；全局页页头无图标/搜索槽位；密度（compact/comfortable）切换。

- 2026-12-31（续69）：**隐私过滤器（请求脱敏）+ 卡片拖拽手柄悬停显示**（对比 cc-switch 4.0.67 第 12 轮）。
  - **隐私过滤器引擎**（对齐 cc-switch `proxy::privacy_filter`，本实现为纯正则精简版）：`ns-store::privacy` 新增 `PrivacyCustomRule{pattern,is_regex,placeholder,enabled}` / `PrivacyFilterConfig{enabled,filter_tool_results,custom_rules}` + `redact_text`（命中区间收集→按起点+优先级排序→去重叠单遍重建）+ `redact_request_body`（Anthropic/OpenAI Chat/Responses/Gemini 结构：只改写用户输入、系统提示与可选工具结果，不改工具调用参数/图像/thinking）+ `validate_custom_rule`；内置检测：邮箱/手机号（数字边界）/身份证/银行卡（Luhn）/IPv4（排除回环/未指定/广播）/密钥（sk-、ghp_、gho_、github_pat_、AKIA、xox?-、AIza、JWT、Bearer）；6 单测（PII、密钥、自定义关键词+正则+停用、请求体不改 tool_use/tool_result 默认、关闭即 noop、Luhn）。ns-store 新增 `regex = "1"` 依赖。
  - **代理接线**：`ns-proxy` 依赖 ns-store；`ProxyConfig.privacy: Option<Arc<PrivacyFilterConfig>>` + `.with_privacy(cfg)`；`handle` 解析入站 JSON 后、转换/转发前调用 `redact_request_body`（非 Anthropic 入站且启用过滤时以改写后的 JSON 作为上行体）；新增 `privacy_filter_redacts_before_forwarding` 集成测试（mock 上游捕获请求体，断言邮箱与自定义关键词均被替换为 `[EMAIL]`/`[PROJECT]`）。`routing::ensure_running_with` 新增 `privacy` 参数（`app.rs` 从 store 读取传入）。
  - **设置 UI**：`Settings.privacy_filter` + `Store::privacy_filter`/`set_privacy_filter`；设置 → 网络分区新增「隐私过滤」卡片（对齐 `PrivacyFilterConfigPanel`：总开关、工具结果开关、自定义规则列表+删除、添加表单（匹配内容/占位符/关键词⇄正则切换/添加校验）、预览（命中 N 处 → 脱敏文本））；`SwitchApp` 新增 `privacy_pattern`/`privacy_placeholder`/`privacy_is_regex`/`privacy_preview_input`/`privacy_preview_output`/`privacy_status` 字段。
  - **卡片拖拽手柄悬停显示**：供应商卡片 `.group("provider-card")`，手柄默认 `opacity 0` + `group_hover("provider-card", opacity 1)`（对齐 cc-switch `group-hover:opacity-100`）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **291 通过/0 失败**（ns-store 35、ns-proxy 34）。**仍未实现/差距**：cc-switch 内置规则集为 gitleaks 全量 TOML（本实现为常见密钥形态子集）、内置规则差异化覆盖（`builtin_overrides`）、占位符按语言切换、工具定义说明文字保护等细节；隐私过滤在代理启动时快照，运行中修改需重启路由代理生效（状态栏已提示）。

- 2026-12-31（续70）：**插件页（Plugins，CLI 驱动）+ 功能开关扩展**（对比 cc-switch 4.0.67 第 13 轮）。
  - **插件管理模块**（对齐 cc-switch `services::plugin_manager` 的 CLI 驱动思路，`crates/ns-switch/src/plugins.rs`）：
    - 数据模型 `PluginEntry{id,name,version,marketplace,enabled,description,installed}` / `Marketplace{name,source}` / `PluginsPanel`；支持工具 `PLUGIN_TOOLS = [Claude, Codex]`。
    - Claude Code：`claude plugin list --json [--available]`（兼容数组与 `{installed,available}` 对象）、`install <id> -y`、`uninstall <id> -y`、`enable|disable <id>`、`update <id>`、`plugin marketplace list|add|remove --json`。
    - Codex：`codex plugin list --json`（`{installed:[{pluginId,name,marketplaceName,version,enabled}],available:[]}`）、`plugin add/remove`、`plugin marketplace list|add|remove --json`；启停走 `~/.codex/config.toml` 的 `[plugins."<id>"] enabled` 原位改写（`set_codex_plugin_enabled_in`：已有表替换/插入 `enabled` 行、无表追加、其余内容保留、幂等）。
    - CLI 环境变量随工具注入（`CLAUDE_CONFIG_DIR`/`CODEX_HOME`），stdin 置空避免交互阻塞。
    - 8 单测（Claude 列表+目录、Codex 列表、市场两种 JSON 形态、Codex config.toml 追加/替换/插行/幂等、不支持工具报错、**本机真实 `claude plugin list --json` 调用**）。
  - **插件页 UI**：新增 `Page::Plugins`（`Page::ALL` 15 项；侧栏全局页 12 项，位于 Skills 之后；`page_feature` → `plugins`；`FEATURE_TOGGLES` 扩为 8 项（新增「插件」）；i18n `sidebar.plugins` 4 语言；状态栏快捷键提示）。页头 52px + 工具切换（Claude/Codex）+ 刷新；正文：搜索框 + 安装/添加市场输入（含 `://`/路径判为添加市场，否则安装插件）+ 已安装列表（名称/版本/市场/启用 pill/描述 + 启用·停用/更新(Claude)/卸载）+ 插件市场列表（名称/来源/移除）+ 市场目录（最多 100 条 + 搜索过滤 + 安装）。`load_plugins`/`switch_plugin_tool`/`run_plugin_action` 经 `background_executor().spawn` 后台执行 CLI，完成后自动刷新列表并写状态栏（成功玉色/失败朱色）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **299 通过/0 失败**（ns-switch 102）。**仍未实现/差距**：GrokBuild/Mcode/OpenClaw/Pi/Agy 的插件管理（cc-switch 有各工具子模块）；插件更新需重启提示、命令确认（`NEEDS_TERMINAL_CONFIRM`）、插件目录占用错误码（`PLUGIN_IN_USE`）、插件详情/配置（`plugin configure`）、市场升级整体刷新、Codex 市场 upgrade；GPUI 自绘 canvas，页面视觉需用户手动启动 app 核对。

- 2026-12-31（续71）：**用量导出 Excel（XLSX 多工作表）+ 设置功能行对齐 SettingsRow**（对比 cc-switch 4.0.67 第 14 轮）。
  - **XLSX 导出**（对齐 cc-switch `services/usage_export.rs` 的多工作表 Open XML 工作簿）：`ns-usage` 新增 `xlsx.rs`（`zip` 2 + 手写最小 OOXML：`[Content_Types].xml`/`_rels/.rels`/`xl/workbook.xml`/`xl/_rels/workbook.xml.rels`/`xl/styles.xml`/`xl/worksheets/sheetN.xml`；`inlineStr` 免共享字符串表、数值 `<v>`、XML 转义、列名 A/AA、单表上限 1,048,575 行）+ `usage_workbook(details, stats, daily) -> Vec<u8>`（三工作表：请求明细 / 模型统计 / 每日趋势）+ 3 单测（列名、XML 转义、ZIP 结构与工作表内容断言）。ns-usage 新增 `zip = { version = "2", default-features = false, features = ["deflate"] }` 依赖。
  - **用量页导出按钮**：`SwitchApp::export_usage_xlsx`（合并 `usage_daily_by_tool` 为每日趋势 → `usage_workbook` → 系统保存对话框写 `ns-switch-usage.xlsx`，状态栏反馈「已导出 Excel（N 条明细 / M 模型 / K 天）→ 路径」，空数据/失败朱色）；用量页页头「导出 CSV」旁新增「导出 Excel」。
  - **验证**：用独立探针 crate 生成 `/tmp/probe.xlsx`，Python `zipfile.testzip()` 通过、8 个部件 XML 全部可解析（本机无 openpyxl，未做单元格级回读）；`cargo test --workspace` 302 通过/0 失败。
  - **设置行对齐 SettingsRow**：设置 → 通用「功能」卡片行补 `min_h(28)` + 标签 `min_w_0`（cc-switch `SettingsRow`：`px-4 py-3` 外层 + `min-h-[28px] flex items-center gap-4` 内层，此前行结构已一致）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **302 通过/0 失败**（ns-usage 22）。**仍未实现/差距**：Excel 单元格样式/列宽/表头加粗（当前无样式）、供应商维度工作表（ns-switch 无 provider 维度统计）；设置页其余分区行未逐一按 `SettingsRow` 复核；品牌 SVG 图标、密度切换仍未做。

- 2026-12-31（续72）：**Excel 导出样式/列宽/工具统计表 + 插件市场刷新**（对比 cc-switch 4.0.67 第 15 轮）。
  - **XLSX 增强**（`ns-usage/src/xlsx.rs`）：`Cell::Header`（表头加粗样式 `s="1"`，`styles.xml` 增加第二个字体 `<b/>` 与 `cellXfs[1]` `fontId="1"`）；工作表 `<cols>` 列宽（请求明细 20/10/26/12/12、模型统计 28/10/12/12/14/12、每日趋势 12/10/12/12、工具统计 12/10/12/12）；新增第 4 张工作表「工具统计」（按 `RequestDetail.tool` 聚合请求数/输入/输出，按请求数降序）。测试断言 4 表、表头样式、列宽、样式表加粗字体、工具统计内容。探针生成 `/tmp/probe.xlsx`：9 个部件、`zipfile.testzip()` 通过、全部 XML 可解析。
  - **用量页反馈**：Excel 导出状态栏文案补充「4 工作表」。
  - **插件市场刷新**：`plugins::refresh_marketplaces(tool)`（Claude `plugin marketplace update`、Codex `plugin marketplace upgrade`）+ 插件页页头「刷新市场」按钮；插件安装/更新/启用/停用成功状态栏追加「（重启对应 CLI 生效）」。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **302 通过/0 失败**。**仍未实现/差距**：Excel 冻结首行/筛选器/数字格式（金额/日期类型）；供应商维度工作表；GrokBuild/Mcode/OpenClaw/Pi/Agy 插件管理；插件命令确认/目录占用错误码。

- 2026-12-31（续73）：**Excel 导出完善：冻结首行 / 自动筛选 / 金额格式**（对比 cc-switch 4.0.67 第 16 轮）。
  - `ns-usage/src/xlsx.rs`：每个工作表加 `<sheetViews><sheetView><pane ySplit="1" topLeftCell="A2" state="frozen"/></sheetView></sheetViews>`（冻结表头行）与 `<autoFilter ref="A1:<末列>1"/>`（表头自动筛选）；`Cell::Money`（`s="2"` + `numFmts` 自定义格式 `0.0000`，`cellXfs[2]` `numFmtId=164`）用于模型统计「花费USD」列；修正 XML schema 顺序（`sheetViews → cols → sheetData → autoFilter`，`styles.xml` 中 `numFmts` 置于 `fonts` 之前）；移除不再使用的 `Cell::Float`。
  - 测试断言冻结窗格、自动筛选范围、金额样式与 numFmt；探针 `/tmp/probe.xlsx` 校验 `sheetViews < cols < sheetData < autoFilter` 顺序与 ZIP/XML 合法性（本机无 Excel/openpyxl，未做单元格级回读）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **302 通过/0 失败**。**仍未实现/差距**：日期类型单元格（当前时间为文本）、供应商维度工作表；设置页其余分区行未逐一按 `SettingsRow` 复核。

- 2026-12-31（续74）：**插件管理扩展到 6 工具 + 隐私过滤内置规则覆盖**（对比 cc-switch 4.0.67 第 17 轮）。
  - **插件工具扩展**：`PLUGIN_TOOLS` 扩为 `[Claude, Codex, GrokBuild, Mcode, Openclaw, Pi]`（6 工具）。
    - **Grok Build**：`grok plugin list --json [--available]`（数组 `{status,name,version,marketplace}`：`status=="installed"` 入已装、其余入目录）；启停读/写 `<GROK_HOME>/config.toml` 的 `[plugins] enabled/disabled` 数组（`grok_plugin_lists` / `set_grok_plugin_enabled_in`：保留其余段与键、排序、无段时追加）；`install <id> --trust`、`uninstall`、`update`、`marketplace list|add|remove|update`。测试用 cc-switch 实测 fixture 形状。
    - **MiniMax Code**：`mcode plugin list [--available] --json`（`{installed,available}`，`pluginId`，available 去重已装）；`add/remove/enable/disable <id> --json`；无自定义市场/无单插件更新（显式报错）。
    - **OpenClaw**：`openclaw plugins list --json`（`{plugins:[{id,name,version,description,origin,enabled}]}`）、`plugins marketplace entries --json`（`{entries:[{id,label,version}]}`，市场 `clawhub`）、`plugins install clawhub:<id> --accept-capabilities`、`uninstall <id> --force`、`enable|disable <id>`、`update <id>`、`marketplace refresh`。
    - **Pi**：插件 = `~/.pi/agent/settings.json` 的 `packages`（`PI_CODING_AGENT_DIR` 覆盖）；`parse_pi_packages`（字符串或对象条目；对象且四类资源数组全空 = 停用）；`set_pi_package_enabled_in`（停用 → 对象形式 + `ccSwitchFilters` 存档；启用 → 去空数组、还原存档、仅剩 source 时回字符串）；`pi install/remove/update <source>`；目录走 npm registry `keywords:pi-package` 搜索（`parse_pi_catalog`，id `npm:<name>`）。
    - 插件页 UI：工具页签 6 项；「更新」按钮按工具支持显示（Claude/OpenClaw/Pi/GrokBuild）；「刷新市场」在 Mcode/Pi 隐藏。
    - 测试：新增 8 单测（mcode、openclaw installed/catalog、grok 列表+config 状态、grok config 编辑保内容、pi packages 含停用对象、pi 启停往返保留过滤、pi catalog、**本机真实 `mcode plugin list --json`** 与真实 `~/.pi/agent/settings.json` 读取）。
  - **隐私过滤内置规则覆盖**（对齐 cc-switch `builtin_overrides`）：`ns-store::privacy` 新增 `BUILTIN_RULES`（email/phone/id_card/bank_card/ip/secret）、`PrivacyBuiltinOverride{enabled}`、`PrivacyFilterConfig.builtin_overrides` + `builtin_enabled`/`set_builtin_enabled`；引擎按类门控；单测 `builtin_overrides_disable_categories`；设置 → 网络「隐私过滤」卡片新增「内置规则（点选启停）」芯片行。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **312 通过/0 失败**。**剩余未实现/受限**：Antigravity(Agy) 插件管理；Grok Desktop Agent Plugins 目录合并；隐私过滤 gitleaks 全量规则集；插件命令确认/目录占用错误码；设置页其余分区行复核；品牌 SVG 图标；SSE 真实上游验证；Windows/Linux 自启与 WSL、OAuth 真实授权、OpenClaw 真实会话阅读（需对应平台/凭据/数据）。

- 2026-12-31（续75）：**剩余项补齐：Agy 插件 / Excel 日期类型 / 隐私过滤密钥规则族扩充 / 插件错误映射 / 设置卡片归一**（对比 cc-switch 4.0.67 第 18 轮）。
  - **Agy（Antigravity）插件**：`PLUGIN_TOOLS` 扩为 7 工具（新增 `Agy`，CLI `agy`）；`agy plugin list --json`（数组 `{name,version,description?,source,enabled?}`，本地来源 `antigravity/claude/gemini` 不算市场）；市场目录拉取 gstatic 官方/合作伙伴两份 `marketplace.json`（`parse_agy_catalog`，id `name@marketplace`）；`plugin install <id[@market] >`、`uninstall`、`enable|disable`；无独立更新/市场管理/刷新（显式报错）；2 单测。
  - **插件 CLI 错误映射**：`friendly_cli_error`（对齐 `NEEDS_TERMINAL_CONFIRM` / `PLUGIN_IN_USE`）：含确认/交互提示 → 「需在终端中确认后再试」；含 in use/EBUSY → 「插件目录被占用，请关闭相关进程后重试」；1 单测。
  - **Excel 日期类型**：`Cell::DateTime`（Excel 1900 序列值 `excel_serial` + `numFmt 165 "yyyy-mm-dd hh:mm:ss"` 样式 `s="3"`），请求明细「时间」列改为真日期单元格；测试断言序列值 45244.92 与 numFmt；探针 `/tmp/probe.xlsx` 验证。
  - **隐私过滤密钥规则族扩充**（对齐 gitleaks 常见族，共 27 条正则）：新增 GitHub 多前缀（ghu_/ghs_/ghr_）、AWS Access Key ID/Secret/Session、GitLab glpat-、Slack webhook、Stripe live key、Twilio SK、SendGrid SG.、Mailgun key-、Azure AccountKey、npm_、PyPI、Basic 认证头、PEM 私钥块（`(?s)` 多行）、带口令数据库连接串（postgres/mysql/mongodb/redis/amqp）；新增单测 `redacts_extra_secret_families`（10 种样本）。
  - **设置页卡片归一**：设置分区 5 处 `.gap(10).p(10).rounded(8).panel_a(0.5).stroke_a(0.1)` 统一为 `gap16 / px16 py12 / min_h28 / rounded10 / surface / stroke`（对齐 cc-switch `SettingsRow` 卡片与行）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **315 通过/0 失败**。**剩余受限/未做**：Grok Desktop Agent Plugins 目录合并；品牌 SVG 图标（GPUI 需 AssetSource，待接）；SSE 真实上游验证（需真实供应商凭据）；Windows/Linux 自启与 WSL、OAuth 真实授权、OpenClaw 真实会话阅读（需对应平台/凭据/数据）；Excel 供应商维度表（会话日志无 provider 维度）。

- 2026-12-31（续76）：**品牌 SVG 图标 + Grok Desktop 插件目录合并**（对比 cc-switch 4.0.67 第 19 轮）。
  - **品牌 SVG 图标**（GPUI `AssetSource`）：新增 `crates/ns-switch/assets/icons/*.svg`（18 个品牌：anthropic/openai/google/grok/copilot/api/router/cloud/code/sub/flow/local/mini/kimi/pi/hermes/claw/omp，24×24 描边 SVG，不透明黑色描边由 GPUI 渲染为 alpha 蒙版后按 `text_color` 着色）；新增 `crates/ns-switch/src/assets.rs`（`Assets` 实现 `gpui::AssetSource` 的 `load`/`list`，`icon_svg_path(icon_id)` 查表）；`main.rs` 注册 `Application::new().with_assets(crate::assets::Assets)`；供应商卡片图标盒改为：命中 SVG → `gpui::svg().path(...).size(18).text_color(icon_color)`，未知 id 回退字形；单测 `icon_assets_cover_all_brand_icons` 覆盖全部 `ns_presets::ICONS`。
  - **Grok Desktop 插件目录合并**（对齐 cc-switch grok.rs 的 Desktop Agent Plugins 扫描）：`scan_grok_desktop_in(root, disabled)` 扫描 `~/.cursor/plugins/local/<name>` 与 `cache/<marketplace>/<plugin>/<version>`（取最新版本目录），读 `plugin.json`/`.grok-plugin/plugin.json`/`.cursor-plugin/plugin.json`/`.claude-plugin/plugin.json` 的 name/version/description，id 前缀 `desktop-local:` / `desktop-cache:`，enabled 依据 config.toml `disabled` 列表；`list_installed(GrokBuild)` 合并去重（按 name）；`uninstall(GrokBuild)` 对 `desktop-local:`/`desktop-cache:` 前缀直接删目录；单测 `scans_grok_desktop_plugin_dirs`（临时 HOME 目录验证 local/cache/取最新版本/disabled 生效）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **317 通过/0 失败**。**剩余受限/未做**：Excel 供应商维度表（会话日志无 provider 维度，仅工具维度）；SSE 真实上游验证（需真实供应商凭据）；Windows/Linux 自启与 WSL、OAuth 真实授权、OpenClaw 真实会话阅读（需对应平台/凭据/数据）；品牌 SVG 为简化几何图形（非各品牌官方标志矢量）。

- 2026-12-31（续77）：**OAuth 真实端点修复与真实网络验证 + SSE 增量转发端到端验证**（对比 cc-switch 4.0.67 第 20 轮）。
  - **Codex OAuth device flow 端点修复**（原实现打 `auth.openai.com/oauth/device/code`，实测已 404）：
    - 启动：`POST https://auth.openai.com/api/accounts/deviceauth/usercode` JSON `{client_id}`（真实响应 `{device_auth_id, user_code, interval:"5", expires_at}`）；`build_session` 支持 `interval` 为字符串、`expires_at`（RFC3339）换算 `expires_in`（默认 900）；新增 `rfc3339_to_unix`/`civil_from_days` + 单测 `rfc3339_parsing`。
    - 轮询：`POST https://auth.openai.com/api/accounts/deviceauth/token` JSON `{device_auth_id, user_code}`（403/404 = 待授权继续轮询，410 = 过期）；成功后拿 `authorization_code` + `code_verifier` → `POST https://auth.openai.com/oauth/token` form（grant_type=authorization_code、code、redirect_uri=`https://auth.openai.com/deviceauth/callback`、client_id、code_verifier）换 access_token；新增 `curl_post_json_status` 返回 (状态码, 响应体)。
    - **真实网络验证**（3 个新单测，容忍离线）：`real_copilot_device_flow_returns_user_code`（GitHub device code）、`real_codex_device_flow_returns_user_code`（OpenAI usercode）、`real_xai_device_flow_returns_user_code`（xAI OIDC discovery + device code）——三者在本机均返回真实 user_code/verification_uri（xAI 经 curl 手工复核：`accounts.x.ai/oauth2/device`、expires_in 1800）。
  - **SSE 增量转发端到端验证**（ns-proxy `tests/e2e.rs` 新增 `proxy_streams_sse_incrementally`）：真实 HTTP 流式 mock 上游（立即发第一块，400ms 后发第二块 + [DONE]），代理返回 `text/event-stream`；断言首帧在 350ms 内到达（证明逐块转发而非全缓冲）、且包含 `message_start`/`text:"Hel"`/`text:"lo"`/`message_stop`、总耗时 ≥350ms。ns-proxy e2e 4 项全绿。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **322 通过/0 失败**。**剩余受限项**：Excel 供应商维度表（Claude/Codex/Gemini 会话日志不含 provider 维度，仅工具维度）；Windows/Linux 自启与 WSL 实机注册（需对应平台运行）；OpenClaw 真实会话阅读（本机未安装 openclaw CLI、`~/.openclaw` 无会话数据，解析/CLI 接口经单测覆盖）。

- 2026-12-31（续78）：**OpenClaw CLI 真实环境验证**（本机已安装 OpenClaw 2026.12.25）。
  - 核对插件 CLI 命令与本机 `openclaw --help` 一致：`plugins list --json`、`plugins marketplace entries --json`、`plugins install <clawhub:spec> --accept-capabilities`、`plugins uninstall <id> --force`、`plugins enable|disable <id>`、`plugins update <id>`、`plugins marketplace refresh`；会话命令 `sessions --json`、`transcripts show <id> --json`、`resume` 均存在（`openclaw resume` 为真实命令）。
  - 新增真实 CLI 单测 `real_cli_openclaw_lists_plugins_and_catalog`：调用 `list_installed(Openclaw)` 与 `list_catalog(Openclaw)`，本机返回 80 个内置插件（`plugins[].{id,name,version,description,enabled}` 解析正确）+ 托管市场条目（`entries[]`）；实测 `openclaw plugins list --json` 首项字段 `id/name/version/description/origin/enabled/...` 与解析器一致。
  - **真实网络单测容错**：`real_*_device_flow_returns_user_code`（copilot/codex/xai）由「失败断言错误类型」改为「离线/限流容忍」（网络冒烟不阻断 CI；此前一次运行因网络失败导致 1 项失败）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **323 通过/0 失败**。**验证受限**：本机 `openclaw sessions --json` count=0（`~/.openclaw` 无会话数据、`transcripts list --json` 为 `[]`），OpenClaw 真实会话阅读仍需用户产生会话后核对（`parse_openclaw_session` 对 `{ok:false,error:{...}}` 返回空、对 `messages/entries/turns/items` 数组解析已单测覆盖）。

- 2026-12-31（续79）：**供应商维度 Excel 导出 + OpenClaw 会话 sqlite 回退解析**（对比 cc-switch 4.0.67 第 21 轮）。
  - **供应商维度（Excel 新增 2 表）**：
    - `ns-proxy`：`Upstream` 新增 `provider`（`.with_provider(name)`）；`RequestLogEntry` 新增 `provider`；`RequestLog::record_provider`（`record` 委托空供应商）；`server.rs` `record_log` 接收上游供应商名并在流式/非流式/非 2xx 路径写入；`routing::provider_upstream` 携带 `provider.name`。
    - `ns-usage`：`ProxyLogRow` + `usage_workbook_with_proxy(details, stats, daily, proxy_log)`——代理日志非空时追加「代理请求日志」（时间/工具/供应商/请求模型/实际模型/状态/耗时ms）与「供应商统计」（供应商/请求数/成功数/平均耗时ms）；`usage_workbook` 保持原签名委托空日志。
    - `app.rs::export_usage_xlsx` 从 `routing.request_log.snapshot()` 收集行传入；单测 `workbook_with_proxy_log_adds_provider_sheets`（6 表 + 供应商聚合 2 请求/1 成功/平均 100ms）、`log_records_provider`、`claude_upstream_extraction` 增断言 `u.provider == "88api"`。
  - **OpenClaw 会话 sqlite 回退**：本机 `openclaw agent --local` 失败（未配置模型）后产生真实会话（`sessions --json` count=1，sessionId `462c0508-…`），但 `openclaw transcripts show <id> --json` 报 `transcripts session not found`（会话无 transcript 摘要）——`parse_openclaw_session` 改为：先 CLI，空则回退读 `~/.openclaw/agents/*/agent/openclaw-agent.sqlite` 的 `transcript_events`（`sqlite3 -json` 按 seq 排序），`openclaw_item_to_message` 统一解析（支持 `message` 嵌套、`content` 数组、工具调用 `toolResult`、`model`）；新增单测 `parses_openclaw_sqlite_transcript_events`（临时 sqlite 建表插 3 条 + 其它会话 1 条，断言角色/文本/model/工具）与真实测试 `real_openclaw_lists_and_parses_session`（真实 list+parse 不 panic）。
  - 测试稳定性：`real_cli_openclaw_lists_plugins_and_catalog` 的托管市场条目断言改为容忍离线/限流。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **327 通过/0 失败**。**剩余受限**：Windows/Linux 自启与 WSL 实机注册（需对应平台）；OpenClaw 真实对话内容仍需用户配置模型并产生对话后核对（本机会话无 transcript 事件，sqlite 回退经单测覆盖）。

- 2026-12-31（续80）：**Agy MCP 适配器（补齐 MCP 工具矩阵最后一项）**（对比 cc-switch 4.0.67 `mcp/agy.rs`）。
  - `ns-mcp` 新增 `tools/agy.rs`：路径 `~/.gemini/config/mcp_config.json`（Agy 与 Gemini CLI 共享 `~/.gemini/config`，`GEMINI_CLI_HOME` 可覆盖）；顶层 `mcpServers`；条目用 `command`/`args`/`env`（stdio）或 `url`/`headers`（http），停用写 `disabled: true`（不写 `enabled`/`type`/`serverUrl`）；读取兼容旧写法（`serverUrl` + `type: streamable-http`/`sse`）；写回时保留同条目未知字段（如 `timeout`）与其它顶层键；空文件视为无配置；`validate_doc` 校验顶层对象与 `mcpServers` 为对象。
  - 接线：`McpPaths::agy_mcp` + `config_for(Agy)`；`manager::read_tool`/`write_tool` 加 Agy 分支（13 工具全覆盖，移除不可达 `_` 分支消除 3 处 unreachable 警告）；`mcp::MCP_TOOLS` 扩为 12（新增 Agy），MCP 页工具页签自动出现。
  - 单测 `agy_roundtrip_stdio_remote_and_disable`（stdio 写/读、`disabled:false` 且无 `enabled`/`type`、保留顶层 `extra` 与 `unmanaged`、停用 + 保留 `timeout`、http 写 `url`/`headers`、兼容旧 `serverUrl`、删除）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **328 通过/0 失败**。**剩余受限项**：Windows/Linux 自启与 WSL 实机注册（需对应平台）；OpenClaw 真实对话内容阅读（需配置模型产生对话）；SSE 真实上游凭据验证（端到端增量转发已用流式 mock 上游覆盖）。

- 2026-12-31（续81）：**OpenClaw 真实对话解析验证 + OpenClaw 用量接入 + WSL 工具界面接线**（对比 cc-switch 4.0.67 第 22 轮）。
  - **OpenClaw 真实会话解析**（用户已产生真实对话）：本机 `~/.openclaw/agents/main/agent/openclaw-agent.sqlite` 的 `transcript_events` 有 10 条事件（seq 0-9），含明文 `event_json` 与 zstd 压缩的 `event_zstd`（seq 7），事件类型有 session/model_change/thinking_level_change/custom/custom_message/message。
    - `openclaw_item_to_message` 仅保留 `type=="message"` 事件（跳过 custom/custom_message 等运行时上下文噪声）。
    - `openclaw_sqlite_events` 查询同时取 `event_json` 与 `hex(event_zstd)`，压缩事件经 `hex_decode` + 系统 `zstd -d -c -q` 解压后解析（无 zstd 时跳过）。
    - `openclaw_sqlite_session_info` 补全会话 `message_count` 与标题（首条 user 消息前 40 字，CLI 摘要缺 title 时回退）；真实解析结果：`hello`（user）+ 助手回复（assistant），标题 `hello`，2 条消息。
    - 单测：`parses_openclaw_sqlite_transcript_events`（加 session/custom/custom_message 噪声行断言被过滤）、`openclaw_zstd_event_decompressed`（zstd 压缩→解压往返 + hex 往返）、`real_openclaw_lists_and_parses_session`（真实数据角色/文本校验）。
  - **OpenClaw 用量接入**：`ns-usage` 新增 `parse_openclaw_usage`（纯函数，解析 `openclaw sessions --json` 的 `sessions[].{model,inputTokens,outputTokens,updatedAt}`，跳过零 token 与 archived；每会话计 1 次请求；按模型聚合 + 花费）、`scan_openclaw_sessions`/`scan_openclaw_details`/`scan_openclaw_daily`（CLI 驱动，`--limit all`）；`app.rs::refresh_session_stats` 合并 OpenClaw 统计/明细/每日，图表工具筛选与请求明细来源列新增 OpenClaw；单测 `parses_openclaw_usage_sessions`/`openclaw_usage_empty_or_invalid_is_empty`。
  - **WSL 工具界面接线**：`ns_tools::wsl_tools()` 原先未接入界面，现 `SwitchApp.wsl_tools` 字段在 `scan_tools` 时探测并写入，工具管理页渲染「WSL 工具」分区（bin/版本/路径；非 Windows 为空不显示）；`project_extras` 的 MCP 快照改为遍历 `crate::mcp::MCP_TOOLS`（12 工具全覆盖）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **331 通过/0 失败**。**剩余受限项（逻辑均已写完，按用户要求暂不验证）**：Windows/Linux 自启实机注册（纯函数与平台分支逻辑已完成）、WSL 实机探测（Windows 分支已完成，本机 macOS 为空不显示）、SSE 真实上游凭据验证（流式 mock 端到端已覆盖）。

- 2026-12-31（续82）：**用量统计多工具扩展（Pi / Omp / OpenCode / Kimi / Mcode / GrokBuild / Hermes）**（对比 cc-switch session_usage_* 第 23 轮）。
  - `ns-usage` 新增扫描（全部返回 `(Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>)`）：
    - **Pi**：`scan_pi_usage` + `parse_pi_flavor` 读 `~/.pi/agent/sessions/**/*.jsonl`（assistant 消息 `usage{input,output,cacheRead}` + `model` + `timestamp`）；**本机真实数据验证**（sensenova-6.9-flash 等模型解析出）。
    - **Omp**：`scan_omp_usage` 复用 Pi 解析读 `~/.omp/agent/sessions/**`。
    - **OpenCode**：`scan_opencode_usage` + `parse_opencode_usage` 读 `~/.local/share/opencode/opencode.db` 的 `session_message`（type=assistant，`data` JSON 的 `model.id`/`time.created`/`tokens{input,output,cache.read}`）；**本机真实数据验证**（deepseek-v4.1-flash-free 等）。
    - **Kimi Code**：`scan_kimi_usage` + `parse_kimi_usage` 读 `~/.kimi-code/sessions/**/wire.jsonl`（`usage.record` 与 `context.append_loop_event` 的 `step.end` usage，字段兼容 input/inputTokens 等）。
    - **Mcode**：`scan_mcode_usage` + `parse_mcode_usage` 读 `~/.minimax/v2/sqlite/runtime-state.sqlite` 的 `local_runtime_token_usage`。
    - **Grok Build**：`scan_grokbuild_usage` + `parse_grok_usage_json`（`~/.grok/agent-host{,-daemon}/sessions/*/usage.json` turns[]）+ `parse_grok_usage_jsonl`（`sessions/archived_sessions/**/updates.jsonl` 的 `turn_completed`）。
    - **Hermes**：`scan_hermes_usage` + `parse_hermes_usage` 读 `~/.hermes/state.db` 的 `messages.token_count` 按会话汇总（无输入/输出拆分，记入 input）。
  - `app.rs::refresh_session_stats` 合并 7 工具统计/明细/每日；图表工具筛选新增 Pi/Omp/OpenCode/Kimi/Mcode/Grok/Hermes 按钮（行改为 `flex_wrap`），请求明细来源列新增对应标签。
  - 单测：`parses_pi_flavor_usage`/`parses_opencode_usage_rows`/`parses_kimi_wire_usage`/`parses_mcode_usage_rows`/`parses_grok_usage_json_and_jsonl`/`parses_hermes_usage_rows`/`real_pi_and_opencode_usage_scan`/`real_hermes_usage_scan`。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **339 通过/0 失败**。**未验证项（逻辑已写完）**：Kimi/Mcode/GrokBuild/Hermes 用量扫描本机无真实会话数据，仅经合成数据单测覆盖；Agy 原生用量文件（cc-switch `agy::native_usage_files`）未接入。

- 2026-12-31（续83）：**Agy 会话阅读与用量接入**（对比 cc-switch `session_manager/providers/agy.rs` / `session_usage_agy.rs` 第 24 轮）。
  - `ns-sessions` 新增 `SessionTool::Agy`：
    - `list_agy_sessions`：扫描 `~/.gemini/antigravity-cli/brain/<id>/.system_generated/logs/transcript_full.jsonl`（桌面版 `~/.gemini/antigravity/brain/<id>/...`），提取标题（首条用户消息前 40 字）/消息数/模型。
    - `parse_agy_transcript`：按 `step_index` 取最后一条（草稿被完成版覆盖）；`USER_INPUT` → user（`<USER_REQUEST>…</USER_REQUEST>` 解包），`PLANNER_RESPONSE` → assistant；`parse_agy_session` 按会话 id 找 transcript；`parse_session` 自动识别 Agy 转录。
    - `recover_command_for("agy")` → `agy --conversation <id>`。
  - `ns-usage` 新增 `parse_agy_usage` / `scan_agy_usage`：扫描 agy transcript 中带 `input_tokens`/`output_tokens`/`cache_read_tokens` 的记录（同 step_index 取最后），按模型聚合 + 花费 + 每日。
  - UI：会话页来源切换/标题/空态图标（⌘）/`open_session_view` 分支新增 Agy；用量页图表筛选与请求明细来源列新增 Agy。
  - 单测：`parses_agy_transcript`（用户输入解包、同 step_index 取最后、模型提取、恢复命令、`parse_session` 自动识别）、`parses_agy_transcript_usage`（草稿覆盖、token 汇总、tool 标签）、`real_agy_usage_scan_no_panic`。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **342 通过/0 失败**。**未验证项（逻辑已写完）**：本机 `~/.gemini/antigravity-cli/brain` 为空（无 agy 会话），Agy 会话与用量扫描仅经合成数据单测覆盖。

- 2026-12-31（续84）：**MCP「导入本机 MCP」发现对话框 + Agy 真实会话验证**（对比 cc-switch `McpDiscoveryImportDialog` 第 25 轮）。
  - **Agy 真实会话验证**（用户已添加会话 `d1a0cbf7-…`）：本机 transcript 含 2 条记录（USER_INPUT `hello`、PLANNER_RESPONSE 回复，`model: deepseek-flash@effort-high`，`input_tokens: 10572`/`output_tokens: 33`，`created_at` 为 RFC3339 字符串）；`list_agy_sessions`/`parse_agy_session` 真实解析通过（标题 `hello`、2 条消息）；修复 `parse_agy_usage` 支持 `created_at` RFC3339 → 毫秒（新增 `rfc3339_to_ms`），真实用量生成每日统计。
  - **MCP 发现导入**：
    - `ns-mcp::manager::discover_unmanaged(current, paths)`：扫描其余 MCP 工具中当前工具尚未纳管的服务器（同名合并来源工具列表）。
    - `McpPanel` 新增 `discover_open`/`discover_list`/`discover_selected`/`discover_query`/`discover_msg` + `open_discover`/`import_discovered`（勾选写入当前工具、保留传输配置、状态反馈）。
    - MCP 页头新增「导入本机 MCP」按钮；`render_mcp_discover_dialog`（宽 560、搜索框、可勾选列表、来源工具与传输类型、取消/导入所选）；Esc 关闭接入。
    - 单测 `discover_unmanaged_lists_servers_from_other_tools`（排除已存在、同名合并 Codex+Gemini、换当前工具发现 Claude 的 a）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告（仅第三方 future-incompat）；`cargo test --workspace` **343 通过/0 失败**。

- 2026-12-31（续85）：**OpenClaw `tools` 策略结构化编辑**（对比 cc-switch `openclaw/ToolsPanel.tsx`）。
  - `toolconfig::OpenClawToolsConfig`（`profile: Option<String>` + `allow: Vec<String>` + `deny: Vec<String>` + `#[serde(flatten)] extra` 保留未知字段如 `alsoAllow`；`from_openclaw_json` 读 `openclaw.json` 的 `tools` 键、`save_to_openclaw_json` 原子写回并保留其余字段；空 allow/deny 不写出）。
  - 工具配置页「代理默认值」旁新增「工具策略」按钮；`render_openclaw_tools_editor` 浮层（Profile 五档 pill：默认/Minimal/Coding/Messaging/Full、Allow/Deny 逗号分隔输入框、状态行、取消/保存）；Esc 关闭。
  - 单测 `openclaw_tools_config_preserves_unknown_and_roundtrips`。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **344 通过/0 失败**。

- 2026-12-31（续86）：**工具页「安装命令」对话框**（对比 cc-switch `apps/InstallCommandsDialog.tsx`）。
  - 工具管理页头新增「安装命令」按钮，打开 `render_install_cmds_dialog`（宽 620）：列出 Claude Code / Codex / Gemini / Grok / Copilot 五工具，每项显示安装命令（`ns_tools::Tool::install_command`）与卸载命令（`uninstall_command`），各带「复制」/「复制卸载」按钮（写剪贴板 + 状态栏反馈「已复制…」）；Esc/关闭按钮关闭。

- 2026-12-31（续87）：**自定义图标库**（对比 cc-switch `IconPicker.tsx`/`CustomIconNameDialog.tsx`「我的图标」）。
  - 新增 `crates/ns-switch/src/custom_icons.rs`：`custom_icon_dir()`（`~/.ns-switch/custom-icons/`，跟随 `NS_SWITCH_HOME`）、`sanitize_id`（字母/数字/`-`/`_`/中文，空格→`-`，限长 64）、`is_valid_id`（防路径穿越）、`list_custom_icons`、`read_svg`、`import_svg(source_path, name)`（校验 `<svg`、原子写入、名称留空取文件名）、`remove_custom_icon`；2 单测（id 清洗/校验、导入/列出/读取/删除往返 + 非 SVG 拒绝）。
  - `assets.rs`：`icon_svg_path` 返回 `Option<String>`，支持 `custom:<id>` → `icons/custom/<id>.svg`；`Assets::load` 对自定义前缀从自定义图标目录读取字节；`main.rs` 注册 `mod custom_icons;`。
  - 供应商对话框 `DialogInputs` 新增 `custom_icon_path`/`custom_icon_name` 输入框；`icon_picker` 增加「我的图标」区（自定义图标 SVG 预览可点选、`×` 删除）与导入行（路径 + 名称 + 「导入 SVG」按钮，导入成功后自动回填 `custom:<id>`）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **346 通过/0 失败**。

- 2026-12-31（续88）：**请求优化器（Thinking 优化 + Cache 断点注入）**（对比 cc-switch `RectifierConfigPanel.tsx` / `thinking_optimizer.rs` / `cache_injector.rs`）。
  - `ns-store`：新增 `OptimizerConfig { enabled(默认 false), thinking_optimizer(默认 true), cache_injection(默认 true) }` + `Settings.optimizer`（`#[serde(default)]` 向后兼容）+ `Store::set_optimizer`/`optimizer()`；单测 `optimizer_config_defaults_and_roundtrip`。
  - `ns-proxy`：新增 `optimizer.rs` —— `apply(body, cfg)`（总开关）、`optimize_thinking`（haiku 跳过 / adaptive 模型注入 `thinking: adaptive` + `output_config.effort=max` + `context-1m-2025-08-07` / legacy 注入 enabled + `budget_tokens = max_tokens-1` + `interleaved-thinking-2025-05-14`）、`inject_cache`（保留已有断点、总数上限 4、tools 末尾 / system 末尾（字符串转数组）/ 最新可缓存消息（跳过 thinking 块）/ 较早 user 锚点）；`ProxyConfig.optimizer` + `with_optimizer`，`handle` 在 Anthropic 入站整流前应用；3 单测（关闭 no-op、thinking 三分支与 budget 提升、cache 上限 4 与幂等）。
  - `routing::ensure_running_with` 新增 `optimizer` 参数并 `.with_optimizer`；`app.rs` 启动代理时从 `store.optimizer()` 传入。
  - 设置 → 路由分区新增「请求优化器（Anthropic 上游）」卡片：优化器总开关 / Thinking 优化 / Cache 断点注入 三行开关（保存到 settings，提示已运行代理需重启生效）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **350 通过/0 失败**。

- 2026-12-31（续89）：**设置页出口 IP 诊断**（对比 cc-switch `settings/IpDiagnostics.tsx` + `services/ip_diagnostics.rs`）。
  - 新增 `crates/ns-switch/src/ip_diag.rs`：`ExitSample{source,ip,latency_ms,error}`、`IpLocation{ip,country,region,city,isp,org,asn}`、`IpReport`；`diagnose(proxy_url)` 经 curl 子进程（`-sS --max-time 8 -L`，可 `-x` 指定代理）采样 `ipv4.icanhazip.com` 与 `api.ipify.org` 并校验 IPv4，再用 `ipwho.is` 解析归属地（`parse_location`）；2 单测（ipwho 解析、IPv4 校验）。
  - 设置 → 网络分区新增「出口 IP 诊断」卡片（位于隐私过滤卡片前）：路由切换（已保存代理 / 自定义代理）+ 自定义 URL 输入 + 「诊断」按钮（后台 `cx.spawn` 执行）+ 采样结果（来源/IP/延迟或失败原因）+ 归属地行（IP · 国家/地区/城市 · ISP · ASN）；状态色按成功/失败。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **352 通过/0 失败**。

- 2026-12-31（续90）：**Codex 官方额度保护**（对比 cc-switch `CodexQuotaProtectionSettings.tsx` + `proxy/codex_quota_protection.rs` 精简版）。
  - `ns-store`：新增 `CodexQuotaProtection { enabled(默认 true), five_hour_threshold(95), weekly_threshold(98) }`（serde 字段名对齐 cc-switch 驼峰 `fiveHourThreshold`/`weeklyThreshold`）+ `validate()`（1..=99）+ `Settings.codex_quota_protection` + `Store::set_codex_quota_protection`/`codex_quota_protection()`；单测 `codex_quota_protection_defaults_validation_and_serde`。
  - `ns-proxy`：新增 `quota.rs` —— `observe(store, key, headers, now)` 解析 `x-codex-primary/secondary-used-percent`、`-reset-at`、`-window-minutes`（300→5h / 10080→周，同窗口取更高读数）按 api_key 记录；`blocked(store, key, cfg, now)` 在读数 300 秒内且窗口未重置时，5h/周用量 ≥ 阈值返回拦截原因；`is_codex_official(provider, base_url)`（含 codex / chatgpt.com / api.openai.com）；2 单测（观察/拦截/过期/窗口重置/关闭开关/周阈值、官方判定）。
  - `ProxyConfig` 新增 `quota_protection` + `with_quota_protection` + `quota_store`（跨请求共享）；`handle` 选上游后对 Codex 官方检查 `blocked` → 403 JSON（记录请求日志），响应到达时 `observe` 响应头；`routing::ensure_running_with` 新增 `quota_protection` 参数并接线。
  - 设置 → 应用配置新增「Codex 官方额度保护」卡片：总开关 + 5 小时阈值 / 周阈值 ± 步进（1-99，保存校验）；`SwitchApp::update_quota_protection` 统一更新。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **355 通过/0 失败**。

- 2026-12-31（续91）：**首次运行「初始设置」选择**（对比 cc-switch `InitialSetupChoices.tsx`）。
  - 欢迎页（`render_welcome`）新增初始设置区：
    - 「选择要启用的应用」：13 个工具勾选按钮（`☑/☐ 名称`，写 `set_tool_enabled`）+「全选」「全不选」（列表限高 150 滚动）；
    - 「选择要启用的功能」：8 个功能开关勾选按钮（写 `set_feature_enabled`）+「全部启用」「仅切换供应商」（仅保留 `providers`，对齐 cc-switch providers-only 预设）；
    - 勾选状态从 `Settings.disabled_apps`/`disabled_features` 实时读取，点击即保存。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **355 通过/0 失败**。

- 2026-12-31（续92）：**诊断日志配置**（对比 cc-switch `LogConfigPanel.tsx`）。
  - `ns-store`：`Settings.log_enabled`（默认 true）+ `Settings.log_level`（默认 `info`）+ `Store::set_log_config`。
  - 新增 `crates/ns-switch/src/logging.rs`：`configure(enabled, level)`（`AtomicBool`/`AtomicU8`）、`log_path()`（`~/.ns-switch/logs/ns-switch.log`）、`log/level_from_str/level_name`、`info/warn/error`（按级别过滤、超过 1 MiB 轮转为 `.old`）；单测 `level_mapping_roundtrip`。
  - 接线：`SwitchApp::new` 初始化日志并记录启动；`apply_switch` 成功/失败记录 info/error；启动配置冲突扫描记录 warn。
  - 设置 → 关于分区新增「诊断日志」卡片：启用开关（写 store + 立即 `logging::configure`）+ 日志级别五档（error/warn/info/debug/trace）pill 选择。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **356 通过/0 失败**。

- 2026-12-31（续93）：**自动更新提示弹窗**（对比 cc-switch `AutoUpdatePrompt.tsx`）。
  - `ns-store`：`Settings.dismissed_update_version`（记录「稍后」的版本）+ `Store::set_dismissed_update_version`。
  - `SwitchApp` 新增 `update_prompt_version`；后台定期检查更新发现新版本且未被「稍后」时写入；`render_update_prompt` 右下角提示卡片（`right 20 / bottom 44 / w 320`）：版本标题、本地路由使用中警告（列出运行中的路由工具，安装会中断请求）、安装状态文案、「稍后」（持久化版本并关闭）、「下载并安装」（复用 `update::download_and_install`，安装中防重复点击）；欢迎页/更新说明显示时不弹出；根渲染接入。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **356 通过/0 失败**。

- 2026-12-31（续94）：**Hermes 记忆面板增强**（对比 cc-switch `hermes/HermesMemoryPanel.tsx` + `hermes_config.rs`）。
  - **修复路径**：`toolconfig` 的 Hermes 记忆文件由 `~/.hermes/memory/{MEMORY,USER}.md` 改为 `~/.hermes/memories/{MEMORY,USER}.md`（与 Hermes 实际约定一致）。
  - `toolconfig` 新增 `HermesMemoryKind`（`file_id`/`config_key`：`memory_enabled`/`user_profile_enabled`）、`HermesMemoryLimits`（默认 2200/1375/true/true）、`parse_hermes_memory_limits`（解析 `config.yaml` 的 `memory` 段，缺省/非法回退默认）、`hermes_memory_limits()`、`set_hermes_memory_enabled(kind, enabled)`（保留 `memory` 段其余字段与 config.yaml 其他内容，原子写）；单测 `parses_hermes_memory_limits_and_defaults`。
  - 工具配置页新增「Hermes 记忆」分区：两份记忆行显示字符数/预算（超出预算朱色提示「Hermes 加载时会截断」）、启用/停用切换、编辑按钮（复用文件编辑器）；`ns-switch` 新增 `serde_yaml = "0.9"` 依赖。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **357 通过/0 失败**。

- 2026-12-31（续95）：**OpenClaw 工作区文件清单与路径修正**（对比 cc-switch `workspace/WorkspaceFilesPanel.tsx` + `commands/workspace.rs`）。
  - `toolconfig::files()` 的 OpenClaw 文件由 2 个（`~/.openclaw/AGENTS.md`、`SOUL.md`，路径错误）改为 `~/.openclaw/workspace/` 下完整 9 个白名单文件：AGENTS.md / SOUL.md / USER.md / IDENTITY.md / TOOLS.md / MEMORY.md / HEARTBEAT.md / BOOTSTRAP.md / BOOT.md（id：`openclaw-agents`/`-soul`/`-user`/`-identity`/`-tools`/`-memory`/`-heartbeat`/`-bootstrap`/`-boot`），加 openclaw-config 与 hermes-memory/user 共 12 项。
  - 单测 `files_list_includes_both_tools` 扩展断言 9 个工作区文件存在且路径位于 `.openclaw/workspace`。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **357 通过/0 失败**。

- 2026-12-31（续96）：**Skills 仓库管理**（对比 cc-switch `skills/RepoManagerPanel.tsx` + `commands/skill.rs` 仓库发现）。
  - `ns-store`：`SkillRepo { owner, name, branch, enabled }`（`url()` 生成 GitHub URL）+ `Settings.skill_repos`/`skill_repo_token` + `Store::add_skill_repo`（去重）/`remove_skill_repo`/`set_skill_repo_enabled`/`set_skill_repo_token`。
  - `ns-skills::manager`：`RepoSkill { name, description, repo_url }`、`clone_repo`（分支候选：配置分支 → main → master；token 注入 `https://x-access-token:<token>@github.com/...`）、`list_repo_skills`（扫描 `skills/*/SKILL.md` 解析 name/description 排序去重）、`install_from_repo`（按目录名或 SKILL.md name 匹配技能安装并记录 `repo_url`）；单测 `list_repo_skills_and_install_from_repo`（本地 git 仓库：发现 2 技能、安装 beta、未知技能报错）。
  - Skills 页头新增「仓库」按钮；`render_skills_repo_dialog` 对话框（宽 640）：添加仓库（owner/name/branch + 添加）、仓库列表（启用/停用、删除）、私有仓库 Token 输入 + 保存令牌（已保存 pill）、「发现技能」（遍历启用仓库，显示识别数/失败原因）、发现结果列表（名称/描述 + 安装按钮，安装到 Claude/Codex/Gemini 并刷新列表）；Esc 关闭。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **358 通过/0 失败**。

- 2026-12-31（续97）：**提示词「复制到其他应用」**（对比 cc-switch `PromptCopyDialog.tsx`）。
  - `ns-prompts::store::PromptStore::copy_entry(from, name, targets)`：复制条目到目标工具，各自存为独立条目、`enabled=false`、`updated_at=0`；目标已有同名条目跳过；返回实际复制数量。
  - `PromptsPanel` 新增 `copy_open`/`copy_source`/`copy_targets`/`copy_msg` + `open_copy`（默认勾选非当前工具、非 Hermes 且目标无同名条目，与 cc-switch 默认策略一致）+ `confirm_copy`（调用 `copy_entry`，反馈「已复制到 N 个应用（独立条目、未启用）」）。
  - Prompts 行新增「复制到」按钮；`render_prompt_copy_dialog`（宽 480：标题/说明/目标勾选/消息/取消/复制）；Esc 关闭。
  - 单测 `copy_entry_creates_disabled_independent_entries`（跳过同名、独立未启用、不覆盖目标、重复复制 0、重开持久化）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **359 通过/0 失败**。

- 2026-12-31（续98）：**工具升级确认对话框**（对比 cc-switch `ToolUpgradeConfirmDialog.tsx`）。
  - `SwitchApp` 新增 `upgrade_confirm: Option<Vec<ns_tools::Tool>>`；工具页「升级」（已安装时）与「全部升级」改为弹出 `render_upgrade_confirm_dialog`（宽 560）：标题（确认升级 N 个工具）、影响提示（全局 npm 安装替换当前版本）、待升级工具列表（名称 + 安装命令）、取消 / 确认升级（确认后逐个 `install_cli`）；「安装」（未安装）仍直接执行；Esc 关闭。

- 2026-12-31（续99）：**Skills 备份与恢复**（对比 cc-switch `SkillRestoreDialog.tsx`）。
  - `ns-skills::manager`：`SkillBackup { id, name, created_at }`、`backup_root()`（`~/.ns-switch/backups/skills/`，跟随 `NS_SWITCH_HOME`）、`backup_skill(tool, paths, name)`（递归复制技能目录 + `meta.json`）、`list_skill_backups`（新→旧）、`restore_skill_backup(id, paths, targets)`（解析 SKILL.md 写回目标工具，拒绝路径穿越）、`delete_skill_backup`；`remove_tool` 删除前自动备份；`tools::parse_skill_dir` 暴露解析函数；单测 `skill_backup_and_restore_roundtrip`。
  - Skills 页头新增「备份」按钮；`SkillsPanel` 新增 `backup_open`/`backup_list`/`backup_msg` + `open_backups`/`restore_backup`（恢复到 Claude/Codex/Gemini）/`delete_backup`；`render_skill_backup_dialog`（宽 600：备份列表名称/时间戳 + 恢复/删除 + 消息 + 关闭）；Esc 关闭。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **360 通过/0 失败**。

- 2026-12-31（续100）：**设置页整流器配置 UI**（对比 cc-switch `RectifierConfigPanel.tsx` 的 Thinking/媒体策略）。
  - 设置 → 路由分区每工具行新增整流器控件（行改为可换行布局）：整流器 开/关（`rectify_enabled`）、Thinking 支持/剥离（`rectify_thinking`）、图像策略循环（保留/丢弃/文本占位，`rectify_image`）；新增 `SwitchApp::update_routing(tool, f, cx)` 统一保存并提示「已运行的路由代理需重启后生效」。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **360 通过/0 失败**。

- 2026-12-31（续101）：**配额消耗节奏（pace）徽标**（对比 cc-switch `quota/quotaPace.ts` + `QuotaPaceBadge.tsx`）。
  - `ns-usage::pace`：`QuotaPaceStatus`（宽裕/正常/偏快/极快）、`QuotaPace { status, marker_percent, elapsed_percent, delta_percent, runs_out_at }`、`compute_quota_pace(left_percent, reset_at, window_secs, now)`（±2% 正常、+20% 极快、按平均速度推算用完时刻）、`duration_short`、`pace_badge_text`（偏快/极快且 ≥1 分钟时显示「约 X 用完」）、`infer_window_secs`（coding/token plan → 5h、Gemini → 1d）；`Usage` 新增 `window_secs: Option<i64>`（`#[serde(default)]`，脚本输出支持 `windowSecs`/`window_secs`/`window`），Gemini 配额置 86400；4 单测。
  - 用量页卡片与供应商卡片额度列新增节奏徽标（`quota_pace_badge` + `pace_chip`：宽裕/正常玉色、偏快金色、极快朱色）；单测 `quota_pace_badge_from_usage`。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **365 通过/0 失败**。

- 2026-12-31（续102）：**Claude / Codex 官方订阅配额查询**（对比 cc-switch `services/subscription.rs`）。
  - `ns-usage::subscription`：`QuotaTierLine { name, utilization, resets_at, window_secs }`；`parse_claude_usage`（顶层 `five_hour`/`seven_day`/`seven_day_opus`/`seven_day_sonnet` + 新版 `limits[]`（`percent` + 模型名））、`parse_codex_usage`（`rate_limit.primary_window`/`secondary_window`，0% 未开始窗口不返回重置时间）；`read_claude_oauth_token`（`~/.claude/.credentials.json` → `claudeAiOauth.accessToken`）、`read_codex_oauth_creds`（`~/.codex/auth.json` → `tokens.access_token` + `account_id`）；`query_claude_usage`（GET `api.anthropic.com/api/oauth/usage`，`anthropic-beta: oauth-2025-04-20`）、`query_codex_usage`（GET `chatgpt.com/backend-api/wham/usage`，`ChatGPT-Account-Id`）；`tiers_to_usage`（取利用率最高档折算 Usage，保留重置时间与 `window_secs` 供 pace 徽标）；3 单测。
  - `query_usage` 接线：Claude / Codex 官方供应商且未配置自定义脚本时自动查 OAuth 订阅配额（无凭据回退「未配置用量脚本」）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **368 通过/0 失败**。

- 2026-12-31（续103）：**Coding Plan 套餐配额查询（Kimi / 智谱 / MiniMax / ZenMux）**（对比 cc-switch `services/coding_plan.rs`）。
  - `ns-usage::coding_plan`：`CodingPlanProvider`（Kimi / ZhipuCn / ZhipuEn / MiniMaxCn / MiniMaxEn / ZenMux）+ `detect_provider(base_url)`（按域名与路径识别，按量入口不命中）；`parse_kimi_usages`（`limits[].detail` + 顶层 `usage`（新套餐无 `limit_7d` 时忽略）+ `usages.limit_5h/limit_7d/limit_month_total/limit_month_code` 的 `used_ratio`/`reset_time`）、`parse_zhipu_quota`（`TOKENS_LIMIT`/`CREDIT_LIMIT`，`unit=3` 5h、`unit=6` 周、无 unit 按重置时间兜底）、`parse_minimax_remains`（`general` 条目 5h/周桶，`current_weekly_status` 3 跳过）、`parse_zenmux_quota`（`quota_5_hour`/`quota_7_day`）；`query_coding_plan_quota`（curl GET：Kimi `/coding/v1/usages`、智谱 `/api/monitor/usage/quota/limit`（无 Bearer）、MiniMax `/v1/api/openplatform/coding_plan/remains`、ZenMux）、`query_coding_plan_usage`（折算 Usage 带窗口供 pace）；4 单测。
  - `query_usage` 接线：无自定义脚本时按 `base_url` 识别编程套餐供应商并用提取的 API key 自动查配额；新增 `SwitchApp::provider_api_key`（settings_config 递归关键字提取）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **372 通过/0 失败**。

- 2026-12-31（续104）：**GitHub Copilot 官方配额查询**（对比 cc-switch `commands/provider.rs` Copilot 分支）。
  - `ns-usage::copilot`：`read_copilot_token`（`~/.config/github-copilot/hosts.json` → `github.com.oauth_token`）、`copilot_usage_to_usage`（`quota_snapshots.premium_interactions.{entitlement,remaining}` → total/used/remaining，`quota_reset_date` 日期转 Unix 秒，unit `premium`）、`query_copilot_usage`（curl GET `api.github.com/copilot_internal/user`，带 Copilot Chat UA/Editor-Version 头）；2 单测。
  - `query_usage` 接线：无自定义脚本且供应商名/ID 含 copilot 时读本机 token 自动查询。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **374 通过/0 失败**。

- 2026-12-31（续105）：**备份存储占用概览与旧备份清理**（对比 cc-switch `BackupStorageSection.tsx`）。
  - `ns-store::Store`：`backup_storage_buckets()`（遍历 `backups/` 一级目录统计文件数与字节数，按大小降序）、`prune_backups(older_than_days)`（删除早于 N 天的文件并清理空目录，保留 `skills/` 技能备份）；`BackupBucket { name, files, bytes }` + 单测 `backup_storage_buckets_and_prune`（构造手动/首写/技能备份、改 mtime 为 10 天前、断言只删旧文件且 skills 保留）。
  - 设置 → 数据「备份与环境」卡片新增「备份存储占用（N 组，合计 X）」分组明细 + 「清理 30 天前备份」按钮（`backup_status` 反馈）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **375 通过/0 失败**。

- 2026-12-31（续106）：**用量「导出数据」对话框**（对比 cc-switch `UsageExportDialog.tsx`）。
  - `SwitchApp` 新增 `usage_export_open`/`usage_export_format`（xlsx/csv）/`usage_export_scope`（range/all）；用量页头导出按钮改为单个「导出数据」打开 `render_usage_export_dialog`（520 宽：格式卡片 Excel/CSV + 范围卡片 当前日期范围/全部数据 + 取消/导出，选中金色描边）；`export_usage_from_dialog` 按范围过滤明细（`filter_usage_details_by_days`：days=0 不过滤，否则保留最近 N 天，含单测）后调用 `export_usage_xlsx_with`/`export_usage_csv_with`（原 `export_usage_xlsx`/`export_usage_csv` 重构为带明细参数版本）；Esc 关闭。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **376 通过/0 失败**。

- 2026-12-31（续107）：**models.dev 定价选择器**（对比 cc-switch `ModelsDevPickerDialog.tsx`）。
  - `ns-usage::pricing`：`ModelsDevModel { id, name, price }` / `ModelsDevProvider { id, name, models }`、`parse_models_dev_catalog`（纯函数：解析 `api.json` 提供商 → 模型，跳过无 cost 条目、模型 id 小写化、按提供商名排序）、`fetch_models_dev_catalog`（curl 下载）；单测 `parses_models_dev_catalog`。
  - 设置 → 数据 自定义定价卡片新增「选择模型导入」按钮 → `render_modelsdev_picker_dialog`（600 宽：搜索框 + 筛选按钮、状态行、可滚动列表最多 150 条（提供商·模型 id / 模型名 / 价格）、点击勾选、全选当前筛选 / 清空已选 / 取消 / 导入选中）；`open_modelsdev_picker`（首次打开后台拉取目录）、`import_selected_modelsdev`（勾选模型写入自定义定价表并关闭）；Esc 关闭。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **377 通过/0 失败**。

- 2026-12-31（续108）：**Codex 会话压缩开关与会话占用**（对比 cc-switch `CodexAuthSettings.tsx` / `services/codex_session_compression.rs`）。
  - 新增 `crates/ns-switch/src/codex_session.rs`：`FEATURE_KEY = local_thread_store_compression`、`codex_config_path()`、`feature_enabled`（识别 `key = true` 与 `{ enabled = true }`）、`patch_feature`（按行编辑保留注释/键序：开启在 `[features]` 内加键或追加节，关闭删行）、`is_enabled`/`set_enabled`（原子写）、`sessions_disk_usage`（`sessions/` + `archived_sessions/` 递归字节数）、`format_bytes`；3 单测。
  - 设置 → 应用配置新增「Codex 会话」卡片：会话压缩开关 pill + 「切换」按钮（写入 `~/.codex/config.toml`）+ 会话目录占用；进入设置页刷新占用（`codex_session_usage`）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **380 通过/0 失败**。

- 2026-12-31（续109）：**Pi 原生提示词资源**（对比 cc-switch `PiNativePromptResources.tsx`）。
  - `ns-prompts::pi`：`PiSystemFile`（SYSTEM.md / APPEND_SYSTEM.md）、`agent_dir`（`PI_CODING_AGENT_DIR` 优先，否则 `~/.pi/agent`）、`read_system_file`/`write_system_file`、`PiPromptTemplate { slug, description, body }`、`is_valid_slug`（1–64 小写字母/数字/-/_）、`parse_template`/`render_template`（可选 `description:` frontmatter）、`list_templates`、`save_template`、`delete_template`；2 单测。
  - Prompts 页头新增「Pi 提示词资源」按钮 → `render_pi_resources_dialog`（640 宽：SYSTEM.md/APPEND_SYSTEM.md 切换 + TextArea 编辑 + 保存、模板列表（编辑/删除）、新建模板表单（slug/描述/正文 + 保存模板）、状态、关闭）；`open_pi_resources`/`pi_res_switch_kind`/`save_pi_system_file`/`edit_pi_template`/`new_pi_template`/`save_pi_template`/`delete_pi_template`；Esc 关闭。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **382 通过/0 失败**。

- 2026-12-31（续110）：**年度报告**（对比 cc-switch `usage/annual-report/`）。
  - `ns-usage::annual`：`AnnualReport`（总请求/输入/输出 Token、活跃天数、最长连续、模型数/工具数、峰值日、最常用模型/工具、夜间（0–5 点）/清晨（5–9 点）/周末请求、缓存读 Token、12 个月分布、徽章）、`AnnualBadge { id, label, desc }`、`build_annual_report(year, details, cache_read_tokens)`（按年份过滤、最长连续活跃天数、9 类徽章：Token 巨鲸/常驻用户/连击达人/模型品鉴家/模型尝鲜者/多工具玩家/夜猫子/早起鸟/缓存大师/峰值之日）、`available_years`、`current_year`；`session.rs` 的 `date_str`/`days_from_civil`/`civil_from_days` 改 `pub(crate)`；单测 `builds_annual_report_with_badges`。
  - 用量页头新增「年度报告」按钮 → `render_annual_report_dialog`（700 宽可滚动：年份 pill 切换、统计卡片网格、12 月 Token 柱状分布、徽章列表、关闭）；Esc 关闭。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **383 通过/0 失败**。

- 2026-12-31（续111）：**额度显示口径切换**（对比 cc-switch `useQuotaDisplay` / `UsageDisplaySection`）。
  - `ns-store::Settings` 新增 `quota_display`（`left`=剩余优先 / `used`=已用优先，`#[serde(default)]`）+ `quota_display_used()` + `Store::set_quota_display_used(used)`；单测 `quota_display_mode_roundtrip`。
  - 应用三处：供应商卡片额度列（已用模式显示 `total · 已用 X`，否则 `total · 剩 Y`）、用量页卡片（已用模式顺序为 已用→剩余，否则 剩余→已用）、托盘用量脚注（已用模式 `已用 X/Y`）；用量页头新增「口径：剩余/已用」切换按钮持久化。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **384 通过/0 失败**。

- 2026-12-31（续112）：**用量页代理请求统计（按供应商）**（对比 cc-switch `ProviderStatsTable`）。
  - `ns-usage::provider_stats`：`ProviderStatRow { provider, requests, success, failed, avg_elapsed_ms, models, tools }` + `success_rate()`；`aggregate_provider_stats(&[ProxyLogRow])`（空供应商记「（未知）」，按请求数降序/名称升序）；单测 `aggregates_by_provider`。
  - 用量页新增「代理请求统计（按供应商）」区块（`render_provider_stats_section`：供应商/请求/成功率（≥95% 玉、≥80% 金、否则朱）/平均耗时/模型数/工具数，取前 50，空态提示）；数据源为本地路由 `RequestLog` 快照。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **385 通过/0 失败**。

- 2026-12-31（续113）：**会话多选批量删除**（对比 cc-switch 会话多选与批量删除）。
  - `SwitchApp` 新增 `session_selected: BTreeSet<String>`（已选会话路径）与 `session_batch_delete: Option<Vec<String>>`（批量删除确认列表）；`load_sessions` 刷新时清空选择。
  - 会话行左侧新增多选勾选（☐/☑）；页头在有选中时显示「清空选择（N）」「删除选中（N）」；批量确认浮层（400 宽：「删除 N 个会话？」+ 不可撤销说明 + 取消/确认删除，确认后逐个 `delete_session`、清空选择并刷新）；Esc 关闭单删/批删确认浮层。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **385 通过/0 失败**。

- 2026-12-31（续114）：**MCP 跨工具矩阵**（对比 cc-switch `AppMatrix`）。
  - `ns-mcp::manager::matrix(tools, paths)`：按工具读取 MCP 服务器并汇总为「服务器名 → 各工具是否存在」布尔列（按名排序）；单测 `matrix_marks_presence_per_tool`。
  - `McpPanel` 新增 `matrix` 字段并在 `load` 时刷新；MCP 页新增「跨工具矩阵（N 个服务器）」区块（服务器列 + 12 工具列 ✓/·，横向可滚动）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **386 通过/0 失败**。

- 2026-12-31（续115）：**用量显示设置**（对比 cc-switch `src/components/usage/UsageDisplaySection.tsx` + `format.ts`）。
  - `ns-store::Settings` 新增 `usage_currency`/`usage_exchange_rates`/`usage_rate_source`/`usage_auto_rates`/`usage_rate_fetched_at`/`usage_sidebar_today`（Option：None=默认金额，Some(空)=不显示）/`usage_request_columns`/`usage_trend_chart`；`Store::set_usage_display`、`Store::set_usage_auto_rates`；单测 `usage_display_settings_roundtrip`。
  - `ns-usage::display`（新模块）：`DISPLAY_CURRENCIES` 8 币种、`default_exchange_rate`、`currency_symbol`、`MoneyDisplay`（`resolve` 自动/手填/兜底 + `format`/`compact`/`short` 千位分隔与日元韩元少两位、极小金额两位有效数字）、`resolve_sidebar_today`、`resolve_trend_chart_type`、`column_visible`、`should_refresh_rates`、`parse_er_api_rates`/`parse_floatrates_rates`/`fetch_auto_rates`（curl 主源 open.er-api.com 退 floatrates.com）、`format_tokens_compact`、`TodayStats`；6 单测。
  - 用量页头「显示设置」对话框（币种 pill / 汇率来源手动·自动 + 立即获取 / 手填汇率 / 侧栏今日最多 2 项 / 趋势图柱形·曲线面积 / 请求日志 4 列显隐）；金额统计按显示币种格式化；侧栏用量导航行尾注「今日」摘要（金额/Token/请求数/命中率，`sidebar_nav_row_trailing`）；请求明细按列显隐；趋势图支持面积图样式（无间隙填充 + 顶部描边）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **393 通过/0 失败**。

- 2026-12-31（续116）：**Skills「存储与同步」对话框**（对比 cc-switch `src/components/skills/SkillsStorageSheet.tsx`）。
  - `ns-store::Settings` 新增 `skill_storage_location`（per_tool / unified）+ `skill_sync_method`（auto / symlink / copy）+ `Store::set_skill_storage`（unified 时同步 `shared_skills`）；单测 `skill_storage_settings_roundtrip`。
  - `ns-skills::manager::migrate_storage(target, paths, tools)`：unified → 各工具目录技能复制到 `~/.agents/skills` 并从原目录移除（同名去重；Codex 目录本身即统一目录故跳过）；per_tool → 统一目录技能复制到各工具目录并移除统一目录副本；单测 `migrate_storage_roundtrip_between_per_tool_and_unified`。
  - `SkillsPanel` 新增 `storage_open`/`storage_location`/`storage_sync`/`storage_confirm`/`storage_msg` + `open_storage`/`migrate_storage_to`；Skills 页头新增「存储与同步」按钮；对话框（560 宽：存储位置单选 + 目标目录与已安装数 + 移动并切换/打开目录 + 同步方式单选即时保存 + 状态）；「移动并切换」确认浮层（420 宽：迁移数量、原目录移除与自动备份说明、取消/确认移动）；打开目录按平台调用 open/explorer/xdg-open；Esc 关闭确认/对话框。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **395 通过/0 失败**。

- 2026-12-31（续117）：**会话正文全文搜索**（对比 cc-switch `sessionContentSearchEnabled` 会话内容检索）。
  - `ns-sessions::search_session_contents(sessions, query)`：读取会话文件内容做大小写不敏感子串匹配，返回命中路径集合；单测 `search_session_contents_finds_query_in_body`。
  - `ns-store::Settings.session_content_search`（默认关）+ `Store::set_session_content_search`。
  - 会话页头新增「正文搜索：开/关」切换与（开启时）「搜索正文」按钮；后台扫描当前工具全部会话正文，命中路径并入筛选结果（按路径去重、按时间排序），搜索框旁显示扫描状态/命中数量；切换工具或刷新时清空命中。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **396 通过/0 失败**。

- 2026-12-31（续118）：**界面显示开关**（对比 cc-switch `showProviderSearch` / `enableFailoverToggle` 设置）。
  - `ns-store::Settings` 新增 `show_provider_search`（默认开）与 `enable_failover_toggle`（默认关）+ `Store::set_show_provider_search` / `set_enable_failover_toggle`。
  - 供应商页：关闭 `show_provider_search` 时隐藏页头搜索图标与列表搜索框（⌘F 仍可聚焦）；开启 `enable_failover_toggle` 且当前工具支持路由时，页头显示「故障转移：开/关」按钮，点击直接改写该工具 `RoutingConfig.failover` 并在状态栏反馈。
  - 设置 → 通用新增两项开关行（供应商页搜索按钮 / 主页面单独显示故障转移开关）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **396 通过/0 失败**。

- 2026-12-31（续119）：**xAI Grok 官方订阅配额查询**（对比 cc-switch `src-tauri/src/services/subscription_grok.rs`）。
  - 新增 `crates/ns-usage/src/grok.rs`：`grok_auth_path`（`~/.grok/auth.json`，`GROK_HOME` 覆盖）、`parse_grok_auth_json`（OIDC scope `https://auth.x.ai::*` 优先、legacy `https://accounts.x.ai/sign-in` 兜底，取 `key`/`access_token`）、`read_grok_token`；gRPC-web data/trailer 帧解析、通用 protobuf 扫描（varint/fixed32/len 递归 depth<4）、`parse_billing_payload`（百分比路径末段 1 且 0-100 取最浅最早；重置时间优先 `[1,5,1]` 否则最近未来时间；零用量特判 `[1,6,*]`/`[1,8,1]` 周期标记 → 0%）、`grpc_status_message`（16/7 认证失败提示 `grok login`）、`query_grok_quota`（curl POST 空 gRPC-web 帧，头/trailer 读 grpc-status，临时文件清理）、`grok_quota_to_usage`；5 单测（auth 解析、百分比+重置、零用量+裸 protobuf+空响应错误、trailer 与错误文案、Usage 映射）。
  - `query_usage` 在无自定义脚本时按供应商名/ID 含 grok 或 base_url 含 x.ai 识别，读取本机 token 自动查询并写入 `usage`。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **400 通过/0 失败**。

- 2026-12-31（续120）：**Copilot VS Code 扩展模型同步**（对比 cc-switch `src-tauri/src/copilot_vscode.rs` + `targets.rs`）。
  - 新增 `crates/ns-switch/src/copilot_vscode.rs`（`main.rs` 注册 `mod copilot_vscode;`）：
    - `copilot_dir`（`COPILOT_HOME` / `~/.copilot`）、`providers_path`（`COPILOT_PROVIDERS_CONFIG` / `<copilot_dir>/providers.json`）、`load_projected`；
    - `discover_vscode_targets` / `discover_in`：Stable / Insiders 用户目录 + `globalStorage/storage.json` 的 `userDataProfiles`（`useDefaultFlags.languageModels` 与 `builtin/agents` 强制走 user_dir），按路径去重；
    - `project(document)`：校验 `providers.json`（type/wireApi/transport 白名单、hasBearerTokenProvider、azure.apiVersion、secret 引用与 `${apiKey}` 占位符拒绝、重复 wireModel、systemMessage 拒绝、输出/上下文约束校验），按 API 类型补全端点后缀（`/v1/messages`、`/responses`、`/chat/completions`）、鉴权头（x-api-key / Authorization / api-key）与自定义 headers 合并、模型能力字段（toolCalling/vision/maxInputTokens/contextWindow/maxOutputTokens/thinking/streaming/supportsReasoningEffort/adaptiveThinking），分组 `{name:"Copilot CLI · <name>", vendor:"customendpoint", nsSwitchCopilotCli:"<name>", models}`；
    - JSONC 解析（`strip_jsonc_comments` + 去尾逗号）、`merge_groups`（保留非本工具分组、替换本工具分组、同名冲突报错）、`sync_target`（原子写 + 幂等）、`sync_to_targets`（空目标 = 全部已发现）；
    - 6 单测（端点补全、投影与鉴权头、不支持字段拒绝、JSONC 与合并、原子写幂等、profile 发现）。
  - `Settings` 新增 `copilot_vscode_sync` / `copilot_vscode_targets` + `Store::set_copilot_vscode_sync`。
  - 设置 → 应用配置新增「Copilot VS Code 同步」卡片：启用联动开关（开启即触发同步）、发现目标勾选（全选存空列表）、立即同步按钮与状态消息（后台执行）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **406 通过/0 失败**。

- 2026-12-31（续121）：**年度报告海报导出**（对比 cc-switch 年度报告 `PosterPanel.tsx` 导出能力）。
  - 新增 `crates/ns-usage/src/poster.rs`：`render_annual_poster_svg(report)` 生成自包含 SVG 海报（900×1200 墨金配色：标题/6 项统计卡片/12 月 Token 柱状图/6 项关键洞察/年度徽章胶囊/时段分布，XML 转义、千分位）；`export_annual_poster(report, dir)` 写 `ns-switch-annual-<year>.svg`；2 单测（字段与转义、写文件）。
  - `SwitchApp` 新增 `annual_status` 与 `export_annual_poster_now(year, cx)`；年度报告对话框头部新增「导出海报」按钮（导出到桌面目录，不存在则 home），对话框显示导出结果状态。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **408 通过/0 失败**。

- 2026-12-31（续122）：**Codex 统一会话历史**（对比 cc-switch `codex_history_migration.rs` 核心语义）。
  - `ns-live::codex_patch_unified(settings_config, unified_id)`：把 Codex 补丁改写为固定 provider 桶（`model_provider = "<unified>"`，`model_providers` 表仅保留重命名后的单条，保留 base_url/wire_api/requires_openai_auth；官方默认补 `requires_openai_auth` + `api.openai.com`）；2 单测。
  - `switch_engine` 新增 `plan_for_tool_in_result_opts(..., unify_codex)` / `switch_to_in_dirs_opts(..., unify_codex)`（旧入口委托 `false`）；`CODEX_UNIFIED_PROVIDER_ID = "ns-switch"`；`apply_switch` 读取 `Settings.unify_codex_session_history` 传参；新增 `codex_unified_bucket_writes_fixed_provider` 单测（统一写 ns-switch、关闭写回 custom）。
  - 新增 `crates/ns-switch/src/codex_history.rs`（`main.rs` 注册）：`codex_dir`（`CODEX_HOME` 优先）、`bucket_counts`（sqlite3 CLI 查询 `threads.model_provider` 分布）、`migrate_jsonl`（rollout jsonl `session_meta.payload.model_provider` 改写，首次改写前按相对路径备份）、`migrate_dbs`（state DB `threads` 表 UPDATE，首次备份 db 文件）、`migrate_codex_history`（合并两路，返回文件/行/来源桶）、`has_backup`、`restore_codex_history`（还原 jsonl/db 并清理 WAL/SHM）；2 单测（jsonl 迁移/幂等/还原；sqlite 迁移与还原，sqlite3 缺失时跳过）。
  - `Settings.unify_codex_session_history` + `Store::set_unify_codex_session_history`。
  - 设置 → 应用配置新增「Codex 统一会话历史」卡片：固定桶开关、当前会话分桶分布（进入设置页时读取）、「迁移已有会话」「从备份还原」按钮（后台执行，备份根 `backups/codex-history-unify`）与状态消息。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **413 通过/0 失败**。

- 2026-12-31（续123）：**多工具项目级 MCP 扫描**（对比 cc-switch 项目作用域 MCP 能力扩展）。
  - `ns-mcp::manager::scan_project_mcp(dir)`：扫描项目目录内 11 个工具的项目级 MCP 配置（Claude `.mcp.json`、Codex `.codex/config.toml`、Gemini `.gemini/settings.json`、OpenCode `opencode.json`、GrokBuild `.grok/config.toml`、Kimi `.kimi-code/config.toml`、OpenClaw `.openclaw/openclaw.json`、Hermes `.hermes/config.yaml`、Pi `.pi/mcp.json`、Mcode `.minimax/mcp.json`、Omp `.omp/mcp.json`），按 JSON/TOML/YAML 提取服务器名并排序，返回 `(Tool, 路径, 服务器名)`；单测 `scan_project_mcp_finds_multiple_tools`。
  - MCP 页「项目作用域」读取改为调用 `scan_project_mcp`，结果按工具分行显示（`工具 · 相对路径：服务器列表`）与总数；移除仅 Claude/Codex 的旧实现及 `codex_project_mcp_names`（相关 2 旧单测由新单测覆盖）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **412 通过/0 失败**。

- 2026-12-31（续124）：**会话正文搜索增量索引**（对比 cc-switch 会话内容搜索体验增强）。
  - 新增 `crates/ns-sessions/src/content_index.rs`（`lib.rs` 注册）：`ContentIndex`/`IndexEntry`（`mtime_ms` + `size` + `text_lower`，版本号 `INDEX_VERSION`）、`default_index_path`（`NS_SWITCH_HOME` 优先，否则 `~/.ns-switch/session-index.json`）、`load_index`/`save_index`（原子写）、`IndexSearchResult{hits,reused,updated}`、`search_with_index`（按 mtime+大小判断缓存失效，未变更复用、变更重读、不在会话列表的条目清理并写回）；2 单测（复用/失效/清理往返、默认路径文件名）。
  - 应用层 `search_session_contents` 改用 `search_with_index`，状态消息显示「正文命中 N 个会话（索引复用 X，更新 Y）」。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **414 通过/0 失败**。

- 2026-12-31（续125）：**供应商模型列表拉取**（对比 cc-switch `services/model_fetch.rs` 核心能力）。
  - 新增 `crates/ns-switch/src/model_fetch.rs`（`main.rs` 注册）：`FetchedModel{id,owned_by}`、`parse_models_response`（兼容 `data[].id` 与 `models[].slug`/`id`，去重排序，识别 `error.message`）、`models_url`（剥离 `/chat/completions`/`/responses`/`/messages`/`/models` 后缀，末段非版本段补 `/v1` 再拼 `/models`）、`fetch_models`（curl `-sS -m 15`，Anthropic 端点用 `x-api-key` + `anthropic-version`，其余 `Authorization: Bearer`；分离 HTTP 状态码并给出 401/403/404 提示；空列表报错）；2 单测（URL 规则、响应解析）。
  - 供应商添加/编辑对话框：模型输入下方新增「拉取模型」按钮（后台调用 `fetch_models`，状态消息），拉取结果以可滚动模型芯片列表展示（前 80 个，当前模型高亮），点击即回填模型字段；打开新建/编辑对话框时清空结果与消息。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **416 通过/0 失败**。

- 2026-12-31（续126）：**MCP 服务器连通性测试**（对比 cc-switch `services/mcp_connectivity.rs`）。
  - 新增 `crates/ns-mcp/src/connectivity.rs`（`lib.rs` 注册）：`ConnectivityStatus{Connected{protocol,tools},AuthRequired,Failed}`（`label()`/`is_ok()`）、`test_server`/`test_server_with_timeout`：
    - Stdio：spawn 子进程（args/env），写入 initialize + `notifications/initialized` + `tools/list`，读线程 + 超时收集响应，解析协议版本与工具数，结束时 kill；
    - HTTP/SSE：curl POST initialize（`Mcp-Session-Id` 头捕获）→ 401/403 判需鉴权 → 解析 JSON 或 SSE `data:` 行 → 带会话再 POST `tools/list` 统计工具数；
    - WebSocket：curl HTTP Upgrade 握手（101 成功 / 401·403 需鉴权 / 其他失败）；
    - 5 单测（RPC/状态标签、SSE/JSON 提取、缺命令/URL 明确失败、python3 伪服务器 stdio 握手、不存在命令失败）。
  - `McpPanel` 新增 `connectivity` map + `test_connection(name)` / `test_all_connections()`（后台执行）；MCP 页头新增「测试全部」按钮，每行新增「测试」按钮与连通性状态 pill（玉=已连接 / 金=需鉴权 / 朱=失败）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **421 通过/0 失败**。

- 2026-12-31（续127）：**供应商账户余额查询**（对比 cc-switch `services/balance.rs`）。
  - 新增 `crates/ns-usage/src/balance.rs`（`lib.rs` 注册）：`BalanceProvider` 枚举 + `label()`、`detect_balance_provider(base_url)`（按 host 标签边界匹配，防伪造后缀）、`api88_origin`（仅 HTTPS 的 88api.ai/88api.net 及其子域）、`parse_deepseek_balance`/`parse_stepfun_balance`/`parse_siliconflow_balance`/`parse_openrouter_credits`/`parse_openrouter_key`/`parse_novita_balance`/`parse_mimo_balance`/`parse_minimax_balance`/`parse_88api_balance`（多币种钱包优先有余额的；88API 500000=¥1 优先 user_quota 钱包否则 Key 额度；MiMo 可用余额 = total_available − frozen_balance）、`query_balance(base_url, api_key)`（curl `-sS -m 15`，401/403 鉴权错误；OpenRouter `/credits` 403 回落 `/key`）；2 单测（8 供应商 + 伪造域名 + 各响应解析）。
  - `SwitchApp::query_usage` 在编程套餐分支之后新增余额查询分支（按接口地址自动识别，命中即后台查询并写入 `Usage`，失败写「余额查询失败: …」）；MiniMax 仍优先走编程套餐配额分支。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **423 通过/0 失败**。

- 2026-12-31（续128）：**Gemini Code Assist 套餐名识别**（对比 cc-switch `services/code_assist_plan.rs`）。
  - `ns-usage::gemini` 新增 `code_assist_plan(body)`：优先 `paidTier.name`（去冗余 `Google ` 前缀并补齐 Ultra 5x/20x 档位：`g1-ultra-lite-tier`→5x、`g1-ultra-tier`→20x），否则按 `currentTier.id` 映射 Free / Paid；`query_gemini_quota_with_plan(token)` 返回 `(tiers, plan)`（原 `query_gemini_quota` 委托保留）；`gemini_quota_to_usage_with_plan(tiers, plan)` 把套餐名拼进来源（`Gemini 官方配额（Cloud Code RPC）· AI Pro`）；2 单测（套餐名各分支、来源拼接）。
  - 应用层 Gemini 配额查询改用 `query_gemini_quota_with_plan` / `gemini_quota_to_usage_with_plan`。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **425 通过/0 失败**。

- 2026-12-31（续129）：**技能仓库访问令牌**（对比 cc-switch `services/skill_repo_tokens.rs`）。
  - 新增 `crates/ns-skills/src/tokens.rs`（`lib.rs` 注册）：`RepoTokenStore`（默认索引 `~/.ns-switch/skill-repo-tokens.json`，`NS_SWITCH_HOME` 覆盖；macOS 令牌存系统钥匙串 `ns-switch-skill-repo`（`security` CLI），其他平台存 0600 索引文件；`NS_SWITCH_NO_KEYCHAIN` 强制文件）、`list`/`get`/`set`/`remove`（主机规范化、长度 ≤1024、拒绝空白/控制字符/非法主机）、`host_of_url`/`authed_url`（`https://x-access-token:<token>@host/...`）/`token_for_url`；4 单测（往返、非法输入拒绝、URL 主机与注入、按主机查找）。
  - `ns-skills::manager`：`install_from_github` / `clone_repo` / `check_for_updates` 克隆时按仓库主机自动查令牌并注入鉴权 URL（未登记主机行为不变）。
  - Skills 页头新增「仓库令牌」按钮 + 对话框（主机/令牌输入、保存令牌、已登记主机列表与删除、安全存储说明、状态消息），Esc 关闭。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **429 通过/0 失败**。

- 2026-12-31（续130）：**Antigravity（agy）官方配额查询**（对比 cc-switch `services/subscription_agy.rs`）。
  - 新增 `crates/ns-usage/src/agy.rs`（`lib.rs` 注册）：`AgyQuotaTier{id,label,utilization,reset_at}`、`parse_agy_quota_usage`（解析 `agy --print /usage --output-format json` 的 `command.data.groups[].buckets[]`，识别 `gemini-5h`/`gemini-weekly`/`gemini-argon-wtu-weekly`/`3p-5h`/`3p-weekly` 桶并跳过未知桶、按权重排序去重）、`agy_quota_to_usage`（取已用最高档，来源含档位名）、`query_agy_quota`/`query_agy_quota_with_timeout`（PATH 查找 agy，spawn + 读线程 + 100ms 轮询超时 30s，超时 kill，失败带 stderr 摘要）；3 单测（分组解析与排序/未知桶跳过、失败与空响应拒绝、Argon 周桶识别）。
  - `SwitchApp::query_usage` 新增 `Tool::Agy` 分支（无自定义脚本时后台调用 `query_agy_quota` 并写入 `Usage`，失败写「Agy 配额查询失败: …」）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **432 通过/0 失败**。

- 2026-12-31（续131）：**Claude 多账号授权中心**（对齐 cc-switch `services/claude_account` 核心能力）。
  - 新增 `crates/ns-switch/src/claude_accounts.rs`（`main.rs` 注册）：`ClaudeAccount{id,email,org_name,plan,raw,added_at,last_used_at,quota_summary}`、`ClaudeAccountsStore{version,accounts,current}`；`store_path`（`NS_SWITCH_HOME` 优先，否则 `~/.ns-switch/claude_accounts.json`）、`load_store`/`save_store`（原子写 0600）；`live_creds_path`（`NS_SWITCH_CLAUDE_CREDS_FILE` 覆盖优先，否则 `~/.claude/.credentials.json`）、`read_live_creds`（文件优先；macOS 回退钥匙串 `Claude Code-credentials`）、`write_live_creds`（写文件 0600；macOS 同时 `security add-generic-password -U` 写钥匙串）；`extract_access_token`；`read_profile_identity`（`~/.claude.json` 的 `oauthAccount` → 账号 key/邮箱/组织/套餐）；`derive_account_id`（`accountUuid:orgUuid` 优先，次邮箱，最后凭据 FNV 摘要）；`import_current`/`switch_to`/`remove`（仅删本机副本不动 live）/`query_account_quota`（用账号副本 access token 调 `query_claude_usage`，摘要写回 `quota_summary`）；2 单测（收录/切换/删除往返 + profile 身份与 token 解析）。
  - UI：账号页新增「Claude 多账号授权中心」卡片（`render_claude_accounts_card`）：收录当前账号、账号行（邮箱/组织/套餐/额度摘要 + 当前徽章 + 切换/查额度/删除）、状态消息；进入账号页自动刷新列表。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **434 通过/0 失败**。

- 2026-12-31（续132）：**供应商可达性探测**（对齐 cc-switch `services/stream_check.rs` 语义）。
  - 新增 `crates/ns-switch/src/reachability.rs`（`main.rs` 注册）：`NetworkErrorKind{Timeout,Dns,ConnectionRefused,Tls,Other}`（label）、`HealthStatus{Operational,Degraded,Failed}`（正常/较慢/不可达）、`ReachabilityConfig{timeout_secs:8,max_retries:1,degraded_threshold_ms:6000}`、`ReachabilityResult{status,success,message,response_time_ms,http_status,tested_at,retry_count,error_kind}`；`classify_exit`（curl 退出码 28/6/7/35… 映射）；`evaluate_curl` 纯函数判定（任意 HTTP 响应即可达，TTFB > 6000ms 降级；无响应按网络错误分类并附 stderr 摘要）；`probe_once`（curl `-I` 读响应头）/`check_with_retry`（仅超时类失败重试）/`check`；3 单测（HTTP 判定与降级、网络错误分类、退出码映射）。
  - 应用层 `test_provider_connectivity` 改用 `reachability::check`：状态栏与健康芯片显示「HTTP 码 · ms · 正常/较慢/不可达（+重试次数）」，成功/失败分别设置 `StatusTone::Success/Error`。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **437 通过/0 失败**。

- 2026-12-31（续133）：**Codex Workspace 名称查询**（对齐 cc-switch `services/codex_workspaces.rs`）。
  - 新增 `crates/ns-switch/src/codex_workspaces.rs`（`main.rs` 注册）：`parse_workspace_names`（解析 `wham/accounts/check` 的 `accounts[].{id,name}`，个人空间/空白名称归 `None`，缺失 `accounts` 报错）、`read_codex_oauth`（`~/.codex/auth.json` 的 `tokens.access_token` + `tokens.account_id`）、`fetch_workspace_names`（curl GET，带 `Authorization: Bearer` / `ChatGPT-Account-Id` / `User-Agent: codex-cli` / `Accept: application/json`，15s 超时，HTTP 码校验）、`query_codex_workspaces`；2 单测。
  - UI：账号页新增「Codex Workspace 名称」卡片（查询按钮 + 结果列表 `名称 / id` + 状态消息，后台查询）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **439 通过/0 失败**。

- 2026-12-31（续134）：**模型能力登记表接入整流器**（对齐 cc-switch `model_capabilities.rs` + `media_sanitizer.rs` 文本模型语义）。
  - 新增 `crates/ns-proxy/src/capabilities.rs`（`lib.rs` 注册）：`ImageInputCapability{Supported,Unsupported,Unknown}`、`resolve_image_input_capability`、`image_input_capability_from_settings`（`modelCatalog.models`/`modelCatalog`/`models` 数组或对象形态，支持 `supportsImage`/`vision`/`input`/`modalities.input`/`inputModalities`）、`is_text_only_model_from_settings`、`image_input_capability_from_modalities`、`is_confirmed_text_only_model`（28 个精确仅文本模型后缀登记表，未知 fail-open，去 `models/` 前缀/小写/去 `[1m]` 标记）；6 单测（fail-open、登记表规范化、未确认变体、显式覆盖、settings 多形态、模态列表回落）。
  - `rectify_anthropic`：图像降级模式（Drop/TextPlaceholder）下，确认仅文本模型同时剥离 `file`/`document`/`input_audio`/`input_file` 媒体块；非仅文本模型保留；新增单测 `strips_non_image_media_for_text_only_models`。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **446 通过/0 失败**。

- 2026-12-31（续135）：**阶跃 Step Plan（Stepcode）套餐用量查询**（对齐 cc-switch `services/stepcode_account/quota.rs`）。
  - 新增 `crates/ns-usage/src/step_plan.rs`（`lib.rs` 注册）：`step_plan_usage_url`（`api.stepfun.ai` 子域 → 海外端点，否则国内 `api.stepfun.com/step_plan/v1/usage`）、`is_stepfun_base_url`（host 精确/子域匹配，防伪造后缀）、`parse_step_plan_usage`（校验 `schema_version==1`；`plan.family`：`coding` 取 `quota.windows[]` 中 `limited` 的 `five_hour`/`weekly` 已用百分比（取最高档）、`token` 聚合 `credit_buckets` 的 `subscription` 优先（无则 `topup`）计算已用百分比并在来源标注加量包占比、`none` 返回原因、未知类型报错）、`query_step_plan_usage`（curl GET Bearer + Accept，12s 超时，401/403/404/429 分别提示）；4 单测（端点解析、coding 窗口、token 积分+加量包、none/非法 schema/未知 family 拒绝）。
  - `SwitchApp::query_usage` 新增 StepFun 主机分支（无自定义脚本时后台查询并写入 `Usage`，失败写「Step Plan 配额查询失败: …」）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **450 通过/0 失败**。

- 2026-12-31（续136）：**UI 实机对比与对齐（续135 后）**（运行本机 cc-switch 4.0.67 + ns-switch，截图对比）。
  - **侧栏全局页对齐 cc-switch**：`GLOBAL_PAGES` 由 12 项精简为 cc-switch 同序 7 项（MCP / Skills / 插件 / 提示词 / 会话 / 授权中心 / 用量统计），解决 12 项全局页挤压应用列表只剩 5 行可见的问题；原 路由/工具/项目/通用/工具配置 移入「应用」页页头按钮（工具管理/项目快照/工具配置/通用供应商）与「设置→路由」的「打开路由页」入口；`sidebar.accounts` 中文标签改为「授权中心」（对齐 cc-switch `nav.auth`）。
  - **供应商页页头状态胶囊**：对齐 cc-switch 状态槽（`● 直连 · 未选择` / 当前供应商名；点颜色随生效模式 direct/route/stack，未选择为弱色），仅对支持路由的工具显示。
  - **添加对话框预设列表品牌图标**：预设行由金色首字母圆片改为 28×28 描边盒 + 品牌 SVG（`assets::icon_svg_path` + 预设 icon_color），缺失图标回退首字母；对齐 cc-switch ProviderIconBox 风格。
  - **截图对比确认**：侧栏（200px、行高 28、应用列表滚动、全局项 7 项、底部 应用/设置）、页头（52px、图标+标题 16/600+副标题 13、搜索 32×32、橙色「＋ 添加供应商」、⋯）、模式页签（直连/路由/聚合 条件显示，分段高 36/段高 30/圆角 10/7、选中抬升、生效色+圆点）、供应商卡片（58 高/圆角 10/图标盒 32×32/官方徽章/右侧操作）与 cc-switch 基本一致。
  - **待继续对齐的可见差异**：应用页（cc-switch 为「已安装 / 未安装·N」分组 + 路径/版本/安装·升级/启用下拉/国际·国内分段，ns-switch 为供应商数量清单）；侧栏全局项图标为字形而非 lucide 图标；主题默认 dark（cc-switch 跟随系统）；OpenClaw/Hermes 应用专属页签（workspace/config/memory）未做。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **452 通过/0 失败**；实机启动 ns-switch 截图核对侧栏/页头/添加对话框。

- 2026-12-31（续137）：**Codex OAuth 模型列表拉取**（对齐 cc-switch `services/codex_oauth_models.rs`；随续136 提交，补记日志）。
  - `model_fetch.rs` 新增 `CODEX_OAUTH_MODELS_URL`（`chatgpt.com/backend-api/codex/models`）、`CODEX_OAUTH_CLIENT_VERSION="0.169.0"`、`CODEX_OAUTH_ORIGINATOR="codex_cli_rs"`、`parse_codex_oauth_models`（支持 `data`/`models`/`items`/顶层数组 + 对象映射，`slug/id/model/name` 提取、去重排序）、`fetch_codex_oauth_models`（curl 带 `Authorization: Bearer` / `originator` / `version` / `chatgpt-account-id` 头 + `client_version` 查询参数，15s 超时，401 单独提示）；2 单测（目录解析、客户端身份常量）。
  - 供应商对话框「拉取模型」：`active_tool == Codex` 且密钥为空时自动走 Codex OAuth 模型目录（读 `~/.codex/auth.json` 的 token + account_id）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **452 通过/0 失败**。

- 2026-12-31（续138）：**应用页按 cc-switch 结构重写**（对齐 `components/apps/AppsPage.tsx`）。
  - 新增 `crates/ns-switch/src/tool_probe.rs`（`main.rs` 注册）：`ToolProbe{path,version}`、`runtime_kind`（curl/CLI 标签）、`tool_bin`、`install_command`、`parse_version_line`（从 `--version` 输出提取版本号）、`probe_tool`（`sh -c command -v <bin>` + 带 2.5s 超时的版本探测；Claude Desktop 检查 `/Applications/Claude.app` + Info.plist 版本）、`probe_all`（线程并行探测 13 工具）；2 单测。
  - `SwitchApp` 新增 `apps_probe`/`apps_checked_at`/`apps_checking`/`apps_msg`/`apps_busy`；方法 `refresh_apps_probe`（后台探测）、`run_app_install`（后台 `sh -lc` 执行安装/升级命令后刷新探测）、`cycle_app_state`（启用 → 隐藏 → 禁用 三态循环，写 `visible_apps`/`disabled_apps`）；进入应用页自动探测。
  - `render_apps_page` 重写为 cc-switch 结构：页头（▦ 图标 + 应用 18/600 + ? 提示 + 右侧「上次检查 HH:MM」/「全部升级（N）」/「检查更新」/ ⋯ 菜单含 工具管理/项目快照/工具配置/通用供应商/安装命令）；正文「已安装（N）」「未安装 · N」分组卡片，行高 64（品牌图标 32×32 + 名称 15/600 + › + runtime 胶囊 + 路径/工具 id 副标题 + 版本列 120 + 安装/升级按钮 + 启用▾ 三态按钮）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **454 通过/0 失败**；实机启动截图核对（`/tmp/ns_apps3.png`：已安装（12）分组、版本 2.1.358/0.180.0/0.74.1/1.0.122/2.7.0/2026.12.25/1.1.2/1.12.0、升级与启用▾ 按钮）。

- 2026-12-31（续139）：**应用页细节与侧栏图标对齐 cc-switch**。
  - **侧栏线性图标**：新增 16 个线性 SVG 图标资源（`assets/icons/ui-{server,puzzle,book,history,key,chart,grid,settings,route,wrench,folder,layers,file,search,plus,sparkle}.svg`，注册进 `assets::ICON_ASSETS`）；`ui_icon_for_label` + `nav_icon_element` 按导航文案映射图标，`sidebar_nav_row_trailing`（展开/收起态）改用 SVG 图标（缺失回退字形），侧栏全局项与设置目录均显示线性图标（对齐 cc-switch lucide 图标）。
  - **应用页「启用 ▾」真实下拉菜单**：新增 `apps_state_menu`，按钮展开三项菜单（启用 / 隐藏 / 禁用，当前项强调色），`set_app_state` 写 `visible_apps`/`disabled_apps`（替换原点击循环）。
  - **「全部升级」顺序队列**：新增 `apps_upgrade_queue`，点击后把可升级工具列表入队并逐个安装，当前工具完成后自动弹出下一个，队列清空后刷新探测。
  - **探测稳健性**：版本探测超时由 2.5s 提升到 4s（避免 gemini 等慢 CLI 显示「已检测到」）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **454 通过/0 失败**；实机截图 `/tmp/ns_apps8.png` 核对侧栏线性图标、应用页分组、版本号、启用下拉菜单。

- 2026-12-31（续140）：**主题默认跟随系统 + 页头品牌图标 + 子页签 + 浮层层级**。
  - **主题默认跟随系统**：`Settings` 默认 `theme` 由 `"dark"` 改为 `"system"`（对齐 cc-switch 跟随 OS 外观；`ThemeMode::System` 启动/运行时外观变化已接线），更新 `fresh_store_defaults` 断言。
  - **页头品牌图标**：新增全局 `tool_icon_id(tool)` 映射；供应商页页头图标由工具字形改为品牌 SVG（`assets::icon_svg_path`，缺失回退字形）。
  - **应用专属子页签**：`render_tool_subtabs` 在供应商页头下渲染下划线页签——OpenClaw「供应商 / 工作区 / 配置」、Hermes「供应商 / 记忆」，点击非供应商页签跳转工具配置页并打开对应文件（OpenClaw 工作区→AGENTS.md、配置→openclaw.json；Hermes 记忆→MEMORY.md）。
  - **启用下拉浮层**：菜单包 `gpui::deferred(...).with_priority(20)`，绘制在所有行之上不再被下一行按钮遮挡。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **454 通过/0 失败**；实机截图 `/tmp/ns_apps9.png`（启用下拉置顶）、`/tmp/ns_oc2.png`（OpenClaw 页头星形图标 + 供应商/工作区/配置页签）、`/tmp/ns_oc3.png`（点击工作区打开 AGENTS.md 编辑器）。

- 2026-12-31（续141）：**全局页页头对齐 + 云同步加密（sync_crypto）**。
  - **全局页页头**：用量/插件/会话/MCP/Skills/提示词/授权中心页头加入 20px 线性 SVG 图标（`header_icon`）并把标题对齐 cc-switch（「会话管理」→「会话」、「统一 MCP 面板」→「MCP」、「统一 Skills 面板」→「Skills」、「统一提示词面板」→「提示词」），标题+副标题改为图标+竖排两行结构。
  - **云同步加密**：新增 `crates/ns-store/src/sync_crypto.rs`（对齐 cc-switch `services/sync_crypto.rs`）：AES-256-GCM + PBKDF2-HMAC-SHA256（600,000 轮），格式 `CCSWITCH ENC v2 || SALT(16) || NONCE(12) || CIPHERTEXT+TAG`（与 cc-switch 产物互通）；`encrypt`/`decrypt`/`is_encrypted`/`compute_key_check`/`verify_key_check` + `KeyCheckResult`；3 单测（roundtrip/错口令/格式校验/密钥校验）。`ns-store` 新增 `ring = "0.17"` 依赖。
  - **同步配置加密接线**：`SyncConfig.encryption_password`（`#[serde(default)]` 向后兼容）；`sync_push`（WebDAV/S3）在口令非空时加密为 `config.json.enc` 上传（临时文件清理），`sync_pull` 对应拉取并解密（解密失败明确报错）；设置页云同步分区新增「加密口令」输入框。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **457 通过/0 失败**（ns-store 新增 3 项）。

- 2026-12-31（续142）：**环境变量删除备份 + 端点测速（对齐 env_manager / speedtest）**。
  - `envcheck` 新增 `EnvBackupInfo`、`env_backup_dir`（`~/.ns-switch/backups/env`）、`delete_env_vars`（先写 `env-backup-<ts>.json` 备份，再自底向上删行避免行号偏移；失败保留备份并报错）+ `civil_from_days` 时间戳换算；`EnvConflict` 加 Serialize/Deserialize；app 层 `confirm_remove_env_conflict` 改走批量删除并显示备份路径；新增 `delete_env_vars_backs_up_and_removes_bottom_up` 单测。
  - 新增 `crates/ns-switch/src/speedtest.rs`（对齐 cc-switch `services/speedtest.rs`）：`EndpointLatency`、`sanitize_timeout`（默认 8，钳 2–30）、`validate_url`（仅 http/https + 主机）、`probe_one`（curl `-w "%{http_code} %{time_total}" -I --max-time`，可选供应商代理环境）、`test_endpoints`（线程并发、保序）、`latency_label`（`HTTP 200 · 120 ms` / `失败：…`）；4 单测。
  - 对话框「测试连接」改走 `speedtest::test_endpoints`（显示 HTTP 码 + 延迟 ms）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **462 通过/0 失败**。

- 2026-12-31（续143）：**界面风格改古风暖墨金**（参照 navysummer/MusicPlayer `src/style.css`）。
  - **主题令牌**（`ns-ui::theme`）：深色改暖墨金 `--bg-0 #0f0d0a / bg-1 #17130d / bg-2 #211a11 / panel #201a11 / text #f0e6d2 / dim #b8a98c / faint #8a7c63 / accent #c9a25f / accent-2 #a57a3d / accent-3 #d8b97f / jade #6f9b8a / cinnabar #b0564a / danger #cf6b5e`；浅色改宣纸米色（bg #f6efe0、surface #fffaf0、accent #a57a3d、玉/朱语义色）；模式色改玉/金/朱（直连玉、路由金、聚合朱），软底色/描边/路由与聚合文字同步暖化。
  - **字体**：`UI_FONT` / `SERIF_FONT` 均改 `Songti SC`（宋体古风），全应用根节点继承宋体；品牌徽标「切」保持宋体。
  - **古风背景层**：`theme::classical_backdrop(mode)` 在根背景叠加三团柔光晕（右上金 / 左侧玉 / 底部朱，带大半径投影柔化）+ 6 处彩色星点（对应 MusicPlayer `body::before` 墨脉星点），位于内容之下。
  - **主按钮与品牌**：`action_background()` 改鎏金渐变（accent-3 → accent-2，135°），深字 `#221407`；`primary_button` 加亮金描边与金色柔光投影；`brand_mark` 加金色投影与亮描边。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` 通过；实机截图 `/tmp/ns_gufeng3.png`（宋体、暖墨金底色、右上金光晕、鎏金「添加供应商」按钮、金色「切」印章徽标）。**测试稳健性**：`envcheck::delete_env_vars_to` 允许测试指定备份目录，避免与 `custom_icons` 测试并发改 `NS_SWITCH_HOME` 竞争；`cargo test --workspace` 462 通过/0 失败。

- 2026-12-31（续144）：**Pi 当前状态只读展示 + 事件驱动自动同步防抖（对齐 pi_state / auto_sync）**。
  - 新增 `crates/ns-switch/src/pi_state.rs`（`main.rs` 注册）：`PiCurrentState{enabled_provider_ids,default_provider_id,default_model}`、`pi_agent_dir`（`PI_CODING_AGENT_DIR` 覆盖，否则 `~/.pi/agent`）、`pi_models_path`/`pi_settings_path`、`parse_provider_ids`（`models.json` 的 `providers` 键保序）、`parse_defaults`（`settings.json` 的 `defaultProvider`/`defaultModel`，非法 JSON 不报错返回 None）、`current_state()`；2 单测。
  - 授权中心页新增「Pi 当前状态」卡片（`render_pi_state_card`：启用供应商数/列表、默认供应商/模型、配置文件路径）。
  - 新增 `crates/ns-switch/src/auto_sync.rs`：`DEBOUNCE_MS=1000`、`should_flush`（代数判定，纯函数）、`note_change(store)`（递增代数 → 1 秒后若未被更新一代取代且 `sync.enabled` 且有 URL → `sync_push`）；`apply_switch` 切换成功与对话框保存供应商后调用 `note_change`；1 单测。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **465 通过/0 失败**。

- 2026-12-31（续145）：**Agent 活动统计（对齐 `services/agent_activity.rs`）**。
  - 新增 `crates/ns-usage/src/activity.rs`（`lib.rs` 注册）：`ActivityKind{Command,GitCommit,BuildTest,Mcp,Skill,Subagent}`（含 `label()`）、`ActivitySummary{command,git_commit,build_test,mcp,skill,subagent,mcp_names,skill_names}`（`total()`/`count()`）、`is_build_test_command`（cargo build/test/check/clippy、npm/pnpm/yarn test/build、pytest、go test/build、make、mvn、gradle、tsc、vitest、jest）、`is_git_commit_command`、`classify_tool_use`（Bash/shell/exec_command/local_shell_call → Command + GitCommit/BuildTest；`mcp__<server>__*` → Mcp(server)；Skill → Skill(name)；Task/Agent/subagent → Subagent）、`scan_claude_activity`（`~/.claude/projects/**/*.jsonl` 的 assistant tool_use，按 tool_use id 去重）、`scan_codex_activity`（`~/.codex/sessions/**/*.jsonl` 的 function_call / local_shell_call）、`scan_activity`（合并两工具）；3 单测（分类、Claude 去重、Codex function_call）。
  - app 层：`SwitchApp.activity_summary` 字段，`refresh_session_stats` 后台扫描时一并计算；年度报告对话框新增「手艺（Agent 活动）」分区（命令 / Git 提交 / 构建测试 / MCP / Skill / 子代理 六格统计 + 常用 MCP/Skill 前五）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **468 通过/0 失败**。

- 2026-12-31（续146）：**OMO 本地配置管理（对齐 `services/omo.rs` 本地文件部分）**。
  - 新增 `crates/ns-switch/src/omo.rs`（`main.rs` 注册）：`OmoVariant` + `STANDARD`（oh-my-openagent 四候选）/`SLIM`（oh-my-opencode-slim 两候选）；`strip_jsonc`（去 `//`、`/* */` 注释与尾随逗号，保留字符串内内容）、`parse_object`；`unified_config_dir`（`~/.omo`）、`opencode_config_dir`（`OPENCODE_CONFIG_DIR` 覆盖）、`resolve_config_path`（标准版优先统一配置 `omo.jsonc`/`omo.json` 的 `[opencode]` 段，否则 legacy 候选，返回 `(路径, 是否统一)`）；`OmoLocalFileData{agents,categories,other_fields,file_path,last_modified}`、`read_local_at`/`read_local`、`write_local_at`（保留未知字段 + 统一配置其它段、原子写）；3 单测（JSONC 去注释、往返保留未知字段、统一配置 `[opencode]` 段读写且 Slim 不走统一）。
  - 工具配置页新增「OMO 本地配置」卡片（`render_omo_card`）：标准版与 Slim 各一行（状态点、agents/categories/其他字段计数、路径、统一/旧版标识），未创建时可「初始化配置」（`write_local_at` 创建文件），并可「打开文件」。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **471 通过/0 失败**。

- 2026-12-31（续147）：**Copilot CLI 会话用量扫描（对齐 `services/session_usage_copilot.rs`）**。
  - `ns-usage::session` 新增 `scan_copilot_usage(home)`：读取 `~/.copilot/session-state/**/*.jsonl` 的 `session.usage_record` 事件——`session.start`/`session.resume` 的 `data.selectedModel` 与 `session.model_change` 的 `data.newModel` 维护模型归属；`inputTokens` 含缓存读，fresh input 优先 `copilotUsage.tokenDetails.input` 否则 `inputTokens - cacheReadTokens - cacheWriteTokens`；输出取 `outputTokens`（缺失回退 tokenDetails）；`cacheReadTokens` 计入缓存读；时间戳 `rfc3339_to_ms` 解析；返回 `(Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>)`，明细 `tool="copilot"`；新增 `scan_copilot_usage_counts_token_details_and_model_switch` 单测。
  - app 层 `refresh_session_stats` 合并 Copilot 统计/明细/每日数据；`by_tool` 加 `copilot`；用量图表「图表包含」筛选加「Copilot」；请求明细来源列加 `copilot → Copilot`。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **472 通过/0 失败**。

- 2026-12-31（续148）：**CodeBuddy 账号额度只读查询（对齐 `services/codebuddy_account/quota.rs`）**。
  - 新增 `crates/ns-usage/src/codebuddy.rs`（`lib.rs` 注册）：`codebuddy_auth_dir`（`NS_CODEBUDDY_AUTH_DIR` 覆盖，否则平台数据目录 `CodeBuddyExtension/Data/Public/auth`）、`parse_credentials`（`auth.{accessToken,domain,expiresAt,refreshExpiresAt,lastRefreshTime,expiresIn,refreshExpiresIn}` + `account.{uid,enterpriseId}`）、`expired_status`（`expired`/`refresh_pending`）、`base_url`（域名后缀白名单 codebuddy.cn/.ai、workbuddy.cn、copilot.tencent.com/qq.com 等）、`parse_personal`（`Packages[]` 汇总 `CycleTotal/Remain/UsedCapacity` + `SubscriptionPackageName`/`IsPaidUser`）、`parse_enterprise`（`limit_num`/`used_num`/`credit`，`limit_num<0` 不限量 + `cycleEndTime` 到期）、`package_detail_requests`（按汇总 `PackageCode` 分 free/paid 明细请求）、`parse_package_expiries`（`CapacitySizePrecise`/`CapacityRemainPrecise`/`CycleCapacityRemain` + 切片资源过滤 + 资源到期与周期结束取早 + `ResourceId` 去重）、`billing_time`（北京时间 `YYYY-MM-DD HH:MM:SS` → 毫秒，纯整数日期算法）、`fetch_quota`（curl POST `Authorization: Bearer` + `X-User-Id`/`X-Product: SaaS`/`X-Domain`/`X-Enterprise-Id`/`X-Tenant-Id`，401 → `expired`，10s 超时，256KB 上限）、`query_codebuddy_quota`（登出标记 → `logged_out`，凭据缺失/非法 → `missing`，过期不发请求）；6 单测（凭据与域名白名单、过期状态、个人汇总、企业限额与不限量、明细请求与到期解析、失败构造）。
  - 授权中心页新增「CodeBuddy 账号额度」卡片（`render_codebuddy_quota_card`）：查询按钮 → 后台 `query_codebuddy_quota`；展示套餐名/企业/不限量、总量/剩余/已用、资源包到期倒计时、错误与凭据状态、凭据路径。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **478 通过/0 失败**。

- 2026-12-31（续149）：**UI/UX 审查（ui-ux-pro-max）+ 设置返回入口**。
  - **设置页返回**（对齐 cc-switch `SettingsDirectory`）：设置侧栏顶部新增「返回」导航行（`sidebar_nav_row`，收起态为箭头图标），点击 `exit_settings` 回到进入设置前的页面（新增 `page_before_settings` 记录，默认供应商页）；下方补「设置」小标签与底部版本号 `ns-switch vX`；新增 `ui-back.svg` / `ui-globe.svg` / `ui-info.svg` 图标资源并接入 `ui_icon_for_label`（`返回`/`网络`/`关于`）；设置分区回退字形去除 emoji（📁🌐🗄 → ▤◎▦）。
  - **按 skill 规则逐页审查修复**：`classical_backdrop` 光晕改为低填充 + 大半径柔化（消除浅色主题硬边大圆）；页头容器 `.h(52)` → `.min_h(52).py(8)` 且操作区 `flex_1 min_w_0 flex_wrap justify_end`（MCP/Skills/用量/插件/会话等按钮溢出修复）；MCP/Skills/插件/会话/提示词/聚合工具页签行加 `flex_wrap`；空状态图标改品牌/线性 SVG（会话按工具品牌、MCP `ui-server`、Skills `ui-sparkle`、提示词 `ui-book`、应用页头 `ui-grid`，新增 `svg_or_glyph` 辅助）；托管账号行去掉内部 id 后缀（`GitHub Copilot (copilot)` → `GitHub Copilot`）；用量页会话日志空态文案补全工具列表。
  - **工具探测 PATH 稳健性**：`tool_probe::find_bin` 依次尝试 `sh -c`、`sh -lc`、`zsh -lic`（macOS），从精简 PATH（Finder / 非交互 shell）启动时也能找到 nvm/volta 安装的 CLI。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **478 通过/0 失败**；浅色主题截图核对（欢迎页/供应商/用量/会话/MCP/插件/提示词/授权中心/应用/设置）；本机 TCC 辅助功能权限后续被撤销（`CGPreflightPostEventAccess=false`），点击交互验证受限，代码与布局经截图/编译核对。

- 2026-12-31（续150）：**设置页全部 6 个分区版式重构（解决拥挤、统一设计规范）**。
  - 新增 `crates/ns-switch/src/ui.rs`（版式工具，对齐 cc-switch v7 令牌）：`page_header`（高 52、pl 24/pr 16、图标 20 + 标题 18/600 + 副标题 13 fg-3）、`svg_icon`、`settings_section`（15/600、min-h 28）、`settings_block`（标题 + 卡片 gap 12）、`settings_block_action`（标题 + 右侧操作 + 卡片）、`settings_card`（圆角 10、surface 底、描边、overflow_hidden）、`row_divider`（第 2 行起加顶部分隔线）、`settings_row`（px 16/py 12、min-h 28、gap 16、标签 13/500 + 说明 12 fg-2 + 右侧控件 gap 8）、`settings_row_stack`、`settings_row_custom`、`settings_list_row`、`settings_hint`、`settings_list_item`；`main.rs` 注册 `mod ui;`。
  - **根因修复**：GPUI `Style::default().display = Block`，`div().flex_col()` 不带 `.flex()` 时 `gap()`/对齐全部失效——原设置页分节间 `gap(28)`、卡片内 `gap` 实际未生效，导致内容拥挤。`ui.rs` 与设置页各容器统一 `.flex().flex_col()`。
  - `render_settings_page` 改为按 `SettingsSection` 分发到 6 个独立渲染函数，统一页头 + `max_w 760` 居中 + `px 24 / pt 24 / pb 40 / gap 28`。
  - **通用**（`render_settings_general`）：通用（主题/语言/开机自启/首选终端）→ 界面（供应商页搜索/故障转移开关/项目切换器）→ 功能（8 项开关）→ 小工具（跳过初次确认/隐藏署名/VS Code 联动）→ Skills（共享目录）→ 侧栏工具（显示/隐藏 + 排序），全部改为「一卡片 + 分隔线行」。
  - **应用配置**（`render_settings_appconfig`）：配置目录 13 工具行（标签 + 已初始化徽章 + 等宽路径 + 目录覆盖输入 + 已启用/保存目录/打开目录）+ Codex 会话（压缩开关 + 占用）+ Codex 官方额度保护（总开关 + 5h/周阈值步进）+ Copilot VS Code 同步 + Codex 统一会话历史，各自成块。
  - **路由**（`render_settings_routing`）：本地路由卡片（4 工具行：状态说明 + 整流器/Thinking/图像策略按钮 + 路由中/直连徽章）+ 请求优化器卡片（3 行开关）。
  - **网络**（`render_settings_network`）：全局出站代理卡片（状态徽章 + 地址 + 保存/测试/扫描 + 扫描结果 + 状态）+ 出口 IP 诊断 + 隐私过滤（总开关/工具结果/内置规则/自定义规则/预览）+ 连接状态卡片（每工具监听地址 + 运行徽章）。
  - **数据**（`render_settings_data`）：备份与环境（操作 + 端口冲突 + 首写备份 + 手动备份 + 占用 + 清理）+ 导入/导出配置 + 环境变量冲突 + 云同步（WebDAV/S3 + 加密口令）+ 自定义定价 + 深链导入。
  - **关于**（`render_settings_about`）：版本与更新 + 诊断日志（开关 + 级别）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **478 通过/0 失败**；实机截图核对 6 个分区（`/tmp/v_gen.png`、`v_app.png`、`v_route.png`、`v_net.png`、`v_data.png`、`v_about.png`）：分节 28 间距、卡片内分隔线行、行高一致、无拥挤。

- 2026-12-31（续151）：**全站页头/工具栏对齐 + GPUI 容器 `.flex()` 根因修复 + 对话框度量归一**（对比 cc-switch v7 UI 规范）。
  - **页头溢出修复**：`render_plugins_page` 与 `render_sessions_page` 的工具页签行从页头移到正文首行（`flex_wrap`），页头只留标题/副标题 + 2~4 个操作按钮；`render_mcp_page` 的「刷新 / 项目作用域 / 测试全部 / 全部启用 / 全部禁用」移到正文页签行下方工具条（页头只留 从其他工具导入 / 导入本机 MCP / 添加服务器）；`render_skills_page` 的「检查更新/全部更新/备份/仓库令牌/存储与同步/仓库/全部启用/全部禁用」移到正文工具条（页头只留 刷新 / 添加技能；工具条新增「从仓库安装」）；MCP/Skills/Prompts 长副标题收敛为短副标题（跨工具同步 / 写回提示文件），消除 1000px 窗口下按钮溢出被裁切。
  - **GPUI 布局根因**：`Style::default().display = Block`，`.flex_col()` 不带 `.flex()` 时 `gap`/对齐失效——扫描 `app.rs` 全部 `div()` 链，补 175 处 `.flex()`（跳过 2 处 `div().flex().flex_col()` 已在同行者）；对话框卡片、页面卡片内 `gap` 恢复生效。
  - **对话框度量归一**：18 处对话框卡片容器统一 `p 24 / gap 12 / rounded 14 / w` 对齐 cc-switch `DialogContent`（`rounded-dialog 14px`、`p-6`）。
  - **页面底部留白**：14 处滚动容器 `pb(48)` → `pb(24)`（对齐 cc-switch `pb-6`）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **478 通过/0 失败**；实机截图核对：供应商页、MCP、Skills、插件、提示词、会话、用量、设置（通用）、添加供应商对话框（`/tmp/r_mcp.png`、`r_skills.png`、`r_plug.png`、`r_sess3.png`、`e_usage.png`、`e_set.png`、`d_add.png`）。

- 2026-12-31（续152）：**云同步协议清单 + OMO 插件登记/导入写回**（对齐 cc-switch `services/sync_protocol.rs` / `services/omo.rs` 剩余能力）。
  - **同步协议层**：新增 `crates/ns-store/src/sync_protocol.rs`（`PROTOCOL_FORMAT="ns-switch-sync"`、`PROTOCOL_VERSION=1`、`ArtifactMeta{name,size,sha256,encrypted}`、`Manifest{format,version,device_name,updated_at,artifact}`、`sha256_hex`、`normalize_device_name`、`detect_device_name`、`build_manifest`、`validate_manifest`、`verify_artifact`、`parse_manifest`；3 单测）。
  - **推送/拉取接线**：`store.rs` 新增传输辅助 `dav_put_bytes`/`dav_get_bytes`/`split_curl_body_code`/`s3_put_bytes`/`s3_get_bytes`；`sync_push`（WebDAV/S3）推送产物后再推 `manifest.json`；`sync_pull` 先读清单（404 回退旧路径）→ 校验格式/版本/产物名/大小 → 按清单产物名拉取 → 校验 SHA-256 → 解密 → 冲突备份 → 应用。
  - **OMO 剩余能力**（`crates/ns-switch/src/omo.rs`）：`OmoVariant` 增 `provider_prefix`/`plugin_name`/`plugin_prefixes`；新增 `build_config`（otherFields 打底 + agents/categories 覆盖）、`write_provider_config`（build_config → `write_local_at` 合并保留未知字段）、`opencode_config_path`/`opencode_plugins_at`/`write_opencode_plugins_at`、`plugin_installed`/`register_plugin`/`unregister_plugin`（`~/.config/opencode/opencode.json` 的 `plugin` 数组登记/移除，其它键保留）、`provider_matches`；新增单测 `build_config_and_plugin_registration_roundtrip`。
  - **OMO 界面**：工具配置页 OMO 卡片新增「插件已登记/未登记」徽章 + 「登记插件/移除插件」按钮（写 opencode.json）、「导入为供应商」（读本地 OMO 配置建 OpenCode 供应商，id 前缀 `omo-`/`omo-slim-`）、「写回配置」（把该 OMO 供应商设置写回 OMO 配置文件）。
  - 顺带：网络分区「代理地址」输入框宽度修复（`flex` + `flex_1` 包裹，原 `w_full` 在设置行内解析为 0）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **484 通过/0 失败**（ns-store 同步协议 3、ns-switch OMO 1）。

- 2026-12-31（续153）：**用量扫描扩展到 Step Code / WorkBuddy / CodeBuddy**（对照 cc-switch `session_usage_stepcode.rs` / `session_usage_workbuddy.rs` / `session_usage_codebuddy.rs`）。
  - **Step Code**：`ns-usage::session::scan_stepcode_usage`（`~/.stepcode/agent/sessions`，复用 Pi 会话 JSONL 解析；Pi/Omp/StepCode 三处扫描合并为 `scan_pi_flavor_root(root, tool)`）；新增单测 `scan_stepcode_usage_reads_pi_flavor_sessions`。
  - **WorkBuddy**（新模块 `crates/ns-usage/src/workbuddy.rs`）：`assistant_usage`（`providerData.rawUsage` 优先：prompt_tokens 扣缓存读写得新输入，无 rawUsage 回退 agents SDK `providerData.usage` 且只认 assistant message）、`parse_workbuddy_usage`（按事件 id 去重，`custom-local:` 前缀剥离）、`scan_workbuddy_usage`（`~/.workbuddy` + `~/.workbuddy-ai` 的 `projects/*/*.jsonl` 及 `<sid>/subagents/*.jsonl` 计入父会话）。
  - **CodeBuddy**（同模块）：`parse_codebuddy_usage`（仅 assistant `message` / `function_call`，按 `providerData.messageId + stepSeq` 去重，缺失回退事件 id）、`scan_codebuddy_usage`（`~/.codebuddy/projects`）。
  - **接线**：`refresh_session_stats` 合并两工具统计/明细/每日；用量图表「图表包含」筛选与请求明细来源列新增 Step Code / WorkBuddy / CodeBuddy。
  - 测试：新增 `parses_raw_usage_with_cache_and_dedups_by_event_id`、`falls_back_to_agents_sdk_usage_without_raw_usage`、`scan_reads_projects_and_subagent_files`、`parses_codebuddy_steps_and_dedups_by_message_step`（ns-usage 89 通过）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **487 通过/0 失败**。

- 2026-12-31（续154）：**新增工具 Step Code（14 工具）**（对照 cc-switch `stepcode_config.rs` / `src/config/stepcodeProviderPresets.ts`）。
  - `Tool` 枚举新增 `Stepcode`（`id_str="stepcode"`、label `Step Code`、字形 `✧`、配置目录 `~/.stepcode`、主配置 `models.json`）；新增品牌图标 `stepcode.svg`（注册进 `ICONS` 与 `ICON_ASSETS`）。
  - **live 切换**：`ns_live::stepcode_patch` 写 `models.json` 的 `providers.<id>`（`name`/`baseUrl`/`apiKey`/`api="openai-completions"`/`models[{id,name}]`）；`switch_engine` 新增 StepCode 计划（`~/.stepcode/models.json`）。
  - **MCP**：Step Code MCP 在 `~/.stepcode/config.toml` 的 `[mcp_servers]`（复用 Codex TOML 适配器），`McpPaths::stepcode_config()` + `read_tool`/`write_tool`/`config_for` 分支，`MCP_TOOLS` 扩为 13。
  - **预设**：新增 5 个 StepCode 预设（Step Plan Official / OpenAI / DeepSeek / OpenRouter / 88API）。
  - **探测**：`tool_probe` 加 `stepcode` 可执行名与 runtime 类型。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **487 通过/0 失败**。

- 2026-12-31（续155）：**新增工具 GitHub Copilot / WorkBuddy / CodeBuddy（17 工具）+ JSON 数组 upsert 补丁原语**（对照 cc-switch `copilot_config.rs` / `workbuddy_config.rs` / `codebuddy_config.rs` / `mcp/{copilot,workbuddy,codebuddy}.rs`）。
  - **JSON 补丁新原语**：`ns_live::JsonListUpsert { parent, match_field, match_value, entry }`（`JsonPatch.list_upsert`）：按字段定位数组元素 upsert，父路径非数组时报错不猜不改；新增单测 `json_list_upsert_replaces_and_appends_by_match_field`。
  - **live 切换**：`codebuddy_patch`（`~/.codebuddy/models.json` 的 `models[]` 按 `id` upsert，`url`/`apiKey`/`api`）、`workbuddy_patch`（`~/.workbuddy/models.json` 或 `~/.workbuddy-ai/models.json`，带 `ccSwitchProviderId` 归属）、`copilot_patch`（`~/.copilot/providers.json` 的 `providers[]` + `models[]`）。
  - **MCP**：CodeBuddy `~/.codebuddy/.mcp.json`、WorkBuddy `~/.workbuddy/mcp.json`（复用 Claude JSON 投影）；新增 `tools/copilot.rs`（`~/.copilot/mcp-config.json`：stdio `type:"local"`、远程 `http`/`sse`、`tools:["*"]`，保留用户自定义字段）；`MCP_TOOLS` 扩为 16。
  - **工具枚举/探测/预设/图标**：`Tool` 新增 `Copilot` / `Workbuddy` / `Codebuddy`（目录 `~/.copilot`、`~/.workbuddy`、`~/.codebuddy`；主配置 `providers.json`/`models.json`/`models.json`）；新增品牌图标 `workbuddy.svg`/`codebuddy.svg`；每个工具 3 个预设（官方 + DeepSeek + OpenRouter）；`tool_probe` 加可执行名与 runtime 类型。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **489 通过/0 失败**。

- 2026-12-31（续156）：**新增工具 ZCode / Qoder（19 工具）**（对照 cc-switch `zcode_config.rs` / `qoder_models.rs` / `mcp/{zcode,qoder}.rs`）。
  - **live 切换**：`zcode_patch`（`~/.zcode/v2/provider_config.json`：seed `schemaVersion=1` 与 `config.modelConfigRules`，`config.providerConfigRules.providerRules[]` 按 `providerId` upsert，规则含 `group`/`access`/`personalModelIds`/`modelOrder`/`api`）、`qoder_patch`（`~/.qoder/settings.json` 的 `providers.<id>` + `model.name = "<id>/<model>"`）。
  - **MCP**：ZCode `~/.zcode/cli/config.json`（复用 MiniMax 适配器：显式 `type` + `enabled`）；Qoder `~/.qoder/settings.json`（复用 Claude `mcpServers` 投影）；`MCP_TOOLS` 扩为 18。
  - **工具枚举/路径**：`Tool` 新增 `Zcode` / `Qoder`（Qoder 目录按 `QODERCN_CONFIG_DIR`/`QODER_CONFIG_DIR` 或 `~/.qoder`、`~/.qoder-cn` 择一）；新增品牌图标 `zcode.svg`/`qoder.svg`；每个工具 3 个预设（官方 + DeepSeek + OpenRouter）；`tool_probe` 加可执行名。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **489 通过/0 失败**。

- 2026-12-31（续157）：**新增工具 DeepSeek Harness（20 工具，与 cc-switch 应用集对齐）**（对照 cc-switch `dsh_config.rs`）。
  - **YAML 补丁新原语**：`ns_live::YamlListSet { parent, match_field, match_value, seed, path, value }`（`YamlPatch.list_set`）：在列表（空路径 = 顶层序列）中按字段定位元素、缺失用 `seed` 追加，再在元素内按 `path` 写入（保留元素其它字段）；空底 + 顶层序列补丁时文档按序列起。
  - **live 切换**：`dsh_provider_patch`（`~/.dsh/profiles/{web,desktop,headless,acp}/cordis.patch.yml` 顶层序列 `id: llm-pi-ai` 条目内 `config.providers.<id>`，节点含 `displayName`/`baseURL`/`apiKeyEnv`/`models[]`）、`dsh_credentials_patch`（`~/.dsh/.credentials.yaml` 的 `version: 1` + `refs.CC_SWITCH_DSH_<ID>`）；`switch_engine` 写 web/desktop 总是、headless/acp 仅在存在时写，另加凭据文件。
  - **工具枚举/路径/预设/图标**：`Tool::Dsh`（label `DeepSeek Harness`、目录 `$DSH_HOME` 或 `~/.dsh`、主配置 `cordis.patch.yml`）；新增 `dsh.svg` 图标；3 个预设（DeepSeek Official / OpenRouter / 88API）；`tool_probe` 加 `dsh`。
  - **MCP 边界**：Dsh 的 MCP 条目在 `cordis.patch.yml` 嵌套 `insert` 序列里，`read_tool` 返回空、`write_tool` 明确报「暂未支持」，不加入 `MCP_TOOLS`。
  - 测试：新增 `dsh_patch_writes_provider_into_root_sequence_and_credentials`（根序列写入/幂等/保留其它 provider/凭据 refs）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **490 通过/0 失败**（20 工具全部通过 `every_preset_switches_through_engine`）。

- 2026-12-31（续158）：**Qoder / ZCode / DSH 用量扫描 + WorkBuddy 账号额度（WBIPC）**（对照 cc-switch `session_usage_{qoder,zcode,dsh}.rs`、`workbuddy_account/quota.rs`）。
  - **`ns-usage::tool_sessions`**（新模块）：
    - `parse_qoder_usage` / `scan_qoder_usage`：`~/.qoder/projects/**/*.jsonl` + `~/.qoder-cn/projects/**/*.jsonl` 的 Anthropic 形状 assistant 记录；`input_tokens` 扣缓存读写得新输入；按 `message.id`/`requestId`/`uuid` 去重取最大计数；`customProviderId/` 前缀剥离。
    - `parse_zcode_usage_rows` / `scan_zcode_usage`：`~/.zcode/cli/db/db.sqlite` 的 `model_usage`（`sqlite3 -json`），过滤 `status='running'`，input 含缓存读写。
    - `parse_dsh_usage` / `scan_dsh_usage`：`$DSH_HOME/sessions/*/*/session.v4.jsonl[.zstd]` 的 `assistant/message` + `compaction/summary` 事件（按 message id / compactionId 去重）；`.zstd` 多帧拼接，`scan_zstd_frames` 只取完整帧再用 `zstd -d -c` 解压（尾帧残缺丢弃）。
    - 应用层 `refresh_session_stats` 合并三工具统计/明细/每日；图表「图表包含」筛选与请求明细来源列新增 Qoder / ZCode / DSH。
  - **WorkBuddy 账号额度**（`ns-usage::workbuddy_quota`）：WBIPC unix socket 会话——读 `~/.workbuddy/wbipc/endpoint.json`（国际版兜底）、`session_hello` → `session_challenge`（校验服务端 `server_proof` 的 HMAC-SHA256）→ `session_prove` → `session_hello_ack` → `broker/GetPipe` 取 `wb.request` 通道 → `http.fetch` POST `/billing/meter/get-user-resource-summary`（个人）或 `/v2/billing/meter/get-enterprise-user-usage`（企业号）；套餐明细接口补到期时间（复用 CodeBuddy 的 `package_detail_requests`/`parse_package_expiries`）；`ticket` 不入日志、不调用写接口。Windows 命名管道端点明确报「暂未支持」。4 单测（ticket_id、proof_mac 域分离、发现文件解析、缺文件报 not_running）。
  - **UI**：授权中心页新增「WorkBuddy 账号额度」卡片（查询额度 + 企业号切换 pill + 套餐/积分/到期行 + 只读说明）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **498 通过/0 失败**。

- 2026-12-31（续159）：**DSH MCP 适配器（MCP 工具矩阵 19 项）**（对照 cc-switch `dsh_config.rs` 的插件条目格式）。
  - 新增 `ns-mcp/src/tools/dsh.rs`：读写 `$DSH_HOME/profiles/<profile>/cordis.patch.yml` 顶层序列——顶层自身条目与 `insert: [条目…]` 两种形态都识别；条目 `name: "@deepseek-ai/dsh-mcp-client"` 的 `config.{serverName,transport,command,args,env,url,headers}` 投影为统一 `McpServer`；停用写 `disabled: true`；更新时只覆盖已知字段、保留条目内未知字段（如 `timeout`/`priority`）与非 MCP 条目；删除后清理空 `insert` patch。
  - `McpPaths::dsh_mcp`（首个存在的显示 profile，默认 web）+ `config_for(Dsh)`；`manager::read_tool`/`write_tool` 接入；`mcp::MCP_TOOLS` 18 → 19。
  - 2 单测（stdio/remote/停用往返、`insert` 条目保留未知字段 + 删除保留其它 patch）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` **500 通过/0 失败**。

- 2026-12-31（续160）：**MCP / Skills 页头部收敛对齐 cc-switch**（运行本机 `CC Switch.app` 截图对比后逐项收敛）。
  - **Skills 页**：页头右侧只保留「刷新」「添加技能」「⋯」，次要操作（从仓库安装 / 检查更新 / 全部更新 / 备份与恢复 / 仓库令牌 / 存储与同步 / 技能仓库 / 全部启用 / 全部禁用）收进 `⋯` 溢出菜单（`render_skills_more_menu`，`open_menu = "skills-more"`），正文只剩工具页签 + 视图页签 + 同步策略，去掉「跨工具同步」副标题（cc-switch 全局页页头只有图标 + 标题）。
  - **MCP 页**：19 个工具页签（3 行）替换为「当前应用 ▾」下拉（`render_mcp_tool_menu`，19 项菜单，选中项金色加粗）；工具栏 5 个按钮（刷新/项目作用域/测试全部/全部启用/全部禁用）收进 `⋯` 菜单（`render_mcp_more_menu`）；页头保留 从其他工具导入 / 导入本机 MCP / 添加服务器 / ⋯；同样去掉「跨工具同步」副标题。
  - **菜单跨页泄漏修复**：`select_page`/`select_tool` 清空 `open_menu`，根渲染按当前页守卫菜单（避免切页后旧菜单悬浮）。
  - **供应商页页头**：路由类工具（有模式状态槽）不再显示「供应商」副标题（对齐 cc-switch AppPageHeader app 变体只显示标题 + 模式状态槽）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` 全绿；实机截图核对 Skills 页（页头 3 按钮 + ⋯ 菜单 9 项）、MCP 页（当前应用下拉 19 项、页头 3 按钮 + ⋯）。

- 2026-12-31（续161）：**Skills 页标签与空态对齐 cc-switch**。
  - 视图切换由 pill 按钮改为**下划线页签**（已安装 / 发现，14 号 + 2px 金色下划线，整行底部分隔线），对齐 cc-switch `SkillsPage` 的 underline tabs。
  - 空态文案改为「从发现里安装，或者导入本机已有的 Skill。」+ 两个动作按钮「去发现」（切到发现页签）/「从本地安装」（打开安装对话框选本地目录）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` 500 通过/0 失败；实机截图核对 Skills 页（下划线页签 + 空态双按钮）。

- 2026-12-31（续162）：**插件 / 提示词 / 会话页头部与工具行对齐 cc-switch**（对照本机 CC Switch 4.0.67 截图）。
  - **插件页**：新增视图状态 `plugin_view`（0 已安装 / 1 发现 / 2 市场），用下划线页签切换（14 号 + 2px 金色下划线），页签行右侧为「应用 ▾」下拉（7 个插件工具，`render_plugins_tool_menu`）；页头去掉「N 已装 · N 市场」副标题。
  - **提示词页**：页头收敛为「添加条目」+ `⋯`（菜单含 刷新 / 写回提示文件 / Pi 提示词资源），去掉「写回提示文件」副标题；工具 pill 行改为「当前应用 ▾」下拉（5 工具，`render_prompts_tool_menu`）+ 说明文字。
  - **会话页**：页头去掉「N 个会话 · 工具 · 按项目分组」长副标题，右侧只留「刷新」+ `⋯`（菜单：正文搜索开/关、搜索正文、清空选择、删除选中，`render_sessions_more_menu`）；8 个工具 pill 行改为「应用 ▾」下拉（`render_sessions_tool_menu`）+ 会话计数，搜索框保留。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` 500 通过/0 失败；实机截图核对插件页（下划线页签 + 应用下拉）、提示词页（页头 2 项 + 应用下拉）、会话页（应用下拉 + 计数 + 搜索）。

- 2026-12-31（续163）：**全局页「?」帮助浮层 + 会话按时间/按项目分组 + 用量页页头收敛**（对照 CC Switch 4.0.67）。
  - **「?」帮助**：新增 `SwitchApp.help_tip` + `help_button(key, title, body)`（20px 圆形 ? 按钮，点击弹出浮层；Esc/「点击关闭」收起），`render_help_tip` 浮层定位在内容区左上；接入 MCP / Skills / 插件 / 提示词 / 会话 / 授权中心 / 用量统计 七个全局页标题旁。
  - **会话分组切换**：新增 `session_group_time`（false 按项目 / true 按时间），工具栏搜索框右侧加「按时间 | 按项目」分段控件（cc-switch 同款）；按时间模式分组为 今天 / 昨天 / 近 7 天 / 近 30 天 / 更早。
  - **用量页页头**：去掉「配额 / 余额 / 重置倒计时」副标题，标题旁加「?」帮助。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` 500 通过/0 失败；实机截图核对会话页（? 按钮 + 按时间/按项目分段 + 帮助浮层弹出）。

- 2026-12-31（续164）：**用量页筛选区对齐 cc-switch**（对照 CC Switch 4.0.67 用量统计页）。
  - **页头收敛**：右侧只保留「口径：剩余/已用」+「全部刷新」+ `⋯`（年度报告 / 导出数据 / 显示设置收进菜单，`render_usage_more_menu`）。
  - **日期范围下拉**：原「7 天 / 14 天 / 30 天 / 全部」按钮组改为下拉（当天 / 近 7 日 / 近 14 日 / 近 30 日 / 全部，`render_usage_range_menu`），新增「当天」选项。
  - **应用筛选 chips**：19 个工具的 pill 按钮改为紧凑圆角 chip（h24 / 11 号 / 选中金色底），从 3 行压缩为 2 行。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` 500 通过/0 失败；实机截图核对用量页（页头 3 项、日期下拉、紧凑筛选 chips）。

- 2026-12-31（续165）：**授权中心页头与插件页「添加市场」主按钮**（对齐 cc-switch）。
  - 授权中心页头去掉 i18n 副标题，只留图标 + 标题 + `?` 帮助（与其余全局页一致）。
  - 插件页页头新增实心主按钮「添加市场」（对齐 cc-switch `+ 添加市场`）：点击切到「市场」页签并提示在下方输入来源后安装/添加。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` 500 通过/0 失败。

- 2026-12-31（续166）：**插件页页头再收敛**（对齐 cc-switch：刷新市场 + 添加市场 + ⋯）。
  - 页头「刷新」按钮收进 `⋯` 溢出菜单（`render_plugins_more_menu`），页头只留「添加市场」（实心主按钮）+「刷新市场」（条件显示）+ `⋯`。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` 500 通过/0 失败。

- 2026-12-31（续167）：**插件页重复「加载中…」修复**。
  - 插件页状态行在加载中时与列表空态文案重复显示「加载中…」，改为状态为「加载中…」时不渲染状态行（三处视图分支同步）。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` 500 通过/0 失败。

- 2026-12-31（续168）：**应用页页头「?」帮助**。
  - `render_apps_page` 在 `row` 闭包借用 `cx` 之前构造 `help_apps`（`help_button("help-apps", …)`），页头标题旁接入 `?` 帮助按钮；至此 8 个全局页（MCP/Skills/插件/提示词/会话/授权中心/用量/应用）均有 `?` 帮助。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` 500 通过/0 失败。

- 2026-12-31（续169）：**会话行相对时间**（对齐 cc-switch 会话列表「刚刚 / N 分钟前 / N 小时前 / N 天前」）。
  - 新增 `relative_time_label(mtime)`，会话行「删除」按钮前显示相对时间。
  - 验证：`cargo check --workspace` 0 错误/0 项目警告；`cargo test --workspace` 500 通过/0 失败。
