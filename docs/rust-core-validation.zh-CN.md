# Rust 算法验证与参考数据

参考提交：`83941fd38e91cc91ca6b360deab5c2ae986dd1b6`。结果描述相同合成输入下的移植差异及功能验证；实机精度按真实动作与定位参考测量。

## 混合滤波与离线基准

在 **设置 → 追踪器设置 → 滤波** 选择 **混合型（实验性）**，从 20% 强度开始试用。默认模式为预测型。混合型采用 SlimeVR-Rust 的单滑杆旋转算法，设计参考 [SlimeVR v22 RC6 的滤波处理器](https://github.com/SlimeVR/SlimeVR-Server/blob/v22.0.0-rc.6/server/core/src/main/java/dev/slimevr/skeleton/inputprocessors/filtering.kt)。上游使用独立的平滑和预测参数，并处理加速度与位置。

### 开发者基准测试

`slimevr-benchmark` 是开发专用的工作区成员，按包名显式构建。默认构建包含 `slimevr-core` 和 `slimevr-server`。发行包提供实时服务、录制、回放、协议解码和离线解算。

[Filter Benchmark 工作流](../.github/workflows/benchmark.yml) 在算法、基准工具和相关回放代码变更时自动运行，也支持手动触发。工作流用 Release 构建比较四种模式，在任务摘要展示结果并上传 `filter-report.json`。

本地开发时，在源码仓库的 `server-rust` 目录运行六点合成动作。每次运行依次比较原始、平滑、预测、混合四种模式，输出一条 JSON 记录。

```powershell
cargo run --locked --release -p slimevr-benchmark -- --amount 0.2 | Set-Content -Encoding utf8 synthetic.json
```

### 录制一次，重复比较

先在桌面端完成追踪器分配并保存，随后退出桌面端和占用追踪器端口的服务。在 `server-rust` 目录使用配置副本启动后端，录制 60 秒，按当前设备许可列表接收输入。录制时可依次尝试站立、快速转身、急停和单脚抬腿。每次录制使用新的文件名。

```powershell
Copy-Item "$env:APPDATA\dev.slimevr.SlimeVR\vrconfig.yml" .\bench-config.yml
cargo run --locked --release -p slimevr-server --bin slimevr-server -- listen --api-bind 127.0.0.1:21110 --config .\bench-config.yml --record .\motion.jsonl --run-for 60
cargo run --locked --release -p slimevr-benchmark -- .\motion.jsonl --amount 0.2 | Set-Content -Encoding utf8 motion-20.json
cargo run --locked --release -p slimevr-benchmark -- .\motion.jsonl --amount 0.5 | Set-Content -Encoding utf8 motion-50.json
```

`motion.jsonl` 是接收器回放文件，含原始数据包、设备地址、配置、操作和解算时刻。分享前请检查个人信息。日常的 `gui-gpui.log` 适用于运行诊断。回放时按录制顺序验证接收器应答，四个解算器共用输入与时间轴。每次配置变更都保留本次比较的模式和强度。旧录制可用 `--config` 提供初始绑定，内嵌配置优先。

### 阅读报告

- `sample_ms` 和 `solve_ms` 分别统计单次姿态样本处理及单次解算的耗时，单位为毫秒，输出 p50、p95、p99、p999 和最大值。比较性能时请使用同一台机器的 Release 构建，重复运行并检查 `ticks`。建议至少采集 1000 个样本再解读 p999。
- `filter_impact_rms_deg` 表示被选中传感器的滤波输出与校准输入间的角度差 RMS。数值包含主动预测和延迟造成的偏差。实际动作精度需要独立定位参考。
- `locked_foot_travel_m` 按左、右脚累计连续锁定帧间的水平移动距离，单位为米。结合 `locked_foot_intervals` 比较覆盖范围。有效区间为空时输出 `null`。
- 合成场景的 `motion` 使用 8 ms 采样、4 ms 解算和每秒 180° 的转动。静止段在正负 0.1° 之间交替，`static_rms_deg` 表示相对静止真值的角度 RMS。`crossing_lag_ms` 表示首次越过 45° 的时刻相对参考轨迹的偏差，负数表示提前。`overshoot_deg` 表示停止后超出 90° 的最大角度。
- `loss` 模拟 60 ms 样本中断，`stall` 在逻辑时间轴上跳过 100 ms 的采样与解算。`peak_error_deg` 统计中断结束后观测窗口中的最大角误差。`recovery_ms` 从中断结束计时，取连续五帧误差均在 1° 以内的首帧时间。窗口内未恢复时输出 `null`。系统满载下的实际调度延迟见 [运行时性能](rust-udp-runtime-performance.zh-CN.md)。

## 参考源码与 fixtures

Rust 算法测试读取提交到仓库的 golden fixtures。参考生成工具位于 `server-rust/tools/`，通过固定的上游提交读取 Java / Kotlin 源码，并在隔离目录中构建测试适配器。参考版本为 [83941fd38e91cc91ca6b360deab5c2ae986dd1b6](https://github.com/SlimeVR/SlimeVR-Server/tree/83941fd38e91cc91ca6b360deab5c2ae986dd1b6)。

普通构建和测试使用 Rust 工具链。重新生成参考数据需要 Python、JDK 和参考依赖；生成器帮助提供源码位置、缓存及 JDK 参数。SolarXR 子模块包含上游生成的各语言协议绑定。

## Kotlin 参考如何生成

实际编译运行 ktmath、QuaternionMovingAverage、TrackerResetsHandler、InterpolationHandler、Bone、TransformNode、Constraint、LegTweaks/LegTweaksBuffer、StayAligned 及其姿态/拓扑访问器、Localizer 、TrackerFlexHandler 及 Tracker 派生速度方法。HumanSkeleton 的骨架装配、头/躯干/腿/手臂/手指更新、扩展模型和偏移函数原样提取；约束声明同样从源码提取。

外部 server/tracker 对象使用显式 stub。LegTweaks 与静止检测的原始墙钟替换为受控时钟；原始源码、生成源码、stub 与方法列表均保存 SHA-256。AutoBone 的 `PoseFrameIterator.randomIndices` 使用原方法和 Kotlin seeded Random 执行。

参考运行由隔离适配器驱动实际 Kotlin 类与提取方法。AutoBone 生成器执行训练循环、七类目标、帧播放器、统计及 FK，服务对象、录制容器和配置使用显式适配器。PFS / PFR 由独立格式参考验证。普通 Rust 测试读取已提交的 golden JSON。

## 参考集合

| 范围              |   组数 | 内容                                                                                                  |
| ----------------- | -----: | ----------------------------------------------------------------------------------------------------- |
| 数学              |     11 | 乘法/逆/单位化、幂、插值分支与外推、q/-q、YZX yaw、向量旋转、YXZ 奇异角                               |
| 滤波              |      4 | 三种模式、变化 dt、符号翻转、六次增量窗口、reset                                                      |
| HMD 俯仰复位      |      3 | computed HEAD、开启/关闭、重复复位及后续姿态                                                          |
| 身体复位          |      8 | 胸/髋/大腿/小腿 Full/Yaw/Mounting 与 yaw 过渡                                                         |
| 手臂/手指复位     |     16 | 四个部位 × Back/Forward/T-pose up/down                                                                |
| 单帧全身骨架      |     19 | 六点与缺失输入、有/无头显锚点、输出偏移、扩展开关，以及控制器根/关节约束组合                          |
| 骨架时序          |      1 | 四帧头部变化与缺失输入，上一帧 neck yaw 与保留方向                                                    |
| LegTweaks         |      8 | 每组 90 帧，分别检查地面、滑步、脚部旋转与组合处理，以及加速度和接触历史；另有四组单腿抬起 / 约束用例 |
| StayAligned       |      4 | 600 帧原用例；站立、坐姿、躺姿各 360 帧非零左右 yaw 偏移                                              |
| Localizer         |      1 | 240 帧，无头显的站立/行走，脚部后处理与下一帧根位置                                                   |
| AutoBone 随机顺序 |      5 | 1/16/31/48/64 帧，分别四轮 Kotlin 种子随机顺序                                                        |
| 派生速度          |      2 | 有效时间窗口端点、零 dt、关闭/恢复、位置丢失和历史重置                                                |
| computed 来源复位 |      8 | Head / Chest / 手臂的 Full / Yaw，按原非 IMU 能力处理                                                 |
| flex              |      9 | 原 TrackerFlexHandler 的轴、范围、反向电阻与手指旋转                                                  |
| **核心集合总计**  | **99** | **每组包含其对应的持续状态与帧序列**                                                                  |

另有 **14 组 AutoBone 完整训练参考**：默认训练、初始误差轮、全部目标、估计高度、异常帧过滤、拒绝结果、启用约束、录制高度与骨架高度，以及缺少单 / 双小腿、单腿、仅躯干、仅 HMD。逐轮比较统计和骨长，比较最终高度、骨长、筛选后帧数及接受结果。

## 差异

数学、校准、滤波和后处理按输出分量使用 `3e-6 × (1 + abs(expected))` 容差。接触/静止状态、随机序列等离散值要求完全一致。

骨架另外以欧氏距离和 `Quaternion.angleToR` 统计，处理 q/-q 等价。以下指标仅包含 FK 骨架集合，脚部后处理和对齐测试按各自输出单独检查。百分位使用排序后向上取整秩。

| 指标           | 数量 |        最大值 |           p95 |           p99 |
| -------------- | ---: | ------------: | ------------: | ------------: |
| 位置差异（mm） | 2990 |  0.0000149012 |             0 |             0 |
| 方向差异（°）  | 1495 | 0.00000683019 | 0.00000341509 | 0.00000354599 |

骨架测试要求每个位置 `<1 mm`、方向 `<0.05°`；上述参考帧满足此阈值。四组单腿抬起用例检查左右腿及约束开关，脚锁定状态逐帧一致，最大位置差小于 `0.001 mm`，接触评分使用独立浮点容差。后处理对照覆盖原始/修正位置、方向、速度、加速度、接触状态、质心、数值状态及根位置。

## 功能与运行链路

Rust 测试涵盖核心参考、算法 / 校准状态、AutoBone、接收协议、串口 / OTA / HID、OSC、外部来源、场景回放、BVH、YAML 和 SteamVR。Node 前端 / 桌面和 Tauri 检查覆盖通信及宿主行为，见 [功能状态](rust-feature-status.zh-CN.md)。

- 实际 UDP socket：六台模拟设备、双 sensor、重复/乱序、紧凑包、截断包、回复校验；在线解算与 journal 回放的最终 `PoseSnapshot` 完全一致，重复回放逐字节一致。
- 核心状态：采样/tick 分离、过期姿态、缺失来源、重启会话、复位延迟、暂停、安装修正导出/加载/重连恢复、带位置头部与外部来源移除。
- 持续运行：4000 帧合成行走，脚部历史不超过 11 帧，位置/旋转保持有限。
- AutoBone：48 帧固定脚踝合成运动，拟合误差下降、目标高度保持、相同种子重复结果一致；CLI 写出的 JSON 场景配置和原版 YAML 均可加载，YAML 导出保留其他字段，结果通过接受阈值后使用独占创建方式导出。
- flex/tap/身高：反向电阻、手指相对手旋转、metadata 路由与断连排除、分离 tap 峰和动作抑制、地面/眼高稳定性、超时、完成后骨长更新与配置导出。

AutoBone 完整训练对照已覆盖上述 14 组受控录制；tap 和身高校准仍以功能验证为主，flex 已有 Kotlin 差分。普通训练误差 / 高度使用 `3e-6 × (1 + abs(expected))`，逐轮及最终骨长绝对容差 `0.1 mm`；仅 HMD 用例分别使用 `1e-5 × (1 + abs(expected))` 和 `1 mm`，该用例最终小腿差约 `0.6 mm`。候选接受会放大 f32 FK 舍入差异，离散结果仍要求一致。结论适用于上述受控录制和容差；详细契约见 [校准与训练对照](rust-calibration-autobone.zh-CN.md)。

Linux / Windows CI 执行后端检查，Web / GPUI / Tauri 的回环测试覆盖服务通信。真实 tracker 与 SteamVR 按实机清单验收。4ms tick 为主机目标调度周期，实际延迟通过 runtime 分位数测量。

## 复现

```sh
cd server-rust
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
python3 tools/generate-core-golden.py
python3 tools/generate-autobone-golden.py --skip-core-build
SLIMEVR_CORE_METRICS=/tmp/core-metrics.json cargo test -p slimevr-core --test golden --locked -- --nocapture
```

参考重建需要 Python 3、JDK 17+ 与首次访问 Maven Central。`--javac-java-modules` 可在只有 JRE 的环境指定完整 JDK jmods，详见生成器帮助。`SLIMEVR_CORE_METRICS` 指定测试统计文件的输出路径。

使用方式与实现边界见 [算法核心说明](../server-rust/README.core.zh-CN.md)。后续验收应使用真实六点布局录制，包含 HMD/控制器、转身、行走、蹲/坐、复位、断网、重启与热机前后；保持原始包、事件时钟和配置同步。

BVH 参考使用实际 Kotlin 导出器、原样骨架装配与 TickReducer 对照，见 [BVH 导出验证](rust-bvh-export.zh-CN.md)。

派生速度已接通原版配置和 SteamVR，并验证真实 CLI 在线发布帧与回放逐帧一致；阶段时序差异见 [派生速度说明](rust-steamvr-bridge.zh-CN.md#派生速度)。
