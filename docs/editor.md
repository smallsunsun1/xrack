# VS Code 与预览

[返回项目首页](../README.md)

## VS Code

安装 XRack 扩展后，可以在 `.xr` 中输入 `Math.`、`Strings.`、`Model.`、`Colors.`、`Dates.`、`I18n.` 和 `Log.` 查看内建函数及常量。扩展提供悬停、参数提示与诊断。 [XRack 扩展文档](../crates/xrack-lsp/vscode/README.md)

平台 VSIX 和 C++ SDK 都包含 `Canvas2D` 等内置模块。扩展自带的 LSP 与 SDK 编译器从各自安装目录查找 `share/xrack/ui`。输入 `import { Canvas2D } from "xrack/ui/canvas.xr"` 时，模块路径和导出名都有补全，可以跳转到模块源码。直接在组件位置输入 `Canvas`，也可以选择自动插入导入语句的建议。

Python 的 `xrack.load_file()` 和 `xrack.stubgen` 支持相同的导入写法，会从当前 Python 环境加载的 `xrack` 包中查找模块。

如果工程需要锁定某个 C++ SDK 版本，将工作区的 `xrack.server.path` 指向该 SDK 的 `bin/xrack-lsp`，Windows 下使用 `xrack-lsp.exe`。编译器和 LSP 都先查源码的相对路径，再查可选的 `XRACK_IMPORT_PATH`，最后查各自安装目录的 `share`。`XRACK_IMPORT_PATH` 使用系统的路径列表格式，可以为其他模块库追加搜索目录。

在 `Button {` 或其他控件体内，可查看该类型可绑定的内置属性和事件，也可以输入属性名前缀筛选。候选由当前控件及继承的内置基类决定。在适用的布局位置输入 `x`、`y` 或 `anchor-r`，可以补全坐标和锚点。使用自定义组件的实例时，补全会提供该组件公开的输入和适用的布局属性。绑定 `Action` 后，按钮的激活逻辑写在 `Action.activated`，按钮仍可补全 `pressed`、`released` 等交互事件。

选择属性会插入绑定模板。编辑已有绑定时，补全保留原值。选择 `clicked` 或自定义组件的回调会插入处理器模板。模板沿用声明中的参数名，并显示返回类型。`close-requested` 的模板带有可编辑的布尔返回值。在表达式中输入 `self.`、`root.` 或控件 ID 加点，可以补全该对象在此处可读取的属性，包括 `frame-count`、`has-focus`、`layout-width` 等只读运行时状态。按 **Ctrl+Space** 可以随时重新打开补全。

当后处理着色器可以通过 `@shader-url` 确定时，LSP 会把 WGSL 的 `EffectUniforms` 与 .xr 参数记录对照。类型不匹配的诊断标在 .xr 的绑定值上，导入组件中的绑定会跳转到组件源文件。保存引用的 `.wgsl` 文件后，编辑器会重新检查受影响的文档。 [3D 后处理参数](controls.md#sceneview3d)

打开仓库根目录，安装推荐的 Rust Analyzer 和 CodeLLDB 扩展。用 **Terminal → Run Task → Bazel: Generate rust-project.json** 生成本机项目图，或在终端运行：

```sh
CARGO_BAZEL_ISOLATED=false bazel run //:rust_project -- //... //tests:gpu_test //tests:scene3d_test
```

Rust Analyzer 读取 Bazel 的 crate 图、标准库源码、生成的 Rust 文件和过程宏。生成器会启动另一层 Bazel，终端命令和 VS Code 任务通过环境变量让两层都沿用模块锁中的 Cargo 隔离设置。项目图包含本机路径，由 Git 忽略。更改 `BUILD.bazel`、依赖或工具链后重新生成。如果编辑器仍显示旧图，运行 **Rust Analyzer: Reload Workspace**。

C++ 使用 clangd。运行 **Bazel: Generate compile_commands.json** 或 `python3 tools/compile_commands.py`，从 Bazel 的编译动作导出 MLIR 桥接和方言源码的参数。脚本会先生成 TableGen 文件，并保留 Bazel 的头文件路径、宏、C++20 和 macOS SDK 参数。数据库包含本机路径，由 Git 忽略。

本工作区从 `PATH` 选择 clangd。macOS 上请使用与当前 Xcode / SDK 兼容的 clangd，可用 `clangd --version` 检查。过旧的 clangd 可能无法解析 SDK 的 libc++ 头文件，即使 Bazel 构建正常也会出现连带诊断。更改 clangd 路径后，重启 VS Code 的 clangd 服务即可重新诊断。

Android 宿主代码使用 Kotlin，由 Bazel 的 `kt_android_library` 构建。VS Code 推荐安装 Kotlin by JetBrains。Android SDK、协程、AndroidX 依赖和生成的 `R` 类以 Bazel 构建结果为准。[JetBrains Kotlin 语言服务](https://github.com/Kotlin/kotlin-lsp)

Android Java 测试应用可以继续用 Red Hat Java 扩展。运行 **Bazel: Set up Android Java IntelliSense**，也可执行 `python3 tools/android_java_editor.py`，刷新 Bazel 下载的 `android.jar` 和生成的资源类 JAR。

默认构建任务是 **Bazel: Build Counter**；**Bazel: Run Counter** 打开窗口，**Bazel: Test workspace** 运行常规测试，**Bazel: Test native GPU** 运行需要显卡和字体的测试。F5 使用 **XRack: Debug Counter** 构建调试版本并启动 CodeLLDB。保存时不会执行 Cargo 检查。

### 调试生成的 MLIR

安装推荐的 LLVM MLIR 扩展，运行 **Bazel: Build XRack MLIR LSP**。工作区的 `mlir.server_path` 指向 `bazel-bin/mlir/xrack-mlir-lsp-server`。Windows 在该路径末尾加 `.exe`。在工作区打开 dump，MLIR 扩展会启动这个由 Bazel LLVM 构建的服务。

```sh
mkdir -p .tools/ir
bazel run //:xrackc -- --emit mlir examples/counter/counter.xr -o .tools/ir/counter.mlir
```

打开 `.tools/ir/counter.mlir` 可查看组件大纲、SSA 跳转及引用、方言补全和模块级诊断。点击组件、属性、回调和有名称的控件引用可跳到 IR 声明，保留的 `loc` 也可跳回原始 `.xr`。将 `--emit mlir` 换成 `--emit mlir-raw` 可查看优化前的输出。

### 实时预览

在仓库中用 `bazel build //crates/xrack-preview` 构建预览宿主，或安装平台 VSIX。打开 `.xr` 文件后运行 **XRack: Open Live Preview**。宿主会读取当前编辑缓冲区和打开的导入文件，执行校验及优化，再由解释器创建组件。可点击按钮，也可点击文本框后输入或粘贴。预览支持 PNG、SVG、九宫格图像和 GIF 播放。后续编辑复用宿主和 GPU 渲染器，语法错误时保留上一个可交互的画面。使用解释器尚未覆盖的控件、资源或操作时，扩展使用生成 Rust 的预览路径。

带 `gamepad-changed` 回调的窗口可以在预览中接收浏览器识别为标准映射的手柄。点击预览面板让它获得焦点，然后拨动摇杆或按下面键。失焦、切换预览窗口或热重载会释放旧输入。布局刷新稍慢时，预览会保持已采到的短按和释放顺序。可以使用 [Input Relay](../examples/beacon-relay/input-relay.xr) 验证移动、录制和按键捕获，或者用 [Gap Runner](../examples/relay-outpost/gap-runner.xr) 验证 3D 跳跃。

在解释器预览中编辑同一文件、同一组件时，交互已写入的兼容公开可写属性会带到新画面，例如 3D 相机角度和机关开关。原地修改过的公开可写列表字面量也会保留内容和行标识，例如用 `Model.append` 记录的 3D 粒子爆发。其余属性按新源码绑定求值。切换文件或组件会使用新场景的初始值。

预览 `SoundEffect` 或 `MediaPlayer` 时，从源码用 `bazel build --config=media //crates/xrack-preview` 构建宿主。平台 VSIX 已内置媒体后端。打开 [SoundEffect 示例](../examples/sound_effect/sound_effect.xr)，等待音效加载后点击按钮，或聚焦预览面板并按 F2。

解释器预览提供 **Inspect** 按钮。点击可查看当前窗口的场景树、元素 ID、可见边界、禁用状态、当前焦点和主组件的公开属性清单。密码控件的文字不会包含在检查结果中。

在 **3D Edit** 中点选模型实例，可查看实际命中的实例索引、glTF 网格节点索引、世界原点、变换基向量、颜色和四个自定义数据通道。也可以先选中场景树里的模型，再输入索引并点击 **Inspect instance**。网格节点索引 `-1` 用于无 glTF 节点的模型。实例计数按当前相机、LOD、图层和模型筛选计算，**Go to source** 会打开拥有该实例的模型声明。 [实例化交互示例](../examples/puzzle3d/viewport_ui_depth.xr)

Rust 宿主可用 `xrack_interpreter::load_mlir_file` 加载文本 MLIR。图片、字体和翻译清单按 MLIR 文件所在目录解析，Fluent 文件按清单所在目录解析。用 `Program::create` 创建独立实例，再通过 `Instance::get`、`set`、`on`、`invoke` 操作公开接口。动态实例实现 `xrack_runtime::Component`。宿主回调需要访问组件时，可捕获 `Instance::as_weak()` 返回的弱引用，并在执行时用 `upgrade()` 获取仍存活的实例。宿主已有资源时可通过 `Program::from_module_with_assets` 提供。 用 `Program::create_with_locale` 可在创建时传入共享语言环境。

`Instance::string_model`、`record_model` 和 `touch_points_model` 返回共享模型。宿主可以通过 `RecordList::from_model` 包装已有的记录模型，再用 `Instance::set` 绑定到可写属性，保留模型和行身份。

### 在预览里打开游戏复现文件

打开 [Drift Replay](../examples/beacon-relay/drift-replay.xr) 的实时预览。用工具栏的 **Open Replay…** 选择原生游戏导出的 `.replay.json`，载入后在游戏里点击 **Step** 或 **Play**。如果回放在某一步出现差异，可以直接看游戏报告的字段、预期值和实际值。用 **Save Replay…** 可以把当前录制导出到本地文件。

组件声明 `callback import-replay(tokens: [string]) -> bool` 和 `callback export-replay() -> [string]` 后，主解释器预览会显示对应的文件按钮。扩展负责选择、读写以及检查 1 MiB 文件上限，再把 JSON 字符串数组交给组件。组件可以用 `GameReplayArchiveCodec` 校验格式与状态，导入时仅在通过校验后提交新回放。

### 在预览里打开游戏存档

[Outpost Traverse](../examples/beacon-relay/outpost-traverse.xr) 支持通过 **Open Game Save…** 和 **Save Game…** 读取或保存 `.save.json`。关闭预览后重新打开存档，可以恢复玩家位置和舱门状态。工具栏按组件的 `import-save(tokens: [string]) -> bool` 和 `export-save() -> [string]` 回调显示对应操作。文件使用带 1 MiB 上限的 JSON 字符串数组。 [分区存档用法](controls.md#分区世界存档-chunkworldsavecodec)

### 在预览里编辑和保存关卡

打开 [Marker Workshop](../examples/beacon-relay/marker-workshop.xr) 的实时预览。用 **Open Stage…** 打开 `.xrstage`，拖动地图修改墙体，点 **Go to supply** 试跑，再用 **Save Stage…** 写入关卡文件。如果选中的文件在 VS Code 里有未保存的文本，打开时会使用那份草稿。保存到同一文件前，需要先处理编辑器里的未保存改动。

在关卡中可以切换 **Floor art** 和 **Canopy** 分别绘制角色下方和上方的装饰，**Brush** 挑选帧或擦除，**Rotate** 和 **Mirror brush** 调整方向。保存时装饰一并写入 `.xrstage`。直接打开文件也可以编辑，VS Code 会高亮地形符号、标记、图层标题和图块方向。 [装饰层格式](controls.md#2d-关卡装饰层)

主解释器预览根据入口组件的 `import-stage(contents: string) -> bool` 和 `export-stage() -> string` 回调显示对应操作。VS Code 文件选择器决定读写位置，组件接收或返回最多 1 MiB 的 UTF-8 文本。Marker Workshop 用 `TileStageCodec` 校验导入，再让 2D 地图、3D 场景和碰撞一起刷新。桌面应用可以用 **Open…** 或 `--stage PATH` 打开同一文件。 [关卡格式](controls.md#文本关卡对象-tilestagecodec-与-tilestage3d)

### 导入 Tiled 地图

在命令面板运行 **XRack: Import Tiled Stage…**，选择 `.tmx`、`.tmj` 或 Tiled JSON 地图及输出父目录。导入器创建一个新的 `-xrack` 目录，写入 `stage.xr`、`stage.xrstage` 和图集，打开生成的 `.xr` 并启动预览。点击地图上的可行走格或 **Go to exit** 试玩。命令行也可以用 `node crates/xrack-lsp/vscode/tiled-stage.js MAP.tmx OUTPUT_DIRECTORY`。

当前支持最多 4096 格的有限正交地图。TMX 图层可以用 CSV、XML 图块或 base64，JSON 图层可以用数组或 base64。base64 可用 gzip 或 zlib 压缩。命名为 `Collision` 或带有 `xr_role=collision` 的图层用非空格表示墙。通过 `xr_plane=above` 将装饰画在角色前方。图块的翻转和旋转会按 Tiled 的 GID 规则转换。 [Tiled TMX 地图格式](https://doc.mapeditor.org/en/stable/reference/tmx-map-format/) · [Tiled JSON 地图格式](https://doc.mapeditor.org/en/stable/reference/json-map-format/) · [Tiled 全局图块 ID](https://doc.mapeditor.org/en/stable/reference/global-tile-ids/)

同一图层可以使用多个 PNG 图集，包括外部 `.tsx` 和 `.tsj`。外部图集声明中的图片路径相对于该声明文件。导入器把用到的等尺寸图块打成一张紧凑图集，并重新编号，保留原图层和方向。VS Code 使用随插件附带的 `xrackc`。用 Node 命令行导入原生 XML 地图、原生 XML 图集或需要合并多张图集的地图时，可以用 `XRACKC` 指向编译器。 [原生 TMX 样例](../examples/beacon-relay/tiled-native.tmx) · [多图集 JSON 样例](../examples/beacon-relay/tiled-multi.tmj)

用点对象标出 `entry`、`exit`、`spawn`、`pickup`、`trigger` 或 `waypoint`。拾取与触发标记保留名称和可选的 `tag` 属性。入口或出口省略时，导入器选择一对可连通的空地。VS Code 会采用当前地图的未保存草稿，并保留已有的输出目录。 [示例 Tiled 地图](../examples/beacon-relay/tiled-stage.tmj)

### 逐句调试 .xr

更新 XRack 扩展和预览宿主后，打开 [计数器](../examples/counter/counter.xr)，在「加一」按钮的 `clicked` 语句所在行设置编辑器断点。运行 **XRack: Debug Preview**，在预览里点击「加一」。调试器会停在赋值前，**Variables** 里的 **Cached component properties** 会显示当前的 `count`。

- **Continue** 运行到下一个断点。**Step Over** 执行当前语句，停在同一调用或调用者的下一条语句。
- **Step Into** 可进入被调用的 XR 回调或函数。**Step Out** 运行到调用者的下一条语句。回调结束后预览会刷新画面。
- **Call Stack** 可跳到 XR 调用位置。最内层调用的 **Locals** 显示已初始化的局部变量和参数。查看属性只读取缓存，界面绑定仍按原来的时机求值。

调试预览通过解释器执行启动时的编辑缓冲区。编辑后重新启动调试以使用新的源码位置。调试支持回调和函数内的可执行语句，包括分支及循环，断点按源码行设置。宿主 Rust 逻辑继续通过 CodeLLDB 调试。

### 预览 3D 场景

打开 [解谜场景](../examples/puzzle3d/puzzle.xr) 并启动实时预览，在视口内拖动绕视、滚轮缩放、点击选择物体。运行仓库任务 **XRack: Play 3D Puzzle** 可启动原生窗口，再用 **XRack: Sync Editor to Running App** 修改运行中的灯光和布局。[解谜示例说明](../examples/puzzle3d/README.md)

在 [Pilot 驾驶模拟](../examples/driving_sim/driving_sim.xr) 的解释器预览中，点 **3D Edit** 后点击车辆可以检查命中位置。**Go to source** 跳到当前文件中的场景记录。记录里显式写成数字的位移、旋转和缩放可用 **Apply to source** 写入编辑缓冲区，预览会重新渲染。修改可撤销，保存由编辑器处理。可编辑字段以记录的局部坐标为准，面板显示的世界命中点是点击位置。

场景编辑沿视口的模型来源查找直接记录列表、`Scene3D.prepare` 和 `Scene3D.combine` 中能唯一定位的记录。计算绑定、继承值、实例表中的单个实例和无法按源码位置唯一定位的记录以只读方式显示。在 **3D Edit** 中按住 Shift 点击，可以操作应用按钮并保留选中项。退出 **3D Edit** 后恢复应用自身的点击和拖动。

同一组件的主预览窗口刷新源码时，场景树会按命名视口、节点层级和摆放键恢复可唯一匹配的节点，并重新读取选框和可编辑字面量。调整位姿后可继续编辑同一物体。删除、重命名或遇到无法区分的同名副本时会清除选中项。

选中有显式 `x`、`y` 或 `z` 数值的物体后，可在画面里拖对应的平移轴。轴按父节点坐标投影，父节点的旋转、缩放和镜像都会影响拖动方向及距离。拖动时更新定位标记和数值，松手后一次写入源码并重绘物体。视线与轴重合时可用数值输入。编辑模式会暂停预览的自动帧推进，退出时继续。

在 [截面颜色示例](../examples/puzzle3d/section_styles.xr) 中，开启 **3D Edit** 后点选一个封口，面板会切换到对应的剖切面。拖动 **N** 手柄可沿世界空间法线移动平面，松手后只写回 `Point3D.new(...)` 中需要改动的坐标。也可以输入 `offset`，用 **Apply to source** 写入。视线与法线重合时可以使用数值输入。

编辑支持单平面的 `section-point`，以及 `section-planes` 的直接记录列表和通过 `root` 引用的直接列表。点和法向量写成字面量且与当前预览帧匹配时可编辑。计算绑定和运行中改过的平面以只读方式显示，仍可用 **Go to source** 定位声明。

声明式 `SectionPlane3D` 在场景树中拥有自己的节点。点击其封口会选中剖切节点，可跳到声明，或用普通 3D 位姿控件编辑该节点的字面量。

启用 **3D Edit** 后，**3D scene tree** 按视口列出准备好的 3D 层级。可展开父节点，直接选中模型、相机、灯光、探针和 `Item2D`。画面点选会在树中标记对应节点。选中的分支、实例或 `Item2D` 会在当前预览帧中显示屏幕选框。选框沿用输入捕获的相机、图层、剖切和裁剪矩形，并随预览缩放和平移。在树中选中带有几何的节点或实例后，点 **Frame selected** 可将它放进当前视口，即使它原先在画面之外。**Reset camera** 恢复该预览窗口的声明视角。构图后开启 **Navigate**，拖动可绕目标旋转，按住 Shift 拖动可平移，滚轮可推拉相机。Alt + 滚轮仍控制预览图像的缩放。这两项操作只改变预览窗口的相机状态。显式隐藏的声明式节点以弱化样式显示，仍可查看属性并跳到源码。导入组件的节点可以跳到定义文件。打开定义文件并重新点选后，可编辑能按源码位置唯一定位的声明式 3D 节点字面量，编辑写入定义文件。绑定字段会标注来源，换模路径以定义文件为基准。

由 `Loader3D` 挂载的 `CollisionShape3D` 会列在自己的父节点下。多个挂载使用相同名字时，点选会保留各自的父场景行，并跳到对应的声明。同一个 `.xr` 文件中定义的挂载组件可以直接定位。跨文件时先打开定义文件，重新点选即可编辑 `size: Vector3D.new(...)` 等字面量，预览会读取定义文件中的未保存改动。尺寸修改写入共享声明，复用该声明的挂载会一起更新。碰撞体属性栏显示局部位置、尺寸、四元数和声明的可见状态。

在场景树中选中当前可用的 `Camera3D`，点击 **View through camera**，可直接查看它声明的姿态和镜头参数。该视口暂时通过选中镜头绘制和点选，适合检查正交、偏轴和自定义镜头。应用设置的镜头构图和捕获画面暂时让位给直接取景。此时仍可选中物体，用 **Frame selected** 沿当前镜头构图。点 **Reset camera** 恢复应用的视口设置。整个过程留在预览窗口。 [具名镜头示例](../examples/puzzle3d/named_camera_fit.xr)

在 **3D Edit** 中点 **Measure** 可直接在现有场景上测量。依次点击可拾取的表面，预览会用标记和线段显示路径，并在工具栏显示最后一段与累计直线距离，单位沿用场景的世界单位。从第三个点开始，工具栏也会显示最近三个点的空间夹角，并在中间点画出角弧。共线时仍可读取角度。用 **Undo point** 移除末点，或点 **Clear points** 开始新测量。一次测量使用同一视口，当前预览的相机、全局剖切面和捕获裁剪也用于投影测量线。切换 **Navigate** 后可继续绕视，测量点保留在原来的世界坐标。同一组件的主预览窗口热重载后保留测量，固定点沿用原来的世界坐标。 [普通 3D 场景](../examples/puzzle3d/named_camera_fit.xr)

在 **Measure** 中勾选 **Follow surfaces**，随后放置的点会跟随命中的三角面。模型移动、旋转、缩放或发生蒙皮变形时，距离和角度按当前姿态更新。退出 **3D Edit** 后可以操作应用或播放动画，测量标记与连线会继续显示。使用有稳定行键的 GPU 实例表时，重排后仍跟随原来的实例。固定点和跟随点可以混用。目标隐藏或三角面无法匹配时，预览会标注该点暂时不可用，缺失点两侧的线段暂停显示，目标恢复后继续更新。热重载后，预览用视口、节点层级和摆放键找回跟随点原来的三角面。实例表沿用原行身份时也可恢复。找不到原表面的点会保留为暂不可用，表面恢复时继续跟随。剖切封口等临时几何可以用固定点测量。 [实例表场景](../examples/puzzle3d/viewport_ui_depth.xr) · [蒙皮示例](../examples/puzzle3d/model3d_deformation.xr)

声明式 `Model3D` 可在预览中点选，按住 Option 或 Alt 可选中它的父节点。字面量 `Point3D.new`、`Vector3D.new` 和 `Quaternion3D.from-euler` 参数可以通过 Move、Scale 和 Rotate 手柄回写。手柄以声明的 `pivot` 为中心。Rotate 显示对应欧拉轴的投影环，沿环拖动可连续转过一圈。Scale 沿局部轴按投影距离调整，镜像轴保持原来的符号。含绑定的分量继续由绑定控制，投影接近一条线的旋转环可用数值输入。松手后生成一次可撤销的源码编辑。

[3D 手柄示例](../examples/puzzle3d/transform_handles.xr) 在带镜像和非均匀缩放的父节点下放置一个蓝色模型。选中模型切换 Rotate 或 Scale，黄色标记标出它的枢轴。

选中能定位到静态网格引用的物体时，面板会显示资源路径，以及 glTF / GLB 清单里的外链资源和嵌入图片数。**Reveal asset** 在资源管理器中定位文件，**Replace mesh…** 选择新的 GLB、glTF、OBJ 或高度图 PNG。直接引用只替换 `@mesh-url` 的路径，`auto-lod` 等选项沿用原设置。继承来的网格在选中记录里写入覆盖。换模会重新渲染预览，并作为一次可撤销的编辑留在缓冲区。Bazel 构建随应用分发的资产仍从 `xr_ui_library(assets = ...)` 读取。

在 **Sync Editor to Running App** 附加到解释器原生窗口后，**3D scene** 显示运行中的视口和模型层级。Option-click 3D 物体可从原生窗口选中该节点，面板显示当前模型行、世界位置和材质槽。面板选中节点时，原生窗口绘制投影位置标记。**Go to Viewport Source** 打开对应视口的源码，可以检查它的模型绑定。由宿主录制生成的行按对象 ID 跟踪，行重排或暂时消失时保留选中的身份。开启视口统计时，采样明细跟随选中的视口。 [Pilot 录制回放](../examples/driving_sim/guide.zh-CN.md#回放外部录制)

## 3D 视口统计

在 VS Code 预览工具栏点击 **3D Stats**，可查看当帧各个视口的输出尺寸、光栅尺寸和采样数，以及网格绘制、顶点引用、粒子、阴影、捕获、深度预通道和透明合成等计数。视口用声明 ID 或场景路径标识。复用的纹理和仅重做显示处理的视口会标出各自的状态。面板显示 CPU 录制耗时。支持时间戳查询的设备也会异步回读实际完成的 GPU 通道时间，逐视口显示通道次数和耗时总和。GPU 数据带有独立的帧号，可对应较早的一帧。动态预览的后续帧会随画面更新这些数据，再点一次 **3D Stats** 可关闭采样。

面板的绘制调用、顶点或索引引用数以及渲染、计算通道数来自 CPU 侧的命令录制，在 GPU 时间戳不可用时也有数据。计数覆盖视口内的阴影、捕获和后处理。开启检查后，同名且同类型的通道合并显示执行次数、绘制数和顶点引用，计算通道显示派发次数。每个视口最多保留 128 个通道分组，超出的命令仍计入总量。面板会标出原生渲染扩展中可能未计入的命令。MCP 的 `viewportStatistics.views[].commandPasses` 提供同一份明细。

每个视口也会列出该帧绘制使用的网格，以及材质和材质着色器绑定的纹理。同一视口内共享的网格缓冲组合和纹理各只列一次。网格显示顶点、索引缓冲的字节数和绘制次数，纹理显示格式、尺寸、mip 层数、估算存储字节和绑定次数。保留帧沿用已渲染的视口纹理；其未重新绘制的网格不会进入该帧清单。每种资源最多记录 128 项，超出时标为截断。MCP 在 `viewportStatistics.views[].assets` 中返回同一组数据。

面板还会显示共享的 3D 网格、纹理、保留视口和管线缓存。资源统计按秒刷新并带独立帧号，应用请求指定采样序号时会立即在该帧结束时取样。支持分配器报告的后端同时显示设备级已用和保留字节。

提交帧和实际呈现帧分别显示每秒帧数、最近间隔和一秒内最大间隔。普通预览显示渲染器的提交帧。macOS 原生窗口可用 `FrameProfileOptions` 选择 `PresentationProfile::Presented`，Metal 回调拿到的实际呈现帧会带独立帧号。

以 `XRACK_PROFILE_UI=1` 启动的实时附加应用也会提供当前窗口的视口统计，附加面板显示同一组字段。MCP 的 `get_update_profile` 也包含 `viewportStatistics`。CPU 录制耗时覆盖命令录制区间。GPU 总和覆盖已采样的 3D 渲染和计算通道。最终的 2D 合成和呈现属于其它阶段，Live Attach 的呈现反馈单独显示。每帧最多收集 64 条视口记录与 512 对通道时间戳，三个读回槽全忙时跳过当帧的 GPU 采样。

### 检查运行中的应用

以热重载模式启动应用，在 VS Code 运行 **XRack: Sync Editor to Running App**。组件树可以查看组件属性、值的类型与可写性，以及记录和模型的采样。属性旁的 **Definition** 跳到声明。**Recent calls** 保留最近完成的 XR 回调和控件处理器，可查看调用链、耗时、参数类型，以及当前源码版本对应的调用位置和定义位置。

用 Bazel 运行仓库异步搜索示例时，可以显式指定会话发现目录。

```sh
XRACK_LIVE_PROJECT="$PWD" XRACK_DEBUG_VALUES=1 bazel run //examples/async_demo:async_demo_live
```

Live Reload 生成的 Rust 组件提供 `try_new()`、`try_get_*` 和 `try_invoke_*`，分别返回启动、属性求值和回调调用的错误。异步搜索示例用 `try_new()` 报告首次加载失败。已有便利方法保留原来的 panic 行为。可变宿主回调重入会触发 AOT panic，解释器的动态调用接口返回重入错误。

用 `XRACK_DEBUG_VALUES=1` 启动应用可额外捕获回调实参、返回值和已有缓存的私有属性值。未求值或已失效的私有绑定显示为无缓存。调用历史有容量上限。热重载前的帧仍可查看，源码跳转仅开放给当前版本。这个面板展示解释器里的 XR 调用帧。Rust 和 Python 宿主内部的堆栈及断点由各自的调试器提供。

在 macOS 或 Linux 上，可以把同一个开发会话接到 MCP 客户端。配置 `stdio` 启动命令及参数，例如：

```json
{
  "command": "node",
  "args": [
    "/path/to/xrack/crates/xrack-lsp/vscode/xrack-mcp.js",
    "--project",
    "/path/to/workspace"
  ]
}
```

先用 `list_sessions` 选择应用，再用 `get_ui_tree` 或 `get_node` 查值。用 `read_model` 分页读取公开的字符串或记录模型，继续翻页时核对 `modelRevision` 是否一致。用 `get_calls` 和 `get_call_stack` 查最近的调用，用 `get_diagnostics` 核对热重载错误和应用中的源码版本。这些查询工具只读取工作区里正在运行的开发会话。开启值捕获时，请使用适合共享给调试客户端的数据。

`get_update_profile` 的 `renderSamples` 包含布局准备代次 `preparedRevision` 和当前帧的 `sceneChanges`。例如，`pooledRows` 和 `reusedRows` 可用于观察虚拟行离开与再次进入视口时的身份变化。`measure` 统计测量输入变化的节点，实际布局次数仍看 `layoutRuns`。

### 录制交互和分析更新

启动热重载示例时开启录制和采样。文本录制额外要求 `XRACK_DEBUG_VALUES=1`，会跳过密码输入。

```sh
XRACK_LIVE_PROJECT="$PWD" XRACK_RECORD_UI=1 XRACK_PROFILE_UI=1 XRACK_DEBUG_VALUES=1 \
  bazel run //examples/async_demo:async_demo_live
```

在 **Sync Editor to Running App** 面板点 **Copy Recording**，或用 MCP 的 `get_recording` 导出 JSON。首版记录主窗口中 ID 唯一的按钮点击、文本框的提交文本，以及成功应用的热重载代次。重复行、触摸手势和未命名目标需要单独验证。录制达到上限会标记为截断。在开发应用上额外设置 `XRACK_CONTROL_UI=1`，MCP 可按当前源码代次调用 `click` 和 `fill`。动作通过窗口的命中测试和输入交互处理。用 `wait_for_property` 等待属性值或模型行数达到预期，也可以把断言写进回放。

```sh
bazel test //tests:ui_replay_test
XRACK_REPLAY_FILE=/absolute/path/recording.json \
  bazel run //tests:ui_replay_test -- replay_recorded_actions
```

要把同一源码版本里的点击和填值变成可独立运行的测试，在 Attach 面板点 **Save UI Test**。选定保存位置后，可以为生成的 `.xrtest` 加上公开属性或焦点断言。打开测试文件并运行 **XRack: Run UI Test**，输出面板会显示通过的步骤数和首个失败的现场。带热重载步骤的录制仍可用 **Copy Recording** 导出供专用回放使用。参见 [声明式 UI 测试](testing.md#声明式-ui-测试)。

### 回放异步搜索场景

异步搜索的 [回归场景](../tests/async_search_scene.json) 先后查询 `cloud` 和 `sensor`，再把结果行从 30px 改成 42px。场景先交付请求 2 的结果，然后交付迟到的请求 1。两种后端在每步都对照查询、加载状态与结果。在解释器中，源码版本 1 保存重载后的 42px 布局。Rust AOT 执行相同的输入和业务断言，使用它构建时生成的布局。

```sh
mkdir -p .tools
XRACK_REPLAY_FILE="$PWD/tests/async_search_scene.json" \
XRACK_REPLAY_REPORT="$PWD/.tools/async-search-replay.html" \
  bazel run //tests:ui_replay_test -- replay_recorded_actions --exact
```

用浏览器打开生成的 HTML。拖动滑块或按左右方向键，查看同一步的两个后端、实际物化结果的标签和行高。报告里的列表根据走过布局流程的节点生成，适合核对文本和状态。

展开 **Changes and update counters**，可以把当前操作与前后的 `query`、`loading`、`result-query` 和 `results` 关联起来。报告同时记录该步骤的实际属性求值、缓存命中、无窗口布局次数、行实例化和命名视觉绑定读取。旧请求被拒绝的那一步可以直接检查属性差异为空，且没有重新布局。

**Structured events** 显示同一步收到的 `tracing` 事件。可以沿 `request_id` 查询请求发出与处理时的源码代次、处理结果、宿主调用了哪些属性写入，以及对应的更新计数。写入事件记录属性名和 Rust 调用位置，实际前后值从步骤快照读取。

可从 **Copy Recording** 导出的 JSON 开始制作新场景。将 `version` 设为 `2`，给每次 `complete_search` 指定从 1 开始的请求编号，按想复现的顺序填入 `rows`。用 `expect_searches` 确认请求顺序，再加上 `expect_property` 和 `expect_results` 断言。给 `reload_layout` 写入 `edits` 列表，每项用 `before` 和 `after` 指定一个在当前源码中唯一的替换位置。保存 JSON 即可重新执行，也可以作为测试夹具提交。原来的版本 1 录制文件仍可直接回放。

### 检查实时搜索请求

```sh
XRACK_LIVE_PROJECT="$PWD" XRACK_PROFILE_UI=1 bazel run //examples/async_demo:async_demo_live -- --trace
```

附加运行中的应用后，在 **Request traces** 里选择请求编号，检查后台完成、UI 处理结果和属性写入。终端会输出同一个 `xrack::diagnostics` 事件流。窗口合并多次结果写入时，一条 UI 更新会列出当批次关联的请求编号。该模式也会开启窗口更新采样。事件字段包括请求编号、源码代次、处理结果及写入的属性名和源码位置。

### 查看动效逐帧布局

动效时间轴使用 [AnimationsDemo](../examples/layout/layout.xr) 中的线性条和延迟缓动条。XRack 按 10 毫秒采样过渡，检查两个后端的布局坐标一致，再用 GPU 导出解释器画面。拖动滑块可以查看该时刻的原始渲染和两个元素的布局边界。

```sh
mkdir -p .tools
XRACK_MOTION_REPORT="$PWD/.tools/motion-timeline.html" \
  bazel run //tests:ui_motion_timeline_test -- sample_animation_timeline --exact
```

每个采样帧的表格也会显示插值、布局、绘制与 GPU 读回、PNG 编码的耗时。绘制与读回按整段操作的墙钟时间计，包括 CPU 提交和等待。修改示例中 `animate` 的时长、延迟或 `cubic-bezier` 后，可重新生成报告进行对照。调用常规 `bazel test //tests:ui_motion_timeline_test` 会验证采样坐标。

**UI updates** 和 MCP 的 `get_update_profile` 显示当前源码版本的 MLIR 计划和窗口更新样本。选择节点后可以查看该 ID 对应的编译决策和最近更新中的命名视觉绑定读取、行实例化数。窗口样本还包含属性实际求值数、缓存命中数、布局执行与复用次数，以及更新阶段的 CPU 耗时。视觉绑定读取包含取缓存的调用，CPU 耗时不含 GPU 绘制。列表行计数累加本次布局的实例化工作，同一行可能在多次准备中出现。

也可从编译器直接导出计划，带回源位置按控件核对重绘标记、静态子树和行缓存决策。

```sh
bazel run //:xrackc -- --emit update-plan examples/async_demo/async.xr
```
