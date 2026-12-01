# 未完 · Weiwan

Windows 和 Android 的本地音乐播放器。当前交付为 v1.2 需求中的 M0 技术验证。阶段状态与设备实测记录见 [开发进度](docs/progress.md)。

## Windows

使用 Windows x64、Rust MSVC 工具链（本次验证版本 1.100.1）和 Visual Studio C++ 构建工具。在仓库根目录使用 PowerShell 7 构建并运行。

```powershell
cargo build --locked --release -p weiwan-windows-app
./target/release/Weiwan.exe
```

启动后自动读取 `E:\音乐`，按标签或文件名显示歌曲。可搜索歌名、歌手或专辑，双击歌曲或点“播放全部”。底部播放栏支持暂停、恢复、切歌、进度和音量。播放器源码只读打开音乐文件。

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

保留源代码、Cargo 锁文件、Gradle Wrapper、测试夹具、阶段报告、三张 Gallery 示例和 Android 模拟器实测截图。其余 Gallery 图片用上面的 `--all` 命令生成；要还原 M0 截图目录，可将 `--out` 指向 `./docs/screenshots/m0`。EXE、APK、构建缓存和本地签名材料由根目录的 `.gitignore` 排除。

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
