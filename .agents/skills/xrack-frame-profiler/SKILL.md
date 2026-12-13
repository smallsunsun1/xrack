---
name: xrack-frame-profiler
description: 用 XRack 帧采样和交互报告定位掉帧、滚动卡顿、布局或绑定开销，并对比 Rust AOT 与 MLIR 解释器。
---

# 分析 XRack 的一帧

先确认冷启动、滚动、更新数据或动画中的复现动作，以及要看 CPU、GPU 完成还是窗口呈现。默认沿用请求中的应用和后端。采样入口和报告命令见 [应用 UI 测试](../../../docs/testing.md#帧性能分析)。

- 原生窗口用绝对路径设置 `XRACK_FRAME_PROFILE_DIR`，正常关闭窗口后取得 `window-*.csv`。复现后尽早关闭，最近帧有固定上限。用 `FrameProfileOptions` 配置帧预算与 Metal 实际呈现采样。同次测量记录目标、后端、平台和显卡。
- 万行表格对照用 `//tests:ui_frame_benchmark` 的 `scrolling_table_with_model_updates`。每帧滚动并写入可见行，使用同一份 .xr 对比两条路径。记录预热量和运行顺序。性能差异明显时，在空闲机器上交替顺序多跑几次。
- 用 `tools/profiling/ui_frame_report.py` 打开最慢帧，再选邻近的普通帧。先比较 UI 准备、表面纹理获取、命令录制与提交、离屏 GPU 等待的变化。随后用绑定求值与缓存命中、布局执行与复用、行实例化次数缩小范围。行计数是工作量，同一行在一个窗口帧内可以计入多次。
- 把 `work_us` 当作已测阶段总和。原生 CSV 的 `input_to_submit_us` 来自最近一次记录的输入，端点是提交。离屏 `gpu_wait_us` 包含轮询和同步开销。需要原生呈现时，用 macOS Metal 的 Attach 呈现反馈或 `frame_presented` 事件。分析单次偶发卡顿时，保留空缺的时序并标明已经观察到的边界。
- 应用启用现有 `xrack::diagnostics` subscriber 时，可用 `window_id` 和 `frame` 对齐 `window_update`、`profile_frame_submitted` 与导出的帧。在支持请求追踪的 Attach 应用中，用更新 span 的 `requests` 查看合并进该帧的业务结果。
- 对按钮操作，检查同名 `.actions.csv` 的帧号和操作 ID。沿 `click`、`result` 找到声明和处理器。重复行用行键及实例 ID 区分。实际执行回调的耗时与后续帧各阶段分别解读。
- 查完整的异步路径时，用报告的「操作时间线」或将 `--perfetto` 输出导入 Perfetto。用 `.timeline.csv` 的后台区间和写回区间检查等待归属，用真实呈现帧号核对输入到上屏。没有呈现反馈时只报告已测到的阶段。
- 给出一个具体重帧、一个邻近普通帧、首要开销和下一条可验证的假设。需要改代码时，用相同输入、视口、渲染端点验证修复前后，并检查可观察 UI 行为。
