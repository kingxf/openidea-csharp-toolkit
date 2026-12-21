# OpenIDEA C# Toolkit

OpenIDEA 0.1.62 插件，面向通用 C#/.NET 项目，不依赖任何被开发项目的 UI 框架。

## 安装与使用

在 **Settings > Plugins > Install Plugin from Disk** 中选择 `dist/openidea.csharp-toolkit-0.1.0.oiplugin`。开发时也可以运行 `openidea-plugin link .`，然后在 Plugins 中加载或刷新链接。浏览项目不需要授予执行 `dotnet` 的权限；需要构建、运行、发布时单独授权，并只在信任的工作区使用。

- 从 **Find Action** 运行 **.NET: Open Selection as Solution or Project**，选择 `.sln`、`.slnx`、`.csproj`、`.fsproj` 或 `.vbproj`。文件在当前工作区外时，通过宿主打开它的父目录；在工作区内打开入口文件时，插件也会尝试显示 **.NET Solution**。
- 在 **.NET Solution** 中展开解决方案文件夹、项目及依赖，双击源码进入原生编辑器。`Ctrl+Alt+R` 刷新，若与现有绑定冲突，可在 Settings > Keymap 中调整。
- 右键解决方案或项目，可构建、清理、重新构建及还原；项目上还可查看包列表、选择启动项目或进入发布。通过 **.NET: Run Startup Project** 运行保存的项目，输出进入宿主日志标签页。
- **.NET Publish** 可选择项目、配置、TFM、RID、输出目录、自包含、ReadyToRun、单文件、Trim、Native AOT 和调试符号。可先预览参数，再运行发布。

## 构建与验证

需要 PowerShell、Git、Rust stable，以及与 OpenIDEA 0.1.62 匹配的 `openidea-plugin` CLI。执行：

```powershell
./build.ps1 -Test -Pack
```

首次运行会在忽略的 `.sdk/` 目录初始化 SDK，并校验版本。脚本运行测试、编译 `wasm32-wasip2`，并用官方 CLI 校验组件和安装包。解析与适配器测试覆盖 `.sln`、`.slnx`、项目引用、源码树展开、启动项目及发布参数。要在桌面验收，请安装或链接插件，打开含至少两个项目的 `.slnx`，展开源码并打开 `.cs` 文件，再运行 Build、启动项目和 Publish。

## 架构

- `src/solution.rs`：不依赖宿主的路径处理、解决方案和项目 XML 解析。
- `src/publish.rs`：不依赖宿主的发布参数构造与校验。
- `src/lib.rs`、`src/source_tree.rs`：OpenIDEA 视图、菜单命令、存储、文件和进程接口。
- `plugin.toml`：插件清单、权限、菜单与快捷键。

## 尚未与 Rider 对齐

- 原生 File > Open 和系统文件关联由宿主控制；插件不替换宿主关联。Solution 的源码树按工作区目录展示，不是完整 MSBuild 评估结果，尚未解析所有配置映射、条件项、导入属性或链接文件。
- NuGet 目前只查看包列表，未实现包源搜索、批量升级、预览及回滚。
- 发布表单尚无 `.pubxml` 配置管理、清理输出、执行前后任务或批量 RID。
- 启动项目仅接入 `dotnet run`；调试器接入、构建批处理、独立 Problems 诊断和 VS / VS Code 习惯迁移仍待实现。
