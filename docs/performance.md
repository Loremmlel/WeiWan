# M0 性能基线

2026-12-01，TIMI A7S，Ryzen 7 5800H，16 个逻辑处理器，约 32 GiB 内存，RTX 3060 Laptop GPU（驱动 32.0.16.2114），Windows 11 专业版 x64 Build 26300。Rust 1.100.1，Slint 1.19.1，Release 优化构建。

## Windows 渲染器

使用同一个桌面 Gallery 和 1200×760、100% 缩放、浅色歌曲页。夹具含 10,000 首歌曲和 1,257 个专辑，包含中日英文字与 emoji。静置采样时显示窗口，预热 3 秒，之后每秒读一次进程工作集、私有提交量与 Windows GPU Engine WMI 计数器，共 8 次。CPU 使用进程 CPU 时间除以实际采样时长和 16 核。每轮 GPU 取该 PID 各引擎中利用率最高的一个。

| 指标 | Winit Software | Winit FemtoVG / OpenGL |
| --- | ---: | ---: |
| 静置采样总时长 | 12.05 s | 11.04 s |
| 静置 CPU（整机归一） | 0.000% | 0.018% |
| 平均工作集 / 平均私有提交量 | 35.7 / 14.3 MiB | 135.7 / 128.6 MiB |
| 进程静置 GPU | 无该 PID 的引擎实例 | 0%，8 个样本 |
| 工程入口到首张可读回图像 | 124 ms | 785 ms |
| 搜索模型更新 p95，40 次 | 6.16 ms | 3.20 ms |
| 搜索含重绘及像素读回 p95 | 48.99 ms | 55.01 ms |
| 滚动含重绘及像素读回 p95，60 次 | 29.58 ms | 60.01 ms |
| 连续滚动，Slint 连续 4 次每秒帧数 | 46 / 63 / 61 / 61 | 20 / 31 / 29 / 27 |

选择软件渲染作为本机 Windows 默认。它的静置工作集和滚动表现均优于本次 OpenGL 实现；如需复测，可用 `SLINT_BACKEND=winit-femtovg` 显式切换。两者的搜索均达到本机 300 ms 目标。软件渲染的滚动首秒包含预热，稳定段约 61 fps。FemtoVG 4.03 秒间的 AfterRendering 回调为 121 次，约 30.0 fps，其工作集也超出 120 MB 软目标。无像素读回时，以控制台的 Slint 帧数及可用的 AfterRendering 回调衡量滚动，避免把截屏耗时当屏幕呈现帧率。

计时起点为进程内入口，初次截图包括取回像素的成本。本次未清理系统文件缓存。用户态窗口出现、桌面合成器以及物理显示刷新各有独立时序。GPU 表只统计进程自身的引擎。

另用 Windows GPU Engine 性能计数器按进程采样，覆盖启动、40 次搜索、60 次读回与 4 秒连续滚动。在 11.42 s 的 FemtoVG 运行中得到 89 个有效区间，间隔平均 0.123 s，最忙引擎的均值 7.67%，峰值 12.96%。软件渲染 6.42 s 期间采样 50 次，系统未为该进程登记 GPU 引擎。初次对比在交互桌面取得；后续复验工具默认在隔离桌面启动 Winit。现场复验两种渲染器均成功完成隔离采样。

```powershell
cargo build --locked --release -p weiwan-ui-gallery
./tools/measure-renderers.ps1 -Gallery ./target/release/ui-gallery.exe
foreach ($renderer in 'winit-software','winit-femtovg') {
    $env:SLINT_BACKEND = $renderer
    ./target/release/ui-gallery.exe --screen songs --tracks 10000 --size 1200x760 --scale 1 --theme light --benchmark
}
```

## 实际 Windows 曲库

只读扫描 `E:\音乐` 的 62 个文件，全部取得时长，8 首有歌手与专辑标签。含一个 MP3 内容的 .flac 文件；其探测与播放已单独复验。目录中没有同名歌词或约定的目录封面。修正内容探测后的 Release 扫描在系统文件缓存已热时耗时 14 ms。合成的一万项 UI 压测与这里的磁盘扫描属于两种负载，后续扫描吞吐基准需另备足量实际音频。

使用 UI Automation 在实际播放器点“静音”及“播放全部”，核对时间持续推进，再以约 1 秒间隔采样 6 次。实播 6.136 s 时进程消耗 0.641 CPU 秒，整机归一化 CPU 为 0.653%。平均工作集 158.44 MiB，峰值 158.45 MiB，私有提交量 190.57 MiB。音频送入系统设备，静音由播放器增益控制。

该组数据取自首次 M0 验收。审查修订后，歌曲列表和播放栏按 96 px 请求缩略图，专辑网格按 320 px 请求，两个尺寸分别缓存。工作集与私有提交量继续分项记录；更新后的内存数据待同负载复测。

```powershell
cargo run --locked --release -p weiwan-library --example scan -- 'E:\音乐'
```
