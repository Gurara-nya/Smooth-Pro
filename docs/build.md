# 构建与增添应用

## 重新生成离线安装包

应用中心使用 C# 和 WPF，目标为 .NET Framework 4.7.2、Windows x64。构建机需要 Windows、Python 3.12、带 Roslyn 的 .NET SDK 和 .NET Framework 4.7.2 Targeting Pack。本版用 .NET SDK 10 构建。运行安装包不需要 SDK 或 Python。

在仓库根目录放好从同一版本发行页下载的安装包，执行

```powershell
python build.py --reuse .\Smooth-Pro-1.0.0-Setup-x64.exe --test
```

构建器把输入文件作为二进制数据读取，用组件标识定位嵌入的压缩包，按清单逐项读取并核对 `components.lock.json`。此步骤不会运行输入安装包。输出位于 `out`，包括安装包、桌面完整源码归档和 SHA-256 文件。安装包由每款应用的独立资源和一个应用中心组成，因此各组件能在断网时补装。构建器不会直接编译三个应用。

桌面程序的单独构建方法见 [桌面说明](../desktop/README.md)。要离线构建，请解压发行页的 `Desktop-Source.zip` 并进入含 `Cargo.toml` 的目录。需要 Rust MSVC、Visual Studio C++ 工具和 Windows SDK。

```powershell
cargo build --profile dist --locked --offline -p smooth-shell
```

## 增添一个应用

1. 在 [components.json](../components.json) 的 `Apps` 中加一条记录。使用稳定的小写 `Id`、唯一名称和独立的相对目录。不要复用原有应用的目录。升级时保留原标识和目录，修改组件版本与套件版本。
2. 准备 `build/input/<Id>/`，将新程序的可分发文件放入其中。其他应用也按同一结构放在 `build/input`。文件可从已核对版本的安装目录按清单复制。列出全部需要安装的程序、动态库、说明、许可与必要源码，目录内未列出的文件不会打包。
3. `LaunchArgs` 指定组合启动参数，`LoginArgs` 指定 Windows 登录参数。两者都用于启动应用自身的可执行文件。无需参数时用空字符串。单独打开默认无参数。新增专用功能时，在 [Management.cs](../src/Management.cs) 增加相应按钮，在 [Windows.cs](../src/Windows.cs) 增加必要的卸载前检查。
4. 在 `Links` 中声明可选联动。仅当选中了 `Needs` 的全部应用、且未选中 `Unless` 时显示该说明。排序靠前的可用联动会出现在选择页。「使用与联动」显示所有适用项。实际通信由应用实现，清单不会替应用建立通信。
5. 核对来源、版本、数据目录和分发许可。首次引入或有意更新程序后执行 `python build.py --pin --test`，检查锁文件差异。普通构建使用 `python build.py --test`。新版本需补充相应的安装组合与升级测试。

示例记录如下，图标支持 `desktop`、`note`、`folder` 和默认的方格。

```json
{
  "Id": "calendar",
  "Name": "Smooth Calendar",
  "Title": "日历",
  "Version": "1.0.0",
  "Folder": "Smooth Calendar/App",
  "Exe": "smooth-calendar.exe",
  "Summary": "日程和提醒",
  "Icon": "grid",
  "Color": "#328780",
  "LoginArgs": "",
  "LaunchArgs": "",
  "Hint": "打开日历查看今天的安排。",
  "Files": ["smooth-calendar.exe", "LICENSE"]
}
```

## 安装行为

- 应用中心保留在 `%LOCALAPPDATA%\Programs\Smooth Suite\Smooth Center.exe`。同目录的 `suite.json` 保存组件版本和入口选项。可执行文件路径和启动参数只取自编译进程序的清单。
- Pro 位于 `Smooth\Pro-Files`，笔记位于 `Smooth Notepad\App`，Files 位于 `Smooth Files\App`。这三个相对目录使原程序可以直接互相定位，快捷方式启动也适用。共享中转站由 Pro 持有，笔记通过 Files 发送路径。
- 文件先在同卷临时目录中解包并逐项核验 SHA-256，再更换程序文件、快捷方式和当前用户的注册项。发生可捕获错误时逆序恢复。回退记录在内存中，不提供断电恢复保证。个人文件应存放在应用数据目录或文档目录。
- 当前版本支持增加组件、修改选项、原位更新和独立移除。将来移除清单中的旧文件、改名、合并目录或删除组件标识时，需要提供显式迁移。未知的已安装组件会阻止旧版安装包写入。

## 测试

`--test` 编译独立测试程序，在隔离目录、测试快捷方式和临时的 HKCU 子键中验证安装、切换组合、修复、启动项冲突和回退，并在 `build/preview` 生成离屏画面。测试还会启动一次隔离的清理进程，核对应用中心退出后自身文件被移除。

装有 pywin32 时，可另行执行 `python tests/window.py out/Smooth-Pro-1.0.0-Setup-x64.exe`，在私有桌面上打开并关闭正式向导。它不会点击安装或变更当前用户配置。
