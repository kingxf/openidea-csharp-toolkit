# Rider 对齐说明

## 已对齐的日常路径

- 打开 `.sln`、`.slnx`、`.csproj`、`.fsproj`、`.vbproj` 后，在 `.NET Solution` 中查看解决方案文件夹、项目引用、依赖、源码目录和文件。
- 右键项目/解决方案进行 Build、Clean、Rebuild、Restore、NuGet 管理、发布和设置启动项目。
- `Ctrl+F12` 打开文件结构，`Alt+F7` 查找用法；Find Action 中还提供 Go to Symbol、Definition、Implementation。
- NuGet 更新遵循 Rider 的“选择 → 预览变更 → 应用并还原”习惯，失败会保留可恢复快照。
- Publish 使用命名配置、预览/确认和实时可取消队列，避免直接修改 `.csproj`。

## 发布配置的边界

插件导入 `.pubxml` 时只接受无条件 `PropertyGroup` 中的静态文件夹发布属性。拒绝 `Import`、`Target`、条件表达式、MSBuild 动态属性、部署凭据和不明确的 `PublishDir`/`PublishUrl`。这是有意的安全边界：读取配置不能触发任意 MSBuild 代码。

导出的文件会同时写 `PublishDir` 和 `PublishUrl`，兼容 CLI 与 Visual Studio 的文件夹发布习惯。导出操作只创建工作区内的 `Properties/PublishProfiles/<Name>.pubxml`，先显示 XML 并要求确认，再写入并重新读取验证。

## 宿主 API 适配点

- OpenIDEA 当前 SDK 没有插件可调用的“删除工作区文件”接口，所以“删除配置”删除的是插件 storage 中的命名配置；不会伪造删除 `.pubxml`。
- SDK 没有全局 keymap 写入接口。VS/VS Code 向导保存偏好，并显示命令与建议快捷键，实际绑定在 OpenIDEA Settings > Keymap 完成。
- Publish 队列使用 `start_stream`、定时器和 `Child::kill`，支持日志、超时和取消；环境变量通过宿主 `Command` 的显式 `env` 字段传递，不经过 shell。
- `.sln`/`.slnx` 仍由纯 Rust 解析器加载。完整 MSBuild 条件评估、链接项、配置映射和原生 File > Open 接管需要宿主提供 solution model API。
