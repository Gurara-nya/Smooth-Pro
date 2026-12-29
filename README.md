# Smooth Pro

在 Windows 11 上，把桌面、笔记和文件放到一起。只需要一款应用也可以，随时能从应用中心补装其余组件。

**[下载 Windows x64 离线安装包](https://github.com/Gurara-nya/Smooth-Pro/releases/download/v1.0.0/Smooth-Pro-1.0.0-Setup-x64.exe)**　·　[发行说明与校验值](https://github.com/Gurara-nya/Smooth-Pro/releases/latest)　·　[构建和添加组件](docs/build.md)

![Smooth Pro 安装向导，选择需要的应用](docs/choose.png)

## 第一次使用

1. 下载并打开 `Smooth-Pro-1.0.0-Setup-x64.exe`。这是未签名的 Windows 11 x64 发行版。可在 PowerShell 中运行 `Get-FileHash .\Smooth-Pro-1.0.0-Setup-x64.exe`，与发行页的 `SHA256SUMS.txt` 对照。
2. 选择应用。在「启动与入口」中分别决定哪些应用安装后打开、哪些在登录 Windows 时启动。两列默认都关闭。确认页会列出程序和快捷方式的变化。
3. 从开始菜单打开 **Smooth Pro 应用中心**。可以启动组合、补装应用、修复程序文件，或只移除其中一款。安装目录为 `%LOCALAPPDATA%\Programs\Smooth Suite`，包含离线安装文件。全部安装约占 104 MiB，无需管理员权限。

| 启动与入口 | 我的应用 |
| --- | --- |
| ![分别设置打开和登录启动](docs/dark-options.png) | ![按需启动和管理应用](docs/manage.png) |

**已经使用独立版？** 应用中心只管理自己安装的副本。相同应用共用原有用户数据，旧目录不会被迁移或删除。请先保存工作并退出独立版，再运行套件中的同一款应用。如果旧版已设置登录启动、文件夹接管、AI 事件联动或文本关联，先在原程序中解除需要转移的项目。

## 选哪些应用

| 应用 | 版本 | 单独使用 |
| --- | --- | --- |
| [Smooth Pro](desktop/README.md) | `0.6.0+pro.18.files.1` | 桌面任务栏、顶部灵动岛、通知和文件中转站 |
| Smooth Notepad | `0.2.0` | 文本编辑、速记、Markdown 预览、文件比较与草稿恢复 |
| Smooth Files | `2.3.1` | 多标签和双栏浏览、快速预览、压缩包和网络驱动器 |

| 桌面 | 笔记 | 资源管理器 |
| --- | --- | --- |
| ![Pro 设置](docs/desktop.png) | ![笔记示例](docs/notepad.png) | ![Files 双栏浏览](docs/files.png) |

- **笔记 + Files**　编辑文件时按 `Ctrl + Alt + E`，在 Files 中选中原件。
- **Pro + Files**　运行 Pro 后，可以从 Files 把本地文件送到中转站，再从中转站定位原件。中转站保存路径，原件仍在原处。
- **Pro + 笔记**　笔记可跟随 Pro 的外观。按 `Ctrl + Shift + 空格` 查看中转站列表。
- **三款一起用**　在笔记中按 `Ctrl + Alt + S`，Files 会把当前已保存的本地文件路径交给正在运行的 Pro。Files 无需提前打开窗口。

![根据安装组合显示联动说明和恢复入口](docs/guide.png)

## 桌面接管、更新和卸载

- **先试用桌面。** 从应用中心选择「试用」，或让 Pro 随启动组合打开，均保留 Windows 任务栏和快捷键。试用仍使用正常配置。完整启动、单独的 Pro 快捷方式和 Pro 登录启动使用完整模式。切换模式前先退出 Pro。如果系统任务栏异常隐藏，可在「使用与联动」选择「恢复任务栏」。
- **文件夹与 Win + E。** 按需在 Files 设置的「系统集成」中启用。使用默认文件管理器时需要 Files 在后台运行。安装程序不会主动更改文件夹或文本文件关联。
- **更新。** 保存工作，退出要更新的应用和应用中心，运行新版安装包，核对更改后确认。套件由本仓库发布，应用中心不会在后台下载更新。
- **移除。** 先解除自己启用的系统接管、压缩包注册、AI 联动及外部关联，退出对应应用，再从「添加或移除」调整。完整卸载也可以从「维护与卸载」或 Windows 已安装的应用进入。应用中心退出后由 Windows PowerShell 清理自身文件。卸载保留设置、笔记、草稿和共享列表。笔记的本地草稿未加密，位于 `%LOCALAPPDATA%\Smooth Notepad\Drafts`。

## 源码和许可

应用中心的源码在 [src](src/)，采用 [GPL-3.0-only](LICENSE)。桌面程序是基于 [fursonek/smooth v0.6.0](https://github.com/fursonek/smooth/tree/v0.6.0) 的独立分支，与上游和 Microsoft 无隶属关系。[desktop](desktop/) 保留桌面源码与原项目说明，[对应的完整源码包](https://github.com/Gurara-nya/Smooth-Pro/releases/download/v1.0.0/Smooth-Pro-1.0.0-Desktop-Source.zip) 另含锁定依赖和离线构建配置，安装 Pro 时也会写入 `Smooth\Pro-Files\source.zip`。

Notepad 和 Files 作为独立应用以二进制形式随包提供。Files 保留 MIT 许可与第三方声明，Notepad 附带 Scintilla、Lexilla 许可和 Rust 依赖声明。各自的许可和说明位于安装目录内。
