# OpenIDEA C# Toolkit

OpenIDEA 0.1.62 插件，面向通用 C#/.NET 项目，不依赖任何被开发项目的 UI 框架。

## 安装与使用

在 **Settings > Plugins > Install Plugin from Disk** 中选择 `dist/openidea.csharp-toolkit-0.4.0.oiplugin`。开发时也可以运行 `openidea-plugin link .`，然后在 Plugins 中加载或刷新链接。浏览项目不需要授予执行 `dotnet` 的权限；需要构建、运行、发布时单独授权，并只在信任的工作区使用。

- 从 **Find Action** 运行 **.NET: Open Selection as Solution or Project**，选择 `.sln`、`.slnx`、`.csproj`、`.fsproj` 或 `.vbproj`。文件在当前工作区外时，通过宿主打开它的父目录；在工作区内打开入口文件时，插件也会尝试显示 **.NET Solution**。
- 在 **.NET Solution** 中展开解决方案文件夹、项目及依赖，双击源码进入原生编辑器。`Ctrl+Alt+R` 刷新，若与现有绑定冲突，可在 Settings > Keymap 中调整。
- 右键解决方案或项目，可构建、清理、重新构建及还原；项目上还可选择启动项目或进入发布。通过 **.NET: Run Startup Project** 运行保存的项目，输出进入宿主日志标签页。
- **.NET Publish** 可选择项目、配置、TFM、RID、输出目录、自包含、ReadyToRun、单文件、Trim、Native AOT 和调试符号。可预览命令、保存/载入命名配置、导入/导出静态 `.pubxml`、按多个 RID 顺序发布，并查看实时输出或取消。

- **.NET Developer Habits** 支持检测 Visual Studio (`vswhere.exe`) 和 VS Code (code --version)，选择并保存 Rider、VS 或 VS Code 快捷键偏好，再通过宿主 Keymap 设置绑定建议。检测需要相应进程权限。

## Rider 风格的代码导航

- **.NET: Go to Symbol**：在 Find Action 中运行，按名称搜索工作区索引中的 .NET 符号，选择结果跳转到源文件对应位置。索引未完成时结果可能不全。
- **.NET: File Structure**（`Ctrl+F12`）：按源文件顺序列出当前文件的成员，可搜索并跳转。
- **.NET: Go to Definition**、**.NET: Go to Implementation**、**.NET: Find Usages**（`Alt+F7`）：以编辑器光标所在符号为起点。用法在搜索选择框中显示，最多返回 200 项。

工作区符号搜索使用宿主索引；文件结构、定义、实现和用法依赖可信工作区中为该文件运行的语言服务器，并需要 `code.semantics` 权限。光标查询另需 `editor.read`。插件不捆绑语言服务器；实际支持 C#、F#、VB 的范围由宿主和已配置的服务决定。快捷键冲突时可用 Find Action 或在 Settings > Keymap 中调整。

## NuGet：扫描、预览与批量升级

1. 在 **.NET Solution** 中右键项目或解决方案，选 **.NET: Manage NuGet Packages**。也可在 **NuGet** 工具窗口的 **Options** 指定相对工作区路径。
2. 选择 **Installed / Outdated / Vulnerable / Deprecated / Search results**，点击 **Scan**。清单使用已有的还原资产；首次使用请先 **Restore**。搜索和过期扫描可指定包源；留空使用 NuGet 配置。默认升级只选择稳定版本，也可限制为同一 major/minor 下的补丁升级。版本兼容性由还原检查，不能代替构建和测试。
3. 在 **Outdated** 报告中双击包行切换选中状态，选择 **Preview selected** 或 **Preview all upgrades**，核对项目前后版本，再点 **Apply and restore**。仅应用时需要额外授权 `project.write`。
4. 应用先保存项目文件快照，再执行锁定模式还原。失败、取消或超时会尝试还原项目文件；如果关闭窗口或文件被另行修改，备份会保留。在原工作区通过 **Recover pending update** 重试恢复。恢复不会覆盖其它编辑。取消或恢复后请重新 **Restore** 以刷新生成的资产。

扫描需支持 JSON 包清单的 .NET SDK（7.0.200 起）；搜索需 .NET SDK 8.0.2xx 或更新版本。升级只处理项目中无条件、明确指定 `Version` 属性的直接 `PackageReference`。Source 选项只筛选扫描或搜索结果，不覆盖真正还原所用的 `NuGet.Config`。有锁文件时，工具不会自动改锁；需要走项目约定的更新流程。

## 构建与验证

需要 PowerShell、Git、Rust stable，以及与 OpenIDEA 0.1.62 匹配的 `openidea-plugin` CLI。执行：

```powershell
./build.ps1 -Test -Pack
```

首次运行会在忽略的 `.sdk/` 目录初始化 SDK，并校验版本。脚本运行测试、编译 `wasm32-wasip2`，并用官方 CLI 校验组件和安装包。解析与适配器测试覆盖 `.sln`、`.slnx`、项目引用、源码树展开、启动项目、发布参数、NuGet 报告、批量事务和取消回滚。要在桌面验收，请安装或链接插件，打开含至少两个项目的 `.slnx`，展开源码并打开 `.cs` 文件，再运行 Build、启动项目和 Publish。

## 架构

- `src/solution.rs`：不依赖宿主的路径处理、解决方案和项目 XML 解析。
- `src/navigation.rs`：工作区符号索引、语言服务查询与编辑器跳转。
- `src/nuget.rs`、`src/nuget_edit.rs`：NuGet JSON 报告、参数构造和保留项目格式的局部版本编辑。
- `src/nuget_view.rs`、`src/nuget_transaction.rs`：原生工具窗口、宿主进程和带恢复日志的更新。
- `src/publish.rs`：不依赖宿主的发布参数、RID 批处理、环境变量和前后置任务校验。
- `src/publish_profile.rs`：静态文件夹 `.pubxml` 解析/生成、路径安全和导入限制。
- `src/publish_view.rs`、`src/publish_runner.rs`：发布配置 UI、确认保存、顺序执行、日志、超时和取消。
- `src/environment.rs`：VS/VS Code 检测、快捷键建议和迁移限制说明。
- `src/lib.rs`、`src/source_tree.rs`：OpenIDEA 视图、菜单命令、存储、文件和进程接口。
- `plugin.toml`：插件清单、权限、菜单与快捷键。

## 尚未与 Rider 对齐

- 原生 File > Open 和系统文件关联由宿主控制；插件不替换宿主关联。Solution 的源码树按工作区目录展示，不是完整 MSBuild 评估结果，尚未解析所有配置映射、条件项、导入属性或链接文件。
- 语义导航尚无独立的结构树、持久化用法结果面板或程序集反编译；需要在桌面配好语言服务后实测。
- NuGet 暂不支持安装、卸载、手选版本和降级；也不会自动改动中央包管理、条件项、版本区间、`packages.config` 或非纯 UTF-8 的项目文件。
- Publish Profile 采用宿主原生表单，而非 Rider 双栏配置树；`.pubxml` 仅支持静态文件夹发布子集。配置删除仅作用于插件存储，不删除磁盘上的 `.pubxml`。清理选项执行 `dotnet clean`，不会递归删除任意发布目录。
- 启动项目仅接入 `dotnet run`；调试器接入、多选项目构建批处理和独立 Problems 诊断仍待完善。宿主尚未提供全局 keymap 写入接口，迁移向导仅保存偏好并引导手工配置。
