# 能不能让音乐只进这次通话

**后续进展**　[独立扩展实验](apo-extension.md)已验证在同一条模拟通信流上反复开始和停止，且可用 Windows 端点标识区分输入。最新复查时 EarPods 未出现在活动列表，默认录音和通信输入均为 Realtek。下文保留较早的设备记录。尚未确认微信的真实音效实例归属。

2026 年 12 月 15 日 · Windows 11 x64 · [项目说明](../README.md) · [离线混音与试听](apo-lab.md) · [技术路线](windows-call-routes.md)

**本机已观察到微信通话期间的录音会话，挂断后活动会话归零。** 这项检查没有向通话发送音乐。Windows 的实际录音会话与麦克风流效果实例之间，还缺少可靠的对应关系。第二条通话加入时自动停止分享的行为只在模拟环境中验证过。

## 一次真实微信通话的只读观察

[检查程序](../crates/samehear-apo-lab/examples/inspect-receivers.rs)只查询默认通信录音端点的会话元数据。通话由用户自行发起和挂断。用户无需说话或播放音乐。检查程序没有创建录音流、监听或录制通话，也没有修改输入、静音或音效设置。

| 观察阶段 | 可见活动录音会话 | 观察结果 |
| --- | --- | --- |
| 较早的空闲检查 | 0 | 使用此前的空闲记录作参照，未覆盖拨号瞬间 |
| 用户已接通 | 1 | 约 5 分钟的 146 次抽查都看到一个单进程会话。另一次专项核对中，唯一活动会话的程序文件名匹配微信 |
| 用户确认挂断后 | 0 | 间隔约 2 秒复查 3 次，结果一致 |

**对产品的意义**　即使用户没有说话，本次也能观察到活跃的录音会话。这个信号可用于提示用户正在使用麦克风，在会话消失时停止音乐。它不能独自启动分享。程序只检查文件名和进程启动时间，不验证软件签名、联系人或具体通话。146 次观察只比较会话数量等统计信息，没有确认始终是同一个会话实例。连续抽查在挂断确认之前已经结束，无法计算挂断到会话消失的延迟。

**仍需验证**　尚未测到微信选用的实际音频处理模式，也未证明某个 SFX 实例属于微信。没有测量远端音质、微信静音行为或对方能否听到音乐。无须为这项元数据检查重拨。

## 听到的结果

[通话样音](SameHear-apo-call.wav)和[普通录音样音](SameHear-apo-recording.wav)各 10 秒，均为合成音频。测试用两种方式生成通话样音，一次在第 5 秒手动停止分享，另一次在第 5 秒加入第二条通信流。两次生成的文件逐字节相同。

| 时间 | 第一条通话 | 第二条通话 | 普通录音和 RAW 流 |
| --- | --- | --- | --- |
| 0–5 秒 | 人声和音乐 | 尚未加入 | 仅人声 |
| 5–7 秒 | 仅人声 | 仅人声 | 仅人声 |
| 7–10 秒 | 仅人声，分享没有自动恢复 | 已退出 | 仅人声 |

[样音测试](../crates/samehear-apo-lab/examples/compare.rs)故意让监测信息一直只报告第一条会话。两条通信流共用同一条实验通路，后加入的实例可以在下一次扫描之前结束分享。第二条通话参与的 96,000 帧都与输入人声一致。普通和 RAW 流在这个场景中已知独立，未计入模拟会话列表。实际枚举如果多出一个录音会话，即便它可能只是普通录音，也会保守停掉音乐。

## 当前能判断到哪一步

| 可以观察什么 | 可以据此做什么 | 还缺什么 |
| --- | --- | --- |
| Windows [录音会话列表](https://learn.microsoft.com/en-us/windows/win32/api/audiopolicy/nf-audiopolicy-iaudiosessionmanager2-getsessionenumerator)和创建通知 | 发现会话增加、消失、归属不明时阻止分享 | 枚举可能漏掉刚创建的会话。一条会话也可能含多条流 |
| [会话进程号](https://learn.microsoft.com/en-us/windows/win32/api/audiopolicy/nf-audiopolicy-iaudiosessioncontrol2-getprocessid)、进程启动时间和[会话实例标识](https://learn.microsoft.com/en-us/windows/win32/api/audiopolicy/nf-audiopolicy-iaudiosessioncontrol2-getsessioninstanceidentifier) | 识别进程编号复用或会话重建。多进程返回值即使带有进程号也拒绝 | 客户端可以在重拨时复用同一录音流，这些字段无法证明远端联系人或通话已变化 |
| [每条流的音效实例 SFX](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/audio-processing-object-architecture)与[初始化参数](https://learn.microsoft.com/en-us/windows/win32/api/audioengineextensionapo/ns-audioengineextensionapo-apoinitsystemeffects3) | 检查模式，跳过 RAW、默认、未知和仅查询效果的实例 | 初始化字段没有直接提供接收程序的进程号或会话实例标识 |
| Windows 11 [流上可用的音效](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioeffectsmanager-getaudioeffects)与[效果开关](https://learn.microsoft.com/en-us/windows/win32/api/audioengineextensionapo/nf-audioengineextensionapo-iaudiosystemeffects3-getcontrollablesystemeffectslist) | 研究配合接入的客户端如何管理自己流上的效果 | 没有找到可用这些接口从外部确认微信正在使用哪一个 SFX 的依据 |

**实现选择**　会话信息只能阻止发送。只看见一个通话程序、检测到通信模式、看到麦克风有电平，任何一项或三项同时成立都不能授权。即使只有一个进程，混入后该进程仍可能把声音转给多个接收者。无法确认时让原声继续。

## Rust 实验怎样停止分享

- [接收策略](../crates/samehear-apo-lab/src/receiver.rs)默认禁止写入和混合。只有测试宿主同时知道流和会话的归属，才会提供一次性的模拟关联。实例编号只在本进程内有效，不能作为跨进程认证。真实检查工具没有创建关联或开启分享的能力。
- 第二条通信流尝试接入同一缓冲区、监测出现多个会话、已知静音、状态不明、进程或会话实例改变、接收器释放、效果停用等情况都会撤销本次授权。重新开启效果、旧接收者离开、同一地址重建对象都不能续传。静音数据块有时只代表说话暂停，需要另外判断用户的静音意图。
- [共享缓冲](../crates/samehear-apo-lab/src/bus.rs)最多保留 100 毫秒的音乐。写入者最后一次有效更新距今达到 50 毫秒，或从会话扫描开始算起达到 100 毫秒仍未续期，后续回调都只保留原声。两项阈值独立，均由模拟时钟测试。异常退出和监测中断在超时前可能仍有余音。
- [接收器](../crates/samehear-apo-lab/src/lib.rs)在临时缓冲中完成混音，写回前再次核对。撤销会阻止后续读取，发布者正常退出时清空共享缓冲。已经完成最后检查、正在交付或已交给客户端的声音无法撤回。没有测量真实远端停止延迟。
- [并发测试](../crates/samehear-apo-lab/tests/receiver.rs)对同时发生的授权更新、撤销、写入和混音做了 32 轮竞争检查，结果只有完整混音块或完整原声块。另有[只按通信模式放行的对照](../crates/samehear-apo-lab/tests/policy.rs)，刻意绕过保护后两条通话都会收到音乐。

## Windows 兼容性预检

**本机只读观察**　Windows 11 x64，Build 26300.10248。较早的设备盘点中，默认录音和默认通信输入均为 EarPods。会话检查期间设备未静音，系统音效总开关状态未知。设备静音状态无法说明微信内部的静音状态。

| 活动录音设备 | 通信类别下系统报告的默认效果 | 顶层配置中可读的处理模式和类数 |
| --- | --- | --- |
| EarPods | 回声消除、降噪、自动增益、深度降噪 | 流效果和模式效果都列出 Default，各有 0 个可见类 |
| Realtek Audio | 回声消除、降噪 | 模式效果列出 Default、Speech 和 3 个类。端点效果列出同样两种模式和 1 个类 |
| ToDesk Virtual Audio | 空列表 | 未看到明确的模式或类 |

[效果发现](../scripts/inspect-capture-effects.ps1)查询两种类别和支持的处理方式。[配置检查](../scripts/inspect-apo-compatibility.ps1)只读活动录音端点顶层的 FxProperties，覆盖普通和[组合效果](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/pkey-compositefx-streameffectclsid)中的流、模式和端点三层。不显示某个类不等于实际没有效果。顶层没有明确列出 Communications。Windows 会按[类别与设备能力选择模式](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/audio-signal-processing-modes)，无法从这些字段断定微信选择了哪个模式。不能为了覆盖更多设备就对 Default 和 RAW 一并加入音乐。

**本机对照结果**　[配置对照工具](../scripts/apo_baseline.py)保存了 3 个输入、10 条查询结果。重新读取后，默认角色、所查效果、类列表与模式配置一致。没有进行安装或卸载。它只能检查可见变化，不能判断原厂降噪、Voice Clarity 或话筒实际听感有没有变化。

**测试程序内的 COM 调用**　[9 项 Windows 测试](../crates/samehear-apo-lab/tests/windows_rt.rs)覆盖[初始化、格式协商、重置和释放](../crates/samehear-apo-lab/tests/windows_rt/contract.rs)、[效果发现、启停和事件通知](../crates/samehear-apo-lab/tests/windows_rt/controls.rs)、有效和静默缓冲、无效数据、并发接收及[另一个进程异常退出](../crates/samehear-apo-lab/tests/windows_rt/mapping.rs)。测试对象只接受 48 kHz 单声道浮点、每块最多 480 帧，使用测试专用效果标识和模拟初始化参数。单线程测试调用这些接口，未注册 COM 类，未让 Windows 音频引擎加载任何组件。正式集成还要解决实时内存驻留、系统音频进程访问控制、跨线程同步及支持的[安装和卸载方式](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/implementing-audio-processing-objects)。

**正式组件还要通过哪些检查**　根据微软对 [Windows 11 音频处理扩展的要求](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/windows-11-apis-for-audio-processing-objects)，实现 `IAudioSystemEffects3` 会向系统表明组件支持音效设置框架。实验只验证了效果列表、开关和事件，未完成正式设置框架或硬件实验室测试。回声消除接口的第二路信号由系统指定，无法据此选择播放器。本实验不声明回声消除能力。

## 怎么复查

在项目根目录运行。前两条完全使用合成数据。后两条需要普通 Windows 桌面权限，仅查询本机元数据，均不启动麦克风。

```powershell
cargo test --locked --offline -p samehear-apo-lab
python -B tests/test_apo_baseline.py
cargo run --locked --offline -p samehear-apo-lab --example inspect-receivers -- --wechat
powershell.exe -NoProfile -File .\scripts\inspect-apo-compatibility.ps1
```

省略 `-- --wechat` 只查看会话统计和设备状态。指定 `--wechat` 时，仅在两次观察稳定且只有一个已识别的单进程会话时，才额外核对程序文件名是否为 `WeChat.exe` 或 `Weixin.exe`。不输出路径、进程号、设备或会话标识。程序运行一次即退出。

[配置对照工具](../scripts/apo_baseline.py)需要 Windows PowerShell 5.1 和 Python 3.11。以下命令适用于未来在相同电脑上做安装前记录及卸载后核对。两条命令各读取两次，均不安装、卸载或恢复系统配置。使用尚不存在的文件名保存，工具拒绝覆盖已有记录。

```powershell
python scripts/apo_baseline.py --save target/apo-trial.local.json
python scripts/apo_baseline.py --compare target/apo-trial.local.json
```

对照文件使用本地 SHA-256 摘要替代设备名、原始设备标识和音效类清单，仍可关联同一设备，建议仅留在本机。两种来源的标识各自比较，不按名称拼接。返回码 0 表示记录成功或可见项一致，1 表示存在变化，2 表示读取失败、信息不完整或记录无法保存。单独运行上面的 PowerShell 检查脚本会显示设备名。

## 进入实机测试的条件

1. 先确认接收范围。需要能把真实录音流可靠对应到目标通话程序的证据。若只有模式或时间上的巧合，保持原声。对同一会话内的多条流和不重建录音流的重拨单独验收。
2. 获准后在可回退的测试机上验证只传原声的扩展。依次核对安装、启用、停用、卸载后的默认输入、原有音效与真实声音。先测 EarPods，再测 Realtek。只要需要覆盖厂商效果，或无法恢复原状，就停止此方案。
3. 接收归属和设备共存都成立，并获准开麦与拨号后，先测微信一对一语音。对照[60 秒样本](call-check.md)，检查普通录音、第二条通话、静音、停止、设备切换和重拨。随后再测 QQ、Discord。
4. 若原麦克风不能保证接收范围，优先复用由通话软件单独选用的混音输入。任何也选用这个输入的程序仍可能收到混音。日常操作保持「选播放器 → 开始分享」，不自动改全局默认设备。
