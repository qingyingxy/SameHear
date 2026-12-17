# 原麦克风混音扩展验证记录

2026 年 12 月 15 日 · Windows 11 x64 · [回到项目](../README.md) · [离线自检包](../artifacts/SameHear-APO-Offline-win-x64.zip)

**Windows 已能在独立程序里创建 Rust 音效对象，合成人声和跨进程传来的配乐可以在 DLL 内混合。** 测试程序模拟了一个已接通的通话。通话开始之后可以随时加入音乐，停止或重新分享时不需要重建人声通路。系统音频引擎尚未加载扩展，微信、QQ 和 Discord 尚未收到本程序的声音。

## 直接听结果

**v0.4.0 复测。** [独立发送程序](../crates/samehear-apo/src/host/replay.rs)把合成伴奏降至 25%，打开自动平衡，分享音量设为 40%。混音只在模拟通话流加入一次，逐帧核对结果。手动停止和第二条通信流加入两次运行的 480,000 帧完全一致，后 5 秒只剩报数，普通和 RAW 模拟录音保持原声。两份原音量试听保持不变。

Windows SDK 独立宿主和两个 DLL 的自检均通过。只读枚举了 3 个活动输入，默认通信端点标识前后匹配。测试前后对比了 10 条音效观察及可见配置，默认输入和现有音效没有变化。未注册 DLL、开启麦克风或连接微信。桌面版仍通过虚拟线分享。

- [通话.wav](../artifacts/SameHear-APO-Offline-win-x64/通话.wav) 开始时有报数和配乐。在第 5 秒，音乐停止，报数继续。
- [原声.wav](../artifacts/SameHear-APO-Offline-win-x64/原声.wav) 是同时运行的普通模拟录音收到的声音。两段都是合成样音。

解压后双击「一键自检.cmd」可在不安装组件、不开麦、不播放声音的情况下复查。文件未签名，两个 DLL 仅用于配套程序。不要注册到系统或替换声卡音效。项目现有桌面版及其发布包保持独立。

## 哪些部分是真的

| 部分 | 本轮结果 | 边界 |
| --- | --- | --- |
| 加载与释放 | [Rust 程序](../crates/samehear-apo/src/host/loader.rs)直接调用类工厂，验证接口、引用计数、服务器锁、卸载和重新加载。两份 DLL 只导出 `DllGetClassObject` 与 `DllCanUnloadNow` | 未注册系统 COM 类 |
| Windows SDK | [C++ 程序](../tests/apo_sdk.cpp)通过[程序内清单](../tests/apo_sdk.manifest)和 `CoCreateInstance` 创建两种对象。每种在另一条线程上处理 1,000 块合成声音，并验证原地处理、空指针和 V2 时间戳 | 仅该程序可用清单激活。没有把 DLL 放入 Windows 的麦克风处理路径 |
| 设备选择 | [可选检查](../crates/samehear-apo/src/host/device_ids.rs)从 Windows 分别查询默认通信输入和活动录音设备，比较完整的端点标识。传入模拟集合，DLL 按 SDK 定义读取最后一个设备并检查方向。另一设备上的模拟流只保留原声 | 设备元数据是真实的。集合、模式、录音流和采样数据由宿主提供。没有启动任何录音设备 |
| 跨进程音乐 | [独立发送进程](../crates/samehear-apo/src/host/replay.rs)用现有 Rust 混音器处理合成配乐，经匿名共享内存送给 DLL。人声只在接收端加入一次 | 控制器和扩展同在测试宿主中，尚未建立桌面端与 Windows 系统音频进程之间的正式通路 |
| 接收范围 | 为选定输入的当前唯一通信实例生成一次性请求，显式接受后再检查会话。第二个同输入通信实例出现会撤销。默认、RAW、未知和只查询效果的实例不参与 | 限于同一测试模块看到的流。会话信息是合成的。不能确定某一条系统音频流属于微信，更不能确定联系人 |

[微软文档](https://learn.microsoft.com/en-us/windows/win32/api/audioengineextensionapo/ns-audioengineextensionapo-apoinitsystemeffects3)说明初始化参数中的设备集合以音频端点结尾。它还提供模式和效果发现标志，没有直接列出录音客户端进程号或会话实例标识。Windows 的[会话进程归属](https://learn.microsoft.com/en-us/windows/win32/api/audiopolicy/nf-audiopolicy-iaudiosessioncontrol2-getprocessid)和[流音效管理](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nn-audioclient-iaudioeffectsmanager)也未提供经本项目验证的跨应用对应关系。因此仅凭上次观察到微信在使用麦克风，无法开启定向分享。

## 如何保护正在进行的通话

默认构建 `samehear_apo.dll` 只传原声，不包含实验控制器或音乐缓冲。实验构建 `samehear_offline.dll` 使用另外的类标识。它只接受受控测试初始化，普通程序不能通过修改一个进程名来开通分享。

1. [离线调度代码](../crates/samehear-apo/src/broker.rs)在音频格式锁定后登记模拟通信流。指定输入没有合适的流或有多条流时，拒绝提供分享请求。端点标识不按设备名称匹配。空标识仅用于无设备测试。
2. 模拟用户明确选择「这支麦克风的当前通信流」。一次性请求 5 秒内有效。新的流、重置、释放或效果关闭都会使旧请求失效。授权绑定到实例和单次缓冲。重新分享会创建新的缓冲。
3. 测试宿主还需独立通过[会话监测](../crates/samehear-apo-lab/src/receiver.rs)。没有明确选择、未完成授权、已知静音、会话发生变化时均不允许加入音乐。效果开关处于开启状态只代表可以处理，单独打开它不能发送声音。
4. [音频回调](../crates/samehear-apo/src/process.rs)先保留输入，再尝试加入音乐。音乐发布满 50 毫秒没有更新，或者会话检查满 100 毫秒没有续期，就停止混入。已有缓存也会失效。接收侧锁定了共享内存视图，回调不等待控制线程。还未证明所有运行代码和临时缓冲都满足系统实时内存要求。

### 实测与复现

- 每块最多 20 毫秒，支持 16、32、44.1、48、96 kHz 单双声道 32 位浮点的 10 种组合。普通原声直通逐位比较，覆盖正负零、异常浮点、静默、无效数据与超出容量的输入。
- 同一条模拟流经过 10 轮分享。覆盖手动停止、重新分享、重置、停用效果、静音、第二条通话、写入和监测分别超时、切换设备、无效块。重建通话后拒绝旧请求。
- 128 轮并发停止均得到完整的人声块或完整的混音块。停止后的下一次回调只有人声。已越过最后检查或交给客户端的数据无法撤回。
- 发送进程异常退出时故意跳过清理。在模拟时间 49 毫秒时仍有缓存音乐，到 50 毫秒只剩人声。另一次用系统时钟，在子进程退出并等待 75 毫秒后复核，仅剩人声。这些实验没有测到真实通话的远端停止延迟。
- 两次 10 秒回放分别在第 5 秒手动停止和加入第二条通信流。480,000 帧逐一相同，普通和 RAW 录音保持原声。两段生成的 WAV 与早先[参考样音](apo-lab.md)逐字节相同。
- 本轮带实验特性的工作区通过 86 项 Rust 测试，另通过 11 项前端测试、6 项配置对照测试和两种构建的严格 Clippy 检查。完整 DLL 和 SDK 自检由打包脚本另行执行。

**本机配置变化**　与较早的三设备记录相比，本次只读复查时 EarPods 已不在活动输入列表，默认录音和通信输入均为 Realtek，另一个活动输入为 ToDesk。两者可比较的原有效果记录未发现变化。未判断设备变化原因，保留了原有对照文件。没有安装驱动、打开真实麦克风、改写音效、切换系统默认输入或重启音频服务。

### 从源码验证

需要已缓存项目依赖的 Windows x64 Rust 工具链、Python 3.11、MSVC x64 和 Windows 11 SDK。在项目根目录运行。

```powershell
cargo test --offline --locked --workspace --features custom-protocol,samehear-apo/offline-host
cargo clippy --offline --locked --workspace --all-targets --features custom-protocol,samehear-apo/offline-host -- -D warnings
python -B scripts/apo_package.py
```

[打包脚本](../scripts/apo_package.py)构建两份 DLL 和两个独立测试程序，检查 PE 导出、音频、自动测试入口及 ZIP 内容。设备标识核对独立于默认自检，只在显式运行下列命令时查询本机输入。不输出原始标识，不调用录音客户端。

```powershell
.\artifacts\SameHear-APO-Offline-win-x64\samehear-apo-check.exe --check-device-ids
```

## 下一步的实机条件

保留「选播放器 → 开始分享」的主界面。首次配置要明确告知是哪个输入、哪些程序可能收到声音。当前实验把接收范围定义为该输入上明确选择的一条通信流。若产品承诺「只发给微信」，还需要可靠的客户端绑定或客户端配合。未经验证不能把当前流直接标成微信。

正式集成还需要系统音频进程可用的受控通信方式、设备及登录会话隔离、可回退的[音效部署](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/deploying-audio-processing-objects)，以及[系统实时处理要求](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/implementing-audio-processing-objects)和[Windows 11 设置框架](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/windows-11-apis-for-audio-processing-objects)验证。实验接口和匿名句柄传递方案不能直接用于系统部署。

在获得安装和开麦许可后，第一项实测应在可恢复的测试机上只传原声，核对加载、原厂音效共存、关闭和卸载。随后再验证客户端实际录音模式、第二个录音程序、静音、重拨、切换设备和对方听感。当前无需再拨电话。
