# 未完 · Weiwan

未完是 Windows 和 Android 的本地音乐播放器。Windows 可用版为 M1（0.2.0），Android 可用版为 M2（0.3.0）。[开发进度](docs/progress.md)

## Windows

便携版位于 `target/Weiwan-M1-windows-x64.zip`。解压到可写文件夹，双击 `Weiwan.exe`。`weiwan.portable` 让应用把数据库、歌词修正和缓存保存在同目录的 `data/`。常规模式使用 `%LOCALAPPDATA%\Weiwan\`。

使用 Windows x64、Rust MSVC 工具链（本次验证版本 1.100.1）和 Visual Studio C++ 构建工具。在仓库根目录使用 PowerShell 7 构建并运行。

```powershell
cargo build --locked --release -p weiwan-windows-app
./target/release/Weiwan.exe
```

首次启动会读取 `E:\音乐`。在设置里可以添加、排除、移除音乐文件夹，暂停或取消扫描。音乐源文件以只读方式打开。

- 双击歌曲会从当前视图建立队列。右键可插播、加入歌单、收藏、编辑显示信息或重新定位不可用文件。
- `Ctrl+F` 搜索，`Ctrl+J` 打开队列，`Ctrl+L` 打开歌词。同步歌词支持译文、点行跳转和每首歌独立的时间偏移。
- 默认关闭窗口后继续在托盘播放。双击托盘图标可恢复，托盘菜单可退出。重启会恢复队列和暂停位置。
- 设置支持 JSON 备份预览、合并或替换。歌单支持 M3U8 交换。制作带许可清单的便携包请运行 `./tools/package-windows.ps1`。

以下命令运行工作区测试、检查 UI，并单独生成截图。

本项目供个人自用。日常 Android 验证选一台 Android 14 或 16 模拟器，真机以用户的 Android 17 手机为准。单个测试最多 3 分钟，息屏播放默认观察 1 分钟。[验收要求](docs/未完_Weiwan_本地音乐播放器_PRD_v1.2.md#5-非功能需求资源稳定性与测试)

```powershell
cargo test --locked --release --workspace
./tools/ui-lint.ps1
cargo build --locked --release -p weiwan-ui-gallery
./target/release/ui-gallery.exe --screen songs --layout desktop --size 1200x760 --scale 1 --theme light --out ./target/songs.png
./target/release/ui-gallery.exe --all --out ./target/gallery
```

自动截图在内存中渲染，Windows 原生渲染基准在独立后台桌面运行。想手动查看 Gallery 时加 `--interactive`。

### Git 中的验收材料

Git 保留阶段报告、测试夹具、各阶段代表截图和 Android 模拟器实测图。M2 手机矩阵使用 `--all --layout mobile --out ./docs/screenshots/m2` 生成。完整的 `--all` 命令同时生成桌面截图。EXE、ZIP、APK、构建缓存和本地签名材料由根目录的 `.gitignore` 排除。

## Android

手机安装 `target/Weiwan-M2-android.apk`，适用于 Android 8.0（API 26）及以上的 arm64 手机。可以复制到手机后点开，也可以通过 `adb -s <设备序列号> install -r target/Weiwan-M2-android.apk` 安装。在 x86_64 模拟器上使用 `target/Weiwan-M2-android-acceptance.apk`，这个验收包同时包含 arm64-v8a 和 x86_64。

首次启动后点“授予文件访问权限”。Android 11 及以上会打开系统的“所有文件访问权限”设置，Android 8–10 使用系统存储权限弹框。回到未完，点“选择音乐文件夹”，勾选一个或多个目录，再点“添加并扫描”。选择器会推荐已存在的 `Music` 和 `音乐`。进入“设置”可增删目录、重新扫描，或导出歌单和 JSON 备份。

底部“音乐库”“搜索”“歌单”各自保留浏览位置。点歌曲播放，点迷你播放器展开封面、歌词和队列。移到后台或划掉应用界面后，可继续从系统媒体卡或耳机媒体键控制播放。

在仓库根目录使用 PowerShell 7 构建。需要 JDK、Android SDK 36、Build Tools 36.0.0、NDK 30.0.14904198，并设置 `ANDROID_HOME`。脚本会使用本机 Android 开发签名，核对签名与包内架构后写入 `target/`。

```powershell
rustup target add aarch64-linux-android
cargo install cargo-ndk --version 4.1.2 --locked
./tools/package-android.ps1

# 双架构验收包
rustup target add x86_64-linux-android
./tools/package-android.ps1 -Acceptance
```

设备、格式、后台播放和截图见 [Android M2 验收记录](docs/decisions/android-m2.md)。

## 技术记录

- [模块结构](docs/architecture.md) 与 [架构及许可选择](docs/decisions/m0-architecture.md)
- [Windows 渲染和扫描基线](docs/performance.md) 与 [音频格式、重采样和设备切换](docs/decisions/windows-audio-m0.md)
- [UI/UX 规范](docs/ui-spec.md) 与 [M0 截图](docs/screenshots/m0)

本项目源码采用 [MIT 许可](LICENSE)。
