# M0 架构与许可选择

## 桌面与移动框架

双端使用 Slint 1.19.1，在 Windows 使用 Winit，Android 使用 NativeActivity。桌面样例和 Gallery 共用组件及页面，Gallery 单独编译，避免将测试曲库和测量开关带入播放器。渲染器选择取决于同一版本、同一场景的实测数据，见 [性能基线](../performance.md)。[Slint 渲染器说明](https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backends_and_renderers/)

共享扫描器使用 Lofty 0.25.5，在工作线程读取原始文件。实际曲库中有扩展名为 FLAC、内容为 MP3 的文件，扫描以探测到的真实格式为准。无标签时使用文件名作为歌名，时长缺失保持为空。同目录歌词匹配文件名，目录封面优先取 cover，再取 folder、front。[Lofty 文件探测](https://docs.rs/lofty/0.25.5/lofty/probe/struct.Probe.html)

Gallery 在任何自动截图前安装 Slint TestingBackend 及软件栅格器，调用 `take_snapshot()` 将缓冲区编码为 PNG。逐个尺寸使用独立进程以正确初始化缩放和主题，Windows 子进程禁止创建控制台窗口。真实 Winit 渲染基准通过 Win32 私有桌面运行，隔离失败直接返回错误。只有显式运行播放器或指定 Gallery 的 `--interactive` 参数会打开交互窗口。

## 播放与生命周期

Windows 设备使用系统混音格式。解码与重采样在输出回调外运行，默认渲染端点变更后重建输出流。Android 服务由 Media3 管理音频焦点、媒体会话与锁屏播放，UI 通过控制器访问服务。两端详情及验证分别见 [Windows 音频](windows-audio-m0.md) 和 [Android 集成](android-m0.md)。

## 依赖与许可

| 组成 | 选用许可 | 在工程中的用途 |
| --- | --- | --- |
| 未完源码 | MIT | 仓库根目录 `LICENSE` |
| Slint | Slint Royalty-Free 2.0 | 桌面和手机界面；采用应用内官方 `AboutSlint` 署名方案 |
| Lofty、image | MIT 或 Apache-2.0 | 读取标签与后台生成缩略图 |
| Symphonia | MPL-2.0 | 文件解复用与解码；分发时保留许可和受 MPL 覆盖代码的获取方式 |
| CPAL | Apache-2.0 | WASAPI 共享模式输出 |
| rubato | MIT | 将音源采样率转换为输出端点的采样率 |
| rtrb | MIT 或 Apache-2.0 | 解码线程与音频回调之间的缓冲 |
| AndroidX Media3 | Apache-2.0 | Android 系统媒体会话与 ExoPlayer |
| Lucide | ISC，部分图形保留原 MIT 声明 | 图标随源码附上原始许可 |

项目的 MIT 许可覆盖本项目代码。Slint 署名、图标版权、第三方许可与源码义务随相应组件保留。依赖版本由 Windows 工作区和 Android JNI 工程各自的 `Cargo.lock` 以及 Gradle 配置锁定。[Slint 许可原文](https://slint.dev/agreements/slint-royalty-free-license.pdf) · [Symphonia 项目许可](https://github.com/pdeljanov/Symphonia) · [Media3](https://github.com/androidx/media)
