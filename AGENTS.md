# XRack 开发约定

本文件适用于整个仓库。开始修改前用 `git status --short` 检查工作区，保留其他任务的改动。

## 开发流程

| 改动 | 使用的仓库 skill |
| --- | --- |
| 新增或修改组件、控件和可观察的 UI 行为 | [xrack-component-parity](.agents/skills/xrack-component-parity/SKILL.md) |
| 新增或修改 `.xr` 语法、类型、内建函数与值、公开控件接口 | [xrack-language-lsp](.agents/skills/xrack-language-lsp/SKILL.md) |
| 定位帧耗时、掉帧或做双后端性能对照 | [xrack-frame-profiler](.agents/skills/xrack-frame-profiler/SKILL.md) |

- 同一个组件功能要同时覆盖解释器和 Rust AOT，复用运行时语义。用同一份 `.xr` 对照属性、事件和交互结果。预览的 AOT 回退不计入解释器验证。
- 新增 `.xr` 语法或公开接口时，同步更新 `.xr` LSP 和受影响的 VS Code 语法高亮。类型、内建签名和名称解析规则优先由共享定义驱动。会改变控件语言接口的任务同时使用两个 skill。
- 新增编译或运行时能力时，保留绑定惰性、短路求值、回调读写顺序和重复行身份。根据影响范围补回归，覆盖可观察结果与相关失败路径。

## 游戏逻辑与可视化编辑

- 通用游戏脚本统一使用 XRack DSL（`.xr`）。复用已有的类型系统、变量、函数、控制流、绑定和 Signal 语义。复杂系统和性能敏感逻辑可由 Rust 宿主或 ECS 实现。
- 可视化逻辑编辑器是 `.xr` 的另一种编辑方式。节点必须映射到已有的 XRack DSL 构造，复用同一套语义检查、编译、解释器和 Rust AOT 执行链路。可以先支持一个明确的 DSL 子集，单独保存布局和调试信息。禁止另建通用脚本语言、指令集或执行器。
- 材质图、行为树、动画状态机和渲染图可保留各自的领域数据结构与执行方式，不扩展为另一套通用编程体系。

## 代码入口

| 任务 | 入口 |
| --- | --- |
| DSL、AST、内建函数 | `grammar/Xrack.g4`、`crates/xrack-parser/src/antlr.rs`、`crates/xrack-syntax/src/{ast,builtins}.rs` |
| 类型检查、HIR、编译 CLI | `crates/xrack-ir/src/{semantic,debug_hir}.rs`、`crates/xrack-compiler/src/{lib,main}.rs` |
| MLIR 降低与验证 | `crates/xrack-mlir/src/lowering.rs`、`mlir/include/xrack/Dialect/XR/IR/Xrack.td`、`mlir/lib/Dialect/XR/IR/XrackDialect.cc` |
| MLIR 优化 | `mlir/include/xrack/Dialect/XR/Transforms/Passes.td`、`mlir/lib/Pass/XrackPipeline.cc`、`mlir/lib/Dialect/XR/Transforms/VisualCache.cc`、`mlir/lib/Dialect/XR/Transforms/ScenePlan.cc` |
| Rust AOT、解释器 | `crates/xrack-codegen/src/lib.rs`、`crates/xrack-interpreter/src/{load,evaluate}.rs` |
| 状态、布局、绘制、原生宿主 | `xrack-runtime`、`xrack-layout`、`xrack-renderer-wgpu`、`xrack-platform-winit` |
| 原生平台、绑定与 SDK | [平台宿主](platforms/README.md)、[语言绑定和共享 C ABI](bindings/README.md)、[SDK 组装与发布](bindings/sdk/README.md)、[移动端验证工程](tests/mobile/README.md) |
| `.xr` LSP、预览、MLIR LSP | `crates/xrack-lsp/`、`crates/xrack-preview/`、`mlir/tools/xrack-mlir-lsp-server/Document.cc`、`.vscode/` |

## 构建与代码约定

- 源码中的标识、注释、诊断和默认文案使用英文。需要本地化的界面文案使用 XRack 的 `translations`、Fluent 语言包和 `@tr`，把整句和参数放在翻译条目中。需要随语言更新的属性使用 `<-` 绑定。业务判断使用稳定标识或类型化字段。保留专门验证 Unicode、输入法、系统语言和本地化的测试样本。参考[源码语言与翻译](docs/development.md#source-language-and-translations)。
- `bindings/host` 放共享 Rust 逻辑，`bindings/c` 放 C ABI，`bindings/mobile/{android,ios}` 分别放 JNI 和 iOS 专用桥接。移动 SDK 的构建插件和发布入口放在 `bindings/sdk/`，验证应用与测试专用资源放在 `tests/mobile/`。正式示例的界面放在对应的 `examples/` 目录，多个示例共用的界面放在 `examples/mobile-shared/`，测试直接复用它们。修改打包路径后运行 `bazel test //tests/mobile:package_sdk_test`，核对 AAR、SwiftPM 和 C++ 头文件的对外路径。

- 原生移动端代码按职责放在 [platforms/](platforms/README.md)。共享算法和状态机优先使用 Rust。Kotlin、Swift 与 Objective-C 负责平台 API、生命周期和宿主数据转换。新增 Android 源文件时核对独立宿主 `//platforms/android:native_host` 与嵌入式 SDK `//platforms/android:activity` 的依赖边界，并验证 JNI 名称、Maven 源码路径和 SwiftPM 模块映射。

- 使用 Bazel 构建和测试。Rust 使用 edition 2024，C++ 使用 C++20。工具链版本以 `.bazelversion`、`rust-toolchain.toml`、`Cargo.toml` 和 `MODULE.bazel` 为准，升级时同步检查两个锁文件和相关 `BUILD.bazel`。
- Android SDK、NDK 和 ADB 由 `hermetic_android_toolchains` 模块下载并校验，版本在 `MODULE.bazel` 中固定。Android 构建与设备测试禁止通过 `ANDROID_HOME`、`ANDROID_SDK_ROOT`、`ANDROID_NDK_HOME` 或硬编码的本机安装目录查找工具。APK 使用 `--config=android`，ADB 使用宿主平台的 `bazel run //bazel:adb -- ...`，设备测试通过 Bazel runfiles 声明 ADB。
- Android 宿主采用 Kotlin 和 Bazel `kt_android_library`。更新 AndroidX、协程依赖时同步更新 `bazel/android_maven_install.json`。修改 JNI 入口时核对 JVM 名称、静态或实例属性、参数签名和可空性，并在 Android 模拟器验证受影响的交互。
- Rust 业务和库代码通过 `?`、`match` 或 `let else` 处理失败。Bazel `--config=lint` 和 CI 将生产代码中的 `unwrap()` 和 `expect()` 视为错误。测试断言可以使用。确有不变量时，在最小的函数或语句上使用带 `reason` 的 `#[expect(clippy::expect_used)]`，说明不变量如何成立。
- Python 源码中的函数、方法和需要显式声明的变量使用类型标注，覆盖绑定、示例、测试和构建脚本。
- Python 原生绑定的 `.pyi` 由 Bazel 从 PyO3 元数据自动生成，随 wheel 分发。接口变更写在绑定源码上。
- Python 格式化使用 Aspect rules_lint 的 Ruff 目标 `bazel run //bindings/python:format -- <files>`。
- MLIR、TableGen、clang/libclang 和 SDK 由 Bazel LLVM 模块提供。目标和执行阶段使用 `@llvm//toolchain:all`。增加 macOS framework 时检查 `MODULE.bazel` 的 framework 和 re-export 依赖。
- 修改 ANTLR、ODS 或 C 接口时改源定义，由 Bazel 生成 Rust parser、TableGen 输出和 C bindings。Bazel Rust 目标依赖 `//grammar:xrack_antlr_rust` 与 `//mlir:xrack_mlir_bindings`。诊断保留源码位置，CLI 参数用 `clap` derive，编译错误用 `thiserror`。
- 手写 Rust 模块通过 `mod` 和 crate 根的公开接口组织。手写模块禁止用 `#[path]` 或 `include!` 引入。生成代码可按构建系统的入口引入。保持 Bazel `srcs` 与模块路径同步。生成代码使用标准库和运行时绝对路径，以覆盖 DSL 声明与 Rust 类型同名的情况。
- MLIR 通过 `mlir/include/xrack-c/Xrack.h` 的 C ABI 暴露给 Rust，操作和 SSA 引用受拥有 context 的模块生命周期约束。用 `--emit mlir-raw`、`--emit mlir` 对照优化前后，用 `--emit hir` 检查前端结果。应用通过 `xr_ui_library` 声明 `sources` 和 `assets`。
- 布局、命中测试、绘制和无障碍使用同一份准备好的场景，布局使用逻辑像素。组件状态和绘制留在 UI 线程。应用可用 Tokio 执行异步 I/O，再通过 `spawn_local` 等待或使用 `invoke_from_event_loop` 投递结果。
- 保留 `.bazelrc` 的磁盘缓存并用 `bazel info bazel-bin` 定位产物。Cargo 作为依赖管理、打包或静态检查入口时沿用 `.tools/cargo-build/`，避免根目录 `target/`。Bazel 报告模块锁的隔离模式不一致时，核对记录并按需传 `--repo_env=CARGO_BAZEL_ISOLATED=false`。

## 项目网站

- GitHub Pages 首页源码在 `site/`，用 `bazel build //site:pages` 构建。参考页从内建控件定义、补全候选和仓库 Markdown 生成。
- 新增、删除或修改控件时，同步更新受影响的属性、回调、命令和使用示例。将说明写入 `docs/controls.md`、`docs/models.md`、`docs/desktop.md` 或 `docs/language.md`，并更新对应的补全候选。涉及首页演示的改动也要同步更新 `site/index.html`。
- 完成控件或语法改动后，构建 `//site:pages`，检查参考页能搜索到相应控件、显示正确的类型与回调签名，并能找到相关用法。

## 验证

按改动运行对应目标。常规全量验证、Rust 格式和 Clippy 命令见 [项目构建与验证](docs/development.md)。

| 改动 | Bazel 目标 |
| --- | --- |
| 解析器、语义、新表达式 | `//crates/xrack-parser:parser_test`、`//tests:compiler_test`、`//tests:expressions_test` |
| MLIR 优化与 MLIR 编辑器 | `//tests:mlir_pass_test`、`//tests:mlir_filecheck_test`、`//tests:mlir_lsp_test` |
| 组件与执行一致性 | `//tests:interpreter_parity_test`、`//crates/xrack-interpreter:interpreter_test`、`//tests:ui_interaction_test` |
| 模型、绑定、布局和图片 | `//crates/xrack-runtime:property_test`、`//crates/xrack-layout:layout_test`、`//crates/xrack-assets:assets_test` |
| `.xr` LSP、预览和桌面 | `//crates/xrack-lsp:xrack_lsp_test`、`//crates/xrack-preview:preview_test`、`//crates/xrack-platform-winit:async_test` |

GPU 测试带有 `manual` 标签，按需显式运行 `bazel test //tests:gpu_test` 并使用可用的图形适配器和系统字体。仅由 Bazel 管理的手写 Rust 示例和测试文件可单独用 `rustfmt --edition 2024 --config skip_children=true --check` 验证。

依赖或构建规则变化后，用 `CARGO_BAZEL_ISOLATED=false bazel run //:rust_project -- //... //tests:gpu_test //tests:scene3d_test` 更新 Rust Analyzer 项目图。C++ 编译动作变化后运行 `python3 tools/editor/compile_commands.py`。编辑器配置与静态检查环境见 [VS Code 与预览](docs/editor.md) 和 [项目构建与验证](docs/development.md)。
