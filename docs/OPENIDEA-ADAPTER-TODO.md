# OpenIDEA 宿主接入 TODO

- [ ] 提供项目/解决方案原生树的 projection API，使插件可以把 `.sln`/`.slnx` 解析结果合并到宿主 Solution Explorer，而不是维护独立工具窗口。
- [ ] 提供工作区文件删除/回收站 API，届时可实现 `.pubxml` 删除并保留确认和备份。
- [ ] 提供 keymap read/write API，届时把习惯迁移向导从“建议清单”升级为可回滚的真正导入。
- [ ] 提供可取消的 build task API 和统一 Problems sink，将多项目 Build/Clean/Rebuild/Restore 的输出归集到错误/警告列表。
- [ ] 提供 debugger launch/configuration API，替换当前仅能 `dotnet run` 的启动路径。
- [ ] 提供 MSBuild evaluated project model，补齐条件 Item、平台/配置映射、链接文件、设计时属性和中央 NuGet 管理。
- [ ] 允许发布对话框使用左右分栏/配置树控件，以完全复刻 Rider 的 Publish Profiles UI；当前版本使用 SDK 通用 Form。

上述项目均不应让核心模块依赖 UI 框架；新增宿主能力应先放入适配器接口，再由 `.NET` 核心服务消费。
