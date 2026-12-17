# 原麦克风能不能只给通话加音乐

**后续进展**　独立 DLL 已通过 [Windows SDK 加载和跨进程自检](apo-extension.md)。下文记录早期信号和测试对象实验，二者均未接入真实麦克风。

2026 年 12 月 15 日 · Windows x64 · [回到 SameHear](../README.md) · [Windows 通话通路调研](windows-call-routes.md)

**离线混音和模拟接收保护通过，真实接收程序的识别仍待验证。** 如果微信和另一个会议软件都请求通信模式，只按模式放行就可能让两边听见音乐。现在第二个模拟通信实例加入时，两边都会停止加入音乐。详见[接收范围和音效兼容性检查](apo-receivers.md)。这个实验没有安装驱动、注册音频效果、启动真实麦克风、采集桌面声音、发起通话或更改设备设置。

## 先听 10 秒

两段文件使用同一句中文合成语音。请留意第 5 秒，报数进行到一半时音乐会停下。

| 样音 | 0–5 秒 | 5–10 秒 |
| --- | --- | --- |
| [A · 模拟通话](SameHear-apo-call.wav) | 人声和伴奏同时出现 | 只剩原来的人声，播放器仍在运行 |
| [B · 同时进行的普通录音](SameHear-apo-recording.wav) | 只有人声 | 与 A 逐个采样点相同 |

两份文件都为 48 kHz 单声道、16 位 PCM，各 480,000 帧。[生成程序](../crates/samehear-apo-lab/examples/compare.rs)从[原始样本](SameHear-call-60s.wav)分离出前 10 秒的报数和随后 10 秒的音乐。它只把音乐送进现有的 [Rust 混音器](../crates/samehear-audio/src/mixer.rs)，分享音量设为 100%，再将音乐副本交给实验模块。人声只在接收端加入一次。样音在生成时对齐了起点，不能用来推算通话延迟。

生成程序同时检查普通、RAW 和通信三条模拟流。另用 Python 读取写出的 WAV，前 240,000 帧的 A 减 B 恰好等于原伴奏，后 240,000 帧 A 与 B 完全一致，B 全程等于原报数。第 5 秒后还有 99,476 帧非零人声，验证了停止分享时人声仍在继续。样本没有经过微信、QQ、Discord、网络编码或客户端降噪。

## 验证到哪一层

```text
模拟播放器 → 现有音乐处理 → 只传音乐的共享缓冲区
                                 ↓
模拟麦克风 → 检查处理模式、授权和数据时效 → 符合条件才叠加 → 模拟接收端
```

| 检查 | 观测 | 限制 |
| --- | --- | --- |
| 录音范围 | 指定为通信模式且明确允许的流听见音乐。默认、RAW、未知模式和仅用于查询效果的实例均保留原声 | 模式和授权由测试给定。实际录音软件也可能选通信模式 |
| 两条通话同时运行 | 关闭保护的对照测试中两条都收到音乐。默认保护下，第二条通话在第 5 秒加入时撤销分享，原通话与手动停止的样音逐字节相同 | 要求通信实例连接同一条实验通路。真实系统中尚未确认哪条流属于哪个程序 |
| 停止与重启 | 主动停止会关闭并清空本次缓冲，下一次处理保留人声。新接收端跳过加入前的数据，旧会话不能读新分享 | 已经交给通话软件的音频无法撤回 |
| 意外退出 | 另一个 Windows 测试进程写入合成音乐后直接退出，跳过清理。即使还有缓存，模拟时钟到达最后一次写入后 50 毫秒时也只传原声 | 进程退出和共享内存是真实的。时间由测试推进，50 毫秒是实验阈值，超时前可能还有余音 |
| 故障与静音 | 设备、登录会话或分享编号不符，静音、权限未知、时钟回退或数据失效时不加音乐。缓冲不足时保持人声，积压时舍弃旧音乐 | 标识为模拟值。静音数据块只表示这段没有人声，不能由此推断用户按了静音键 |
| 格式与时钟 | 16、32、44.1、48、96 kHz 单双声道均通过。正负约 417 ppm 叠加分包抖动各模拟 60 秒，未见测试音中断。降到 16 kHz 时，12 kHz 测试音比 1 kHz 低至少 60 dB | 这组信号验证仅覆盖所列条件，音质和真实负载仍需实测 |
| Windows 接口 | 测试用 COM 对象覆盖初始化、格式协商、锁定、处理、重置、效果查询与开关。停用后再开启也不会恢复原分享 | 测试程序直接调用，单声道 48 kHz 浮点。没有交给 Windows 音频引擎加载，也没有生成可安装组件 |

## 还差的关键一步

**优先查清谁会收到声音。** Windows 的[流效果和模式效果](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/audio-processing-object-architecture)能按流或按模式处理。[APO 初始化参数](https://learn.microsoft.com/en-us/windows/win32/api/audioengineextensionapo/ns-audioengineextensionapo-apoinitsystemeffects3)列出设备、处理模式和效果查询标志，没有直接提供通话程序的进程号。桌面端可以把[音频会话的进程号](https://learn.microsoft.com/en-us/windows/win32/api/audiopolicy/nf-audiopolicy-iaudiosessioncontrol2-getprocessid)用于发现风险。跨进程会话也会给出一个进程号，且这个编号只代表创建者。现有[播放会话检测](../crates/samehear-audio/src/platform/playback.rs)已区分这种返回值。仅见一个活动进程也不足以证明它对应某个效果实例。

建议按以下顺序决定是否继续原麦克风方案。

1. **验证接收范围。** 先确认能否把真实录音流关联到目标客户端。在获准的环境对照通话、普通录音和第二条通话的实际处理模式、效果实例和静音行为。若无法可靠区分，需要隔离时改用由通话软件单独选择的输入。
2. **验证设备支持和恢复。** 在获准的测试环境先用只传原声的扩展。确认安装、停用、卸载可恢复，默认麦克风、原厂降噪和 Voice Clarity 不受破坏。保留原麦克风名称仍可能需要首次安装音频组件。
3. **验证远端听感。** 先测微信一对一语音，再测 QQ 和 Discord。用[同一份 60 秒素材](call-check.md)对比说话前后相同的旋律，检查音乐是否被过滤。原麦克风方案还要单独验证停止分享后能继续说话，以及切设备、挂断重拨和崩溃后的行为。

本次未进行上述实机步骤。v0.2.0 的通话输出仍限于已识别的 VB-CABLE。

## 开发与复查

本轮通过了 80 项 Rust 测试（其中 43 项属于本实验）、11 项前端测试和 6 项配置对照测试。格式检查及 Clippy 严格检查通过。自动测试在内存里重新生成两段音频并与仓库里的 WAV 逐字节比对，不会改写文件。

[独立实验模块](../crates/samehear-apo-lab/)只在测试和样音生成时依赖现有音频引擎。桌面应用不依赖它。下面的命令可在项目根目录复查，最后一条会重新生成两份试听文件。需要已缓存依赖的 Windows x64 Rust 环境。

```powershell
cargo test --locked --offline -p samehear-apo-lab
cargo run --locked --offline -p samehear-apo-lab --example compare
```

- [共享缓冲区](../crates/samehear-apo-lab/src/bus.rs)按每次分享新建，存放最多 100 毫秒的 48 kHz 双声道浮点帧。每路有独立读取位置。整块读取后再次检查覆盖和停止状态。正常退出时擦除缓冲，异常退出时靠超时停止读取，映射要等最后一个持有者释放。测试进程通过[匿名共享映射](../crates/samehear-apo-lab/tests/windows_rt/mapping.rs)交换合成数据，尚未解决系统音频进程的访问控制和内存驻留。
- [接收策略](../crates/samehear-apo-lab/src/receiver.rs)对未确认的接收范围默认保留人声。已知静音也阻止音乐。明确允许时，[混音器](../crates/samehear-apo-lab/src/lib.rs)对标为静默的人声块可以只输出音乐。[重采样](../crates/samehear-apo-lab/src/resample.rs)仅作用于音乐，语音保持原采样率。实验最大回调长度为 20 毫秒。
- [Windows 回调测试](../crates/samehear-apo-lab/tests/windows_rt.rs)使用人工初始化参数和受控音频缓冲区。[分配检查](../crates/samehear-apo-lab/tests/allocations.rs)在被测的 Rust 核心处理路径中没有发现堆分配或释放。微软的[正式实现要求](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/implementing-audio-processing-objects)还包括初始化、格式协商、配置、系统效果接口，以及实时路径的内存不可分页等条件。普通测试进程中的匿名映射没有提供这一保证。
