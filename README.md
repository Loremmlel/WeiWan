# 未完 · Weiwan

未完是 Windows 和 Android 的本地音乐播放器。Windows 当前版本为 0.2.0，对应 v1.2 需求的 M1。Android 当前为 M0 技术验证版。[开发进度](docs/progress.md)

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

```powershell
cargo test --locked --release --workspace
./tools/ui-lint.ps1
cargo build --locked --release -p weiwan-ui-gallery
./target/release/ui-gallery.exe --screen songs --layout desktop --size 1200x760 --scale 1 --theme light --out ./target/songs.png
./target/release/ui-gallery.exe --all --out ./target/gallery
```

自动截图在内存中渲染，Windows 原生渲染基准在独立后台桌面运行。想手动查看 Gallery 时加 `--interactive`。

### Git 中的验收材料

Git 保留阶段报告、测试夹具、各阶段代表截图和 Android 模拟器实测图。M1 全矩阵可用上述 `--all` 命令生成，输出到 `docs/screenshots/m1` 可还原阶段截图目录。EXE、ZIP、APK、构建缓存和本地签名材料由根目录的 `.gitignore` 排除。

## Android

从 `apps/android` 使用 Gradle Wrapper 构建。M0 的 Gradle 与 Rust 均采用 Release，测试包使用开发签名。手机使用 arm64-v8a，桌面 Android 模拟器可选 x86_64。

```powershell
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --version 4.1.2 --locked
Push-Location apps/android
./gradlew.bat assembleRelease -Pm0Probe=true -Pabis=arm64-v8a
Pop-Location
```

首次进入应用点“授予权限”，再读取内部存储的 `Music` 和 `音乐` 文件夹。开发环境、APK 体积、权限与服务验证详见 [Android 集成记录](docs/decisions/android-m0.md)。

## 技术记录

- [模块结构](docs/architecture.md) 与 [架构及许可选择](docs/decisions/m0-architecture.md)
- [Windows 渲染和扫描基线](docs/performance.md) 与 [音频格式、重采样和设备切换](docs/decisions/windows-audio-m0.md)
- [UI/UX 规范](docs/ui-spec.md) 与 [M0 截图](docs/screenshots/m0)

本项目源码采用 [MIT 许可](LICENSE)。
