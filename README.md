# Terraform Tools — OpenIDEA 插件

把 [hashicorp/vscode-terraform](https://github.com/hashicorp/vscode-terraform) 的 Terraform 开发体验搬进 OpenIDEA：由 `terraform-ls` 驱动补全、实时诊断、跳转、悬停和格式化，本插件补充 provider 依赖补全、代码片段、悬停文档补充、CLI 工作流（init / validate / plan / apply / destroy / workspaces）、Problems 校验诊断与 Module/Provider Explorer；另外附带参考 [hieven/terraform-visual](https://github.com/hieven/terraform-visual) 的 `terraform plan` 架构图。

> 文件类型对齐 vscode-terraform：内置 `.tf` / `.tfvars` / `.hcl` 之外，插件额外贡献 `.tfcomponent.hcl`、`.tfdeploy.hcl`、`.tfmock.hcl`、`.tfquery.hcl`、`.policy.hcl`、`.policytest.hcl`（HCL 语法 + terraform-ls，需要允许 `process:terraform-ls`）、`.terraform-version` 和 `.tfstate`。
>
> OpenIDEA 已经内置 HCL/Terraform 语法高亮（tree-sitter）和文件图标，但**不自带 `terraform-ls` 二进制**。要让补全、实时诊断、跳转、悬停和格式化工作，需要先安装 `terraform-ls`（推荐 0.39+；可用 `resources/scripts/install-terraform-ls.sh` 安装到 OpenIDEA 托管工具目录 `tools/terraform-ls/bin`）。Provider 级别（如 `aws_instance` 的属性）补全和文档还要求先在模块目录执行 `Terraform: Init` 下载 provider schema。

## 功能对照

| vscode-terraform 功能 | OpenIDEA 中的实现 |
| --------------------- | ----------------- |
| 语法高亮 / IntelliSense / 跳转 | 内置 `languages/terraform.toml` + `terraform-ls`（本插件直接复用） |
| 保存时格式化 | `terraform-ls` 提供；另有 **Terraform: Format Files** 调用 `terraform fmt` |
| 代码片段 | 贡献 22 个 Terraform 片段（resource、variable、module、dynamic、for、moved、import、removed、check 等） |
| `terraform init / validate / plan` 等命令 | **Terraform** 命令组，详见下表 |
| 语法校验与诊断 | `terraform-ls` + **Terraform: Validate**（`terraform validate -json`，结果进入 Problems） |
| Terraform Module & Provider Explorer | 左侧工具窗 **Terraform Explorer** |
| HCP Terraform Workspaces/Runs | 暂未实现（需要 token/密钥与 `net:app.terraform.io` 权限） |
| Terraform MCP Server 集成 | 暂未实现（可后续作为 `[[contributes.mcpTools]]` 或外部 MCP 配置接入） |

## 架构可视化（Terraform Architecture）

底部工具窗 **Terraform Architecture** 把最新的执行计划展开为模块分组的依赖图：

- **Plan & Visualize** 在 IDE 终端运行 `terraform plan -out=.openidea.tfplan`，结束后自动执行 `terraform show -json .openidea.tfplan` 并刷新图。
- 也可以先手动执行 `terraform plan -out=.openidea.tfplan`，再点 **Reload plan**；打开视图时会自动读取已存在的 `.openidea.tfplan`。
- 图形内容：
  - **模块容器**：`root` 与每个 `module.*`（含嵌套模块，如 `module.app.module.db`），标题栏显示资源数量。
  - **资源卡片**：`resource` 与 `data` 数据源；左侧色条 + 右上角标签表示计划动作：创建（绿）、更新（黄）、删除（红）、替换（紫）、读取（蓝）、无变更（灰）。
  - **依赖边**：来自 `configuration` 中的表达式 `references`、`depends_on`，以及模块输入变量（`var.*`）和模块输出（`module.x.output`）的引用关系；仅绘制当前可见的节点之间的边。
  - **模块内顺序**：按依赖拓扑排序，被依赖的资源排在前。
- 交互：
  - 拖动平移、滚轮缩放、**Fit** 适应窗口；节点可双击（或详情面板按钮）跳转到 `.tf` 声明位置。
  - 顶部搜索框按地址/类型/名称/提供商/模块过滤；点击摘要条的 Create / Update / … 切换该动作的显示。
  - **Graph / List** 两种视图；点击资源在右侧查看详情。
  - 详情面板列出动作、地址、类型、提供商、模块、声明位置、属性变更（`before → after`）以及 **Depends on / Used by** 依赖列表；敏感属性按计划里的 `sensitive` 标记显示为 `(sensitive value)`，仅应用后可知的属性显示 `(known after apply)`。
- 数据与安全：
  - 计划文件保存为当前模块目录的 `.openidea.tfplan`（`terraform init` 在无 provider 时不会创建 `.terraform/`，所以不放进去）；建议加入项目的 `.gitignore`。
  - 解析后的图模型按模块缓存在插件的私有目录（`host::fs::plugin_dir()`），重新打开视图可立即显示；重新执行计划或 **Reload plan** 会刷新。
  - 值为 `true` 的 `before_sensitive` / `after_sensitive`（含嵌套对象）会被遮蔽，不会发给 Web 视图。
  - 为避免一次性把超大计划塞进消息，最多绘制 2000 个资源 / 8000 条边，每个资源最多列出 10 个变更属性（超出部分在界面和摘要中标注数量）。

## Terraform 编程体验

与 vscode-terraform 对齐的编码功能由 **内置 Terraform 语言支持 + `terraform-ls` + 本插件** 共同提供：

| 能力 | 来源 | 说明 |
| ---- | ---- | ---- |
| 语法高亮、注释、缩进、文件图标 | OpenIDEA 内置 + 本插件 | tree-sitter HCL，覆盖 `.tf/.tofu/.tfvars/.hcl`；插件通过 `fileIcons` 为 `.tf/.tofu/.tfvars/.tfstate/.tfplan/.terraform.lock.hcl` 及 Stack/Deploy/Mock/Search/Policy 文件提供始终生效的 Terraform 图标，并附带可选的 Terraform 文件图标主题（含 Redis/MySQL/PostgreSQL/Kafka 等品牌图标） |
| 自动补全 / IntelliSense（块、资源属性、变量、模块输出） | `terraform-ls` + 本插件 | provider 属性与文档需要先在模块目录运行 `Terraform: Init` 下载 provider schema；`required_providers` 里的 provider 条目、`source` 地址、`source`/`version`/`configuration_aliases` 由插件补齐 |
| 实时语法/语义诊断 | `terraform-ls` | 打开/编辑时即时校验 |
| 跳转定义、引用、重命名、文档符号 | `terraform-ls` | 变量、局部值、资源、模块输入输出 |
| 悬停文档 | `terraform-ls` + 本插件 | 块、函数、元参数、类型与 provider 资源参数文档来自 LS（需 init）；插件补充 LS 未覆盖的 provider 来源地址、provider 标签与模块 source（本地/Registry/Git）。可在设置中打开 `hover.offlineDocs` 获取内置函数/块/类型离线文档兜底 |
| 代码片段 | 本插件 | resource、variable、module、dynamic、lifecycle、for、provider、terraform、moved、import、removed、validation、provisioner、count、for_each、depends_on、tags、check 等 22 个 |
| 格式化 | `terraform-ls` / `Terraform: Format Files` | 编辑器格式化或 `terraform fmt` 命令 |
| CLI 校验诊断 | `Terraform: Validate` | `terraform validate -json` 结果发布到 Problems |
| Module / Provider Explorer | 本插件 | 左侧工具窗按目录展示环境/模块地图（Workspace、初始化状态、计划状态、资源数量、模块调用）与提供商文档链接 |
| HCP Terraform / MCP Server | 未实现 | 当前专注本地开发体验；HCP 需要额外网络/密钥权限，MCP 可先用外部配置接入 `hashicorp/terraform-mcp-server` |

> 重要：OpenIDEA 不自带 `terraform-ls` 二进制。需要安装 `terraform-ls`（推荐 0.39+，可用 `./resources/scripts/install-terraform-ls.sh` 安装到 OpenIDEA 的托管工具目录 `.../ai.l0ng.openidea/tools/terraform-ls/bin` 与 `~/.local/bin`）。安装后若状态栏语言服务器曾显示缺失，执行一次 **Restart Language Servers** 或重新打开项目即可。
>
> Provider 级别的属性补全、悬停文档和深度校验依赖 `terraform init` 下载的 schema：在对应模块/环境目录执行 `Terraform: Init`（或终端 `terraform init`）后，`terraform-ls` 会索引 provider schema。

## 在哪里找到插件

插件是按需激活的：打开项目本身不会自动弹窗，Terraform 文件打开后才会加载代码。可以用这些入口：

- **状态栏**：显示当前模块、Workspace、是否已初始化以及计划状态（无计划 / 计划就绪 / 计划过期），点击展开菜单可直接执行 Init / Validate / 健康检查 / Plan & Visualize / Apply / Destroy / Refresh / Outputs / Workspace 等命令；未聚焦 Terraform 文件时显示“未选择模块”，可点击菜单选择目标模块。
- **编辑器标签栏**：打开 `.tf` / `.tfvars` 文件后，编辑器右上角出现 ▶（生成计划并可视化）和架构图标（查看架构图）两个按钮。
- **编辑器右键菜单**：在 Terraform 文件上右键，可直接看到 Plan & Visualize、Show Architecture、Validate、Format Files、Init、Show Outputs。
- **通知提示**：首次打开 `.tf` 文件激活插件时会弹出一条带操作按钮的提示（同一台机器 12 小时内只提示一次）。
- **左侧工具窗**：**Terraform Explorer**（环境/模块地图：按目录列出根模块与子模块，显示 Workspace、是否初始化、计划状态、资源/数据源数量，以及该目录调用的 module 与提供商；点击目录或模块可跳转）。
- **底部工具窗**：**Terraform Architecture**（架构图）。
- **Search Everywhere / Tools 菜单**：所有 `Terraform: …` 命令。

## 命令

所有命令都在 **Terraform** 分类下，可在 Search Everywhere（Actions）或 **Tools** 菜单中找到；Plan/Validate/Health/Format/Init/Init Current Folder/Show Outputs 也在 Terraform 文件的右键菜单里。**Plan、Validate、Health、Apply、Init Current Folder、Workspace、Output 等命令会按当前打开的 Terraform 文件所在目录（模块目录）执行**（`terraform -chdir=<module>`），与 vscode-terraform 一致，因此多模块/多环境仓库可以直接在对应模块里运行。**未聚焦任何 Terraform 文件时不会静默回退到项目根目录**，而是弹出模块选择器，由用户明确选择目标（取消则命令中止）。

| 命令 | 行为 |
| ---- | ---- |
| Terraform: Init | 在项目根目录的终端运行 `terraform init` |
| Terraform: Init Current Folder | 在**当前 Terraform 文件所在目录**运行 `terraform init`（多模块仓库常用） |
| Terraform: Validate | 运行 `terraform validate -json`，把诊断发布到 Problems，并弹出错误/警告数量通知 |
| Terraform: Check Module Health | 只读检查当前模块：Terraform CLI 版本、是否初始化、Workspace、已保存计划是否过期、Backend、本地状态文件与校验结果，并在只读标签页中给出健康报告 |
| Terraform: Format Files | 当前编辑器是 Terraform 文件时格式化该文件，否则运行 `terraform fmt -recursive` |
| Terraform: Plan | 在当前模块目录运行 `terraform plan -out=.openidea.tfplan`，成功后后台刷新架构图 |
| Terraform: Plan & Visualize | 同上，并自动打开 **Terraform Architecture** 视图 |
| Terraform: Show Architecture | 打开架构图视图（有缓存或已存在的 `.openidea.tfplan` 时自动加载） |
| Terraform: Show Plan Impact Report | 根据已保存计划生成只读 Markdown 影响报告：模块/Workspace/计划新鲜度、操作数量摘要、删除与替换资源清单、按模块与 Provider 统计、变更属性明细（敏感值沿用脱敏结果） |
| Terraform: Apply | 确认后应用当前模块：有已保存计划则 `terraform apply .openidea.tfplan`，否则运行 `terraform apply`。确认框会显示目标模块、Workspace、计划是否过期以及计划摘要（新增/更新/替换/删除数量，以及将删除或替换的资源列表）；若计划已过期，会优先提示重新生成计划 |
| Terraform: Destroy | 确认框显示目标模块与 Workspace，并要求输入模块目录名（根目录为项目目录名）后才会在终端运行 `terraform destroy` |
| Terraform: Refresh State | 在终端运行 `terraform refresh` |
| Terraform: Show Outputs | 运行 `terraform output -json`，在只读 JSON 标签页中打开；标记为 `sensitive` 的输出值会被替换为 `(sensitive value hidden)` 并提示隐藏数量 |
| Terraform: Select Workspace | 列出工作区并选择，切换后提示结果 |
| Terraform: New Workspace | 输入名称并运行 `terraform workspace new <name>` |
| Terraform: Generate Bug Report | 输入问题描述并生成带环境信息的预填 GitHub issue 链接 |
| Terraform: Open Plugin Permissions | 打开 Settings › Plugins 的权限页（用于授权 `process:terraform-ls` 等可选权限） |

长耗时命令在 IDE 终端中执行（可停止、可交互输入）；`validate`、`fmt`、`output`、workspace 等短命令在后台任务里运行并在完成时通知。校验、输出等失败会显示 Terraform 的 stderr 摘要。

## Terraform Explorer

左侧工具窗扫描项目内所有 `.tf` / `.tofu` 文件：

- **Modules**：`module` 块及其 `source`、`version`。本地模块（`./`、`../`）点击打开其目录下的 `main.tf`（或首个 `.tf`）；Registry / Git 模块点击在浏览器打开对应页面。
- **Providers**：合并 `terraform { required_providers { … } }` 与 `provider "x" {}` 块，显示 `source`、版本约束，以及从各模块 `.terraform.lock.hcl` 读取到的已安装版本；点击打开 Terraform Registry 文档页。
- 自带轻量 HCL 词法读取（支持注释、字符串转义、heredoc、单行块与嵌套块），无需先运行 `terraform init`。

## 权限（Capabilities）

| 权限 | 用途 |
| ---- | ---- |
| `project.read`（必需） | 读取项目根目录、查找/读取 `.tf` 文件、发布 Problems 诊断、打开声明位置 |
| `storage`（必需） | 记录正在执行的计划和校验诊断文件列表，空闲回收后仍能续上状态 |
| `editor.read`（必需） | 获取当前编辑器路径，`fmt` 决定格式化单个文件还是递归格式化 |
| `events`（必需，低风险） | 监听文件打开/聚焦/编辑事件，在 `module` / `resource` 行尾刷新数据库引擎标签 |
| `process:terraform`（可选，高风险） | 运行 `terraform` CLI、打开终端会话 |
| `process:terraform-ls`（可选，高风险） | 为 Stack/Deploy/Mock/Search/Policy/PolicyTest 文件启动 terraform-ls 语言服务器 |

拒绝 `process:terraform` 时插件仍可加载并显示 Explorer 与 UI，但所有 CLI 命令会给出可操作的提示（在 **Settings › Plugins** 中授权）。Terraform 可执行文件在每次启动前由宿主校验路径与内容哈希。

## 安装

需要 OpenIDEA（插件 API ≥ 1.19）和 [terraform-ls](https://github.com/hashicorp/terraform-ls)（补全、诊断、跳转、格式化依赖它；`resources/scripts/install-terraform-ls.sh` 可一键安装到 OpenIDEA 托管工具目录与 `~/.local/bin`）。

```sh
git clone https://github.com/jackiesre721/openidea-terraform.git
cd openidea-terraform

# 修改源码后重新构建（依赖的 OpenIDEA 插件 SDK 由 Cargo 从 GitHub 拉取）
./build.sh

# 方式 A：直接作为链接插件加载（开发时热重载）
cargo install --locked --git https://github.com/l0ng-ai/openidea ide-host --bin openidea-plugin
openidea-plugin check .
openidea-plugin link .

# 方式 B：在 OpenIDEA 里 Settings › Plugins › Install Plugin from Disk… 选择本目录
```

首次加载时在 Settings › Plugins › Terraform Tools 批准权限：`project.read`、`storage`、`editor.read`、`events`，以及可选的 `process:terraform`（运行 terraform CLI）和 `process:terraform-ls`（为 Stack/Policy/Search/Mock/Deploy 文件启动语言服务器）。安装 `terraform-ls` 后可用 **Terraform: Open Plugin Permissions** 快速打开权限页。

## 开发

```
.
├── plugin.toml                # 清单：命令、视图、语言、菜单、片段、设置
├── Cargo.toml                 # 独立 workspace
├── build.sh                   # 编译为 dist/plugin.wasm
├── settings.schema.json       # 插件设置页
├── src/
│   ├── lib.rs                 # 插件入口：状态、trait 实现与命令分发
│   ├── commands.rs            # CLI 工作流：validate/fmt/outputs/workspace/提示/bug report
│   ├── arch_view.rs           # 架构视图：plan 加载与缓存、Web 消息、终端事件
│   ├── explorer_view.rs       # Terraform Explorer 树视图与交互
│   ├── util.rs                # Terraform 调用、模块目录解析、文件扫描、格式化辅助
│   ├── docs.rs                # Terraform 内置函数/块/参数/类型的悬停文档与补全
│   ├── plan.rs                # terraform show -json → GraphModel（模块、引用边、属性 diff、脱敏）
│   ├── explore.rs             # .tf 词法读取：模块/提供商扫描、lock 文件版本、资源声明定位
│   └── tests.rs               # 插件集成测试（MockHost）
├── resources/
│   ├── web/                   # 架构图 Web 视图（无外部依赖、无网络）
│   │   ├── index.html
│   │   ├── i18n.js            # 中英文静态文案
│   │   ├── style.css
│   │   └── app.js             # SVG 布局/交互、列表、详情面板
│   ├── languages/             # Stack/Deploy/Mock/Search/Policy/PolicyTest/Version/State 语言定义
│   ├── snippets/terraform.json    # Terraform 代码片段
│   ├── icons/terraform.svg        # 插件图标
│   ├── testdata/                  # 由真实 terraform plan 生成的 JSON fixture
│   └── scripts/
│       └── install-terraform-ls.sh
└── locales/zh-CN.json         # 界面中文翻译
```

常用命令（在仓库根目录执行）：

```sh
# 1. 单元测试（MockHost + 纯函数 + 真实 plan JSON fixture）
cargo test

# 2. 编译为 wasm32-wasip2 组件并写入 dist/plugin.wasm
./build.sh

# 3. 校验清单/权限/视图/语言/片段/设置（openidea-plugin CLI）
openidea-plugin check .

# 4. 链接到本机 IDE 并在 Settings › Plugins 中 Reload
openidea-plugin link .
```

`terraform-ls` 安装：`./resources/scripts/install-terraform-ls.sh`（默认 0.39.1，可传版本号）。

Web 视图与插件的消息协议（`resources/web/app.js` ↔ `src/lib.rs`）：

- 页面 → 插件：`{op:"ready"}`、`{op:"plan"}`、`{op:"reload"}`、`{op:"open", file, line}`。
- 插件 → 页面：`{type:"init", locale}`、`{type:"model", model}`、`{type:"empty"}`、`{type:"status", state, message?}`（`state` 为 `planning | parsing | ready | error`）。
- Web 视图在沙箱 iframe 中运行，仅能通过 `openidea.postMessage` / `openidea.onMessage` 与插件通信，不能访问网络；所有文件读取、进程执行和打开编辑器都由 Rust 侧处理。

## 与 hashicorp/vscode-terraform 的对照

功能参考了 `hashicorp/vscode-terraform` v2.40.1 的架构与行为。vscode-terraform 的主要结构：

- **语言客户端**：一个 LSP client 连接 `terraform-ls`，携带 `initializationOptions`（增强校验、`validateOnSave`、`prefillRequiredFields`、索引忽略目录、root modules、terraform path/timeout 等）、自定义 semantic tokens / reference-count code lens（可选）/ Terraform 版本请求；触发 `terraform-ls.module.calls` / `.providers` 自定义请求渲染树视图；`init/validate/plan/apply` 命令通过 `workspace/executeCommand` 发给 `terraform-ls` 执行（plan/apply 也可开终端让用户改命令）。
- **本插件对应关系**：
  - 语言检测/高亮/LSP：OpenIDEA 内置 + 本插件补齐 8 个 vscode 文件类型；LSP 本身使用 IDE 内置 `terraform-ls` 客户端（`initializationOptions` 由 IDE 控制，目前发送空配置；可在 Settings › Tools 的 Language Servers 中按服务器覆盖）。
  - init/validate/plan/apply：本插件命令；按当前文件所在模块用 `terraform -chdir=…` 执行，Apply 带确认，Validate 发布 Problems 诊断；比 vscode 额外提供 fmt/destroy/refresh/output/workspaces/架构图。
  - Module Explorer：本插件静态扫描 `module` 块（vscode 走 `terraform-ls.module.calls` 当前文档自定义请求）。
  - Provider Explorer：静态扫描合并 `required_providers`/`provider`，并从 `.terraform.lock.hcl` 读取已装版本（vscode 走 `terraform-ls.module.providers`）。
  - 悬停文档：块、函数、元参数、类型与 provider 资源/参数说明由 `terraform-ls` 提供（provider 需 `terraform init`）；插件只补充 LS 未覆盖的 provider 来源地址/provider 标签/模块 source，默认不重复追加离线文档（可在设置中开启 `hover.offlineDocs`）。
  - 代码片段、状态栏、右键菜单、编辑器标签栏按钮：本插件额外提供。
- **尚未复刻**：HCP Terraform（Workspaces/Runs 视图、登录/组织选择/运行日志，`src/features/terraformCloud.ts` + `src/providers/tfc/` + `src/api/terraformCloud/`）、Terraform MCP Server 注册（依赖 Docker/Podman 运行 `hashicorp/terraform-mcp-server`）、Telemetry。Generate Bug Report 已实现。

## 插件设置

Settings › Plugins › Terraform Tools：

- **Offline language docs in hover**（`hover.offlineDocs`，默认关）：`terraform-ls` 已提供块/函数/元参数/类型/资源的悬停文档，默认不再重复追加；当语言服务器不可用时可打开，由插件离线文档兜底。
- **Complete provider requirements**（`completion.providerRequirements`，默认开）：`required_providers` 与 `provider` 标签内的补全。
- **Explorer file scan limit**（`explorer.maxFiles`，默认 400，20–5000）：Explorer 扫描 `/ 源码定位的 `.tf/.tofu` 文件上限。
- **Quiet notifications**（`notifications.quiet`，默认关）：关闭信息类通知（首次提示、计划/应用/校验/健康检查/格式化/工作区切换完成通知）；警告和错误仍会显示。

`terraform-ls` 本身的配置（`enableEnhancedValidation`、`validateOnSave`、`prefillRequiredFields`、索引忽略目录、`rootModules` 等）由 IDE 的语言服务器设置控制；插件不重复配置。

## 已知限制与后续方向

- `terraform plan` 要求先执行过 `terraform init`（否则终端会显示 Terraform 自己的报错，按提示先 Init 即可）。
- 工作区/模块目录：Plan/Validate/Health/Apply/Destroy/Refresh/Output/Workspace 等命令按当前打开的 Terraform 文件所在模块目录执行；没有打开 Terraform 文件时会弹出模块选择器，不再静默使用项目根目录。
- Plan 文件使用当前模块目录下的 `.openidea.tfplan`，不会自动修改项目的 `.gitignore`；生成计划时会检查根目录与模块目录的 `.gitignore`，未被忽略时弹出警告（健康检查也会列出该项）。
- `terraform-ls` 的格式化、补全等仍由内置语言服务器提供；本插件不重复实现。
- 暂不包含：HCP Terraform（Workspace / Run 视图与 token 登录）与 Terraform MCP Server 注册；MCP 可先在 Settings › Agents › MCP 中配置 `hashicorp/terraform-mcp-server`。
