# 发布与 CI

[返回项目首页](../README.md)

## 0.12.0 发布说明

- **绘制与 Canvas**。桌面渲染使用仓库内的 wgpu 后端。Canvas 支持 2D 绘制和读回，改进了视口缩放、裁剪、纹理采样，以及与 3D 场景共享纹理时的更新。
- **3D 场景与编辑**。加入视口拾取、框选、变换手柄、平面拖动和沿表面的测量工具，改进了预览中的选择与编辑历史。
- **编辑器**。LSP 按绑定类型排列候选，支持数值单位、相对导入路径、组件片段和重复项上下文补全。VS Code 扩展由 Bazel 打包并验证。
- **SDK 与分发**。增加 C 和 C++ SDK 发布归档。Python wheel 由 Bazel 构建、安装验证并打包，SDK 和 Python 可以解析随产品分发的标准 `.xr` 模块。

## 0.11.0 发布说明

- **布局与自定义控件**。双边锚点决定实际尺寸，静态冗余的宽高会收到编译和编辑器提示。`CustomItem` 可以通过工厂注册独立的 Rust 实例。
- **场景与交互**。运行时把已挂载控件的状态与场景快照分开。准备好的帧提供节点和布局的配对查询，布局、命中和绘制共用帧内几何。
- **3D 与媒体**。扩展 `SceneView3D` 的局部细节层级、纹理捕获和调试统计，加入更多材质、粒子和碰撞查询路径。独立 Cargo 媒体示例覆盖 MP4 和直播 HLS。
- **开发工具**。支持以声明式场景验证界面，解释器和 Rust AOT 可以运行同一份用例。VS Code 预览支持源码断点，补全可在工作区索引期间返回本地建议。

## 0.10.0 发布说明

XRack 0.10.0 继续降低复杂界面的绘制开销，扩展可交互的 3D 视口，并在编译期明确属性初始化、绑定和写入的行为。

- **渲染性能**。改进字形塑形缓存、字形图集上传与批量采样，减少表格滚动和富文本更新时的重复工作。改进图层合成与局部重绘相关路径，保留宽表格、流式 Markdown 和动画基准用于比较帧耗时。
- **3D 场景**。`SceneView3D` 扩展材质、阴影、粒子、实例化与渲染捕获，支持更多几何查询。可以用 `MeshLoader3D` 在后台打开本地模型，用拾取结果联动普通 2D 控件。3D 物理加入刚体、关节、碰撞查询和角色控制。VS Code 的 3D Stats 可以按视口检查渲染通道。
- **.xr 语言**。`:` 表示一次性初始化，`<-` 表示持续跟随，`<->` 表示双向连接可写存储。编译器检查跨组件和回调中的非法写入。增加视图块式 `if / else` 和 `for`、可取值的 `if`、带签名的就地回调实现，以及 `let` 的可选类型标注。
- **文档与编辑器**。GitHub Pages 加入 3D 入门、示例和视口方法参考。LSP、格式化与 VS Code 高亮同步支持新语法，`MeshLoader3D` 的只读输出提供类型悬停提示。

从 0.9.0 迁移时，检查原来用 `:` 持续跟随上游值的声明并改为 `<-`。需要一次性取初值时继续使用 `:`。两个属性共享可写状态时改用 `<->`，并确保两端具有相应写入权限。 [属性语义与例子](language.md#属性初始化与绑定)

[性能基准](testing.md) · [3D 场景指南](scene3d.md) · [.xr 语言参考](language.md) · [Cargo 接入](cargo.md)

## 0.9.0 发布说明

这版重点优化复杂界面的渲染。滚动大表格、追加富文本或播放动画时，XRack 会复用更多已完成的排版和绘制结果，减少每帧重复工作。

- **窗口和图层**。跟踪窗口的变化区域，在适用场景中局部重绘。保留图层缓存，把圆角、阴影和透明合成等常用操作批量提交给 GPU。
- **表格和列表**。复用滚动时的行布局、单元格字形位置和字形纹理，降低可见区域反复变化时的排版与绘制开销。
- **富文本**。保留已经排版的段落，增量处理后续追加的 Markdown，并根据可见区域绘制。Agent Workbench 用这条路径显示流式对话、命令输出和文件链接。
- **3D**。新增基于 wgpu 的 `SceneView3D`，支持 glTF、可编程材质和后处理、阴影、拾取、GPU 实例化、粒子与拖尾。3D 视口可嵌入 2D 界面，并复用已绘制的视口纹理。
- **性能验证**。新增宽表格、长富文本、矢量路径和透明卡片动画基准，分别报告场景准备、提交、GPU 等待和总耗时。

[性能基准运行方式](testing.md) · [3D 示例](../examples/puzzle3d/README.md) · [Agent Workbench](../examples/agent-workbench/README.md)

## 0.8.0 发布说明

- `.xr` 回调支持 `if`、`for` 和记录字段更新，AOT 与解释器共用相同的语言语义。
- Android 使用 Rust 的 `android-activity` 宿主。Bazel 可构建固定的一组 APK 并运行设备回归，覆盖导航、控件、输入法、无障碍和系统文件操作。
- iOS 扩展 UIKit 文本编辑、外接键盘与指针、拖放和无障碍，并响应系统 Button Shapes 设置。加入 ARM64 真机编译链接目标，签名安装与真机交互仍待验收。
- 异步 UI 场景可以记录、回放并保存为回归测试。实时调试按请求关联热重载代次、属性写入和窗口更新。动效时间轴展示采样画面、布局坐标和各阶段耗时。
- 可选媒体功能增加基于 FFmpeg 的桌面录音和音频输入设备发现，并提供录制示例。

## 准备发布包

`python3 tools/package_xrackc.py` 用 Bazel 构建当前宿主平台的 `xrackc` 和原生 MLIR 静态库，在 `.tools/dist/` 生成压缩包和 SHA-256 校验文件。Linux 和 macOS 归档会移除编译器内的非运行时符号，并运行归档用的可执行文件确认它能启动。压缩包也携带生成的 Rust 绑定、ANTLR 解析器源码和许可证。编译器和 MLIR 的 Cargo 包暂存模板分别在 `bundles/compiler` 和 `bundles/mlir`。

将 macOS 或 Linux ARM64 的编译器归档暂存为 Cargo 包时，使用 XZ Utils 5.4 或更新版本的 ARM64 过滤器压缩可执行文件。Cargo 解压后获得归档中的原始二进制。

Linux x64、Windows x64 和 Windows ARM64 的编译器 Cargo 包依赖同版本的编译器尾包。安装时按顺序读取两段压缩数据，解压出归档中的完整编译器。Windows 主包的体积预算也包含现有的 MLIR 尾段。CI 分别检查最终 `.crate` 的体积。

```sh
cargo package --locked -p xrack-syntax -p xrack-runtime -p xrack-assets \
 -p xrack-layout -p xrack-testing -p xrack-pdf -p xrack-painter -p xrack-renderer-wgpu
```

这条命令和 CI 使用同一组 crate。Cargo 在同一批次打包并验证它们，以当前检出中的 `xrack-syntax` 验证运行时。Cargo 版桌面宿主使用上游 AccessKit，Bazel 版带有 macOS 三态复选框无障碍值修补。

Bazel 和 Cargo 都从工作区构建 `xrack-painter` 和 `xrack-renderer-wgpu`。应用可从 `xrack::renderer::painter` 导入底层绘制类型。渲染器迁移前的标签补发使用迁移时保留的发布工具。

手动运行 [Release XRack](../.github/workflows/release-crates.yml) 并输入 workspace 版本号，可以预检运行时包。正式发布时，给 `main` 上已合并的提交推送与 workspace 版本一致的 tag。发布流程跑各平台 CI，并从五份 Bazel 归档生成宿主编译器包、目标平台 MLIR 包和解析器包。发布依次上传运行时和语法基础包、绘制核心和渲染器、Bazel 产物对应的包，以及 `xrack-interpreter`、`xrack` 和 `xrack-build` 等上层包。GitHub Release 提供归档及校验文件。

在 GitHub 的 `crates-io` 环境配置 `CARGO_REGISTRY_TOKEN` secret，并允许发布 tag 使用该环境。首次发布使用允许发布新 crate 的 token。上传中断后，可从同一次 workflow 重试，脚本会校验已发布的版本及对应的源码提交。升版本时同步 workspace 版本、内部 crate 依赖、宿主包版本、Bazel 目标版本和 Cargo 消费示例。

如果已有稳定 tag 的流水线需要更新发布工具，在 `main` 上手动运行 **Release XRack**，输入版本并勾选 **Publish an existing release tag from main**。`crates-io` 环境需允许 `main` 发布。工作流从 tag 读取源码，复用该提交通过 main CI 时生成的产物，并用当前工作流版本的打包工具重新验证和发布 Cargo 包与 GitHub 归档。主 CI 会逐个平台检查编译器和 MLIR 的 Cargo 包大小。

## VS Code Marketplace

在仓库根目录运行 `bazel build --config=vsix //crates/xrack-lsp:vsix`，产物位于 `bazel-bin/tools/xrack-<版本>-<平台>.vsix`。Bazel 使用 `aspect_rules_js` 根据 pnpm 锁文件拉取依赖。打包和发布调用生成的 `vsce_binary`，它提供 Bazel 工具链的 Node.js 和 npm。原生程序、回退 SDK 和许可证也由 Bazel 提供。CI 使用 `//tools:vscode_js_test` 与 `//tools:vscode_vsix_test` 验证插件和包内的原生程序。

稳定版本和 Cargo 使用同一个 `vX.Y.Z` tag。先同步 Cargo workspace 与 `crates/xrack-lsp/vscode/package.json` 的版本，并确保该提交的 main CI 通过。发布工作流复用 CI 的五个平台 VSIX，通过 `vscode-marketplace` 环境和 Marketplace 的 GitHub OIDC 信任策略发布。 [Release XRack](../.github/workflows/release-crates.yml) · [Marketplace](https://marketplace.visualstudio.com/items?itemName=SunJiahe.xrack)

如果 Marketplace 环境仅允许版本标签，Cargo 补发成功后，重跑原 tag 的发布工作流。工作流会按来源校验已发布的 Cargo 包并跳过重复上传。允许 `main` 部署到 Marketplace 时，也可以从 `main` 手动运行 **Release XRack**，输入同一个稳定版本并勾选 **Publish the verified VSIX packages for an existing stable Cargo release**。补发使用原 tag 对应的 CI 产物，并检查该 tag 已成功发布 Cargo。手动运行期间，`vscode-marketplace` 环境需要允许 `main` 部署。

## PyPI

运行 `bazel build //bindings/python:wheel` 生成最终 wheel，产物位于 `bazel-bin/bindings/python/dist/`。Bazel 使用锁定的 auditwheel 和 patchelf 修复 Linux wheel。CI 通过 `//bindings/python:wheel_test` 在隔离目录中安装并测试最终产物。

推送 `vX.Y.Z` 前，确认目标提交在 `main` 上的 **Python wheels** 工作流已经通过。稳定 tag 触发 [Python wheels](../.github/workflows/python.yml) 的发布任务，复用该提交的五个平台 wheel，校验版本和平台后通过 `pypi` 环境的 Trusted Publishing 上传。

稳定 tag 的 PyPI 发布需要补跑时，可以在 `main` 上手动运行 **Python wheels**，在 `release-tag` 中填写原 tag。发布任务会使用该 tag 指向的提交及其通过主干验证的 wheel。

## C++ SDK

macOS ARM64、Linux x64/ARM64 和 Windows MSVC x64/ARM64 的编译器任务用 `python tools/package_cpp_sdk.py build` 在
`.tools/cpp-dist/` 生成 C++ SDK 压缩包和 SHA-256 校验文件。SDK 含
`xrackc`、`xrack-lsp`、解释器动态库、头文件、CMake 配置、生成器、内置 `.xr` 模块和消费示例。
Windows 归档同时提供 DLL 导入库。打包脚本在仓库外解包，用 CMake 编译宿主绑定和 `Canvas2D` 消费示例，运行测试并检查 SDK 模块修改后的增量构建。

稳定 tag 的发布任务从已验证的同一提交 CI 下载 SDK，核对各平台的版本、来源提交、归档内容和校验值后，
随现有 GitHub Release 上传。下游接入方式见 [C++ 绑定说明](../bindings/cpp/README.md)。

## GitHub Actions

[CI](../.github/workflows/ci.yml) 在 macOS arm64、Linux x64 与 arm64、Windows x64 与 arm64 上测试 Cargo 桌面依赖栈与 Bazel 编译器。每个平台用暂存的发布产物运行仓库外的 AOT 和 MLIR 解释器示例，再上传归档与校验文件。Linux x64 任务额外上传通过 Cargo 验证的运行时包。真实 GPU 测试使用本地显式目标 `//tests:gpu_test`。

编译器任务通过 `setup-bazel` 缓存 Bazelisk、依赖下载和编译产物。缓存按操作系统和架构隔离。依赖下载缓存跟踪 Bazel 版本、`MODULE.bazel` 和 `Cargo.lock`，编译产物缓存额外跟踪 Bazel 构建规则。Windows 编译器任务从仓库的 Actions variables 读取上述两个 Microsoft 许可变量。
