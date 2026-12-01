# M0 · Windows 音频

2026-12-01 在 Windows 11 专业版 x64（Build 26300）、Rust 1.100.1 Release 上验证。音乐文件夹为 `E:\音乐`，以只读方式打开音频。独立音频探针可从工作区构建。

## 引擎与依赖

桌面端持有可克隆的 `weiwan_playback::Player`。播放、暂停、跳转、停止通过通道交给工作线程，界面读取实际输出进度。Symphonia 分包解码为 PCM。输入与默认输出采样率不同时用 Rubato 的 FFT 重采样器抗混叠、补齐包间余数，结束时裁掉滤波延迟并冲洗尾帧。等采样率直接转换声道。立体声 48 kHz 端点预留的 SPSC 环形缓冲为 200 ms（约 75 KiB）。CPAL 实时回调只读缓冲、调节增益并更新原子计数。最后一批样本到达端点后才结束播放。

使用 WASAPI 共享模式。专用线程注册 `IMMNotificationClient`，监听 Windows 默认渲染端点的 `eConsole` 角色，与 CPAL 的默认设备选择一致。切换时按当前进度重新打开文件、配置目标混音格式，保留播放或暂停状态。当前设备断开时暂停，恢复播放由用户发起。[Microsoft 设备通知文档](https://learn.microsoft.com/en-us/windows/win32/coreaudio/device-events)

| 依赖 | 锁定版本 | 用途 | 许可 |
| --- | --- | --- | --- |
| Symphonia | 0.5.5 | 媒体探测、解封装、解码 | MPL-2.0 |
| CPAL | 0.16.0 | WASAPI 共享输出 | Apache-2.0 |
| Rubato | 0.16.2 | 带抗混叠滤波的重采样 | MIT |
| rtrb | 0.3.6 | 无锁单生产者／单消费者缓冲 | MIT 或 Apache-2.0 |
| windows / windows-core | 0.61.3 / 0.61.2 | 端点变化通知 | MIT 或 Apache-2.0 |
| anyhow | 1.0.105 | 保留解码与输出错误原因 | MIT 或 Apache-2.0 |

项目音频代码采用 MIT。Symphonia 通过 Cargo 依赖按原样链接，发行时保留其 MPL-2.0 许可、源码获取方式及其余依赖的声明。开发机的 FFmpeg 用于生成测试音频，与应用分开发行。[Symphonia 0.5.5 格式与许可](https://docs.rs/crate/symphonia/0.5.5)

## 设备与采样率实测

默认输出为 **27C2A Pro（NVIDIA High Definition Audio）**，另有 **扬声器（Realtek(R) Audio）**，两者混音格式均为 48 kHz、双声道、F32。通过同一 Player 依次播放 1.5 秒低电平信号，探针线性增益为 2.5%。记录的是端点回调和播放进度。

| 输入 | 输入帧 | 48 kHz 输出帧 | 播放终点 |
| --- | ---: | ---: | ---: |
| WAV PCM16，44.1 kHz | 66,150 | 72,000 | 1.500 s |
| FLAC，48 kHz | 72,000 | 72,000 | 1.500 s |
| WAV PCM24，96 kHz | 144,000 | 72,000 | 1.500 s |

另以静音探针对两个**真实系统默认端点**进行切换。播放中从 NVIDIA 迁到 Realtek 后进度继续至 0.672 s，暂停后切回 NVIDIA 保留 0.695 s，再恢复播放并确认进度前进。测试结束逐项读取并确认 Console、Multimedia、Communications 均恢复原值。硬件拔插、蓝牙断开和睡眠唤醒尚待设备专项测试。

独立音频探针的 Release EXE 为 3,327,488 字节。另用 5 秒、44.1 kHz 的双声道静音 PCM 实际重采样输出，进程工作集为 11.48 MiB、私有提交为 2.84 MiB。播放中连续 2.661 秒采样，累计消耗 CPU 0.031 秒（约占单核 1.2%）。此测量仅包含音频探针。

## 格式实测与决策

| 样本 | 结果 |
| --- | --- |
| MP3、FLAC、WAV PCM16/24、AAC-LC（M4A / ADTS）、ALAC（M4A）、Ogg Vorbis | 解码获得非零 PCM，支持样本均可送入 WASAPI 实际播放 |
| `E:\音乐` 中的 FLAC、MP3、WAV | 分别实际播放，暂停后位置保持，跳到 250 ms 后继续播放，再停止 |
| 扩展名为 .flac、内容为 MP3 的真实文件 | 检出 MP3、44.1 kHz、2 声道，完整解码 8,271,407 帧，暂停、跳转和恢复成功 |
| Ogg Opus | 可识别容器，0.5.5 默认注册表缺少 Opus 解码器，明确拒绝播放 |
| HE-AAC 立体声，Fraunhofer `SBRtestStereoAot5Sig1.mp4` | 参考解码识别 HE-AAC / 44.1 kHz。未拦截时同一文件在 Symphonia 只解出 22.05 kHz 核心。现在识别到 AudioSpecificConfig 中的 SBR 或 PS 会拒绝播放 |

Opus 如进入支持矩阵，采用兼容所选 Symphonia 版本的 libopus 适配器，新增 Windows x64 编译和持续解码样本后再标记可用。HE-AAC 保留为限制。仅在比特流内隐式标记 SBR 的文件（例如部分 ADTS）缺少可供当前探测器使用的配置，尚不能可靠区分 AAC-LC。多声道输入尚未纳入 M0，本次覆盖单声道及立体声。M0 播放器一次消费一个文件，连续队列、预解码与 Gapless 按后续阶段推进。[Fraunhofer AAC 测试源](https://www2.iis.fraunhofer.de/AAC/stereo.html) · [Symphonia 上游适配器表](https://docs.rs/crate/symphonia/latest/source/README.md)

## 复验

```powershell
cargo test -p weiwan-playback --release
cargo build -p weiwan-playback --release --example audio-probe
cargo run -p weiwan-playback --release --example audio-probe -- devices
cargo run -p weiwan-playback --release --example audio-probe -- decode <音频文件> ...
cargo run -p weiwan-playback --release --example audio-probe -- play <音频文件> ...
cargo run -p weiwan-playback --release --example audio-probe -- smoke <时长超过一秒的音频文件>
cargo run -p weiwan-playback --release --example audio-probe -- route <时长超过二十秒的音频文件>
```

`route` 模式静音。看到 `playing on` 时，在系统播放设备中切到第二个端点。看到 `restore original output` 时切回原端点。探针检查播放状态、端点标识、暂停进度和恢复后的时间推进，每次切换限时 10 秒。其余播放探针固定使用 2.5% 线性增益。

测试信号可用以下命令生成。对另两组将采样率改为 48,000 / 96,000 Hz，编码和扩展名分别改为 `flac` / .flac、`pcm_s24le` / .wav。测试文件存放在临时目录。

```powershell
ffmpeg -f lavfi -i "sine=frequency=330:duration=1.5:sample_rate=44100" -af volume=0.15 -ac 2 -c:a pcm_s16le "$env:TEMP/weiwan-441.wav"
```

## 审查修复与回归

播放命令排队时，界面可立即读到新歌曲的加载状态或新跳转位置。只有最后一次请求的确认才能结束这个等待状态，恢复播放时也会等待输出线程确认。跳转先准备新读取器和输出流；若目标位置不可达，旧会话维持原有的播放或暂停状态。

解码器允许跳过至多八个连续坏包，遇到后续有效帧即继续。拼接 Ogg 到达新逻辑流时，重新选择轨道和解码器，并在采样率或声道改变时排空旧重采样器。仓库中的两个静音 Ogg/FLAC 测试片段各长 100 ms；拼接后首段 44.1 kHz 单声道的 4,410 帧与后段 48 kHz 立体声的 4,800 帧均能读出，合计输出 9,600 个 48 kHz 双声道帧。

```powershell
cargo test --locked -p weiwan-playback
cargo test --locked -p weiwan-playback --test windows_player -- --ignored
```

第二条命令在现有默认 WASAPI 端点播放两秒静音。测试用另一个较短文件替换待重新打开的路径，分别在暂停和播放时触发一次真实的越界跳转，检查原会话的端点、进度和自然结束状态。系统默认输出保持原设置。
