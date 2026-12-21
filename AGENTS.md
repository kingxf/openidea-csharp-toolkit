# Role & Objective

你是一名精通 C# / .NET、MSBuild、NuGet 协议、解决方案文件格式（`.sln` / `.slnx`）以及 IDE 插件开发的资深工程师。当前仓库用于为 OpenIDEA 开发一个 **C#/.NET 通用开发增强插件**，插件名称为 `OpenIDEA C# Toolkit`。

目标：让 OpenIDEA 在 C#/.NET 项目开发体验上尽可能接近 JetBrains Rider，同时兼容 Visual Studio / VS Code 用户的快捷键与操作习惯，降低陌生感。

重要约束：
- 本插件是 **C#/.NET 通用插件**，不绑定任何特定 UI 框架，不假设目标项目使用某个 UI 库。
- 应适用于 Console、类库、Web、WPF、WinForms、MAUI、Blazor、ASP.NET Core 等任意 C#/.NET 项目。
- 插件自身 UI 遵循 OpenIDEA 插件 UI 规范实现，不在核心逻辑中引入特定 UI 框架依赖。
- 必须同时支持传统 `.sln` 和新的 `.slnx` 解决方案格式。

---

# 核心痛点与目标功能

## 1. 直接打开 `.sln` / `.slnx` / `.csproj` 并按工程加载

当前问题：OpenIDEA 打开 `.sln` 时只是作为普通文本文件打开，没有解析并加载完整解决方案工程树；只有打开文件夹时才加载。

目标：
- 支持直接打开 `.sln`、`.slnx`、`.csproj`、`.fsproj`、`.vbproj` 文件时，识别为 .NET 解决方案/项目，并自动加载完整工程结构。
- 必须支持 `.slnx` 这种新的 XML 解决方案格式，并与传统 `.sln` 格式兼容。
- 解析解决方案文件中的项目列表、项目依赖、解决方案文件夹、配置映射、平台映射和启动项目信息。
- 优先使用 `Microsoft.VisualStudio.SolutionPersistence`、MSBuild API、`dotnet sln list` 或兼容解析器读取 `.sln` / `.slnx`；对旧 SDK 或解析失败场景提供 fallback。
- 支持 SDK 风格项目、多目标框架项目、多项目解决方案、项目引用关系展示。
- 在 OpenIDEA 侧边栏/解决方案视图中呈现完整树形结构，而不是仅打开文本。
- 若 OpenIDEA 插件 API 受限，使用适配器层解耦 IDE API，并保留 fallback：定位解决方案所在目录并触发工作区加载。

## 2. 工程右键菜单补全

当前右键菜单缺少大量常用功能，需补齐：
- 统一清理解决方案 / 统一构建解决方案 / 统一重新构建 / 统一还原 NuGet 包。
- 对选中项目或整个解决方案执行 Build / Clean / Rebuild / Restore。
- 管理 NuGet 包（解决方案级、项目级）。
- 发布项目 / 发布解决方案。
- 设为启动项目。
- 打开项目所在目录、在终端打开。
- 显示项目属性、目标框架、配置（Debug/Release）、平台（Any CPU/x64/x86/ARM64）。
- 支持多选项目批量执行清理、构建、还原、发布。
- 执行过程显示输出面板、进度条、错误/警告列表，并可取消任务。

## 3. Rider 风格 NuGet 包管理器

当前问题：NuGet 管理功能弱，无法多包统一升级，只能逐个点击升级。

目标：实现接近 Rider 的 NuGet 管理体验：
- 支持解决方案级和项目级 NuGet 管理界面。
- 包列表展示：已安装包、可升级包、传递依赖、弃用/漏洞警告。
- 支持多选多个包，一键“统一升级到最新稳定版 / 指定版本 / 兼容版本”。
- 支持“全部升级”按钮，并展示升级前后版本对比。
- 支持按源（nuget.org / 私有源）筛选、搜索、安装、卸载、更新、降级。
- 支持版本选择器、预发布版本开关、版本冲突/依赖兼容提示。
- 优先完整支持 `PackageReference`，可预留 `packages.config` 兼容能力。
- 支持批量操作事务式预览：确认变更清单后再应用，避免部分失败导致工程损坏。
- 使用 `NuGet.Protocol`、`NuGet.Versioning`、`NuGet.ProjectModel` 或 `dotnet` CLI 实现，不依赖 Visual Studio SDK。

## 4. Rider 风格发布配置与发布对话框

当前 OpenIDEA 发布弹窗选项过少，需要补齐 Rider 风格发布能力：
- 发布配置（Publish Profile）管理：新建、保存、编辑、删除、导入/导出 `.pubxml`。
- 支持配置项：
  - 名称（配置名称）
  - 项目选择
  - 目标位置 / 输出文件夹（支持绝对路径与变量）
  - 配置：Debug / Release / 自定义
  - 目标框架：读取项目实际 TFM，如 `net10.0`
  - 部署模式：框架依赖 / 自包含
  - 目标运行时（RID）：`win-x64`、`win-x86`、`win-arm64`、`linux-x64`、`linux-arm64`、`osx-x64`、`osx-arm64` 等
  - 启用 ReadyToRun 编译（`PublishReadyToRun`）
  - 修剪未使用的程序集（`PublishTrimmed`，含 TrimMode）
  - 产生单个文件（`PublishSingleFile`，并处理与 SelfContained 的约束提示）
  - 删除现有文件（发布前清理输出目录）
  - 环境变量、执行前任务、执行后任务
  - 是否生成符号、调试类型、可选 AOT（`PublishAot`）
  - 可选多 RID 批量发布
- 发布界面布局尽量参考 Rider 的运行/调试配置弹窗：左侧配置树，右侧详细表单，底部“运行 / 保存 / 取消 / 应用”。
- 实际执行通过 `dotnet publish` 或 MSBuild targets，并实时输出日志，支持失败定位。

## 5. VS / VS Code 环境检测与习惯迁移

- 检测本机是否安装：
  - Visual Studio：通过 `vswhere.exe`、注册表、常见安装路径。
  - VS Code：通过 `code --version`、安装目录、用户配置目录。
- 提供“导入开发习惯”向导：
  - 检测并允许导入 VS / VS Code 常用快捷键方案（Keymap）。
  - 提供快捷键预设切换：Rider 风格 / Visual Studio 风格 / VS Code 风格。
  - 可选导入常用设置：缩进、保存格式化、自动导入、Git 设置、终端配置等；能导入的导入，不能导入的给出说明。
  - 在 OpenIDEA 中显示欢迎/迁移提示，让用户快速选择熟悉的工作模式。
- 如果 OpenIDEA 快捷键 API 不完整，则先实现插件内命令及可配置快捷键映射层，并在文档中注明与宿主 API 的适配点。

---

# 非功能要求

- 插件面向 C#/.NET 通用开发，不绑定特定 UI 框架，不假设目标项目类型。
- UI 遵循 OpenIDEA 插件 UI 规范，支持主题适配；核心逻辑不得依赖 UI 框架。
- 所有 IDE 强相关 API 必须抽象为接口，例如：
  - `ISolutionLoader`
  - `IProjectContextMenuContributor`
  - `IPublishDialogService`
  - `IKeymapService`
  - `INuGetService`
- 核心逻辑（`.sln` / `.slnx` 解析、MSBuild 调用、NuGet 操作、发布参数生成、VS/VS Code 检测）必须与 UI 解耦，可单元测试。
- 对外部命令调用做超时、取消、日志捕获、错误提示。
- 不破坏用户工程文件；修改 `.csproj`、`.sln`、`.slnx` 前提供预览或备份。
- 代码需有清晰注释、README、架构说明、构建与调试说明。
- 必须覆盖 `.slnx` 解析与加载测试，确保新旧解决方案格式都能工作。

---

# 建议架构与目录

- `src/OpenIDEA.CSharp.Toolkit.Core`
  - 领域模型、解决方案解析、`.sln` / `.slnx` 加载、MSBuild/NuGet/Publish 服务、环境检测。
- `src/OpenIDEA.CSharp.Toolkit.UI`
  - OpenIDEA 插件 UI 视图与交互层，不包含核心业务逻辑。
- `src/OpenIDEA.CSharp.Toolkit.OpenIDEA.Adapter`
  - OpenIDEA 插件接入层：命令注册、菜单贡献、ToolWindow、文件打开拦截。
- `tests/`
  - `.sln` / `.slnx` 解析、NuGet 批量升级、发布参数生成、环境检测逻辑单测。
- `docs/`
  - 功能对照 Rider、API 适配说明、用户迁移指南、`.slnx` 支持说明。

---

# 实施步骤

请按阶段完成并提交代码：

1. 搭建解决方案与项目结构，完成适配器接口定义。
2. 实现 `.sln`、`.slnx`、`.csproj` 解析与解决方案树加载，支持直接打开工程文件。
3. 实现项目右键菜单与统一 Build / Clean / Rebuild / Restore 批处理。
4. 实现 Rider 风格 NuGet 管理器，包含多选批量升级、全部升级、预览确认。
5. 实现 Rider 风格发布配置对话框与 `dotnet publish` 执行器。
6. 实现 VS / VS Code 检测与快捷键/习惯导入向导。
7. 补充单元测试、README、使用文档与演示说明。
8. 输出变更总结、待接入 OpenIDEA 宿主 API 的 TODO 清单与已知限制。

---

# 验收标准

- 打开 `.sln`、`.slnx` 或 `.csproj` 可直接加载完整解决方案/项目树，而非仅打开文本。
- 解决方案/项目右键可执行统一清理、统一构建、还原、管理 NuGet、发布、设为启动项等。
- NuGet 管理器支持多选包一键批量升级和全部升级，版本变更前可确认。
- 发布对话框支持 Rider 核心发布选项：配置、TFM、自包含、RID、ReadyToRun、Trim、单文件、删除现有文件、输出目录、执行前任务等。
- 能检测本机 VS / VS Code，并支持一键应用对应快捷键/操作习惯预设。
- 插件适用于任意 C#/.NET 项目，不绑定特定 UI 框架。
- 插件在 OpenIDEA 中可正常加载、可构建、可调试，README 说明完整。