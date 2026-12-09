# 控件与布局参考

[返回项目首页](../README.md)

列表、树和表格见 [模型与虚拟视图](models.md)。控件的完整可运行用例见 [examples](../examples/)。

## 主题、布局和动画

窗口可设置 `color-scheme: system;` 跟随宿主系统主题，或用 `light`、`dark` 固定应用内容的配色。`accent-color` 可绑定到应用状态，用于按钮、滑条、焦点和选中态。主题同时应用到窗口内的菜单和弹层。控件显式指定的背景和前景会覆盖调色板默认值。省略主题属性时沿用原有配色。运行 `bazel run //examples/controls:controls -- --theme` 可实时切换三种模式。

Android 的 Activity 把系统夜间模式变化转发给 Rust，由 Rust 更新窗口调色板。示例在 Manifest 的 `android:configChanges` 中声明 `uiMode`，让原窗口接收配色变化并保留页面状态。 [Android 系统配色回归](../examples/android/guide.zh-CN.md#颜色与字体回归)

iOS 的 `system` 模式读取 UIKit 当前窗口的外观，应用运行中切换浅色或深色时会刷新调色板，回到前台时也会重新读取。[iOS 系统外观示例](../examples/ios/guide.zh-CN.md#系统外观示例) 演示了这一过程。

iOS 开启「增强对比度」后，默认文字、输入边框、焦点指示、选中态和滚动滑块使用对比更强的配色。`system`、`light` 和 `dark` 都会响应这个设置，控件显式指定的颜色仍由其属性决定。

iOS 开启「不以颜色区分」后，`TabBar` 和 `TabWidget` 为当前标签加下划线，`ComboBox` 为已选项加勾标，并用轮廓标出当前键盘高亮项。自定义选项内容会为勾标留出空间，整个选项仍可点击。应用运行中切换设置或返回前台时会刷新标记。[iOS 选择示例](../examples/ios/guide.zh-CN.md#系统外观示例)

`HorizontalLayout` 和 `VerticalLayout` 支持四边 `padding-*`、`spacing`、`min-*`、`preferred-*`、`max-*`、双轴伸缩与对齐。组件实例可以在使用处声明这些尺寸约束和子项属性，实例上的绑定通过 `xr.layout_bind` 进入场景树。主轴对齐支持 `stretch`、`start`、`center`、`end`、`space-between`、`space-around` 和 `space-evenly`。交叉轴可用 `cross-axis-self-alignment` 覆盖单个子项。`layout-order` 改变视觉位置，键盘焦点按声明顺序移动。

`GridLayout` 支持 `Row`、`row`、`col`、`rowspan`、`colspan` 和分轴间距。尺寸绑定可使用相对父容器内容区域的百分比，例如 `width: 50%;`。`animate width { duration: 220ms; }` 可对相同类型的视觉属性值做线性过渡。

在 iOS 开启「减弱动态效果」后，`animate`、状态过渡和 `StackView`、`SwipeView` 的切页动画会直接显示目标状态。拖动页面时仍会跟手，松手后立即显示当前页或目标页。应用会在系统设置变更和回到前台时重新读取偏好。

iOS 会按系统「文字大小」缩放默认字号和控件显式指定的 `font-size`，文字测量、编辑选区和实际绘制使用同一字号。更改系统字号或返回应用时，宿主重新计算布局，并清除旧字号对应的列表行缓存。显式指定的控件宽高仍由应用布局决定，长文字可用自动高度、换行或滚动容器容纳。

iOS 开启「粗体文本」后，控件会选择可用的较重字重，简体中文可回退到苹方中粗体。布局、文字绘制与光标定位使用同一份字形度量。切换设置后，字号继续跟随「文字大小」。

同一过渡可以用 `animate x, width` 应用于多个属性。`duration` 和 `delay` 用毫秒整数声明，默认均为 `0ms`。`easing` 支持 `linear`、`ease`、`ease-in`、`ease-out`、`ease-in-out` 和 `cubic-bezier(x1, y1, x2, y2)`。自定义曲线的两个 x 坐标均须在 0 到 1 之间。`enabled` 可绑定应用状态，关闭后属性直接显示目标值。相同类型且色标数量一致的渐变也可参与过渡。

每个属性保留自己的开始和结束时间。目标改变时从当前显示值起步，其他属性继续原有过渡。窗口在延迟期间可等待下一次唤醒。运行 `bazel run //examples/layout:layout -- --animations`，可对比线性与缓动，在过渡中反转目标或只更新旁边的计数。

`states [ alarm when root.level >= 2: { indicator.width: 280px; } ]` 可在一个状态里覆盖多个视觉属性。每个状态组按声明顺序选择第一个满足 `when` 的状态。没有匹配的覆盖时读取原绑定，即使原绑定依赖的值在状态激活期间变化也会恢复到最新结果。状态覆盖可作用于声明元素及同一组件、同一重复上下文内的后代。

状态可以改变组件实例的 `in`、`in-out` 输入及调用方设置的布局属性，例如 `badge.caption: "告警"; badge.width: 280px;`。输入覆盖参与组件属性的惰性求值，内部控件和外部 getter 会读到相同的值。状态退出时恢复调用方的最新绑定，或使用子组件的默认值。状态覆盖由声明它的组件提供。接收端的写入保留这条绑定，状态退出后显示最新的基础值。状态可以声明在实例体内，重复实例会按当前行独立选择状态。编译器检查循环依赖和与双向链接的冲突。运行 `bazel run //examples/layout:layout -- --component-states` 查看状态联动和布局转场。

状态内部的 `in`、`out` 和 `in-out` 可以声明 `animate indicator.width { duration: 300ms; }`。转场属性需要一个显式的原绑定。`animate *` 为该状态修改的可插值属性提供默认时序，显式声明优先。同一属性同时命中进入和离开时序时采用进入时序。运行 `bazel run //examples/layout:layout -- --states`，在正常、预警和告警之间切换，观察中途反转与恢复。

[Android 状态转场示例](../examples/android/guide.zh-CN.md#状态转场回归) 比较组件移动过程中的实际绘制边界和触摸命中，验证退出状态时恢复最新的基础宽度。

`GroupBox` 为控件提供标题和边框，直接子项沿用垂直布局的间距、对齐与尺寸约束。`content-padding` 设置默认内边距，四边 `padding-*` 可单独覆盖。设置 `checkable: true;` 后，标题可用鼠标、键盘或辅助技术勾选，`checked` 可双向绑定，用户切换时触发 `toggled(bool)`。

取消勾选会保留内容和布局，禁用组内输入、快捷键和弹层。普通输入焦点会回到仍可用的分组标题。运行 `bazel run //examples/controls:controls -- --groups` 体验。

`Expander` 默认折叠。设定 `title` 和可双向绑定的 `expanded`，就可以通过点击标题、Enter、Space 或无障碍展开和折叠。用户切换会触发 `expanded-changed(bool)`。折叠释放内容占用的布局空间，保留控件状态，并把内容里的焦点移回标题。展开后的子项沿用垂直布局的内边距、间距与尺寸约束。 iOS 的展开标题会读出当前状态，并提供 **Expand** 或 **Collapse** 无障碍动作。展开后的子控件可以分别聚焦。可勾选的 `GroupBox` 会同时向 UIKit 报告标题的勾选值和子项的禁用状态。运行 `bazel run //examples/controls:controls -- --expander`，输入草稿后按 F8 折叠，再展开可继续编辑。

[Android 连接面板](../examples/android/guide.zh-CN.md#独立控件回归) 演示编辑时折叠、标题焦点恢复和草稿保留，也可比较禁用分组时保留的布局。

`FlowLayout` 按子项的首选尺寸自动换行，设置 `orientation: vertical;` 可改为纵向排列并换列。每一行或列独立应用 `alignment` 和 `cross-axis-alignment`，子项仍可使用尺寸约束、`layout-order` 和 `cross-axis-self-alignment`。用 `horizontal-spacing` 和 `vertical-spacing` 分别控制两个方向的间距，默认沿用 `spacing`。隐藏和零尺寸子项不参与排布。运行 `bazel run //examples/layout:layout -- --flow` 后调整窗口宽度，可观察按钮换行和下方状态文本的位置变化。

`FlexboxLayout` 支持 `flex-direction` 的 `row`、`row-reverse`、`column` 和 `column-reverse`，以及 `flex-wrap` 的 `wrap`、`no-wrap` 和 `wrap-reverse`。`alignment: stretch;` 按主轴伸缩权重分配每行的剩余空间，并遵守最大尺寸。空间不足时按首选尺寸比例收缩，受最小尺寸限制。`cross-axis-line-alignment` 分配行与行之间的空间，`cross-axis-alignment` 和子项的 `cross-axis-self-alignment` 对齐行内元素。`spacing-horizontal` 和 `spacing-vertical` 可分别设定两个方向的间距。Tab 和无障碍按布局方向及 `layout-order` 遍历。运行 `bazel run //examples/layout:layout -- --flex` 体验。

窗口或容器可用 `layout-direction: right-to-left;` 设置布局方向，子树继承最近的声明。局部组件可用 `left-to-right` 覆盖。线性布局、流式布局、Flexbox、GridLayout 和 GridView 会按方向放置子项，`start` 和 `end` 随之调整。显式坐标和四边 padding 使用屏幕的物理方向。虚拟网格的左右方向键按屏幕位置导航。运行 `bazel run //examples/layout:layout -- --rtl` 可以切换方向并比较嵌套覆盖。

[Android 方向与换行回归](../examples/android/guide.zh-CN.md#方向与换行布局回归) 验证网格镜像、Flow 和 Flex 换行后的触摸命中，以及 Flex 的键盘焦点顺序。

文字和编辑器可用 `horizontal-alignment: start;` 或 `end` 对齐到逻辑起止边。最近的 `layout-direction` 声明决定这两条边，未声明时使用文本自身的方向。`left` 和 `right` 表示物理边。编辑器用实际对齐后的文字位置计算点击、选区、光标、输入法锚点和无障碍文本范围。运行 `bazel run //examples/form:form -- --rtl-text` 体验。

`Text` 和 `Label` 可以用 `accessible-heading-level: 2;` 声明章节标题。整数 `1` 到 `6` 表示标题层级，默认 `0`，范围外的值按普通文字处理。标题名称优先使用非空的 `accessible-name`，其次使用 `text`。无障碍树会保留层级，iOS 会将标题交给系统的标题导航。视觉样式和键盘焦点顺序由原有属性决定。

`Text` 和 `Label` 的 `accessible-live` 接受 `AccessibleLive`。默认 `off`。设置 `polite` 可在读屏有空时播报刷新结果等状态文字，`assertive` 用于需要打断当前播报的紧急状态。开启后，非空文字的变化会交给系统无障碍适配器，控件保留原有焦点顺序。与标题层级同时启用时，播报内容使用标题的无障碍名称。

```xr
Label {
    text <- root.upload-status;
    accessible-live <- polite;
}
```

`Label` 默认不自动换行，适合标题和状态文字。`Text` 保留现有的默认换行。两者都支持 `wrap`、`horizontal-alignment`、`vertical-alignment`、`overflow` 和 `max-lines`。`start` 和 `end` 按段落方向解释，`left` 和 `right` 指物理边缘。`overflow: elide;` 按字素簇缩短超宽文字，隐藏后续行时在最后一个完整可见行加省略号。辅助技术仍可读取完整文本。运行 `bazel run //examples/layout:layout -- --labels` 体验。

子控件按下时可先进入按压状态。触点移动超过阈值并由滚动或双指手势接管后，原控件会收到取消，抬手不会触发原先的点击。

### 锚点布局

`HorizontalLayout` 和横排控件可用 `cross-axis-alignment: CrossAxisAlignment.baseline;` 对齐第一行文字基线。单个子项可以用 `cross-axis-self-alignment` 覆盖对齐。布局后的只读 `baseline-offset: length` 是从元素顶部到基线的距离。绝对布局里的 `anchor-baseline: title.baseline;` 使用同一套几何，适合不同字号或正文与输入框对齐。

`Window`、`Rectangle` 等采用绝对布局的容器，可以把直接子元素贴到父容器内容区或同级元素的边。锚点用布局坐标计算，旋转、缩放和裁剪在放置之后应用。

```xr
sidebar := Rectangle {
    anchor-left: parent.left;
    anchor-top: parent.top;
    anchor-bottom: parent.bottom;
    width: 160px;
}
Rectangle {
    anchor-left: sidebar.right;
    anchor-right: parent.right;
    anchor-top: parent.top;
    anchor-bottom: parent.bottom;
    anchor-margin: 12px;
    anchor-left-margin: 18px;
    anchor-right-margin: 0px;
    Button { anchor-center-in: parent; text: "确认"; }
}
```

- `anchor-fill: parent;` 同时设置四边。`anchor-center-in: parent;` 同时设置两个中心。它们也接受同级元素 ID。
- `anchor-left`、`anchor-right`、`anchor-horizontal-center` 引用横轴锚线。`anchor-top`、`anchor-bottom`、`anchor-vertical-center` 引用纵轴锚线。边锚点优先于同轴中心。单条锚线按显式或首选尺寸定位，两条对边共同决定该轴的位置和尺寸。`anchor-margin` 在每条边的内侧保留同样的逻辑像素间距。
- `anchor-left-margin`、`anchor-right-margin`、`anchor-top-margin` 和 `anchor-bottom-margin` 分别覆盖对应边的 `anchor-margin`。四个属性都接受 `length` 和动态绑定。显式 `0px` 清除该边的间距，负值把该边移出锚线。边距只作用于已设置锚点的边，也适用于 `anchor-fill`。
- 两条静态父级边锚点或 `anchor-fill: parent;` 已经决定某一轴的尺寸时，编译器和编辑器会在冗余的 `width` 或 `height` 上给出警告。锚点可能因动态绑定、状态或同级目标不可用而失效时，显式尺寸可作为回退。
- 支持前向引用。同级目标隐藏或暂时不存在时，跳过对应的锚线。通过字符串绑定可以动态切换目标，例如 `anchor-left <- root.compact ? "parent.left" : "sidebar.right";`。空字符串清除直接锚线。一个轴上的循环及依赖该循环的元素沿用该轴的绝对布局。
- `Page` 和 `ApplicationWindow` 的普通子项以正文区为父级锚框，页眉、页脚和菜单栏沿用专用布局。`ScrollView` 和 `Flickable` 以明确给定的内容尺寸或视口尺寸为锚框。锚定完成后，滚动偏移作用于所有内容。
- `HorizontalLayout`、`VerticalLayout`、`GridLayout` 等管理直接子项的容器会诊断冲突的锚点。可用一个普通 `Rectangle` 接收容器分配的空间，再对这个矩形的子项使用锚点。

运行 `bazel run //examples/layout:layout -- --anchors`，调整窗口大小观察侧栏、内容区和居中按钮。

## 替换控件部件

在 `Button` 下声明一个 `ButtonContent`，可用任意视觉子树替代默认文字与图标。在 `Slider` 下声明一个 `SliderHandle`，可自定义手柄的颜色、边框和尺寸。按键、焦点、指针和无障碍操作由父控件处理，部件内部不会形成额外的焦点目标。自定义按钮仍可通过 `text` 或 `accessible-name` 提供辅助技术使用的名称。

`CheckBox`、`RadioButton` 和 `Switch` 可以各声明一个 `ToggleIndicator`。部件由父控件摆放，可用 `width` 和 `height` 设置尺寸，标签会自动为它留出空间。内部可以放同一个自定义视觉组件，并将样式绑定到选中值或三态值。点击和键盘操作仍由父控件接收，辅助技术读取原控件的角色和状态。运行 `bazel run //examples/slots -- --toggle-indicators` 体验三个控件共用视觉组件的示例。

`Switch` 和 `SwitchDelegate` 可以各声明一个 `SwitchThumb`。滑块宽高可以写成长度或相对于轨道的百分比。它由控件摆放，实时跟随拖动预览，并自动处理 RTL。它可以搭配默认轨道或同级的 `ToggleIndicator`。虚拟列表中的部件可读取当前行的值来设置样式。运行 `bazel run //examples/controls -- --rtl-feedback` 试拖「同步」开关。

`SpinBox` 和 `DoubleSpinBox` 可分别声明 `SpinUpIndicator`、`SpinDownIndicator`。两个部件独立可选，省略的一侧使用默认箭头。控件为上下按钮分配同列的等高区域，子项声明的尺寸参与控件首选尺寸，空间不足时最多占一半宽度。文字编辑、方向键、鼠标和辅助技术仍由父控件处理。步进按钮列放在布局的末尾侧，RTL 时移到左侧，文字编辑区随之换边。运行 `bazel run //examples/slots -- --spin-indicators` 切换方向并体验整数和小数步进。

`RangeSlider` 可独立声明 `RangeLowerHandle` 和 `RangeUpperHandle`，省略的一侧使用默认手柄。控件根据两个部件的尺寸确定共同的轨道范围。绘制、命中和无障碍边界使用同一位置，`live: false;` 时部件也跟随拖动预览。两个端点保留独立的键盘焦点和无障碍数值。运行 `bazel run //examples/slots -- --range-handles`，体验横向下限和纵向上限定制。

iOS 增大系统字号时，按钮会按文字测量所需空间。显式限制高度时，内置标签可收紧默认上下内边距，再按可用空间调整字号。能容纳的整行会完整绘制，放不下的内容用省略号提示。无障碍树保留完整按钮名。替换的 `ButtonContent` 使用自己的布局。

`TabButton` 也可使用 `ButtonContent`，包括通过 `for` 创建的标签。标签会用替换内容测量它在横排或竖排中的长度，显式的 `width` 或 `height` 优先。保留 `text` 或 `accessible-name` 给辅助技术使用。选中态、键盘导航和滚动仍由 `TabBar` 处理。运行 `bazel run //examples/slots -- --tab-content` 查看同一个视觉组件在按钮和标签间的复用。

`bazel run //examples/slots:slots` 展示有内容插槽的设置面板、带计数的按钮内容和自定义音量手柄。用 Tab 切换焦点，Space 激活按钮，方向键调整音量。

## 文字和输入

`StyledText` 接收 `styled-text` 值并复用标签的布局属性。``@markdown("**粗体**、*斜体*和 `xrackc`")`` 在编译时生成文字和字素对齐的样式区间。支持段落、标题、粗体、斜体、删除线、代码和链接。图片和 HTML 会产生诊断。Rust 可用 `StyledText::from_markdown` 解析动态内容，也可用 `StyledText::from_parts` 提供有样式区间和链接的文本。
Markdown 链接用 `[文案](目标)` 声明，默认显示下划线并可配置 `link-color`。鼠标和 Tab / Enter 均可触发 `link-activated(target)`，应用收到字符串后决定如何处理。布局截断和祖先裁剪会同步限制链接的命中范围和焦点。运行 `bazel run //examples/layout:layout -- --styled-text` 体验换行和截断。

普通 `for` 模板中的匿名 `StyledText` 也支持 `link-activated(target)`。回调可以读取触发链接的记录。记录已移走或链接内容已更新时，旧场景中的链接不会触发回调。

设置 `selectable: true;` 后，`StyledText` 可以拖选、双击选词、全选和复制纯文本。选区按已排版的字形定位，样式和链接保持有效。短按链接触发 `link-activated`，从链接上开始拖动则选择文字。可通过 `selected-text` 读取选中内容，通过 `select-all()`、`select-word()`、`set-selection-offsets(anchor, focus)`、`clear-selection()` 和 `copy()` 操作已聚焦的选区。全选包含原文中被截断的部分。运行 `bazel run //examples/layout:layout -- --selectable-styled-text` 体验。

Android 库存示例的 **Open bulletin** 演示轻触链接、长按选词、从编辑菜单复制纯文本，以及截断后的链接命中。设备回归目标为 `//examples/android:bulletin_ui_test`。[Android 示例](../examples/android/guide.zh-CN.md#富文本触摸回归)

窗口可绑定 `default-font-family`、`default-font-size`、`default-font-weight` 和 `default-font-italic`。文字、按钮和输入控件可分别用 `font-family`、`font-size`、`font-weight` 和 `font-italic` 覆盖窗口设置。字体可用系统字体族名或 `monospace`。缺少所选字形时继续用系统回退字体。字重使用 100 到 900，400 为常规字重，0 沿用默认值。可变字体使用支持的字重和斜体轴。布局、GPU 绘制、编辑器光标和无障碍文字范围共用字体选择。运行 `bazel run //examples/layout:layout -- --fonts`，切换等宽字体和字号，观察单行输入和多行换行。

在 `.xr` 文件顶部写 `import "fonts/example.ttf";` 可内嵌本地 TTF、OTF 或 TTC 字体。路径相对于声明所在的 `.xr` 文件，Bazel 目标通过 `xr_ui_library` 的 `assets` 列出字体文件。通过字体内部的字体族名设置 `font-family` 或 `default-font-family`。内嵌字体优先于系统同名字体，TTC 可按字重和斜体选择文件中的字体变体。

编译器校验字体并把字节嵌入生成的 Rust。同一文件在组件导入链中出现多次时只嵌入一次。窗口使用各自的字体上下文，Rust 的离屏渲染也可以选择 `TextSystem::bundled_only()`。运行 `bazel run //examples/layout:layout -- --bundled-fonts` 可查看内嵌的两款字重和一个使用内嵌字体的输入框。

`TextInput` 和 `LineEdit` 提供单行键盘编辑、选区、IME 预编辑和提交。`text <-> root.query;` 与 `checked <-> root.flag;` 分别把文本输入和复选框与可写属性相连。条件子元素用 `if condition : Element { ... }` 表达，隐藏时保留组件的内部状态。重复元素用 `for item[index] in root.items : Text { ... }` 表达，接受整数计数、`[string]` 和命名记录列表，以匿名、无状态的显示模板生成纵向列表。

`TextInput`、`LineEdit`、`TextEdit`、`TextArea`、`SearchField` 和可编辑的 `ComboBox` 默认使用 6 个逻辑像素的内边距。`padding` 设置四边的统一值，`padding-left`、`padding-right`、`padding-top`、`padding-bottom` 可以分别覆盖，方向以屏幕物理边为准。布局会给内边距预留空间。多行换行、选区、光标与输入法定位都在内缩后的区域计算。下拉箭头和搜索按钮保留各自的点击区域。

`placeholder-text-color` 是可绑定的 `color`，用于编辑区为空时的占位文字。正常输入使用 `color`，禁用时使用主题颜色。运行 `bazel run //examples/form:form -- --editor-insets`，可以切换四边内边距，在单行和多行中试用鼠标与键盘输入。

在单行输入中设置 `input-type: password;` 后，每个字素簇默认显示为圆点 `•`，IME 预编辑也会遮罩。`TextInput`、`LineEdit` 和可编辑的 `ComboBox` 可用 `password-character: "*";` 换成其他标记。使用字符串的第一个字素簇。空值、空白、控制字符、超过 64 字节或连续显示时会合并的标记使用默认圆点。应用通过 `text` 绑定读写真值。`TextInput` 和 `LineEdit` 可用 `password-visible: true;` 显式显示原文。剪贴板复制和剪切仍被禁用，无障碍树仍只发布遮罩后的值和选区。运行 `bazel run //examples/form:form -- --password` 体验显示和切换遮罩。

`password-mask-delay` 以毫秒为单位。设为 `750` 可短暂显示刚键入的单个字素。默认 `0`，所有字符立即遮罩。计时从这次键入开始。粘贴、程序写入、IME 预编辑或提交都保持遮罩。移动光标、失焦、窗口失活或关闭延迟后会恢复完整遮罩。剪贴板和无障碍沿用密码字段的规则，无障碍仍只收到遮罩字符。

Android 示例的 **Open holds → Open privacy** 可体验自定义遮罩和显式显示。同一场景的设备回归使用键盘快捷键验证两种显示状态下的复制与剪切保护。 [Android 控件回归](../examples/android/guide.zh-CN.md#独立控件回归)

`TextInput` 和 `LineEdit` 的 `input-type: number;` 接受 ASCII 数字，`decimal` 允许前置正负号和一个小数分隔符。`decimal-separator` 默认为 `"."`，也可设为 `","`。空文本、单独的符号或分隔符可作为编辑中间态，按 Enter 提交需至少有一位数字。`input-type: search;` 将单行输入向辅助技术标记为搜索框。

`input-type: email;`、`url` 和 `tel` 可用于 `TextInput`、`LineEdit` 和可编辑的 `ComboBox`。在 iOS 和 Android 上，它们分别选择邮箱、网址和电话键盘。iOS 也把用途提供给 UIKit 的文本内容提示。三种类型沿用普通文本的编辑和校验规则，可用 `input-pattern` 或 `minimum-length` 声明表单约束。示例见 [iOS 巡检表单](../examples/ios/README.md)。

`TextInput`、`LineEdit` 和可编辑的 `ComboBox` 可用 `input-purpose` 向 Android 和 iOS 声明自动填充用途。`auto` 沿用 `input-type` 对应的系统提示。`input-type` 负责键盘类型与文本输入行为，`input-purpose` 负责告诉系统字段的用途。例如 `input-type: email; input-purpose: username;` 会用邮件键盘输入登录账号。[移动端自动填充示例](../examples/mobile-autofill/) · [Android 提示](https://developer.android.com/reference/androidx/autofill/HintConstants) · [UIKit 内容类型](https://developer.apple.com/documentation/uikit/uitextcontenttype)

| 用途 | `InputPurpose` 值 |
| --- | --- |
| 登录 | `username`、`current-password`、`new-password`、`one-time-code` |
| 联系方式 | `name`、`given-name`、`middle-name`、`family-name`、`email`、`tel` |
| 地址行 | `street-address`、`address-line1`、`address-line2` |
| 地区和邮编 | `address-city`、`address-region`、`address-sublocality`、`postal-code`、`country-name` |

独立应用和嵌入式 SDK 共用这些字段用途。Android Autofill 服务可以一次填入多个字段，沿用控件的校验和 `edited` 回调，并保留当前焦点。可填充字段须可见、启用且可编辑。iOS 通过原生输入控件向 UIKit 提供相应的内容类型。系统建议取决于设备设置和可用记录。[登录字段示例](../examples/ios/guide.zh-CN.md#登录与验证码字段)

iOS 的 `TextInput`、`LineEdit`、`TextEdit`、`TextArea`、`SearchField` 和可编辑的 `ComboBox` 可以绑定 `keyboard-capitalization`、`auto-correct` 和 `spell-check`。`KeyboardCapitalization` 提供 `auto`、`none`、`words`、`sentences` 和 `characters`。普通文本默认按句首大写，自动更正和拼写检查沿用系统设置。技术字段默认关闭辅助输入。两个布尔属性可分别覆盖默认行为，密码和验证码字段始终关闭这三项。绑定变化会在当前组字结束后生效。[iOS 键盘辅助输入示例](../examples/ios/guide.zh-CN.md#键盘辅助输入)

iOS 独立应用和嵌入式 `XRackView` 采用同一套规则。Android 的两个宿主会把 `keyboard-capitalization` 和 `auto-correct` 写入系统文本输入标志。Android 的拼写建议由输入法管理，`spell-check` 的独立开关用于 UIKit。[Android 输入类型](https://developer.android.com/reference/android/text/InputType)

iOS 的单行编辑器会根据 `input-type` 选择系统键盘。数字和电话字段的 **Done**、搜索字段的系统搜索键和外接键盘的 Return 使用同一套提交规则。通过校验时提交并收起数字、电话或搜索键盘，未通过时保留焦点供继续修改。其他单行字段的回车触发 `accepted`，多行字段的回车插入换行。

`TextInput`、`LineEdit` 和可编辑的 `ComboBox` 支持 `return-key: next;` 和 `return-key: done;`。按键先校验当前值并触发原有提交回调。`next` 沿当前窗口或弹层的 Tab 顺序移动到下一个可编辑字段，跳过隐藏、禁用和只读字段。没有下一项时结束编辑。`done` 直接结束编辑。校验失败会保留焦点。默认的 `auto` 沿用输入类型原有的回车行为。iOS 会设置系统键盘上的 Next 或 Done，数字和电话键盘通过工具栏提供相应按钮。Android 使用系统输入法的对应操作。

iOS 对使用 `return-key: next;` 或 `done;` 的字段默认提供键盘工具栏导航。文本编辑器可以用 `keyboard-navigation: true;` 手动开启，例如让 `TextArea` 显示字段导航，同时保留 Return 换行。`keyboard-navigation: false;` 隐藏导航按钮，回车动作仍由 `return-key` 决定。

**Previous field** 和 **Next field** 先校验并提交当前字段，再沿同一焦点范围移动。到达首尾时，相应按钮不可用。校验失败时保留草稿和焦点，组字期间暂停导航。数字和电话键盘上的 **Next** 也可以直接移到下一项。

这些表单操作也适用于 Android SDK 的 `XRackSurfaceView` 和 iOS SDK 的 `XRackView`。Android 会把当前字段的 Next、Done 和可用导航方向提供给系统输入法。iOS 在系统键盘和键盘工具栏上提供对应操作。

iOS 停靠键盘打开时，`TextEdit` 和 `TextArea` 会随输入和光标移动，按需滚动启用了 `auto-reveal-focus` 的外层 `ScrollView` 或 `Flickable`，以显示当前行。iPad 浮动键盘盖住可见光标时，表单内容会暂时移开。键盘移走后恢复原位置，滚动绑定保留原值。[长备注示例](../examples/ios/guide.zh-CN.md#键盘辅助输入)

表单对话框可以把输入项放进一个 `ScrollView` 或 `Flickable`，再把 `DialogButton` 或 `DialogButtonBox` 作为紧随其后的直接子项。纵向空间足够时按钮留在正文下方。键盘或小视口让正文不足一行时，弹层会在安全区内收紧上下外边距。横向有余量时，按钮移到逻辑末端，正文继续滚动。RTL 下操作区移到左侧。[键盘表单示例](../examples/ios/guide.zh-CN.md#键盘辅助输入)

iOS 的编辑器在旋转和停靠键盘调整视口期间会保留仍有效的 UIKit 编辑焦点。布局稳定后，滚动视口会继续显示当前字段。控件被隐藏、禁用或移出当前弹层时，焦点正常转移。

iPad 的系统「收起键盘」按钮会保留当前字段的草稿和逻辑焦点。窗口尺寸变化后键盘继续保持收起，点进原字段可恢复编辑。

[Android 联系人表单回归](../examples/android/guide.zh-CN.md#模拟器测试) 检查邮件、电话和网址的系统键盘类型，以及 Next／Done 的校验、焦点切换和收起行为。

iOS 的系统字体回退使用 Core Text 绘制简体中文苹方字形。常规字重的回退字形与文本测量、光标定位和选区共用同一份排版数据，应用可以继续用 `font-family` 指定自己的字体。

单行和多行编辑器都支持按词操作。macOS 使用 Option，Windows 和 Linux 使用 Ctrl。配合左右方向键可移动一个 Unicode 词段，再按住 Shift 可扩展选区。配合 Backspace 或 Delete 可删除光标前方或后方的词段，也可删除已有选区。方向键遵循双向文字的视觉顺序，删除使用文本中的逻辑前后顺序。每次删除可以撤销。运行 `bazel run //examples/form:form -- --bidi` 试用混合方向文字。

`TextInput`、`LineEdit`、`TextEdit`、`TextArea`、`SearchField` 和可编辑的 `ComboBox` 支持 `mouse-selection-mode`。默认 `MouseSelectionMode.characters` 按 Unicode 字素拖选，`MouseSelectionMode.words` 让拖动和 Shift+点击按完整 Unicode 词段扩选。两种模式下双击选中词段，三击选中由换行分隔的整段。按住最后一次点击后拖动，可继续按词或按段扩选。单行输入框的三击会选中整行。密码字段按词或按段选择时以整段文字为单位。

`MouseSelectionMode.caret` 让鼠标只负责聚焦和放置光标。键盘、无障碍和程序仍可设置选区。运行 `bazel run //examples/form:form -- --editor-selection`，点击模式按钮切换三种行为。

触摸屏上，长按文本可选中光标处的词，保持手指接触并拖动可扩展选区，松手后打开编辑菜单。单行和多行编辑器的选区端点会显示手柄，松手后仍可重新拖动手柄来调整边界。菜单使用适合触摸的行高，复用编辑器的复制、剪切和粘贴规则。只读控件仍可选择和复制文字。可在 [Pocket Tasks](../examples/ios/README.md) 的备注页体验。

iOS 长按选词或拖完选区手柄后使用 UIKit 编辑菜单。菜单动作沿用 XRack 的选区、只读、密码保护和撤销历史，键盘可保持打开。iOS 跨应用粘贴可由系统弹窗请求授权。允许后，XRack 会在恢复活跃时核对原字段、文字和选区，再完成这次粘贴。拒绝授权会保留原文，应用真正进入后台时会取消尚未完成的粘贴。

iOS 编辑菜单打开时，Escape、无障碍取消或从屏幕起始边缘返回会先关闭菜单，保留文本选区及当前对话框。下一次独立的取消操作会处理下层控件。

iOS 原生编辑菜单使用当前可见的文字选区定位，空选区使用光标。编辑器重新布局后，菜单会跟随当前位置。浮动键盘盖住部分选区时使用仍可见的部分，选区完全不可见时菜单会收起。

iOS 的 VoiceOver「操作」转子为正在编辑的文本控件提供全选、拷贝、剪切、粘贴、撤销和重做。操作随选区和编辑历史更新。只读字段可全选和拷贝，密码字段隐藏拷贝与剪切，输入法组字期间暂停这些操作。[iOS 编辑示例](../examples/ios/README.md)

iOS 上可用 VoiceOver 双击可编辑的单行、多行、搜索或数值输入框，进入 UIKit 编辑。收起键盘后，可以双击当前字段继续输入，草稿和选区会保留。

在 `TextArea` 或 `TextEdit` 中按住鼠标拖出编辑区域时，内容会沿该方向自动滚动并继续扩展选区。离边缘越远，滚动越快。不换行的长行也可向左右拖选。松开鼠标、移回编辑区域或失去焦点时停止滚动。运行 `bazel run //examples/form:form -- --long-text-selection` 可体验字素和词段两种拖选方式。

触摸长按选词后，可保持手指接触并拖到编辑区边缘，让长文本持续滚动并扩展选区。已显示的选区手柄也支持同样的操作。移回编辑区、松手或目标文本被替换时停止滚动。[iOS 选区示例](../examples/ios/README.md)

`TextInput`、`LineEdit`、`SearchField` 和可编辑的 `ComboBox` 也支持横向拖选。单行控件在按住期间逐步移动可见范围。松开后保留显示位置，下次按键编辑或移动光标时恢复光标跟随。在同一个示例中，可以用下方的单行控件试用。

这些编辑器也支持 `overwrite-mode: true;`。选区为空时，键盘输入和 IME 提交按 Unicode 字素覆盖光标后的内容，最多到当前行尾。已经选中的文字仍按正常规则替换。掩码字段按槽位覆盖，固定分隔符保留。剪贴板粘贴沿用插入行为。已提交的覆盖支持撤销和重做。

回调可用 `editor.select-word();` 在已聚焦的编辑器里选择光标处的词段，密码字段选择整段并继续隐藏 `selected-text`。在同一个示例里勾选「覆盖输入」，或按「选择光标处的词」体验。

设置 `persistent-selection: true;` 后，工具栏或另一个输入框取得焦点时，原编辑器仍显示选区并提供 `selected-text` 和选区偏移。用键盘或 `focus()` 返回时可继续编辑该选区。编辑器失去焦点时隐藏光标，保存已提交文本的选区。外部修改文本、关闭属性或移除编辑器会清除保存的选区。默认值是 `false`。运行 `bazel run //examples/form:form -- --persistent-selection`，依次点「选择开头」「记录选区」「回到编辑器」。

编辑器和可选取的 `StyledText` 可分别绑定 `selection-color` 和 `selected-text-color`，类型都是 `color`。前者设置选区背景，后者覆盖选中字形的前景色。可使用带透明度的颜色。省略属性时仍使用主题背景和原有文字前景色。运行 `bazel run //examples/form:form -- --selection-colors`，选中文字后点「切换选区配色」对照单行、多行和富文本效果。

可编辑的文本控件可在回调中调用 `insert-text(offset, text)`、`replace-text(start, end, text)`、`remove-text(start, end)`、`append-text(text)` 和 `clear-text()`。偏移是从 0 开始的 UTF-8 字节数，越界值会收拢到文本范围内，字素内部的偏移会落到该字素开头。替换和删除接受两个方向的边界，包含起点并排除终点。

命令参数在回调运行时求值，随后按调用顺序应用到挂载的编辑器。每条命令都使用执行时的文本，复用当前字段的输入校验和 `edited` 回调。校验通过的改动各记为一笔撤销，并保留当前焦点。运行 `bazel run //examples/form:form -- --text-operations`，可以用工具栏修改正文和日期，再尝试撤销。

单行和多行编辑器可用 `maximum-length` 限制 Unicode 字素簇数，负值表示不限。键盘、粘贴、IME 提交和无障碍替换都校验整次编辑。无效输入会保留原值、选区和撤销记录。应用写入的值保持原样，超长文本可逐步删到限制以内。运行 `bazel run //examples/form:form -- --validation` 体验。

`TextInput`、`LineEdit`、`TextEdit` 和 `TextArea` 可用 `minimum-length` 设置提交时所需的最少字素簇数，默认 0。`submit-when` 可绑定到文本及表单状态，默认 true。只读的 `acceptable-input` 把文本格式、长度和提交条件合成一个布尔值，可直接绑定到提交按钮的 `enabled`。单行编辑器的 Enter 提交使用同一规则，仍可输入未完成的草稿。多行编辑器的 Enter 继续插入换行。运行 `bazel run //examples/form:form -- --submission` 体验。

单行数字输入还可用 `float` 绑定 `minimum-value` 和 `maximum-value`，提交范围包含上下限，省略任一端表示该方向不限。`input-type: decimal;` 下可设 `decimals` 限制小数位数，负值表示不限。越界值和小数位数超限的草稿仍可继续编辑，`acceptable-input` 为 false。运行 `bazel run //examples/form:form -- --numeric-validation`，可以试试输入使用逗号小数点的金额。

`TextInput` 和 `LineEdit` 支持 `input-mask`。例如 `"9999-99-99"` 会把输入或粘贴的 `20261117` 格式化为 `2026-11-17`，分隔符也会写入绑定的 `text`。模式里的 `9` 表示 ASCII 数字，`A` 表示字母字素，`N` 表示字母或数字字素，`H` 表示 ASCII 十六进制字符，`X` 表示任意非控制字素。其他字符是固定文本。在 `.xr` 字符串中用 `\\` 转义掩码字符。

草稿可以只填前几个槽位。全部填完后，`acceptable-input` 还会检查输入类型、长度和 `submit-when`，后者适合表达业务规则。粘贴和 IME 提交会整次校验。程序可以继续直接写入绑定值，只有符合掩码的格式才可提交。空掩码恢复普通编辑。运行 `bazel run //examples/form:form -- --input-mask` 体验日期和设备编号。

Android 示例的 **Open dial → Tags** 可用同一字段测试粘贴格式化、IME 组合与提交、无效输入后的选区恢复，以及软键盘 **Done**。 [Android 控件回归](../examples/android/guide.zh-CN.md#独立控件回归)

需要校验可变格式时，可为 `TextInput`、`LineEdit`、`TextEdit`、`TextArea` 或可编辑的 `ComboBox` 绑定 `input-pattern`。它使用 Rust 正则语法进行全串匹配。以 `"[A-Z]{2}-[0-9]{3}"` 为例，`AB-12` 可以继续输入，`AB-123` 满足正则提交条件。在编辑区输入、粘贴或提交 IME 后，无法补全成匹配值的草稿会保留原值。此规则与长度、掩码和 `submit-when` 一起生效。

空模式关闭正则校验。字面量模式的语法或构建错误会定位到源代码，动态模式更新后立即重新检查 `acceptable-input`。运行 `bazel run //examples/form:form -- --input-pattern`，可切换英文或中文的设备编号格式。

只读的 `input-validity` 将编辑草稿和提交规则合成三个 `InputValidity` 枚举值。 `acceptable` 表示可以提交，`intermediate` 表示可保留的草稿仍有条件待满足，`invalid` 表示当前值违反编辑规则。过短、数字超出提交范围或 `submit-when` 尚未满足属于 `intermediate`。输入类型、最大长度、掩码或正则拒绝当前值时得到 `invalid`。可编辑下拉框切换成不可编辑模式时也会返回 `invalid`。同一示例会用这三个状态显示不同提示。

`TextInput`、`LineEdit`、`TextEdit` 和 `TextArea` 提供 `editing-finished(text, acceptable)`。用户改动文字后，按 Tab 或点击离开仍挂载的输入框会结束编辑。回调收到当前文本和 `acceptable-input` 的判定，可按结果保存或提示补全。单行输入通过 Enter 校验时先触发 `accepted`，再触发本次编辑的 `editing-finished`。之后离开同一个输入框时，只有新改动才会再次触发。撤销到编辑前的值会清除待结束状态，直接改写绑定值也由应用自行处理。多行输入的 Enter 继续插入换行。运行 `bazel run //examples/form:form -- --editing-finish` 对照确认、失焦和载入示例编号。


## 导航

用 `StackLayout` 把普通控件或组件放在同一块区域，用 `current-index` 选择任一子项。索引从零开始，`count` 计算子项及模型行，`active-index` 读取实际生效的索引。空布局和超出范围的索引返回 `-1`。布局用各可见子项的最小和首选尺寸维持容器尺寸，当前页填充内边距内的空间并遵守自己的尺寸约束。只有当前页参与绘制、输入和无障碍。可隐藏选中的子项，也可禁用其输入并继续显示它。

重复的页面使用 `for key in model : StackItem { … }`。也可以声明静态 `StackItem`，用只读 `active` 读取它是否被选中。用 `current-value` 和各页的 `value` 按业务键选择，插入或重排后会更新索引并保留匹配行的局部状态。`current-value` 和索引绑定二选一。模型页的内容按需生成，未加载页可在 `StackItem` 上声明尺寸提示。在重复行中使用嵌套的 `StackLayout` 时，需将布局声明在行组件内。运行 `bazel run //examples/navigation:navigation -- --stack-layout` 查看普通组件切页，或传入 `--model-stack-layout` 试用共享模型和重排。

焦点位于某一页内部时，切换到另一页会恢复目标页上次聚焦的控件，首次进入时会选中第一个可聚焦控件。模型页按行身份记住焦点，重排后仍能回到同一行的控件。用布局外的按钮切页时，焦点留在按钮上。示例中按 F6 可在页内焦点保持的情况下切页，模型示例还可按 F7 移动草稿行。

`StackView` 的直接子元素为带 ID 的静态 `StackPage`。例如 `home := StackPage { ... }` 的路由是 `"home"`。`initial-page` 设定初始路由，默认使用首个页面。事件处理器可调用 `navigation.push("details")`、`pop()`、`replace("summary")`、`pop-to("home")` 或 `reset("home")`。导航经 `xr.navigate` 校验，成功时触发 `changed(page, depth)`。同一路由在栈中占一个位置，根页可用 `reset` 更换。Rust 可通过 `navigate_stack(id, action)` 和 `stack_snapshot(id)` 操作和读取导航栈。

`navigation.current-page`、`navigation.depth` 和 `navigation.can-go-back` 是可在绑定及纯回调中读取的实时状态。读取经 `xr.stack_read` 保留在 MLIR 中，源码语义检查会拒绝 `initial-page` 经属性或回调形成的初始化环。一次导航前后的读取各自获取当时的栈状态。

`StackPage.active` 表示页面是否位于栈顶，`stack-index` 返回页面在栈中的零基索引，离栈时返回 `-1`。离开栈顶或移除栈中页面前，`leave-requested(destination, removing)` 可返回 `false` 取消整个导航，并可在处理器里显示确认对话框。栈顶先检查，再按栈顶到栈底的顺序检查其他将被移除的页面。也可声明 `callback can-leave-preview <-> preview.leave-requested;`，由 Rust 的 `on_can_leave_preview` 提供守卫。

导航提交后依次触发旧栈顶的 `deactivated()`、各离栈页面的 `removed()`、新栈顶的 `activated()`，最后通知 `StackView.changed(page, depth)`。这些处理器读取到已提交的栈状态。初始路由通过 `active` 和 `stack-index` 可读，生命周期事件在导航提交时触发。运行 `bazel run //examples/navigation:navigation -- --stack-guard` 体验带未保存草稿的页面。

`navigation.reset-to(["home", "details", "preview"])` 用完整路径恢复导航栈，`push-pages([...])` 则把一段路径追加到现有栈。路径可以来自 `[string]` 属性。整段路径都有效且路由唯一时才提交一次并触发一次 `changed`，当前只求值最终的栈顶页面。

只生成栈顶页面的场景，已声明页面的组件状态在返回时可继续使用。焦点位于导航栈内时，切页会记住原页面的焦点。Alt+左方向键或系统返回键可返回上一层。返回请求携带场景中的栈版本，提交时会核对实时版本。运行 `bazel run //examples/navigation:navigation -- --stack` 体验。

iOS 将 `StackView` 的当前页提供给 UIKit。VoiceOver 的返回动作先处理菜单、选项和弹层，再根据焦点确定应返回的栈。焦点在栈外时，只有一个可返回的可见栈时才执行。弹层禁用 Escape 时，返回停在该弹层。页面返回沿用 `leave-requested` 守卫。

iOS 也支持从屏幕起始边缘向内滑动，松手后执行同一套返回流程。RTL 布局从右边缘开始。短滑、取消或连续操作改变了原返回目标时会保留当前页。配置为从同一边缘打开的 `Drawer` 可以继续使用自己的拖动手势。

在 `StackView` 设置 `transition-duration: 220;` 可启用 220 毫秒的横向切页过渡。返回到当前路径上的祖先页面时从左侧进入，其他切页从右侧进入。离场页沿用已布局的绘制内容，栈顶状态和键盘焦点立即切换。过渡期间暂停该区域的鼠标与触摸操作，连续导航会从正在显示的页面片段开始下一次过渡。默认立即切页，时长为零或负数时也是如此。过渡期间视口几何变化会直接显示当前页。

## 按需加载组件

`Loader` 在运行时挂载一个已声明或已导入的组件，Rust AOT 和解释器使用相同的语义。

```xr
Loader {
    active <- root.show-panel;
    source <- root.panel;
    asynchronous <- true;
    loaded => { self.focus(); }
    details := Details { query <- root.query; }
    summary := Summary { }
}
```

`active` 是 `bool`，默认 `true`。`source` 是 `string`，例如 `"details"`，对应候选声明前的名称。省略 `source` 时选择首个候选，空字符串或未知名称会卸载当前组件。指定 `source` 或声明多个候选时，每个候选都需要名称。候选名称用于选择，父组件可通过候选声明上的属性绑定与回调交换数据。

可绑定的只读字符串 `status` 有四种值。`"null"` 表示未启用、来源为空或没有默认候选。`"error"` 表示非空来源找不到候选。`"loading"` 表示候选正在等待或分批构造。`"ready"` 在同步模式表示候选已解析，在延迟模式表示实例已创建。挂载完成后可通过 `loaded()` 请求焦点。

`asynchronous` 默认为 `false`。设为 `true` 时，桌面和预览先呈现 Loader 的空内容，从下一帧开始在 UI 线程分批创建子组件。每个 Loader 在构造任务之间检查时间预算和任务数量。整个候选构造完成后才挂载。正在执行的单个构造任务会运行到结束。

等待期间切换来源或关闭 Loader 会取消旧请求并释放已创建的部分实例。将 `asynchronous` 设为 `false`，会在下一次场景更新中完成当前候选的剩余构造。

候选首次挂载时创建实例。关闭或切换后，原实例会在场景更新时卸载，再挂载会重新初始化其局部属性。需要保留的数据可放在父组件。切换时用普通的属性绑定更新候选的输入。

`Loader.scene-model` 是只读的 `scenemodel3d`。已挂载组件可声明 `out property <scenemodel3d> scene`，将可复用的 3D 子树暴露给宿主。使用 `Scene3D.mount(loader.scene-model, "room", position)` 放置子树，或用 `Scene3D.attach` 挂到现有场景节点下。这个属性跟随候选的公开 `scene`，也支持通过 `source-url` 加载的组件。等待、卸载、切换来源或组件没有公开的同类型属性时，它返回空场景。把同一个挂载结果传给视口和拾取查询可保持一致。 [3D 子场景加载示例](../examples/puzzle3d/loader_subscene.xr)

Android 导航示例的 **Open tools** 演示在手指仍按住时替换候选。松手不会点击占据相同位置的新实例，父组件保留已提交的数据。设备回归目标为 `//examples/android:loader_ui_test`。[Android 示例](../examples/android/guide.zh-CN.md#动态加载回归)

`Loader` 在每个轴上分别采用显式尺寸或内容的自然尺寸。挂载后，子组件占用 Loader 的内容区域，`padding` 留在内容区域之外。`loaded()` 在新实例进入场景后触发一次。`self.focus()` 会把焦点交给当前内容中第一个可聚焦项。卸载后，该实例的焦点和指向旧实例的输入事件随之失效。

iOS 将已挂载的 `Loader` 作为 UIKit 无障碍容器。切换来源会更新容器里的元素，辅助技术可激活当前实例中的控件。[iOS 动态导航示例](../examples/ios/guide.zh-CN.md#动态加载与页面返回)

Rust AOT 可以通过 `ui.loader_item::<Details>("area")` 取得已挂载候选的类型化句柄。解释器的 `Instance::loader_item("area")` 返回解释器实例的句柄。`upgrade()` 在原挂载仍有效时返回实例，卸载后返回 `None`。外部组件的句柄使用 `xrack::interpreter::Instance` 类型。

外部来源使用 `source-url`。它接受本地 `.xr` 或 `.mlir` 路径、`file://` URL 和 HTTP(S) URL。来源文件必须导出一个可嵌入的组件。文件有多个导出时，用 `#ComponentName` 选择组件。

```xr
panel := Loader {
    source-url <- root.page-url;
    loaded => { self.focus(); }
}
```

外部来源在后台读取、解析与优化，本地依赖和静态资源也在后台准备。UI 线程接收已准备的 MLIR 与资源，再按帧预算创建组件。`status` 从 `"loading"` 转为 `"ready"` 或 `"error"`。切换来源或关闭 Loader 时丢弃过期结果，并释放尚未发布的组件。本地文件可使用相对导入，HTTP(S) 来源使用独立文件，下载需要 `curl`。Rust AOT 程序用 `xrack/interpreter` 启用外部来源支持。`xrack::run` 和 `xrack::run_desktop` 会安装解释器加载器，自定义宿主可调用 `xrack::interpreter::install_external_loader()`。

## 动态组件容器

`DynamicContainer` 是垂直布局容器。普通回调可在其中创建多份编译时已知的组件。组件输入按原类型检查，创建返回该组件的句柄类型，例如 `DetailsHandle`。默认初始化的句柄为空。Rust AOT 和解释器使用相同的容器生命周期。

```xr
component Details inherits VerticalLayout {
    in-out property <string> title: "";
    Text { text <- root.title; }
}

export component App inherits Window {
    private property <DetailsHandle> detail;
    callback show-details();
    show-details => {
        root.detail = panels.mount(Details { title: "详情" });
    }

    VerticalLayout {
        panels := DynamicContainer {}
        open-button := Button {
            text <- "打开详情";
            clicked => { root.show-details(); }
        }
    }
}
```

`mount` 立即构造实例并返回句柄，子组件在下一次场景更新时参加布局。`mount-async` 返回等待中的句柄，构造任务分帧执行。`mounted()` 在子实例进入场景后触发。可用 `status(handle)` 区分 `"null"`、`"loading"`、`"ready"` 和 `"error"`，也可用 `is-mounted(handle)` 判断实例是否可访问。

`get(handle, "property", fallback)` 读取公开属性。句柄无法访问时返回指定默认值。`set(handle, "property", value)` 写入 `in` 或 `in-out` 属性。`call(handle, "callback", args...)` 调用无返回值的回调。有返回值的回调在参数前再传一个同类型的默认值。`move(handle, index)` 使用从零开始的索引并保留实例状态。`remove(handle)` 卸载或取消实例，使原句柄失效。

Android 导航示例的 **Open cards** 演示同步与延迟创建、移动时保留卡片状态与焦点，以及长按移除后的触摸和句柄失效。设备回归目标为 `//examples/android:dynamic_cards_ui_test`。[Android 示例](../examples/android/guide.zh-CN.md#动态卡片回归)

`mount-url(source)` 通过解释器加载外部文件或 URL，返回 `ExternalComponentHandle`。它支持查询状态、移动和移除，外部 URI 与 `Loader.source-url` 使用相同的加载入口。

## 表单与选择控件

`Slider` 的 `value` 可双向绑定到 `float` 属性。鼠标拖动连续更新数值，方向键按 `step` 调整，Home 和 End 移到端点。`changed(value)` 只在交互写入新值时调用，`released(value)` 在鼠标或调节键松开后调用。`orientation: vertical;` 将最小值放在下方。`Switch` 支持 `checked` 双向绑定与 `toggled()`。`ProgressIndicator` 接收 `0..1` 或百分比进度，`indeterminate: true;` 显示运动指示条。

绑定、自定义手柄和回调可以直接读取 `Slider.value`、`Dial.value`、`SpinBox.value`、`DoubleSpinBox.value`，以及 `RangeSlider.lower-value` 和 `upper-value`。这些属性读取已提交的值。`Slider` 和 `RangeSlider` 使用 `live: false;` 时，拖动中的手柄位置先预览，松手后提交数值。绑定到表格或树模型字段的编辑器也可以用 `self.value` 读取当前行的值。

`Slider.position`、`Dial.position` 与 `RangeSlider.lower-position`、`upper-position` 提供 0 到 1 的归一化位置。滑块使用 `live: false;` 时，位置跟随拖动预览，取消拖动后回到已提交值。手柄可用 `visual-position` 或 `lower-visual-position`、`upper-visual-position` 获取屏幕方向的位置，横向 RTL 从右到左，竖向从上到下。重复的编辑器可在各自的组件内读取位置。

鼠标或触摸可以从 `Switch` 和 `SwitchDelegate` 的指示器开始横向拖动。默认滑块跟随指针，松手时越过中点才提交新值，并触发一次 `toggled()`。纵向触摸仍可滚动外层视口，取消手势会恢复当前值。RTL 下向左拖动打开。运行 `bazel run //examples/controls -- --rtl-feedback` 比较两个方向。

iOS 开启「开启／关闭标签」后，`Switch` 和 `SwitchDelegate` 的默认轨道用竖线表示开、圆环表示关。标记跟随控件方向镜像，禁用时也会显示。自定义 `ToggleIndicator` 可用当前的 `checked` 值绘制自己的状态标记。

`Spinner` 使用圆形轨道显示同样的 `progress` 和 `indeterminate` 状态。`BusyIndicator` 在 `running: true;` 时显示旋转的弧线，停止时隐藏并保留布局占位。三种指示器都支持 `color`、`track-color` 和 `animated: false;`，关闭动画会保留可见状态和无障碍进度。圆形指示器还支持 `stroke-width`。

运行 `bazel run //examples/controls:controls -- --indicators` 比较三种指示器，或运行 `bazel run //examples/async_demo:async_demo` 查看与后台任务绑定的加载状态。离屏验证可用 `Renderer::snapshot_at` 指定指示器的采样时间。

`ProgressIndicator` 可分别声明一个 `ProgressTrack` 和一个 `ProgressFill`。轨道铺满控件，填充随进度伸缩并在 RTL 下从右侧开始。不定进度时，自定义填充会在轨道内移动。用父控件设置进度和尺寸，部件可以包含文字、图形或图片。辅助技术从进度条本身读取当前进度。运行 `bazel run //examples/controls -- --custom-progress` 查看示例。

`ProgressIndicator` 可以用 `minimum`、`maximum` 和 `progress` 直接接收业务单位。默认范围是 0 到 1，也可在该范围使用百分比。超出范围的值会截断到端点，空区间的进度为 0。只读的 `position` 返回 0 到 1 的比例，`visual-position` 在 RTL 下返回镜像位置。无障碍数值按配置的范围报告。iOS 的 UIKit 读值使用系统区域格式的完成百分比，进度未知时保留控件名称。

`CheckBox` 支持布尔 `checked`，也可使用类型化的 `check-state`。三种状态是 `CheckState.unchecked`、`CheckState.partially-checked` 和 `CheckState.checked`。设置 `tristate: true;` 后，用户交互会循环三种状态。默认交互会把部分选中切到已选中。三态模式选择 `check-state` 或 `tristate`，布尔模式使用 `checked`。

自定义指示器和绑定可以直接读取 `CheckBox.checked`、`CheckBox.check-state` 或 `Switch.checked`。三态复选框只有完全选中时 `checked` 才为真，部分选中可通过 `check-state` 区分。`CheckDelegate` 和 `SwitchDelegate` 也能从当前行读取状态，回调可以观察模型字段写入后的值。

`check-state <- expression;` 建立单向绑定，交互通过 `check-state-changed(state)` 报告请求的状态，适合汇总子项选择。`check-state <-> root.state;` 直接写入可写属性，也可绑定表格或树行的 `CheckState` 字段。运行 `bazel run //examples/controls:controls -- --check-state` 体验全选和独立三态循环。

`RangeSlider` 使用 `lower-value` 和 `upper-value` 选择一个区间，两端可分别双向绑定到不同的 `float` 属性。Tab 在两个手柄之间移动焦点，方向键按 `step` 调整，Home 和 End 移到当前手柄可达的边界。点击轨道移动最近的手柄。手柄相遇时，向较小值拖动下限，向较大值拖动上限。触摸重合手柄时，沿滑轨移动至少 8 个逻辑像素才选定端点，以免轻微抖动改变拖动方向。横向和纵向都使用 `changed(lower, upper)` 和 `released(lower, upper)` 报告有效区间。外部写入交叉值时，显示的下限收拢到上限，下一次有效交互会写回有序区间。运行 `bazel run //examples/controls:controls` 体验。

横向默认手柄和自定义手柄都继承 `layout-direction`。在 `right-to-left` 下，最小值在右侧，拖向左侧或按左方向键增加数值。纵向仍从底部向顶部递增，区间的下限和上限各自保有焦点和无障碍数值。运行 `bazel run //examples/controls -- --rtl-sliders` 切换方向并体验。

`Slider` 和 `RangeSlider` 支持 `snap-mode`。用 `ScrollSnapMode.always` 在拖动时吸附到以最小值为起点的步进刻度，或用 `on-release` 在松手时吸附。最大值也可作为终点。设置 `live: false;` 后，鼠标和触摸拖动先预览手柄位置，松手后提交，数值变化时触发 `changed`，随后触发 `released`。Escape 可取消待提交的预览，键盘和辅助技术可以直接调整数值。运行 `bazel run //examples/controls:controls -- --slider-snap` 体验。

Android 可构建 `//examples/android:controls_app` 体验触摸拖动、吸附、禁用输入和弹层交互。**Open dial → Range** 演示重合手柄的触摸选定、RTL 拖动和前后台切换后的预览取消。设备回归与同一份界面的 AOT／解释器对照命令见 [Android 控件回归](../examples/android/guide.zh-CN.md#独立控件回归)。

`Slider`、`RangeSlider`、`Dial`、`SpinBox` 和 `DoubleSpinBox` 可设置 `wheel-enabled: true`。滚轮向上或向右增加数值，`RangeSlider` 调整靠近指针的手柄。滚轮按系统报告的行增量计步，触控板每 28 个逻辑像素累计为一步。一次输入的多步合并提交，数值变化时触发 `changed` 或 `edited`。上层 `WheelHandler` 仍可先消费输入。非循环控件到达边界后，同方向的后续滚轮会交回外层视口。带修饰键的滚轮沿用原路由。运行 `bazel run //examples/controls:controls -- --wheel` 可试用。

iPadOS 的鼠标滚轮与触控板滚动会将本次手势的修饰键传给 `WheelHandler`。Command 对应 `event.modifiers.primary`。控件可以消费组合滚动，后续普通滚动仍交给外层视口处理。[iPad 指针示例](../examples/ios/guide.zh-CN.md#ipad-鼠标与触控板)

`Pane` 提供主题背景，`ControlFrame` 另有一像素的主题边框。两者默认内边距为 12 个逻辑像素，可分别设置四边。子元素的坐标相对于内边距内的内容区，也可以放入布局容器。未指定外部尺寸时会测量可见内容，`content-width/height` 可覆盖隐式内容尺寸。`available-width/height` 是布局完成后发布的只读内容区尺寸，子元素可用百分比尺寸填满内容区。空白区域拦截点击，`enabled: false` 会禁用其中的交互，`clip: true` 会按圆角裁剪子元素。运行 `bazel run //examples/controls:controls -- --panes` 可试用。

`Dial` 的 `value` 同样可双向绑定。输入模式使用 `DialInputMode`，可取 `circular`、`horizontal` 或 `vertical`。圆形模式按角度定位，直线模式按水平或垂直位移相对调节。方向键按 `step` 调节，Home 和 End 移到端点。默认使用 280 度限位圆弧，`wrap: true;` 使用整圈并允许跨过端点。可用 `start-angle` 和 `end-angle` 自定义以十二点方向为零、顺时针递增的角度。事件 `changed(value)` 和 `released(value)` 与 `Slider` 相同。

[Android 控件回归](../examples/android/guide.zh-CN.md#独立控件回归) 的 **Open dial** 面板可用触摸验证三种模式、拖出旋钮后的输入捕获和前后台切换。

`SpinBox` 的 `value` 是可双向绑定的整数。它支持 `minimum`、`maximum`、`step-size`、`wrap` 和 `read-only`。方向键、步进按钮和无障碍步进以当前有效草稿为起点，只提交步进后的结果。没有有效草稿时以已提交值为起点。直接输入的数字在 Enter 或移开焦点时提交，Escape 丢弃草稿。交互改值触发 `edited(int)`。`DoubleSpinBox` 沿用相同规则，按配置的小数精度和分隔符解析草稿。

`DoubleSpinBox` 使用相同的交互，`value` 和步进范围使用 `float`，改值触发 `edited(float)`。`decimals` 指定 0–15 位小数，默认 2 位，步进与提交都按此精度舍入。`decimal-separator` 可设为 `"."` 或 `","`，显示和输入使用同一分隔符。编辑期间外部更新数值会使旧草稿失效。在表格和树视图里可双向绑定可写记录的浮点字段，提交时保留同一行其他字段的更新。运行 `bazel run //examples/controls:controls -- --decimal-spin` 体验。

iOS 会按数值类型显示整数、小数或可输入负号的系统键盘。键盘上方的 **Done** 提交草稿并收起键盘，切换到另一控件也会提交。键盘收起时，点步进箭头可以直接调整数值。系统键盘的英文点号或逗号会转换成 `DoubleSpinBox` 配置的分隔符。校验、范围限制和舍入沿用控件本身的规则。可在 [Pocket Tasks](../examples/ios/README.md) 的 **Readings** 页面体验。

`Tumbler` 用 `model: [string]` 显示标签，或用 `count` 生成从 0 开始的数字。选中项居中，`current-index` 可双向绑定，用户提交时触发 `changed(index)`。`visible-item-count` 取 1–15 之间的奇数，默认 5。默认在模型项多于可见项时循环，也可显式设置 `wrap`。

鼠标或触摸拖动时预览。慢速松手直接吸附，快速甩动会先按惯性滚动，再在目标行居中时提交一次。惯性期间保留已提交的值，循环模型可以跨过首尾，非循环模型在边界内吸附。再次按住、用键盘或滚轮调整、控件被禁用、模型重排或替换都会取消待提交的惯性选择。

`flick-deceleration` 用逻辑像素每平方秒表示减速度，默认 `2400`，设为 `0` 可关闭惯性。只读的 `dragging`、`flicking` 和 `moving` 可用于绑定样式。滚轮按项移动，触控板像素滚动累积到一行后提交。方向键、Home、End 和 Page Up / Page Down 支持键盘选择。运行 `bazel run //examples/controls:controls -- --tumbler` 体验小时和分钟选择。

[Android 控件示例](../examples/android/guide.zh-CN.md#独立控件回归) 的 **Open wheels** 面板展示触摸滚轮和曲线卡片选择。设备回归覆盖首尾循环、卡片镜像、禁用状态和应用进入后台时取消未提交的拖动。

iOS 开启「减弱动态效果」时，`Tumbler`、`PathView` 和时间选择器的滚轮仍跟随手指。松手时就近选中当前行，跳过惯性滑动。滑动期间开启设置时，滚轮在下一帧选中当前显示位置对应的行。时间弹层里的选项仍是草稿。滚轮减速时，Tab 可以移动焦点，滚轮继续滑动。点确认按钮或在其上按 Return／空格，会先让可见行落位，再校验草稿并写入绑定。取消则丢弃草稿。

记录模型可以用 `text-role` 指定显示标签，用 `value-role` 指定业务值。两项都是常量字段路径。标签字段必须为 `string`，业务字段可以是 `string`、`int`、`float`、`bool`、`Date` 或 `Time`。省略 `text-role` 时使用 `text` 字段，省略 `value-role` 时使用标签字段。

```xr
zone-wheel := Tumbler {
    model: root.zones;
    text-role: "label";
    value-role: "offset";
    current-value <-> root.offset;
    value-selected(offset) => { root.last-offset = offset; }
}
```

记录模型上的 `count`、`current-index` 和 `current-text` 反映滚轮显示。可以绑定 `current-index` 或 `current-value` 中的一项。按值绑定时，重排后仍选择匹配值的第一行。找不到保存的值时先显示首行，直到用户提交选择才写回业务值。空模型的索引为 `-1`，标签为空。提交先更新绑定，再依次触发 `changed(index)` 和有类型的 `value-selected(value)`。运行 `bazel run //examples/controls:controls -- --record-tumbler` 体验重排和按值选择。

在 `Tumbler` 内声明一个匿名 `TumblerOption`，可为每一行定制外观。模板可读取 `option-text`、零基 `option-index`、`option-enabled`、`option-selected` 和 `option-displacement`。`option-selected` 表示已提交的选择。`option-displacement` 是行中心与滚轮中心之间的距离，以一行的高度为单位，向下为正，拖动时连续变化。

`option-data` 保留原始数据类型。数字滚轮的是 `int`，字符串模型的是 `string`，记录模型可直接访问字段。布局只为与视口相交的行实例化并裁剪模板，滚轮统一处理鼠标、触摸、键盘和无障碍。时区示例用记录字段显示缩写，并用位移控制透明度。

### PathView

`PathView` 沿 SVG 路径按弧长排列选项，适合卡片轮播和曲线选择器。用 `path` 写单一连续路径的 SVG 指令，坐标以控件内的 `0…1` 为基准，四边留出半个卡片的空间。默认路径为横向直线。用 `item-width` 和 `item-height` 设置卡片尺寸，默认分别为 `96px` 和 `72px`。路径可动态切换。无效或零长度路径上没有可选择的卡片。

```xr
PathView {
    model: root.entries;
    text-role: "title";
    value-role: "id";
    current-value <-> root.selected;
    path: "M 0 0.86 Q 0.5 -0.46 1 0.86";
    item-width: 118px;
    item-height: 96px;
    PathViewOption {
        background: option-data.tint;
        opacity: 1 - Math.abs(option-progress - 0.5);
        Text { text: option-text; }
    }
}
```

选择项吸附到路径长度的中点，`option-progress` 是该卡片从路径起点算起的弧长占比。`PathViewOption` 也可读取原始模型数据、标签、索引、选中状态和位移。数字、字符串与记录模型沿用滚轮的选择语义。拖动方向由 `orientation` 指定，默认横向。视图支持惯性、鼠标点击、方向键和原生无障碍选择。RTL 会镜像路径与横向导航。iOS 将 `PathView` 公开为一个可调节元素，读出当前卡片标签，增减沿模型顺序选择上一项或下一项。可以用 `accessible-name` 指定控件名称。运行 `bazel run //examples/navigation:navigation -- --path-view` 体验曲线、直线和 RTL 切换。

`Button`、`ToolButton` 和 `RoundButton` 的只读属性 `pressed` 可绑定到内容或样式。鼠标和触摸按住按钮、或聚焦后按住激活键时返回真。移出、滚动接管或松开会清除状态。正常松手产生的 `clicked()` 可以读取到已经更新的松开状态，连发回调可以读取到仍按住的状态。运行 `bazel run //examples/controls:controls -- --button-pressed` 查看实时提示。

`Button`、`ToolButton` 和 `RoundButton` 可用 `auto-repeat: true;` 在鼠标、触摸或键盘按住时重复触发 `clicked()` 或关联的 `Action`。用 `auto-repeat-delay` 和 `auto-repeat-interval` 设置首次等待时间和间隔，默认 300 和 100 毫秒。间隔为零或负值时，按下和松开沿用普通点击。

普通按钮可以声明 `double-clicked()`。同一输入来源在同一个按钮上完成两次短按，松开位置相隔不超过 6 个逻辑像素、时间差不超过 450 毫秒时，两次点击先各自提交，再触发双击回调。关联的 `Action` 仍按每次点击执行。长按、连发、滚动接管和失焦会中断配对。第二次点击若禁用了按钮或换了底下的记录行，双击回调会取消。运行 `bazel run //examples/controls:controls -- --button-double-click` 比较两个计数。

短按仍在松开时触发一次。首次重复发生后，松开会结束重复。移出按钮、失焦、禁用、改变计时配置或触摸手势被滚动接管时，当前重复会取消。事件循环繁忙时跳过错过的触发。辅助技术的点击仍执行一次操作。运行 `bazel run //examples/controls:controls -- --repeat-buttons` 比较短按、连发和按钮到达上限后停止。

普通按钮也可声明 `press-and-hold()`。鼠标、触摸或聚焦后按住空格或 Enter 达到 `press-and-hold-interval` 时触发一次，默认 800 毫秒，非正值关闭长按。移动超过 6 个逻辑像素、移出、失焦或滚动接管会取消等待。长按触发后，松开结束这次手势。开启 `auto-repeat` 时由连发接管。关联 `Action` 的按钮可在短按时执行命令，在长按时执行独立回调。运行 `bazel run //examples/controls:controls -- --button-hold`，短按「增加」后长按同一按钮可以把数值归零。

普通按钮可声明 `pressed()`、`released()` 和 `canceled()`。三种输入共用这个顺序。按下和释放事件中的 `pressed` 属性已经更新，正常点击在 `released()` 之后处理。在外面松手、失焦或滚动接管时发出 `canceled()`。长按和连发期间，按下与释放事件仍各对应一次真实手势。运行 `bazel run //examples/controls:controls -- --button-lifecycle` 查看顺序。

[Android 按压示例](../examples/android/guide.zh-CN.md#独立控件回归) 演示触摸短按、单次长按、连发到上限，以及触点移动或切到后台后的取消事件。

可在有副作用的回调中调用当前组件中可静态寻址的 `Button`、`ToolButton` 或 `RoundButton` 的 `click()`。程序化点击同步发出 `pressed()` 和 `released()`，再走普通激活路径，包括勾选、互斥组和共享 `Action`。按下回调禁用按钮时发出 `canceled()`，释放回调禁用按钮时跳过激活。同一按钮的递归点击会被忽略。运行 `bazel run //examples/controls:controls -- --programmatic-click`，点击触发按钮或按 F4 查看顺序。

`animate-click()` 会立即进入按下态，并由窗口在 100 毫秒后释放和激活。释放前再次调用会重启计时。等待期间禁用按钮会取消激活，卸载后清除按下态。上述示例也可按 F5 体验动画。

[Android 点击路径示例](../examples/android/guide.zh-CN.md#独立控件回归) 验证触摸双击与共享命令的顺序，以及程序化点击、动画重启和禁用取消。

`toggle()` 同步修改按钮、共享 `Action` 或互斥组拥有的状态。它可以修改禁用或隐藏按钮的状态，仅更新绑定和外观。互斥组在选中该项和清空选择之间切换。使用 `current-value` 的 `ButtonGroup` 以空字符串表示无选中项，选项使用非空的业务值。运行 `bazel run //examples/controls:controls -- --programmatic-toggle` 后按 F6 体验。

重复按钮可在行内回调中调用 `self.toggle()`。它同步写入当前行的按钮状态或双向绑定的属性。同一个回调随即读取 `self.checked` 就能获得新值。运行 `bazel run //examples/controls:controls -- --checkable-buttons`，在下方的手动切换区体验逐行切换和共享绑定。

`DelayButton` 在鼠标、触摸或键盘持续按住达到 `delay` 毫秒后设置 `checked`，并触发一次 `activated()`。默认延时 3000 毫秒。进度颜色可用 `progress-color` 设置，`checked` 可双向绑定。松手、移出、失焦或禁用会取消仍在等待的确认。已确认的按钮再次点击时复位。

通过辅助技术操作时，第一次激活开始等待，提示就绪后第二次激活提交。提前再次激活或按 Escape 会取消。运行 `bazel run //examples/controls:controls -- --delay` 体验。

[Android 延时确认示例](../examples/android/guide.zh-CN.md#独立控件回归) 验证滚动区域里的按压进度、提前松手、禁用和确认后复位。

`Button`、`ToolButton` 和 `RoundButton` 可以用 `checkable: true;` 保留选中状态。`checked` 默认为 false，可用 `checked <-> root.pinned;` 双向绑定。用户激活时先写入选中值，再发出 `toggled()` 和 `clicked()`。程序修改绑定值时只更新选中态和无障碍状态。未关联外部绑定的重复项各自保留状态，移动模型行时选中态跟随原行。绑定了 `Action` 的按钮继续使用命令的选中值。运行 `bazel run //examples/controls:controls -- --checkable-buttons`。

可以在表达式中读取具名按钮的 `button.checked`，例如让 `ButtonContent` 中的文字跟随选中态。读取会跟踪实际持有状态的按钮、`Action` 或组，可在回调切换状态后立即使用。命令式修改使用 `toggle()`，或写入 `checked <->` 所绑定的属性。重复按钮在自身绑定和回调中用 `self.checked` 读当前行，在自定义内容中可直接读 `checked`。重排时选中状态和内容一起跟随原行。给按值选择的组提供显式的 `value`，可以让文字随选中态变化，同时保留稳定的选择值。

`ComboBox` 从 `[string]` 模型选择一项，可绑定 `current-index` 或 `current-value`，用户选择时触发 `selected(string)`。按值绑定取首个匹配项。弹层在窗口顶层绘制，只绘制当前可见行，支持滚轮、方向键、Home、End、PageUp、PageDown、Enter 与 Escape。点击弹层之外会关闭弹层并消费本次点击。

表达式可直接读取 `choice.count`、`choice.current-index`、`choice.current-text` 和 `choice.current-value`。`count` 包含禁用项。没有匹配项时，索引为 `-1`，选中标签为空。按值绑定保留提交的业务值，即使模型暂时没有匹配项。按索引选择时，读出的业务值来自该行，无选中项时使用字段类型的默认值。重复列表内可在各自的组件中读取下拉框状态。

记录模型可用 `text-role` 指定显示字段，用 `value-role` 指定业务值字段。角色由编译器校验，`current-value` 和 `value-selected` 采用该字段的类型，支持字符串、整数、浮点数、布尔值、`Date` 和 `Time`。`selected(string)` 返回显示标签。按值选择会在模型重排后查找相同业务值，弹层高亮随行标识移动。可编辑的记录下拉框按显示标签匹配，提交未匹配的自由文本时可在 `accepted(string)` 中处理。运行 `bazel run //examples/selection:selection -- --record-combo` 体验。

记录下拉框可以用 `enabled-role: "access.available";` 指定布尔字段。禁用项仍显示并向辅助技术标记为不可用，鼠标、键盘和补全也无法提交该项。提交时会重新核对当前模型。程序可保留指向禁用项的当前值。非编辑下拉框支持按前缀定位，短时间连续输入会合成前缀，重复按同一个字符会在匹配项之间循环。弹层关闭时直接选中，打开时只移动高亮，按 Enter 才提交。

给 `ComboBox` 添加一个匿名的 `ComboOption` 子项，可以为字符串模型和记录模型定制下拉选项的外观。模板使用只读的 `option-text`、`option-index`（从 0 开始）、`option-enabled`、`option-selected` 和 `option-highlighted`。每个可见选项都使用自身的数据和状态绘制，鼠标、键盘和辅助技术仍通过下拉框提交原选项。重复列表中的下拉框可把模板放在各自的组件内。运行 `bazel run //examples/selection -- --record-combo` 查看示例。

模板里的 `option-data` 保留模型行的类型。字符串模型可直接显示它，记录模型可读取 `option-data.notes` 或 `option-data.access.available` 等字段。字段由编译器校验。修改一项的说明或图标会更新正在显示该项数据的弹层。

`ComboContent` 是 `ComboBox` 的单个直接子项，用来替换不可编辑时的选中标签。可以用 `choice.current-text` 和 `choice.current-value` 组合文字、编号和图标。内容布局在文字区域内，并和下拉箭头一起适应 RTL。设为不可见会恢复默认标签。切换到编辑模式会暂停求值自定义内容，输入区由自带的编辑器接管。点击、键盘和无障碍仍使用 `ComboBox` 的语义。

在 `ComboBox` 内声明一个 `ComboPopup`，可绑定 `width`、`max-height`、`row-height`、`padding`、`background`、`border-color`、`border-width` 和 `border-radius`。`max-height` 包含内边距，弹层根据窗口剩余空间向上或向下展开。`width` 的百分比相对于控件宽度，`max-height` 的百分比相对于窗口高度。默认行高是 28px，默认最多显示八行，默认宽度取控件宽度与 96px 中较大者。设置 `scroll-indicator: true` 后，内容溢出时会在逻辑末端显示滚动位置，滚轮和键盘仍用于浏览选项。运行 `bazel run //examples/selection -- --popup-style` 体验。

iOS 和 iPadOS 的 `ComboBox` 下拉项及 `SearchField` 建议会随系统文字大小调整字号和行高。`row-height` 是常规字号下的基准，显式弹层宽度和最大高度仍约束布局。弹层避开系统安全区、停靠键盘和浮动键盘。键盘移开后，仍打开的弹层会恢复位置。选项过多时可在弹层里滑动或用 VoiceOver 翻页。点击下拉选项会更新选值，点击搜索建议会填入输入框，随后可用搜索按钮或键盘搜索键提交。

iOS 的 VoiceOver 可从可见选项发起翻页，UIKit 会收到可见的选项范围和总数。`ComboBox` 整页禁用时仍可浏览和继续翻页。只有激活可用选项才会改变已选值。[iOS 翻页示例](../examples/ios/README.md)

回调中可调用 `choice.open-popup()` 或 `choice.close-popup()`。窗口处理请求时会检查控件的可见性、启用状态和当前模态范围。打开后可绑定只读的 `popup-open` 和 `highlighted-index`，下标从 0 开始，弹层关闭或没有高亮项时为 `-1`。高亮随键盘、鼠标或滚动更新，确认选项时才提交选择。运行 `bazel run //examples/selection -- --popup-control` 查看示例。

`editable: true;` 让 `ComboBox` 的文字区域支持输入、IME、剪贴板和撤销。草稿可用 `edit-text <-> root.draft;` 双向绑定，修改时触发 `edited(string)`。点击箭头或按 F4 可打开列表，列表优先定位到与草稿精确匹配或具有相同前缀的项。关闭列表后按 Enter 提交草稿并触发 `accepted(string)`。精确匹配时更新选项，自定义文本以 `current-index: -1` 表示或写入 `current-value`。运行 `bazel run //examples/selection:selection -- --editable-combo` 体验。

`choice.edit-text` 读取编辑草稿，显式清空后返回空字符串。自动编辑框尚未改动时，草稿跟随当前选中的标签。

如果提交时模型中没有匹配项，可在 `accepted(text)` 中把名称加入模型。回调结束后，控件会从最新模型中查找第一个启用的精确匹配项，并写回索引或业务值。回调主动改写草稿或选择时，控件保留回调的决定。`editing-finished` 可以读取更新后的选择。运行 `bazel run //examples/selection:selection -- --combo-append` 体验新增标签和带业务键的记录。

可编辑下拉框支持与单行文本编辑器相同的提交校验。可用 `minimum-length`、`maximum-length` 和 `submit-when` 设置规则，使用数字输入时还可绑定范围和小数位数。只读的 `acceptable-input` 随草稿和规则变化，进入不可编辑模式时为 false。Enter 提交前会重新校验，未完成或越界的草稿可以继续修改。显式选中模型中启用的选项会更新选择和草稿。运行 `bazel run //examples/selection -- --validated-combo` 体验。

可编辑 `ComboBox` 也可用 `input-mask` 格式化键盘输入、粘贴和 IME 提交的草稿。草稿有改动时，有效的 Enter 确认会先发出 `accepted(text)`，再发出 `editing-finished(text, acceptable)`。从列表选中已有项会先交付选择回调，再以该选项的文字和校验结果结束编辑。按 Tab 或点击离开时会交付当前草稿及其校验结果。切换成不可编辑模式会清除待结束状态。运行 `bazel run //examples/selection:selection -- --combo-lifecycle` 试用设备编号掩码和记录选项。

`auto-complete: true;` 可在编辑区显示模型中首个前缀匹配项的后缀。光标位于草稿末尾、没有选区且 IME 未预编辑时才显示。已有精确匹配时保留当前文字。按可见后缀所在方向的箭头键插入补全并形成一笔可撤销的编辑。按 Escape 收起提示。模型变化会使过期候选失效。按 Enter 仍提交草稿，Tab 仍切换焦点。

Android 导航示例的 **Open choices** 覆盖预编辑、记录选项的业务值、禁用项和输入法确认。设备回归目标为 `//examples/android:combo_ime_ui_test`。[Android 示例](../examples/android/guide.zh-CN.md#可编辑下拉框与输入法回归)

`SearchField` 支持 `text` 双向绑定，搜索图标提交查询，清空图标和选中候选都可撤销。候选由应用通过 `suggestions` 提供，类型为 `[string]`。可用 `suggestions-for` 标记生成这批结果的查询，只有标记与当前输入一致时才显示。方向键高亮候选，Enter 选中高亮项或提交当前查询，Escape 收起候选。候选变化使旧的高亮失效。 iOS 将文本区、提交按钮和可用的清空按钮按顺序提供给系统无障碍。清空后可以继续输入，也可以用 Command+Z 恢复查询。

Android 导航示例的 **Open search** 用定时器模拟乱序结果，覆盖候选失效、触摸选择、撤销和显式提交。设备回归目标为 `//examples/android:search_results_ui_test`。[Android 示例](../examples/android/guide.zh-CN.md#搜索候选回归)

`ComboBox` 和 `SearchField` 继承 `layout-direction`。RTL 下下拉触发器和清除按钮在左侧，搜索按钮在右侧，候选弹层和项目文字从右侧对齐。行内补全按草稿的文字方向摆放。运行 `bazel run //examples/selection -- --rtl-choice` 切换体验。

在 `ComboBox` 内声明一个 `ComboIndicator { width: 44px; height: 24px; … }` 可替换下拉箭头。部件在逻辑末端居中，尺寸会为文字和输入区留出空间，RTL 时随控件镜像到左侧。部件中的图案没有独立的点击、焦点或无障碍节点。点击图案、键盘打开和无障碍激活仍由下拉框处理。推荐在图案下使用 `Label`、`Image`、`Rectangle` 或 `Path`。

`accepted(string)` 报告显式提交的查询，`selected(string)` 报告选中的候选。两种操作都触发 `search-triggered(string)`。`live: true;` 也会在输入变化时触发它。`bazel run //examples/async_demo:async_demo` 演示用 Tokio 查询并在 UI 线程写回候选，示例单独维护一批候选和虚拟化的结果列表。

`RadioGroup` 可混用固定的 `RadioButton`、`if` 条件项和多段 `for`。组的 `current-index` 使用展开后的顺序，隐藏的条件项保留槽位。动态选项可用 `current-value` 绑定稳定且唯一的业务值，重排和插入时保持原有选择。选项暂时隐藏时保留绑定值，重新显示后恢复选中，模型刷新本身不会触发 `selected(string)`。

`RadioButton.checked` 可用于绑定和自定义指示器，支持直接放在 `RadioGroup` 中的选项和通过 `group:` 加入的选项。在重复选项内使用 `self.checked` 读当前行。按值选择时，可以为选项声明稳定的 `value`，再用选中态修改文字。`RadioDelegate.checked` 跟随列表或网格当前显示的选中项。

`title` 用于显示组标题，也可作为无障碍名称。显式的 `accessible-name` 优先。任一选项拥有键盘焦点时，组的只读 `has-focus` 为真。`focus()` 和 `FocusScope.initial-focus` 优先进入已选且可用的选项，否则进入第一个可用选项。`clear-focus()` 会清除组内焦点。运行 `bazel run //examples/selection:selection -- --mixed-radio-options`，点击「聚焦选项」后可以用方向键选择，再按 F3 清除焦点。

组件根部也可声明非可视的 `ButtonGroup`，各个 `RadioButton` 用 `group: group-id;` 加入同一组，可分别放在不同的行、列或条件容器中。`current-index` 按声明顺序分配槽位，隐藏项保留槽位。`RadioButton.value` 可提供稳定的业务值，`current-value` 和 `selected(string)` 使用该值，省略时沿用 `text`。每组在 Tab 顺序中只占一站，方向键在可用选项间循环。设置组的 `enabled: false;` 停用整组，`accessible-name` 会用于无障碍分组。运行 `bazel run //examples/selection:selection -- --radio-groups` 体验。

`Button`、`ToolButton` 和 `RoundButton` 也可用 `group: group-id;` 加入组。成员使用组件内的固定声明路径，入组自动启用选中态。互斥组使用组的 `current-index` 或 `current-value` 写入选中项。一次新选择先提交选中值，再触发目标的 `toggled()` 和组的 `selected(string)`。点击当前选中按钮仍触发 `clicked()`。方向键移动焦点并改变选择。

`ButtonGroup { exclusive: false; }` 可组合普通按钮、`CheckBox` 和 `Switch`。普通按钮可用 `checked <-> root.flag;` 绑定各自的选中态。全选框用 `check-state <-> options.check-state;` 绑定汇总结果，普通成员各自保留 Tab 停靠点。汇总使用声明中的所有成员，包括隐藏或禁用的选项。`options.set-check-state(CheckState.checked)` 和 `options.set-check-state(CheckState.unchecked)` 分别批量选中和清除，传入部分选中值会保留当前成员状态。批量操作通过各成员的绑定更新属性，成员的用户操作回调由各自的交互触发。运行 `bazel run //examples/controls:controls -- --grouped-buttons` 体验两种分组。

[Android 导出选项示例](../examples/android/guide.zh-CN.md#独立控件回归) 把自定义全选指示器、三态复选框和可拖动开关放在同一组，演示批量更新与成员交互各自的回调顺序。

`TabWidget` 可以直接声明多个 `Tab`，也可以用一个 `for … : Tab` 从模型创建标签和页面。可双向绑定 `current-index`，并通过 `orientation` 切换顶部或侧边标签栏。方向键跳过隐藏和禁用项，Tab 键把每组选项视为一个焦点停靠点。

Android 的 `//examples/android:navigation_app` 展示单选组、标签页、滑动页、分页圆点、抽屉和页面栈。[页面导航与触摸回归](../examples/android/guide.zh-CN.md#页面导航与触摸回归) 提供设备测试和 AOT／解释器对照命令，页内计数可用于检查切换后的局部状态。

模型驱动的 `Tab` 可以用 `title: doc.title` 和 `value: doc.id`。内建标签栏会读取各行标题及可用状态，页内组件在首次选中时才创建。已访问页的局部状态随模型行保留，包括在同一模型内插入、重排或切页。运行 `bazel run //examples/navigation:navigation -- --model-tabs` 试用模型标签、RTL 侧边栏和页码指示器。

`TabWidget`、`TabBar` 和 `SwipeView` 的只读 `count` 提供总项数，包含隐藏或禁用项。它可直接用于 `PageIndicator.count` 或工具栏标签。模型变化会更新计数。

`TabBar` 独立排列 `TabButton`，可与 `SwipeView` 双向绑定同一个 `current-index`。标签可逐项声明，也可用一个 `for` 从模型生成。横排默认按文字测量宽度，可用 `width` 固定某项。竖排使用 `height`。超出视口时可用滚动条、触摸或沿排列方向滚动浏览。方向键和 Home / End 跳过隐藏或禁用项，绑定变化后会把新的选中项滚入视口。隐藏的标签保留声明索引。运行 `bazel run //examples/navigation:navigation -- --tab-bar` 体验。

iOS 增大系统字号后，`TabBar` 和 `TabWidget` 的标签按新字号重新测量，并把当前选中的标签带回视口。可用空间足够时，独立关闭按钮使用 44 × 44 点的触控区域。显式尺寸仍可约束布局。空间紧张的标题会缩略，VoiceOver 仍可读取完整名称。

在 `TabBar` 或 `TabWidget` 上为模型生成的标签设置 `reorderable: true`，即可拖动标签调整顺序。把焦点放在标签上，也可用 Ctrl + Shift + 方向键重排，macOS 上使用 Command + Shift。拖动时插入线显示落点，靠近溢出边缘会自动滚动。标签必须由一个 `for` 直接读取可写列表属性。释放鼠标或触屏后会移动模型中的原行，复用该行的页面状态，随后触发 `tab-moved(from, to)`，参数为移动前后的索引。按 Escape 可取消，拖动期间模型变化也会取消本次移动。Rust 宿主可用 `VecModel::move_row(from, to)` 移动同一个模型中的行。运行 `bazel run //examples/navigation:navigation -- --model-swipe` 体验共享模型、页面状态和标签重排。

iOS 的 VoiceOver 操作列表也可移动标签。水平栏提供左右移动，垂直栏提供上下移动。动作跳过隐藏或禁用的标签，必要时滚动以显示移动后的标签，并保留当前选中的页。

`TabWidget` 的标签尺寸会保留可读的标题宽度和可点击的行高。标题超出空间后可沿标签栏触摸滑动或滚动。横排可以用横向滚轮或 Shift + 滚轮，竖排使用上下滚动。只有标题栏滚动，页内内容的位置保持稳定。键盘选中超出视口的标签会将它滚入视野。运行 `bazel run //examples/navigation:navigation -- --model-tabs`，开启「窄标签栏」试用拖动、滚动和重排。

`TabBar` 和 `TabWidget` 的 `tabs-closable: true` 会为标题添加关闭按钮。`TabButton` 或 `Tab` 的 `closable` 可以覆盖默认值，例如用 `closable: false` 固定某一页。点击按钮或在标题聚焦时按 Delete 会触发 `tab-close-requested(index, value)`，参数为零基索引和当前 `value`。未设置 `value` 时传空字符串。应用可以在这个回调中保存或确认，再用 `Model.remove` 移除对应的行。异步确认可使用稳定的业务标识重新定位。关闭背景页时可以保留正在编辑的页面。 iOS 在无障碍树中分别公开标签、关闭按钮和当前页内容。 标签栏溢出时，可从可见标签或关闭按钮发起 UIKit 滚动，滚动只移动标签栏。关闭背景标签时保留当前页焦点，关闭当前标签后，焦点随应用选中的后续页面转移。`--model-tabs` 示例包含标题关闭按钮和固定的「概览」页。

在回调里可调用 `bar.move-item(from, to)`、`tabs.move-item(from, to)` 或 `pages.move-item(from, to)`，移动同一个可写列表中的原行。参数是零基索引，`to` 是移动完成后的位置。相同索引或越界时保持原样。命令在回调内立即生效并保留选择和页面状态。`TabBar` 和 `TabWidget` 触发 `tab-moved(from, to)`，`SwipeView` 触发 `page-moved(from, to)`。程序化移动也可以移动隐藏或禁用的行，`reorderable` 只控制手势和键盘重排。

Android 导航示例的 **Open cards → Open tabs** 提供模型标签的触摸重排、后台页关闭和 Delete 关闭。设备用例检查重排后保留页面状态，以及关闭后台页后继续操作当前页。 [Android 模型标签页回归](../examples/android/guide.zh-CN.md#模型标签页回归)

`TabBar`、`SwipeView` 和 `TabWidget` 也可以通过 `current-value <-> root.selected` 共享同一个字符串业务标识。分别给 `TabButton`、`SwipePage` 和 `Tab` 声明 `value`。标签和页面可以各有自己的展示顺序。插入或重新排列标签时，会重新计算只读的 `current-index`，业务标识和已打开的页面保持稳定。

在按值模式下，各控件查找第一个可见、启用且值匹配的项。找不到时没有选中项，`current-index` 为 `-1`，保存的 `current-value` 会保留。这样关闭页面时，应用可在同一个回调里选定要转到的文档。用户点击或用键盘、手势选择时，先写回新值，再发出 `changed(index)`。运行 `bazel run //examples/navigation:navigation -- --value-tabs` 试用插入、重排和关闭标签。

当焦点在 `TabWidget` 或 `SwipeView` 的页面内时，切页会恢复新页面上次聚焦的控件。没有记录时，焦点移到页内第一个可聚焦控件。模型页面按行身份记忆焦点，重排后仍能返回同一行的控件。点击 `TabWidget` 的标题后，方向键继续在标题间导航。按 Tab 进入内容区时，会优先回到该页上次聚焦的 Tab 停靠点。可在 `--model-tabs` 示例里聚焦页内的「详情」后按 F6 切页，或在 `--model-swipe` 中滑动、按方向键切页并用 F7 重排前两项。

`SwipeView.transition-duration` 以毫秒指定选中页改变后的滑动时长，默认为 `0`。启用后，拖动时当前页和相邻页跟随指针移动。达到切页距离后松手会从当前位置继续滑动。短距离快速甩动也可切到同方向的相邻页，停顿后以拖动距离判定，收手时急反向可以滑回当前页。取消手势也会滑回当前页。拖动时只准备当前方向的一张相邻页，选择、焦点和事件仍由当前页处理。过渡沿 `orientation` 运动，横排遵循 RTL。过渡期间旧页仅用作绘制快照，焦点和无障碍立即切到新页。按方向键再次切页时，会从已显示的动画帧接续。手势开始后若当前页或目标页被模型替换，或目标页因重排改变位置，本次手势取消。运行 `bazel run //examples/navigation:navigation -- --model-swipe` 可查看 180 毫秒的过渡。

iOS 的 `SwipeView` 支持从页内控件发起无障碍翻页。翻页遵循排列方向和 RTL，跳过隐藏或禁用的页面，触发同一个 `changed(index)` 回调。页内滚动区域能沿请求方向继续滚动时优先滚动内容。翻页完成后，应用把当前可用页的位置和页数发给 UIKit。

`SwipeView` 可以用一个 `for … : SwipePage` 从模型生成全部页面。和 `TabBar` 使用同一个模型、绑定同一个 `current-value` 后，两处的顺序和选择都随模型同步。建议把编辑器、表单等交互和局部状态封装在页内的组件中。

```xr
SwipeView {
    current-value <-> root.selected;
    for doc in root.documents : SwipePage {
        value: doc.id;
        DocumentEditor { title: doc.title; }
    }
}
```

首次访问一页时才创建该页内容。切到其他页后，已访问页的组件状态随模型行标识保留，因此同一个 `VecModel` 内的插入和重排会保持编辑状态。移除该行会结束其页面生命周期。用新模型替换整组数据时，`current-value` 仍能找到同业务标识的页面，局部状态按新行初始化。运行 `bazel run //examples/navigation:navigation -- --model-swipe` 体验。

`TabButton.checked` 可直接驱动自定义标签内容，包括通过 `for` 创建的标签。`Tab.active` 和 `SwipePage.active` 可用于绑定或回调，表示所在控件实际使用的页面。`TabBar` 和 `SwipeView` 回退到首个可用项时，读取结果会随之变化，原来的索引绑定值仍保留。运行 `bazel run //examples/slots -- --tab-content` 查看标签内容示例。

横向 `TabBar` 和 `TabWidget` 继承 `layout-direction`。RTL 下第一项在右侧，左箭头切到下一项，溢出的标签可向左浏览。竖排 `TabWidget` 的标签栏位于起始侧，RTL 时在右侧，上下键仍按从上到下的顺序导航。与标签共用索引的横向 `SwipeView` 同样支持 RTL，按左箭头或向右拖动可切到下一页。运行 `bazel run //examples/navigation -- --rtl-tabs` 切换体验。

横向 `PageIndicator` 的页码顺序和点击区域也随方向镜像，竖向从上到下。普通复选框、单选按钮和开关把指示器放在起始侧，对应的列表项控件把它放在末尾侧。替换部件沿用同样的摆放规则。开关的打开状态、横向单选组的方向键和进度条的填充也遵循布局方向。运行 `bazel run //examples/controls -- --rtl-feedback` 可在同一窗口切换验证。

## 日期和时间

`Calendar` 的 `date` 和 `display-month` 使用 `Date { year: 2024, month: 2, day: 29 }`，可分别双向绑定。点击日期或按方向键选择，Home / End 跳到该月可用的首尾日期。翻月按钮和 Page Up / Page Down 更新显示月份并触发 `month-changed(month)`。选中日期变化时触发 `changed(date)`。

日历使用公历，年份范围为 1–9999，`minimum-date` 和 `maximum-date` 可进一步限制选择。默认日期是 `1970-01-01`，应用可传入当天或业务日期。`week-start` 按周一为 1 到周日为 7 编号，`weekday-labels` 接收从周一起排列的自定义星期名。

`Calendar`、`MonthGrid` 和 `DatePickerPopup` 可绑定 `disabled-weekdays: [6, 7];`，例如预约表单要排除周末。编号从周一 1 到周日 7，与 `week-start` 的显示顺序无关。重复或越界的编号会忽略，空数组允许所有星期。鼠标、键盘和无障碍都遵守同一规则。方向键跳过禁用日期，Home 和 End 只在当前月内寻找可选日期。规则变化会保留应用已经设置的 `date`，日期弹层会等到草稿可以选择时才允许确认。当当前显示的草稿变为禁用时，方向键从该日期沿指定方向寻找可用日。

三个日期控件也接受 `disabled-dates`，类型为 `[Date]`。它与 `disabled-weekdays`、`minimum-date`、`maximum-date` 同时生效。重复或无效的日期忽略，选择规则随共享模型的修改更新。运行 `bazel run //examples/controls:controls -- --calendar`，点击「闰日停约」，再从 2 月 28 日向右移动，可直接跳到 3 月 1 日。

`DateField` 是可导入的 `.xr` 组件，定义在 `examples/form/widgets.xr`。它使用 `initial-date` 初始化，分别提供只读的 `date`、`draft-text` 和 `acceptable-input`。输入支持 `YYYY-MM-DD` 与数字粘贴。Enter 提交合法日期，Escape 恢复到已提交日期。日历按钮打开 `DatePickerPopup`，确认和键盘提交共用 `committed(date)`。应用可调用 `set-date(date)` 同步已提交日期和草稿。两种输入路径共享上下限、禁用星期和停约日期。运行 `bazel run //examples/form:form -- --date-field` 体验。

`DatePickerPopup` 通过 `open` 打开，复用 `Calendar` 的日期范围、星期设置和键盘导航。打开时从 `date` 读取独立草稿，翻月只改变视图。确认时按当前范围调整草稿，写回双向绑定并触发 `accepted(date)`，取消或按 Escape 触发 `canceled()`。`title`、`accept-text` 和 `cancel-text` 可自定义。运行 `bazel run //examples/controls:controls -- --calendar` 体验内联日历和日期弹层。

`MonthGrid` 提供六行日期网格，可与 `DayOfWeekRow` 和 `WeekNumberColumn` 组合。让星期行和月份网格同宽、周数列和月份网格同高，并为三个控件绑定同一 `week-start`。周数列和月份网格共享 `display-month`。周数采用 ISO 8601，每行按该行的星期四归属，跨年时可显示上一年最后一周或下一年第一周。

日历、日期弹层、月份格和星期标题继承 `layout-direction`。RTL 下每周首日在右侧，按左键选择下一天，上个月按钮在右侧。自定义 `DayCell` 随对应日期移动，周数列可和月份格一起放在继承方向的 `GridLayout` 中。运行 `bazel run //examples/controls -- --rtl-calendar` 切换体验。

月份网格中的 `date` 和 `display-month` 可分别双向绑定。点击可用的相邻月份日期只更新选择，Page Up / Page Down 翻月。方向键改变日期，超出可见网格时随日期翻月。点击、Enter 或空格触发 `activated(date)`，包括再次触发同一日期。应用可传入 `today` 标记当天。运行 `bazel run //examples/controls:controls -- --month-grid` 体验自定义标题和周数列。

`MonthGrid { fixed-month: true; }` 只允许选择显示月份中的日期，输入操作保持 `display-month` 的绑定，位于虚拟 `ListView` 中时，Page Up 和 Page Down 将焦点移到上一行或下一行的月份格，保留当前选中日期。将 `Dates.months(from, to)` 绑定给虚拟 `ListView`，每一行用月份格显示一个月，即可共享日期选择、禁用日和停约列表。用 `Dates.month-index` 配合 `position-view-at-index` 跳到指定月。运行 `bazel run //examples/controls:controls -- --calendar-browser` 可以滚动 1,200 个月，或直接跳到 2080 年 2 月。

`Calendar` 和 `MonthGrid` 可绑定 `highlight-start` 和 `highlight-end`，以闭区间显示日期。两个端点都是 `Date`，可以从后往前指定。只有端点都有效才显示区间。区间覆盖的停约日仍保留禁用状态，固定月份格只标出本月日期。辅助技术可以读取区间起点、终点或内部日期。

在多月日历示例中点击「区间选择」，点击或按 Enter 选中起点，再激活另一个日期确认终点。选择终点期间，方向键移动会更新预览。示例把两个端点和选择阶段保存在同一条记录中。

在 `MonthGrid` 内声明一个匿名 `DayCell`，即可自定义每个日期的视觉内容。模板可读取 `cell-date`、零基 `cell-index`、`cell-weekday`、`cell-week`、`cell-week-year`、`cell-selected`、`cell-today`、`cell-in-month` 、`cell-enabled`、`cell-in-range`、`cell-range-start` 和 `cell-range-end`。`cell-week` 和 `cell-week-year` 表示该日期的 ISO 周数和周所属年份。网格为每个单元分配并裁剪内容区域，同时处理选择、键盘导航和无障碍日期动作。模板的 `accessible-description` 可补充日程信息。每个日期独立缓存模板绑定。运行 `bazel run //examples/controls:controls -- --calendar-agenda` 查看带日程标签的月份网格。

`TimePicker` 和 `TimePickerPopup` 使用 `Time { hour: 23, minute: 58, second: 41 }`。字段省略时默认为零。构造时小时限制到 0–23，分秒限制到 0–59。`time` 可双向绑定，内联滚轮改值后触发 `changed(time)`。默认显示 24 小时制，设置 `use-24-hour-format: false;` 可显示 12 小时制和 AM/PM。`show-seconds: true;` 显示秒，隐藏时保留原值。滚轮支持鼠标、键盘和辅助技术操作。

`TimePickerPopup` 通过 `open` 打开，打开时读取一次 `time` 作为草稿。确认后写回并触发 `accepted(time)`，取消或按 Escape 触发 `canceled()`。可用 `title`、`accept-text` 和 `cancel-text` 自定义文字。`minimum-time` 和 `maximum-time` 可限制弹层的确认范围。滚轮可以经过超出范围的中间值，小于下限或大于上限时禁止确认。运行 `bazel run //examples/controls:controls -- --time` 体验。

在 iOS 上，VoiceOver 读取滑块、步进器和时间滚轮的当前值，只开放会实际改变值的调节方向。双手柄滑块分别调节上下限，小数步进器按界面的小数位数和分隔符读值，固定或只读值仍可读取。时间滚轮拖动预览时保留已提交的当前值，落位后更新。

日期和时间弹层会根据可用尺寸排布内容。确认和取消按钮为触控预留至少 44 个逻辑像素的宽高。横屏高度紧张且宽度足够时，按钮移到选择区旁边，给日历格和时间滚轮保留更多高度。窄屏通常把按钮放在选择区下方，较长的按钮文字可以分行排列。iOS 的无障碍树会公开单个日期、翻月和操作按钮，并把时间滚轮公开为可调节控件。见 [Pocket Tasks 的巡检页](../examples/ios/README.md)。

iOS 用户增大系统字号时，日历会尽量加高日期格，紧凑窗口仍显示整个月份网格。时间滚轮会增大行高，空间不足时减少同屏行数。拖动和键盘翻页按重新布局后的行高和行数工作。已打开的弹层会随系统设置重新布局并保留当前草稿。

iOS 日期弹层翻月时，无障碍焦点会跟到当前月的可选日期。翻月本身保留草稿，按回车可选择当前焦点日期。当月没有可选日期时，焦点落到可用的翻月按钮。如果翻月也不可用，焦点落到取消按钮。关闭弹层后，焦点回到打开它的控件。

`TimeField` 定义在 `examples/form/widgets.xr`，可直接导入。它组合文本编辑器和时间弹层，支持输入或粘贴纯数字并用 Enter 提交，Escape 恢复已提交时间。`show-seconds` 同时控制文本和滚轮是否显示秒，隐藏时提交分钟会保留原秒数。文本使用 24 小时制，`use-24-hour-format` 可单独调整弹层。可用 `set-time(time)` 同步程序写入，两种输入路径共用 `minimum-time`、`maximum-time` 和 `committed(time)` 回调。运行 `bazel run //examples/form:form -- --time-field` 体验。

`ColorPickerPopup` 支持 RGBA 滑条、0–255 数值输入和十六进制编辑。`show-color-plane: true;` 打开 HSV 色板和色相滑条，鼠标或触摸可拖动色板，方向键分别调整饱和度和明度。所有输入共享草稿并实时更新棋盘格上的预览。十六进制输入接受六位 RGB，也可以在 `show-alpha: true;` 时输入八位 RGBA。六位输入和隐藏透明度控件都会保留原有 alpha。格式无效时保留上一次有效预览，修正后可确认。

`open` 和 `color` 支持双向绑定。确认时写回颜色并触发 `accepted(color)`，取消或按 Escape 丢弃草稿并触发 `canceled()`。运行 `bazel run //examples/controls:controls -- --color` 体验带色板的版本。

`FontPickerPopup` 通过 `open` 打开，使用当前窗口渲染器的系统字体和内嵌字体。可选择字体族、逻辑像素字号、1–1000 的字重以及斜体，`preview-text` 自定义预览内容。`font` 支持双向绑定，确认时一次写回整个 `Font` 并触发 `accepted(font)`，取消或按 Escape 丢弃草稿并触发 `canceled()`。用 `Text { font <- root.selected; }` 应用选择，或将窗口的 `default-font` 绑定到同一值。单独设置的 `font-family`、`font-size`、`font-weight` 和 `font-italic` 覆盖对应字段。构造示例为 `Font { family: "sans-serif", size: 16px, weight: 400, italic: false }`。运行 `bazel run //examples/controls:controls -- --font-picker` 体验。

颜色和字体弹层在受限高度下滚动编辑内容，确认与取消按钮留在可见操作区，按钮至少为 44×44 逻辑像素。Android 宿主将输入法实际占用区域纳入窗口布局，编辑期间仍可访问操作区。[Android 颜色与字体回归](../examples/android/guide.zh-CN.md#颜色与字体回归) 提供手机示例、像素验证和 AOT／解释器对照命令。

Android 的基础编辑快捷键沿用共享编辑器语义，包括全选、复制、剪切、粘贴、撤销／重做和 Shift 选字。平台会在失焦时清除修饰键状态，编辑器只读时仍可复制。[Android 键盘回归](../examples/android/guide.zh-CN.md#键盘快捷键回归) 检查编辑控件和独立 Shortcut 的实际按键路径。

## 原生对话框

在组件根部声明命名的 `FileDialog`，从回调调用 `picker.open()`。`mode` 可取 `open-file`、`open-files`、`save-file`、`select-folder` 或 `select-folders`。可设置 `directory`、`file-name` 和 `name-filters`，扩展名过滤用 `"Text files (*.txt *.md)"` 这样的形式。宿主异步显示系统面板，并在 UI 线程触发 `accepted([string])`、`canceled()` 或 `failed(string)`。应用收到 UTF-8 本地路径后自行读写文件。同一窗口串行显示面板，同一个 `FileDialog` 的请求未结束时会合并重复调用。发起组件离开活动场景后，宿主丢弃该请求的结果。运行 `bazel run //examples/form:form -- --files` 体验。[移动 SDK 中的系统对话框](mobile-sdk.md#xr-系统对话框)

`FileDialog.selected-files` 和 `selected-file` 可绑定到界面，分别提供上次确认的全部路径和第一条路径。确认结果在 `accepted` 执行前提交。取消、失败和弃用回执保留上一次结果。`FileDialog` 与 `MessageDialog` 都提供只读的 `pending`，排队和显示面板期间为真，结果回调执行前恢复为假。

在 `save-file` 模式下，把已经写好的本地文件的绝对路径绑定到 `export-source`，可让宿主打开系统文件面板并导出一份副本。`file-name` 可设置建议文件名，省略时沿用源文件名。宿主先创建快照，写入完成后触发 `exported()`。取消和失败分别触发 `canceled()` 和 `failed(string)`。`selected-file` 和 `selected-files` 保留上次由 `accepted(paths)` 交付的路径。[笔记导出示例](../examples/mobile-notebook/README.md)

Android 的 `open-file` 和 `open-files` 支持扩展名过滤，选中文档后会把沙盒副本交给 `accepted`。用 `select-folder` 导入一个目录，或用 `select-folders` 逐个添加目录并确认整批导入。目录副本保留子目录和文件，随窗口关闭清理。单次可导入最多 32 个目录和 2,048 个子项，共享 64 MiB 大小限制，复制失败时整批触发 `failed`。需要直接操作授权目录时用 Rust 的 `DesktopWindow::select_directory()`。[Android 示例和设备回归](../examples/android/guide.zh-CN.md#声明式目录导入)

iOS 的 `open-file`、`open-files`、`select-folder` 和 `select-folders` 打开系统 Files 选择器。扩展名过滤和起始目录由系统处理，界面标题由 Files 提供。使用 `select-folders` 时，可继续添加目录，确认后再导入整批。`accepted` 返回沙盒副本的普通路径，保留目录中的子目录与文件。目录副本随窗口关闭清理，长期使用的内容可移到应用管理的位置。若其中一个目录复制失败，整个批次触发 `failed`。[iOS 目录导入示例](../examples/ios/guide.zh-CN.md#声明式目录导入)

移动端的 `save-file` 使用 `export-source` 提供待写入的文件。Android 的系统另存为面板允许修改文件名，iOS 的 Files 面板选择保存目录。两端的独立应用和嵌入式 SDK 共用这套回调。[Android 系统另存为](https://developer.android.com/training/data-storage/shared/documents-files#create-file) · [移动 SDK 文件导出](mobile-sdk.md#xr-系统对话框)

`MessageDialog` 也通过 `open()` 打开系统对话框，可设置 `title`、`text`、`informative-text` 和 `level`。`buttons` 可取 `ok`、`ok-cancel`、`yes-no` 或 `yes-no-cancel`。确认和拒绝分别触发 `accepted()` 与 `rejected()`，随后 `finished(StandardButtonKind)` 报告具体结果。系统关闭或取消返回 `cancel`，宿主检测到的打开错误通过 `failed(string)` 返回。文件面板与消息对话框按请求顺序共用窗口的异步队列。运行 `bazel run //examples/form:form -- --message` 体验。

iOS 使用 UIKit 系统提示样式显示 `MessageDialog`，四种按钮组合都可用。应用可在 `Localizable.strings` 中翻译 `OK`、`Yes`、`No` 和 `Cancel`。iOS 提示样式统一，`level` 不改变提示外观。

Android 使用系统 `AlertDialog`，支持四种按钮组合。点击按钮后在 XRack UI 线程交付对应的 `StandardButtonKind`，返回键和点击外部区域按 Cancel 处理。`level` 沿用同一系统提示样式。

Android 的 Rust 宿主还可在 `spawn_local` 中调用 `DesktopWindow.share_text(text)` 打开系统分享面板。返回 `Ok(true)` 表示系统确认用户已选择目标应用，`Ok(false)` 表示关闭分享面板，`Err` 报告打开失败。调用结束后可继续使用原窗口和组件状态。接收应用后续的发送或保存由它自身处理，设备回归用本地测试接收应用校验完整文本与 `text/plain` 类型。命令见 [Android 示例](../examples/android/README.md)。

Android 的 `XRackActivity` 为可编辑文本控件提供 `InputConnection`，把预编辑与已提交文本分别传给 XRack。预编辑只影响当前编辑器的显示，提交后才更新绑定属性。焦点或控件身份变化会取消旧会话，延迟返回的输入回执按会话身份丢弃。输入法使用的 UTF-16 选区会转换为 UTF-8 字节边界，按码点删除可完整移除 emoji。设备回归通过测试输入法覆盖这些操作，命令见 [Android 示例](../examples/android/README.md)。

iOS 通过 UIKit 的无障碍取消动作关闭当前菜单、下拉选项或弹层。每次只关闭最上层，遵守 `close-on-escape: false;`。关闭后沿用弹层的焦点还原，日期和时间弹层取消时保留打开前的值。

Android 系统返回键优先关闭当前菜单、下拉框、弹层或对话框，然后处理页面栈。`close-on-escape: false;` 的弹层会保留，按键松开和长按重复事件不会继续关闭下一层。日期和时间弹层通过返回取消时会丢弃未确认的草稿。`//examples/android:picker_ui_test` 覆盖日期、时间和旋转过程，命令见 [Android 日期与时间回归](../examples/android/guide.zh-CN.md#日期与时间回归)。

Android 页面返回优先处理焦点所在的栈。焦点在页外时，会查找唯一可返回的活动 `StackView`，嵌套时优先内层。多个独立栈同时可返回且没有焦点归属时保持页面。查找只使用已准备好的可见场景，不展开虚拟列表的离屏行；禁用、隐藏和离屏的栈不会成为默认候选。[Android 导航回归](../examples/android/guide.zh-CN.md#页面导航与触摸回归) 覆盖关闭全局抽屉后继续返回页面的路径。

iOS 的 Rust 宿主可在 `spawn_local` 中调用 `DesktopWindow::share_text(text)`、`share_file(path)` 或 `export_file(path)`。前两个打开系统分享面板，`export_file` 通过 Files 保存现有文件的副本。传文件时使用绝对路径，并保留源文件直至异步调用结束。返回 `Ok(true)` 表示操作完成，`Ok(false)` 表示取消，`Err` 报告无法打开或执行失败。同一窗口已有系统面板时，请等它关闭再发起操作。窗口句柄来自 `Desktop::open()` 或能同时接收可用尺寸的 `Desktop::open_with_viewport()`。用法见 [Pocket Tasks iOS 示例](../examples/ios/README.md)。

iOS 的 Rust 宿主也可以在 `spawn_local` 中调用 `DesktopWindow::select_directory().await`。选择成功返回 `IosDirectory`，取消返回 `Ok(None)`。把句柄移到工作线程后，用 `with_read_access("", |path| ...)` 读取目录列表，或传入相对路径读取子项。系统授权和经过协调的文件路径在回调期间有效，应用应在回调结束前完成读取。

`SplitView` 把直接子元素排成横向或纵向面板，支持嵌套。面板沿分栏方向使用 `min-width`、`preferred-width`、`max-width` 或对应的高度属性。拖动分隔线只调整相邻的可见面板，并在当前实例中保存比例。用 Tab 聚焦分隔线后，可用方向键步进，Home 和 End 到达两个边界。`handle-size` 和 `handle-color` 设置分隔线，`resized()` 在比例更新后触发。隐藏面板不占空间，再显示时会恢复其比例。

iOS 会把仍可移动的分隔线公开为可调节控件。无障碍增减操作以 8 个逻辑像素为一步，沿用触摸拖动和键盘步进的尺寸限制。空间不足、分隔线已无法移动时，只公开当前尺寸。[iOS 分栏示例](../examples/ios/guide.zh-CN.md#ipad-分栏示例)复用桌面示例的 `.xr`。

横向分栏继承 `layout-direction`，RTL 下第一个面板在右侧。拖动和方向键按屏幕方向移动分隔条，Home、End 和无障碍数值对应声明顺序中前一个面板的尺寸。切换方向后可继续使用已保存的比例或侧栏尺寸。运行 `bazel run //examples/split -- --rtl-split` 切换验证。

`SplitView.save-state()` 返回可持久化的布局字符串，`restore-state(state)` 在回调中恢复比例。命名面板按 ID 匹配，匿名面板按声明位置匹配。恢复会校验版本、面板集合和比例，再按当前尺寸约束布局。Rust 可用 `save_split_state(id)` 和 `restore_split_state(id, state)` 读写状态，后者返回是否接受了字符串。保存数据由应用负责。运行 `bazel run //examples/split:split`，用「保存布局」和「恢复布局」体验。

[Android 分栏布局回归](../examples/android/guide.zh-CN.md#分栏布局回归) 检查宽于可见分隔线的触摸热区、两层分栏的尺寸约束、RTL 拖动、禁用以及保存恢复。

`handle-hit-size` 设置鼠标和触摸可抓取的宽度，纵向分栏时设置高度。命中尺寸默认等于可见分隔线的尺寸，可设得更大以便触摸操作。命中区域重叠时选最近的可拖动分隔线。`resizing` 是只读布尔属性，鼠标或触摸抓住分隔线时变为 `true`，释放、取消或分隔线失效时恢复为 `false`。键盘仍按步长调整。示例的 `--fill-pane` 模式用 `handle-color <- self.resizing ? #ffbf69 : #81a6e1;` 显示拖动反馈。

原生辅助技术可聚焦可调整的分隔条，读取其方向、前侧面板尺寸及可调范围，按 8 个逻辑像素步进或设置具体尺寸。分隔条优先使用前侧面板的 `accessible-name`，例如给导航栏面板设置 `accessible-name: "导航"`。辅助技术的调整沿用面板尺寸约束和 `resized()` 回调。

在 `SplitView` 中声明一个匿名 `SplitHandle` 模板，可以为每一条可见分隔线绘制自己的内容。模板和它的视觉子元素可以读取 `handle-hovered`、`handle-pressed`、`handle-orientation` 和 `handle-index`。索引是分隔线前方的面板槽位，从 0 开始，隐藏面板后仍保留原槽位。分隔条由 `SplitView` 统一处理命中、拖动和键盘焦点。运行 `bazel run //examples/split:split -- --custom-handle` 查看两个分隔条各自的状态。

```xr
SplitView {
    handle-size <- 8px;
    handle-hit-size <- 28px;
    SplitHandle {
        background <- handle-pressed ? #ffbf69 :
            handle-hovered ? #58c9c7 : #485e7e;
    }
    Rectangle { background <- #26374e; }
    Rectangle { background <- #304663; }
}
```

`SplitView { fill-pane: editor; }` 让指定的直接子面板吸收剩余空间。两侧面板使用首选尺寸，拖动后记住相邻面板的逻辑像素尺寸。窗口空间不足或填充面板触及尺寸限制时，布局会按当前约束调整。在受限布局中拖动会保存当时的可见尺寸，让其他侧栏留在原位。原填充面板隐藏时由最后一个可见面板填充。此模式用 `xrack-split/2` 保存像素尺寸，普通比例模式继续使用 `xrack-split/1`。运行 `bazel run //examples/split:split -- --fill-pane` 可体验。

`MenuBar` 和 `ContextMenuArea` 分别通过顶部菜单和右键打开 `Menu`。菜单支持嵌套子菜单、禁用项、分隔线和可勾选的 `MenuItem`。`activated()` 在选中可用菜单项时触发。方向键导航，Escape 逐层关闭。右键菜单也可用 Shift+F10 打开。

触屏上，按住 `ContextMenuArea` 约 500 毫秒会打开同一个菜单，松手不会触发底层控件的点击。手指先滑动时，滚动和拖拽仍由原来的控件处理。触摸菜单的基准行高为 44 个逻辑像素，菜单过长时可在面板内滑动浏览，不会带动底部列表。默认文本编辑菜单和显式 `ContextMenuArea` 共用长按手势，控件有自定义菜单时优先打开它。用 [Pocket Tasks](../examples/ios/README.md) 长按任务行体验。

触摸点按 `MenuBar` 打开的菜单及其子菜单也使用 44 个逻辑像素的基准行高。Android 导航示例的 **Open commands** 覆盖行高、共享命令和返回键关闭层级。[Android 示例](../examples/android/guide.zh-CN.md#触摸菜单栏回归)

菜单继承 `layout-direction`。RTL 下菜单栏从右向左排列，弹层和文字按起始侧对齐，图标、勾选标记和快捷键栏随布局换边。左键进入子菜单，右键返回。子菜单优先向左展开，空间不足时换边。运行 `bazel run //examples/menu -- --rtl-menu` 切换体验。

在 iOS 上，具有上下文菜单的控件会在 VoiceOver 的「操作」转子中提供 **Show context menu**。打开后可以逐项选择菜单内容，从当前菜单项发起无障碍翻页，或使用系统的无障碍取消动作返回。子菜单单独翻页，翻页后 UIKit 收到当前可见范围。

iOS 和 iPadOS 的菜单项会随系统文本大小调整字号及点击区域。菜单在窗口安全区内滚动，横向空间不足时显示省略号，VoiceOver 仍可读取完整名称。

单行、多行、搜索框、可编辑下拉框、数字输入框和正在编辑的表格或树单元格提供默认编辑菜单。右键、Shift+F10 或辅助技术均可打开。菜单与键盘共用选区、剪贴板和撤销记录。只读框可复制，密码框禁用复制和剪切。数字框的撤销和重做作用于草稿，提交时再更新绑定的数值。`ContextMenuArea` 优先，`context-menu-enabled: false` 可关闭默认菜单。菜单打开后，外部修改当前文本或选区会使旧操作失效。运行 `bazel run //examples/form:form -- --editor-menus` 体验。

`MenuItem` 的 `shortcut: "Primary+Shift+E";` 与点击共用 `activated()`。菜单在正文和快捷键都能完整放下时显示组合键。`Primary` 在 macOS 上表示 Command，在其他平台表示 Ctrl。也可以组合 `Ctrl`、`Alt`、`Shift` 和 `Super`，主键支持英文字母、数字、方括号、Tab 和 F1 到 F12。字母、数字、方括号和 Tab 需要 Ctrl、Alt、Super 或 Primary 中的一个修饰键。普通 Tab 和 Shift+Tab 用于焦点遍历。`MouseBack` 和 `MouseForward` 对应鼠标侧键，可独立绑定。无效字符串不会注册快捷键，可将绑定设为空字符串清除快捷键。

菜单栏快捷键在当前窗口或最上层模态区域内生效。打开右键菜单时，只处理该菜单内的快捷键。隐藏和禁用项不参与匹配，同一作用域内的重复组合键不会触发命令。文本编辑保留选择、剪贴板和撤销重做快捷键。运行 `bazel run //examples/menu:menu` 可体验。

`Shortcut` 可声明在布局或对话框内，不占空间。用 `sequence: "Primary+K, Primary+P";` 声明最多四段组合键，相邻两段须在一秒内输入。`sequences` 可提供多个别名，`focus-within: true;` 将范围缩到父元素的焦点子树，`auto-repeat: true;` 允许单段快捷键随按住重复触发。不同命令匹配同一序列时，独立 `Shortcut` 会收到 `activated-ambiguously()`。短序列同时是长序列的前缀时，短序列报告冲突，长序列可以继续输入。用 `action` 复用命令时，未指定序列会采用命令的 `shortcut`，同一命令的多个入口只执行一次。运行 `bazel run //examples/menu:menu -- --shortcuts` 体验。

iOS 和 iPadOS 上，外接键盘的 F1–F12 可触发 `Shortcut`，并进入焦点作用域的按下和释放回调。例如，编辑草稿时也可使用 `F2` 和 `Primary+F12` 执行命令。Application 键和 Shift+F10 可打开当前焦点控件的上下文菜单。[iOS 功能键示例](../examples/ios/guide.zh-CN.md#外接键盘功能键)

在组件根部声明命名的 `Action` 后，`Button`、`ToolButton`、`MenuItem` 和虚拟列表中的 `ItemDelegate` 可以通过 `action: command-id;` 共享命令。命令集中声明 `text`、`icon`、`shortcut`、`enabled`、`checkable`、`checked` 和 `activated()`。可勾选命令先切换 `checked` 再执行回调，也可用 `checked <-> root.some-flag;` 关联组件属性。控件可以覆盖显示文本和图标，也可额外限制自身的 `enabled`。同一命令的多个控件共用一个快捷键，按钮单独展示时也可以触发命令。每个组件实例独立持有命令状态。

`ActionGroup` 可以包含命名的 `Action`，也可以让组件根部的命令用 `group: group-id;` 加入。互斥组默认只勾选 `current-value` 对应的命令。命令的 `value` 在组内唯一，省略时用命令 ID。用 `current-value <-> root.mode;` 和业务状态双向绑定，也可在一个成员上用 `checked: true;` 初始化。再次触发已勾选的命令会继续执行回调并保持选中。组内的普通命令可设 `checkable: false;`。

设置 `exclusive: false;` 后，每个成员独立维护 `checked`。两种组都支持 `enabled`，禁用后菜单、工具栏和快捷键统一停止触发。命令自己的 `activated()` 在状态更新后先执行，随后调用组的 `activated(value)`。运行 `bazel run //examples/menu:menu -- --action-groups` 体验。

`ToolBar` 默认横向排列子项，可用 `orientation: vertical;` 改为纵排。设置 `wrap: true;` 后可随可用空间换行或换列。工具按钮支持独立的 `clicked()`，也可绑定命令以同步勾选状态。`Button` 和 `ToolButton` 可用 `icon-size` 和 `icon-only` 控制图标显示。纯图标模式在没有图标时回退到文字。`icon` 使用已声明的 PNG 或 SVG 资源。运行 `bazel run //examples/menu:menu` 可体验共享图标和工具栏换行。

`Button`、`ToolButton`、`RoundButton` 和 `DelayButton` 可用 `display: ButtonDisplay.text-under-icon;` 将图标放在文字上方，也支持 `text-beside-icon`、`text-only` 和 `icon-only`。图标和文字并排时，图标位于逻辑起始侧。用 `spacing` 调整二者间距，用 `colorize-icon: true;` 让图标跟随文字颜色。显式 `display` 优先于旧的 `icon-only` 属性，纯图标模式在缺少图标时显示文字。自定义 `ButtonContent` 接管内容布局，按钮仍负责焦点和激活。运行 `bazel run //examples/menu:menu -- --button-display` 切换排列方向并体验。

在按钮上显式设置 `primary: true;` 使用主题强调色，设置 `primary: false;` 使用中性表面。普通按钮省略该属性时沿用默认配色。`flat: true;` 隐去静止按钮的默认表面，悬停、按下或选中时仍显示反馈。可用显式 `background` 自定义可用按钮的填充。普通按钮的这些样式可随绑定更新，按钮大小和激活规则与样式无关。运行 `bazel run //examples/menu:menu -- --button-appearance` 查看示例。

`RoundButton` 沿用按钮的文字、图标、键盘激活和 `Action` 绑定。默认半径为宽高中较短边的一半，正方形尺寸会绘制为圆形，也可用 `radius` 指定半径。绘制和指针命中共用圆角几何，透明角落会把点击交给下层。`ToolSeparator` 默认绘制竖线，可在纵向工具栏里设 `orientation: horizontal`。`stroke-width`、`padding` 和 `color` 分别控制线宽、端部留白和颜色。分隔线参与布局，点击可以穿过它。运行 `bazel run //examples/menu:menu -- --round-tools` 可试用。

在控件或视觉元素内声明 `Tooltip { text: "操作说明"; }`，可在悬停或通过 Tab 聚焦后显示提示。每个元素可附加一个 `Tooltip`，内容可用纯文本或单个自定义布局。`delay` 默认 600 毫秒，`timeout` 默认持续到离开、失焦或发生输入。提示浮在窗口内，靠近边缘时会避让，点击会穿过浮层。菜单和模态作用域会限制提示显示。

触摸设备也可长按显示提示，等待时间取 `delay` 和 500 毫秒中的较长者。长按显示后松开不会激活控件。提示保留到下一次触摸、其他输入或 `timeout` 到期。文本选择、上下文菜单和专用长按手势优先。计时完成前滑动仍可滚动容器。[iOS 长按示例](../examples/ios/guide.zh-CN.md#长按提示)

iOS 会把 `visible` 为真的纯文本 `Tooltip` 提供给 VoiceOver，作为所属控件的提示。文本绑定更新时，提示也随之更新。控件的 `accessible-description` 和框架已有的操作提示优先。自定义布局的提示可在所属控件上用 `accessible-description` 提供朗读内容。

## 图像和路径

`Image` 的 `source: @image-url("assets/icon.svg");` 引用相对于 `.xr` 的本地 PNG 或 SVG。图片以 `!xr.image` 通过 MLIR，编译器检查资源后把编码字节嵌入 Rust。支持 `image-fit: fill | contain | cover | preserve`。布局内默认 `contain`，其他位置默认 `fill`。SVG 支持独立的矢量图形，由 resvg 按显示尺寸和 DPI 栅格化。SVG 文本和外链资源暂未支持。

`source-clip-x`、`source-clip-y`、`source-clip-width` 和 `source-clip-height` 以源像素选择图块。未指定的宽高延伸到源图边缘，超出源图的部分裁掉。裁剪后的宽高参与隐式尺寸和比例计算，`image` 值的 `.width`、`.height` 仍返回完整资源尺寸。`horizontal-alignment` 和 `vertical-alignment` 决定图像在未平铺轴上的位置，`image-rendering: pixelated;` 使用最近邻采样。普通图像和 GIF 帧也可按轴使用 `horizontal-tile-mode` 和 `vertical-tile-mode`。SVG 直接栅格化裁剪区域，PNG 图块使用独立纹理区域以隔离相邻像素。运行 `bazel run //examples/media:media -- --atlas`。

`Image` 和 `AnimatedImage` 的 `colorize` 接受纯色、线性或径向渐变画刷，并以图像透明度作为遮罩。完全透明的画刷恢复原图。渐变以完整源图坐标计算，裁剪后保留对应的颜色区间，平铺重复该区间，九宫格的各块沿用同一画刷。纯色使用缓存的单通道纹理，渐变在 GPU 上合成。运行 `bazel run //examples/media:media -- --colorize`。

用 `@image-url("assets/frame.svg", nine-slice(4 6 8 10))` 创建九宫格图像。边距按上、右、下、左顺序指定源像素数，也可以给一个统一值，或给纵向和横向两个值。编译器会检查图像是否保留了正尺寸的中心。九宫格填满 `Image`，四角保留逻辑尺寸，空间不足时同轴边距按比例收缩。`horizontal-tile-mode` 和 `vertical-tile-mode` 独立支持 `stretch`、`repeat` 和 `round`，分别拉伸、按原尺寸平铺并裁剪末片、缩放为整数个完整的平铺单元。Rust 可以用 `Image::with_nine_slice` 为已有资源设置边距。运行时图片可用 `Image::Loaded` 提供，图片值通过 `clone()` 共享底层数据。运行 `bazel run //examples/media:media -- --nine-slice` 查看对照。

`AnimatedImage` 可播放通过 `@image-url` 内嵌的本地 GIF。编译器合成差分帧并保留帧时长和文件循环次数，普通 `Image` 显示首帧。用 `playing` 开始或停止，停止会回到首帧。用 `paused` 暂停，或用 `speed` 调整播放速率。`loops: 0;` 沿用文件设置，`-1` 持续循环，正数表示总播放轮数。完成有限循环后保留末帧并触发 `finished()`。只读的 `current-frame` 和 `frame-count` 在窗口同步播放状态后可用于绑定。仍在场景中但不可见的控件冻结播放时钟，重新可见时继续。运行 `bazel run //examples/media:media -- --animated` 体验。

`Sprite2D` 用 `frame-columns` 和 `frame-rows` 把图集分成等宽等高的帧。两者默认都是 `1`。`frame-index` 从 `0` 开始，按从左到右、从上到下的顺序选帧，可绑定到 `GameClock` 驱动的游戏状态。越界索引会选中最近的首帧或尾帧。`frame-spacing-x` 和 `frame-spacing-y` 以像素指定帧间距，默认是 `0`。如果图集有外边框，先用 `source-clip-*` 裁出有效区域。每轴无法均分的尾部像素舍弃，分不出完整像素帧时精灵为空。

#### 2D 精灵帧动画

从 `xrack/ui/game2d.xr` 导入 `AnimatedSprite2D` 和 `SpriteClip2D`。每个片段有唯一的 `name`、图集帧列表 `frames`、正数 `fps` 以及 `looping`。帧列表允许重排或重复图集帧，例如 `[3, 0, 3]`。可将 `animation` 绑定到角色状态，或调用 `play(name)` 选择片段。空的 `animation` 选用列表第一项。

```xr
import { AnimatedSprite2D, SpriteClip2D } from "xrack/ui/game2d.xr";

avatar := AnimatedSprite2D {
    width: 32px; height: 40px;
    atlas: @image-url("runner-atlas.png");
    columns: 3; rows: 2;
    animation <- root.moving ? "run" : "idle";
    clips: [
        SpriteClip2D { name: "idle", frames: [0], fps: 1, looping: true },
        SpriteClip2D { name: "run", frames: [1, 2], fps: 10, looping: true },
    ];
}
```

默认由帧时钟推进。需要与碰撞和输入使用同一个固定步进时，设 `auto-clock: false`，在 `GameClock.step` 更新角色状态后调用 `avatar.advance(delta)`。`rate` 为负时倒放，零时冻结。`pause()` 和 `resume()` 保留位置，`stop()` 回到当前方向的起点，`seek(seconds)` 定位到片段内的时间。`play(name)` 会继续同一片段的暂停位置，或重新启动已结束的片段。对不存在或无效的片段调用 `play` 会返回 `false`。

`frame` 是片段内的零基序号，`atlas-frame` 是图集帧号，`frame-progress` 表示当前帧的进度。负帧号显示为空白，播放仍会推进。单次播放到边界会提交最后状态，再触发一次 `finished(clip)`。循环播放通过 `looped(clip)` 报告跨越边界，同一步跨过多轮时合并成一次通知。

Ledge Hop 使用同一张图集展示待机、奔跑、起跳、下落和到达信标，左右转向时镜像帧图。 [示例](../examples/beacon-relay/ledge-hop.xr) · [模块源码](../crates/xrack/ui/game2d.xr)

#### 2D 精灵帧标记

从 `xrack/ui/game2d.xr` 导入 `SpriteMarker2D`，在 `AnimatedSprite2D.markers` 声明 `clip`、`name` 和 `frame`。`frame` 是片段 `frames` 列表里的零基序号。例如片段 `[0, 3, 5, 4]` 的 `frame: 2` 会在时间轴进入第三帧时触发，对应图集第 `5` 号帧。片段帧数本身也可以作为片尾标记。

```xr
markers: [SpriteMarker2D { clip: "strike", name: "contact", frame: 2 }];
marker-reached(marker) => {
    if marker.name == "contact" { root.resolve-strike(); }
}
```

标记按播放方向交付，同一时刻的多个标记按声明顺序交付。循环时，每圈会重新触发标记，零帧和片尾标记共享接缝。`seek()` 只改播放位置，后续推进经过标记时才会触发。已经提交本步的动画位置后，先触发帧标记，再触发 `finished` 或 `looped`。如果标记回调暂停、停止、重新播放、跳转或换片段，当前批剩余事件会取消。每次推进最多交付 128 个标记，超过时可读取 `markers-truncated`。

运行 `bazel run //examples/beacon-relay:play_relay_strike`，或在 VS Code 打开示例。按 **Strike** 后角色先蓄力。接触帧到达时，才按继电器当时的位置结算命中或落空。 [Relay Strike 示例](../examples/beacon-relay/relay-strike.xr)

#### 2D 刚体

从 `xrack/ui/game2d.xr` 导入 `PhysicsWorld2D`、`RigidBody2D` 和 `BodyPose2D`。`PhysicsWorld2D` 持有一个固定步进的 XY 物理世界，使用 Rapier 求解刚体接触。坐标与场景一致，X 向右，Y 向下。初始化时用 `gravity` 设置重力，默认向下 981 像素每秒平方。用 `steps-per-second` 设置启动频率，默认 60，范围 1 到 240。运行时通过 `set-gravity(value)` 调整重力。

| 接口 | 用法 |
| --- | --- |
| `add-box(center, size, mass, friction, restitution) -> int` | 创建矩形，`size` 是完整宽高。 |
| `add-circle(center, radius, mass, friction, restitution) -> int` | 创建圆，`radius` 是像素长度。 |
| `pose(body) -> BodyPose2D`、`velocity(body) -> vector2d` | 读取中心、角度和像素每秒速度。角度以度计，正值顺时针。 |
| `impulse(body, amount)`、`impulse-at(body, amount, at)` | 施加中心冲量或指定点的冲量。冲量以质量乘以像素每秒计。指定偏离中心的点会产生转动。 |
| `set-ccd(body, enabled)` | 为快速运动的动态刚体开启连续碰撞检测。 |
| `step()`、`remove(body)`、`clear()` | 推进一个固定物理步，移除单个刚体，或清空世界。 |

质量为 0 时是固定地形，正数时是动态刚体。摩擦系数为非负数，恢复系数在 0 到 1 之间。创建失败返回 0，正整数句柄归当前世界所有。删除或清空后，应用应丢弃对应句柄。让 `GameClock` 采用相同的启动频率，在每次 `step` 回调中调用一次世界的 `step()`。游戏暂停时停止调用即可。

`RigidBody2D` 把 `pose` 绑定到 `world.pose(body)`，使用 `body-width` 和 `body-height` 确定视觉中心。把精灵或自定义控件作为子项，它们会随刚体移动和旋转。碰撞形状由物理世界中创建刚体时的尺寸决定。

#### 2D 碰撞事件与触发区

`PhysicsWorld2D.stepped()` 在每次成功完成固定物理步时触发。处理器可以读取这一物理步的进入和退出事件，也可以查询当前接触或重叠。编译器会拒绝在 `.xr` 处理器中递归步进同一世界。从宿主回调尝试再次步进时，`step()` 返回 `false`。

| 接口 | 用法 |
| --- | --- |
| `add-box-sensor(center, size, angle) -> int` | 创建矩形触发区，宽高使用像素，正角度顺时针。 |
| `add-circle-sensor(center, radius) -> int` | 创建圆形触发区，半径使用像素。两种触发区都只检测重叠，物体可以穿过。 |
| `watch-contacts(body, enabled) -> bool` | 开启或关闭指定刚体的接触跟踪。 |
| `contact-changes(body) -> PhysicsTransitions2D`、`touching(body) -> [int]` | 读取已跟踪刚体这一物理步的接触变化，或查询它当前接触的刚体。 |
| `sensor-changes(sensor) -> PhysicsTransitions2D`、`sensor-overlaps(sensor, body) -> bool` | 读取触发区这一物理步的重叠变化，或查询指定物体当前是否在触发区内。 |
| `set-collision-filter(body, layer, ignore-layers) -> bool` | 设置刚体或触发区的 0 到 31 号碰撞层和忽略位掩码。任一方忽略另一方的层时，这对形状会被过滤。 |

`PhysicsTransitions2D.entered` 和 `exited` 都是对方的句柄列表。持续接触或重叠不会每步重复报告进入。删除一个重叠中的刚体会立即更新重叠查询，并在下一步为仍存在的触发区报告退出。调用 `clear()` 会清空世界和事件状态。

运行 `bazel run //examples/beacon-relay:play_parcel_yard`，或在 VS Code 打开示例进入预览。点击 **Roll** 推动橙色圆轮。场景用刚体的接触事件统计撞击，用货位触发区的进入事件确认箱子送达。货位通过碰撞层只检测蓝色箱子。 [示例](../examples/beacon-relay/parcel-yard.xr) · [模块源码](../crates/xrack/ui/game2d.xr)

#### 2D 物理射线、扫掠与重叠

`PhysicsWorld2D` 可以查询沿某个方向会碰到什么。射线适合做视线检测、激光和落地探测，圆形扫掠适合检测具有半径的物体沿直线移动时的首次接触。

| 接口 | 用法 |
| --- | --- |
| `ray-cast(origin, direction, distance, group-mask, ignore-body, include-sensors) -> PhysicsHit2D` | 返回距离起点最近的命中。 |
| `ray-cast-all(origin, direction, distance, group-mask, ignore-body, include-sensors) -> [PhysicsHit2D]` | 返回每个刚体的首次命中，按距离从近到远排列。每次调用返回独立列表。 |
| `sweep-circle(center, radius, direction, distance, group-mask, ignore-body, include-sensors) -> PhysicsHit2D` | 沿给定方向移动圆形，返回首次接触。命中距离是圆心的移动距离，位置是被命中形状上的接触点。 |
| `sweep-circle-all(center, radius, direction, distance, group-mask, ignore-body, include-sensors) -> [PhysicsHit2D]` | 沿同一路径返回全部命中。每个刚体只保留首次接触，按距离和句柄排序。 |
| `overlap-circle(center, radius, group-mask, ignore-body, include-sensors) -> [int]` | 返回当前与圆形相交的刚体句柄，按句柄排序。 |
| `overlap-box(center, size, angle, group-mask, ignore-body, include-sensors) -> [int]` | 用带旋转的矩形查询当前重叠。 `size` 使用完整宽高，正角度顺时针。 |
| `add-oriented-box(center, size, angle, mass, friction, restitution) -> int` | 创建有初始旋转的实心矩形。`size` 是旋转前的完整宽高，正角度顺时针。 |

坐标、半径和距离使用像素长度。方向必须非零，查询会自动归一化。`group-mask` 的每一位对应一个碰撞层，`4294967295` 包含全部 32 层。`ignore-body: 0` 表示没有要忽略的刚体，`include-sensors` 决定是否返回触发区。`PhysicsHit2D` 提供 `body`、`distance`、`position`、`normal` 和 `sensor`。`body` 为 `0` 表示未命中，法线分量除以 `1px` 得到单位方向的数值。

运行 `bazel run //examples/beacon-relay:play_mirror_relay`，或在 VS Code 打开示例进入预览。打开光源，翻转镜面以照亮接收器，再关上挡板以阻断光束。 [Mirror Relay 示例](../examples/beacon-relay/mirror-relay.xr)

`PhysicsWorld2D.set-contact-reports(body, send, receive)` 打开带冲量的接触报告，`contact-points(body)` 读取最近一批报告。报告沿用 `physicscontact3d` 的冲量单位。可用 `contact-position(contact)` 将 XY 世界点转换成 2D 逻辑像素，用 `watch-contacts(body, enabled)` 单独订阅接触进入与分离。

#### 2D 物理关节

`PhysicsWorld2D` 可以在同一个世界的两个刚体之间创建关节。锚点使用场景中的像素坐标。关节的基准姿态取创建时两个刚体的相对姿态。固定体可以作为机关的底座，关节连接的两个刚体之间关闭接触反应。

| 接口 | 用法 |
| --- | --- |
| `add-fixed-joint(first, second, anchor)` | 锁住两个刚体的相对位置和角度，可把把手或指示灯固定在活动部件上。 |
| `add-hinge(first, second, anchor, minimum, maximum)` | 围绕锚点旋转。限位以度计，可设在 −180° 到 180° 之间，正角度顺时针。 |
| `add-slider(first, second, anchor, axis, minimum, maximum)` | 沿给定非零方向滑动，同时固定相对角度。限位是沿轴的有符号像素位移。 |
| `add-distance-joint(first, second, first-anchor, second-anchor, minimum, maximum)` | 限制两个锚点之间的像素距离。上下限相同可做定长连接，下限为零可做带松弛的拉绳。 |
| `hinge-angle(joint)`、`joint-length(joint)` | 读取铰链的相对角度，或读取滑轨位移和锚点间距。 |
| `drive-hinge(joint, speed, maximum-torque)`、`drive-slider(joint, speed, maximum-force)` | 驱动铰链或滑轨，速度分别用度每秒和像素每秒表示。最大扭矩或推力为零时关闭马达。 |
| `drive-hinge-to(joint, angle, stiffness, damping, maximum-torque)`、`drive-slider-to(joint, position, stiffness, damping, maximum-force)` | 将铰链保持在目标角度，或将滑轨保持在沿轴的目标像素位移。目标受当前限位约束，最大扭矩或推力为零时关闭马达。 |
| `set-joint-break-impulse(joint, linear-limit, angular-limit)` | 为关节设置过载阈值。用 `joint-broken(joint)`、`broken-joints()` 或对应冲量查询读取最近一次步进的断开结果。 |
| `set-hinge-limits(joint, minimum, maximum)`、`set-length-limits(joint, minimum, maximum)` | 在运行时调整角度或长度限位。 |
| `remove-joint(joint)` | 解除约束。移除任一刚体也会解除与它相连的关节。 |

创建结果是 `PhysicsJoint2D` 枚举。失败时返回 `Invalid`，其余变体携带世界内的关节句柄。用 `match` 可区分关节种类。驱动和限位接口会按种类检查调用，返回 `bool` 表示是否成功。

`force(body, amount: vector2d) -> bool` 为下一步在质心施力，按 100 px 对应一个世界单位换算分量。关节断开阈值及读数沿用 3D 世界的冲量单位。

运行 `bazel run //examples/beacon-relay:play_signal_works`，或在 VS Code 打开示例。先抬起带指示灯的信号臂，再释放滑轨上的锁舌。信号臂到达角度后，锁舌才能滑进接收区并开放线路。 [Signal Works 示例](../examples/beacon-relay/signal-works.xr) · [模块源码](../crates/xrack/ui/game2d.xr)

#### 2D 游戏粒子

从 `xrack/ui/game2d.xr` 导入 `ParticleEmitter2D` 和 `ParticleStyle2D`。给发射器分配效果区域，调用 `burst(at, style)` 在它的局部坐标中生成 `amount` 个粒子。连续发射使用 `emitting`、`origin`、每秒粒子数 `rate` 和 `continuous-style`。连续模式的粒子数由 `rate` 决定。发射时记录每个粒子的颜色、速度、加速度和寿命，已有粒子继续用原来的参数。

```xr
import { ParticleEmitter2D, ParticleStyle2D } from "xrack/ui/game2d.xr";

effects := ParticleEmitter2D { width: 640px; height: 360px; auto-clock: false; seed: 1021; }

// 在落地回调中调用，feet 与发射器使用同一个坐标空间。
effects.burst(feet, ParticleStyle2D {
    amount: 16, lifetime: 0.42, lifetime-variation: 0.35,
    direction: -90, spread: 152, speed-min: 25px, speed-max: 68px,
    acceleration: Vector2D.new(0px, 130px), start-size: 5px, end-size: 9px, tint: #a7e1b0,
});
```

`direction` 和 `spread` 以度表示，0 向右，90 向下。速度用像素每秒，加速度用像素每秒平方。`lifetime` 用秒，`lifetime-variation` 是寿命随机缩短比例。粒子在 `start-size` 与 `end-size` 之间插值，并淡出至透明。`capacity` 默认 128，范围 0 到 512，超出时先淘汰最早出生的粒子。

默认由帧时钟推进。绑定 `auto-clock: false` 后，可在 `GameClock.step` 里调用 `effects.advance(delta)`。`reset()` 清空粒子并重置时间和随机序列。`active` 表示仍在发射或有存活粒子，停发之后最后一批粒子消失时触发 `drained()`。Ledge Hop 在角色落地与抵达信标时分别发出扬尘和火花，两种效果共用一个发射器。 [示例](../examples/beacon-relay/ledge-hop.xr) · [模块源码](../crates/xrack/ui/game2d.xr)

隐式尺寸取单帧的宽和高。`flip-x` 和 `flip-y` 翻转显示内容，布局尺寸和子控件位置保持不变。默认使用最近邻采样，普通位图的帧可以共享整张纹理。`image-rendering: smooth` 会沿选中帧的边界采样，避免混入邻帧颜色。Beacon Relay 的 2D 小车根据固定步号切换帧，改变方向时翻转图像。 [精灵动画示例](../examples/beacon-relay/relay.xr)

#### 2D 图块地图

`TileMap2D` 的 `tiles: [int]` 按从左到右、从上到下存放图集帧号。`map-columns` 决定每行格数，默认是 `1`，行数根据列表长度推算。负帧号、越界帧号和末行缺少的格子保持透明。`tile-width` 和 `tile-height` 默认是 `32px`。隐式尺寸是整张地图的格数乘以格子尺寸，显式宽高用于裁剪显示范围。通过 `source` 选择图集，并沿用 `Sprite2D` 的图集行列、帧间距和源裁剪属性。

```xr
terrain := TileMap2D {
    source: @image-url("terrain-atlas.png");
    frame-columns: 2;
    map-columns: 3;
    tile-width: 24px;
    tile-height: 24px;
    tiles: [0, 0, 1, 0, -1, 1];
}
```

地图以最近邻采样，将可见格子从同一张图集批量绘制。`Tiles2D.cell(tiles, columns, column, row)` 以零为起点查询地图数据，缺失或负值返回 `-1`。`Tiles2D.move-box(tiles, columns, tile-width, tile-height, center, half-size, motion, blocking)` 接受局部坐标中的中心点、正半尺寸、位移和阻挡帧号列表，依次沿 X、Y 检查扫过的格子，返回接触面处的新中心。让角色从空闲位置出发，同一份地图就能用于绘制和固定步进中的碰撞。 [Beacon Relay 关卡](../examples/beacon-relay/relay.xr)

`tile-transforms: [int]` 按 `tiles` 的行优先索引设置每格的方向。值 `1` 水平翻转采样，`2` 垂直翻转，`4` 在翻转前交换采样轴，按位组合这些值即可得到八种方向。常用的顺时针 90°、180°、逆时针 90° 分别是 `6`、`3`、`5`。缺失或超出 `0..7` 的值使用原方向。图块沿用原来的格子尺寸、裁剪和图集批次，碰撞查询继续读取原来的帧号。

`Tiles2D.move-box` 和 `Tiles2D.contact-cell` 都可在 `blocking` 后传入 `one-way: [int]` 与 `ignored-platform-row: int`。单向图块只有顶面承托角色，下降扫到顶面或站在顶面时生效。`ignored-platform-row` 可临时忽略指定行的单向图块，从 0 开始，默认 `-1` 保留所有行。列在 `blocking` 中的图块始终是实体。一个碰撞盒同时贴住实体和单向顶面时，接触查询优先返回实体。

`Tiles2D.cell-index(tiles, columns, tile-width, tile-height, position)` 把地图局部像素位置转换为从零开始的行优先索引，空格或越界返回 `-1`。在相机内拾取时，先用 `Camera2D.map-to-world` 获取世界坐标，再减去地图原点。

`Tiles2D.find-path(tiles, columns, start, goal, blocking, diagonal?, costs?)` 用 A* 返回从起点到终点的 `[int]` 路点，起点和终点都包含在结果里。`blocking` 列出不可通行的图块编号，负值格子和末行缺格也不可通行。默认走四邻格。开启对角线后，对角两侧的相邻格都要可通行。直行和斜行的代价分别为 1000 和 1414。

`costs: [int]` 按格号给出进入该格的正整数代价倍数，例如把泥地设为 4、道路设为 1。列表为空时所有格子使用倍数 1，非空时长度须等于 `tiles`。成本非法或无路可达时返回空列表。可通行格的代价只参与选路，碰撞和移动速度仍由各自的属性控制。

Beacon Relay 的 **Send drone** 派巡检车前往当前信标。按住 Shift 点击地图可以指定其他目的地，包括放大后的相机视口。巡检车由 `GameClock` 沿路点移动，同一份位置状态同时更新 2D 图标和 3D 模型。 [巡检车寻路示例](../examples/beacon-relay/relay.xr)

#### 2D 网格导航代理

从 `xrack/ui/game2d.xr` 导入 `TileNavigationAgent2D` 和 `TileRouteState2D`。把代理放在与 `TileMap2D` 相同的局部坐标中，绑定同一份 `tiles`、`map-columns` 和格子尺寸。用 `place(cell)` 放置代理，设置 `destination` 并在 `GameClock.step` 中调用 `agent.step(delta)`。速度用像素每秒表示，碰撞盒的宽高应能放进单个格子。可以直接添加子项绘制代理。

把每格代价绑定到 `travel-costs` 后，可用 `Model.set` 更新单格代价。`route` 随权重更新，代理继续按当前脚点和剩余路线处理换路。

修改地图或目的地后会更新 `route`。代理移动途中遇到路线变化时，会先到一个仍可通行的格子中心，再沿新路线走。如果已进入原来的下一格，就从该格继续规划。否则会尝试退到上一格。打开 `diagonal` 可走对角线，两侧相邻格须可通行。每步使用扫掠碰撞盒推进。在通路恢复之前，代理会进入 `Waiting`，到达目的地时触发 `reached(cell)`。

用 `occupies-cell(cell)` 查询碰撞盒是否与目标格重叠，以安排门、推箱或临时障碍的启用时机。运行 `bazel run //examples/beacon-relay:play_gate_dispatch`，派出快递车并关闸。车在闸门外时会改走旁路，车身与闸门格重叠时，关闸会等待它通过。 [Gate Dispatch 示例](../examples/beacon-relay/gate-dispatch.xr) · [组件源码](../crates/xrack/ui/game2d.xr)

#### 2D 窄道通行协调

从 `xrack/ui/game2d.xr` 导入 `TileTrafficGate2D`。用 `mask` 标记共享通道，正值表示通道格，索引与地图一致。相互冲突的路段使用同一个通道实例，独立通道可各用一个实例。给每个代理一个稳定的字符串标识。

```xr
allow-transition(source, target) => {
    !passage.covers(target) || passage.request("blue")
}
```

`TileNavigationAgent2D.allow-transition(source, target)` 在开始一段移动前查询许可，默认许可。申请被拒时，`waiting-for-transit` 为真，代理在当前格等待。已经开始的路段继续完成。通道按申请顺序授予通行权，同一个标识可在等待时反复查询。读 `holder` 和 `waiting-count` 可显示通行方和等候数量。

代理整个移出通道后调用 `release(actor)`，通行权会立即交给队首。取消排队可调用 `withdraw(actor)`。让角色在通道外等候，并给对向来车留出出口。运行 `bazel run //examples/beacon-relay:play_crossing_shift`，可用两辆快递车验证窄道交接。 [Crossing Shift 示例](../examples/beacon-relay/crossing-shift.xr) · [组件源码](../crates/xrack/ui/game2d.xr)

#### 2D 图块地图局部避让

从 `xrack/ui/game2d.xr` 导入 `TileCrowdSteering2D`、`TileCrowdActor2D` 和 `TileCrowdMove2D`。把同一份 `tiles`、`map-columns`、`tile-width`、`tile-height` 和 `blocking` 绑定给地图与避让组件。在固定步里提交各角色的地图局部位置、像素每秒的期望速度和碰撞半径。调用 `plan(actors, seconds)` 后，用返回速度乘以步长，同步推进全部角色。

角色间距沿用 3D 的相对运动检查，输入顺序决定本步的协商顺序。图块碰撞则沿实际移动线段检测，按角色半径扩大实体图块的边界，避免斜向穿过墙角。`margin` 用像素表示角色之间的额外距离，`lookahead` 用秒表示提前选方向的时间。返回值的 `diverted` 表示本步调整了期望速度。地图边缘需要实体图块阻挡时，应在 `tiles` 中声明它们。

运行 `bazel run //examples/beacon-relay:play_aisle_crossing`，或在 VS Code 打开示例。发车后两辆小车会在图块仓库里通过交叉路口，也可切换为迎面通行。 [Aisle Crossing 示例](../examples/beacon-relay/aisle-crossing.xr)

#### 2D 图块角色

`Tiles2D.contact-cell(tiles, columns, tile-width, tile-height, center, half-size, face, blocking)` 查询正好贴住盒子指定面的阻挡图块，返回行优先索引，无接触时返回 `-1`。例如用 `Vector2D.new(0px, 1px)` 查脚下的地板，盒子静止时也可以查询。仅角点相碰时没有接触。

从 `xrack/ui/game2d.xr` 导入 `TileCharacter2D`，把同一份 `tiles`、`map-columns`、`tile-width` 和 `tile-height` 绑定给角色与 `TileMap2D`。`position` 是地图局部坐标中的盒子中心。用 `body-width`、`body-height` 配置碰撞盒，直接添加子元素绘制角色。`blocking` 默认是 `[1]`。

在 `GameClock.step` 里调用 `actor.step(delta, horizontal, jump)`。`horizontal` 是 `-1` 到 `1` 的移动强度，收到跳跃按下事件时为当前步的 `jump` 传入 `true`。`speed`、`jump-speed` 和 `max-fall-speed` 的数值单位为像素每秒，`gravity` 为像素每秒平方。

`jump-buffer-seconds` 会在空中保留一次跳跃输入，窗口内接地后，下一步才会消耗请求并起跳。`coyote-seconds` 允许角色刚离开图块或移动平台时仍能起跳。两个属性均默认 `0`，按传给 `step` 的模拟秒数计时。`jump-pending` 表示还有请求等待接地，`jump-count` 记录实际起跳次数。`jumped()` 在该步移动提交后触发。主动穿过平台或传送会清除等待请求与离地宽限，传送也会将起跳计数归零。

`on-floor` 和 `floor-cell` 可随位置更新，`hit-wall` 和 `hit-ceiling` 记录最近一次步进。角色从空中落到地板时触发一次 `landed(cell)`。`teleport(destination)` 重置速度和碰撞标记，目的地应位于空闲空间。

给 `TileCharacter2D` 配置 `one-way: [2]` 即可把第 2 帧图块当作单向平台。`on-one-way` 表示角色由单向顶面承托。此时调用 `drop-through()` 会返回 `true` 并开始下落，`drop-speed` 是起始下落速度，默认每秒 `88px`。`dropping` 表示正在忽略刚离开的平台行。角色仍可落到更低的单向平台或实体地板，落地后按原规则触发 `landed(cell)`。

在 VS Code 中预览 Ledge Hop，或运行 `bazel run //examples/beacon-relay:play_ledge_hop`。用 **← / →** 移动、**↑** 从下方跳上蓝色平台、**↓** 或 **Drop** 按钮主动穿下。越过实体路障后，`Area2D` 感应终点。 [Ledge Hop 示例](../examples/beacon-relay/ledge-hop.xr) · [标准模块源码](../crates/xrack/ui/game2d.xr)

#### 2D 贴墙滑落与蹬墙跳

给 `TileCharacter2D.wall-slide-speed` 设置正值可限制贴墙下滑速度。角色在空中下落时，按住朝向实体墙的一侧即可滑落。用 `wall-sliding` 驱动滑落动画，用 `wall-side` 读取接触方向，`-1` 为左墙，`1` 为右墙，`0` 为无侧面接触或已落地。

用 `wall-jump-speed` 配置蹬墙时的水平离墙速度，竖直速度沿用 `jump-speed`。蹬墙和普通跳跃共用按键与跳跃缓冲，站在地面时先执行普通跳跃。`wall-jump-lock-seconds` 控制短暂保留离墙速度的时长，默认 0.12 秒，在固定步边界恢复方向输入。解决本步碰撞并更新计数后，先触发 `wall-jumped(side)`，再触发通用的 `jumped()`。滑落和蹬墙的默认速度均为 0，可独立开启。

在 **Wall Relay** 里，用 **← / →** 和 **↑** 从两侧墙面交替起跳，抵达上方信标。点击 **Practice route** 可以看角色沿相同的碰撞和跳跃规则完成关卡。 [示例](../examples/beacon-relay/wall-relay.xr)

```sh
bazel run //examples/beacon-relay:play_wall_relay
```

#### 2D 梯子与多层平台

从 `xrack/ui/game2d.xr` 导入 `Ladder2D` 和 `TileCharacter2D`。每架梯子设置唯一的 `ladder-id`，用地图局部坐标指定 `position`、`ladder-width` 和 `ladder-height`。把梯子的 `region: LadderRegion2D` 放入角色的 `ladders`。区域的上下边界对应角色脚底停靠的高度。

在固定步调用 `actor.step-axis(seconds, horizontal, vertical, jump)`。当角色中心位于梯子横向范围内、脚底进入攀爬区时，可以用负值向上爬、正值向下爬。`climb-speed` 默认每秒 `110px`。`climbing` 和 `climbing-ladder` 可驱动动作和状态显示。松开方向后停在梯子上，横向走开或按跳跃会松手。跳离后继续按住原来的攀爬方向会保持脱离，松开方向或离开区域后可重新抓梯。

攀爬时可以经过梯子范围内的单向平台，实体图块仍会阻挡角色。当角色在梯子尽头踩到地面时会回到正常行走状态。原有的 `step(seconds, horizontal, jump)` 用零竖直输入执行同一步进。

运行 `bazel run --config=vsix //examples/beacon-relay:play_relay_shaft`，或在 VS Code 打开示例。点一下地图后可用方向键，也可以直接用界面按钮。先爬到中层，再打开竖井的舱盖去修复信标。主梯也能从上层穿过中层单向平台直接下到底层。 [Relay Shaft 示例](../examples/beacon-relay/relay-shaft.xr)

#### 2D 平台寻路 PlatformNavigator2D

从 `xrack/ui/platform_navigation.xr` 导入 `PlatformNavigator2D`、`PlatformMotionProfile2D` 和 `PlatformRouteMotion2D`。把角色的图块、碰撞盒尺寸、梯子范围和运动参数绑定给寻路器。`plan(from: point2d, destination: point2d) -> PlatformRoute2D` 接受两个站立时的角色中心坐标，自动从实体图块、单向平台和梯子附近采样停靠点。它用一个隐藏的 `TileCharacter2D` 试走、起跳、攀爬和主动穿下单向平台。只有角色实际到达另一停靠点的动作才会进入有向图。

`found` 表示找到了一条路线。`legs` 的每一项给出 `kind`、`destination` 和实际通过所需的 `ticks`。每个固定步用 `PlatformRouteMotion2D.input(position, destination, kind, profile, seconds, first)` 生成控制量，并用同一份参数和步长调用角色的 `step-axis`。第一步需要按返回值执行跳跃或 `drop-through()`。攀爬到梯子中段的停靠点后调用 `release-ladder()`，角色就能站上这一层。碰撞地图或运动参数改变后重新规划。

规划支持最多 4096 个图块、32 架梯子、32 条货梯连接和 256 个停靠点。停靠点来自静态图块地面。可用 `max-leg-ticks` 限制行走、跳跃、登梯、离梯等动作各自的模拟步数。`plan()` 可在一次回调中完成规划。需要在规划期间响应输入时，使用下面的分帧接口。

在 VS Code 预览 **Platform Courier**，或运行 `bazel run --config=vsix //examples/beacon-relay:play_platform_courier`。点 **Send to relay** 让信使跳过缺口、攀梯送达。规划期间可以换目标、安装桥板或堵住梯道，示例会按新条件重新计算。 [Platform Courier 示例](../examples/beacon-relay/platform-courier.xr)

#### 2D 平台寻路的分帧规划

`begin-plan(from: point2d, destination: point2d) -> int` 冻结当前图块、梯子、货梯连接和角色参数，并返回请求票据。用 `advance-plan(ticket: int, budget: int) -> bool` 推进当前请求。预算按处理单元计数，每次最多 1024 个单元，每个单元检查一个候选停靠点、一条候选连线或一条货梯连接。最后一次处理会求解完整的有向图。示例用独立的 `GameClock`，每帧至多推进一次，预算默认是 64。

`planning` 表示请求正在推进。`plan-state: PlatformPlanState2D` 可以区分 `Ready`、`Unreachable`、`Cancelled` 和 `Invalidated`。完成后用 `result(ticket: int) -> PlatformRoute2D` 取路线。新请求会替换上一张票据，`cancel-plan(ticket: int) -> bool` 可取消当前请求。调用方可在编辑世界时递增 `world-revision` 来提前失效请求。发布和取用路线时也会比较地图内容，因此原地修改图块而没有更新版本号，旧路线仍会失效。

#### 2D 平台寻路中的货梯

给 `PlatformNavigator2D.lift-links` 绑定 `[PlatformLiftLink2D]`。每条连接用 `from` 和 `to` 指定两端站在地板上的角色中心，用 `from-platform` 和 `to-platform` 指定同一台 `MovingPlatform2D` 在两端的左上角。角色脚底与货梯顶面要齐平。设置 `id`、`width`、`travel-ticks` 和 `enabled`，用 `two-way` 指定是否验证反向通行。寻路器用和角色相同的图块碰撞检查登梯、整段承托和离梯。头部被阻挡或中途失去承托时，这条连接不可用。

路线里的 `PlatformLegKind2D::Lift(trip)` 持有所需的货梯 ID、两端位置和实测登梯步数。先让空梯到 `trip.departure`，角色在地板上等候。随后每个固定步调用 `PlatformRouteMotion2D.lift-frame(trip, destination, position, tick, profile, seconds)`，先移动货梯，再按 `horizontal` 推进角色。有载移动期间可用 `passenger(platform, width, body-height)` 检查实际承托位置。角色踏上目的地地板后才继续下一段。路线的步数包含登梯、载客移动和离梯，空梯从当前位置赶来的时间由应用计入等候。

在 **Platform Courier** 堵住梯道，再点 **Enable lift**。信使走到下层呼梯点，空梯从上层返回，信使登梯后升到上层完成配送。停用货梯后再从下层发车可验证重新规划。 [可玩示例](../examples/beacon-relay/platform-courier.xr) · [货梯连接实现](../crates/xrack/ui/platform_navigation.xr)

#### 2D 移动平台

`MovingPlatform2D` 用地图局部坐标中的左上角 `position`、`platform-width` 和 `platform-height` 绘制平台，并通过 `surface: PlatformTop2D` 发布它的单向顶面。每个平台应设置唯一的 `platform-id`。把一个或多个平台的 `surface` 放进 `TileCharacter2D.moving-platforms`，角色就能落在这些顶面上。

```xr
lift := MovingPlatform2D {
    platform-id: "lift"; position: Point2D.new(250px, 192px); platform-width: 82px;
}
worker := TileCharacter2D {
    moving-platforms <- [lift.surface];
    inherit-platform-velocity: true;
}
```

在同一个 `GameClock.step` 中先调用 `lift.move-to(next-position)`，再调用 `worker.step(delta, horizontal, jump)`。角色用平台上一位置和当前位置检查扫掠。站在平台上时，先用平台的位移做图块扫掠，再应用角色自己的运动，因此实体墙和顶板也会限制携带位移。重新摆放平台用 `lift.teleport(destination)`。

`supporting-platform` 返回当前支撑平台的 ID。由移动顶面承托时 `on-floor` 为真，`floor-cell` 为 `-1`，落到移动平台时同样会触发 `landed(-1)`。跳起或调用 `drop-through()` 会脱离平台；主动下落只忽略当前支撑的平台，仍可落到另一平台或图块地板。

`inherit-platform-velocity` 默认关闭。开启后，起跳会保留上一物理步中平台实际带动角色的水平和向上速度，走离平台时保留离台那一步的带动速度。速度可以与空中输入叠加。主动穿下平台时只保留水平速度。撞墙或撞顶时清除对应分量，落地、攀梯或瞬移时清除整段惯性。

在 **Cargo Lift** 中，走到货梯旁，按 **↑** 跳上，再按 **E** 或 **Raise lift** 升到上层信标。原生入口是 `bazel run //examples/beacon-relay:play_cargo_lift`。 [Cargo Lift 示例](../examples/beacon-relay/cargo-lift.xr) · [移动平台源码](../crates/xrack/ui/game2d.xr)

运行 `bazel run //examples/beacon-relay:play_dock_hop`，或在 VS Code 打开示例。先点 **Board ferry**，切换 **Platform inertia** 再按 **Jump** 可以对比腾空时的水平位移。用 **Drop test** 从空中接近移动渡板，在接地前按 **Jump** 可以试跳跃缓冲。 [Dock Hop 示例](../examples/beacon-relay/dock-hop.xr)

#### 2D 感应区

`Area2D` 用自身的布局矩形定义感应区，可以像普通元素一样平移、缩放和旋转。同一窗口或 `Camera2D` 世界内，相机裁剪之外的感应区也参与重叠检测。不同 `Camera2D` 世界各自检测。边缘接触时保持分离，实际区域重叠才触发进入事件。

```xr
pickup := Area2D {
    x: 80px; y: 48px; width: 16px; height: 16px;
    area-tag: "beacon";
    collision-layer: 2;
    collision-mask: 1;
    area-entered(other, handle) => {
        if other == "rover" { root.beacons += 1; }
    }
}
```

`collision-layer` 和 `collision-mask` 是 32 位非负位掩码，默认都是 `1`。接收方启用 `monitoring`、对方启用 `monitorable`，且接收掩码与对方所在层有交集时，才会跟踪这对感应区。`monitoring` 和 `monitorable` 默认均为 `true`。按接受的布局帧比较重叠状态，触发 `area-entered(other: string, handle: int)` 和 `area-exited(other: string, handle: int)`。`other` 取对方的 `area-tag` 或声明 ID。`handle` 标识对方的挂载实例，可区分标签相同的对象。停用监控或改变掩码会结束已有重叠。目标卸载后，仍在场景中的接收方会收到退出事件。 [信标拾取示例](../examples/beacon-relay/relay.xr)

#### 2D 游戏相机

`Camera2D` 是一个带矩形裁剪的视口。子控件的 `x`、`y` 和尺寸使用世界坐标，视口本身的 `x`、`y` 和尺寸沿用界面布局。`for` 生成的重复项也使用世界坐标，绘制和命中随镜头移动。HUD 和按钮可以放在视口外，与相机内容并列。`center: point2d` 指定镜头所跟随的世界点，默认在视口的中点。`zoom: float` 默认为 `1`，有效范围为 0.01 到 256。`rotation: float` 使用角度，正值顺时针转动镜头。

同时设置 `limit-min` 和 `limit-max` 可在世界坐标里限制相机。相机按缩放和旋转后的可见范围约束中心。视口某一轴大于限制区间时，该轴居中。只读 `screen-center` 返回实际采用的世界中心点。

`camera.map-to-world(point, fallback?)` 把视口局部坐标还原成世界坐标。`camera.map-from-world(point, fallback?)` 做反向投影，结果可以在视口之外。两者读取已提交的布局，相机隐藏或尚未布局时返回 `fallback`，其默认值是原点。视口的裁剪也会应用到鼠标和触摸命中。Beacon Relay 的 **Follow rover** 将相机绑定到小车，**Show full map** 切回全图。 [相机跟随示例](../examples/beacon-relay/relay.xr)

#### 2D 跟随缓动与镜头震动

从 `xrack/ui/game2d.xr` 导入 `FollowCamera2D`，将 `target` 绑定到角色的世界位置，再把 `rig.center` 绑定到 `Camera2D.center`。在每次 `GameClock.step` 更新角色后，调用 `rig.advance(delta)`。视口仍负责应用边界、缩放与旋转，`screen-center` 可读出约束后的实际中心。

`dead-zone` 指定镜头两轴不响应的半宽和半高。跟随点越出该区域时，镜头逐步追向最近的边界。`half-life` 默认 `0.12` 秒，经过一个半衰期时会消除一半剩余位移。`velocity` 是世界坐标中的每秒位移，用 `look-ahead` 指定提前观察的秒数，用 `look-ahead-limit` 限制两轴前移距离。`look-ahead` 默认为 0。

调用 `shake(magnitude, seconds)` 可以在游戏事件发生时触发一次逐渐衰减的镜头震动，幅度使用世界坐标中的逻辑像素。`shake-seed` 控制可重放的采样，`shake-offset` 与 `follow-center` 可分别读取。`snap()` 立即对准目标并清除震动、重置采样序列，适合重开关卡或回放。Ledge Hop 在落地和抵达信标时触发震动，同时用角色横向速度推动镜头前移。 [Ledge Hop 示例](../examples/beacon-relay/ledge-hop.xr) · [标准模块源码](../crates/xrack/ui/game2d.xr)

#### 2D 与 3D 镜头序列 GameCameraSequence

从 `xrack/ui/camera_sequence.xr` 导入 `GameCameraSequence`、`CameraSequenceKey`、`CameraSequencePose`、`CameraSequenceCurve` 和 `CameraSequenceEnd`。每个关键帧的 `pose` 包含 `Camera2D` 的 `center`、`zoom`、`rotation`，以及 `Camera3D` 的 `position`、`orientation`、`field-of-view`。2D 旋转使用度数，3D 使用四元数的最短弧插值。`curve` 描述**进入该帧**的方式，`Cut` 保持上一帧直到切换，`Linear` 匀速插值，`Smooth` 在两端缓入缓出。只使用其中一种视口时，可忽略另一种姿态的输出。

`start(keys: [CameraSequenceKey]) -> bool` 复制并校验 2 至 256 帧。首帧必须是 tick 0，后续 tick 必须严格递增。位置、2D 角度和缩放必须有限，缩放为正，3D 视野角范围为 1 到 179 度。活动期间或输入无效时，`start` 返回 `false`，保留现有进度和姿态。播放后编辑源列表，改动在下次启动时生效。在 `GameClock.step` 调用 `advance(1)`，也可从回放传入多个 tick。只读 `tick`、`duration`、`key-index`、`progress` 和 `pose` 提供播放位置。

每个非空 `cue` 在抵达关键帧时触发一次 `cue(name: string, tick: int)`，包括 tick 0。一次 `advance` 跨过多个关键帧时按时间顺序交付，回调中可以读到对应关键帧的姿态。`pause()` 冻结时钟并保留镜头控制，`resume()` 继续。如果提示回调暂停，剩余 tick 由调用方在恢复后决定是否再次传入。`skip()` 移至末帧并跳过其余提示，`cancel()` 保留当前播放位置。结束时清除 `active`，再发出 `ended(reason: CameraSequenceEnd)`，原因依次对应 `Completed`、`Skipped`、`Cancelled`。游戏可按 `active` 在 `pose` 与玩家镜头之间切换控制权。

**Survey Reel** 在左侧地图和右侧地形上播放同一轨道。点 **Play reel** 看双视口运镜，**Pause** 冻结，**Skip** 或 **Cancel** 把镜头还给玩家，再点 **Move rover** 移动。示例也可直接打开 VS Code 预览。 [组件源码](../crates/xrack/ui/camera_sequence.xr) · [Survey Reel 示例](../examples/beacon-relay/survey-reel.xr)

```sh
bazel run --config=vsix //examples/beacon-relay:play_survey_reel
```

Android 导航示例的 **Open images** 通过设备截图核对 PNG 图集的裁剪和尺寸适配，以及 GIF 首末帧和完成回调。设备回归目标为 `//examples/android:images_ui_test`。[Android 示例](../examples/android/guide.zh-CN.md#图像和-gif-回归)

`Path` 的 `commands` 接受 SVG 路径字符串，包括相对坐标、直线、曲线、弧线和闭合。可以用 `fill`、`stroke`、`stroke-width` 设置外观，用 `viewbox-x`、`viewbox-y`、`viewbox-width`、`viewbox-height` 和 `fit` 控制适配。默认以非零环绕规则填充并使用 `contain`。 可选的 `fill-even-odd` 使用奇偶填充规则。描边可配置 `stroke-line-cap`、`stroke-line-join`、`stroke-miter-limit`、`stroke-dashes` 和 `stroke-dash-offset`。虚线数组使用非负的整数逻辑像素，至少有一个正值。

生成的 Rust API：

```rust
let mut ui = Counter::new();
ui.set_count(4);
assert_eq!(ui.get_doubled(), 8);
ui.invoke_increment(2);
ui.dispatch("add", "clicked");
let scene = ui.render();
```

### 3D 图表

`charts3d.xr` 在 `SceneView3D` 上提供 `Bars3D`、`Scatter3D` 和 `Surface3D`。将 `charts3d.xr` 和 `camera3d.xr` 一起放入工程的 UI 目录，从 `.xr` 按相对路径导入。Bazel 工程在 `xr_ui_library.sources` 中声明两个模块。

```xr
import { Bars3D, ChartAxis3D, ChartPoint3D, ChartSeries3D } from "charts3d.xr";

Bars3D {
    width: 440px; height: 300px;
    x-axis: ChartAxis3D { title: "季度", minimum: 0, maximum: 0, segments: 0, labels: ["Q1", "Q2"] };
    y-axis: ChartAxis3D { title: "差额", minimum: -3, maximum: 8, segments: 4, labels: [] };
    series: [ChartSeries3D { id: "sales", name: "销售", color: #57ceb2, points: [
        ChartPoint3D { id: "q1", x: 0, y: 6, z: 0, label: "第一季度" },
        ChartPoint3D { id: "q2", x: 1, y: -2, z: 0, label: "第二季度" },
    ] }];
}
```

- `Bars3D.series` 与 `Scatter3D.series` 接收 `[ChartSeries3D]`。点坐标由 `ChartPoint3D.x/y/z` 提供。柱状图沿 X 按系列分组，Y 轴以可见的零基准为起点，支持负值。散点可以配置 `marker-size` 和 `marker-mesh`。`series <- root.data` 响应属性和模型编辑。
- 三轴用 `x-axis`、`y-axis`、`z-axis` 配置标题、范围和网格标签。有效的 `minimum < maximum` 指定范围，否则按数据自动取值。`labels` 为类目轴标签，从 0 开始对应各个类目。数值轴用 `segments` 设置段数。`show-axes`、`show-grid` 和 `axis-color` 控制视觉样式。
- `Surface3D.series` 接收 `[SurfaceSeries3D]`。每个系列给出 `columns` 和 `[SurfacePoint3D]`，样本 `position` 按行优先排列，列沿 X 增加、行沿 Z 增加，Y 为高度。至少两行两列，形状完整时自动生成索引三角形。`wireframe` 可查看网格。曲面采用样本的世界坐标比例。
- 默认支持拖动绕视、滚轮或捏合缩放和点击拾取。`point-picked(series-id: string, series-name: string, point: ChartPoint3D)` 返回柱或散点的原始数据。`surface-picked(series-id: string, series-name: string, hit: hit3d)` 返回曲面的命中位置。通用 `picked(hit: hit3d)` 也会报告空白处点击，可用来清空详情面板。
- `selected-id` 控制高亮，`Chart3D.item-id(series-id, point-id)` 与 `Chart3D.surface-id(series-id)` 构造对应 ID。系列 ID 在图表内唯一，点 ID 在所属系列内唯一。`show-legend` 控制系列图例。可从回调调用 `select-at(point: point2d)`，或调用 `reset-camera()` 恢复默认角度和距离。
- Rust AOT 和解释器走同一套模型与拾取。运行 `bazel run //examples/charts:charts3d`，或在 VS Code 实时预览 [3D 图表图库](../examples/charts/charts3d.xr)。

### CustomItem

在 Rust 应用初始化时用 `register_custom_item_factory` 注册构造函数，并在 UI 线程保留注册对象。随后在 `.xr` 里声明对应的 `CustomItem`。Rust AOT 和解释器会按元素创建独立的 Rust 对象，场景和布局更新会沿用该对象。无状态实现也可以通过 `register_custom_item` 注册一个共享对象。

```xr
meter := CustomItem {
    implementation: "level-meter";
    data <- root.level-text;
    accessible-name: "Level meter";
    clicked => { root.reset(); }
}
```

```rust
use xrack::{
    Color, CustomItem, CustomItemContext, CustomItemData, CustomItemDrawing,
    CustomItemRect, register_custom_item_factory,
};

struct LevelMeter;

impl CustomItem for LevelMeter {
    fn measure(&self, _: CustomItemData<'_>, _: [f32; 2]) -> [f32; 2] {
        [150.0, 28.0]
    }

    fn paint(&self, ctx: CustomItemContext<'_>, out: &mut Vec<CustomItemDrawing>) {
        let bounds = ctx.placement.bounds;
        out.push(CustomItemDrawing::Fill { bounds, color: Color(0x202a35ff) });
        let level = ctx.state.data.parse::<f32>().unwrap_or(0.0).clamp(0.0, 1.0);
        out.push(CustomItemDrawing::Fill {
            bounds: CustomItemRect::new(0.0, 0.0, bounds.width * level, bounds.height),
            color: Color(0x33cc77ff),
        });
    }
}

let _meter = register_custom_item_factory("level-meter", || LevelMeter)?;
```

- `measure` 提供首选尺寸，`baseline` 提供文字基线，`arrange` 可以调整子项的局部位置，子项显式声明的锚点随后应用。`contains` 定义局部命中形状，按下和捕获期间的 `inside` 共用该判定。
- 绘制使用矩形、折线、多边形、图像和文字命令。实例上下文提供局部可见范围、布置边界和实例 ID。在 `changed` 中可观测挂载、位置或可见范围变化和卸载。列表中使用命名组件作 delegate 可为每行创建自己的控件实例。
- Rust `event_mut` 可在独立实例上处理指针、键盘、滚轮、焦点和激活事件，`changed_mut` 可在生命周期回调中更新 Rust 字段。共享对象沿用 `event` 和 `changed`。组件可用 `pointer-event`、`key-pressed`、`scroll-event` 和 `clicked` 绑定自己的行为。可聚焦的按钮角色也支持键盘和无障碍激活。`role` 可声明图像或分组角色。
- 数据和 `revision` 可通过 `.xr` 绑定更新。`update_effects` 声明这次属性变更是否需要布局，默认重新布局。Rust 状态变化时，用 `ctx.request_update(CustomItemUpdate::Paint)` 请求只重绘，用 `Layout` 请求重新测量和布置。可以保留 `ctx.updater()` 从同一 UI 线程稍后调度更新。

运行 `bazel run //examples/layout:layout -- --native-item` 体验 Rust 注册的原生控件，点击或使用键盘调整读数。

### PDF 预览

`xrack::pdf::PdfDocument` 可以从路径或字节打开 PDF。一个文档可反复查询页数和尺寸，渲染任意一页。`page_size(index)` 返回考虑原始页面旋转后的 PDF 点数。`render_page(index, [width, height])` 返回指定像素尺寸的 RGBA 图像，`render_image()` 返回可以交给普通 `Image` 的值。页号从 0 开始。加密文档可通过 `from_bytes_with_password()` 打开。`page_text()` 提供解码后的文字、字节范围及对应的页面坐标，`outline()` 和 `page_links()` 提供目录及页内链接数据。

从 `ui/pdf.xr` 导入 `PdfView`。将 `document-id` 和 `page-count` 接到宿主的文档状态，每次更换文档时使用新的 `document-id`。`page-index` 和 `zoom` 可双向绑定。`previous-page()` 和 `next-page()` 切换页面，缩放范围为 0.25 到 4 倍。放大后可以滚动查看页面。

当前页或缩放变化时，`page-requested(document, page, zoom)` 会通知宿主。应用可以在后台打开和栅格化 PDF，再交回 `accept-page(document, page, zoom, width, height, image, error)`。其中 `width` 和 `height` 是缩放前的页面尺寸，按 `1` PDF 点对应 `1px` 传入。控件只接受当前文档、页号和缩放对应的结果。`rendering` 和 `render-error` 可绑定到加载指示器和错误提示。

原生应用可用 `PdfSession` 打开 PDF 并接收后台结果。`set_pages()` 和 `set_tiles()` 分别提交整页或区域请求，每次替换当前请求集合。工作线程在交付前检查请求是否仍然有效，界面收到后按文档、页号、像素尺寸和区域再次核对。整页和瓦片共用 64 MiB 的 RGBA 像素缓存。`search()` 逐页查找解码出的文字，在可见页渲染请求之间推进。结果从工作线程交付，应用可以用 `upgrade_in_event_loop()` 更新界面。

`PdfMultiPageView` 提供连续滚动视口。宿主用 `PdfPageLayout` 从实际页面尺寸计算文档范围和可见页。可以用 `set-page()` 交付整页图片，或传入空图片保留纸面及指针区域，再用 `set-tile(key, x, y, width, height, bitmap)` 提交局部图像。`x`、`y`、`width` 和 `height` 是瓦片在文档中的逻辑位置和尺寸。将 `PdfDocument::render_tile_image()` 的结果传给 `bitmap`，相邻瓦片的插值会使用各自保留的邻边像素。离开视口可用 `remove-tile(key)` 移除图像。搜索结果通过 `set-highlight()` 高亮，并用 `scroll-to()` 移到命中位置。

`PdfDocument::render_region_image(index, page_pixels, [x, y, width, height])` 按完整页面的目标像素尺寸计算比例，并直接栅格化指定的左上角像素区域。连续阅读示例默认按 1024 × 1024 设备像素划分瓦片，小页面保留在一张图内。原生示例接受 `--tile-edge 512`、`--tile-edge 768` 或 `--tile-edge 1024`，可用同一份文档对照首块、整屏和回滚性能。与视口相交的瓦片优先请求，邻接边各多采样 1 个像素。页面按逻辑尺寸布局，链接和文字选区使用同一套页内坐标。缩放或设备倍率变化时，每块新瓦片就绪后替换自己覆盖的区域。其余区域继续用旧倍率的瓦片。裁下的旧瓦片片段共享原图和 GPU 纹理，渲染失败的区域继续显示可用的旧图。单页 `PdfView` 仍通过 `render_image()` 接收长边不超过 4096 像素的整页预览。

后台会为视口中新出现的区域先返回一块清晰瓦片，再合并同页、同倍率且能填满矩形的相邻缺失瓦片。每组最多四块，合并区域最多 2050 × 2050 像素的面积。同批瓦片以独立采样窗口共享像素存储和 GPU 纹理。CPU 缓存按底层存储计费，同一存储上的瓦片一起淘汰。原生查看器按靠近视口中心及滚动方向的顺序请求，界面每次最多合并两批结果。PDF 瓦片离开画面后有独立的 32 MiB GPU 纹理预算，最多保留 24 个渲染帧。搜索和选字共享最多 512 页、16 MiB 的文本缓存，打开其他文档时会清空。

查看器通过 `set_tiles_with_prefetch()` 沿移动方向预取最多两块未进入视口的瓦片。后台连续空闲约 12 ms 后才会预取，仅填充现有的 64 MiB 像素缓存，且不会驱逐视口正在请求的图块。下一次视口变化会替换尚未开始的预取。后台的 Hayro 缓存会在同页的连续栅格化之间复用，切页时重建，同一页最多复用 24 次栅格化。

连续两次可见请求变化相隔不到 80 ms 时，后台临时把合批上限降到两块，推迟预取，并优先交付新视口的第一块。已经开始的 Hayro 调用结束后才会检查新请求，过期结果不进入像素缓存。UI 按页归并同批结果，只对旧图做一次裁切。整批已经覆盖可见区域时直接替换。

原生查看器用 `open_deferred_outline()` 先交付页尺寸，再把目录交给后台处理。第一批可见页面的渲染结果先交付，目录返回时才启用目录按钮。使用 `XRACK_PROFILE_PDF=1` 可记录 PDF 文件读取、页面解析、尺寸收集、排队、栅格化、界面提交和纹理上传调用的时间。上传日志记录 CPU 调用耗时和字节数。栅格化日志分别记录 Hayro 解释与命令生成、Vello 像素绘制和 Alpha 转换。macOS 实窗诊断可传入 `--profile-present --profile-gpu`。探针在绘制后从窗口纹理拷贝一个像素，用同一帧编号异步记录 GPU 依赖完成和实际呈现。

原生示例默认即时提交。传入 `--frame-coalesce` 可试用按显示节拍提交。启用时，首块可见瓦片立即交付，后续已到达的瓦片在帧回调里一起更新，过期请求会在视口更新时清掉。帧回调执行时宿主已经取得当前 drawable，当前帧直接包含这些更新，动画仍在运行或回调产生待处理状态时会继续安排下一帧。

macOS 的 Metal 窗口接受 `XRACK_METAL_FRAME_LATENCY=1` 或 `2`，可对照两张和三张 drawable。使用 PDF 示例的 `--profile-present --profile-gpu` 可对应同一诊断帧的 drawable 获取、GPU 依赖完成和实际呈现时间。

查看器的目录和链接使用 `PdfSession` 交付的文档大纲与页面链接数据。`PdfDestination::Location` 保留内部链接显式指定的页内坐标和缩放，并转换旋转后的页面坐标。示例在跳转前记录阅读位置，点击「返回」恢复原滚动位置和缩放。桌面示例将 HTTP 和 HTTPS 外链交给系统默认浏览器处理。

启用 `PdfMultiPageView.interactive` 后，`page-pointer(page, event)` 提供页内指针事件。桌面示例按需提取选区涉及的页文本，可以跨可见页拖选文字，并用「复制所选文字」写入系统剪贴板。选区可用 `clear-selection()` 和 `add-selection()` 绘制。使用 `set-selection-box(key, x, y, width, height)` 和 `remove-selection-box(key)` 可按键更新单个高亮框。查看器只更新变化的可见高亮，拖选结束或复制时组装全文。搜索高亮独立更新。搜索和选字依赖文档中可解码的文本。

运行 `bazel run //examples/pdf_viewer:pdf_viewer` 打开内置的两页样例。样例包含目录、页内跳转和外链。也可以通过文件对话框打开自己的 PDF，或在命令后传入 `-- /path/to/file.pdf`。[PDF 查看器的 .xr 与 Rust 示例](../examples/pdf_viewer)

### Canvas 和统计图表

`canvas.xr` 和 `charts.xr` 随 `xrack` Cargo crate 和 Python wheel 分发。支持标准模块分发的 `xrack-build` 和 Python wheel 可以直接解析 `xrack/ui/canvas.xr` 和 `xrack/ui/charts.xr`。也可以把源文件放到项目中，按相对路径导入。Bazel 工程在 `xr_ui_library.sources` 中声明对应模块。两个模块复用普通 2D 控件和路径绘制，可用于解释器预览和 AOT 应用。 [Cargo 接入](cargo.md#在-cargo-项目中使用图表和-canvas) · [Python 接入](../bindings/python/README.md#charts-and-canvas)

`Canvas` 用 `canvas-width`、`canvas-height` 指定首选尺寸。使用锚点或布局容器时，视口跟随布局确定的实际尺寸。绘制坐标以画布左上角为原点。按 `commands` 顺序合成矩形、椭圆、直线、SVG 路径和文字。用 `Canvas2D` 生成类型化的 `CanvasCommand`。将命令列表绑定到输入状态可自动更新画面，也可用 `:` 初始化可写命令列表，在 .xr 回调中调用 `draw(command)` 追加或用 `clear()` 清空。

```xr
import { Canvas, Canvas2D } from "canvas.xr";

Canvas {
    canvas-width: 260px;
    canvas-height: 100px;
    commands: [
        Canvas2D.rectangle(8px, 8px, 90px, 48px, #93c5fd),
        Canvas2D.line(110px, 50px, 170px, 12px, #0d9488, 3px),
        Canvas2D.text(8px, 64px, "局部坐标", #334155, 14px),
    ];
}
```

#### Canvas 绘制状态和图像

Canvas 可以直接包含普通子组件，例如接收点击的 `TouchArea`。子组件按普通布局和输入规则工作，默认绘制在画布内容上方。像素读回、导出和 `output-texture` 只包含画布绘制内容。

封装 Canvas 时，可以用 `in-out property <[CanvasCommand]> drawing <-> root.commands` 给命令列表声明别名。实例上的 `drawing <- expr` 会持续更新底层 Canvas，即使实例带有子组件。绑定期间通过别名写入也会被编译器拒绝。

在 `VerticalLayout` 等普通容器、`ListView` 或 `GridView` 中可以用 `for row[index] in model: Canvas { ... }` 创建多个画布。每行保留独立的绘制状态和子组件。封装组件的默认子组件和命名插槽都能读取行变量、行下标以及调用方命名元素的属性。事件处理器可以更新调用方属性或调用其回调。重排时，Canvas 和子组件的状态随模型行一起移动。在 `HorizontalLayout` 等布局中，未指定位置的 Canvas 重复项与同级普通子组件一起参与布局，间距由父布局分配。 重复项和普通同级组件重叠时，共用父项的 `z` 顺序。显式指定 `x` 或 `y` 的重复项也按各自的 `z` 绘制。点击按同一顺序从上方的组件开始命中。

在这类模板中，子组件可以用 `<->` 连接调用方的可写属性或可写模型的行字段。连接行字段时，写入跟随原来的模型行，重排后也适用。

`commands <- root.draw-list` 在添加子组件后仍会跟随父侧的命令列表。`replace()` 会替换整个列表，需要用 `commands: ...` 初始化可写存储。`clear()` 清空当前命令模型。

形状的填充和描边可以传入 `brush`，包括纯色和框架提供的线性、径向渐变。用 `rounded-rectangle` 绘制圆角矩形。用 `move-to`、`line-to`、`quadratic-to`、`bezier-to`、`arc-to` 和 `close-path` 拼接类型化路径片段，再交给 `Canvas2D.path`。用 `stroke-style` 配置线帽、连接和斜接限制，`dashed` 配置虚线，`even-odd` 切换填充规则。

`dashed-lengths(command, [Canvas2D.dash(1.5px), Canvas2D.dash(2.5px)], offset)` 接收小数长度。段长和偏移都用逻辑像素。奇数段的序列会重复一次再循环。

`Canvas2D.arc(x, y, radius, start, end, clockwise)` 以圆心和角度生成圆弧，可画整圆。角度以向右的射线为零度，按顺时针方向增加。`append-arc` 先把当前路径连到圆弧起点。`tangent-arc-to(current, corner, end, radius)` 在两段线之间生成相切圆角，`current`、`corner` 和 `end` 使用 `Point2D.new` 构造。

`rect-path` 生成矩形子路径，`rounded-rect-path` 可分别设置水平和垂直圆角半径。`stroke-rect` 以矩形边为中心描边。

`Canvas2D.image(source, x, y, width, height)` 把 `image` 值绘制到目标区域，`image-region` 按源像素裁剪，`image-sampling` 选择图像采样。用 `transformed`、`with-opacity` 和 `clipped` 为命令设置仿射变换、透明度和画布局部矩形裁剪。边框圆角和背景可通过 `canvas-border-radius`、`canvas-background` 设置。

在一个 Canvas 上声明 `output-texture: "preview"`，在另一个 Canvas 用 `Canvas2D.texture("preview", x, y, width, height)` 可以实时绘制它的 GPU 纹理。纹理使用源 Canvas 的本地视口，源组件自身的裁剪范围外为透明。父容器和窗口边界的裁剪作用于窗口中的绘制。同步读回和导出使用 `snapshot-sources` 时，也会应用场景中对应源组件的裁剪。依赖实时纹理的瓦片在窗口的共享渲染阶段更新，其他瓦片可继续在后台绘制和复用。`Canvas2D.image-data(pixels, x, y, width, height)` 使用 `request-image-data` 返回的快照作为图片，可进行裁剪、缩放、变换和混合。

在回调里，可用 `save()`、`restore()` 管理当前状态。平移、旋转、缩放、透明度和裁剪会应用到后续的 `draw()`，并随该命令存入列表。`clip-rect` 和 `clip-path` 使用固定的画布坐标。`clip-local-rect` 和 `clip-local-path` 在设置裁剪时应用当前变换，之后的变换只影响后续绘图。旋转矩形保留四条边。多次裁剪取交集。声明式列表和 `replace(commands)` 使用命令自身的样式。用 `reset-state()` 重置状态栈。

```xr
clicked => {
    drawing.save();
    drawing.translate(20px, 12px);
    drawing.set-opacity(0.7);
    drawing.draw(Canvas2D.image(root.atlas, 0px, 0px, 72px, 64px));
    drawing.restore();
}
```

用 `shear(horizontal, vertical)` 叠加水平或竖直错切。也可以用 `Transform2D.matrix(a, b, c, d, x, y)` 构造任意二维仿射矩阵，再传给 `set-transform` 或 `transform-by`。

只读属性 `available` 表示 Canvas 的绘制上下文已就绪。初始值为 `false`，窗口或预览准备好渲染器后变为 `true`，并调用一次 `available-changed()`。隐藏、零尺寸和后续调整大小都保留该状态。可在回调中提交绘制、读取像素或登记动画帧。

Canvas 首次进入绘制帧时会为有效视口调用绘制回调，视口尺寸变化也会触发。显式固定视口宽高时，改变可见 Canvas 控件的布局尺寸仍会请求重绘当前视口。移动视口会处理已经登记的脏区域，只有偏移变化时会沿用画布里已有的绘制内容。`request-paint()` 将当前视口加入待重绘区域。`request-paint-region(x, y, width, height)` 在内容坐标中登记区域，交付前的请求合并成一个包围矩形。普通 Canvas 的回调接收按 Qt 规则取整后的矩形，包括超出视口的部分。零尺寸 Canvas 也能交付显式请求。绘制帧先调用 `paint-region(region, elapsed-seconds, delta-seconds)`，再调用 `paint(elapsed-seconds, delta-seconds)`。`cancel-paint()` 清掉待处理的显式请求。Canvas 或其祖先隐藏时，初次绘制和显式重绘请求仍能更新画布内容，可在回调中同步读取结果。开启 `animating` 可以每帧更新可见区域，显式请求的脏区域也会合并处理。隐藏期间暂停连续重绘。动画可用 `replace` 或更新既有命令来维持固定的命令数量。

用 `tile-width` 和 `tile-height` 分别设置瓦片的逻辑宽高。任意一轴省略或设为 0 时，该轴取 `tile-size` 的值，两个方向都至少为 1px 时启用瓦片。指定内容尺寸的瓦片 Canvas 在交付时按当前视口裁剪区域，再对齐到内容坐标中的整块瓦片。瓦片和视口保留小数边界，即使只与瓦片相交一小部分，也会交付整块瓦片。边缘瓦片可能延伸到视口之外，完全越界会交付空矩形。屏幕输出始终按可见视口裁剪。 虚拟 Canvas 在 `paint-region` 或 `paint` 中追加的绘制命令只更新命中的瓦片和本次进入视口的新瓦片。即使一条命令跨过瓦片边界，其他瓦片仍保留原内容。瓦片完全滚出时，画布释放绘制回调写入该瓦片的内容。缩小画布内容尺寸也会裁掉超出新边界的瓦片写入。这些区域重新进入有效范围后，等到下一次绘制才会有新的瓦片内容。未显式指定瓦片时，绘制按视口尺寸划分瓦片。绘制回调中变更视口或瓦片大小时，本次绘制仍使用回调开始时的瓦片范围。回调里请求的下一次重绘会使用更新后的视口和瓦片设置。直接设置 `commands` 或调用 `replace()` 仍用于替换整张画布的命令列表。

`request-animation-frame(tag)` 返回进程内唯一的句柄，动画回调通过 `animation-frame(handle, tag, elapsed-seconds, delta-seconds)` 交付。隐藏期间保留待执行的请求。`cancel-animation-frame(handle)` 可以取消当前 Canvas 队列中的回调。已经进入当前批次的回调按原顺序执行。只读的 `animation-timestamp-millis` 是当前批次开始时距 Unix 纪元的毫秒数。同批次的回调读到相同时间戳，首次交付前值为 0。

动画回调优先于同一批次的绘制回调，待重绘区域会保留到 Canvas 再次获得调度。新的重绘请求会合并已有区域。动画回调内部请求重绘时，框架可以在当前窗口提交前继续处理这次绘制。绘制或动画回调中新登记的动画回调在后续帧执行，跨 Canvas 登记也遵循这一规则。命令变化、实时纹理源更新和显式重绘的画面提交后都会触发 `painted()`。视口因缩放倍率、圆角或继承的字体设置重新绘制时，也会在提交后触发通知。Canvas 隐藏、完全透明或完全被裁出窗口时，绘制回调提交的内容会在离屏 GPU 栅格化完成后触发 `painted()`。裁剪判断会考虑旋转后的区域和多层圆角留下的共同区域。等待期间如果组件尺寸、视口尺寸、设备缩放倍率、文字设置或采样的实时纹理版本变化，通知会等到按当前输入完成离屏绘制后再交付。

#### 持续绘图样式

`fill()`、`stroke()`、`fill-rect()`、`stroke-rect()`、`fill-text()` 和 `stroke-text()` 使用当前绘图样式。默认用黑色填充和描边，线宽为 1px，无虚线，字体为 10px sans-serif。默认文本按起始边和字母基线定位。

```xr
drawing.set-fill-style(#2563eb);
drawing.fill-rect(8px, 8px, 40px, 24px);
drawing.save();
drawing.set-fill-style(#ef4444);
drawing.fill-rect(56px, 8px, 40px, 24px);
drawing.restore();
drawing.fill-rect(104px, 8px, 40px, 24px);
```

- `set-fill-style(brush)` 和 `set-stroke-style(brush)` 接收颜色或画刷。用 `set-fill-paint` 和 `set-stroke-paint` 应用 `Canvas2D.linear-paint` 等按画布坐标定义的画刷或图案。
- 用 `set-line-width`、`set-line-cap`、`set-line-join` 和 `set-miter-limit` 设置线型。用 `set-line-dash([Canvas2D.dash-factor(4), Canvas2D.dash-factor(2)])` 和 `set-line-dash-offset` 设置虚线。数值以当前线宽为单位，线宽为 2px 时，倍率 4 对应 8px。奇数长度的列表会重复一遍。传入的列表和 `get-line-dash()` 返回的列表都可独立修改。
- 用 `set-font`、`set-text-align`、`set-text-baseline` 和 `set-shadow(color, blur, x, y)` 配置文字与阴影。只读的 `drawing-style` 可查询当前值，也可把 `drawing-style.font` 传给文字测量。 `Font.family` 可以使用逗号分隔的列表，例如 `"未安装的字体, XRack Demo, sans-serif"`。Canvas 会按顺序尝试可用字体，并为各字素选择支持它的字体。测量、填充、描边和转路径使用相同的顺序。 用 `set-small-caps(true)` 启用小型大写字母。小写字母按缩小的大写字形排版，原有大写字母保持字号。测量、绘制和转路径沿用同一套字形布局，`save()` 和 `restore()` 保存恢复该选项。 `set-font-style(CanvasFontStyle::Oblique)` 选择倾斜字形，也可以选 `Normal` 或 `Italic`。`set-font()` 根据 `Font.italic` 恢复常规或斜体设置。倾斜字形优先由字体提供，直立字体可沿基线合成倾斜。单条文字命令用 `Canvas2D.with-font-style(command, style)` 设置。也可用 `Canvas2D.small-caps(command)` 配置单条文字命令，或在 `CanvasText.width(text, font, true)` 和 `CanvasText.outline(text, font, true)` 中显式启用。
- `set-fill-rule(CanvasFillRule::EvenOdd)` 设置偶奇填充规则，影响 `fill()`、`clip-current()` 和 `contains-point(x, y)`。默认规则是 `NonZero`。
- `contains-point()` 按绘制时的画布坐标命中二次和三次 Bézier 曲线。命中测试包含曲线边界，并按当前填充规则处理重叠轮廓。

`save()` 和 `restore()` 保存与恢复样式及变换、裁剪、透明度和混合模式。每次绘制时，样式随命令一起记录。用 `draw-with-stroke(command)` 可以把当前描边应用到自建命令。直接调用 `draw(command)` 时，命令使用自己的画刷、线型、字体和阴影。用 `reset-state()` 可恢复默认样式并清空状态栈。

`antialiasing` 默认开启。设置 `antialiasing: false` 可以用整像素覆盖绘制图形、文字轮廓和路径裁剪。切换时重新栅格化保留的绘图命令，矩形的圆角和默认内描边保持原有几何。同步读回使用当前设置，异步像素读取和导出沿用请求时的设置。位图内部的采样方式仍由 `set-image-sampling()` 控制。

#### 当前路径

`begin-path()` 开始一条新路径。用 `move-to`、`line-to`、`quadratic-to`、`bezier-to`、`arc`、`arc-to`、`rect`、`rounded-rect`、`ellipse` 和 `close-path` 构建。圆弧角度沿用 XRack 的度数。用 `append-path(svg)` 加入 SVG 子路径，也可以加入 `request-text-path` 返回的文字轮廓。 `ellipse()` 接受负宽高，路径绕向随轴反转。单轴尺寸为零时可描边成线段，两轴为零时将当前点移到指定原点。

已加入的线段固定在画布坐标中。`save()` 和 `restore()` 可以跨不同坐标系连续构建同一条路径。变换切换后的填充、描边、命中查询和裁剪都沿用已有几何。描边的宽度和虚线长度随绘制时的旋转、缩放与错切变换，画刷则使用绘制时的完整变换。手写 `CanvasCommand` 的 `Path` 或 `StrokePath` 命令时，可以用 `path-in-canvas-space: true` 标记已转换到画布坐标的路径，默认按命令的局部坐标读取路径。追加路径时，以当前变换转换新几何，并保持已有线段的画布坐标。`PathGeometry.transform(path, transform, true)` 可以转换延续当前子路径的绝对坐标线段或曲线片段。 局部坐标因缩放而放大时，Canvas 按变换后的绘制坐标检查路径范围。极端变换下，虚线细分超出几何处理预算时会报告绘制错误。

```xr
drawing.begin-path();
drawing.move-to(2px, 2px);
drawing.line-to(10px, 2px);
drawing.save();
drawing.translate(10px, 0px);
drawing.line-to(10px, 10px);
drawing.restore();
drawing.close-path();
drawing.fill-path(#ff0000, false);
```

`fill-path(brush, even-odd)`、`stroke-path(brush, width)` 和 `clip-current-path(even-odd)` 使用当前路径。`is-point-in-current-path(x, y, even-odd)` 在画布坐标中命中测试。`current-path` 返回画布坐标中的 SVG 路径，便于保存或复用。`reset()` 清除当前路径和状态栈，恢复默认绘图状态。对于虚拟画布，它从画布坐标原点擦除一个视口大小的矩形，绘制回调中仍受本次重绘的瓦片范围约束。用 `clear()` 清空整个命令列表。

#### 擦除、混合和虚拟视口

- `Canvas2D.with-blend(command, CanvasBlend::Multiply)` 为单条命令设置混合模式。`set-blend()` 设置后续 `draw()` 的默认模式，由 `save()` 和 `restore()` 一起保存和恢复。混合发生在 Canvas 自己的透明图层。`Copy`、`SourceIn`、`SourceOut`、`DestinationIn` 和 `DestinationAtop` 按图形覆盖区域合成，阴影在自己的绘制区域合成。抗锯齿边缘按覆盖率保留底色。常见纯色绘制直接使用 GPU 混合。复杂画刷使用局部纹理分别保存图形覆盖率和源颜色，并在需要时采样绘制前的目标。`clear-rect()` 把指定区域擦成透明，受当前变换和裁剪影响。矩形的负宽高从给定起点向左或向上延伸，可直接用于反向拖拽。
- `Canvas2D.clipped-path(command, path, even-odd)` 和 `clip-path(path, even-odd)` 使用画布坐标中的 SVG 路径进行裁剪。多次设置状态裁剪取交集。`Canvas2D.is-point-in-path(path, x, y, even-odd)` 可以测试路径填充区，包括偶奇规则或非零绕数规则形成的孔。`Canvas2D.with-shadow(command, color, blur, x, y)` 设置绘图命令的阴影。阴影根据画刷或图像的源 Alpha 生成。偏移和模糊随绘图变换和设备倍率计算。 模糊阴影先与画布合成，前景再使用更新后的底色。裁剪约束模糊后的阴影范围。
- `content-width`、`content-height` 设置逻辑内容尺寸，默认跟随组件布局尺寸。虚拟画布通过 `view-x`、`view-y` 移动可见窗口，支持负坐标和超过内容尺寸的原点。视口部分超出内容时，外侧可见 Canvas 背景或下方内容。视口完全移出内容后，窗口和同步视口读回沿用上一次有效绘制，越界期间的绘制请求不触发 `painted()`。在越界时调整视口尺寸，屏幕会缩放保留的位图。`smooth` 默认开启线性采样，设为 `false` 可切换到最近邻采样。`get-image-data()` 按原位图的设备像素读取。使用实时纹理绘制的画面保留上一次有效绘制取到的像素。按内容坐标进行的读回仍读取当前命令。内容与视口等尺寸时，绘制仍从画布原点开始，视口原点参与区域回调。`snapshot-image()` 按 1 倍倍率读视口，`get-image-data()` 读取视口的设备像素，`get-content-image-data()` 读取完整内容。命令列表仍按模型顺序保存。 如果在 `CanvasCommand` 记录里直接引用虚线列表或裁剪路径列表，编辑该列表会更新对应画面和瓦片。`Canvas2D.dashed(...)` 和 `Canvas2D.dashed-lengths(...)` 使用调用时的列表内容。
- 渲染缓存放不下整张视口位图时，Canvas 会保留上次绘制采样的源纹理版本和当时的文字排版。保留的画面沿用原视口的裁剪范围，包括组件当时的边框内侧和圆角，并按当前视口的宽高缩放。显式视口大于组件时，保留画面中的组件裁剪边界也随画面一起缩放。Canvas 的普通子控件使用当前的边框内侧和圆角裁剪。
- `view-width`、`view-height` 可以独立设置视口宽高。默认的 `-1px` 让该轴跟随布局，`0px` 表示空视口。比如为一个布局尺寸 `40px × 20px` 的 Canvas 设置 `view-width: 20px` 和 `view-height: 10px`，绘图会裁剪到左上角的 `20px × 10px` 区域。视口快照和导出使用这个尺寸，落在 Canvas 自身裁剪范围外的像素为透明。锚点或父布局改变组件尺寸时，裁剪以实际布局尺寸为准。显式视口可以伸出组件的布局区域，父元素的裁剪和 Canvas 的圆角裁剪依然生效。
- `painted()` 以提交时的实际组件和视口尺寸判断画面变化。空视口暂停通知，恢复非空尺寸并完成绘制后重新交付。按内容坐标进行的读回仍可以读取当前命令。
- `Canvas2D.replace-image-data(x, y, pixels)` 将 `TextureData2D.rgba8` 构造的 RGBA 数据写到整数坐标，透明像素也会替换目标像素。该操作沿用画布边界。Rust 宿主可用 `Renderer::read_canvas_pixels` 读取当前可见画布区域，也可用 `Renderer::snapshot_canvas` 指定采样倍率。两个接口以传入场景的实际布局解析视口，组件尚未收到布局回写时也可读取。这两个接口在浏览器沿用 Canvas 的同步读回路径。原生宿主可用 `Snapshot::save_png` 导出。
- `Canvas2D.text-style` 为文字命令设置字族、字重、斜体、对齐和基线。`CanvasTextBaseline::Hanging` 沿用 Qt Quick 的顶部定位。`outlined-text` 添加描边。Rust 宿主可通过 `Renderer::measure_canvas_text` 使用窗口字体测量文字宽度。`set-opacity()` 接受 0 到 1，越界值保留当前绘图状态。
- `Canvas2D.image-region(command, x, y, width, height)` 使用可带小数的源像素坐标。部分越界时，画布只绘制落在源图像内的部分，目标中的位置和缩放比例保持一致。空或无效的源矩形不绘制。像素替换接口 `replace-image-region` 使用整数像素。

#### 画刷、读回和瓦片缓存

`CanvasBlend::Clear` 清除图形覆盖的像素，包含源颜色为透明的情况。`CanvasBlend::Destination` 保留目标像素。这两个模式对应 Qt Quick 的 `qt-clear` 和 `qt-destination`。

`Multiply`、`Screen`、`Overlay` 等高级混合模式对每次绘制分别应用。阴影先混合进画布，随后图形使用更新后的底色。含填充和描边的命令会依次绘制填充阴影、填充、描边阴影和描边。 全局透明度分别作用于每次绘制。

`Canvas2D.stroke-path(commands, stroke, stroke-width)` 和 `Canvas2D.stroke-rect(...)` 只描边，相当于 Qt Quick 的 `stroke()` 与 `strokeRect()`。用 `Canvas2D.path` 可以同时指定填充和描边。`stroke-text()` 提交 `CanvasShape::StrokeText` 命令，合成范围只包含字形描边。`Canvas2D.text(..., #00000000, ...)` 保留透明的字形填充，其覆盖范围参与 `Copy` 和 `Clear`。

- `Canvas2D.with-conic-fill(command, center-x, center-y, angle, stops)` 给形状设置锥形渐变。角度以向右的射线为零度，逆时针增加。可以用已有的线性或径向渐变语法提供颜色停靠点。
- `Canvas2D.with-pattern(command, source, mode, x, y)` 以图片作为填充画刷。`CanvasFillMode` 提供 `NoRepeat`、`RepeatX`、`RepeatY` 和 `Repeat`。`x`、`y` 指定图案在画布中的起点，图片保持原始尺寸。
- `Canvas2D.pixel-pattern-paint(pixels, mode, x, y)` 以读回快照或自建 RGBA 数据作为图案。`hatch-paint(color, CanvasHatch::Cross, x, y)` 生成颜色线纹。`CanvasHatch` 还提供水平线、垂直线、两种斜线、斜交叉线和七档疏密图案。
- 可在回调中调用 `Canvas2D.create-linear-gradient`、`create-radial-gradient` 或 `create-conic-gradient` 创建渐变，锥形角用度表示。用 `Canvas2D.add-color-stop(gradient, offset, color)` 将停靠点加入新的绘制值。位置范围是 0 到 1，重复位置替换颜色，越界位置保留已有渐变。空渐变从黑到白，单个停靠点绘制为该颜色。画布坐标的渐变按预乘 Alpha 插值，完全透明的停靠点仅影响透明度。把更新后的值传给 `set-fill-paint` 或 `set-stroke-paint`，即可应用于后续绘制。
- `Canvas2D.linear-paint` 接收线性渐变的起止点，`radial-paint` 接收两个圆，`conic-paint` 与 `pattern-paint` 分别构造锥形渐变和图案。用 `with-fill-paint` 和 `with-stroke-paint` 将画刷应用到形状或文字的填充与描边。不同图元可共享同一组坐标和颜色停靠点。
- `create-image-data(width, height)` 创建透明 RGBA 像素，宽高可以使用小数并四舍五入。`create-image-data-like(data)` 按已有数据的宽高创建一块新的透明图像。在回调里可用 `create-image-data-from-image(image)` 读取图像首帧，或用 `create-image-data-from-url(source)` 读取该 Canvas 已加载的图像。可用 `TextureData2D.rgba-bytes(data)` 获取可编辑的行优先字节模型，再用 `TextureData2D.rgba8` 生成更新后的快照。编辑模型与图像快照共享紧凑的 RGBA8 存储。首次改动时，如果快照仍引用这块内存，模型会复制字节，保留已有快照的内容。把模型重新交给 `TextureData2D.rgba8` 时，新快照直接共享当前字节。
- 窗口回调可以用 `get-image-data(x, y, width, height)` 同步读取当前视口的设备像素，包括本次回调刚提交的绘制。原点是视口左上角。设备倍率为 2 时，1 个逻辑像素对应 2 个设备像素。四个参数接受小数。起点先四舍五入，宽高再按起点偏移调整后取整。视口范围外返回透明像素，结果为直通 RGBA。两个正尺寸都取整为 0 时读取整个设备像素视口。布局回写和历史画面都会保留视口的逻辑尺寸精度，再换算为设备像素。
- 用 `get-content-image-data(x, y, width, height)` 按逻辑坐标和 1 倍倍率读取完整画布，包括可见视口外的内容。同步读回和异步内容裁剪都支持超出 32 位范围的坐标。`snapshot-image()` 同步读取整个视口的 1 倍倍率图像。
- 同一次同步读回或同步导出跨越多个瓦片时，所有瓦片都使用第一块采样到的源纹理版本。
- 可以用 `destination.draw-image(Canvas2D.image-data-at(source.snapshot-image(), 8px, 8px))` 冻结源 Canvas 当时的像素。用 `Canvas2D.image-data` 或 `Canvas2D.image-region` 可缩放或裁剪副本。单次像素读回及像素数据缓冲要求 RGBA8 字节总数能用有符号 32 位整数表示。实际容量取决于宿主可用内存。宽度或高度可超过单张 GPU 纹理的限制，像素读回和 `replace-image-data` 会分块处理。位图绘制也会分块上传超过设备纹理尺寸的源数据。线性采样跨块时会读取相邻像素，混合和阴影按一次绘制计算。超长或超高的图案画刷会按行重排像素，填充、描边和文字仍按原尺寸与重复方式采样，超过单张纹理总容量时，按当前视口和阴影的覆盖范围生成一块画刷纹理，保留原图的重复周期和坐标。如果缩放后可见区域覆盖了大量源像素，画刷会在当前渲染目标的像素中心直接取样。阴影按自己的渲染坐标取样。同步读取使用当前绘制状态。WebGPU 浏览器宿主复用当前设备，在首次读回时创建离屏表面。同步读回可以采样三维视口和同一设备上由宿主提供的纹理。WebGL 2 路径覆盖普通 2D 绘制。缺少所需渲染上下文或区域无效时，结果为 `valid == false`。支持 GPU 异步读回的宿主也可使用 `request-image-data`。
- `request-image-data(tag, x, y, width, height)` 按画布内容坐标读取直通 alpha 的 RGBA 数据，包括当前视口之外的区域。GPU 读回映射在后续帧完成，结果通过 `image-data-ready(tag, pixels, error)` 返回。大图每个请求同时保留一个瓦片的 GPU 读回缓冲，完成后再提交下一块。各瓦片共享首次执行时确定的源纹理版本、布局方向、字体缩放和系统粗体设置。用 `TextureData2D.pixel(pixels, x, y)` 取单点颜色，或用 `TextureData2D.rgba-bytes(pixels)` 复制为可编辑的字节模型。`replace-image-region(x, y, pixels, source-x, source-y, width, height)` 只写指定源矩形，写入位置为 `(x + source-x, y + source-y)`。
- 读回、保存和导出在提交请求时保存 Canvas 自己的命令列表、内容尺寸和背景。异步文件保存的相对路径按提交时的 `resource-directory` 解析。同一回调里的后续绘制会出现在随后提交的请求中。用 `snapshot-sources <- [source.snapshot-source]` 把另一个提供 `output-texture` 的 Canvas 一起冻结。异步请求提交时也会保存这些源在当前场景中的布局尺寸和圆角裁剪，即使布局还没有回写给组件。找不到场景中的源时，使用快照记录中的尺寸。源的视口完全越界时，异步请求保留提交时可用的上一次绘制。引用有多层时，把需要冻结的各级源都列出来。其余实时纹理在请求执行时从窗口采样。屏幕上的绘制仍随实时源更新。
- `source.snapshot-source` 会填入 `item-bounds` 和 `layout-axes`。`item-bounds` 保存组件尺寸和裁剪设置，`layout-axes` 标记哪些视口或内容尺寸跟随布局。同步读回、导出和纹理采样会按实际布局解析这些轴。手写记录可以省略两者，此时视口尺寸也作为组件边界。
- `compact(tag)` 把当前绘图历史合成透明 RGBA 底图，用一条像素命令替换这段历史，并保留请求后追加的命令。虚拟画布只压缩第一条由视口管理的临时绘制之前的连续历史，后续命令保留原有顺序，临时绘制随视口滚动清理。通过 `compacted(tag, error)` 接收结果。如果等待期间被合成的命令序列或画布内容尺寸改变，回调返回错误并保留当前绘图。底图按 1 倍倍率栅格化，遵循像素数据缓冲的容量限制。画布背景仍可独立变化。已合成的矢量和实时纹理随后以底图像素显示。
- `export-png(tag, x, y, width, height)` 通过 `png-ready(tag, data-url, error)` 返回 PNG 数据 URL。`save-png(tag, path, x, y, width, height)` 写入指定文件，并通过 `png-saved(tag, error)` 返回结果。
- 在窗口的绘制或交互回调里，`text-width(text)` 立即返回当前字体的文字宽度，四舍五入到整逻辑像素。需要小数宽度时，可在回调里调用 `CanvasText.width(text, font)`。`text(text, x, y)` 将字形轮廓追加到当前路径，位置以左侧字母基线为原点。追加后可立即填充、描边、裁剪或命中测试。这两项使用窗口内嵌字体、系统字体和文字缩放，由 CPU 完成。
- Canvas 文字按单行排版。测量、绘制和转路径会跳过换行，因此 `"A\nB"` 和 `"AB"` 会得到同一行字。`stroke-text()` 按当前线宽、虚线和偏移描边。`Italic` 和 `Oblique` 优先用字体提供的字形或变体轴，只有直立字形可用时沿基线合成倾斜，保留文字宽度。渐变和图案仍按原来的画刷坐标采样。
- 按 Qt Quick 的行为，测量文字时每个 `\t` 会把累计宽度推进到下一个 80px 制表位。居中、右对齐沿用这个宽度，填充、描边和转路径会连续绘制其余字形。需要把多个文本列分别对齐时，可以为每列设置单独的绘制坐标。
- `measure-text(tag, text, font)` 使用 Canvas 窗口字体，宽度通过 `text-measured(tag, width, error)` 返回。每个 Canvas 的请求按顺序完成。
- `request-text-path(tag, text, font)` 使用同一字体和排版生成 SVG 字形轮廓，通过 `text-path-ready(tag, path, error)` 返回。路径以左侧字母基线为原点。用 `PathGeometry.transform(path, Transform2D.translation(x, y))` 放置基线，再把结果用于 `path`、命中测试或裁剪。位图字形没有向量轮廓。
- `tile-size` 提供正方形瓦片的默认边长。开启瓦片后，可见瓦片依据覆盖到它的命令复用。GPU 缓存按各轴在当前倍率下的像素边界和纹理预算决定是否可用。
- `render-strategy: CanvasRenderStrategy::Threaded` 让后台渲染器生成 Canvas 的 GPU 纹理。启用瓦片时，变换、混合、阴影和裁剪也参与瓦片复用。渲染阴影时会保留瓦片周围所需的像素，合成时只使用该瓦片的输出区域。后台处理中可以继续显示同位置已绘制的纹理，`painted()` 在对应结果用于绘制帧后触发。后台绘制需要支持线程和共享 GPU 资源的宿主，超出纹理预算时使用即时绘制。
- `CanvasRenderStrategy::Cooperative` 在窗口共享的渲染阶段生成并复用纹理。窗口宿主决定这个渲染阶段在哪个线程执行。
- `render-strategy` 是上下文创建时的请求值，可以在 `available-changed()` 里设置。在就绪回调中开始绘制、同步读回或调用 `activate-context()` 会立即激活上下文。默认在就绪回调返回时自动激活。设置 `auto-activate-context: false` 后，可以等配置就绪再选择策略，并用 `activate-context()` 创建上下文。首次绘制、读回或导出也会激活它。`available` 表示渲染器已就绪，`context-active` 表示该实例的上下文已激活。绘制和动画回调可在手动激活前交付，回调可以完成首次绘制。激活后的策略通过只读的 `context-render-strategy` 查看。
- 只读的 `effective-render-strategy` 表示最近实际采用的绘制策略。策略变化时会先更新属性，再调用 `effective-render-strategy-changed(strategy)`。线程不可用或纹理超预算时会回退。只要当前呈现的任一瓦片采用即时绘制，属性就报告 `Immediate`。等待后台任务期间即可读取策略，图像绘制完成仍由 `painted()` 通知。读取像素和导出图像沿用独立的渲染路径，保留窗口绘制报告的策略。

嵌入式宿主可以在调用回调前用 `TextSystem::canvas_text_scope` 绑定窗口字体环境。也可用 `Renderer::canvas_callback_scope` 一起提供同步像素读取。尚未挂载的组件在宿主直接调用时，`text-width` 返回 0，`text` 追加空路径。

#### Canvas 图像加载和多格式导出

`draw-image(command)` 使用当前变换、裁剪、透明度、混合和阴影绘制图像。用 `Canvas2D.image-at(source, x, y)` 或 `Canvas2D.image-data-at(pixels, x, y)` 按原尺寸绘制，也可以传入 `Canvas2D.image`、`Canvas2D.image-data`、`Canvas2D.texture` 或经 `Canvas2D.image-region` 裁剪的命令。未加载的图像值显示为空。

```xr
drawing.set-shadow(#00000080, 4px, 2px, 3px);
drawing.draw-image(Canvas2D.image-at(root.sprite, 8px, 8px));
```

`draw-image` 默认使用最近邻采样。可用 `set-image-sampling(smooth)` 切换为平滑采样，设置会随 `save()` 和 `restore()` 保存恢复。用 `replace-image-data` 或 `replace-image-region` 可以直接替换像素，包括写入完全透明的像素。这两个接口使用整数坐标，并独立于当前绘图状态。

`put-image-data(x, y, pixels, source-x, source-y, width, height)` 对应 Qt Quick 带源矩形的像素绘制。它继承变换、裁剪、透明度、混合、采样和阴影。传入 `0, 0, pixels.width, pixels.height` 可以绘制整个像素缓冲。源矩形先处理反向尺寸与越界，再按 Qt 的规则进行两次裁剪。第二次裁剪超出第一次结果的部分补为透明，例如用 `CanvasBlend::Copy` 时会清除这部分目标像素。


`load-image(source)` 异步加载图像。`source` 可用本地路径、`file://`、HTTP(S) 或 `data:` URL。可以把 `export-image` 返回的数据 URL 直接传给 `load-image`。相对路径从声明该 Canvas 实例的 `.xr` 文件所在目录解析。导入组件内部声明的 Canvas 使用库文件所在目录。可以给 `resource-directory` 绑定部署目录。Canvas 支持加载 PNG、JPEG、WebP、BMP、GIF、TIFF、ICO、CUR、TGA 2.0、Netpbm（PBM、PGM、PPM、PAM）、XBM、WBMP、XPM3、SVG 和 gzip 压缩的 SVGZ。SVGZ 解压后的文档上限为 256 MiB。动画文件读取首帧，多图 ICO 和 CUR 按文件顺序读取第一幅图像。XPM3 支持透明色和 X11 命名颜色。 ICNS 支持 PNG、JPEG 2000 图标块以及带遮罩的旧式位图。JPEG 2000（JP2、J2K）可跨平台加载。JP2 支持将嵌入的灰度、RGB、CMYK 和 Lab ICC 配置转换为 sRGB。macOS 和 iOS 还可通过系统 Image I/O 加载 HEIC/HEIF。

原生宿主加载本地路径时优先使用文件的精确名称。省略后缀且精确路径不存在时，Canvas 会在同一个目录按字母顺序尝试支持的图像后缀。例如，`load-image("logo")` 可以找到 `logo.png` 或 `logo.svg`。加载状态和回调使用调用时的 URL。

Rust 宿主可用 `xrack::renderer::register_canvas_image_provider("thumbnails", callback)` 响应 `load-image("image://thumbnails/photo-42")`。回调接收 `CanvasImageRequest`，返回一个产出 `Result<TextureData2D, String>` 的 future。提供器名称忽略大小写，图像 ID 保留大小写、查询参数和片段。请求尺寸里的 `0` 表示该轴未指定，由提供器决定实际输出尺寸。原生宿主使用图像工作线程，浏览器宿主使用本地执行器。

在渲染器所在的 UI 线程持有注册句柄。调用 `unload-image()`、替换请求尺寸或卸载 Canvas 后，渲染器会在下一次处理 Canvas 帧时撤销该 Canvas 对旧请求的等待。提供器如果在一次轮询中执行长时间计算，可以用 `request.is_cancelled()` 提前退出。释放注册句柄后，新请求会报告找不到提供器。已加载的图像仍可使用，并可用 `unload-image()` 清除。

同一 UI 线程上的 Canvas 请求同一个 URL 和尺寸时共用一次读取和解码，包括位于不同窗口的 Canvas。最后一个等待者离开时，渲染器会取消任务并释放挂起的提供器 future。最近加载的图片仍有 Canvas 持有时，后来的请求可以复用图像数据。给更新后的内容使用不同的 URL（例如更新查询参数里的版本号）会发起一次新请求。

`load-image-sized(source, width, height)` 将位图按比例缩小到给定范围，尺寸上限超过原图时保留原尺寸。SVG 同时指定宽高时按指定尺寸栅格化，只指定一轴时按自然比例推导另一轴。两轴均为 `0`，或任一轴为负值时，使用自然尺寸。对同一 URL 重新指定尺寸会发起新的加载请求。

Canvas 文件图像按解码成 RGBA8 后的尺寸检查，单张图的解码预算为 256 MiB。长边超过 4096 像素的图像也可以按原尺寸绘制、裁剪、读回和用作图案。当源图超过设备的单张纹理尺寸时，图像绘制会按需分块上传，图案会重排像素以适配设备纹理。例如，`5120 × 1024` 的 PNG 可按 `640 × 640` 的上限加载为 `640 × 128`，也可以直接加载原尺寸。

原生和浏览器宿主都会在最后一个等待者卸载时中止正在进行的 HTTP(S) 请求，包括等待响应头和读取响应体。本地文件、HTTP(S) 和 data URL 都可以加载大于 16 MiB 的图片。编码数据的容量取决于宿主可用内存，解码仍按图像尺寸检查。

嵌入 `wasm32-unknown-unknown` 渲染器的浏览器宿主也可加载 `data:` URL 和浏览器可访问的 HTTP(S) 图像。浏览器以页面或 Worker 的地址为入口目录，再应用 Canvas 相对于 `.xr` 入口的目录。可以通过 `resource-directory` 指定另一资源位置。跨域请求遵循 Fetch 的 CORS 规则。

使用 `image-status(source)` 查询 `Unloaded`、`Loading`、`Loaded` 或 `Error`，或者调用 `is-image-loading`、`is-image-loaded`、`is-image-error`。加载完成后可在 `image-loaded(source)` 中绘制，也可以把 `loaded-image(source)` 绑定到命令列表。失败会触发 `image-load-failed(source, error)`，并可用 `image-error(source)` 取得原因。`unload-image(source)` 移除加载状态和缓存，撤销尚未交付的请求。同一 Canvas 可以同时加载多张图，完成顺序取决于各图的读取和解码。解析为同一 URL、请求尺寸相同的在途请求会合并。`sample image.png`、`./sample image.png` 和 `sample%20image.png` 可以共用加载状态、绘制结果和卸载操作。查询参数与片段仍参与区分。完成回调保留发起请求时的原始写法，失败后可重新发起。加载期间仍可测量文字、读取像素或导出画布。

`create-image-data-from-url(source)` 第一次读取尚未加载的 URL 时会启动异步加载，并立即返回空数据。在 `image-loaded(source)` 回调中再次读取即可取得像素。加载期间重复读取会复用同一请求。

回调里可用 `image-from-url(source)` 将 URL 交给图像和图案命令。第一次调用会启动加载，并立即返回空图像。加载完成后，在 `image-loaded(source)` 中再次绘制。重复调用、URL 别名和像素读取共用该 Canvas 的加载状态。绑定到 `commands` 的代码可以用 `loaded-image(source)` 查询缓存。

```xr
drawing.draw-image(Canvas2D.image-at(drawing.image-from-url("sprite.png"), 8px, 8px));
```

用同一个图像值也可以调用 `Canvas2D.image` 缩放、用 `Canvas2D.image-region` 裁剪，或用 `Canvas2D.pattern-paint` 创建图案。空图像的 `draw-image()` 会跳过这次绘制。原来的绘制状态会继续用于下一次绘制。

`save-image(tag, path, x, y, width, height)` 根据文件后缀编码，并通过 `image-saved(tag, error)` 返回结果。`export-image(tag, mime-type, x, y, width, height)` 通过 `image-exported(tag, data-url, error)` 返回数据 URL。两者支持 PNG、JPEG、WebP、BMP、GIF、TIFF、ICO、PPM、PBM、PGM、XBM、WBMP 和 XPM。PBM、PGM、PPM 的数据 URL 分别使用 `image/x-portable-bitmap`、`image/x-portable-graymap`、`image/x-portable-pixmap`。XBM、WBMP、XPM 分别使用 `image/x-xbitmap`、`image/vnd.wap.wbmp`、`image/xpm`。 ICNS 文件使用 PNG 图标块，也支持 `image/x-icns` 数据 URL。非方形或非标准尺寸会按较短边选择图标尺寸。JP2 容器和 J2K 裸码流均使用无损编码。JP2 对应 `image/jp2`，J2K 对应 `image/j2c`，保存裸码流可用 `.j2k`、`.j2c` 或 `.jpc` 后缀。保存到 `.cur` 沿用 Qt 的行为，写出 ICO 格式的图标。Apple 宿主还可通过系统 Image I/O 保存 HEIC，异步数据 URL 对应 `image/heic`。HEIC 的可写尺寸取决于系统编码器。PBM、XBM 和 WBMP 输出经误差扩散的单色位图，PGM 输出 16 位灰度。JPEG 和 PPM 输出 RGB。XPM 保留全透明像素，半透明像素按预乘 Alpha 的颜色输出为不透明像素。区域使用画布内容坐标，可导出当前视口之外的内容。

`save-image` 和 `export-image` 使用窗口的设备像素倍率。`save-image-scaled` 和 `export-image-scaled` 在区域参数之后接收显式 `scale`。输出宽高按倍率计算，保留实际的整像素尺寸，并将不足一像素的部分向上取整。用 `save-image-sized` 和 `export-image-sized` 可以分别指定输出宽高，例如把同一逻辑区域导出为 `600 × 300` 像素。取景坐标和范围按画布内容定义，缩放覆盖完整的取景区域。GPU 读回分帧等待，原生宿主在后台编码文件或 data URL。同步和异步导出都支持分块渲染后编码为单张图片。例如，`20000 × 8` 可以保存为一个 PNG。分块时沿用同一源区域和输出倍率，单张图片遵循像素数据缓冲的容量限制。

在窗口回调里，`to-data-url(mime-type)` 立即返回编码结果，`""` 使用 PNG。支持 PNG、BMP、JPEG、PPM（`image/x-portable-pixmap`）、TIFF 和 XPM，失败时返回 `data:,`。原生窗口的 `save-to-file(path)` 按后缀编码并写入文件，成功返回 `true`。同步与异步保存的相对文件路径都使用 Canvas 的资源目录。浏览器可用 `to-data-url`，`save-to-file` 返回 `false`。

`to-data-url` 和 `save-to-file` 沿用 Qt Quick 的视口缓冲裁切行为。输出尺寸按窗口的设备像素倍率换算，虚拟视口的原点也参与裁切，超出缓冲范围的部分填透明。裁剪完全落在缓冲之外时，仍会生成具有对应宽高的透明图像。`save-to-file-sized(path, width, height)` 从视口缓冲左上角按原像素截取指定宽高。同步导出会等待读回和编码，结果包括当前回调中已提交的绘制。需要在后续帧处理结果或导出完整内容坐标区域时，可以使用上面的异步接口。

运行 `bazel run //examples/charts:charts -- --canvas` 查看图像裁剪、渐变、曲线、虚线、状态恢复和按帧绘制。 [绘图示例](../examples/charts/canvas_playground.xr)

图表模块提供 22 个组件，覆盖 Qt Charts QML 的 13 个具体系列类型，还提供组合图、环形图、极坐标图、热力图、仪表盘图、雷达图、漏斗图、矩形树图和桑基图。Qt Charts 把环形作为饼图的一种配置，把极坐标作为单独视图。这里按可导入的 XRack 组件计数。[Qt Charts QML 类型](https://doc.qt.io/qt-6/qtcharts-qmlmodule-obsolete.html)

| 图表 | 组件 | 数据 |
| --- | --- | --- |
| 折线、样条、面积、散点 | `LineChart`、`SplineChart`、`AreaChart`、`ScatterChart` | `series: [ChartSeries]` |
| 纵向分组、叠加、百分比 | `BarChart`、`StackedBarChart`、`PercentBarChart` | `BarChart` 接收 `series`，其余接收 `groups: [BarGroup]` |
| 横向分组、叠加、百分比 | `HorizontalBarChart`、`HorizontalStackedBarChart`、`HorizontalPercentBarChart` | `groups: [BarGroup]` |
| 箱线、K 线 | `BoxPlotChart`、`CandlestickChart` | `points: [BoxPlotPoint]` 或 `points: [CandlePoint]` |
| 饼图、环形 | `PieChart`、`DonutChart` | `weights: [PieValue]` 或 `slices: [PieSlice]` |
| 极坐标 | `PolarChart` | `series: [ChartSeries]`，其中 `x` 是角度（度），`y` 是半径 |
| 热力图 | `HeatmapChart` | `cells: [HeatmapCell]`，位置从零开始 |
| 双轴组合 | `ComposedChart` | `primary-series`、`secondary-series: [ChartLayer]` |
| 仪表盘 | `GaugeChart` | `value`、`minimum`、`maximum` 和可选的 `bands: [GaugeBand]` |
| 雷达 | `RadarChart` | `axes: [RadarAxis]`、`series: [RadarSeries]` |
| 漏斗 | `FunnelChart` | `stages: [PieValue]`，按提供的顺序排列 |
| 矩形树 | `TreemapChart` | `items: [PieValue]` 或 `groups: [TreemapGroup]` |
| 桑基 | `SankeyChart` | `stages: [SankeyStage]`，包含节点和连到下一阶段的边 |


每条 `ChartSeries` 有 `name`、`color` 和 `points: [ChartPoint]`，每个点有数值 `x`、`y` 和可选的提示文字 `label`。折线、样条和面积图按点的顺序连线。分组柱状图将同一横坐标的系列并排绘制。箱线图接收最小值、四分位数、中位数、最大值，K 线接收开盘、收盘、最低和最高价。

分类柱状图的每个 `BarGroup` 有名称和一组带名称、数值及颜色的 `BarValue`。默认从第一组生成图例，也可设置 `legend`。叠加从零向正负两侧分别累积。百分比图分别将每组正数、负数归一化为 100% 和 −100%，有负数时设置 `value-min: -100`。柱宽比例、间距和圆角可分别用 `bar-coverage`、`bar-gap`、`bar-radius` 设置。

饼图和环形图根据 `weights` 中的正数生成扇区与百分比，权重为空时使用 `slices` 中的比例区间 `start`、`end`。区间以 0 表示起点，顺时针到 1 绕完一圈。用 `start-angle` 旋转起点，用 `hole-ratio` 调整内孔，用 `legend-at-left` 和 `legend-width` 布置图例。极坐标可配置 `radius-max`、`start-angle`、`ring-count` 和 `spoke-count`，也可闭合连线。热力图将 `value` 在 `minimum` 和 `maximum` 间映射成颜色，可调整单元格间隙、圆角、色带与数值标签。

直角坐标图支持 `chart-width`、`chart-height`、四边边距、`plot-background`、各轴刻度数量（`x-tick-count`、`y-tick-count`）、单位、精度、颜色和字体大小。可控制坐标轴、横纵网格、图例、提示及适用图表的数值标签。不同系列还可调整线宽、标记样式、面积透明度、样条曲率、箱体宽度或 K 线涨跌色。

```xr
import { BarGroup, BarValue, StackedBarChart } from "charts.xr";

StackedBarChart {
    title: "订单与退款";
    chart-width: 400px;
    chart-height: 240px;
    value-min: -30;
    value-max: 100;
    y-unit: " 单";
    label-precision: 0;
    legend-at-bottom: true;
    bar-radius: 3px;
    plot-background: #f8fafc;
    groups: [
        BarGroup { name: "一月", values: [
            BarValue { name: "线上", value: 42, color: #2563eb },
            BarValue { name: "门店", value: 28, color: #0d9488 },
            BarValue { name: "退款", value: -10, color: #e11d48 },
        ] },
    ];
}
```

运行 `bazel run //examples/charts:charts -- --expanded` 查看扩展图表和样式，拖动滑块更新曲线、柱状图和环形图。运行 `bazel run //examples/charts:charts` 查看基础图表和 Canvas 回调。 [运行示例](../examples/charts/charts.xr) · [Canvas 模块](../crates/xrack/ui/canvas.xr) · [图表模块](../crates/xrack/ui/charts.xr)

#### 组合图与共享交互

`ComposedChart` 的每个 `ChartLayer` 提供唯一 `id`、名称、颜色、点模型和 `ChartStyle`。柱、线、样条、面积和散点可共享 X 轴。将订单放入 `primary-series`，将转化率放入 `secondary-series`，即可使用左右两条独立的 Y 轴和单位。默认根据数据拟合坐标范围并计算自动刻度。可关闭相应的 `auto-x`、`auto-y` 和 `auto-secondary-y` 后指定固定范围。时间轴使用 `ChartTimeUnit::Days` 或 `ChartTimeUnit::Seconds`，X 值表示相对 `time-origin` 日期午夜的偏移。用 `references: [ChartReference]` 添加带标签的水平阈值线或竖直时间标记。

悬停时十字线的竖线吸附到最近的可见数据点，横线跟随指针。联动的其他图表显示同一个 X 值的竖线。默认提示按同一个 X 值列出可见系列。可用纯回调 `tooltip-header(x, label)` 和 `tooltip-row(name, point, secondary)` 定制文字，或开启 `custom-tooltip` 后绑定 `cursor-visible`、`cursor-label`、`tooltip-x`、`tooltip-y`，自行绘制提示内容。点击图例可切换系列显隐，也可用 `toggle-series(id)` 控制。

拖动底部时间条可选择范围，双击恢复全量。多个图表可把 `viewport` 和 `cursor` 双向绑定到父组件的同一份 `ChartViewport` 和 `ChartCursor` 存储，以共享 X 范围和悬停位置。应用也可以调用 `set-range(minimum, maximum)`、`reset-range()`、`select-x(value)` 和 `clear-cursor()`，或处理 `range-changed`、`cursor-changed` 和 `series-visibility-changed` 事件。

```xr
import { ChartCursor, ChartViewport, ComposedChart } from "charts.xr";

export component Dashboard inherits Window {
    private property <ChartViewport> view-range;
    private property <ChartCursor> selected-x;

    ComposedChart { viewport <-> root.view-range; cursor <-> root.selected-x; }
    ComposedChart { y: 230px; viewport <-> root.view-range; cursor <-> root.selected-x; }
}
```

#### 仪表盘图、雷达图和流程图

- `GaugeChart` 支持起始角、扫描方向、分段色带以及指针样式。无色带时弧线显示当前进度。
- `RadarChart` 为每个分类轴提供独立上下限。按轴顺序给每条系列传入数值，可配置网格、旋转、标记和填充。
- `FunnelChart` 按各阶段相对于最大值的比例计算宽度，可配置间距、出口宽度和文字。
- `TreemapChart` 用切片交替布局按正权重分配面积，支持平铺或分组两级矩形，可调整分组方向、间距和标签。
- `SankeyChart` 按业务阶段横向排列节点。节点 ID 在各自阶段唯一，边 ID 在来源阶段唯一。连接的粗细与正权重成比例，边连接当前阶段和下一阶段。节点顺序可由模型控制，并可配置曲率、边透明度和节点间距。

运行 `bazel run //examples/charts:charts -- --dashboard` 查看组合图、跨图联动和五类新图表。 [仪表盘示例](../examples/charts/dashboard.xr)

### CustomRender

`CustomRender` 将 Rust 应用的绘制放在普通布局节点中。设置尺寸和 `renderer: "注册名"`，用 `data: string` 和 `revision: int` 向 painter 传参数。它遵循布局、祖先裁剪、变换、透明度和 `z` 顺序。应用需要触发更新时，可以修改绑定到 `data` 或 `revision` 的属性。

`register_gpu_pass` 把同一个 painter 接入视图的绘制顺序。整像素对齐且符合裁剪条件的顶层控件可在主目标上录制一个 GPU pass。需要组透明度、旋转或复杂裁剪时，运行时用离屏目标承接同一个 painter。管线按传入的目标格式创建，混合使用预乘 alpha，视口和 scissor 由运行时设置。

`register_shader_effect` 接受 WGSL 函数 `shade(uv: vec2<f32>, frame: vec4<f32>) -> vec4<f32>`。UV 是控件内归一化坐标，`frame` 依次包含目标像素宽高、缩放和控件修订号。函数返回直通 alpha 的颜色，渲染器在写入透明纹理时乘入 alpha。

```xr
CustomRender {
    width <- 240px;
    height <- 96px;
    renderer <- "level-meter";
    data <- "green";
}
```

在运行窗口的 UI 线程注册并持有返回的句柄。AOT 和解释器使用同一组注册函数。没有注册 painter 时，节点仍参与布局，其普通背景与子节点可作为占位。在独立 VS Code 预览进程中会显示这个占位，运行应用内的热重载可以使用应用已注册的 painter。

```rust
use xrack::{Color, layout::Rect, renderer::{Geometry, register_geometry}};

let _painter = register_geometry("level-meter", |context| {
    vec![Geometry::Rectangle {
        bounds: Rect::new(0.0, 0.0, context.bounds.width * 0.75, context.bounds.height),
        color: Color(0x39a76aff),
    }]
})?;
// 用 xrack::run(ui) 启动应用，句柄在窗口运行期间保持有效。
```

`register_geometry` 接受本地逻辑像素坐标的矩形、折线、多边形、图像和文本。`register_gpu` 提供当前设备、命令编码器和节点纹理视图，应用可创建自己的 pipeline 或深度纹理并录制 render pass。颜色目标为 `Rgba8Unorm`，输出采用预乘 alpha。XRack 按布局计算纹理像素尺寸，先执行这些命令，再把纹理合成到场景。应用可通过回调捕获自己的资源缓存，按设备和尺寸复用资源。[GPU 注册与绘制用例](../tests/custom_render_test.rs)

#### 2D 着色器与 Canvas 纹理

在 `CustomRender` 上设置 `fragment-shader: @shader-url("canvas-color.wgsl")` 可直接运行 2D WGSL。`AOT`、解释器和 VS Code 预览使用同一个着色器文件，Bazel 工程把文件列入 `xr_ui_library.assets`。编译器验证 WGSL 和资源绑定，生成代码与解释器都会得到已嵌入的源码。也可以给 `fragment-shader` 传 WGSL 字符串。空的 `fragment-shader` 会沿用已注册的 `renderer`。

Canvas 的 `output-texture` 发布窗口内的 GPU 纹理，效果用 `texture-input` 引用该名字。如果画布只用于采样，设 `output-texture-only: true`。画布命令或状态变化后，着色器会采样更新后的 GPU 内容。命名纹理提交后会更新 Canvas 的画面历史，并触发相应的 `painted()`。只输出纹理的 Canvas 也可以在等待消费者时显式请求离屏重绘，GPU 绘制完成后会收到通知。效果也可以位于另一个命名纹理内，供下游效果或 `Image` 采样。

```xr
drawing := Canvas {
    canvas-width: 128px;
    canvas-height: 64px;
    output-texture: "drawing";
    output-texture-only: true;
    commands: [Canvas2D.rectangle(0px, 0px, 128px, 64px, #ff0000)];
}
CustomRender {
    width: 128px;
    height: 64px;
    fragment-shader: @shader-url("canvas-color.wgsl");
    texture-input <- drawing.output-texture;
}
```

```wgsl
fn shade(uv: vec2<f32>, frame: vec4<f32>) -> vec4<f32> {
    let color = sample_source(uv);
    return vec4(color.b, color.r, color.g, color.a);
}
```

`sample_source(uv)` 用顶左原点的归一化坐标做双线性采样，返回直通 alpha 的 RGBA。`source_size()` 返回输入纹理的像素尺寸，缺失输入采用 `1 × 1` 透明纹理。`shade(uv, frame)` 返回直通 alpha，`frame` 依次是输出像素宽高、缩放和修订号。Rust 注册的 `register_shader_effect` 着色器也能使用这两个采样函数。 [Canvas 与 2D 效果回归](../examples/charts/canvas_effects.xr)

一个效果可用 `texture-inputs` 按顺序选择最多 16 路窗口纹理，WGSL 用 `sample_texture(index, uv)` 和 `texture_size(index)` 访问。非空列表从槽位 0 开始，空列表沿用 `texture-input`。当前未发布的名字和空字符串保留原槽位，并采样透明色。`sample_source` 和 `source_size` 仍指向槽位 0。

在 WGSL 声明 `EffectUniforms` 结构体，用 `effect_uniforms()` 读取。`shader-uniforms` 绑定任意具有相应字段的 .xr 记录。WGSL 的下划线对应 .xr 字段名里的连字符。未提供的字段取零值。支持布尔、整数、标量、点和向量、颜色、四元数以及 `transform2d`。2D 着色器中的颜色参数为显示空间的直通 RGBA。已知着色器文件中的参数类型会在编译时和 .xr 记录核对，动态选择的源码在绘制时核对。修改参数值或替换同一槽位的纹理会使用现有管线。

```xr
struct BlendSettings { blend-amount: float, tint: color }
CustomRender {
    width: 128px; height: 64px;
    fragment-shader: @shader-url("blend.wgsl");
    texture-inputs <- [foreground.output-texture, background.output-texture];
    shader-uniforms <- BlendSettings { blend-amount: root.amount, tint: #ffffff };
}
```

```wgsl
struct EffectUniforms { blend_amount: f32, tint: vec4<f32> }

fn shade(uv: vec2<f32>, frame: vec4<f32>) -> vec4<f32> {
    let settings = effect_uniforms();
    return mix(sample_texture(0u, uv), sample_texture(1u, uv), settings.blend_amount)
        * settings.tint;
}
```

### SceneView3D

[3D 场景入门与可运行示例](scene3d.md)

`SceneView3D` 是一个参与普通 2D 布局的 3D 视口。`model` 接收记录列表。可以给记录起任意名称并添加应用字段，编译器会检查绘制和拾取共用的字段。

`scene-background` 使用 `#RRGGBBAA` 颜色时会保留透明度。例如 `#00000000` 让下层 2D 界面从视口空白处透出，`#24405480` 添加半透明着色。实体材质仍遮挡下层，半透明材质、抗锯齿边缘、体积雾、泛光和发光粒子按覆盖率合成。乘法混合只处理视口内已有的颜色。启用环境天空盒时，天空在相机画幅内覆盖背景。

景深、HDR 和调色保留视口的透明度。玻璃的屏幕空间折射采样 3D 场景，透射路径上的空白处则允许下层 2D 内容以透射亮度参与合成。静止视口可以用 `cache-rendering: true;` 复用带透明度的纹理，后方 2D 内容更新时只需重新合成。 [透明视口示例](../examples/puzzle3d/transparent_view.xr)

`render-mode: "inline";` 可让窗口直属且对齐设备像素的不透明视口直接写入窗口颜色目标。绘制顺序仍由场景决定，前面的 2D 内容先提交，后面的 2D 内容可覆盖视口。多个内联视口共享窗口大小的深度附件，并在各自的通道开始时重置深度。默认的 `"offscreen"` 把视口作为纹理合成。

`render-format` 选择离屏输出格式，默认 `"rgba8"`。指定 `"rgba16f"` 或 `"rgba32f"` 时，离屏纹理和 mip 层以线性预乘颜色存储后处理结果。材质和效果的采样辅助函数仍按各自的接口返回颜色。在未启用色调映射的场景里，浮点输出可保留大于 1 的亮度供后续处理。启用色调映射时，采样的是应用了所选曲线的结果。设备缺少相应的渲染与过滤能力时使用 `"rgba8"`。普通 2D 视口和 `Image` 共享按需转换的显示纹理，纯 GPU 采样的隐藏视口省去这次转换。浮点输出走离屏路径，仍沿用视口在窗口中的绘制顺序。 [浮点输出示例](../examples/puzzle3d/viewport_format.xr)

需要独立合成的设置会自动选择离屏路径，例如组透明度、裁剪、视口缓存、MSAA、分辨率缩放、屏幕空间效果或需要额外颜色附件的材质。普通颜色和阴影可直接绘制。Rust 可以用 `Renderer::scene_draw_stats()` 的 `viewport_inline_renders` 和 `viewport_texture_composites` 核对采用的路径。 [内联视口示例](../examples/puzzle3d/inline_view.xr)

窗口直属的 `SceneView3D` 可用 `render-mode: "underlay";` 放在窗口背景之后、普通内容之前，或用 `"overlay"` 放在普通内容之后。同一层内按 `z` 和声明顺序绘制，点击命中使用同一份顺序。系统弹窗和菜单仍使用窗口系统层。打开 MSAA 或其他需要离屏的设置时，视口纹理保持在原来的底层或顶层。嵌套视口随所属子树合成。 [底层与顶层示例](../examples/puzzle3d/window_layers.xr)

`preload-model: scenemodel3d` 可绑定用 `Scene3D.prepare` 准备好的下一幕模型。视口显示期间，渲染器会在帧末分批准备主网格、可选中的替代 LOD 网格及其静态材质贴图。替代级别包括手写的 `lod-of` 和导入时生成的 `auto-lod`。固定细节因子时只再准备指定的替代级别，主网格供关闭相机 LOD 时使用。每帧最多准备一个新的替代网格姿态，并为两个需要传输的网格及其材质上传数据。

把同一模型切给 `model` 后，首次绘制和后续切级都能复用已准备的缓冲与贴图。视口画面和拾取仍来自 `model`，因此可以在过渡页和加载页先准备下一幕。资源按模型引用的生命周期回收，绑定更换后会取消原列表尚未完成的工作。命名捕获和实时 2D 纹理在绘制时接入。 [预加载示例](../examples/puzzle3d/resource_preload.xr)

`Window.preload-model` 和 `ApplicationWindow.preload-model` 可以在窗口当前没有可见 3D 视口时准备下一幕。窗口和 `SceneView3D` 的只读 `preload-ready: bool` 在当前请求的静态网格、LOD 和贴图都已安排上传后为真。可在切换按钮的回调中读取它，也可以用固定尺寸的文字显示进度。更换请求会重置状态。新的视口使用同一个场景快照时会复用当前窗口的 GPU 缓存。

`preload-meshes: [string]` 可以直接绑定网格源列表，接收 `@mesh-url(...)` 产生的键和 `"primitive:sphere"` 等内建图元。它适用于 `Window`、`ApplicationWindow` 和 `SceneView3D`，可与 `preload-model`、`preload-textures` 同时使用。渲染器按帧准备源网格、默认材质贴图和导入时生成的 LOD。最多处理前 4096 个列表项，重复键只处理一次，空字符串跳过。列表超长或包含无法解析的非空键时，`preload-ready` 保持为假。要预加载自定义几何或带材质覆盖的场景，请绑定 `preload-model`。在 VS Code 选择 `DirectMeshPreloadDemo`，可在视口创建之前等待网格就绪，再点击 **Show scene**。 [网格源预加载示例](../examples/puzzle3d/resource_preload.xr)

`preload-textures` 允许 `Window`、`ApplicationWindow` 和 `SceneView3D` 在无可见模型时准备静态纹理。记录列表可用 `texture: string` 指定 `@texture-url(...)` 文件资源（包括立方体贴图），或用 `data: texturedata2d`、`data: texturedata3d` 指定生成的数据。同一列表混合 2D 和体积纹理时，用 `data: texturedata2d` 和 `volume-data: texturedata3d` 两个字段，每行只填使用的来源。可用 `enabled: bool` 禁用该行。

2D 纹理默认使用 sRGB 和 mip 链。可用 `color-space: "linear"` 准备线性纹理，或用 `mip-filter: "none"` 只请求基础层。正式绘制会复用兼容的纹理分配。两种预加载共用每帧两个传输步骤，`preload-ready` 在当前窗口或视口的两类请求均已安排上传后为真。替换列表会取消旧列表的未完成工作。设备无法分配某项纹理时，该请求保持未就绪。运行 `bazel run //examples/puzzle3d:play_resource_preload -- --textures` 可以先准备四张纹理，再显示它们。 [预加载示例](../examples/puzzle3d/resource_preload.xr)

```xr
struct SceneObject3D {
    id: string,
    mesh: string,
    x: float, y: float, z: float,
    scale-x: float, scale-y: float, scale-z: float,
    yaw: float, pitch: float, roll: float,
    color: color,
}
```

`id` 是物体的标识，给可交互物体使用唯一的 ID。`mesh` 可以引用内置图元或 `@mesh-url("models/marker.glb")`。`scale-x`、`scale-y` 和 `scale-z` 独立缩放网格，再依次应用 X 轴 pitch、Y 轴 yaw、Z 轴 roll 以及平移。未知网格键或无效变换会跳过该行。

| 图元 | 模型坐标和材质槽 |
| --- | --- |
| `primitive:box` | 边长 1，中心在原点。材质槽为 `#0`。 |
| `primitive:sphere` | 半径 1，中心在原点。材质槽为 `#0`。 |
| `primitive:rectangle` | 边长 1，中心在 XY 平面的原点。正面朝 +Z。材质槽为 `surface` 或 `#0`。 |
| `primitive:cylinder` | 半径 0.5，高度 1，沿 Y 轴居中。三个材质槽是 `side`、`top`、`bottom`，对应 `#0`、`#1`、`#2`。 |
| `primitive:cone` | 底面半径 0.5，底面中心在原点，尖端在 Y=1。材质槽是 `side`、`base`，对应 `#0`、`#1`。 |

圆柱和圆锥均使用 32 等分。侧面沿周向展开 UV，盖面使用独立的圆盘 UV。矩形可以作为图面或通过旋转作地面，默认可从两面看到和拾取。射线查询使用可见材质的 alpha 裁切规则，球体扫掠使用图元的几何表面。相同图元共享准备后的顶点数据，并可用作粒子模型或网格发射表面。 [基础图元示例](../examples/puzzle3d/primitive_meshes.xr)

#### 共享视口环境

`environment-settings` 接收自行定义的记录，可将同一份记录绑定到多个 `SceneView3D`。记录中的字段可以只写需要共享的部分，类型沿用对应的视口属性。支持背景色、环境光、HDR 环境和天空盒、雾、基本阴影配置、曝光及色调映射。在视口上显式声明的同名属性优先，和两条绑定的书写顺序无关。

```xr
struct ViewEnvironment {
    scene-background: color,
    ambient-intensity: float,
    scene-exposure: float,
}

export component SharedEnvironmentDemo inherits Window {
    property <ViewEnvironment> shared: ViewEnvironment {
        scene-background: #223147,
        ambient-intensity: 0.6,
        scene-exposure: 0.9,
    };

    HorizontalLayout {
        SceneView3D { environment-settings <- root.shared; }
        SceneView3D {
            scene-exposure: 1.15;
            environment-settings <- root.shared;
        }
    }
}
```

[共用 HDR 环境与局部覆盖示例](../examples/puzzle3d/model3d_features.xr)

#### 参数化几何

给场景行增加 `geometry` 记录，就能把尺寸、细分数和形状绑定到 `.xr` 属性。带 `geometry` 的行可以省略 `mesh` 字段。如果两个字段都存在，非空的 `shape` 优先使用参数化几何。将 `shape` 设为空字符串可回到 `mesh` 或只提供变换的空节点。

```xr
struct ShapeSpec {
    shape: string, radius: float, tube-radius: float, segments: int, rings: int,
}
```

例如 `ShapeSpec { shape: "torus", radius <- root.radius, tube-radius: 0.2, segments: 32, rings: 16 }` 在 XY 面生成一个带孔圆环。

| `shape` | 尺寸参数及默认值 | 材质槽 |
| --- | --- | --- |
| `"plane"` | XY 面居中，`width`、`height` 默认 1 | `surface` |
| `"box"` | 原点居中，`width`、`height`、`depth` 默认 1 | `front`、`back`、`right`、`left`、`top`、`bottom` |
| `"sphere"` | 原点居中，`radius` 默认 0.5 | `surface` |
| `"cylinder"` | Y 轴居中，`radius` 默认 0.5，`height` 默认 1，`top-radius` 默认等于底半径 | `side`、`top`、`bottom` |
| `"cone"` | Y = 0 为底面，`radius` 默认 0.5，`height` 默认 1，`top-radius` 默认 0，可设为正值生成截锥 | `side`、截锥的 `top`、`base` |
| `"capsule"` | Y 轴居中，`radius` 默认 0.5，含两个半球的总 `height` 默认 2 | `surface` |
| `"torus"` | XY 平面居中，`radius` 是到管中心的半径，默认 0.75，`tube-radius` 默认 0.25 | `surface` |
| `"axis-grid"` | 局部坐标系的三轴和网格。`radius` 默认 5，`segments` 默认 5 | `axes`、`grid` |

尺寸字段使用 `float`。尺寸范围为 0.001 到 200，锥顶半径还可取 0。胶囊总高度至少为直径，圆环管半径须小于主半径。无效尺寸会跳过该行。圆柱和圆锥可用 `capped: false` 去掉端盖。

`segments` 和 `rings` 使用 `int`，最大值为 64。它们分别控制周向和纵向细分。平面和盒面使用两个方向的网格细分，胶囊的 `rings` 表示每个半球的细分数。GPU 绘制、阴影、射线和球体扫掠共用三角网格，圆环的空心区域可以穿过。相同参数共享准备后的网格，改颜色、材质或物体变换时复用网格。 [参数化网格示例](../examples/puzzle3d/parametric_geometry.xr)

运行时可为生成网格、导入的 glTF 和各级 LOD 使用 GPU 索引。只有位置、法线、UV、颜色以及适用的切线、光照贴图坐标、关节权重和形变增量全部一致时才合并顶点。颜色、阴影、深度和运动向量共用该索引，并沿用图元顺序和材质分段。Rust 的 `Renderer::scene_draw_stats()` 提供 `mesh_vertex_bytes_uploaded`、`mesh_index_bytes_uploaded`、`mesh_deformation_bytes_uploaded` 和 `indexed_mesh_uploads`。`color_vertices` 统计提交的顶点引用数。

#### 局部坐标轴和网格

将场景行的 `geometry.shape` 设为 `"axis-grid"`，在该行局部坐标系内绘制有限的坐标参考线。可通过该行和父节点的平移、旋转和缩放，将参考线挂到模型、工具或机械关节上。

```xr
struct AxisGuide {
    shape: string, radius: float, segments: int,
    axis-lines: bool, grid-xy: bool, grid-xz: bool, grid-yz: bool,
}
```

`radius` 是原点到各边界的距离。`segments` 是半轴的网格格数，范围 1 到 64。`axis-lines` 用红、绿、蓝显示 X、Y、Z 轴，默认开启。`grid-xy`、`grid-xz` 和 `grid-yz` 分别启用三个局部平面，缺省只开启 XZ。全部关闭时该行保留变换和子节点，省去网格绘制。

可在 `material-slots.grid` 设置 `base-color` 和 `opacity`。默认网格使用 `#cccccc` 和 0.5 的不透明度。`material-slots.axes` 可设置 `line-width`，轴色来自顶点颜色。线段和场景几何共用深度测试。可像示例一样在辅助行设置 `pickable: false` 和 `casts-shadow: false`，让场景的交互和阴影聚焦在实际模型上。移动辅助行或修改材质时会复用 GPU 顶点。 [坐标轴和网格示例](../examples/puzzle3d/axis_grid.xr)

#### glTF 点、线和三角面

`@mesh-url` 可从同一个 glTF 网格导入点、独立线段、折线、闭合折线和三角面。可以混用有索引和无索引的分段。导入时折线会展开成线段列表，闭合折线额外连接末点和首点。GPU 按各分段的材质和拓扑绘制，点和线默认覆盖一个视口纹素。开启 `debug-wireframe` 后会显示三角形边缘，资产里的点和线仍按各自的拓扑绘制。

glTF 点和线缺少 `NORMAL` 时，按线性底色乘顶点色，再加上自发光（含贴图）进行绘制。提供 `NORMAL` 后参与场景光照，提供同一 UV 集的 `TANGENT` 后可使用法线贴图。共用材质的分段各自采用对应的着色方式，VS Code 悬停会列出资产里三类点线分段的数量。 [点线材质示例](../examples/puzzle3d/point_line_lighting.xr) · [glTF 规范](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#point-and-line-materials)

材质记录或材质槽可以声明 `point-size: float`。默认值为 1，单位是当前渲染目标的像素。更大的值按点中心绘制屏幕空间方形，点的位置、深度和材质属性沿用原顶点。颜色、深度、阴影和运动向量使用同一个方形。动态修改大于 1 的尺寸会复用同一份 GPU 几何。该字段适用于 glTF 和 `geometry.topology: "points"`。 [可调点大小示例](../examples/puzzle3d/wide_points.xr)

线材质可声明 `line-width: float`，单位同样是当前渲染目标的像素，默认值为 1。更宽的线段在投影后沿屏幕法线展开。各段使用平头端点，条带和闭合折线沿用导入或自定义网格的线段拓扑。两个端点分别按当前姿态计算蒙皮、形变和材质顶点位移，颜色、深度、阴影和运动向量会共用线宽。已展开的线段支持在运行时调整宽度并复用 GPU 几何。 [可调线宽示例](../examples/puzzle3d/wide_lines.xr)

视口的点选、命中列表和框选会使用点和线的屏幕覆盖范围。点命中返回中心位置，线命中返回中心线上对应的位置以及透视正确插值的 UV。布局视口使用实际渲染纹理尺寸，显式传入视口尺寸的 `Scene3D.hit-camera` 系列按该坐标空间计算覆盖。世界射线、网格碰撞、基于面积的粒子发射和光照贴图烘焙使用三角面。 [点线拾取示例](../examples/puzzle3d/raster_picking.xr)`auto-lod` 简化三角面时保留原来的点和线。VS Code 悬停 `@mesh-url` 可以看到各 glTF 图元模式的分段数量。 [点、线和三角面混合示例](../examples/puzzle3d/primitive_modes.xr)

#### 自定义网格

`geometry` 记录也可声明 `vertices: [Vertex]` 、可选的 `indices: [int]` 和 `topology: string`，直接绑定应用生成的顶点与索引。两张表都为空时，该行可以使用自己的 `mesh` 或作为只提供变换的节点。

```xr
struct Vertex {
    position: point3d, normal: vector3d, u: float, v: float,
    u1: float, v1: float, color: color,
}
struct MeshSubset { offset: int, count: int, name: string }
struct MeshData { vertices: [Vertex], indices: [int], topology: string, subsets: [MeshSubset] }
```

顶点必须声明 `position`。省略 `normal` 或设置零向量时，运行时根据共享顶点相邻的三角形生成面积加权法线。`u`、`v` 默认为 0。`u1`、`v1` 可为使用第二组 UV 的材质贴图提供坐标，省略时沿用第一组的对应分量。顶点色默认白色。索引从 0 开始。省略索引表或传空表时，按顶点顺序组装图元。三角形正面按逆时针绕序定义。点和线省略法线时采用局部 +Z 方向。

| `topology` | 元素如何组成图元 |
| --- | --- |
| `"triangles"` 或空字符串 | 每三个元素组成一个三角形。省略字段时采用此模式。 |
| `"triangle-strip"` | 每三个相邻元素组成一个三角形，绕序交替调整。 |
| `"triangle-fan"` | 每个三角形共享第一个元素。 |
| `"points"` | 每个元素绘制一个点。 |
| `"lines"` | 每两个元素绘制一条独立线段。 |
| `"line-strip"` | 依次连接相邻元素。 |
| `"line-loop"` | 依次连接相邻元素，再连接末尾和开头。 |

`topology` 可绑定到属性并在运行中切换。VS Code 会补全可用的字符串值。 [动态拓扑示例](../examples/puzzle3d/authored_topology.xr)

可选的 `subsets` 表为连续图元指定材质槽。例如 `MeshSubset { offset: 6, count: 9, name: "trim" }` 将从第 6 个索引开始的三个三角形交给 `trim`。无索引表时，范围直接按顶点计算。范围不得重叠或越界，每张表最多 256 段。未分配部分使用 `surface`。每段都须包含完整的图元。例如独立三角形要求每段长度为 3 的倍数，独立线段要求每段长度为偶数。条带和扇面从每段开头重新组装，闭合折线在本段内闭合。相邻同名分段可合并绘制，保留各段的连接方式。按名称或 `#N` 从 `material-slots` 选择材质，数字按槽位第一次出现的顺序编号。VS Code 可以从同一记录里的分段字面量补全槽名。

修改材质槽名称会复用 GPU 顶点缓冲。更新条带、闭合折线或扇面的分段边界会重新组装图元。非法范围会跳过该网格，修复后自动恢复。 [多材质分段示例](../examples/puzzle3d/mesh_subsets.xr)

每个网格最多 60,000 个源顶点和 180,000 个索引，展开后的顶点引用上限也是 180,000。位置和 UV 值的绝对值上限为 10,000。未知拓扑、越界索引、不完整的分段或退化三角形会让这一行暂时跳过绘制和查询，修复数据后会恢复。用 `Model.set` 修改顶点表或索引表可直接更新绘制、阴影、拾取和球体扫掠。外层物体列表可保持原有行身份，相同顶点和索引数据共享准备好的网格。 [可编辑三角网格示例](../examples/puzzle3d/authored_mesh.xr)

记录可以添加 `parent: string`、`visible: bool` 和 `pivot-x`、`pivot-y`、`pivot-z` 三个 `float` 字段。父节点用同一列表里的唯一 `id` 引用，空父引用表示根节点。写 `mesh: ""` 可以创建只提供变换的节点，例如先定义 `id: "hinge"` 的门轴，再在门的记录里设置 `parent: "hinge"`。父节点可以在子节点之后声明。子节点的位置、旋转和缩放都相对父节点，局部枢轴会映射到该行的 `x`、`y`、`z`。省略这些可选字段时，父引用为空、可见、枢轴为原点。

父节点隐藏、父引用缺失或有歧义、或者链路形成循环时，对应子树会从绘制、投影和拾取中跳过。多级旋转和非均匀缩放按仿射变换合成，拾取与光照使用同一世界坐标。相机绕视和灯光更新会复用场景几何未变的实例缓冲区。

`@mesh-url` 以声明所在的 `.xr` 文件为基准，接收 glTF 2.0 的 `.glb` 或 `.gltf`。导入器读取默认场景的节点变换、网格和每个图元的底色材质。底色由 glTF 的 `baseColorFactor`、顶点色、底色纹理和记录的 `color` 相乘。保留模型原底色时可将 `color` 设为白色。纹理支持内嵌数据和相对文件、重复与镜像寻址，以及最邻近、线性和 mip 采样。

glTF 材质贴图支持 PNG、JPEG 和 `EXT_texture_webp`。纹理可读取外部 WebP、内联数据 URI 或 GLB 的缓冲视图。指定 WebP 时可省去 PNG/JPEG 回退文件的读取和构建依赖。静态 WebP 保留透明度，沿用材质槽的 sRGB 或线性采样规则和 mip 生成。VS Code 悬停 `@mesh-url` 可查看资产是否声明此扩展。 [贴图对照示例](../examples/puzzle3d/webp_textures.xr) · [EXT_texture_webp 规范](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Vendor/EXT_texture_webp)

`KHR_texture_basisu` 支持外部、内联及 GLB 内嵌的 Basis KTX2 贴图。可以使用 ETC1S/BasisLZ，或原始和 Zstandard 封装的 UASTC LDR。材质槽会检查 sRGB 颜色和线性数据的编码，透明度和文件自带的 mip 层随资源保留。多个备选编码并存时优先选择 Basis，构建只依赖实际读取的文件。VS Code 悬停 `@mesh-url` 会显示扩展。 [Basis 对照示例](../examples/puzzle3d/basis_textures.xr) · [KHR_texture_basisu 规范](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_texture_basisu)

声明 `KHR_mesh_quantization` 的 glTF 可用 8 位或 16 位整数存储位置、法线、切线、UV 和相关形变通道，支持规范允许的归一化、非归一化和稀疏访问器。解码沿用节点变换、蒙皮逆绑定矩阵和 `KHR_texture_transform`。AOT 嵌入准备后的网格，解释器从原始资产准备同样的几何。VS Code 悬停 `@mesh-url` 会显示资产的量化扩展。 [量化与浮点对照示例](../examples/puzzle3d/quantized_mesh.xr) · [Khronos 规范](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_mesh_quantization)


glTF 缓冲视图也可用 `EXT_meshopt_compression` 或 `KHR_meshopt_compression` 候选规范编码。导入器支持属性、三角索引和通用索引序列，以及八面体、四元数、指数和 KHR 颜色过滤器。压缩的动画流与顶点流使用同一解码入口。资源依赖只包含实际读取的缓冲，带压缩数据的缓冲视图可跳过未压缩副本。 [压缩与原始资产对照](../examples/puzzle3d/meshopt_assets.xr) · [EXT 规范](https://raw.githubusercontent.com/KhronosGroup/glTF/main/extensions/2.0/Vendor/EXT_meshopt_compression/README.md) · [KHR 候选规范](https://raw.githubusercontent.com/KhronosGroup/glTF/main/extensions/2.0/Khronos/KHR_meshopt_compression/README.md)

`KHR_draco_mesh_compression` 可导入 GLB 或外部缓冲中的三角网格。三角带按解码后的三角面顺序展开，压缩属性与未压缩的权重、形变或动画数据可以共存。独立存放的回退缓冲只在其他访问器仍引用它时读取。AOT 嵌入准备后的网格，解释器和运行时网格加载器使用同一份解码逻辑。VS Code 悬停 `@mesh-url` 可查看资产声明的 Draco 扩展。 [蒙皮与形变对照](../examples/puzzle3d/draco_assets.xr) · [Khronos 规范](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_draco_mesh_compression)

用 `@mesh-url("models/ridge.png")` 可以从 8 位或 16 位灰度 PNG 生成高度图地形。每个像素提供一个线性高度样本，黑色对应局部 Y = 0，白色对应 Y = 1。图片从左到右映射到局部 X，从上到下映射到局部 Z。地形在 XZ 平面内居中，基础宽深各为 1，用模型的 `scale-x`、`scale-y`、`scale-z` 设置实际范围。

每个网格单元生成两个三角形，网格边缘和内部使用邻近高度计算平滑法线。物体使用默认的粗糙漫反射材质，可用记录的 `color` 上色。绘制、阴影、视口点选和世界射线查询都使用该网格。PNG 每边至少需要两个样本，单个地形最多 150,000 个网格单元。

可用 `@mesh-url("models/ridge.png", lightmap-uv, auto-lod)` 生成烘焙 UV 和远景简化网格。光照 UV 用单张 XZ 投影图表覆盖地形。AOT 构建时准备顶点，解释器在加载时准备，在帧间复用 GPU 网格。VS Code 可补全 PNG 路径、打开源文件，并在悬停时查看尺寸和位深。 [地形点选与放置示例](../examples/puzzle3d/heightfield.xr)

glTF 材质使用金属度与粗糙度模型。导入器读取 `metallicFactor`、`roughnessFactor`、`metallicRoughnessTexture`、自发光和遮蔽参数。金属度和粗糙度分别来自组合贴图的 B、G 线性通道。遮蔽使用 R 通道调节环境光，自发光贴图按 sRGB 采样。每个材质可以使用两组纹理坐标。声明 `KHR_materials_unlit` 的材质只使用底色和透明度。

`KHR_materials_clearcoat` 支持独立的清漆强度、粗糙度和法线。强度和粗糙度因子分别乘以线性贴图的 R、G 通道。清漆根据自身的法线和菲涅耳反射影响直射光及环境反射，基础材质的透明度和拾取规则仍由底色决定。强度为 0 时跳过清漆贴图与着色。清漆法线可以使用第二组 UV，此时使用对应的切线空间。

`KHR_materials_emissive_strength` 在材质准备时把发光倍数乘进线性发光因子。HDR 视口会保留高于 1 的发光值供色调映射使用。可在 VS Code 悬停 `@mesh-url` 查看资源声明的这两项材质扩展。 [材质对照示例](../examples/puzzle3d/materials.xr)

`normalTexture` 使用线性 RGB 表示切线空间法线。`scale` 控制贴图在切线和副切线方向上的扰动强度。导入器使用模型提供的切线，缺少切线时在原始几何上用 MikkTSpace 生成，再应用节点的镜像和缩放变换。法线贴图影响光照。拾取继续使用模型的三角面。

`OPAQUE` 以不透明表面绘制。对 `MASK`，绘制和拾取都应用 alpha 阈值，射线可以穿过被裁剪的区域。`BLEND` 在不透明和裁剪子网格之后绘制。透明子网格按包围盒中心的相机深度从远到近排序，测试已有深度，在同一个视口附件中以线性颜色混合。相交的透明面采用子网格排序。拾取选择最近的可见表面，跳过零 alpha 的混合表面，纹理 alpha 以基础层的放大滤波方式采样。

模型记录和声明式 `Model3D` 可设置 `depth-bias: float`。默认 0，单位与场景坐标相同。正值将透明子网格的排序键推远，使它较早绘制。负值使它较晚绘制。偏移用于按深度排序的透明合成，几何深度、着色、阴影和拾取仍使用真实位置。只改变偏移时，渲染器会重新排序并继续复用 GPU 网格和实例缓冲。加权透明继续按片元的真实深度计算权重。

设置 `order-independent-transparency: true;` 可以让视口使用加权顺序无关透明。它按每个片元的相机深度和不透明度加权，在相交处也能反映两边不同的前后关系。加权结果是透明叠色的近似，适合重叠的半透明模型。默认仍使用子网格排序。

加权透明复用不透明几何的深度，允许同网格的透明实例合批。开启 MSAA 时按样本合成，HDR 视口在合成后做色调映射。视锥裁剪后没有可见透明实例时，视口沿用普通颜色通道。`Renderer::scene_draw_stats()` 的 `transparency_composites` 记录累计合成次数。拾取仍返回实际最近的可见表面。 [相交透明面示例](../examples/puzzle3d/transparency.xr)

#### Wavefront OBJ 网格

`mesh: @mesh-url("models/concave-panel.obj")` 可导入静态 Wavefront 网格。顶点位置、UV 和法线可用不同索引，也可使用相对当前列表末尾的负索引。平面多边形可包含凹角，每面最多 64 个顶点。导入器保持面绕序，并三角化后交给绘制、阴影和拾取。缺失法线时沿用 `s` 平滑组，关闭平滑的面使用面法线。UV 的 V 轴转换成纹理的从上到下坐标。

`mtllib` 相对于 OBJ 文件，`map_Kd` 相对于定义它的 MTL 文件。支持 `Kd`、`Ke`、`Ns`、`d`、`Tr`、`illum 0` 和 PNG、JPEG、WebP 底色贴图。贴图的 `-clamp`、`-s` 和 `-o` 分别设置边缘寻址、缩放和偏移。相同贴图共享已准备的像素和 mip 链。 `usemtl Trim` 可用 `material-slots` 的 `slot: "Trim"` 覆盖，编号按首次使用顺序分配，未指定材质的面使用 `#default`。

Bazel 的 `xr_ui_library(assets = [...])` 要声明 OBJ、MTL 和实际使用的贴图。AOT 嵌入准备好的网格，解释器加载同一资产，预览会追踪这些文件的变化。OBJ 也支持 `lightmap-uv` 和 `auto-lod`。VS Code 可以补全文件与材质槽，并显示源顶点和面数。打开示例预览或运行 `bazel run //examples/puzzle3d:play_wavefront`，比较穿过凹口与命中前板的距离，以及材质覆盖。 [OBJ 示例](../examples/puzzle3d/wavefront.xr)

#### 立体文字几何

在模型的 `geometry` 记录设置 `shape: "text"`。用 `text: string` 指定内容，`font: Font` 选择字族、字重与斜体。字体的 `size` 控制曲线细分精度。每个 em 的世界尺寸由 `text-scale: float` 决定，默认 1。`depth: float` 沿 +Z 拉伸文字，默认 0.2。原点位于背面基线左端，深度为 0 时生成平面文字。

可以用 `import "fonts/my-font.ttf";` 声明随应用分发的字体文件，并在 Bazel UI 目标的 `assets` 中列出该文件。几何生成优先使用应用导入的匹配字族，再查系统字体。换行、双向文本和字体回退沿用字形塑形后的位置。字形中间的镂空也会参与拾取。

生成的材质槽为 `front`、`back` 和 `side`。这些部分沿用普通网格的材质、投影、阴影和命中测试。调整物体变换或颜色可复用 GPU 网格，调整深度或文字缩放会复用塑形和三角剖分结果。预览中选择 `TextGeometryDemo`，或运行 `bazel run //examples/puzzle3d:play_text_geometry`。示例附带专为几何示例绘制的字体。 [立体文字示例](../examples/puzzle3d/text_geometry.xr)

给几何记录添加 `asynchronous: bool` 并设为 `true` 后，缓存未命中的文字在后台生成。`Scene3D.geometry-status(model, "letters")` 返回当前快照中指定对象的状态，值为 `"empty"`、`"loading"`、`"ready"` 或 `"error"`。`Scene3D.geometry-error(model, "letters")` 返回出错原因。普通网格已就绪时也会返回 `"ready"`。状态可绑定到界面，窗口和预览会在完成后刷新。加载期间文字几何为空，节点的变换与子节点继续生效。修改文字后，旧请求的结果不会覆盖当前几何。示例可用「Async」复选框切换模式。

#### SVG 路径挤出几何

给 `Model3D.geometry` 或模型记录的 `geometry` 设置 `shape: "path"`。字段 `path: string` 接受与 `Path.commands` 相同的 SVG 路径字符串，包括相对坐标、曲线和弧线。路径映射到 XY 平面，保留原点，SVG 的向下 Y 轴映射为 3D 的向上 Y 轴。用 `path-scale: float` 设置每个路径单位对应的世界尺寸，默认 1。`depth: float` 沿 +Z 挤出，默认 0.2。深度为 0 时只生成平面。

默认使用非零环绕填充，设 `even-odd: true` 时使用奇偶填充。同一条轮廓也可绑定给 2D 的 `Path.commands` 与 `fill-even-odd`，让两处保留相同开孔。未闭合子路径按填充规则闭合。网格的 `front`、`back`、`side` 材质槽分别控制正面、背面和侧壁，深度为 0 时仅有 `front`。渲染和射线查询共用三角面，射线可以穿过镂空或命中内侧壁。

相同路径、填充规则和缩放共享剖分结果，只有深度变化时可直接复用。改变材质或节点位姿时继续使用同一网格。开启 `asynchronous: true` 可以后台生成，并通过 `Scene3D.geometry-status` 和 `Scene3D.geometry-error` 查看状态。每条路径最多 32,768 字节，细分后的路径事件不超过 8,192 个，缩放后坐标的绝对值不超过 10,000。几何为空或编辑无效时，节点和子树仍可保留，修正路径后重新显示。运行 `bazel run //examples/puzzle3d:play_path_geometry`，或在 VS Code 打开示例预览，切换填充和厚度观察 2D 轮廓与 3D 网格。 [SVG 路径挤出示例](../examples/puzzle3d/path_geometry.xr)

#### 运行时加载 3D 资产

Rust 应用可用 `xrack_scene_import::load_mesh_file(path, options)` 加载本地 OBJ、glTF、GLB 或 PNG 高度图。导入器返回准备好的 `MeshAsset3D` 和它读取的文件集合，工作线程可把资产发送给 UI 线程。Python 的 `xrack.load_mesh_file(path, auto_lod=False, lightmap_uv=False)` 返回同一种资产，可以用 `asyncio.to_thread` 放在后台执行。

在 `.xr` 中声明 `in property <meshasset3d> loaded;`，可在场景记录字面量里写 `mesh-asset: root.loaded`。该行的变换、动画、材质、层和拾取沿用原有设置。自定义 `geometry` 优先，空资产回退到同一行的 `mesh`，可用于加载前的占位。将准备好的资产赋到属性只传递共享句柄。相机或物体变换继续复用 GPU 网格。

用 `bazel run //examples/puzzle3d:play_runtime_mesh` 打开系统文件选择器。这个示例会在后台导入，完成后通过弱句柄更新原窗口。导入失败会显示错误并保留上一个模型。也可在命令末尾加 `-- /path/to/model.obj` 指定启动模型。 [运行时加载示例](../examples/puzzle3d/runtime_mesh.xr)

#### 声明式 3D 节点与 Item2D

空间属性可以使用 `animate position, orientation, scale { duration: 300ms; }`，也可以在 `states` 的 `in`、`out` 或 `in-out` 中声明过渡。点和向量按分量插值，四元数沿最短旋转弧进行球面插值。中途改变目标时，从当帧已采样的姿态接续。视口绘制、世界位姿和射线拾取都读取该帧更新后的 3D 几何。 [空间过渡示例](../examples/puzzle3d/spatial_transitions.xr)

`Camera3D` 可以对 `field-of-view`、`near-clip`、`far-clip`、正交宽高、视锥的四条边以及 `camera-clip-normal` 使用同一套过渡。运行时先按声明单位插值，再构造当帧镜头。主视口与具名相机查询的投影、裁剪和拾取使用相同的镜头。直接声明、`Loader3D` 装载和 `Repeater3D` 实例中的参数化镜头都能过渡。自定义镜头由绑定的 `camera-projection` 矩阵驱动。在 VS Code 打开示例并选中 `AnimatedCameraLenses`，点击 **Change lens** 查看三种镜头的变化。 [相机示例](../examples/puzzle3d/spatial_camera_lenses.xr)

可以在 `SceneView3D` 内嵌套 `Node3D`、`Model3D`、`Camera3D`、`Light3D`、`ReflectionProbe3D` 和 `Item2D`。子节点使用父节点的局部坐标系。公共变换是 `position: point3d`、`orientation: quaternion3d`、`scale: vector3d` 和 `pivot: point3d`，默认使用原点和单位变换。给节点声明 ID 后可用它选相机或识别拾取结果。嵌套节点使用父子路径，例如 `rig/eye`。视口已有的 `model` 仍可提供额外的记录或场景对象。

- `Node3D` 提供分组和局部变换。父节点不可见时，整个分支隐藏。
- 空间节点的 `opacity: float` 默认为 1，按父子层级相乘。它应用于模型和 `Item2D`，也跨过通过 `scene-model` 挂载的 `Loader3D` 和 `Repeater3D` 分支。可用 `animate opacity` 或状态过渡让整组内容淡入淡出。有效透明度为 0 时，模型和面板退出绘制与拾取，子场景保留原实例。 [挂载透明度示例](../examples/puzzle3d/spatial_transitions.xr)
- 通过声明式节点或空间组件实例的 ID 直接读取 `world-position: point3d`、`world-orientation: quaternion3d`、`world-scale: vector3d`，例如 `target.world-position`。这些属性来自所属视口准备好的场景，使用同一份层级变换、枢轴和物理位姿。视口完成准备后 `world-pose-ready: bool` 为真。 [节点世界位姿示例](../examples/puzzle3d/node_world_pose.xr)
- `Model3D.bounds` 返回初始网格在模型局部坐标系中的 `bounds3d`。网格就绪后，模型、父节点或视口隐藏时仍可读取局部包围盒。加载器和重复器隐藏时也会发布各自组件的局部包围盒。空间节点的 `world-bounds` 返回当前姿态下整条可绘制分支的世界坐标包围盒，包含已挂载的子场景和实例，以相机选择 LOD 之前的几何为准。网格未就绪时局部盒的 `valid` 为假，分支没有可绘制几何时世界盒为空。在 VS Code 中可选择 `SpatialBoundsDemo` 查看两种坐标系下的结果。 [包围盒示例](../examples/puzzle3d/spatial_transitions.xr)
- `Node3D.scene-model` 和 `Model3D.scene-model` 接收 `scenemodel3d`。可以在节点上直接绑定 `Loader3D.scene-model` 或 `Repeater3D.scene-model`。挂载内容继承节点的局部坐标、动画挂点和已解析的物理位姿，随父节点的可见状态装卸。模型自己的几何和已有子节点可同时绘制。重复绑定同一场景时各节点有独立的挂接身份。挂接几何继承父分支的 LOD 显隐和渐变，拾取和附属灯光等非渐变对象按主导分支选择。预览树按当前视口的相机标记活动分支。 [声明式挂接示例](../examples/puzzle3d/node_scene_attachment.xr)
- `Model3D` 用 `mesh: string` 绑定图元或 `@mesh-url`，也可绑定 `mesh-asset: meshasset3d`。支持 `color`、`pickable`、`casts-shadow` 和 `receives-shadow`。
- `Model3D.material` 接收现有 PBR 材质记录，`material-slots` 可按网格材质槽覆盖，例如 `default-slot` 或带 `slot: string` 的材质记录。
- `Model3D.geometry` 直接接收参数化形状或自定义顶点、索引和材质分段记录。有效几何优先于 `mesh-asset` 和 `mesh`。空形状名或空顶点列表沿用既有网格回退。
- `instance-table: instancetable3d` 可以绑定 `Scene3D.instance-table`、随机实例表或文件表。它支持 `instance-start-index`、`instance-count-override`、`instance-depth-sorting` 和 `instance-has-transparency`，点击查询沿用准备后的实例。
- 在 `Model3D` 中直接绑定 `animation`、`animation-time` 和 `animation-loop` 播放 glTF 片段。用 `animation-to`、`animation-to-time`、`animation-to-loop` 和 `animation-blend` 配置混合。`morph-weights` 接收以形变目标为字段的浮点记录。 [声明式 Model3D 示例](../examples/puzzle3d/model3d_features.xr)
- `Model3D.animation-layers` 接收动画层记录列表。每条记录必填 `clip: string`，可用 `time`、`looping`、`weight`、`root-node` 和 `mode` 控制采样、权重和作用范围。基础动画混合后按列表顺序应用各层，支持 `override` 和 `additive`。
- `Model3D.animation-node-overrides` 在动画层之后覆盖 glTF 节点的局部姿态。每条记录必填 `node: string`，可选 `translation: vector3d`、`rotation: quaternion3d`、`scale: vector3d` 和 `weight: float`。节点可用唯一名称、路径或 `"#源索引"`。
- `Model3D.skin-joints` 为含 `skin-weights` 的自定义几何绑定骨架，两项需要同时声明。关节记录的 `node: string` 使用所在 `SceneView3D` 内的节点路径，例如 `"rig/hinge"`。可选 `inverse-bind` 是含 `m11` 到 `m44` 浮点字段的矩阵记录，省略时用单位矩阵。蒙皮权重中的 `joint` 是关节列表的从零开始索引。用 `Loader3D` 复用场景时，关节路径仍从被加载的场景解析。 [动画层和蒙皮示例](../examples/puzzle3d/model3d_deformation.xr)

- `Model3D.material-variant` 可绑定 glTF 材质变体名称或 `"#索引"`。变体的透明遮罩同时作用于绘制和拾取。空选择器或找不到的变体沿用原材质。
- `Model3D.imported-camera-overrides` 和 `Model3D.imported-light-overrides` 接收记录列表，每条记录以 `node: string` 选择资产内的相机或灯光节点。镜头可以调整视场角、宽高、裁剪面和反向深度，灯光可以调整启用状态、强度倍率、色调和投影开关。这些绑定也可在 `Loader3D` 装载的场景内使用。VS Code 从模型引用的 glTF 补全变体及对应类型的节点。 [声明式资产控制示例](../examples/puzzle3d/model3d_asset_controls.xr)

- 在 `Node3D` 或 `Model3D` 上设置 `lod-switch: true`，让直属子节点按 `lod-min-distance` 切换整棵分支。用 `lod-camera` 选择具名参考相机，或留空使用当前绘制相机。`lod-fade-distance` 可独立设置切换渐变。分支内的雾体等场景附件随级别切换。
- 需要保持原节点身份并只换网格时，用另一个 `Model3D` 的 `lod-of` 指向主模型路径，配合 `lod-min-distance` 或 `lod-max-size` 设置距离或像素阈值。替换使用主模型的姿态和拾取身份。`lod-bias` 和 `camera-lod-bias` 的默认值为 1，设为 0 时使用主网格或最近的分支。VS Code 可补全同一声明式视口里的参考相机和主模型，并跳到定义。 [声明式 LOD 示例](../examples/puzzle3d/spatial_lod.xr)

- `Model3D.instance-of` 可引用同一场景的原型路径。原型设为 `instance-template: true` 时，只提供网格和材质。用 `instance-root` 指定实例坐标系，实例可以继承原型的坐标根，也可以指定各自的根。
- `instance-data` 接收含 `x`、`y`、`z`、`w` 四个浮点字段的记录。Shader 与实例查询都可以读取这些通道。`instancing-lod-min` 和 `instancing-lod-max` 限制实例的可见距离，`instancing-lod-factor` 固定网格级别。配对的 `instance-shadow-bounds-min` 和 `instance-shadow-bounds-max` 在实例坐标系中定义阴影拟合范围。VS Code 可补全原型和坐标根路径，并跳转到定义。 [声明式实例示例](../examples/puzzle3d/spatial_instancing.xr)

- `Model3D.random-instances` 用带 `count: int` 的记录生成实例，可配置种子、位置网格、旋转、缩放、颜色和四个自定义数据通道。配置相同时，增减数量会保留原有索引的样本。`instance-start-index` 和 `instance-count-override` 可截取实例窗口，拾取仍报告原始索引。已装载的 `instance-table` 优先。数量为 0 时显示空批次，`enabled: false` 且没有已装载的实例表时显示单个模型。 [声明式随机实例示例](../examples/puzzle3d/spatial_random_instances.xr)

- `Model3D.depth-bias: float` 调整常规透明混合的排序键，默认 0。正值让模型较早绘制，世界位姿、拾取和阴影沿用实际几何。加权透明直接按片元深度合成。`motion-vector-enabled: bool` 和 `motion-vector-scale: float` 分别控制时域重投影的参与状态和位移倍率，默认 `true` 和 1。VS Code 场景树可以查看挂载模型的实际设置。 [声明式渲染控制示例](../examples/puzzle3d/spatial_render_controls.xr)

- `Model3D.lightmap: image` 可直接绑定烘焙图集。`lightmap-u`、`lightmap-v`、`lightmap-width`、`lightmap-height` 指定归一化图块，`lightmap-mode` 和 `lightmap-intensity` 控制运行时采样。用 `bake-role`、`lightmap-size` 或 `lightmap-texels-per-unit` 将同一批声明式节点用于离线烘焙。挂载到 `Loader3D` 的可见场景也会继承图集绑定。 [声明式光照贴图示例](../examples/puzzle3d/spatial_lightmaps.xr)

- `Light3D` 用 `kind` 选择 `point`、`directional` 或 `spot`，通过节点的位姿定位灯光。可配置颜色、强度、范围、锥角和阴影。
- `Light3D` 的阴影采样可逐灯设置 `shadow-filter`、`shadow-strength`、`shadow-radius`、`shadow-world-radius` 和 `shadow-bias`。深度图可逐灯设置分辨率、精度、覆盖距离、级联数量和分割点。指定 `bake-mode` 时，离线烘焙与实时渲染读取同一份灯光定义。
- `Light3D.scope` 使用所属场景内的具名路径，例如 `"rig/floor"`。灯只照亮这个节点及其后代。空路径照亮整个视口，无法解析的路径让灯停用。带作用域的灯参与直接照明和符合 `bake-mode` 的离线烘焙。实时阴影与体积雾散射由全局灯提供。两个 `Loader3D` 实例可以复用同样的节点名，每盏灯仍在自己的子场景里解析作用域。卸载时一起移除灯光。 [声明式灯光示例](../examples/puzzle3d/spatial_lights.xr)
- `ReflectionProbe3D` 用 `box-size` 定义影响范围。可以绑定立方贴图、环境图或捕获实时场景。探针的位置和范围跟随父节点，也可设置清屏颜色、图层、刷新模式和逐面捕获。
- 声明式反射探针随 `Loader3D` 子场景装卸，捕获位置和影响盒跟随挂载变换。同名探针按各自的挂载身份保留实时立方体贴图，卸载一个场景后可以继续复用其他探针的捕获。用 `capture-revision` 单独刷新目标探针。 [装载反射探针示例](../examples/puzzle3d/spatial_reflections.xr)
- `FogVolume3D` 声明局部体积雾。`size: vector3d` 指定盒或椭球的完整尺寸，默认各轴为 1。`fog-shape` 接受 `box` 或 `sphere`，默认 `box`。`density: float` 默认为 0.25，设为 0 会停用雾体。可绑定 `color`、世界高度渐变及 `fog-noise-amount`、`fog-noise-scale`、`fog-noise-offset`。雾体随父节点变换和 `Loader3D` 实例装卸，主视口与具名颜色捕获各自按相机和图层筛选雾体。 [声明式雾体示例](../examples/puzzle3d/spatial_fog.xr)
- `Camera3D` 默认使用 45 度透视视角。可设置 `field-of-view`、`near-clip`、`far-clip`。省略 `camera-kind` 时，正值 `orthographic-height` 仍可切换到指定可见高度的正交投影。
- `camera-kind` 可显式选择 `perspective`、`orthographic`、`frustum` 或 `custom`。透视镜头用 `camera-fov-axis` 选择 `vertical` 或 `horizontal`。正交镜头可用 `orthographic-width` 和 `orthographic-height` 独立控制覆盖范围。省略宽度时，默认横向范围按纵向范围和视口比例计算。
- 偏轴透视和正交镜头支持 `camera-left`、`camera-right`、`camera-bottom`、`camera-top`。偏轴透视的边界位于近裁剪平面，正交镜头的边界直接使用相机局部世界单位。显式边界覆盖各侧的默认范围。
- `custom` 使用 `camera-projection` 的 4×4 矩阵记录。字段 `m11` 到 `m44` 均为 `float`，按行、列编号。用 `camera-clip-space` 选择 `webgpu` 或 `opengl` 深度约定，默认 `webgpu`。自定义投影的裁剪面由矩阵决定。
- `camera-reverse-depth: bool` 控制反向深度。内建镜头还可用 `camera-clip-normal: vector3d` 在相机局部空间倾斜裁剪平面。绘制、投影和拾取使用同一份镜头设置。显式镜头无效时，选择它的视口显示背景，拾取返回空字符串。 [声明式镜头示例](../examples/puzzle3d/spatial_camera_lenses.xr)
- `Item2D` 接受常规 2D 控件，需指定正的 `width` 和 `height`。局部原点是左上角，`units-per-pixel` 默认 0.01。绘制继承父节点的变换，视口中的 3D 深度控制遮挡，鼠标位置映射回控件自己的像素坐标。
- `Item2D.billboard-mode: string` 默认是 `"none"`，使用组件声明的 3D 朝向。`"screen-aligned"` 使面板平行于当前相机的成像平面，并跟随相机的滚转。`"upright"` 只绕场景的 Y 轴转动，让面板保持竖直。两种模式都沿用挂点位置和横纵缩放的大小。主视口和具名捕获各自按其相机确定朝向，反射探针的六个面共用朝向探针的平面。
- `billboard-mode: "screen-pixels"` 让面板面向相机，并按 `width` 和 `height` 保持逻辑像素大小。挂点跟随父节点，尺寸独立于相机距离和父节点缩放。面板仍参与 3D 深度遮挡，内部控件使用原来的局部像素接收输入。绑定到视口的交互捕获沿用视口逻辑尺寸，即使捕获纹理采用较低的分辨率。反射探针六面共用按 `units-per-pixel` 构建的世界平面。 [固定大小面板示例](../examples/puzzle3d/item2d_screen_pixels.xr)
- `billboard-mode: "screen-pixels-clamped"` 可用于 3D 标注和交互标签。挂点在相机画面内时，将面板向图像内侧移动到足以容纳面板的位置，仍沿用原来的逻辑像素大小和深度测试。主视口和具名捕获分别按自己的有效图像范围计算，点击与 `hit-item` 使用同一位置。超出图像大小的轴和离开画面的挂点沿用普通裁剪。额外设置的 scissor 仍会裁剪面板。在固定大小面板示例中点击 **Edge**，可切换 **Clamped / Free** 比较两种模式。 [固定大小面板示例](../examples/puzzle3d/item2d_screen_pixels.xr)
- `Item2D.panel-origin: point2d` 指定落在 3D 挂点上的面板局部像素，默认是 `Point2D.new(0px, 0px)`。例如在 80 × 38 像素的面板上设置 `Point2D.new(40px, 19px)`，会围绕中心转动，面板内控件的坐标仍从左上角算起。鼠标与 3D 场景树的点选都使用绘制平面。 [相机朝向面板示例](../examples/puzzle3d/item2d_billboards.xr)
- 在 `Item2D` 上设置 `controller-input: true`，并在视口上开启 `texture-input`，即可用 `hit-item` 或 `ray-hit-item` 获取面板的局部像素和来源标识。将 `item-source` 和 `item-position` 传给同一视口的 `set-touchpoint`。各挂点拥有独立的来源标识，`@xrack-panel/` 前缀由运行时保留。关闭控制器输入、隐藏面板或卸载挂点会取消进行中的触点。 [世界射线控制器示例](../examples/puzzle3d/spatial_controller.xr)
- `Item2D.pickable: bool` 默认 `true`。设为 `false` 时，鼠标、触摸、控制器射线和 VS Code 视口点选可以穿过面板，选择后方可用的控件或模型。切换时会取消面板上的现有指针与控制器触点。面板仍参与绘制和 3D 深度测试，内部控件仍可通过键盘和无障碍访问。VS Code 场景树可以直接选择该节点。 [交互深度与穿透示例](../examples/puzzle3d/viewport_ui_depth.xr)
- `Loader3D` 加载以 `SceneView3D` 为根的组件时，`scene-model` 会带上其中的 `Item2D`。可以直接交给视口，也可以挂在 `Node3D` 或 `Model3D` 下。同一个加载实例挂到多个位置时，每处独立计算变换、深度和捕获范围，控件状态和回调归属同一个源组件。 [挂接面板示例](../examples/puzzle3d/mounted_spatial_items.xr)

`Model3D` 的直属 `Node3D`、`Model3D`、`Item2D`、`Camera3D`、`Light3D`、`ReflectionProbe3D`、`FogVolume3D` 和 `ParticleSystem3D` 可以设置 `parent-node: string`。用 glTF 节点唯一名称、路径或 `"#源索引"` 指定挂点。子节点的变换在挂点坐标系中计算，随基础片段、交叉混合、动画层和姿态覆盖更新。绘制、投影与拾取使用同一份更新后的变换。默认空字符串使用模型自身的坐标系。非空选择器无法解析时，挂载分支暂停显示和命中。VS Code 可补全父模型引用的资产节点。 [声明式动画挂点示例](../examples/puzzle3d/model3d_attachments.xr)

`look-at: string` 可让上述视觉节点的局部 −Z 指向同一声明式视口里的目标枢轴，例如 `look-at: "rig/beacon"`。目标也可以挂在 glTF 动画节点上。用 `look-at-point: point3d` 可直接绑定目标坐标，例如 `look-at-point <- root.subject;`。具名目标为空、隐藏、缺失、重名、重合或形成朝向依赖环时，使用绑定的坐标。坐标也缺失、无效或与当前枢轴重合时，沿用声明的姿态。

相机、聚光灯和附属子节点使用约束后的姿态。可选的 `look-at-up: vector3d` 指定场景向上方向，省略时使用原姿态的 +Y。坐标和向上方向以声明它们的场景为基准。`Loader3D` 装载时，求出的朝向会随场景一起摆放。VS Code 支持补全属性和场景路径，也能跳转到具名节点。 [声明式朝向跟踪示例](../examples/puzzle3d/spatial_look_at.xr)

`Item2D` 的内容由 XRack 的 wgpu 渲染器绘制到纹理，再作为空间平面参与 3D 场景合成。平面使用场景深度进行遮挡，透明部分参与视口的透明合成。主视口和 VS Code 预览使用同一条绘制路径。

具名颜色捕获的 `renderables: "all"`、`"transparent"` 和 `"item2d"` 阶段会按图层和模型名称筛选 `Item2D`，沿用捕获相机、裁剪与场景深度。面板先进入颜色目标，再执行捕获的后处理和 mip 生成。也可通过 `capture:` 名称把结果用于其他视口和图像。动态反射探针按自身图层采样面板，同一次逐面捕获共享任务开始时的 UI 快照。布局、颜色或文字更新会按配置的刷新策略进入后续捕获。示例的模式按钮可切换直接绘制、具名捕获、反射和发布后的捕获。

视口有透明或透射网格时，面板使用与具名捕获、反射探针相同的场景合成。面板的实心像素参与深度测试，前方玻璃在其上合成，后方玻璃受实心像素遮挡。鼠标命中按面板距离分发，透明和透射材质让点击继续到面板。

打开示例可以点击 3D 平面上的按钮，前方模型挡住的区域保留 3D 遮挡。 [声明式空间控件示例](../examples/puzzle3d/spatial_items.xr)

`Model3D` 和 `Node3D` 可直接包含一个或多个 `CollisionShape3D`。形状使用父节点的局部坐标，随父级和 `Loader3D` 的变换更新。默认形状是盒体，`orientation: quaternion3d` 控制局部旋转。有形状子节点时默认参与球体和胶囊碰撞。隐藏所有形状时该节点没有碰撞几何。声明 `collidable: true` 且没有形状子节点时，球体和胶囊查询使用模型的主网格。设为 `false` 可停用阻挡。用 `trigger: true` 和闭合形状可声明非阻挡感应区。视觉射线查询仍命中渲染网格。

具名视口可用 `view.prepared-model()` 取得布局发布的 `scenemodel3d`，传给 `Scene3D.sphere-cast`、`Scene3D.capsule-walk` 或其他场景查询。快照包括声明式节点、加载场景和已解析的物理位姿。布局完成前或视口隐藏时，返回空场景。相机选择无效时仍可使用快照做世界坐标碰撞查询。球体和胶囊查询各自接收可选的图层掩码。 [声明式碰撞形状示例](../examples/puzzle3d/spatial_colliders.xr)

开启 `SceneView3D.collision-debug: bool` 可在视口叠加球体和胶囊查询使用的碰撞线框。绿色表示阻挡几何，紫色表示非阻挡感应区。调试默认关闭，线框遵循视口图层掩码。网格和变形模型使用查询所用的当前姿态，密集场景最多提交 16,384 段线。现有 `physics-debug` 可同时显示物理求解器的形状。VS Code 场景树可定位直接声明或由 `Loader3D` 挂载的具名碰撞体，并编辑 `size: Vector3D.new(...)` 的三个数值字面量。 [示例](../examples/puzzle3d/spatial_colliders.xr)

#### 声明式 3D 物理节点

将 `Physics3D.new` 创建的 `physicsworld3d` 绑定到 `SceneView3D.physics-world`。在视口内声明刚体和关节，把碰撞形状和可视网格放入对应刚体。窗口和编辑器预览在准备帧时将这些声明同步到现有物理世界。

- `RigidBody3D` 直接放在 `SceneView3D` 下。用 `body-kind` 选择 `dynamic`（默认）、`fixed`、`kinematic` 或 `trigger`。它接受 `position: point3d`、`orientation: quaternion3d`、`mass: float`、`friction: float` 和 `restitution: float`。子节点使用刚体的模拟位姿，可在子 `Model3D` 上单独配置网格缩放。
- `CollisionShape3D` 直接放在 `RigidBody3D` 下。可声明多个形状。默认形状为 `"box"`、尺寸为 `Vector3D.new(1, 1, 1)`。用 `shape: string`、`size: vector3d`、局部 `position` 和 `orientation` 配置碰撞体，网格形状还可通过 `mesh: string` 绑定资源。尺寸和形状限制与 `Physics3D.sync-bodies` 相同。刚体至少要有一个可见的碰撞形状才会进入模拟。
- `PhysicsJoint3D` 直接放在 `SceneView3D` 下。用 `first` 和 `second` 引用同视口的刚体 ID。支持 `fixed`（默认）、`spherical`、`distance`、`prismatic` 和 `revolute`，通过 `joint-kind` 选择。局部锚点是 `first-anchor` 和 `second-anchor`，局部旋转及限位与 `Physics3D.sync-scene` 的同名字段一致。 距离关节需要为 `max` 指定正的上限，`min` 默认是 0。

例如给一个刚体绑定球形碰撞体和画面网格。

```xr
ball := RigidBody3D {
    position: Point3D.new(0, 1.5, 0);
    CollisionShape3D { shape: "sphere"; size: Vector3D.new(0.7, 0.7, 0.7); }
    Model3D { mesh: "primitive:sphere"; scale: Vector3D.new(0.7, 0.7, 0.7); }
}
```

使用 `Physics3D.advance` 推进模拟。可以用 `Physics3D.body-by-id(world, "ball")` 或 `Physics3D.joint-by-id` 查询已装载的句柄。同一个世界里只有一个声明与该 ID 匹配时可通过名称取得它，已有记录声明的同名句柄优先。定义未变时，重复绘制保留句柄和模拟状态。条件分支卸载刚体时会移除关联关节，移除整个视口会清理它声明的物理对象。因此可以同时用同一个世界运行记录声明和视口声明。 [声明式物理示例](../examples/puzzle3d/spatial_physics.xr)

##### 接触材质、碰撞过滤与模拟开关

`RigidBody3D` 和 `CharacterController3D` 可把同一个记录绑定到 `physics-material`。记录可包含 `static-friction`、`dynamic-friction` 和 `restitution`，类型均为 `float`。摩擦须非负，弹性范围为 0 到 1。刚体省略的字段沿用其旧 `friction` 或 `restitution` 设置，默认分别为 0.5 和 0。角色使用相同的默认值。材质改动会在帧准备时应用到现有碰撞体，并唤醒接触中的物体。

`RigidBody3D`、`CharacterController3D` 和 `Trigger3D` 共享 `filter-group: int` 与 `filter-ignore-groups: int`。组索引范围为 0 到 31，忽略值是 32 位非负掩码。绑定其中之一时，另一项未指定则取 0。两个字段都省略时，可以用 `Physics3D.set-collision-filter` 配置分组。过滤变化在下一次步进生成接触和感应事件。

这些物理体均可绑定 `simulation-enabled: bool`。设为 `false` 后，当前帧的物理查询便会排除该物体，随后的模拟会暂停它的运动和接触。重新启用时沿用原有句柄、位姿、速度和关节。暂停期间仍可修改质量和材质。可见性的控制沿用 `visible`。在 VS Code 选择 `PhysicsBodySettingsDemo`，点击 **Step**、**Ignore group** 或 **Pause bodies**，观察感应报告。 [接触配置示例](../examples/puzzle3d/spatial_physics.xr)

##### 动态刚体的重力、阻尼与轴锁

`RigidBody3D.gravity-enabled: bool` 可关闭重力。启用时 `gravity-scale: float` 缩放世界重力，默认 1，可用负值反转方向。`linear-damping` 和 `angular-damping` 接收非负 `float`。`linear-axis-lock` 和 `angular-axis-lock` 使用 `int` 掩码，世界 X、Y、Z 轴分别为 1、2、4，组合时相加，0 表示释放各轴。未绑定的设置保留物理世界已有的值。

这些属性在帧准备时应用于动态刚体，保留已有位置、碰撞形状、句柄和关节。新锁定轴上的速度会清零，其余速度分量继续参与模拟。当前 Rapier 会在旋转轴锁定期间停用陀螺校正，以免求解器在锁定轴上重新产生速度。非有限倍率、负阻尼和超出 0–7 的轴掩码无法同步。在 VS Code 选择 `RigidBodyDynamicsDemo`，依次点击 **Kick** 和 **Step**，然后开启重力或锁定 X 轴，再次步进即可对比。 [刚体动力学示例](../examples/puzzle3d/spatial_physics.xr)

##### 运动学目标与角色控制器

`RigidBody3D` 的 `body-kind` 为 `"kinematic"` 时，可用 `target-position: point3d`、`target-orientation: quaternion3d` 和 `target-pivot: vector3d` 配置运动目标。省略的平移或旋转沿用声明的初始位姿，枢轴默认为零。枢轴是相对刚体原点的局部偏移。目标旋转为 R 时，步进把刚体原点移动到 `target-position + target-pivot - R * target-pivot`。通过 `Loader3D` 装载时，目标和枢轴一起进入装载后的坐标系。

动态 `RigidBody3D` 可绑定 `is-kinematic: bool`。设为 `true` 会接管同一个刚体，用相同的目标属性驱动它。场景同步提交目标，下一次物理步进采用最新目标。设为 `false` 会释放刚体，保留最后一次步进的线速度和角速度。切换保留句柄、碰撞形状和关节。可通过 `Physics3D.is-kinematic` 读出实际模式。在 VS Code 查看 `KinematicPivotDemo`，用 **Take control**、**Turn target** 和 **Step** 试转动，再用 **Release arm** 交回模拟。 [装载与枢轴示例](../examples/puzzle3d/loader_physics.xr)

`CharacterController3D` 直接放在 `SceneView3D` 下，用 `position` 设置初始中心，用 `radius: float` 和 `segment-height: float` 定义直立胶囊体。默认半径是 0.3，两半球中心的距离是 0.8。子 `Model3D` 跟随控制器的模拟位姿。

```xr
struct RiderGeometry { shape: string, radius: float, height: float }

// 在 SceneView3D 内
rider := CharacterController3D {
    position: Point3D.new(0, 0.8, 0);
    radius: 0.25;
    segment-height: 0.7;
    movement <- Vector3D.new(root.speed, 0, 0);
    inherit-platform-velocity: true;
    step-height: 0.15;
    snap-distance: 0.08;
    Model3D { geometry: RiderGeometry { shape: "capsule", radius: 0.25, height: 1.2 }; }
}
```

`movement: vector3d` 是局部坐标下的期望速度，单位为世界单位每秒。可用 `gravity: vector3d` 覆盖世界重力，`mid-air-control: bool` 控制空中转向。可选的 `step-height`、`snap-distance`、`max-slope` 和 `push-mass` 调整台阶、贴地、坡度和推动动态刚体的行为。

可直接绑定 `rider.grounded`、`rider.collisions` 和 `rider.support-body`。碰撞位掩码的 `1`、`2`、`4` 分别表示侧面、上方和地面。`support-body` 为 `0` 时没有支撑物体。用只读的 `rider.body-handle` 可以将准确的角色实例传给 `Physics3D.jump-character` 或 `Physics3D.teleport-character`。场景接纳前和卸载后的读数是 `0` 或 `false`。同一角色声明对应多个物理放置时，直接读取也返回这些默认值。

设 `report-hits: true` 后，接受场景帧时按扫描顺序投递 `shape-hit(body, position, impulse, normal)`。`body` 是被碰到的物体句柄，后三项是世界坐标下的 `point3d`、`vector3d` 和 `vector3d`。同一个子步可以报告多个命中。刚体接触仍由 `body-contact` 报告。需要一次读出整批角色命中时，可以用 `Physics3D.character-hits`。

移动中的运动学平台可带动其上的角色。可绑定 `inherit-platform-velocity: bool`，让角色在走离平台或起跳时保留平台上一物理步给它的水平和向上速度，默认关闭。含角色的子场景支持平移和绕竖直 Y 轴旋转。修改控制绑定后，下一次接受场景帧会应用新输入。 [角色与移动平台示例](../examples/puzzle3d/character_controller.xr)

`wall-slide-speed: float` 限制角色在空中朝墙下落的速度，`wall-jump-speed: float` 设定蹬墙的水平推出速度。两项均使用世界单位每秒，默认 0，可分别开启。`wall-jump-lock-seconds: float` 控制离墙后保留推出方向的时长，默认 0.12 秒。用当前角色句柄调用同一个 `Physics3D.request-character-jump` 即可在地面、离地宽限期或有效墙面上起跳。

#### 声明式 MeshLoader3D

在组件根部声明一个有 ID 的 `MeshLoader3D`，将 `source` 绑定到本地文件路径，再把只读的 `asset` 绑定到模型行的 `mesh-asset`。路径可由 `FileDialog.selected-file` 提供。相对路径以声明所在的 `.xr` 文件为基准。该控件不参与布局和绘制。

```xr
importer := MeshLoader3D {
    source <- root.path;
    active <- true;
    auto-lod <- false;
    lightmap-uv <- false;
    revision <- root.import-revision;
}
```

`status` 的值为 `"empty"`、`"loading"`、`"ready"` 或 `"error"`，失败时可读 `error`。切换路径、修改导入选项或增加 `revision` 会发起新请求。等待时 `asset` 为空，可以显示模型行的占位网格。清空路径和关闭 `active` 都会释放当前资产。已被替换的请求不会修改当前结果。布局热重载时，相同声明 ID、路径、选项和 revision 可继续使用已经完成的资产。

本地导入在后台执行，原生窗口在结果返回时更新。VS Code 支持为 `source` 字面量补全和跳转资源文件。可直接预览示例，或用 `bazel run //examples/puzzle3d:play_declarative_mesh` 打开原生窗口。 [声明式导入示例](../examples/puzzle3d/declarative_mesh.xr)

`request-revision` 是加载器当前已配置请求的版本。它和 `status`、`asset` 一起读取，用来确认读取的是哪一次请求的结果。清空输入时返回 0。

`MeshLoader3D.scene-model` 是可直接绘制或挂载的 `scenemodel3d`。把它绑定到 `SceneView3D.model`，或绑定到任意多个 `Node3D.scene-model`，即可使用各自的变换挂载同一份资产。源场景的根模型 ID 为 `asset`，导入的材质、内部节点、相机和灯光随场景挂载。资源加载完成后发布场景，清除、等待或失败时输出空场景。

加载器可直接绑定 `position`、`orientation`、`scale`、`pivot`、`opacity` 和 `visible`。这些属性控制输出场景的摆放、显示和拾取，并保留已完成的导入及根节点引用。`bounds` 返回资产的局部包围盒，`world-bounds` 返回 `scene-model` 中应用加载器摆放后、挂到父节点前的包围盒，包含实例表中的实例。在 VS Code 选择 `RuntimeAssetPlacementDemo` 可以验证运行时网格和导入相机随加载器移动。 [资产摆放示例](../examples/puzzle3d/model3d_asset_controls.xr)

可以在加载器上绑定 `instance-table: instancetable3d`。修改实例布局时复用已加载的文件和网格，并保留该次导入的场景根节点引用。加载成功的空表绘制零个实例。可用 `Scene3D.bounds(loader.scene-model)` 读取应用实例放置后的包围盒。运行 `bazel run //examples/puzzle3d:play_declarative_mesh -- --mount`，可对照两个独立挂载、实例绘制和清除。 [运行时资产挂载示例](../examples/puzzle3d/declarative_mesh.xr)

#### 查询材质和动画目录

`Scene3D.mesh-material-slots(asset, variant?)` 返回所选材质布局的槽选择器，可直接写回 `material-slots`。同名槽使用源索引 `#n` 区分，隐式材质使用 `#default`。省略或给出无效变体时读取原始材质布局。

`Scene3D.mesh-material(asset, slot, variant?)` 返回 `meshmaterial3d`。它提供 `valid`、`name`、`source-index`、`slot`、`workflow`、`base-color`、`base-color-map`、`opacity`、`alpha-mode`、`alpha-cutoff`、`metalness`、`roughness`、`glossiness`、`emissive-factor` 和 `double-sided`。支持唯一名称、`#n` 和 `#default`。以 `#` 或 `name:` 开头的名称用 `name:` 前缀引用。找不到槽位、资产还未加载或名称有歧义时返回 `valid: false`。隐式槽的 `source-index` 为 `-1`。

`base-color` 是用于 UI 色板的 sRGB 颜色，`emissive-factor` 是包含源强度的线性 RGB。`base-color-map` 共享源图像、采样器和 UV 映射，可以绑定到材质的贴图字段。`workflow` 可为 `metallic-roughness`、`specular-glossiness` 或 `unlit`。用返回的 `slot` 给具体 `Model3D.material-slots` 指定覆盖，读取的快照仍反映源材质。Python 和 Rust 宿主可调用 `asset.material(slot, variant)`，Python 的变体参数可省略。

在 VS Code 预览中打开 `MaterialInspector`，或运行 `bazel run //examples/puzzle3d:play_material_variants -- --inspector`。示例支持切换变体、选择槽位、试色、调粗糙度和还原。VS Code 可根据已知模型路径补全槽位，已有字面量变体时会使用相应布局。 [材质检查器示例](../examples/puzzle3d/material_inspector.xr)

#### 复用导入光学材质

`meshmaterial3d` 也能读取 `index-of-refraction`、`transmission`、`thickness`、`attenuation-color`、`attenuation-distance`、`dispersion`、`clearcoat`、`clearcoat-roughness`、`normal-strength`、`clearcoat-normal-strength`、`occlusion-amount`、`specular-amount`、`specular-tint`、`specular-color`、`anisotropy-strength`、`anisotropy-rotation`、`sheen-color`、`sheen-roughness`、`diffuse-transmission`、`diffuse-transmission-color`、`iridescence-factor`、`iridescence-index-of-refraction`、`iridescence-thickness-minimum` 和 `iridescence-thickness-maximum`。各向异性旋转用度，薄膜厚度用纳米。衰减距离为 0 表示无距离衰减，颜色字段提供 sRGB 色板。Rust 和 Python 也可读取这些属性。

在 `material` 或 `material-slots` 的记录中声明 `source-material: meshmaterial3d`，即可把快照用作材质基础。引擎共享原图像并保留线性参数、贴图映射和光学设置。记录中填写的材质字段随后覆盖相应参数。无效快照会沿用目标原材质。复用时采用接收网格的 UV 与光学坐标。glTF 接收模型会保留烘焙前的节点缩放，即使原材质是不透明漆面，或使用自动 LOD。普通漆面继续使用原有合批，启用基于 glTF 局部空间的体积厚度时才按需要拆分绘制段。其他没有原始光学坐标的接收网格使用准备后的网格坐标。

```xr
struct ImportedGlass { source-material: meshmaterial3d, roughness: float }

Model3D {
    mesh: "primitive:box";
    material <- ImportedGlass { source-material: root.glass, roughness: 0.38 };
}
```

在 VS Code 打开 `OpticalMaterialTransfer`，或运行 `bazel run //examples/puzzle3d:play_material_variants -- --optics`，可以比较原始玻璃、应用到变体的快照和单独提高粗糙度的效果。 [光学材质示例](../examples/puzzle3d/optical_material_transfer.xr)

`Scene3D.material(properties)` 用材质记录创建独立的 `meshmaterial3d`，默认采用金属度和粗糙度工作流。`Scene3D.with-material(material, overrides)` 返回应用了指定字段的新快照，记录中省略的字段从源材质继承。`enabled: false` 返回源快照。记录通用的颜色、光学参数、采样设置和纹理资源语法均可使用。

`meshmaterial3d` 可以直接赋给 `Model3D.material`、场景模型记录中的 `material`，或放进材质槽记录。槽记录可以用 `slot-0`、`default-slot` 或原始槽名称选择接收位置。Python 对应的 `MeshMaterial3D.from_record(record)` 和 `material.with_record(record)` 接受材质参数和内存贴图。命名的纹理、着色器和探针资源由加载它们的 `.xr` 程序解析。

在 VS Code 打开 `MaterialPropertiesEditor`，或运行 `bazel run //examples/puzzle3d:play_material_variants -- --material-properties`，可同时调节两个模型的粗糙度、透射和清漆，也可切换为程序创建的材质。 [材质参数编辑示例](../examples/puzzle3d/optical_material_transfer.xr)

`CrossModelOpticalTransfer` 使用两个独立 glTF 文件，对照玻璃材质应用到同一批漆面绘制里的薄、普通和厚三个节点的效果。可用“远景 LOD”检查简化网格，或运行 `bazel run //examples/puzzle3d:play_material_variants -- --cross-model-optics`。

`Scene3D.mesh-material-variants(asset)` 和 `Scene3D.mesh-animation-clips(asset)` 按源顺序列出变体和动画。优先使用唯一名称，缺名、重名或保留格式的名称使用 `#n`。返回值可直接用于 `material-variant` 和 `animation`。`Scene3D.mesh-animation-duration(asset, clip)` 返回片段秒数，找不到时返回 0。

`Scene3D.mesh-animation-node(asset, clip, time, selector) -> meshnode3d` 按秒采样指定 glTF 片段中的一个节点，计算它和祖先的变换。返回的 `origin` 和坐标轴位于资产空间，适合在动画事件发生时读取武器或发射挂点。 `selector` 接受唯一名称、完整路径或 `"#源索引"`。有限时间收敛到片段范围，找不到片段或节点、时间非有限时返回 `valid: false`。渲染时用到的模型摆放、混合和外部姿态覆盖可继续通过 `Scene3D.scene-node` 查询。

这些函数接受 `MeshLoader3D.asset`、宿主传入的 `meshasset3d` 或 `@mesh-url` 生成的键。目录从已导入的资产缓存，返回独立的可编辑列表。VS Code 可在已知资源的变体和动画参数中补全选择器。Python 可通过资产的 `material_slots()`、`material_variants()`、`animation_clips()` 和 `animation_duration()` 读取。可在预览中选择 `MeshCatalogDemo`，或运行 `bazel run //examples/puzzle3d:play_gpu_instancing -- --catalog`。 [目录示例](../examples/puzzle3d/gpu_instancing.xr)

#### 查询和复用 glTF 纹理

`Scene3D.mesh-textures(asset)` 返回导入资产的纹理选择器列表，沿用 glTF 源顺序。可传 `MeshLoader3D.asset`、宿主提供的 `meshasset3d` 或 `@mesh-url(...)`。无名、重名和以 `#` 开头的名称使用原始纹理编号，例如 `"#2"`。同一张图像的多个采样器仍是独立条目。目录共享已由场景或材质变体加载的图像。

`Scene3D.mesh-texture(asset, selector)` 返回 `texturedata2d`，可直接用于材质贴图。它共享资产中的图像，并保留原纹理的缩小、放大、mip 和寻址设置。也可把它放进贴图记录的 `data` 字段，再覆盖采样参数或指定新模型的 UV 变换。源材质的颜色通道和 UV 变换由新材质自己决定。找不到选择器或图像未加载时返回无效纹理数据。

`Scene3D.material-maps(material)` 列出 `meshmaterial3d` 中实际使用的贴图角色。`Scene3D.material-map(material, role)` 返回指定角色的 `texturedata2d`，例如 `"normal-map"`、`"emissive-map"` 或 `"metallic-roughness-map"`。角色名与材质贴图字段一致。打包的金属度和粗糙度贴图以 `metallic-roughness-map` 返回。查不到角色时返回无效纹理。Rust 和 Python 可用 `material.map_names()` 和 `material.map(role)`。

`Scene3D.with-material-map(material, role, map)` 和 `Scene3D.without-material-map(material, role)` 返回一份只替换或移除指定贴图角色的材质快照，可直接传给 `source-material`。替换时沿用新贴图的图像、采样器和 UV 映射。缺失的移除目标、未知角色和无效的替换贴图会返回输入快照。清除独立金属度或粗糙度贴图时，该通道按材质规则读取有效的打包贴图。Rust 和 Python 对应方法为 `with_map` 和 `without_map`。VS Code 为角色字符串提供补全。

打开 `MaterialMapEditor` 或运行 `bazel run //examples/puzzle3d:play_material_variants -- --map-editor`，可以选择贴图角色，对比移除、替换和还原的效果。 [贴图编辑示例](../examples/puzzle3d/material_map_reuse.xr)

从材质取得的贴图保留该次绑定的 UV 映射。`uv-set` 指准备好网格上的 UV 槽，`uv-transform` 是作用于归一化 UV 的 `transform2d`。可查看 `wrap-u`、`wrap-v`、`min-filter`、`mag-filter`、`mip-filter` 和 `max-anisotropy`。直接赋给材质字段或在记录中通过 `data` 单独覆盖采样器时，会沿用原来的 UV 映射。显式填写 UV 变换字段时按记录重新计算变换，也可以单独用 `uv-set: 0` 或 `uv-set: 1` 选择坐标，包括 `base-color-map` 和 `base-item`。底色、裁切测试、拾取和交互贴图的输入使用一致的 UV。

glTF 的 `TEXCOORD_0` 与 `TEXCOORD_1` 各自对应同编号的 UV 槽。这样跨模型复用贴图和切换材质变体时，仍能采样对应坐标。参与材质的更高编号 UV 集按可用槽打包，复用到另一网格时双方应提供兼容的准备后 UV。用 VS Code 打开 `StableUvSlots`，或运行 `bazel run //examples/puzzle3d:play_material_variants -- --uv-slots`，可以比较跨模型裁切贴图和实时面板的 UV 两侧及拾取结果。 [UV 槽示例](../examples/puzzle3d/stable_uv_slots.xr)

VS Code 会补全贴图角色和贴图数据的 UV、采样字段。运行 `bazel run //examples/puzzle3d:play_material_variants -- --maps`，可对照原始映射、直接复用和显式覆盖的结果。 [材质贴图复用示例](../examples/puzzle3d/material_map_reuse.xr)

VS Code 会在已知 glTF 路径时为第二个参数补全名称与编号。Rust 和 Python 的 `MeshAsset3D` 均可通过 `texture_selectors` 和 `texture` 查询。运行 `bazel run //examples/puzzle3d:play_gpu_instancing -- --textures`，可以把同一张双色图以最近邻或线性模式绑定到右侧的新模型。左侧使用 glTF 原始材质。 [纹理目录示例](../examples/puzzle3d/texture_catalog.xr)

#### 3D 包围盒与自动构图

`MeshLoader3D.bounds` 和 `meshasset3d.bounds` 都返回 `bounds3d`。资产包围盒使用初始姿态，包含导入节点的层级变换、实例、初始蒙皮和形变。导入完成前 `valid` 为 false。有效结果提供 `min`、`max`、`center` 和 `size`。坐标和尺寸以模型单位计。

`Scene3D.bounds(objects, layer-mask?)` 查询准备后的世界空间包围盒，包含当前姿态、声明的模型变换和进入准备场景的可见物体。它沿用同一份绘制几何，在相机裁剪和 LOD 选择之前计算。默认图层掩码为 1，查询全部图层可传 `-1`。当前场景的重复查询复用包围盒。需要跟随物理姿态时，可以把带物理世界的 `Scene3D.prepare` 结果同时传给视口和包围盒查询。

`Scene3D.subtree-bounds(objects, target: string, layer-mask?: int) -> bounds3d` 只汇总指定节点及其后代的世界包围盒。它包含附着到该分支的场景、当前姿态和选中图层。用完整节点 ID 指定目标，或用 `Scene3D.node-reference` 保存稳定引用，让选择跟随模型行重排。空目标、已删除引用和没有匹配可见几何的分支返回 `valid: false`。同名挂载场景可用稳定引用精确区分。将结果交给 `camera-fit` 可以对准单个分支，交给 `project-bounds` 可以生成屏幕选框。VS Code 场景检查面板显示所选分支的世界包围盒。 [分支构图示例](../examples/puzzle3d/subtree_bounds.xr)

在 `SceneView3D` 绑定 `camera-fit: Scene3D.bounds(root.world);`，绕视相机就会对准包围盒中心，根据画幅宽高比和当前绕视角度计算距离及近远裁剪面。 `camera-fit-margin` 默认 1.12，范围为 1 到 10。空包围盒沿用 `camera-distance`。

设置 `camera` 或 `auto-camera` 的视口也可以绑定 `camera-fit`。构图保留所选相机的朝向、成像偏移和投影形式，包括正交、偏轴、反向深度和自定义矩阵。框选包围盒时调整视口使用的相机位置和裁剪范围，空包围盒恢复声明的位置与镜头。使用当前视口相机的具名捕获沿用这份构图。 绘制和视口输入使用同一份构图。 [具名相机构图示例](../examples/puzzle3d/named_camera_fit.xr) · [自动构图示例](../examples/puzzle3d/declarative_mesh.xr)

#### 世界坐标剖切

`SceneView3D.section-point: point3d` 指定剖切面经过的世界坐标，默认为原点。`section-normal: vector3d` 指向保留的一侧，默认零向量，显示完整场景。引擎会归一化法向量。比如 `section-point: Point3D.new(2, 0, 0)` 搭配 `section-normal: Vector3D.new(1, 0, 0)`，保留 `x >= 2` 的表面。反转法向量即可查看另一侧。平面固定在场景坐标里，可绑定到滑块或动画。

主视口与具名捕获共用这个世界平面，换用捕获相机仍会切到同一位置。剖切应用于模型、场景内 `Item2D` 和对应的深度。截面显示开口，保留下来的表面保留原材质。视口的点击、屏幕框选、射线查询、最近点查询和 `project(...).inside` 沿用同一平面。 宽线按世界空间线段剖切。宽点以中心所在的一侧判定，中心保留时，屏幕宽度和可点击区域同时保留。单独调用 `Scene3D.ray-hit`、`Scene3D.closest-point` 或物理查询时，仍按源场景几何计算。

运行 `bazel run //examples/puzzle3d:play_scene_section`，或用 VS Code 打开示例。切换相机和剖切开关，观察透明罩、可点击面板，以及用紫色和绿色标记无效和有效深度的顶栏。下方两个指示灯显示探针是否吸附在保留侧，以及最近点是否落在较短的搜索半径内。 [剖切示例](../examples/puzzle3d/scene_section.xr)

#### 多平面剖切

`SceneView3D.section-planes` 接受记录列表，每行包含 `point: point3d` 和 `normal: vector3d`。视口保留所有启用平面共同围成的部分。启用的 `section-point` / `section-normal` 平面先计入，随后读取列表前六行，最多使用六个有效平面。零法向量的行会忽略，重复平面合并。可直接修改列表中的一行，交互更新剖切范围。

```xr
struct ClipPlane { point: point3d, normal: vector3d }

SceneView3D {
    section-planes: [
        ClipPlane { point: Point3D.new(0, 0, 0), normal: Vector3D.new(1, 0, 0) },
        ClipPlane { point: Point3D.new(0, 1, 0), normal: Vector3D.new(0, -1, 0) },
    ];
    section-cap-color: #ffa550;
}
```

封口会被其余平面裁剪，多个切面在交线上对齐。视口的深度、框选、射线和最近点查询都使用同一个交集。运行 `bazel run //examples/puzzle3d:play_section_volume`，或打开 VS Code 预览，试着移动侧面的剖切行，再切换副相机。 [多平面剖切示例](../examples/puzzle3d/section_volume.xr)

#### 给剖切面封口

给 `SceneView3D.section-cap-color: color` 一个可见颜色，视口会用不透明填色封闭实体切口。颜色默认为透明，透明值显示开口。封口从当前姿态的不透明三角网格提取闭合交线，保留轮廓里的孔和分离的岛。开口、分叉的交线，以及透明网格和程序顶点位移材质沿用原有剖切显示。交线或源网格超过交互预算时，相关对象显示开口。

截面参与主视口和具名捕获的颜色及深度。点击、射线、最近点和按实例拾取会返回原模型及实例的身份，命中带有朝向切除侧的法线。截面为视口几何，场景级物理查询沿用源模型。运行 `bazel run //examples/puzzle3d:play_section_caps`，或在 VS Code 里打开示例，切换封口与副相机，观察带通孔的实体、实例化方块和开口表面。 [剖切封口示例](../examples/puzzle3d/section_caps.xr)

#### 独立的截面颜色与拾取

给 `section-planes` 的记录加入 `cap-color: color`，可为该平面覆盖视口的 `section-cap-color`。省略字段时继承视口颜色，透明值让该切面显示开口。各平面的裁剪依然共同生效。即使视口的统一封口是透明色，带有可见颜色的记录仍会生成自己的截面。重复平面采用先启用的记录。

命中截面时，`hit3d.section-plane-index` 返回从 0 开始的有效平面编号。编号按启用顺序排列，单平面先于列表，零法向量和重复平面跳过。普通表面或无命中返回 `-1`。结果仍指向源模型及实例。VS Code 的场景检查器会显示命中的切面编号，Python 可以通过 `Hit3D.section_plane_index` 读取。 [独立颜色示例](../examples/puzzle3d/section_styles.xr)

#### SectionPlane3D 跟随场景节点

用 `SectionPlane3D` 声明跟随父节点的剖切面。平面经过自身的 `position`，`normal: vector3d` 指向局部空间中保留的一侧。父节点的位移、旋转和非均匀缩放都会影响世界平面。将其放到 `Loader3D` 的子场景中，可随整个装载实例移动和卸载。

```xr
Node3D {
    position: Point3D.new(0.4, 0, 0);
    cut := SectionPlane3D {
        normal: Vector3D.new(1, 0, 0);
        cap-color: #54d5fc;
    }
}
```

`visible: false` 或零法向量会停用平面。`layers: int` 默认关联所有相机图层。相机或具名捕获的掩码与平面有交集时，平面参与该次绘制和拾取。`cap-color` 省略时继承视口颜色。先处理视口的单平面及记录列表，再按声明顺序加入节点，最多使用六个有效平面。VS Code 预览可点击封口或场景树节点来检查声明和编辑已有的位姿字面量。 [装载式剖切示例](../examples/puzzle3d/declared_section.xr)

`scope: "scene"` 默认裁切整个视口。设为 `scope: "parent"` 后，平面只裁切父节点分支及其挂接场景。视口直属的局部剖切面覆盖本次装载实例，包括该视口通过 `model` 提供的记录模型。多个复用同一组件的装载实例相互独立。相同方程可以分别用于不同分支。主视口、具名捕获、实时反射和视口拾取沿用同一个范围。独立点投影的 `inside` 仍按视口边界和全局剖切面判定。 [局部剖切示例](../examples/puzzle3d/scoped_sections.xr)

主视口和具名捕获的阴影深度也使用当前剖切平面。可投影模型的封口继承投影设置。移动切面会更新受影响的阴影图，修改封口的 RGB 可以复用原有深度。试试点击示例中的 **Open left** 和 **Move cut**，观察右侧实例的阴影。 [剖切阴影示例](../examples/puzzle3d/section_shadows.xr)

### PlanarReflection3D

`PlanarReflection3D` 声明镜面的局部 XY 平面，随节点和父级变换一起移动。具名捕获的 `reflection-plane` 填这个节点的 ID，捕获相机就会在平面两侧镜像，并保留观察者一侧的几何。`reflection-clip-bias` 默认 0.001，给镜面与捕获几何留出裁剪间隔。镜面裁剪占用一个剖切平面槽位，其余槽位沿用视口剖切设置。

镜面几何可用 `Model3D` 声明。将反射捕获颜色绑定到材质的 `shader-textures`，在材质着色器中调用 `material_texture_project(index, input.world_position)`，即可得到匹配捕获相机和视口映射的 `uv` 与 `valid`。随后可用 `material_texture` 或 `material_texture_lod` 采样。镜面模型应通过捕获的 `layers` 或 `models.exclude` 排除出它采样的捕获，保持捕获依赖有序。

[移动观察相机、倾斜镜面和检查反射捕获的示例](../examples/puzzle3d/planar_reflections.xr) · [可复用的镜面材质着色器](../examples/puzzle3d/effects/planar_mirror.wgsl)

### Decal3D

`Decal3D` 在 3D 场景中按局部投影盒给模型表面加贴花。`size` 是盒子的完整宽、高、深，默认 `(1, 1, 0.5)`。贴图的 U 沿局部 +X，V 沿局部 −Y，盒子沿局部 −Z 投射。`decal-target` 可指定模型 ID，留空时覆盖同一场景分支中落入盒子的不透明表面。`normal-angle` 控制接收面与局部 +Z 的最大夹角，默认 75°。`surface-offset` 给贴花留出局部深度间隔，默认 0.001。

使用 `color`、`opacity` 或带 `base-color-map` 的 `material` 控制图案和透明度。贴花使用透明混合，默认无光照。模型仍负责拾取与阴影，投影结果跟随接收模型的网格姿态和当前 LOD。主视口与具名捕获共用贴花。GPU 位移和透明裁切表面继续使用各自的材质。

[跨越两个倾斜程度不同的表面的贴花示例](../examples/puzzle3d/decals.xr)

### AnimationPlayer3D

从 `crates/xrack/ui/animation3d.xr` 导入 `AnimationPlayer3D`。绑定 `source` 接收 `@mesh-url(...)`，或将 `MeshLoader3D.asset` 绑定到 `asset`。`source` 为空时读取 `asset`。`clips` 列出可选片段，`duration` 和 `time` 使用秒，`progress` 为归一化进度。将 `active-clip`、`time`、`target-clip`、`target-time` 和 `blend` 分别绑定到 `Model3D` 的 `animation`、`animation-time`、`animation-to`、`animation-to-time` 和 `animation-blend`。播放器负责计算循环时间。

`play(name)` 从该方向的起点播放，空名称选择第一个片段。`rate` 控制速度，负值倒放，零冻结时钟。`pause()` 冻结当前姿态和过渡进度，`resume()` 继续，`stop()` 暂停并回到零秒。`seek(seconds)` 限制在当前片段时长内，并清除正在进行和排队的过渡。单次播放到达边界时触发一次 `finished(clip)`。

`transition-to(name, seconds)` 使用两个片段各自的时间做淡入淡出。调用后开始或继续播放。混合期间的下一次请求覆盖等待项，当前混合完成后接着处理。无效片段的播放或过渡请求返回 `false`。`auto-clock` 默认为 `true`，通过 `FrameAnimation` 推进。应用也可以关闭自动时钟并调用 `advance(seconds)`，例如使用自己的仿真时间或跑确定性的运动测试。VS Code 可以从静态可解析的 glTF 资源补全片段名称。

需要由应用保存播放状态时，将播放器的 `state` 双向绑定到应用的 `AnimationPlayerState` 属性。样例用根组件的 `playback` 保存片段、进度及混合状态，预览重新载入材质修改时会沿用这份状态。

[播放、拖动进度、倒放和片段混合示例](../examples/puzzle3d/animation_player.xr)

#### 动画时间轴标记

给 `AnimationPlayer3D.markers` 传入 `[AnimationMarker3D]`。每项声明 `clip`、`name` 和 `time`，时间以该片段内的秒数表示。`clip` 使用与播放调用相同的名称或索引字符串。`marker-reached(marker)` 可在对应帧打开机关、发出音效或修改游戏状态。

```xr
import { AnimationMarker3D, AnimationPlayer3D } from "xrack/ui/animation3d.xr";

player := AnimationPlayer3D {
    source: @mesh-url("models/animated-panel.glb");
    markers: [AnimationMarker3D { clip: "Slide", name: "release", time: 0.25 }];
    marker-reached(marker) => {
        if marker.name == "release" { root.gate-open = true; }
    }
}
```

回调按播放方向交付，落在同一时刻的标记按声明顺序交付。循环跨过整圈会重新触发标记，循环接缝处的零秒和片尾标记在同一时刻交付。`play()`、`seek()` 和 `stop()` 直接定位播放位置，标记只在后续推进经过时触发。淡入淡出期间由出场片段产生事件，目标成为主片段后才开始产生自己的事件。

自动时钟和手动 `advance()` 使用相同规则。播放器先提交本步的播放状态，再交付标记，最后交付该步的 `finished`。处理标记时暂停、停止、重新播放、跳转或切换片段会取消这一批的后续事件。每次 `advance()` 最多交付 128 个标记，超限时 `markers-truncated` 为 `true`，播放仍到达本步的目标位置。

运行 `bazel run //examples/puzzle3d:play_animation_cues`，或在 VS Code 打开示例。滑台经过第一个标记时抬起挡板，经过第二个标记时点亮接收灯。切换 **Reverse** 可以倒序触发收回货物与关闭挡板。 [Cargo Signal 示例](../examples/puzzle3d/animation_cues.xr)

#### 2D 和 3D 共用的游戏动画图

从 `xrack/ui/animation_graph.xr` 导入 `GameAnimationGraph`、`AnimationState`、`AnimationTransition` 和 `AnimationTransitionOn`。状态声明片段名、循环方式和播放速率。切换规则声明出发状态、目标状态、触发条件、优先级和混合时间。触发条件可以是 `AnimationTransitionOn::Signal("hit")`，也可以是片段播放完毕的 `AnimationTransitionOn::Finished`。

调用 `start(id)` 进入初始状态，通过 `signal(name)` 发送移动、受击等玩法事件。`from` 为空的规则可匹配任一活动状态。可用规则按优先级选择，同优先级时优先取与当前状态精确匹配的规则，最后按声明顺序。可把 `enabled` 绑定到玩法条件，例如在动作结束时根据移动输入返回移动或待机。可用纯回调 `playable(state)` 检查片段是否可用。

`playback` 输出片段、循环、速率、混合时间及本次播放的 `ticket`。每次票据变化时，将该请求交给 `AnimatedSprite2D` 或 `AnimationPlayer3D`；3D 可以用 `transition-to(clip, blend)` 执行混合。一次性片段播放完毕时，使用开始播放时保存的票据调用 `complete(ticket)`，图会校验它仍是当前请求再应用完成规则。也可以在固定步的末尾汇总播放结果后提交完成。

在 **Animation Relay** 里，2D 精灵和 3D 模型共享待机、移动、攻击与受击状态。用 **Move** 观察 3D 混合，点击 **Strike** 后在片段完成前点击 **Hit**，观察被打断的动作如何交出控制权。可以手动单步或开启实时播放。 [动画图源码](../crates/xrack/ui/animation_graph.xr) · [Animation Relay 示例](../examples/relay-outpost/animation-relay.xr)

### 3D 路点寻路

`Navigation3D.find-path(points, links, start, goal)` 通过显式连线查找总开销最低的路径。`points` 的每项包含 `position: point3d`，`links` 的每项包含 `from-node: int` 和 `to-node: int`。索引从 0 开始。路径的每一段开销为世界坐标中的距离加上非负 `penalty: float`，默认罚值是 0。`two-way: false` 将连线限制为单向，`enabled: false` 暂停通行，两者默认均为 `true`。返回值包含起终点，目标不可达时返回空列表。

`Navigation3D.nearest-reachable(points, links, start, target, max-distance)` 把世界坐标的 `target` 投影到最近的可达路点。候选路点必须在 `max-distance` 内，并可沿当前启用的连线从 `start` 到达。等距时取索引最小的路点。没有符合条件的路点时返回 `-1`。

从 `xrack/ui/game3d.xr` 导入 `NavigationAgent3D`、`NavigationPoint3D` 和 `NavigationLink3D`。给代理绑定路点和连线，用 `place(index)` 放到一个有效路点，再设置 `destination`。用 `GameClock.step` 调用 `agent.step(delta)`，并把 `agent.position` 绑定到 `Node3D.position`。`speed` 使用世界单位每秒，每步最多行进到下一路点。

运行时改动连线会重新计算 `route`。如果代理已开始走一条被替换的边，它会先沿原段回到上一个路点，再进入新路线。可读 `reachable`、`returning`、`next-node`、`arrived`，到站触发 `reached(node)`。`Switchyard` 用 `Model.set` 关闭连线，演示关闸后回到分岔点、走上层，以及双路关闭后等待。适用于关卡显式标出可通行连线的无人机或巡逻路线。原生窗口入口为 `bazel run //examples/switchyard:play`。 [Switchyard 示例](../examples/switchyard/switchyard.xr) · [组件源码](../crates/xrack/ui/game3d.xr)

#### 从 3D 碰撞场景生成导航网格

从 `xrack/ui/game3d.xr` 导入 `NavigationGrid3D`。绑定 `world`，用 `origin` 指定 XZ 网格的起始角和向下探测的起始高度。`columns`、`rows` 各支持 1 到 64，`cell-size` 和 `probe-depth` 使用世界单位。调用 `bake()` 生成能直接绑定到 `NavigationAgent3D` 的 `points` 和 `links`。`node-at(x, z)` 返回上次成功烘焙时该格的路点索引，空格或范围外返回 `-1`。

`ground-mask` 指定用于找地面的碰撞层，`obstacle-mask` 指定参与净空和扫掠检测的碰撞层。每列采样从上方命中的一层地面，按 `max-slope` 筛掉陡面，并用 `radius`、`segment-height` 和 `clearance` 检查胶囊净空。相邻格之间还检查中点地面和 `max-rise`，再沿代理实际行走的直线扫掠胶囊。窄地形应使用足够密的采样。感应区不参与这些查询。

门或障碍物改变后可再次调用 `bake()`。成功时整体替换网格，参数无效时保留上次结果。格子被加入或移除后，重新用 `node-at` 定位代理和目的地。分层路线或跨越多格的机关仍可以用显式路点连接表达。

运行 `bazel run //examples/relay-outpost:play_grid_courier`，或在 VS Code 打开示例。关上位于两个采样点之间的薄门后，胶囊扫掠会移除穿门的连线。快递车沿重新生成的路线绕过墙，再到达投递点。 [Grid Courier 示例](../examples/relay-outpost/grid-courier.xr)

#### 直接从 Scene3D 碰撞快照寻路

从 `xrack/ui/scene_navigation.xr` 导入 `SceneNavigationGrid3D` 和 `SceneRoute3D`。将 `scenemodel3d` 快照绑定到 `scene`，用 `origin` 指定 XZ 网格起点及向下探测高度。`columns` 和 `rows` 各支持 1 到 64，`spacing` 和 `probe-depth` 使用世界单位。`max-floors` 控制每列从上到下最多采样多少层，默认 4，范围为 1 到 16。`bake() -> bool` 采样有足够净空的胶囊落脚点，并按 `radius`、`segment-height`、`step-height`、`snap-distance`、`max-slope` 和 `layer-mask` 验证每条连线。坡道、可上台阶和可落下的方向独立计算。场景或参数改变后重新烘焙，无效参数会清空网格。

`plan(from: point3d, to: point3d, allow-partial: bool) -> SceneRoute3D` 从胶囊中心 `from` 规划到 `to` 的 XZ 位置，并选取与 `to.y` 最接近的可站立高度，等距时取较高一层。`complete` 表示能到达选定楼层，`points` 含起点和各段的胶囊中心。`allow-partial` 启用时，到不了终点可以返回通往更接近目标的可达采样点的路线。窄通道需要相应缩小采样间距。

与 `ChunkWalker3D` 配合时，把它的 `collision-scene` 绑定给网格，沿路点调用角色的 `walk`。角色中心离地时可调用 `settle() -> bool`，在 `snap-distance` 内找到支撑面，再用实际中心寻路。 [场景寻路源码](../crates/xrack/ui/scene_navigation.xr) · [Outpost Traverse 示例](../examples/beacon-relay/outpost-traverse.xr)

运行 `bazel run --config=vsix //examples/relay-outpost:play_stacked_crossing`，或在 VS Code 打开示例。上下两个码头有相同的地图坐标。从桥下去上层时，角色会沿真实坡道换层。移除坡道后，下层路线仍可通行，上层路线会报告不可达。 [Stacked Crossing 示例](../examples/relay-outpost/stacked-crossing.xr)

#### 3D 地面角色局部避让

从 `xrack/ui/game3d.xr` 导入 `CrowdSteering3D`、`CrowdActor3D` 和 `CrowdMove3D`。在同一固定步里为每个角色提交世界位置、期望速度、半径和胶囊轴线高度。调用 `plan(actors, seconds)`，再用返回的 `velocity` 同步推进全部角色。计算只修改 XZ 平面的移动，Y 轴运动仍由角色控制器处理。胶囊高度范围分离的角色可以在不同楼层独立通过。

输入顺序决定本步的协商顺序。每个候选方向都检查整步的最小间距，并用胶囊扫掠 `world` 中由 `obstacle-mask` 选出的障碍。`lookahead` 用于提前选择方向，`margin` 增加同层角色的间距。`diverted` 表示返回速度与期望速度不同，所有候选均受阻时返回零速度。障碍层应包含墙等静态阻挡，并排除已通过 `actors` 参与计算的角色。每次最多输入 64 个具有唯一 ID 的角色。

可以从 `NavigationAgent3D.ground-steer` 取得期望速度，再把避让结果用于实际移动，并在步进后向导航代理反馈实际位置。运行 `bazel run //examples/relay-outpost:play_cross_dock`，或在 VS Code 打开示例。两辆小车会先用交叉路线通过路口，也可以切换到迎面通行再发车。 [Cross Dock 示例](../examples/relay-outpost/cross-dock.xr)

#### 3D 视野与目标追踪

从 `xrack/ui/game3d.xr` 导入 `SightSensor3D` 和 `SightState3D`。给每个观察者和目标之间的检测器绑定 `origin`、`forward`、`target` 和 `world`。位置使用世界坐标。`field-of-view` 是完整视锥角，大于 0°，最大 360°，默认 90°。`max-distance` 使用世界单位，默认 8。

`in-cone` 表示目标落在视锥和距离范围内。`sees-target` 还会检查从观察点到目标的遮挡。`occluder` 给出第一个遮挡物的物理命中。用 `group-mask` 选择参与遮挡的碰撞层，用 `ignore-body` 排除观察者自己的碰撞体。如果目标有刚体，传入 `target-body`，射线先命中该刚体时即视为看见目标。查询使用实体碰撞体，触发区仍可让视线穿过。

先更新位置和物理世界，再从固定步进回调调用 `sight.step(delta)`。连续可见达到 `acquire-delay` 后触发一次 `acquired(position)`。短时间遮挡时进入 `Remembering`，持续不可见达到 `forget-delay` 后触发一次 `lost(last-position)`。两项延时都以秒计，默认分别为 0.25 和 0.5。读 `last-seen` 和 `has-last-seen` 可在遮挡后把导航目标设为最后看见的位置。手动 `reset()`、停用后的首次步进或更换 `target-body` 都会清空观察记录。

运行 `bazel run //examples/relay-outpost:play_shadow_relay`，或打开示例预览。走开阔道会被检测器捕获，沿隔板后方的路点走可以送达。 [Shadow Relay 示例](../examples/relay-outpost/shadow-relay.xr) · [组件源码](../crates/xrack/ui/game3d.xr)

#### 三角导航网格 NavigationMesh3D

从 `xrack/ui/navigation_mesh.xr` 导入 `NavigationMesh3D` 与 `NavigationTriangle3D`，从 `xrack/ui/game3d.xr` 导入 `NavigationPoint3D`。 `vertices` 包含世界坐标，`triangles` 用从零开始的 `a`、`b`、`c` 索引和 `enabled` 标记声明可行走表面。相邻面复用共边的两个顶点索引。网格以 XZ 为地面、Y 为高度，支持平面、坡道和分离的楼层。

调用 `bake() -> bool` 生成邻接关系。 `max-slope` 以度计，默认 45°。更陡的面和停用的面从可行走区域排除。 `min-portal-width` 按世界单位过滤过窄的共边。索引错误、退化面或不合法的共边会通过 `issue` 报告，上一份有效网格会继续使用。全部区域关闭后，重新烘焙会提交一份空网格并报告 `Empty`。

`locate(point: point3d, tolerance: float) -> NavigationLocation3D` 在给定的三维距离内将位置投影到表面。 `plan(from: point3d, to: point3d, tolerance: float) -> NavigationRoute3D` 返回是否找到路线、经过的三角面索引和世界坐标路线点。路径会在选中的走廊内去掉多余绕路，跨面时按共边插入高度点。路线表示角色中心线，物理碰撞和动态障碍仍可由角色控制器处理。

用 `NavigationPathFollower3D.follow(points) -> bool` 从起点加载路线，在固定步进中调用 `advance(seconds)`。 `speed` 用世界单位每秒，剩余步长可继续走过多个路线点。将 `position` 绑定给 3D 模型，或将其 XZ 分量投影到 2D 小地图。

**Ramp Junction** 在两个视图显示同一条绕过内角的路线。点 **Bake and plan** 后单步或实时走上坡道，点 **Close gate** 可切断路线，重新打开再烘焙即可恢复。运行 `bazel run //examples/relay-outpost:play_ramp_junction`，或在 VS Code 预览。 [组件源码](../crates/xrack/ui/navigation_mesh.xr) · [Ramp Junction 示例](../examples/relay-outpost/ramp-junction.xr)

#### 导航跨越连接

在 `NavigationMesh3D` 或 `NavigationTerrain3D` 的 `traversal-links` 提供 `NavigationMeshLink3D`，用于升降台、跳台或可交互的断桥。每项有唯一 `id`、世界坐标 `from` 和 `to`，以及用于把端点投影到可走表面的 `tolerance`。用 `enabled` 控制是否启用，用 `two-way` 允许逆向通行。 `penalty` 按世界单位加入寻路开销，同一对面之间可以配置多个连接。

改动连接后调用 `bake()`。端点需投影到不同的可走三角面，可通过 `traversal-link-count` 查看生效数量。 `plan()` 返回的 `transfers` 包含连接 ID、出发和抵达的点索引、世界坐标与 `reversed` 状态。跨越前后各自沿导航表面寻路。

把结果传给 `NavigationPathFollower3D.follow-route(route) -> bool`。跟随器到达连接起点后，`waiting` 变为真，并通过 `transfer-requested(request)` 发出一次带票据的请求。业务可以播放升降或跳跃，再调用 `complete-transfer(ticket: int) -> bool` 让跟随器在终点恢复移动。 `cancel-transfer(ticket: int) -> bool` 取消当前请求并停止路线。重规划或停止后，旧请求的票据失效。

**Lift Relay** 在 2D 高程图和 3D 平台中显示同一条路线。点 **Plan** 后单步到站，再点 **Board** 乘升降台。切换 **One-way** 和 **Two-way** 可对照反向通行。运行 `bazel run //examples/relay-outpost:play_lift_relay`，或在 VS Code 打开示例预览。 [组件源码](../crates/xrack/ui/navigation_mesh.xr) · [Lift Relay 示例](../examples/relay-outpost/lift-relay.xr)

#### 让物理角色沿导航路线移动

从 `xrack/ui/navigation_mesh.xr` 导入 `NavigationGroundFollower3D`。调用 `follow-route(route, actual) -> bool` 时，`actual` 是角色真实的世界坐标脚点，须位于路线起点附近。 `reach-radius` 和 `reach-height` 分别控制水平和垂直容差。每步先用 `ground-steer(actual, seconds) -> vector3d` 得到 XZ 移动速度，交给角色控制器，步进物理世界后调用 `observe-ground(actual)` 回传新脚点。

到达跨越连接入口时，`transfer-requested(request)` 发出一次带票据的请求，地面跟随速度归零，可切换到梯子或升降台控制。物理角色在出口落地后，调用 `complete-transfer(ticket, actual) -> bool`。只有票据有效且脚点在出口容差内才继续路线，调用方可以先用 `Physics3D.character-support` 确认角色确实站在对应平台上。

#### 用图块生成导航地形 NavigationTerrain3D

从 `xrack/ui/navigation_terrain.xr` 导入 `NavigationTerrain3D`。绑定 `columns` 和按行排列的 `tiles: [int]`，例如直接使用 `TileLevelCodec` 解码后的列数和格子数据。组件支持最多 4096 格。 `origin` 为首格左上角的世界坐标，列向 +X、行向 +Z 增长。 `cell-size` 是格子的世界边长，最小 0.001。 `hole-tiles` 默认包含编号 1，匹配的格子会从渲染与导航中同时移除。

`heights: [NavigationTerrainHeight3D]` 可留空以生成平地。有高度时，按行提供 `(columns + 1) × (rows + 1)` 个角点的 `offset: float`。高度加到 `origin.y` 上，相邻格复用角点，网格位置的绝对值须在 10000 以内。 `max-slope` 和 `min-portal-width` 沿用导航网格规则，过陡的坡面仍可在视口显示。

调用 `bake() -> bool` 后，可把 `geometry` 直接绑定到 `Model3D.geometry`，或放入传给 `Scene3D.prepare` 的记录。 `cells` 提供提交后的格子编号、类型、是否为空洞以及中心坐标，可供 2D 地图绘制。 `plan-cells(from: int, to: int) -> NavigationRoute3D` 用格子中心寻路，`plan(from, to, tolerance)` 用世界坐标寻路。地图或高度编辑验证失败时，上一份可绘制、可查询的地形仍然有效，可通过 `issue` 读取原因。

**Quarry Route** 先从图块地图和高度样本生成坡地。点击 2D 地图可以挖掉或填回格子，点击 3D 地面也能挖掉命中的格子。切断直路后，两个视图会同时出现缺口，推车走重新生成的绕行路线。运行 `bazel run //examples/relay-outpost:play_quarry_route`，或在 VS Code 打开示例。 [组件源码](../crates/xrack/ui/navigation_terrain.xr) · [Quarry Route 示例](../examples/relay-outpost/quarry-route.xr)

#### 2D 和 3D 共用的行为树

从 `xrack/ui/behavior_tree.xr` 导入 `GameBehaviorTree`、`BehaviorNode`、`BehaviorNodeKind`、`BehaviorStatus`、`BehaviorDecision` 和 `BehaviorIssue`。在 `nodes` 中按前序排列节点，也就是先写父节点，再连续写它的子树。根节点的 `depth` 为 0，每层子节点加 1，每个节点使用唯一的非空 `id`。

- `Selector` 按顺序试分支，遇到第一个成功或正在运行的分支就结束。
- `Sequence` 按顺序执行，遇到失败或正在运行的子节点就结束，全部成功时返回成功。
- `Inverter` 有一个子节点，交换成功与失败，保留运行中。
- `Condition("visible")` 读取 `pure callback condition(key) -> bool`，可从视野传感器、关卡状态或角色属性取得结果。
- `Action("pursue")` 通过 `pure callback action-status(node, action) -> BehaviorStatus` 查询动作状态，默认返回 `Running`。根据导航或动画反馈返回 `Success`、`Failure` 后，行为树可以继续评估其他节点。

设置好 `nodes` 后先调用 `configure()`。配置失败时读取 `issue`，已有的有效树继续运行。每个逻辑步调用 `evaluate()`，从根重新检查优先级。返回的 `BehaviorDecision` 有 `status`、`node` 和 `action`。树处于终止状态时，`node` 和 `action` 为空。决策有变化时触发一次 `decision-changed(previous, next)`。用当前决策设置导航目标或切换动画，再由对应组件推进动作。

**Sentry Relay** 把同一行为树的输出交给 2D 图块代理与 3D 路点代理。按钮控制模拟的可见信号。点击 **Reveal** 开始追踪，**Raise alert** 会立即抢占并命令两名守卫撤退。警报期间用 **Hide** 和 **Move** 隐藏并移动信号，解除警报后守卫仍会去最后一次看到的位置，抵达后恢复巡逻。运行 `bazel run //examples/relay-outpost:play_sentry_relay`，或在 VS Code 打开示例预览。 [行为树源码](../crates/xrack/ui/behavior_tree.xr) · [Sentry Relay 示例](../examples/relay-outpost/sentry-relay.xr)

#### 3D 巡逻与搜索

从 `xrack/ui/game3d.xr` 导入 `PatrolAgent3D` 和 `PatrolState3D`。绑定导航图的 `points`、`links` 和巡逻站点索引列表 `stations`。用 `start(node)` 放置角色并启动，在固定步进中调用 `step(delta)`。将 `position` 绑定到 3D 节点，用 `forward` 读取上一次实际移动的方向。到站停留 `dwell-time` 秒后继续往下一站走。

把 `sight-state`、`has-last-seen` 和 `last-seen` 绑定到 `SightSensor3D` 的输出，先采样视野再推进巡逻。看到目标时进入 `Pursuing`，把最新可见位置投影到 `projection-radius` 内的可达路点。失去视线后进入 `Investigating`，继续前往最后收到位置的路点。到达后进入 `Searching`。投影失败时会在当前位置搜索。搜索 `search-time` 秒后恢复原来尚未走完的巡逻。用 `state-changed(state)` 驱动动画或关卡规则，用 `stop()` 停止移动。

运行 `bazel run //examples/relay-outpost:play_relay_decoy`，或打开示例预览。部署会短暂发光的诱饵，等守卫走到最后见到信号的位置并开始搜索，就能拾取原巡逻线路上的补给。 [Relay Decoy 示例](../examples/relay-outpost/relay-decoy.xr) · [组件源码](../crates/xrack/ui/game3d.xr)

#### 物理角色沿路线行走

把角色和代理放到同一个路点。对直立胶囊角色，路点使用角色中心的世界坐标。在每个物理子步，用 `ground-steer(actual, delta)` 根据角色实际位置计算 XZ 平面上的目标速度。世界步进后把碰撞求解得到的位置传给 `observe-ground(actual)`。只有角色进入 `reach-radius` 对应的水平半径，并满足 `reach-height` 对应的高度容差时，代理才确认到点。两项默认分别为 `0.08` 和 `0.18`，使用世界单位。

```xr
simulation := GameClock {
    running: true;
    step(delta, elapsed, tick) => {
        let before = Physics3D.position(root.world, root.worker);
        let velocity = agent.ground-steer(before, delta);
        Physics3D.set-character-movement(root.world, root.worker, velocity);
        if Physics3D.step(root.world) {
            agent.observe-ground(Physics3D.position(root.world, root.worker));
        }
    }
}
```

从同一个标准模块导入 `CapsulePathProbe3D`，在需要感知实体门或移动障碍的连线上绑定 `from-position`、`to-position`、`world` 和胶囊尺寸。把 `clear` 绑定到对应连线的 `enabled`。探测沿两个不同端点扫掠直立胶囊体，可用 `group-mask` 选门所在的碰撞组，用 `ignore-body` 排除发出查询的角色，`collision` 提供命中信息。

Depot Patrol 的箱子会实际挡住角色，移开后角色继续走。降低实体门时，胶囊探测将中央连线标为不可用，角色沿原段返回分岔点并从旁路送达。原生入口为 `bazel run //examples/depot-patrol:play`。 [Depot Patrol 示例](../examples/depot-patrol/patrol.xr)

### Path3D 和 PathFollower3D

`Path3D` 是可变换的 3D 路径节点。`path-points` 绑定记录模型，每行提供 `position: point3d`，坐标相对于路径节点。`interpolation: "linear"` 沿直线段采样，`"catmull-rom"` 用经过各途经点的平滑曲线。`closed` 默认为 `false`。打开 `debug-view` 可用 `color` 指定辅助线颜色。

`PathFollower3D` 使用 `path` 指向同一个声明式场景内的路径 ID。短名优先匹配同级节点，也可以写 `"group/rail"` 这样的场景内路径。`progress` 从 `0` 到 `1` 表示按距离走完整条路径，路径的旋转、缩放和父级变换参与采样。开放路径将进度限制在端点，闭合路径循环。跟随器的 `position` 是可选偏移量，使用其父节点坐标空间的方向和缩放。`orient-to-path: true` 让局部 −Z 轴沿切线前进，`path-up` 默认为世界 +Y。跟随器子节点继承计算后的位姿。目标缺失、路径退化或存在依赖环时使用跟随器声明的位置和朝向。

```xr
struct Waypoint { position: point3d }

export component RouteDemo inherits SceneView3D {
    rail := Path3D {
        path-points: [
            Waypoint { position: Point3D.new(-2, 0, 0) },
            Waypoint { position: Point3D.new(0, 1, 0) },
            Waypoint { position: Point3D.new(2, 0, 0) },
        ];
        interpolation: "catmull-rom";
        debug-view: true;
    }
    cart := PathFollower3D {
        path: "rail"; progress: 0.4; orient-to-path: true;
        Model3D { mesh: "primitive:box"; }
    }
}
```

`Scene3D.path-length(model, path)` 返回轨迹在世界坐标中的长度。`Scene3D.path-position(model, path, progress, fallback)` 和 `Scene3D.path-tangent(model, path, progress, fallback)` 用与跟随器一致的按距离采样，返回世界坐标和单位切线。`model` 可以取 `view.prepared-model()`，`path` 使用场景内的完整 ID 或 `Scene3D.node-reference` 返回的稳定引用。找不到可用的轨迹时，长度为 `0`，位置和方向使用各自的 `fallback`。关闭辅助线依然可以查询路径。样条长度由离散采样近似。

[路径示例](../examples/puzzle3d/path_followers.xr) 用长度控制每秒移动的世界距离，并显示前方采样点的世界坐标。

`sweep-profile` 可以用路径生成三角网格。`"ribbon"` 沿中心线生成双面带状表面，`"tube"` 生成圆管，默认 `"none"` 保留中心线。`sweep-width` 是局部坐标中的完整带宽或管径，默认 `1`。`sweep-up` 指定初始朝上方向，默认局部 +Y。框架沿路径传播，闭环会平滑分配接缝处的扭转。开放圆管可用 `sweep-capped` 控制两端封口，默认开启。`sweep-sides` 的默认值为 `12`，有效范围为 `3–64`。

生成的网格使用 `material`、`color`、`pickable`、`casts-shadow` 和 `receives-shadow`，并继承 `Path3D` 的变换、裁剪和图层。网格 UV 的 U 沿路径局部弧长归一化，V 沿带宽或管周归一化。没有生成表面时可以用 `debug-view` 显示中心线。移动跟随器不会重新生成路径网格。 [可拾取的带状和管状示例](../examples/puzzle3d/path_sweep.xr)

#### 查询 glTF 节点

`Scene3D.mesh-node(asset, selector)` 可以读取 glTF 节点。第一个参数可以是 `MeshLoader3D.asset`，也可以是 `@mesh-url` 返回的内嵌资产键。选择器支持唯一名称、完整路径、整数原始节点索引和 `"#2"` 这样的数字选择器。例如门叶名称是 `Door/Leaf` 时，路径可写成 `"/Workshop/Door~1Leaf/Pivot"`。路径段里的 `/` 和 `~` 分别写作 `~1` 和 `~0`，匿名节点使用 `#索引`。重名或找不到时，结果的 `valid` 为 false。

`meshnode3d` 还提供 `source-index`、`parent-index`、`name`、`path`、`origin` 和 `axis-x/y/z`。原点和坐标轴在资产的初始坐标系内，包含节点的父子变换。三个布尔字段 `has-mesh`、`has-camera`、`has-light` 标记节点挂载的内容。 `Scene3D.mesh-node-indices(asset, kind?)` 按遍历顺序返回原始索引，可以按 `all`、`mesh`、`camera` 或 `light` 筛选。

节点查询不会触发资源导入或 GPU 上传。静态 glTF 继续使用扁平化网格，节点层级独立保存。AOT 将节点数据紧凑嵌入。VS Code 会为直接引用的 glTF 文件补全节点名称和路径。Python 的 `MeshAsset3D.node`、`node_at` 和 `nodes` 提供对应查询。 [节点查询示例](../examples/puzzle3d/mesh_nodes.xr)

`Scene3D.scene-node(objects, object, selector)` 读取场景中指定 glTF 节点的当前世界坐标。 `object` 是可见模型行的唯一 `id`，`selector` 与资产查询使用相同格式。原点与坐标轴包含当前动画混合、模型行的父级变换和枢轴。传入 `Scene3D.prepare(objects, world)` 时也会跟随插值后的物理位姿。查询复用场景准备时的节点矩阵，可用于读取无网格的挂点。找不到对象或节点、名称不唯一，或节点姿态无效时，`valid` 为 false。

```xr
property <scenemodel3d> scene <- Scene3D.prepare(root.actors);
property <meshnode3d> camera-mount <- Scene3D.scene-node(root.scene, "dolly", "/Camera rig/Hero");
```

实例表生成的各份摆放继续通过 `Scene3D.instance` 按地址查询。Python 可通过 `SceneModel3D.node` 和 `node_at` 读取场景节点。 [动画挂点示例](../examples/puzzle3d/animation_blend.xr)

#### 挂到 glTF 节点

在子模型行设置 `parent` 和 `parent-node: string`，即可把它挂到父模型内部的 glTF 节点。使用唯一名称、完整路径或 `"#索引"`。子行的坐标、旋转、缩放和枢轴在挂点局部空间内，随动画混合及父行的物理位姿更新。场景准备共享每个动画资产的姿态，绘制、拾取和坐标映射使用解析后的子行变换。

```xr
BlendActor {
    id: "badge", parent: "movement", parent-node: "#1",
    mesh: "primitive:sphere", x: 0.60, z: 0.35,
    scale-x: 0.24, scale-y: 0.24, scale-z: 0.24,
    color: #f5e987, ..root.defaults
}
```

空 `parent-node` 使用父行自身的变换。父行无效或不可见、名称有歧义，或挂点缺失时，子树不会绘制或被拾取。挂点从主资产层级取值，在相机 LOD 和 GPU 实例展开之前解析。相机与方向映射使用挂点的旋转分量。VS Code 可以从同一列表的具名父行补全节点，支持 `@mesh-url` 和源文件固定的 `MeshLoader3D.asset`。 [动画挂点示例](../examples/puzzle3d/animation_blend.xr)

#### 直接查询 SceneView3D

`view.render-stats() -> renderstats3d` 可在绑定中读取该视口的渲染统计。把 `render-stats-revision` 从 0 改为正整数，视口会在下一次绘制时采样该序号。改成另一个正整数会重新采样，改回 0 会清空。需要周期更新时，可用计时器递增序号。

快照提供 `valid`、`revision`、`frame`、`work`、输出与光栅尺寸、`samples`、`cpu-micros`、网格与粒子绘制计数、阴影与捕获计数，以及上传的网格字节数。未产生新的 3D 绘制时，`work` 可为 `"retained"` 或 `"display-only"`。采样不会使缓存纹理失效。

命令计数包含视口录制的颜色、阴影、捕获、粒子与后处理通道。`render-passes` 和 `compute-passes` 是渲染与计算通道数，`compute-dispatches` 是计算命令数。`draw-calls` 统计绘制调用，`draw-vertex-references` 按各次绘制的顶点或索引范围乘以实例数统计引用。它们可以在没有 GPU 时间戳的设备上使用。2D 窗口合成和呈现属于独立阶段。原生扩展可以直接使用 GPU 编码器，调用这类扩展的采样用 `commands-complete: false` 标出，已观察到的命令仍可读取。

资源字段描述同一个渲染器中各视口共享的缓存。一次应用采样会在帧提交后计算一份资源快照，同帧请求的各视口共用这份数据。`resource-frame` 标记采样帧，`graphics-backend` 给出图形后端。

| 字段 | 统计范围 |
| --- | --- |
| `cached-mesh-buffers`、`cached-mesh-bytes` | 网格缓存中的 GPU 缓冲区数量和字节数，包括共享顶点、索引与形变数据。 |
| `cached-textures`、`cached-texture-bytes` | 3D 图像缓存中的纹理数量和数据字节数，包括 mip、压缩块、立方体面和体积层。共享存储的颜色视图只计一次。 |
| `packed-texture-bytes` | 存放合并材质通道的 GPU 缓冲区字节数。 |
| `viewport-cache-bytes` | 保留的视口输出、显示输入和抗锯齿历史纹理占用的数据字节数。 |
| `scene-draw-pipelines`、`effect-pipelines`、`sky-compute-pipelines` | 场景颜色绘制、自定义后处理和可编程天空三个缓存中的管线数。 |
| `allocator-available`、`device-allocations`、`device-allocated-bytes`、`device-reserved-bytes` | 设备分配器报告的可用性、分配数量、已用和保留字节数。共享同一 GPU 设备的渲染器都属于这个范围。 |

帧节奏由同一个渲染器中的视口共享。`frames-per-second` 是过去一秒内成功提交的帧数，`frame-interval-micros` 是与上一提交间隔，`max-frame-interval-micros` 是过去一秒内结束的最长帧间隔。首帧已有帧数，有前一帧时 `frame-timing-valid` 为真。间隔也包含窗口闲置到下一帧之间的时间。

使用 macOS Metal 的 `PresentationProfile::Presented` 路径时，drawable 回调提供实际呈现时间。`presentation-frame`、`presentations-per-second`、`presentation-interval-micros` 和 `max-presentation-interval-micros` 来自最近送达的呈现反馈，可能对应较早的提交。`presentation-timing-valid` 表示有实际呈现间隔。`frame-timing-truncated` 和 `presentation-timing-truncated` 分别标记有帧落出计数容量的采样。

GPU 时间异步补入同一快照，使用 `gpu-supported`、`gpu-valid`、`gpu-nanos`、`gpu-passes` 和 `gpu-truncated` 读取。GPU 时间只覆盖该视口被采样的通道。可在预览中选择 `RenderStatsDemo`，或用 `bazel run //examples/puzzle3d:play_texture_size -- --render-stats` 打开双视口示例。 [统计示例](../examples/puzzle3d/texture_size.xr)

为视口指定 ID 后，可以用 `view.project(world)` 将世界坐标映射为视口内的逻辑像素与相机深度。用 `view.unproject(point, depth, fallback)` 还原世界坐标。两者读取完成布局的相机，适用于具名相机、自动构图、当前宽高比和取景留白。投影结果的 `inside` 也考虑视口自己的裁剪矩形。

`view.project-bounds(bounds: bounds3d) -> bounds2d` 将世界空间包围盒裁剪到相机视锥、视口 scissor 和全局剖切面后，再投影到视口内的逻辑像素。结果提供 `min`、`max`、`width`、`height` 和 `valid`。可以将描边命令绑定到结果，为模型绘制 2D 选框。结果覆盖包围盒在视口中的部分，实际网格轮廓和遮挡情况仍由场景绘制决定。 [投影包围盒示例](../examples/puzzle3d/project_bounds.xr)

`view.screen-ray(point: point2d) -> viewray3d` 根据主视口相机生成世界射线。`view.input-ray(point: point2d)` 沿用 `input-capture` 的相机和裁剪区域，适合在带具名捕获的画面中处理输入。参数是相对于视口左上角的逻辑像素。结果提供 `origin`、单位向量 `direction`、`near-distance`、`far-distance` 和 `valid`。裁剪距离从射线原点起算，支持无限远裁剪面。画面外或被视口裁剪的点返回无效射线。

`view.world-units-per-pixel(world: point3d) -> float` 返回该世界点所在投影平面上一个水平逻辑像素对应的世界距离。`view.input-world-units-per-pixel(world)` 使用 `input-capture` 的相机和有效视口尺寸。两者沿用固定像素尺寸 `Item2D` 的相机计算，在相机或深度无效时返回 0。结果可以用于保持 3D 手柄、标记或线段的显示尺度。

`Scene3D.plane-hit(ray, plane-point, normal) -> hit3d` 计算射线与世界平面的交点。平行射线、零法向量和超出相机裁剪深度的交点返回无效命中。有效结果包含 `position`、单位法向量和 `distance`，对象 ID 为空，行号为 `-1`。它可以在没有网格的区域上拾取地面，也可以作为拖拽平面。 [地面拖拽示例](../examples/puzzle3d/plane_drag.xr)

`Vector3D.dot(a, b) -> float` 计算点积，`Vector3D.cross(a, b) -> vector3d` 计算叉积。用 `Vector3D.normalized(v)` 获取单位方向。零向量或包含非有限分量的向量归一化后返回零向量。

`Vector3D.angle-between(left, right) -> float` 计算两个方向之间的空间夹角，单位是度，范围为 0 到 180。零向量或包含非有限分量的向量返回 `-1`。

### PlaneDrag3D

从 `crates/xrack/ui/drag3d.xr` 导入 `PlaneDrag3D`。将它覆盖在与 `SceneView3D` 相同的位置和尺寸上，让 `ray-at(point: point2d) -> viewray3d` 调用 `view.input-ray(point)`。需要先确认拖拽对象时，可在回调中按拾取结果返回有效射线或默认的无效射线。

| 属性 | 类型 | 用途 |
| --- | --- | --- |
| `active` | `bool` | 启用组件，默认 `true` |
| `target-position` | `point3d` | 按下时记录的对象位置 |
| `plane-point` | `point3d` | 平面经过的世界点，默认原点 |
| `plane-normal` | `vector3d` | 平面法向，默认 +Y |
| `grid-step` | `float` | 世界单位的吸附步长，默认 `0`，连续移动 |
| `grid-axis` | `vector3d` | 一个网格轴的方向提示，默认 +X |
| `dragging` | `bool` | 当前是否正在拖拽 |
| `position` | `point3d` | 拖拽中输出提议位置，空闲时输出 `target-position` |

组件在按下时记录抓取点和世界平面，因此对象保持抓取偏移。吸附将相对位移沿平面内的两条垂直网格轴取整。显式的轴提示会先投影到平面上，与法向平行时自动选择备用轴。

`drag-started(position)` 提供初始位置，`drag-moved(position, delta)` 提供变化的位置和相对初始位置的位移。释放时调用 `drag-ended(position)`，由应用决定是否提交。指针取消或调用 `cancel-drag()` 时，`drag-canceled(original)` 提供初始位置。如果应用已把中间位置写到自己的模型，可用该位置恢复。 [组件源码](../crates/xrack/ui/drag3d.xr) · [地面拖拽示例](../examples/puzzle3d/plane_drag.xr)

### AxisDrag3D

从同一个 `drag3d.xr` 导入 `AxisDrag3D`。组件沿 `axis: vector3d` 指定的世界方向移动对象，默认方向为 +X。它在开始时保存对象位置、轴和步长，根据按下时的视线选择经过对象的拖拽平面。对象保持相对于抓取点的偏移。

`min-offset` 和 `max-offset` 是相对于本次按下位置、沿单位轴的有符号距离。下限取非正值，上限取非负值，默认两边都足够覆盖通常的场景范围。设为 `0` 可以禁止该方向的移动。`grid-step` 先吸附沿轴的位移，再应用上下限，因此可以精确停在行程终点。零轴、无效射线或接近沿轴观察时跳过该次采样。

`ray-at`、`position`、`dragging` 和拖拽回调与 `PlaneDrag3D` 相同。把模型位置绑定到 `position` 可以预览移动，再在 `drag-ended` 中更新业务模型。在示例中点击 **Plane**，可依次切到 X、Y 和 XY 斜轴，也可以切换镜头、捕获相机和吸附开关。 [示例](../examples/puzzle3d/plane_drag.xr)

### RotationDrag3D

从 `drag3d.xr` 导入 `RotationDrag3D`，覆盖到视口上，并把 `ray-at(point)` 接到 `view.input-ray(point)`。用 `pivot: point3d` 和 `axis: vector3d` 确定世界坐标中的旋转平面。用 `target-orientation: quaternion3d` 提供当前姿态，绑定模型的朝向到组件输出的 `orientation` 来预览。

`angular-step: float` 用度设置吸附间隔，默认 `0` 表示连续旋转。手势按右手方向累计相邻采样的角度，因此 `delta-degrees` 可以超过一整圈。按下时会固定旋转轴、枢轴、吸附间隔和初始姿态。`minimum-radius` 默认是 0.08 世界单位，避免中心附近的方向受细小指针移动影响。指针进入这一区域、离开有效视口或遇到接近平行的射线时，会保留当前角度。重新获得有效采样后从新方向继续累计。

`drag-moved(orientation, degrees)` 报告吸附后的姿态和本次拖动的总角度。`drag-ended(orientation, degrees)` 可用于保存姿态，`drag-canceled(original)` 提供按下时的姿态。释放或取消后，`orientation` 回到应用提供的 `target-orientation`，`delta-degrees` 回到 0。 [旋转拖拽示例](../examples/puzzle3d/rotation_drag.xr)

### ScaleDrag3D

从 `drag3d.xr` 导入 `ScaleDrag3D` 和 `ScaleDragMode3D`。将 `ray-at(point)` 接到 `view.input-ray(point)`，将模型当前尺寸和朝向分别绑定到 `target-scale: vector3d` 和 `target-orientation: quaternion3d`。用世界坐标中的 `pivot` 指定缩放中心。

`mode` 默认是 `Uniform`，按拖拽平面上到枢轴的距离比例同时改变三个轴。`X`、`Y` 和 `Z` 选择模型的一个局部轴，再用 `target-orientation` 确定该轴在世界空间中的方向。单轴模式保留另外两个分量。倍率始终为正，已有的镜像轴保持原来的符号。

`factor-step` 指定以倍率 1 为基准的吸附间隔，默认 0 表示连续变化。`min-factor` 和 `max-factor` 默认是 0.1 和 10，按下时会将范围调整到包含 1。吸附后再应用上下限。`minimum-distance` 默认 0.05 世界单位，用于跳过离枢轴太近的起点。沿选择轴观察时无法稳定计算位移，组件会跳过该采样。

将模型 `scale` 绑定到输出的 `scale-value` 即可预览，`factor` 提供当前手势倍率。用 `drag-ended(scale, factor)` 保存尺寸，或用 `drag-canceled(original)` 处理取消。释放或取消后，`scale-value` 回到 `target-scale`，`factor` 回到 1。 [缩放拖拽示例](../examples/puzzle3d/scale_drag.xr)

### TransformGizmo3D

从 `transform_gizmo3d.xr` 导入 `TransformGizmo3D`、`TransformGizmoMode3D` 和 `GizmoPose3D`。将组件的 `scene` 接到视口的 `model`，或用 `Scene3D.combine` 加入应用已有的模型。让组件覆盖同一个视口区域，并分别把只读的 `hit-at(point)` 和 `ray-at(point)` 接到 `view.hit(point)` 和 `view.input-ray(point)`。拾取按实际几何和场景遮挡选择手柄。点在手柄之外时，视口下层的选择或相机控件仍可接收输入。同一视口使用多个手柄组件时，为每个组件设置不同的 `id-prefix`。

| 模式 | 点选方式 |
| --- | --- |
| `Translate` | 拖动箭头或轴线沿该轴平移，或拖动 XY、XZ、YZ 方片沿所在平面平移 |
| `Rotate` | 拖动圆环绕该轴旋转 |
| `Scale` | 拖动一个轴端方块缩放该局部轴，拖动斜向的浅色方块等比缩放 |

通过 `target` 传入包含 `position`、`orientation` 和 `scale` 的 `GizmoPose3D`，将模型属性绑定到实时的 `pose`。在 `drag-ended(pose)` 中保存姿态。`drag-canceled(original)` 提供原姿态。`local-axes` 切换平移和旋转的坐标系，缩放使用模型局部轴。模式和坐标系以按下时为准。`size` 以世界单位指定手柄大小。用 `translation-step`、`angular-step` 和 `scale-step` 启用吸附，三个默认值都为 0。 [变换手柄示例](../examples/puzzle3d/gizmo3d.xr)

需要固定显示尺度时，设置 `screen-size: 64px`，并绑定 `units-per-pixel <- view.input-world-units-per-pixel(gizmo.pose.position)`。手柄几何会根据当前镜头将 64 个逻辑像素换算成世界尺度，轴仍按视角自然缩短。换算值变化后，组件在后续帧更新模型，拾取使用同一份缩放后的几何。换算值无效时会隐藏手柄。`screen-size` 默认是 `0px`，使用原有的世界单位 `size`。示例中的 **World size** 和 **Near camera** 可切换两种尺寸策略并对比远近镜头。

默认显示三个平面手柄，可用 `plane-handles: false` 关闭。XY 是蓝色，XZ 是绿色，YZ 是红色。平移时保留垂直于所选平面的坐标，`translation-step` 分别沿平面内的两条轴吸附。`drag-started(pose, handle)` 的手柄 ID 后缀分别为 `/xy`、`/xz` 和 `/yz`。在示例中选择 **Move**，拖动彩色方片，再切换 **Plane handles** 对比。

### GroupTransformGizmo3D

从 `transform_gizmo3d.xr` 导入 `GroupTransformGizmo3D` 和 `GizmoGroupMember3D`。将选中对象的稳定节点引用和世界位姿放进 `members`，并用 `pivot: point3d` 指定共同枢轴。手柄与 `TransformGizmo3D` 一样使用 `scene`、`hit-at` 和 `ray-at` 接入视口。组级缩放使用等比手柄，保留每个对象原有的尺寸比例和镜像方向。

按下时组件会快照成员和组位姿。拖动时可读取 `preview-members` 和 `preview-pivot`，或在 `drag-moved(members, pivot)` 中更新应用的场景。通过 `drag-ended(members, pivot, orientation)` 保存结果，用 `drag-canceled(original)` 恢复原始成员。将每个结果的 `reference` 解析到当前模型后再更新行，模型重排后仍会更新原来的对象。示例将该组件与 `SceneSelection3D` 组合，并以所选对象枢轴的平均位置作为组枢轴。 [组变换示例](../examples/puzzle3d/group_gizmo3d.xr)

组级平移也支持 `plane-handles: bool`，默认开启。拖动方片时，所有成员和共同枢轴按同一平面位移更新。

### TransformHistory3D

从 `transform_gizmo3d.xr` 导入 `TransformHistory3D` 和 `GizmoEditState3D`。每次有效的变换提交调用 `record-edit(before, after)`，传入编辑前后的成员、枢轴和朝向。组件会保存成员快照，并按稳定节点引用比较位姿，所以只重排成员或点按后原地松手不会产生一条新编辑。

通过 `can-undo` 和 `can-redo` 绑定操作状态，调用 `undo()`、`redo()` 或 `clear()`。实现 `apply(state) -> bool`，把快照中的引用解析到当前模型，再写回有效节点。返回 `true` 后历史游标推进，返回 `false` 时保留当前游标。撤销后记录新编辑会丢弃旧的重做分支。`limit` 默认为 64，记录时裁掉超出的最早编辑，设为 0 会在下一次记录时清空历史。

组变换示例接上了按钮、`Primary+Z` 撤销、`Primary+Shift+Z` 或 `Primary+Y` 重做。回放时会恢复涉及的选择和组枢轴。 [示例](../examples/puzzle3d/group_gizmo3d.xr)

### SceneSelection3D

从 `drag3d.xr` 导入 `SceneSelection3D` 和 `SelectionOperation3D`。将它覆盖在视口区域，分别把 `pick-at(point)` 和 `pick-in(start, end)` 接到 `view.pick-node(point)` 和 `view.pick-nodes-in-rect(start, end)`。前者选中最近的节点，后者选中所有与框相交的可拾取节点，包括被其他几何挡住的节点。两者返回稳定节点引用，模型重排后可以用 `Scene3D.resolve-node` 查询它们的当前行号。

将应用保存的 `[string]` 列表绑定到 `selection`，可通过 `preview-selection` 预览框中的命中结果。松手后在 `selection-committed(nodes)` 中保存列表，取消时会恢复应用原有的选择。拖动超过 `drag-threshold` 后显示选框，默认阈值为 5 个逻辑像素。`marquee-fill` 和 `marquee-border` 可自定义选框样式。

若要框选前方可见表面，可把 `pick-in` 接到 `view.pick-visible-nodes-in-rect(start, end)`。示例中的 **Visible only** 切换两种模式，**Occluder** 显示一块不可拾取的遮挡板。 [3D 选择示例](../examples/puzzle3d/scene_selection.xr)

`accept-node(reference) -> bool` 可以过滤本次拾取的结果，例如只接收应用数据模型中的节点。默认接受所有有效引用。与 3D 手柄同用时，可以用这个回调排除手柄自身的几何。

把视口的 `selected-nodes` 绑定到 `preview-selection`，即可同时高亮多个节点。渲染器按当前场景快照解析引用，无名节点也可以高亮。已删除或存在歧义的引用会被忽略。

`operation` 默认为 `Replace`。另外可选 `Add`、`Toggle` 和 `Subtract`，分别追加、反选和减选。操作在按下时确定。默认支持 Shift 追加、Ctrl 或 Command 反选、Alt 或 Option 减选。按键优先级依次为减选、反选、追加。关闭 `use-modifiers` 时，应用只使用显式指定的 `operation`。 [3D 选择示例](../examples/puzzle3d/scene_selection.xr)

#### SceneMeasure3D

从 `measure3d.xr` 导入 `SceneMeasure3D`，将它放在视口上方，和视口使用相同的位置与尺寸。把 `hit-at(point: point2d) -> hit3d` 连到视口的 `hit`，并将测量组件输出的 `scene-model` 与应用模型合并。测量按世界坐标记下真实表面命中点，两点间取三维直线距离。后续点选会延长路径并累加各段距离。路径、端点和固定像素标签参与场景绘制和遮挡，拾取可以穿过它们到达模型表面。 [测量示例](../examples/puzzle3d/measure_scene.xr)

```xr
import { SceneMeasure3D } from "measure3d.xr";

view := SceneView3D {
    width: 480px; height: 260px;
    model <- Scene3D.combine(root.world, ruler.scene-model);
}
ruler := SceneMeasure3D {
    width: 480px; height: 260px;
    unit: "m";
    hit-at(point) => { view.hit(point) }
}
```

- `point-count: int`、`first-point: point3d`、`last-point: point3d`、`segment-length: float` 和 `total-distance: float` 为只读输出。没有测量点时，位置和距离回到默认值。
- `last-angle: float` 取最近三个点在中间点形成的空间夹角，单位是度。有效范围是 0 到 180，点数少于三个或方向无效时返回 `-1`。开启 `show-label` 时，角度标签随中间点显示。
- `add-point(position: point3d) -> bool` 接收程序提供的世界坐标。`measure-at(point: point2d) -> bool` 以视口像素查询表面。无命中、连续重复点和达到 `minimum-segment` 以下的短段会被忽略。`undo()` 撤销最后一个点，`clear()` 清空路径，实际变化后发出 `changed(point-count: int, total-distance: float)`。
- `active: false` 暂停接收视口测量输入，已有路径仍保留。用 `marker-size`、`line-width`、`measurement-color`、`show-label` 和 `unit` 调整外观。`unit` 只设置标签后缀。一个视口合并多个测量工具时，用不同的 `id-prefix` 区分场景树分组。

若要让新测量点跟随模型，在 `ruler` 中设置 `follow-surfaces: true`，绑定 `source-model <- root.world`，并实现 `anchor-at(point) => { view.surface-anchor(point) }`。这里的 `root.world` 是合并测量标记前的原始场景。`add-anchor(anchor: surfaceanchor3d) -> bool` 也可直接加入能在该场景中解析的锚点。路径可混用固定点与表面锚点。切换模式只影响接下来的拾取。

模型移动时，距离、角度和标记随锚点更新。`changed` 在添加、撤销或清空时触发。锚点暂时丢失时，标记隐藏，路径在该点断开。`distance-valid` 为 `false`，`total-distance` 返回 `-1`。末段只有在相邻两点无法组成有效线段时返回 `-1`。用 `last-point-valid` 判断末点是否可用。原表面恢复后，测量恢复。

运行 `bazel run //examples/puzzle3d:play_measure_scene`，或在 VS Code 打开同名 `.xr` 预览。Bazel 工程可把 `//crates/xrack:ui/measure3d.xr` 加入 UI 库的 `sources`。Python wheel 在 `xrack/ui/measure3d.xr` 提供组件源码。

`view.point-visible(world: point3d, bias: float) -> bool` 可用于控制 2D 标注的显示。查询使用主视口当前的相机、裁剪矩形、剖切面、图层和 `render-models`。视口外、被裁剪或被不透明几何挡住的点返回 `false`。设为 `pickable: false` 的墙面仍会遮挡，透明混合和透射材质按可透视处理。以世界单位传入非负的 `bias`，可忽略贴近标记的少量深度差。查询使用场景几何的 CPU 相交测试，GPU 自定义着色、面板和后处理的像素结果有独立的绘制规则。 [标注示例](../examples/puzzle3d/scene_point_visibility.xr)

`view.pick(point)` 返回最近命中的对象 ID。 `view.hit(point)` 返回 `hit3d`，其中包含世界位置和行号。 `view.hit-all(point)` 返回按距离排序的命中列表。另有 `hit-row(point, row)`、`hit-subset(point, rows)`、`hit-instance(point, row, mesh-node, instance)`，以及返回行索引的 `pick-in-rect(start, end)`。拾取使用视口当前的图层掩码、裁剪面和 LOD。点和矩形的坐标相对于视口左上角。

对需要跨帧保留的目标，用 `view.hit-node(point, reference)` 或 `view.hit-node-subset(point, references)` 直接按稳定节点引用选取候选。候选被其他模型挡住时仍可命中，结果按距离从近到远排列。对声明式节点可直接读只读属性 `target.node-reference`。对记录模型可保存 `view.pick-node(point)` 的结果，或用 `Scene3D.node-reference(view.prepared-model(), row)` 取得指定行的引用。视口完成准备后才会发布声明式引用，节点隐藏或卸载后读取空字符串。

`view.ray-hit-node(origin, direction, max-distance, reference)` 和 `view.ray-hit-node-subset(origin, direction, max-distance, references)` 用同一组引用限制世界射线。`view.closest-point-node(origin, radius, reference)` 查询指定节点表面的最近点。候选列表会忽略失效和重复的引用。记录重排后，原引用仍指向原模型，返回的 `row-index` 是当前行号。 [稳定节点拾取示例](../examples/puzzle3d/scene_selection.xr)

当视口启用 `texture-input: true` 时，`view.hit-item(point: point2d) -> hit3d` 可查询该像素命中的交互贴图或已开启 `controller-input` 的 `Item2D`。结果的 `item-source: string` 是 `texture-source` 名称或面板的稳定来源标识，`item-position: point2d` 是相对源面板左上角的逻辑像素。贴图坐标计入 `base-item.uv-set` 及其 UV 旋转、翻转和平铺。遮挡、视口裁剪、禁用和重名来源遵循同一套输入规则。无可用来源时 `valid` 为 false。普通 `hit` 等几何查询的两个输入字段分别为空字符串和零坐标。 [交互贴图示例](../examples/puzzle3d/item_texture.xr)

从游戏角色、工具或其他任意世界坐标发起查询时，可以调用以下方法。它们使用该视口布局完成后的模型姿态、图层掩码、LOD 和实例可见距离，结果中的行号仍指向主场景记录。射线起点、方向、距离和半径均在世界空间，视口像素裁剪和相机近远裁剪面不限制这组查询。

| 方法 | 结果 |
| --- | --- |
| `view.ray-hit(origin, direction, max-distance)` | 返回最近的 `hit3d`。方向会归一化，距离以世界单位计。 |
| `view.ray-hit-item(origin, direction, max-distance)` | 用世界射线查询交互贴图或控制器面板，返回包含 `item-source` 和局部逻辑像素 `item-position` 的 `hit3d`。需要启用 `texture-input`。 |
| `view.ray-hit-all(origin, direction, max-distance)` | 返回所有命中的 `[hit3d]`，按距离排序。同一行保留一次命中，导入的 GPU 实例按实例地址分别计入。 |
| `view.ray-hit-row(origin, direction, max-distance, row)` | 只检测指定的主场景记录行。 |
| `view.ray-hit-subset(origin, direction, max-distance, rows)` | 只检测 `rows: [int]` 中的行，返回按距离排序的命中列表。 |
| `view.ray-hit-instance(origin, direction, max-distance, row, mesh-node, instance)` | 只检测特定实例。地址可使用命中的 `row-index`、`mesh-node-index` 与 `instance-index`。 |
| `view.closest-point(origin, radius)`、`view.closest-point-row(origin, radius, row)` | 在半径内找剖切后最近的可拾取三角面。切边上的结果按原三角面插值法线和 UV，距离以世界单位计。 |

世界射线拾取贴图时，离射线起点最近的表面决定能否命中面板。它会处理遮挡、UV 变换、重名或隐藏的面板，视口裁剪矩形和相机近远剪裁面只限制屏幕坐标查询。运行 `bazel run //examples/puzzle3d:play_item_texture -- --ray`，可切换射线目标、遮挡和裁剪。 [射线面板示例](../examples/puzzle3d/item_texture.xr)

同一次查询需要处理模型和嵌入式 2D 控件时，可用 `view.hit-scene(point)` 或 `view.ray-hit-scene(origin, direction, max-distance)`。二者按输入镜头的图层和裁剪设置选择最近的可拾取表面，屏幕查询也沿用输入视口的像素裁剪。结果的只读 `hit-kind` 为 `"geometry"`、`"item"` 或 `"miss"`。同一个模型表面装有可交互贴图时，开启 `texture-input` 会返回 `"item"`，可直接把命中结果交给 `set-hit-touchpoint`。关闭 `texture-input` 后，同一模型表面返回 `"geometry"`。 [统一拾取示例](../examples/puzzle3d/viewport_ui_depth.xr)

可见且允许拾取的 `Item2D` 即使关闭 `controller-input` 或视口的 `texture-input`，也会返回 `"item"`，其中 `object-id` 指向面板，`item-position` 给出面板局部像素。`item-input: bool` 表示结果携带可用于程序触点的目标。纯展示面板命中的 `item-input` 为 `false`，`item-source` 为空字符串。需要查询可操作面板时，仍可用 `hit-item` 或 `ray-hit-item`。 [展示面板拾取示例](../examples/puzzle3d/viewport_ui_depth.xr)

对于挂载面板和交互贴图，`item-child-id`、`item-child-kind`、`item-child-position` 给出命中点下最上层可见分支中的子项 ID、控件类型和子项局部像素。查询沿用绘制顺序、2D 变换及祖先裁剪，包括圆角裁剪。匿名子项的 ID 为空，仍可读取类型和位置。没有子项命中时类型为空，子项位置为零。`item-position` 继续使用源面板的局部坐标，可用于程序触点。示例中的 **Move label** 可以切换居中标签、圆角裁剪与层叠顺序。 [子项拾取示例](../examples/puzzle3d/viewport_ui_depth.xr)

`view.hit-scene-all(point)` 和 `view.ray-hit-scene-all(origin, direction, max-distance)` 返回从近到远排列的 `[hit3d]`。列表包含被挡住的可拾取模型和 2D 表面，可用于在同一射线下逐层选取。普通模型每行保留一次命中，GPU 实例按实例地址分别计入。交互贴图所在的表面只占一个条目。缺少可用的纹理来源时，该表面仍作为几何参与拾取。没有命中时返回空列表。选中 `item-input` 为 `true` 的条目后，可用 `set-hit-touchpoint` 把触点明确发送给该表面。 [多层拾取示例](../examples/puzzle3d/viewport_ui_depth.xr)

在回调中可调用 `view.set-touchpoint(source: string, position: point2d, id: int, pressed: bool)`，把程序触点送到交互贴图或启用控制器输入的 `Item2D` 内的 `TouchArea`、按钮、`CheckBox`、`RadioButton`、`Switch`、`Slider`、`RangeSlider` 或 `Dial`。坐标是源面板左上角为原点的逻辑像素，`ray-hit-item` 返回的 `item-source` 和 `item-position` 可直接传入。每个视口按调用方的 `id` 跟踪触点。同一 ID 首次按下发出 Down，按住更新发出 Move，抬起发出 Up。换到另一面板时先向旧面板发出 Up，再向新面板发出 Down。抬起时可传空源结束旧触点。视口关闭贴图输入、面板隐藏或目标失效时取消触点。开启 `TouchArea.multi-touch` 可以同时跟踪多个 ID，事件中的运行时触点 ID 属于独立命名空间。运行 `bazel run //examples/puzzle3d:play_item_texture -- --touch` 体验面板触点和射线触点。

对 `Button`、`RoundButton` 和 `ToolButton`，按下会更新贴图内的按压态，在按钮内抬起会触发点击。离开按钮后在外部抬起时取消按压。对 `Slider`，按住手柄会保留抓取偏移，拖动按滑轨方向和范围计算。设置 `live: false` 时，拖动先更新贴图内的手柄预览，抬起再提交值，取消时撤销预览。可用 `bazel run //examples/puzzle3d:play_item_texture -- --touch-controls` 体验标准控件。

`RangeSlider` 按触点选择手柄。两个手柄重合时，触点沿滑轨移动超过拖动阈值后，才根据方向选中下限或上限手柄。两种滑块都支持 `live: false` 的预览和提交。`Dial` 沿用控件的 `input-mode` 和 `wrap`，支持环形、水平和垂直拖动。用 `bazel run //examples/puzzle3d:play_item_texture -- --touch-ranges` 打开双手柄和旋钮示例。在 `ControllerTouchDemo` 的预览中也可以通过「双手柄滑块和旋钮」切换到这组控件。

`CheckBox` 抬起时按控件自身的状态规则切换，三态复选框沿用三态循环。`RadioButton` 通过所属组更新选择。触点从 `Switch` 指示器开始横向拖动时，贴图先显示滑块位置，越过中点后松手才更新 `checked`，并触发一次 `toggled()`。右到左布局反转拖动方向，取消触点会撤销预览。打开 `ControllerTouchDemo` 并勾选「复选、单选和开关」可体验这组控件。用 `bazel run //examples/puzzle3d:play_item_texture -- --touch-toggles` 打开原生示例。

`Scene3D.ray-hit` 等世界查询始终使用主网格。拖动 [LOD 示例](../examples/puzzle3d/lod.xr) 的相机距离后点击「检测射线」，可以查看当前显示网格上的命中位置。

首次布局前或视口隐藏时，投影和命中的 `valid` 为 false，ID 与列表为空，反投影返回 fallback。尺寸、相机或模型变化时会刷新查询数据。可在示例里点击导入模型查看对象 ID。 [示例](../examples/puzzle3d/declarative_mesh.xr)

#### 逐像素顺序无关透明

使用 `SceneView3D.oit-method: string` 显式选择透明合成方式。`"sorted"` 按子网格排序，`"weighted"` 使用加权合成，`"linked-list"` 记录每个像素中通过深度测试的透明片元，按深度排序后做 source-over 合成。省略此属性时沿用 `order-independent-transparency` 的设置。可在相交网格、精灵和模型粒子混合时切换比较。

链表缓冲的额外显存预算上限为 64 MiB。设置 `scissor-rect` 后，链表头和每帧清零范围按裁剪区的实际像素面积分配。平移同尺寸的裁剪框会复用缓冲。片元节点继续使用视口预算，密集裁剪区可使用剩余容量。4× MSAA 为每个样本保存独立链表，透明片元先与该样本的不透明颜色合成，随后解析为像素。单个样本超过 32 个片元时，该样本使用加权结果。整帧耗尽节点预算时，整帧使用加权结果。设备无法满足存储、只读深度或逐样本着色要求时，也会使用加权路径。需要严格排序的材质和特殊混合模式继续使用各自的排序与混合规则。 [相交透明面示例](../examples/puzzle3d/transparency.xr)

在同一个框内选择模型和挂载面板时，可使用 `view.pick-scene-nodes-in-rect(start, end)`。它按当前输入视图的近远裁剪面、图层、剖切和视口裁剪计算相交结果，包含被挡住的节点。`view.pick-visible-scene-nodes-in-rect(start, end)` 用有上限的像素采样选择前方表面。两者按场景行顺序返回去重的稳定节点引用 `[string]`，框选坐标使用视口局部逻辑像素，可从任意方向拖动。`Item2D` 按面板外形参与框选，是否开启控制器输入由应用单独设置。 [多层拾取与框选示例](../examples/puzzle3d/viewport_ui_depth.xr)

#### 视口裁剪矩形

`SceneView3D.scissor-rect` 接受包含 `x`、`y`、`width`、`height` 四个 `length` 字段的记录。坐标相对于视口左上角，单位为逻辑像素。可选的 `enabled: bool` 默认打开此矩形，省略整个属性时使用完整视口。超出视口的范围会取交集，空矩形只显示清屏背景。

裁剪限制网格、天空盒、粒子和深度通道的光栅写入，保持同一相机投影。内联视口与离屏纹理使用相同的坐标规则，后处理继续以裁剪后的帧为输入。命名捕获和反射探针使用各自的绘制区域。3D 贴图上的 2D 控件只接收裁剪区内的新指针命中，独立的 `Scene3D` 几何查询继续使用传入的参数。 [交互示例](../examples/puzzle3d/inline_view.xr)

#### 3D 地面网格

`SceneView3D.scene-grid: true` 在世界 XZ 平面绘制地面参考网格，默认关闭。`scene-grid-height` 是平面的世界 Y 坐标，默认 0。`scene-grid-spacing` 是线间距，默认 1，必须为有限正数，有效绘制范围为 0.0001 到 1000000。`scene-grid-color` 接受带透明度的颜色。`scene-grid-axes` 默认开启，用红色和蓝色区分 X、Z 轴。

网格使用视口相机和深度测试，前景几何可遮挡网格线。线条变密时逐渐淡出。透视、正交、反向深度、视口裁剪和抗锯齿沿用视口设置。网格只写入视口颜色，不生成网格顶点、拾取对象或碰撞体，也不写入命名捕获和反射探针。关闭网格时不会创建或提交网格管线。静止视口仍可复用缓存纹理。 [地面网格示例](../examples/puzzle3d/ground_grid.xr)

#### 按画序绘制的视口

`SceneView3D.depth-test: bool` 默认开启。关闭后，主视口的模型子网格统一按相机深度从远到近绘制，包括不透明、遮罩及混合材质。深度相同时按场景行与材质分段的顺序绘制。每个实例使用自己的位置，`Model3D.depth-bias` 可将子网格或实例的排序键推远或拉近。该设置也可放进 `environment-settings`，供多个视口共享。

画序模式适合各自独立的平面和需要明确叠层顺序的 3D 图形。交叉或相互穿插的网格仍需深度测试来正确遮挡。关闭主视口深度测试后，深度预通道、顺序无关透明、屏幕空间反射、间接光、环境遮蔽、景深、粒子软边深度淡出和屏幕空间玻璃折射不参与主画面。基于运动向量的时域抗锯齿回落到普通的帧混合。阴影图、具名捕获、反射探针及几何拾取使用各自的规则。场景内 2D 面板和粒子保留各自的绘制阶段。

运行 `bazel run //examples/puzzle3d:play_material_depth -- --depth-sort` 可比较三个重叠面板。保留排序偏移时关闭深度测试，后方蓝色面板和半透明红色面板会覆盖前方绿色面板。 [画序示例](../examples/puzzle3d/depth_sort.xr)

#### 不透明深度预通道

`SceneView3D.depth-prepass: bool` 默认关闭。设为 `true` 后，视口先用轻量着色器写入可见不透明与 Alpha 裁切网格的深度，让后续材质着色跳过被挡住的片元。预通道复用可见性、实例批次、动画顶点和裁切纹理。深度写在实际表面后方极小的偏移处，颜色通道再写入实际值，等深度表面仍沿用原有绘制顺序。

透明混合、透射和模型粒子沿用各自的通道。单个材质也可以用 `depth-draw-mode: "opaque-prepass"` 控制自己的覆盖范围，两个设置可在同一视口使用。线框模式使用线段覆盖，启用时视口跳过这项预通道。重叠物体多且材质片元开销高时可测试启用后的收益。额外的深度绘制也有成本。 [交互示例](../examples/puzzle3d/material_depth.xr)

#### 材质调试视图

在 `SceneView3D` 设置 `material-debug: string` 可以查看当前材质或光照的一项数据，默认值为 `"none"`。调试视图包含材质贴图、顶点遮罩和 `scene_material` 修改后的结果，并遵守透明混合、Alpha 裁切和已配置的 MSAA 或 SSAA。

| 值 | 显示内容 |
| --- | --- |
| `"base-color"`、`"emission"` | 线性基础色或发光颜色。 |
| `"roughness"`、`"metalness"` | 抗锯齿过滤前的材质粗糙度和金属度，按数值显示灰度。 |
| `"normals"` | 经过法线贴图和材质程序修改的世界空间法线，按 RGB 显示。 |
| `"tangents"`、`"binormals"` | 法线贴图使用的世界空间基向量。没有有效网格切线时用 UV 导数计算，退化 UV 显示为黑色。 |
| `"f0"` | 材质在垂直入射时的线性反射率。 |
| `"diffuse"`、`"specular"` | 实时与烘焙的漫反射，或直射高光与环境反射。两种视图都包含对应的自定义光照函数和清漆影响。 |
| `"ambient-occlusion"` | 材质遮蔽与已开启的屏幕空间环境遮蔽相乘后的可见度。 |
| `"shadow-occlusion"` | 能照到表面的灯当中，实时阴影的最低可见度。白色表示可见，黑色表示遮挡。 |

调试颜色直接显示，跳过泛光、景深、调色、雾、时间累积和屏幕空间反射或全局光照。命名捕获和实时反射仍渲染正常的材质。切换调试项会重绘视口，并继续复用网格、实例数据和有效的阴影图。 [材质调试示例](../examples/puzzle3d/material_debug.xr)

`SceneView3D.debug-wireframe` 是默认关闭的布尔属性。设为 `true` 后，视口以当前材质绘制网格三角形的边，可以和 `material-debug: "normals"` 等诊断通道组合。具备原生线框能力的 GPU 可直接复用索引网格，其他 GPU 在首次切换时建立并缓存三角形顶点流，由 WGSL 计算边缘覆盖。阴影、实时反射和命名捕获各自使用原有的绘制设置。 [线框示例](../examples/puzzle3d/material_debug.xr)

#### 声明式 PBR 材质

可以给场景对象增加 `material` 字段，值是一个自定义记录。比如场景记录声明 `material: SurfaceStyle` 后，可以绑定下面的材质因子。

```xr
struct SurfaceStyle {
    base-color: color,
    metalness: float,
    roughness: float,
}
```

`SurfaceStyle { base-color: #b87648, metalness: 0.65, roughness <- root.roughness }` 可以用在内置球体、盒体或导入的 glTF 上。内置模型默认使用白色底色、金属度 0 和粗糙度 0.5。对 glTF，同一记录的因子覆盖对应的各子网格材质，未声明的字段继承原值。原始贴图、UV、法线贴图和场景记录中的 `color` 仍参与着色。若材质记录有 `enabled: bool` 字段，可以设为 `false` 恢复模型原有材质。

| 字段 | 类型和行为 |
| --- | --- |
| `base-color` | `color`，保留 alpha。底色贴图与物体的 `color` 继续与它相乘。 |
| `metalness`、`roughness` | `float`，范围 0 到 1。现有组合贴图继续调节这些因子。 |
| `occlusion-amount` | `float`，控制环境遮蔽贴图的强度，范围 0 到 1。 |
| `specular-amount`、`specular-color` | `float` 和 `color`，分别控制介电材质的镜面反射强度和颜色。强度范围 0 到 1。 |
| `thickness`、`attenuation-distance`、`dispersion` | `float`，控制体积厚度、吸收的参考距离和色散。 |
| `attenuation-color` | `color`，表示光穿过参考距离后各通道保留的比例。 |
| `emissive-color`、`emissive-strength` | `color` 与 `float`。发光颜色使用线性值乘以强度和原始发光贴图，强度范围 0 到 64，默认倍数 1。 |
| `alpha-mode`、`alpha-cutoff` | `string` 与 `float`。支持 `"opaque"`、`"mask"`、`"blend"`。裁切阈值默认 0.5，拾取与阴影共用材质的透明规则。 |
| `material-shader`、`shader-parameters` | `string` 与 `vector3d`。引用 WGSL 材质程序并传入三个可绑定参数。 |
| `shader-displacement` | `float`，限制顶点程序在每条局部坐标轴上的最大位移。 |
| `shader-textures` | 记录列表。按索引向 WGSL 提供图片、实时二维纹理和命名场景捕获。 |
| `unlit` | `bool`。显式 `unlit: false` 可以让导入的不受光材质使用 PBR。 |
| `clearcoat`、`clearcoat-roughness` | `float`，范围 0 到 1。控制清漆反射强度和粗糙度。 |
| `transmission`、`index-of-refraction` | `float`，范围分别为 0 到 1 和 1 到 3。透射使用视口当前的背景和深度，导入模型的厚度或体积参数继续生效。 |

材质调整属于绘制更新。网格、蒙皮和已有的贴图可以在参数变化时留在 GPU 上。只改变粗糙度、清漆或底色 RGB 时，阴影图可继续复用。 [声明式材质示例](../examples/puzzle3d/authored_material.xr)

#### 薄片漫透射

材质记录可用 `diffuse-transmission: float` 控制纸张或叶片的背光透射，范围 0 到 1，默认 0。增大强度时，部分漫反射能量转为另一半球的漫透射，镜面反射保持自己的菲涅耳响应。`diffuse-transmission-color: color` 控制透射后的颜色，默认白色。

`diffuse-transmission-map` 以线性值调节强度，默认读取 A 通道，可用 `diffuse-transmission-channel` 选择 R、G、B 或 A。`diffuse-transmission-color-map` 使用 sRGB 的 RGB 通道乘以透射颜色。两张贴图可分别设置 UV、寻址与过滤，和已有材质贴图共享三组打包缓冲。材质按自身的 alpha 模式写深度、投影并参与拾取。

glTF 导入读取候选扩展 `KHR_materials_diffuse_transmission`，包括强度、颜色、两张贴图和纹理变换。该扩展使用金属度与粗糙度工作流。运行 `bazel run //examples/puzzle3d:play_material_sheen -- --diffuse-transmission` 可对照左侧的 .xr 材质与右侧的 glTF 材质，切换灯光方向和 .xr 的遮罩通道。 [薄片漫透射示例](../examples/puzzle3d/diffuse_transmission.xr)

#### 镜面光泽工作流

将材质记录中的 `material-workflow: string` 设为 `"specular-glossiness"`，可以分别指定漫反射色和镜面反射色。`base-color` 和 `base-color-map` 提供漫反射色，`specular-color` 和 `specular-color-map` 给出法线方向的镜面反射。金属度字段在此工作流中不参与混合。`glossiness: float` 范围为 0 到 1，首次切换时默认 1，光泽越高，高光越集中。折射率仍可独立控制透射。

`glossiness-map` 支持纹理键或采样器记录。默认读取 A 通道，可通过 `glossiness-channel` 改用 R、G 或 B。光泽系数和贴图通道值相乘，再转换为粗糙度。材质使用已有的表面参数纹理槽位，调整光泽系数或线性数据图的通道时可以复用网格、贴图和阴影资源。

导入的 glTF 可以直接使用 `KHR_materials_pbrSpecularGlossiness`。扩展里的漫反射贴图按 sRGB 采样，打包的镜面光泽贴图使用 sRGB 的 RGB 和线性的 A。示例中左侧为 `.xr` 材质，右侧是使用这个 glTF 扩展的面板。 [材质对照示例](../examples/puzzle3d/authored_material.xr)

#### 可编程材质

将 `@material-shader-url("effects/material_surface.wgsl")` 绑定到模型材质或指定槽位的 `material-shader` 字段。路径相对当前 `.xr` 文件。Bazel 的 `xr_ui_library` 需要声明该 WGSL 文件。空字符串使用内建着色。

```xr
struct ProgramStyle { material-shader: string, shader-parameters: vector3d }

ProgramStyle {
    material-shader: @material-shader-url("effects/material_surface.wgsl"),
    shader-parameters: Vector3D.new(0.9, 0, 0),
}
```

片元材质使用 `fn scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface`。输入提供两套 UV、世界坐标、观察方向、顶点色、正反面标记和三个参数。材质程序可以修改已经采样的线性底色、自发光、世界空间法线、粗糙度和金属度。PBR 材质用修改后的数据求光照，无光照材质以底色加自发光输出。透明度和裁切继续用材质原本的设置，编译器会拒绝在自定义函数中使用 `discard`。

绑定参数可以随交互或动画变化，保持相同 WGSL 时可以复用着色器管线和顶点缓冲。VS Code 在保存 WGSL 后更新材质预览。 [逐槽着色示例](../examples/puzzle3d/material_shader.xr) · [WGSL 材质](../examples/puzzle3d/effects/material_surface.wgsl)

`shader-textures` 的记录用 `texture: string` 引用 `@texture-url(...)`，用 `item: string` 引用当前窗口中 Rectangle 的 `texture-source`，或用 `capture: string` 引用当前视口的命名画面。输入优先级为 `capture`、`texture`、`item`。每项可设置 `enabled: bool`、`filter: string`（`nearest` 或默认 `linear`）、`wrap-u` 和 `wrap-v`（默认 `clamp`，也可选 `repeat` 和 `mirror`）。图片的 `color-space` 默认为 `srgb`，数据图可选 `linear`。实时二维源按其捕获编码转换。

WGSL 用 `material_texture(index, uv)` 取得直通 alpha 和线性 RGB。索引为从 0 开始的 `u32`，采样使用第 0 层 mip。可用 `material_has_texture(index)` 查询输入，`material_texture_size(index)` 读取像素尺寸。输入缺失、禁用或超出 GPU 槽位时，查询返回 false、零尺寸和透明黑。最多提供四项。只有 16 个片元纹理槽位的设备可为普通材质提供前三项，启用清漆后槽位全部用于 PBR。 [贴图输入示例](../examples/puzzle3d/material_texture_inputs.xr) · [WGSL 采样](../examples/puzzle3d/effects/material_texture_inputs.wgsl)

`shader-textures` 也可用 `@texture-url("model.ktx2")` 加载 KTX 或 KTX2 六面贴图。用 `material_has_cubemap(index)` 查询类型，用 `material_cubemap(index, direction)` 按 `vec3<f32>` 方向采样，或用 `material_cubemap_lod(index, direction, lod)` 选择 mip。尺寸查询返回单面的宽高，二维采样函数遇到立方体输入时返回透明黑。立方体材质采用线性过滤及 mip 间插值。 [材质和后处理对照示例](../examples/puzzle3d/shader_cubemap.xr)

同一 WGSL 文件可以定义多个材质函数。`fn scene_vertex(input: XrVertexInput) -> vec3<f32>` 修改顶点位置。顶点输入包括蒙皮和 morph 后的局部坐标 `input.position` 以及 `input.parameters`。返回值是局部坐标中的附加位移。正值 `shader-displacement` 开启位移，默认值为 0，允许范围为 0 到 10000。运行时会按该值限制各轴的位移并扩展渲染包围盒。颜色、阴影、深度和运动矢量使用同一顶点函数，TAA 使用上一帧的位移参数。

顶点函数可实现风摆、波浪和局部滑动。表面法线仍由网格与片元材质提供，`shader-textures` 的采样函数用于片元阶段。CPU 拾取、碰撞和烘焙使用原始网格及其蒙皮和 morph 姿态。需要精确交互时，可在 CPU 上用与视觉位移相符的碰撞体。 [顶点示例](../examples/puzzle3d/vertex_program.xr) · [WGSL 顶点函数](../examples/puzzle3d/effects/vertex_program.wgsl)

#### 可编程光照

受光材质可定义 `scene_light(input: XrLightInput, response: XrLightResponse) -> XrLightResponse`。引擎对方向光、点光和聚光分别调用该函数。用 `input.kind` 与 `XR_DIRECTIONAL_LIGHT`、`XR_POINT_LIGHT` 或 `XR_SPOT_LIGHT` 匹配。输入还提供世界空间光照方向、线性灯光颜色、衰减、阴影可见度和菲涅耳响应。`input.shading` 包含表面参数和材质输入，包括可绑定的 `shader-parameters`。返回线性漫反射与镜面反射响应。默认响应已包含表面与灯光方向夹角的余弦，引擎在返回后乘以灯光颜色、衰减和阴影可见度。

`scene_ambient(input: XrAmbientInput, diffuse: vec3<f32>) -> vec3<f32>` 处理动态环境漫反射。输入包含场景与探针的环境辐照度、遮蔽因子和材质参数。返回的线性颜色参与环境遮蔽、清漆分层和屏幕空间间接光。烘焙光照贴图负责它所覆盖的漫反射项。两个函数可以独立声明，也可与顶点和表面函数搭配。 [光照工作台示例](../examples/puzzle3d/material_lighting.xr) · [WGSL 光照函数](../examples/puzzle3d/effects/material_lighting.wgsl)

#### 各向异性高光

用 `anisotropy-strength: float` 控制拉丝金属等材质的方向性，范围 0 到 1，默认为 0。用 `anisotropy-rotation: float` 沿网格切线平面旋转高光，单位为度。强度增加时，GGX 高光沿所选方向展宽。

`anisotropy-map` 可接收 `@texture-url(...)` 或带采样设置的记录。贴图按线性数据读取，RG 从 0 到 1 映射为切线空间的 −1 到 1 方向，B 与材质的强度相乘。网格可以使用导入的切线，也可以从 UV 导数提取方向。没有有效 UV 或切线时使用模型局部坐标作为基准。

glTF 的 `KHR_materials_anisotropy` 会保留强度、旋转和方向贴图。glTF 文件里的旋转单位为弧度。直射光使用各向异性 GGX，环境探针和屏幕空间反射用偏转法线近似反射方向，保留原有的粗糙度预过滤。调节参数时复用网格、贴图和环境探针。 [拉丝金属示例](../examples/puzzle3d/material_anisotropy.xr)

#### 薄膜虹彩

金属度与粗糙度材质可用 `iridescence-factor` 控制薄膜干涉强度，范围 0 到 1，默认 0。用 `iridescence-index-of-refraction` 设置薄膜折射率，默认 1.3，最小 1。用 `iridescence-thickness-minimum` 和 `iridescence-thickness-maximum` 设置厚度两端，单位为纳米，默认 100 和 400。

`iridescence-map` 默认读取线性 R 通道并乘以强度。`iridescence-thickness-map` 默认读取线性 G 通道，在两端之间插值。可以用 `iridescence-channel` 和 `iridescence-thickness-channel` 改选通道。省略厚度贴图时使用最大值，厚度为 0 时沿用底层材质的菲涅耳反射。两张贴图支持独立的坐标和采样设置。

glTF 导入保留 `KHR_materials_iridescence`，也支持把该扩展声明为必需。直射光按半角计算薄膜反射，环境光使用视角相关的菲涅耳近似，并沿用探针的粗糙度预过滤。`f0` 诊断视图可查看正视时的反射颜色。 [材质调试示例](../examples/puzzle3d/material_debug.xr)

#### 织物光泽

用 `sheen-color: color` 和 `sheen-roughness: float` 为金属度与粗糙度材质加入织物光泽。颜色默认为黑色，光泽粗糙度范围为 0 到 1，默认值为 0。它独立于基材粗糙度，控制天鹅绒等材质在斜视时亮边的宽度。

`sheen-color-map` 读取 sRGB 的 RGB 通道并乘以光泽颜色。`sheen-roughness-map` 默认读取线性 A 通道并乘以光泽粗糙度，可用 `sheen-roughness-channel` 选用 R、G 或 B。两张贴图可以使用不同的 UV、变换和采样设置。

glTF 导入会保留 `KHR_materials_sheen`。直射光使用 Charlie 分布，环境光复用现有预过滤探针来近似织物光泽。着色会按光泽层的方向反照率调整基材反射。与虹彩或清漆合用时，光泽层在带虹彩的基材上方，清漆位于最外层。 [织物示例](../examples/puzzle3d/material_sheen.xr)

#### 菲涅耳反射

菲涅耳曲线决定正视表面和斜看表面时的反射比例。底层材质使用下表字段，清漆层使用对应的 `clearcoat-fresnel-*` 字段，可以分别调节两层。

| 字段 | 类型和行为 |
| --- | --- |
| `fresnel-power` | `float`，范围 0.125 到 64，默认 5。较小的指数让反射更早随视角变亮。 |
| `fresnel-scale` | `float`，范围 0 到 8，默认 1。乘以反射曲线。 |
| `fresnel-bias` | `float`，范围 −1 到 1，默认 0。在缩放后加到反射曲线上，结果限制在 0 到 1。 |
| `fresnel-scale-bias-enabled` | `bool`，默认 `false`。开启后应用缩放和偏移。指数独立生效。 |

直射光用修改后的 Schlick 曲线计算高光和剩余的漫反射能量。环境探针和屏幕空间反射共享同一份 GGX 积分近似，借助角度映射应用新的指数。未自定义曲线的材质使用普通着色管线。绑定参数可以在保留 GPU 网格和探针的情况下更新。 [菲涅耳示例](../examples/puzzle3d/material_fresnel.xr)

#### 顶点颜色和材质遮罩

glTF 的 `COLOR_0` 默认与材质底色相乘，顶点 alpha 也参与 `"mask"` 和 `"blend"` 模式。材质记录可用 `vertex-colors: bool` 控制这一步，默认 `true`。设为 `false` 时，深度、阴影、运动向量、拾取和绘制会一起跳过顶点 alpha，材质、物体和贴图的透明规则仍生效。

材质也可以用插值后的顶点颜色做参数遮罩。每个遮罩字段接收 `"r"`、`"g"`、`"b"`、`"a"` 中的一个值，用所选通道乘以对应的材质参数。使用 `"none"` 关闭该遮罩，包括清除先前层级的覆盖。遮罩可在 `vertex-colors: false` 时继续使用。

| 遮罩字段 | 被调节的参数 |
| --- | --- |
| `vertex-metalness-channel`、`vertex-roughness-channel` | 金属度、粗糙度 |
| `vertex-normal-channel` | 底层法线贴图强度 |
| `vertex-occlusion-channel`、`vertex-specular-channel` | 环境遮蔽贴图强度、介电材质高光强度 |
| `vertex-clearcoat-channel`、`vertex-clearcoat-roughness-channel`、`vertex-clearcoat-normal-channel` | 清漆强度、粗糙度和法线贴图强度 |
| `vertex-transmission-channel`、`vertex-thickness-channel` | 材质透射、导入体积材质的厚度 |

例如 `vertex-colors: false, vertex-roughness-channel: "g"` 让 G 通道控制局部粗糙度，网格底色继续由材质和贴图决定。未提供 `COLOR_0` 的网格使用白色顶点值。改变遮罩时会复用 GPU 网格。 [顶点遮罩示例](../examples/puzzle3d/vertex_masks.xr)

#### 在 .xr 中定义实例表

在模型记录中声明 `instance-of: string` 和 `instance-template: bool`。原型可以是内置图元或导入的 glTF。实例行用 `instance-of: "shape"` 引用同一列表中唯一的原型 ID。原型行设为 `instance-template: true` 时只提供模型资源。`false` 或省略时，原型也能在自身的位置绘制。

实例继承原型选择的网格、材质、材质变体、动画、形变权重和 LOD。每行独立控制父节点、变换、颜色、可见性、图层、光照贴图、投影和交互标志。拾取返回实例自己的 `object-id` 和 `row-index`。若原型本身包含 glTF 实例组，也可以从 `mesh-node-index` 和 `instance-index` 定位组内的副本。缺失、重复或指向其他实例的原型引用会跳过该行的几何。导入资源的灯光和相机仍由资源的普通模型行挂载。

渲染器为引用同一原型的行共享已准备的材质和动画姿态，并批量提交可见实例。改变某行的位置或颜色会复用 GPU 网格。同样大小的实例缓冲可以更新连续的变化行，视锥裁剪后压紧的颜色批次也适用。大范围变化、行数变化或同一帧已使用该缓冲时，渲染器会准备独立的完整缓冲。Rust 的 `Renderer::scene_draw_stats()` 提供实例上传字节数、部分更新次数和缓冲分配次数。编译器将这类模型绑定作为绘制更新处理。VS Code 可以在同一列表的记录字面量里补全原型 ID。 [实例表和 LOD 示例](../examples/puzzle3d/instance_table.xr)

#### 种子生成的实例表

模型行的 `random-instances` 接收一条描述记录。必填的 `count: int` 控制数量，`seed: int` 默认 0。可选的 `enabled: bool` 默认开启，设为 `false` 时按普通模型绘制。可以给同一模型列表中的其他行关闭生成。

`Scene3D.random-instance-table(settings: record) -> instancetable3d` 接收相同的描述记录，返回可在多个模型之间共享的表。通过 `Scene3D.table-instance` 可以在建立场景前读取任意一行。表保存种子和归一化配置，绘制、碰撞和行查询按索引采样，构造时无需分配全部实例行。各个模型可独立用 `instance-count-override` 截取前缀。`enabled: false` 返回未加载的表，`count: 0` 返回已加载的空表。 [共享种子表和旧字段对照](../examples/puzzle3d/random_instances.xr)

`Scene3D.slice-instance-table(table, start, count)` 返回共享同一源实例表的窗口。零基 `start` 相对于传入的表，负数从 0 开始，超出范围得到空表。负数 `count` 取余下全部，0 返回空窗口。窗口可以继续切片。`Scene3D.table-instance(window, 0)` 读取窗口里的第一行，结果的 `instance-index` 仍指向原始行。将窗口绑定到 `Model3D.instance-table` 时，绘制、碰撞和拾取也保留原索引。

用 `position-min/max`、`rotation-min/max`、`scale-min/max` 指定三个 `vector3d` 范围。旋转分量按 X、Y、Z 表示角度。`proportional-scale: true` 让三个缩放轴使用同一个插值比例。`data-min/max` 接受与 `instance-data` 同形的四浮点记录。每对范围可只写一个端点以指定固定值。

`color-min/max` 提供颜色端点。`color-model: string` 的默认值为 `"rgb"`，按 sRGB 各通道采样。`"hsv"` 按色相、饱和度和 V 值采样，`"hsl"` 按色相、饱和度和亮度采样。采样结果以线性 RGB 乘入模型颜色，默认各通道独立采样。`proportional-color: true` 让四个通道沿两端点使用同一个插值比例。HSV 和 HSL 可用 `hue-min/max: float` 指定归一化色相，例如 `0` 到 `1` 表示整个色轮。灰度端点借用另一端点的色相。切换颜色设置沿用同一组位置、旋转、缩放和自定义数据样本。 [种子颜色示例](../examples/puzzle3d/random_instances.xr)

`grid-spacing: vector3d` 在正分量对应的轴上启用格点间距。实例按种子遍历不同格点，数量受格点容量和场景的 4096 个位置预算限制。保持相同种子和范围时，增减数量会保留先生成的实例。指定了 `instance-root` 会沿用其坐标系，生成的实例共用模型、材质、LOD 和碰撞形状。

普通几何的 `mesh-node-index` 为 `-1`，`instance-index` 是生成顺序中的零基编号。导入资产保留其源节点，叠加在导入实例表上时，实例编号为外层编号乘 4096 再加内层编号。可把拾取地址传给 `Scene3D.instance` 或精确拾取接口。 [种子实例示例](../examples/puzzle3d/random_instances.xr)

#### 材质的实例数据

模型记录可声明 `instance-data`，字段类型是包含 `x`、`y`、`z`、`w` 四个 `float` 的记录。每个实例独立绑定这四个值。WGSL 的 `XrVertexInput.instance_data` 和 `XrMaterialInput.instance_data` 都以 `vec4<f32>` 读取它们。省略该字段时使用资产实例数据，资产也未提供时使用四个零。顶点位移继续受 `shader-displacement` 限制，阴影、深度和运动矢量使用相同数据，TAA 会读取上一帧的实例值计算旧顶点位置。

顶点和片元输入还提供 `instance_index: u32` 与 `instance_color: vec4<f32>`。glTF 实例使用源实例表的零基编号，声明式实例使用模型行号，模型粒子使用其 GPU 实例流中的槽位。裁剪、透明排序和压紧都沿用这些编号。颜色的 RGB 是归一化 sRGB，alpha 保持线性。顶点输入的 `instance_transform: mat4x4<f32>` 把变形后的模型局部坐标转换到世界空间，包含父节点和实例根变换。

实例数据独立于网格与颜色变换缓冲。合批和视锥裁剪后的压紧按相同实例顺序提交这四个量，更新个别行时可只上传变化的范围。 [实例数据示例](../examples/puzzle3d/instance_data.xr) · [WGSL 程序](../examples/puzzle3d/effects/instance_data.wgsl)

#### 四元数姿态

`quaternion3d` 表示单位旋转，默认值为 `Quaternion3D.identity()`。用 `Quaternion3D.new(x, y, z, w)` 归一化原始分量，也可用 `from-axis-angle(axis, degrees)` 或 `from-euler(angles)` 构造。轴角和欧拉角都使用度，欧拉向量的三个分量依次表示 X、Y、Z 轴。零长度或非有限分量返回单位旋转。

`Quaternion3D.compose(first, next)` 先应用 `first`，再应用 `next`。`inverse` 求逆，`slerp(from, to, progress)` 沿最短旋转弧插值，`rotate(rotation, vector)` 旋转向量。分量 `x/y/z/w` 可读。模型记录和实例表行可以写 `orientation: quaternion3d`，优先使用该字段决定局部旋转。层级、镜像缩放、拾取和相机都使用同一份场景变换。 [四元数示例](../examples/puzzle3d/quaternion_scene.xr)

`Quaternion3D.look-rotation(forward: vector3d, up?: vector3d)` 将局部 −Z 指向指定方向，并让 +Y 对齐向上向量在垂直平面上的投影。`Quaternion3D.look-at(from: point3d, target: point3d, up?: vector3d)` 从两个位置确定前向。方向、位置和向上向量应使用同一坐标空间。省略向上向量或传入零向量时使用 +Y。方向为零、位置重合或前向包含非有限数时返回单位旋转。前向与向上向量平行时，选择与前向最不平行的坐标轴确定正交基。

`Quaternion3D.track(keys: [record]) -> rotationtrack3d` 将具有 `time: float` 和 `orientation: quaternion3d` 的记录模型准备成不可变轨道。时间以秒计，必须有限、非负、严格递增。轨道提供 `valid`、`count` 和 `duration`，时长是最后一帧的时间。空列表、有重复时间或逆序的列表返回无效轨道。共享模型修改后，后续读取会准备新快照，之前取得的轨道仍保持原有关键帧。

`Quaternion3D.sample(track, time)` 沿相邻关键帧的最短旋转弧插值，时间超出范围时停在对应端点。无效轨道或 NaN 时间返回单位旋转。可用 `FrameAnimation.triggered` 提供每帧的累计秒数，把采样结果作为节点、相机和实例的 `orientation`，空间查询会使用同一姿态。Rust 和 Python 可以构造轨道并调用 `sample(time)`。 [轨道播放示例](../examples/puzzle3d/quaternion_scene.xr)

编译器会特化直接写在 `track([...])` 里的固定时间轴。字面量姿态可随轨道一起编入程序，动态姿态按原顺序求值后直接生成轨道。来自可变记录模型的轨道按模型版本更新。播放示例的相机使用静态关键帧，模型和实例的姿态由 `target` 属性驱动。

#### 从业务模型构造实例表

`Scene3D.instance-table(rows: [record]) -> instancetable3d` 将结构体列表转换成实例表。可在多个场景模型行的 `instance-table` 上绑定同一个表，也可用 `instance-start-index` 和 `instance-count-override` 选择连续的行。

每行可声明 `position: point3d`、`scale: vector3d`、`rotation: vector3d`、`color: color` 和 `data-x` 到 `data-w` 四个 `float` 字段。缺省位置、角度和数据为零，缩放各轴为 1，颜色为白色。`rotation` 使用角度，X 为 pitch，Y 为 yaw，Z 为 roll，应用顺序与场景节点一致。缩放的绝对值范围是 0.0001 到 200，位置各轴范围是 −200 到 200。单个表最多 4096 行。

表是不可变快照。编辑源模型后，依赖它的绑定会重新读取表，同一模型版本的多个绑定可以共享准备好的数据。有效空表的 `loaded` 为 true，`count` 为 0。行含非有限数值或不可逆缩放时，结果为未加载的表。实例编号沿用源列表顺序。 [数据表和文件表对照示例](../examples/puzzle3d/file_instances.xr)

`Scene3D.table-instance(table: instancetable3d, index: int) -> instance3d` 直接读取表里的零基行。结果的 `origin` 和 `axis-x/y/z` 使用表的局部坐标，包含负缩放和剪切，颜色和 `data-x` 到 `data-w` 来自该行。原始行用 `instance-index` 标识，`row-index` 和 `mesh-node-index` 为 `-1`。未加载、空表或越界索引返回 `valid: false`。该函数可在构造场景前使用，场景的实例区间设置只控制实际放置。Rust 和 Python 提供 `InstanceTable3D.instance(index)`。 [查询原始行示例](../examples/puzzle3d/file_instances.xr)

#### 将实例表绑定到普通列表

`instancetable3d` 可直接作为 `for` 循环和 `ListView` 的只读模型。虚拟列表按需读取可见的 `instance3d` 行，同一份表可以同时为 3D 模型提供放置数据。普通回调循环及 `Model.count`、`Model.is-empty`、`Model.at` 也接受实例表。`Model.at` 越界时返回调用方给出的备用实例。实例表以切片共享原表，行内的 `instance-index` 沿用源编号。

行的 `origin`、`color` 和 `data-x/y/z/w` 提供位置、颜色及自定义值。可用 `decomposable` 检查仿射基能否分解为旋转与有符号缩放。能分解时，`orientation` 和 `scale` 返回这两项。含剪切的实例仍可用 `axis-x/y/z` 读取完整仿射基。该情况下 `orientation` 返回单位旋转，`scale` 返回零。运行 `bazel run //examples/puzzle3d:play_instance_repeater -- --model` 可对照列表行和 GPU 实例。 [2D 列表与 3D 实例示例](../examples/puzzle3d/instance_model.xr)

#### 从文件加载实例表

`@instance-table-url("models/table.xml")` 返回可共享的 `instancetable3d`。把它绑定到模型记录的 `instance-table`，多个模型即可引用同一份表。该值提供 `loaded: bool` 和 `count: int`，Python 也可通过 `InstanceTable3D` 读取。表优先于种子生成设置，加载成功的空表生成零个实例。模型行可用 `instance-start-index: int` 选择零基起始行，默认 0，负值按 0 处理。`instance-count-override: int` 从起始行限制数量，省略或传入负数时用到表尾。起点超出表尾或数量为 0 时没有选中的实例。

如果实例数据已驻留在 GPU，在驻留范围内移动起点或改变数量时可以直接绘制原缓冲里的相应区间。共享表的各个模型可分别引用自己的区间。拾取、网格碰撞和着色器保留源表编号。超出驻留范围或修改实例内容时，渲染器按需要上传数据。

在模型记录上设 `instance-has-transparency: true`，可让文件表、记录列表、种子实例和 glTF GPU 实例使用颜色的 alpha。默认是 `false`。开启后，不透明材质用实例 alpha 混合，遮罩材质先按自身的裁剪阈值判断覆盖，再用实例 alpha 混合。已声明 `alpha-mode: "blend"` 的材质继续把材质和实例的 alpha 相乘。透明实例可参与默认排序或视口的加权顺序无关透明。透明度为零的混合实例会被精确拾取跳过。 [实例透明示例](../examples/puzzle3d/instance_transparency.xr)

`instance-depth-sorting: bool` 控制常规透明混合中的表内画序。默认 `false` 按实例表行号绘制，`true` 按当前相机的深度从远到近绘制。深度相同时按表行号决定顺序。每张表作为一个单元参与场景排序，用模型原点和 `depth-bias` 决定它与其他透明模型的前后关系。glTF 内部的 GPU 实例组各自使用所属节点的原点。加权透明直接按片元合成。依次绘制且使用相同材质和实例缓冲区间的行可以合批，改变画序时沿用原实例编号。

`instance-shadow-bounds-min: vector3d` 和 `instance-shadow-bounds-max: vector3d` 可为整个实例组指定阴影拟合包围盒。两端需要同时存在、数值有限且每个轴的下界小于上界。引擎用表所在坐标空间解释这对值。有 `instance-root` 时使用它的局部空间，否则使用模型的局部空间。范围应包含所有实例在动画、形变和着色器位移后的几何。缺省或无效范围会回到逐实例拟合。

带共享范围的实例组向每次阴影拟合贡献一个包围盒。方向光、级联阴影、点光源和聚光灯都使用该范围拟合投影。点光源各面与级联的投影物体筛选继续使用实际实例范围，视口外的物体仍可以投影。着色、拾取和碰撞继续读取实际实例。Rust 的 `Renderer::scene_draw_stats().shadow_fit_bounds` 记录新拟合使用的场景包围盒数，阴影缓存命中时沿用已有投影。 [实例阴影示例](../examples/puzzle3d/instance_shadow_bounds.xr)

导入支持 Qt Quick 3D 的 UTF-8 XML `InstanceTable` 和小端 QtIR 1.0 `.bin`。XML 行可指定位置、缩放、欧拉角或四元数、SVG 颜色和四个自定义值。文件行的 `custom` 用于该实例的材质输入。文件需要有限的数值和可逆变换。负缩放会镜像相应的轴，也可直接写在模型记录的 `scale-x`、`scale-y`、`scale-z` 上。正向和镜像实例共享网格，渲染批次按朝向选择正面，拾取和碰撞使用相同的世界变换。文件路径相对于声明它的 `.xr`，并由 `xr_ui_library(assets = [...])` 声明。AOT 嵌入解码后的表，解释器读取同一资源。 [XML 和二进制对照示例](../examples/puzzle3d/file_instances.xr)

#### 实例的共享坐标原点

设置 `instance-root: string` 可以引用同一模型列表中的一个具名节点作为实例坐标原点。可以写在原型上让各实例继承，也可以写在某一个实例行上指定自己的根。声明式实例先应用原型相对根节点的变换，再应用实例行的变换，最后将结果放入世界空间。实例行省略 `parent` 时会挂到实例根下，随根节点一起移动。显式填写 `parent` 时，该父节点提供实例行的坐标系。场景挂点查询返回实例行的坐标系，原型相对根的偏移随各实例独立旋转。

直接引用 glTF 的模型行用该根重新解释资产实例表中的变换。若根的世界变换是 `G`、实例表中的变换是 `I`，模型和网格相对根的变换是 `L`，则绘制变换为 `G × I × L`。选择的 LOD、拾取和网格碰撞沿用这套变换，普通节点以及导入的相机和灯光继续使用场景节点的变换。通过 `instance-of` 引用 glTF 原型时，共享根作用于声明式实例，原型内部的排列随整个实例一起变换。根隐藏、名称不唯一、引用缺失或形成挂载循环时，受影响的实例不参与绘制与拾取。VS Code 可从同一个记录列表补全可用的根名称。 [共享坐标示例](../examples/puzzle3d/instance_root.xr)

#### 按相机距离显示实例

模型记录可以设置 `instancing-lod-min: float` 和 `instancing-lod-max: float`。距离从相机眼点到每个实例的世界坐标原点计算，单位与场景一致。区间包含下界，排除上界，下界默认 0，负数上界表示无上限。把两组实例的上界和下界设为同一个值，可以在边界只绘制其中一组。导入 glTF 实例表时，各实例用各自经过父级和动画变换的原点计算距离。

距离范围和屏幕尺寸的网格 LOD 可同时使用。每个视口独立筛选，并将同一组实例用于颜色、阴影、视口拾取和框选。具名场景捕获使用捕获相机，反射 cubemap 使用探针位置。世界空间射线查询和物理碰撞仍使用完整场景。筛选保留行号和原始 GPU 实例缓冲，可通过 `Renderer::scene_draw_stats().distance_filtered_instances` 查看累计排除数。 [实例表示例](../examples/puzzle3d/instance_table.xr)

用 `instancing-lod-factor: float` 固定一行使用的网格级别，同一行展开的 glTF 实例共用这个级别。因子 0 选择主网格，1 选择最低细节级别。中间值乘以替代级别数并取最近的整数，从主网格逐级选向最粗网格。替代网格沿用 `lod-max-size` 从大到小的顺序。省略字段或设为负数时按投影尺寸选择，超过 1 按 1 处理。视口或模型的 LOD bias 为 0 时都使用主网格。

在 `SceneView3D` 上设置 `lod-fade-width: 60px;`，可在自动选择细节级别时平滑切换。宽度是围绕投影尺寸阈值的逻辑像素总宽度，默认 0。相邻阈值靠近时会缩窄过渡带，固定细节级别沿用直接选择。过渡中的两个网格交替覆盖像素，重叠区域保留完整覆盖。颜色、深度、阴影和运动向量通道沿用相同的覆盖规则。拾取和碰撞沿用各自的网格选择规则。 [LOD 平滑过渡示例](../examples/puzzle3d/lod_fade.xr)

手写替代网格和 `auto-lod` 生成的网格都可以用同一因子控制。场景只有固定级别时，各视口共享选出的几何。距离范围仍逐实例判断，视口拾取跟随选中的网格。 [可调因子示例](../examples/puzzle3d/lod.xr)

#### glTF GPU 实例化

直接导入带有 `EXT_mesh_gpu_instancing` 的 glTF 时，`instance-start-index` 和 `instance-count-override` 分别切片每个内部实例组。原有网格节点索引和实例索引会保留，普通节点继续参与场景。另行绑定 `instance-table` 或种子序列时，区间作用于外层实例表，资产内部的实例排列沿用原数据。 [glTF 实例区间示例](../examples/puzzle3d/gpu_instancing.xr)

带有 `EXT_mesh_gpu_instancing` 的 glTF 或 GLB 可以用同一个 `@mesh-url` 引入一组物体。节点上的 `TRANSLATION`、`ROTATION` 和 `SCALE` 属性分别提供每个实例的平移、四元数旋转和缩放，省略时使用单位变换。节点的动画或父级变换会作用于整组。该节点的子节点仍沿普通层级绘制一次。

实例共用网格和材质，在视锥内按可见批次提交。拾取和碰撞使用每个实例的变换。`hit3d.row-index` 指向所属的 `.xr` 模型记录，`mesh-node-index` 是 glTF 源节点索引，`instance-index` 是实例表中的零基索引。缺少对应身份或未命中时，相应字段为 `-1`。可以为整组绑定 `material-variant`，各实例共用选中的材质。资产的自定义实例属性以 `_` 开头，XRack 校验它们的访问器和数量。当前实例数据最多准备 4096 个模型位置。VS Code 悬停 `@mesh-url` 可查看实例组的源节点及实例数。 [GPU 实例化示例](../examples/puzzle3d/gpu_instancing.xr)

XRack 识别两个常用的自定义实例通道。`_COLOR_0` 和别名 `_COLOR` 接受线性 RGB 或 RGBA，可用浮点或归一化无符号整数存储。颜色在线性空间与模型行的 `color` 相乘，再量化为场景使用的 8 位 sRGB tint，alpha 沿用材质的覆盖规则。两个颜色名同时出现时使用 `_COLOR_0`。

`_INSTANCE_DATA` 接受四通道浮点或归一化整数，按实例索引送入 WGSL 的 `input.instance_data`。同一行显式绑定的 `instance-data` 覆盖该行所有导入实例的数据，四个零也是有效覆盖。资源随 AOT 嵌入，在解释器中从同一 glTF 读取。VS Code 悬停资源引用会列出这两个通道。 [导入与覆盖示例](../examples/puzzle3d/gltf_instance_data.xr)

#### glTF 材质变体

带有 `KHR_materials_variants` 的模型可以在记录中声明 `material-variant: string`。例如，`mesh: @mesh-url("models/car.glb"), material-variant <- root.finish` 可以根据应用状态切换整车涂装。选择值可以是唯一的变体名称或零基索引，例如 `"#0"`。留空、名称有歧义或找不到选择值时，沿用原始材质。变体中没有映射的图元也沿用各自的原始材质。

XRack 先应用 glTF 变体，再应用 `material` 和 `material-slots`。槽位名称或索引指向变体选中的 glTF 材质。每个变体使用自己的贴图、UV 和透明规则。着色和拾取共用该规则。布局兼容的材质变体会共用 GPU 顶点缓冲，使用不同 UV 或切线的变体则保留各自的顶点数据。将 `@mesh-url` 写在同一条记录时，VS Code 可以补全变体名称和索引。 [材质变体示例](../examples/puzzle3d/material_variants.xr)

#### 逐槽材质覆盖

给模型记录声明 `material-slots: Palette` 后，可以单独覆盖各个材质槽。调色板记录里的每个字段都是一个材质记录，可包含底色、粗糙度、贴图和透明模式等字段。

```xr
struct Finish {
    slot: string,
    base-color: color,
}
struct Palette {
    body: Finish,
    slot-0: Finish,
}
```

例如，`Palette { body: Finish { slot: "Body finish", base-color: #b27453 }, slot-0: Finish { slot: "", base-color: #8bb5cc } }` 会分别修改名为 `Body finish` 的槽和原文件的第 0 个材质槽。

| 选择方式 | 含义 |
| --- | --- |
| `slot: "Body finish"` | 按 glTF 原始材质名称精确匹配，同名槽都会应用。 |
| `slot: "#2"` | 按 glTF 的 `materials` 数组中的零基索引匹配。 |
| `slot: "#default"` | 选择源文件中未显式指定材质的图元。 |
| 省略或留空 `slot` | 使用调色板字段名。 `slot-2` 等价于 `"#2"`，`default-slot` 等价于 `"#default"`，其他名称按原名匹配。 |

若名称本身以 `#` 或 `name:` 开头，可加前缀 `name:` 按原名查找。内置图元的槽位见上表。每个覆盖记录可以通过 `enabled: false` 暂停。整体 `material` 先应用，随后按调色板字段名排序叠加匹配的覆盖，后应用的值覆盖前值。每个材质记录只覆盖它声明的因子和贴图。

原始槽身份随资源进入 AOT，并随自动 LOD 和光照 UV 预处理保留。材质变化继续复用几何缓冲。透明裁切会同步影响该槽的绘制、拾取和阴影。将 `@mesh-url` 写在同一个模型记录里时，VS Code 可以补全槽名称和索引。 [逐槽材质示例](../examples/puzzle3d/material_slots.xr)

#### 材质混合模式

模型记录的 `opacity: float` 默认 1，限制在 0 到 1。组节点即使没有网格，也能用这个字段控制后代。沿 `parent` 链逐级相乘，再与每个实例的颜色透明度合成。父节点为 0.5、子节点为 0.5 时，子网格使用 0.25 的透明度。实例表和导入网格内的实例也沿用这个规则。

有效透明度介于 0 和 1 时，表面进入透明绘制。Alpha 裁切仍用原材质阈值，裁切留下的像素再应用节点透明度。深度和阴影沿用材质的 `depth-draw-mode`。透明度为 0 时，后代网格从绘制和拾取中剔除。物理查询继续使用场景的碰撞形状，视点和灯光继续使用解析后的场景位姿。连续修改透明度可复用网格与贴图。 [父子层级与实例淡出示例](../examples/puzzle3d/node_opacity.xr)

材质记录及 `material-slots` 的槽位记录也可设置 `opacity: float`，范围为 0 到 1，默认 1。材质不透明度乘以节点不透明度。使用 `"mask"` 时，先照常比较底色和贴图 alpha，留下的像素再按材质不透明度混合。默认深度策略下，淡出的槽位退出不透明深度通道和实时投影。设为 0 时，这个槽位退出绘制、投影和拾取，网格仍可用于碰撞。 [逐槽淡出示例](../examples/puzzle3d/material_slots.xr)

材质记录可显式选择 `alpha-mode: "default"`。仅改变底色或底色贴图的 alpha 时，材质继续走不透明通道。材质或节点淡出、透明度贴图和滤色或叠底启用混合后，底色、贴图和顶点 alpha 参与实际合成。此时零覆盖率的片元可以点到后方。导入资源在没有覆盖字段时沿用资源指定的模式。 [深度和混合示例](../examples/puzzle3d/material_depth.xr)

材质记录可声明 `blend-mode: string`。默认的 `"source-over"` 按源 alpha 合成，`"screen"` 使用滤色提亮，`"multiply"` 使用正片叠底压暗。运算在线性颜色空间进行。滤色与叠底的源 RGB 限制在 0 到 1。

`alpha-mode` 独立决定覆盖率。可用 `"blend"` 保留材质和贴图的半透明，`"mask"` 保留通过阈值的片元，二者的拾取规则与绘制一致。使用滤色或叠底的网格参与透明排序和深度测试。当它们在视锥内时，同一视口的透明网格按深度合成，模型粒子仍可使用加权透明。编译器将修改混合方式标记为绘制更新，GPU 网格与实例数据可继续复用。 [材质混合示例](../examples/puzzle3d/material_blend.xr)

金属度与粗糙度工作流中的 `specular-tint: float` 范围为 0 到 1，默认 0。它用材质的线性底色给介电镜面反射着色，并与显式的 `specular-color` 相乘。金属部分继续使用自己的反射颜色。

`emissive-factor: vector3d` 直接提供线性 RGB 发光值，可以表达高于 1 的通道强度。它与 `emissive-strength` 和发光贴图相乘，并供实时着色和光照烘焙采用。同一个记录内，线性向量优先于 `emissive-color`。后续材质槽可以用任一字段替换发光颜色。 [材质调试示例](../examples/puzzle3d/material_debug.xr)

#### 材质面剔除

材质记录可以声明 `cull-mode: string`。`"back"` 剔除背面，`"front"` 剔除正面，`"none"` 保留双面。颜色、深度、阴影、运动向量、射线拾取和框选使用同一规则。背面命中返回朝向射线的法线。

省略该字段时，内置图元使用其默认模式，导入资产使用 glTF 的 `doubleSided` 和体积材质规则。模型槽位上的剔除设置按材质覆盖顺序生效。glTF 镜像变换保留网格的正面朝向。切换剔除模式属于绘制更新，可复用 GPU 网格。 [正反面示例](../examples/puzzle3d/material_cull.xr)

#### 材质深度写入

材质记录可声明 `depth-draw-mode: string`。四种模式都保留深度测试。

| 值 | 行为 |
| --- | --- |
| `"opaque-only"` | 默认值。不透明和裁切材质在颜色通道写深度。 |
| `"always"` | 在颜色通道为通过覆盖率和深度测试的片元写深度，包括半透明片元。可见的半透明材质使用深度排序。 |
| `"never"` | 颜色通道只做深度测试，该材质在阴影和环境遮蔽深度通道中跳过。 |
| `"opaque-prepass"` | 先用深度通道记录完全不透明的片元，再绘制颜色。裁切材质沿用其阈值。可用于有孔洞的半透明贴图及阴影，并支持 MSAA 和加权透明。 |

透射材质在抓取不透明背景之后执行自己的深度预通道。预通道只在有可见材质请求时提交。切换深度模式属于绘制更新，拾取继续依照几何、alpha 覆盖率和 `pickable`。 [深度写入示例](../examples/puzzle3d/material_depth.xr)

#### 材质贴图

`@texture-url("models/tile.png")` 生成 3D 贴图资源键。支持 PNG、JPEG 和静态 WebP，路径相对声明所在的 `.xr` 文件。Bazel 用 `xr_ui_library(assets = [...])` 声明资源。AOT 会嵌入预处理的像素和 mip 层，解释器也在加载场景资源时完成同样的处理。底色、发光和高光颜色作为 sRGB 采样，其余贴图作为线性数据采样。

也可以用六张独立图片组成同一张立方体贴图。`@texture-url("sky_%p.png")` 将 `%p` 依次替换为 `posx`、`negx`、`posy`、`negy`、`posz`、`negz`。文件名不规则时，可以用 `@texture-url("right.png;left.png;top.png;bottom.png;front.png;back.png")` 按相同面序列出六个路径。六面必须是等尺寸正方形，图像行从上到下。支持 PNG、JPEG、静态 WebP 和 Radiance HDR。普通图像的 RGB 转为线性光，HDR 保留原始线性值。六张图片默认只提供基础层。可写 `@texture-url("sky_%p.png", generate-mipmaps)` 在线性光下生成完整 mip 链。过滤会合并相邻面边缘和角上的采样，透明区域按 alpha 加权。这个选项也可用于仅有基础层的 KTX／KTX2 立方体，文件已有 mip 时保留原样。生成的是常规缩小采样层，物理粗糙度预过滤仍可通过文件自带的 mip 提供。

路径以其声明的 `.xr` 文件为基准。在 Bazel 的 `assets` 中分别声明六个文件。同组六面的两种写法共用一张纹理。VS Code 会补全完整的 `%p` 文件组，显式列表可逐面跳转，`%p` 跳到正 X 面。 [六面反射示例](../examples/puzzle3d/reflection_cubemap.xr)

二维 KTX 和 KTX2 可作为普通材质贴图。8 位 RGB/RGBA 色彩图按 `KTXorientation` 转成左上角原点，并保留文件自带的 mip 层。KTX2 支持 Zstandard 和 ZLIB 封装，二维贴图和立方体贴图都按各 mip 独立解包。文件声明生成 mip 时沿用普通纹理的按需过滤。缩小时可用 `mip-filter: "nearest"` 或 `"linear"` 采样已有层级。

二维 KTX 和 KTX2 支持 BC1、BC2、BC3、BC4、BC5、BC7 的非有符号 LDR 格式，以及 ETC2 RGB/RGB-A1/RGBA8 和 ASTC LDR。KTX1 的 ETC1 RGB 也可通过 ETC2 路径读取。朝向为 `rd` 且设备支持格式时直接上传符合块对齐要求的压缩数据。需要校正朝向时，将各级解码后规范化成 RGBA8，CPU 拾取和 GPU 着色读取相同方向。 [压缩贴图示例](../examples/puzzle3d/block_textures.xr) · [KTX2 规范](https://registry.khronos.org/KTX/specs/2.0/ktxspec.v2.html)

运行 `bazel run //examples/puzzle3d:play_cube_environment -- --texture-2d` 可对照 PNG、KTX 和 KTX2 的方向，切换 BC3，并缩小模型查看文件中预先制作的紫色 mip。VS Code 悬停资源路径时显示尺寸、二维贴图或立方体类型、mip 层数以及压缩方式。 [二维 KTX 示例](../examples/puzzle3d/ktx_orientation.xr)

运行 `bazel run //examples/puzzle3d:play_cube_environment -- --compression` 可对照 KTX1 BC3、Zstandard 封装的 KTX2 BC3 和 KTX2 RGBA8。Zstandard 在导入时展开包裹层；标准朝向的 BC3 仍可将原有 GPU 块上传。 [压缩封装示例](../examples/puzzle3d/ktx_compression.xr)

`@texture-url` 也可以直接引用 Basis KTX2。AOT 嵌入原始资源，解释器直接读取同一格式。首次绘制时按设备能力转码成 ASTC、BC7 或 ETC2，后续绘制复用 GPU 贴图。UASTC 数据贴图在缺少 ASTC 和 BC7 时用 RGBA 保留精度。独立 Basis 贴图可按元数据校正朝向；glTF 的 `KHR_texture_basisu` 使用规范规定的 `rd` 朝向。CPU 侧只有在需要透明度采样、烘焙或 GPU 回退时才解码像素。 [Basis 贴图示例](../examples/puzzle3d/basis_textures.xr)

在材质记录中可以声明下面任意一种贴图字段。每个字段可以直接接收 `string` 资源键，也可以使用具备 `source: string` 的自定义记录。省略字段时继承 glTF 上的贴图。空资源键清除该贴图。

| 材质字段 | 通道 |
| --- | --- |
| `base-color-map` | RGB 与底色相乘，alpha 参与透明裁切及混合。 |
| `opacity-map` | 单通道控制各像素的不透明度。通过 `opacity-channel` 选择 `r`、`g`、`b`、`a`，默认 `a`。 |
| `height-map` | 视差遮蔽使用的线性高度贴图，默认读取 R 通道。 |
| `metallic-roughness-map` | B 调节金属度，G 调节粗糙度。 |
| `metalness-map` | 独立金属度贴图，默认读取 B 通道。 |
| `roughness-map` | 独立粗糙度贴图，默认读取 G 通道。 |
| `emissive-map`、`occlusion-map` | 分别使用 RGB 发光和 R 环境遮蔽。 |
| `normal-map`、`clearcoat-normal-map` | RGB 切线空间法线，可分别设置 `normal-strength` 和 `clearcoat-normal-strength`。 |
| `clearcoat-map`、`clearcoat-roughness-map`、`transmission-map` | 分别使用 R 清漆强度、G 清漆粗糙度和 R 透射强度。 |
| `specular-map`、`specular-color-map` | 分别用线性 A 通道调节高光强度、用 sRGB 颜色调节介电高光颜色。 |
| `specular-reflection-map` | 材质自己的镜面反射全景，按世界空间的反射方向采样。 |
| `thickness-map` | 用线性 G 通道调节体积厚度。 |
| `anisotropy-map` | 线性 RG 表示拉丝方向，B 表示强度。 |

材质也可以为每个用途选取通道。字段类型为 `string`，`"r"`、`"g"`、`"b"`、`"a"` 分别选择 RGBA 通道，可让同一张贴图为多个材质参数提供数据。省略字段时沿用导入资产或默认通道。

| 通道字段 | 默认通道 |
| --- | --- |
| `base-color-channel`、`emissive-channel`、`specular-color-channel` | `"rgb"` |
| `metalness-channel`、`roughness-channel`、`occlusion-channel` | `"b"`、`"g"`、`"r"` |
| `specular-channel`、`transmission-channel`、`thickness-channel` | `"a"`、`"r"`、`"g"` |
| `clearcoat-channel`、`clearcoat-roughness-channel` | `"r"`、`"g"` |

颜色用途选单通道时，采样值复制到 RGB 三个分量。底色选单通道时，贴图的覆盖率按 1 处理，材质底色及顶点的 alpha 仍参与透明规则。深度、阴影和拾取遵循相同的覆盖率。高光和厚度的通道设置可用于声明式贴图和导入的 glTF 贴图。单独切换通道可复用已上传的图像、采样器和网格。 [材质通道示例](../examples/puzzle3d/material_channels.xr)

```xr
struct Sampler {
    source: string,
    wrap-u: string,
    wrap-v: string,
    uv-scale-u: float,
    uv-scale-v: float,
}
```

例如，声明 `base-color-map: Sampler` 后可以绑定 `Sampler { source: @texture-url("models/tile.png"), wrap-u: "repeat", wrap-v: "repeat", uv-scale-u: 2, uv-scale-v: 2 }`。

独立的 `metalness-map` 和 `roughness-map` 在金属度与粗糙度工作流中分别覆盖合图里的对应通道。每张贴图可使用纹理键、`texturedata2d` 或采样器记录，并独立设置 UV 集、变换、寻址和过滤。采样值乘以对应的材质系数，通道由 `metalness-channel` 和 `roughness-channel` 选择。清空一张独立贴图后，该通道回到合图或材质系数。 [材质通道示例](../examples/puzzle3d/material_debug.xr)

`specular-reflection-map` 使用经纬全景，可接收贴图键、`texturedata2d` 或采样器记录。旋转及偏移作用在反射采样坐标上。镜面与清漆按各自粗糙度选择 mip 层，场景的漫反射环境光继续生效。若提供 `specular-reflection-item`，它从匹配 `texture-source` 的实时 2D 元素取图。没有可用的实时来源时，依次使用材质的全景贴图和场景反射。 [材质调试示例](../examples/puzzle3d/material_debug.xr)

`opacity-map` 同样接受纹理键、`texturedata2d` 或采样器记录。通道以线性数据读取。`invert-opacity-map-value: bool` 默认 `false`，启用时在过滤后取 `1 - v`。最终采样值乘以材质的 `opacity` 和节点不透明度。切换该字段会复用原贴图缓冲。零值像素透出后方并跳过射线拾取。`alpha-mode: "mask"` 仍先按底色 alpha 计算裁切阈值。贴图启用后材质参与透明合成，默认深度策略下退出实时投影。需要局部写深度时，`"always"` 写入可见像素，`"opaque-prepass"` 只写入完全不透明的像素。 [贴图示例](../examples/puzzle3d/authored_texture.xr)

`height-map` 接受贴图键、`texturedata2d` 或采样器记录。用 `height-channel` 选择 `r`、`g`、`b` 或 `a`。`height-amount: float` 默认 0，取值范围 0 到 1。`min-height-map-samples: int` 和 `max-height-map-samples: int` 默认 8 和 32，运行时限制在 1 到 64。正视时用较少的采样，掠视时用较多的采样。同一 UV 集的材质着色贴图沿观察射线偏移，轮廓、拾取和透明裁切继续使用几何覆盖率。 [高度贴图示例](../examples/puzzle3d/authored_texture.xr)

**程序生成贴图**

`TextureData2D.rgba8(width, height, pixels)` 从 `[int]` 生成不可变的 `texturedata2d`。每个像素依次提供 R、G、B 和直通 alpha，行从上到下排列。宽高为正整数且总像素数最多为 16,777,216，列表必须恰好有 `width * height * 4` 项，每项为 0–255。无效输入返回 `valid: false`，宽高均为 0。

```xr
struct PixelSampler { data: texturedata2d, min-filter: string, mag-filter: string }

property <texturedata2d> palette: TextureData2D.rgba8(2, 1, [240, 30, 60, 255, 0, 180, 245, 255]);
```

材质贴图字段可直接使用该值，也可以把它填入采样器记录的 `data`，继续设置 UV 和过滤。采样器同时声明 `source` 时，无效数据回退到文件贴图。可编程材质的 `shader-textures`、捕获的 `augment-textures` 和后处理的 `buffers` 也可使用 `data: texturedata2d`。它们沿用二维采样和 `color-space`。同时存在时优先读取 `capture`，其次是有效的 `data`，再读取 `texture` 和其他来源。

常量像素由 MLIR 折叠成紧凑字节。绑定数组模型时，修改像素会产生新快照，原快照继续保留原值。同一快照在材质和后处理中共享上传。Rust 宿主可用 `TextureData2D::from_rgba8` 创建，Python 可用 `TextureData2D.rgba8(width, height, bytes)` 创建。 [程序生成贴图示例](../examples/puzzle3d/procedural_texture.xr)

**程序生成的体积贴图**

`TextureData3D.rgba8(width, height, depth, voxels)` 生成 `texturedata3d`。每个体素含 RGBA 四个 0–255 的整数，X 变化最快，Z 变化最慢。各轴长 1–256，数据上限 16 MiB。无效输入的 `valid` 为 false，宽、高、深均为 0。直接传入字面量会在 MLIR 中折叠为紧凑字节。可编辑列表随模型版本生成新快照。

材质和天空的 `shader-textures` 以及后处理的 `buffers` 都可接收 `data: texturedata3d`。用 `material_volume(index, uvw)`、`scene_buffer_volume(index, uvw)` 或 `sky_volume(index, uvw)` 读取基础层。三个接口都有尾部接收浮点层级的 `_lod(index, uvw, lod)` 版本。材质和后处理的 `_size(index)` 返回三个轴的尺寸。索引从 0 开始。

`wrap-u`、`wrap-v`、`wrap-w` 独立控制三个归一化坐标轴，默认为 `"clamp"`，也可设为 `"repeat"` 或 `"mirror"`。采样可用 `filter` 统一选择线性或最近点过滤，也可分别设置 `min-filter` 和 `mag-filter`。颜色默认按 sRGB 解码，体素数据可以用 `color-space: "linear"`。

`mip-filter` 缺省时只上传基础层。显式设置 `"nearest"` 或 `"linear"` 时，为所选颜色空间生成并上传体积 mip 链。`"none"` 始终使用基础层。各级按三个轴的覆盖面积过滤，奇数尺寸也包含最后一片体素。sRGB 的 RGB 在线性光下平均，alpha 与线性体素按原数值平均。

共享同一快照和颜色空间的材质、后处理和天空复用纹理及 mip 层。需要的 mip 链上传后，改层级、过滤或寻址只改变采样设置。同一快照可以分别缓存线性和 sRGB 的 mip 链。每个体积占一个纹理槽。Rust 宿主可用 `TextureData3D::from_rgba8` 创建，Python 可用 `TextureData3D.rgba8(width, height, depth, bytes)` 创建。运行示例后可以切换 W 轴寻址、mip 层级以及天空采样。 [体积贴图示例](../examples/puzzle3d/volume_texture.xr)

要把 2D 界面用作底色贴图，在同一窗口的可见 `Rectangle` 上写 `texture-source: "dashboard";`，再在场景材质记录中声明 `base-item: string`，并填入同一个名字。矩形的背景和子项会一起画进 GPU 纹理。多个材质可共享同一源。用 `unlit: true` 可保留面板配色，也可以交由 PBR 材质照明。底色使用 UV0；`alpha-mode: "blend"` 会合成源的透明区域。

`base-item` 也可用采样记录。把 `source: string` 填成窗口中的 `texture-source` 名称，即可使用与文件贴图相同的 UV 缩放、中心、旋转、偏移、翻转和过滤字段。实时来源默认按边缘延伸，两轴可单独用 `wrap-u: string` 和 `wrap-v: string` 改为重复或镜像平铺。编辑器在 `base-item` 的记录字面量内补全同一组件的来源名称。备用 `base-color-map` 使用自己的采样记录。

镜头移动时复用已有贴图。源内容变化时优先重画到已有纹理，源尺寸变化或逐面捕获正在保留该纹理时会分配新纹理。每窗最多保留 8 个实时贴图源，单张纹理边长上限为 2048 个设备像素，实时版本的总预算为 16 MiB。隐藏、缺失或重名时使用材质原有底色贴图或底色。源子树要由 2D 内容组成。编辑器可补全当前组件里声明的名称。 [实时 2D 材质贴图示例](../examples/puzzle3d/item_texture.xr)

在来源矩形上设置 `texture-mipmaps: true;` 可为远景或斜视角启用 mip 过滤，默认关闭。GPU 在线性光中对预乘 alpha 的颜色做面积过滤，再按屏幕上的覆盖范围选级。源重新绘制时更新整条链，转相机和复用已缓存视口时沿用已有级别。普通贴图源优先使用显存预算，剩余空间用于可选的 mip 链。

不同材质可共享同一张实时纹理并各自选择过滤方式。启用来源的 `texture-mipmaps` 后，采样记录的 `mip-filter: "none"` 只读取基准层。变更 UV 或采样器时继续使用来源已生成的纹理和 mip 层。

只在 3D 面片上显示控件时，在来源矩形上设置 `texture-only: true;`。用正的 `width` 和 `height` 指定贴图的逻辑尺寸。矩形在独立坐标系中布局，退出父级排版、2D 绘制和窗口命中。仍可用 `visible: false;` 隐藏整个贴图源。启用输入的可见视口引用它时，原控件可接收焦点和键盘操作。多个面片共用的控件在无障碍树里保留同一个语义节点。

`SceneView3D` 也可用 `texture-source: "feed";` 发布相机画幅的最终颜色。另一视口可以用材质的 `base-item` 或着色器、效果输入的 `item` 引用它。默认输出格式下，窗口显示和 GPU 采样共用同一张离屏纹理。设置 `texture-only: true;` 可保留隐藏的生产视口，`texture-mipmaps: true;` 可生成缩小采样所需的 mip 层。视口输出包含后处理结果，窗口贴边的留白和外部 2D 合成效果仍由窗口绘制。

渲染器只准备被使用的来源，按依赖顺序处理多级引用。读取当前链路中尚未产生的来源时，按缺失纹理处理。已开始分帧采样的反射探针可保留原来的输出。 [多级视口纹理示例](../examples/puzzle3d/viewport_texture.xr)

普通 `Image` 可以写 `texture-input: "feed";`，显示同一窗口中的命名纹理。输入存在时优先显示它，缺失时沿用 `source`。图片使用自身的布局尺寸、`image-fit`、对齐、裁剪、平铺、采样和着色设置。普通显示直接合成生产者的颜色纹理，裁剪和着色在 GPU 上处理。图片放在另一个命名矩形内时，也会加入同一份依赖顺序。 [图片显示视口示例](../examples/puzzle3d/viewport_image.xr)

#### 跨视口发布捕获附件

给生产者 `SceneView3D` 设置 `texture-source: "surface-view"` 后，可用 `capture:surface-view/surface/depth` 引用 `scene-captures` 中 `surface` 的深度。`Image.texture-input`、其他视口的材质 `base-item` 和着色器及后处理的 `item` 均可使用这个名称。编辑器会依次补全同一组件内的生产视口、捕获名和附件。视口源名可包含 `/`，捕获名使用单个路径段。

支持 `color`、`depth`、`normal-roughness`、`base-color-metalness`、`emissive-occlusion` 和三个 `material-data` 附件。颜色和可过滤的材质附件直接共享捕获纹理。通用材质采样需要时，渲染器会在 GPU 上生成可过滤副本。后处理继续读取原始数据附件，可用 `scene_buffer_world_position` 通过生产相机的逆投影重建世界坐标。`Image` 将深度显示为灰度，将带符号的法向量映射到 RGB。

`color-attachments` 声明的名字也能用作最后一个路径段，例如 `capture:inspect/source/surface/mask`。普通图片用 `texture-input`，材质和后处理可用 `item` 或使用完整 `capture` 路径并写 `attachment: "mask"`。具名路径会跟随生产者的附件声明；同一个物理附件可以同时通过名字和 `material-data` 等槽位来读取。运行 `bazel run //examples/puzzle3d:play_capture_data_outputs -- --published` 可验证图片、其他视口及下游捕获的读取效果。 [具名发布示例](../examples/puzzle3d/capture_data_outputs.xr)

捕获记录的 `depth-stencil-attachment` 可声明可选的 `depth-name: string` 和 `stencil-name: string`，例如 `surface_depth` 与 `surface_stencil`。深度别名可供 `attachment` 采样和世界坐标重建，也可用于 `depth-source: "shape/surface_depth"`。模板别名用于 `stencil-source: "shape/surface_stencil"` 的硬件测试。跨视口时使用完整路径，如 `capture:depth/source/shape/surface_stencil`。编译器按类型验证记录，编辑器分别补全深度和模板。重名时优先使用颜色附件声明，深度和模板互相重名时优先使用深度。 [读写验证示例](../tests/published_capture.xr)

浏览多个附件时，渲染器将请求加入生产视口同一份捕获计划，继续使用已有的多附件合并与缓存。设置 `texture-only: true` 且只有附件被引用时，可以只执行捕获通道。跨视口读取遵循现有的依赖顺序和循环引用回退规则。视口内部可用原有的 `scene-color-capture`、`scene-depth-capture` 和效果 `capture` 输入消费自己的捕获。 [双后端示例](../tests/published_capture.xr)

用 `scene-color-capture` 和 `scene-depth-capture` 可把其他视口发布的附件载入主通道。`scene-captures` 记录中的 `color-source` 和 `depth-source` 接受同样的写法，因此下游捕获也可以继续发布合成结果。

```xr
SceneView3D {
    scene-color-capture: "capture:surface-view/surface/color";
    scene-depth-capture: "capture:surface-view/surface/depth";
}
```

颜色和深度字段分别接受对应附件，编辑器也按字段筛选候选。深度参与硬件测试前，生产相机和当前绘制通道的投影必须一致。只导入颜色时会用当前通道的本地深度。调度器先执行被引用的生产者，循环回边以缺失输入处理。仅供合成读取的附件直接使用捕获纹理。缓存视口根据所依赖纹理的分配与内容版本重绘。更新一个附件时，读取其他独立附件的视口可继续复用结果。命名捕获使用覆盖材质时，也按该材质所用的纹理判断是否需要重绘。 [跨视口合成用例](../tests/published_capture.xr)

#### 宿主 GPU 纹理

Rust 宿主可以用 `xrack::renderer::register_scene_texture("app/feed", provider)` 注册一个实现 `SceneTextureProvider` 的对象，在 UI 线程保留返回的句柄。`.xr` 使用 `native:app/feed` 引用该纹理，例如 `Image { texture-input: "native:app/feed"; }`，也可以填入材质的 `base-item`、`specular-reflection-item` 或着色器与效果的 `item` 输入。窗口内已有同名 `texture-source` 时优先解析窗口来源。

渲染器只准备当前可见内容及其依赖所需的纹理。`descriptor` 提供尺寸、颜色格式和是否需要 mip 层，`record` 用同一 GPU 设备和命令编码器写入提供的目标。支持 `Srgb8` 和 `Linear16Float`，采样时统一为线性预乘颜色。计算着色器可用 `Linear16Float` 并请求 `storage`。2D 合成需要的颜色转换和 mip 生成均在 GPU 上完成，输出可以由多个消费者共享。

内容或尺寸变化时，宿主调用句柄的 `invalidate()`，再请求窗口重绘。静止帧复用已有纹理。尺寸和格式相同的内容更新可复用原分配，被逐面反射捕获保留的版本会继续用原纹理，新的版本使用另一份分配。资源沿用实时纹理的来源数量和显存预算。释放句柄后，依赖该名称的内容在下一帧使用缺失纹理的回退行为。独立编辑器预览也可显示这份回退。 [GPU 生产和双后端回归示例](../tests/custom_render_test.rs)

`SceneView3D.texture-input: true;` 会把 3D 面片上的鼠标或触摸接到原 2D 控件，默认关闭。路由沿用视口的相机、画幅、内容层和 LOD。最近的可见三角面从底色 UV 找到控件，支持按钮点按、滑块拖动和 `TouchArea.pointer-event` 的局部坐标。可见遮挡物会挡住转发，即使它自己不可拾取。同一贴图有多份面片时，一次按压始终绑定最初的面片。移动到另一份或移出面片会取消这次点击。控件的焦点、悬停和按压样式也进入贴图。

当交互贴图与 `Item2D` 重叠时，视口比较同一条射线上的命中距离。前方的半透明交互贴图可接收输入，前方的 `Item2D` 会挡住对后方贴图的点击及 `hit-item`、`ray-hit-item` 查询。若按压期间深度顺序改变，释放事件沿用开始时的表面身份。 [3D 输入深度示例](../examples/puzzle3d/viewport_ui_depth.xr)

交互贴图会按源模型行和装载实例跟踪表面。用 `Model.move` 重排实例表，或在合成场景前插入其他场景行时，按压可继续跟随原表面。删除实例再往同一位置插入记录会产生新的表面身份，旧按压随之取消。`hit-item` 仍返回当前快照中的行号和实例索引。

控制器可用 `view.set-hit-touchpoint(hit: hit3d, id: int, pressed: bool)` 传入同一视口中 `item-input` 为 `true` 的命中，包括多命中查询返回的条目。触点会跟踪准确的面片实例和贴图平铺单元，也支持开启 `controller-input` 的 `Item2D`。松手时命中其他表面、失去命中或命中没有输入目标的面板都会取消原触点。按住时切到另一个有效表面会开启新触点。持续采样时传入新命中可让局部坐标随射线更新。 [实例化贴图触点示例](../examples/puzzle3d/viewport_ui_depth.xr)

事件坐标沿用实时贴图的 UV 变换和寻址。重复或镜像平铺的每个副本都可以交互。一次按压会绑定到开始时的副本，拖到另一份时取消原手势。

滚轮使用同样的面片拾取。源内的 `WheelHandler` 收到自身的局部 `x` 和 `y`，可以接收事件。事件继续分发时，开启滚轮调节的范围控件或最近的滚动容器按普通 2D 规则处理。滚动到边界后，余量先传给源内的外层容器，再传给 3D 视口在窗口中的父级滚动容器。

用触摸或鼠标中键拖动时，窗口坐标决定拖动阈值，面片的 UV 决定实际滚动距离。拖动和松手后的惯性可在贴图源的嵌套滚动容器之间传递。拖动过程中移出面片、遇到遮挡或移到同一贴图的另一块面片时，当前手势结束。

贴图源中的 `ScaleRotateGestureHandler` 可以接收同一面片、同一 UV 平铺实例的双指手势。缩放、角度和中心都以手势处理器的局部逻辑像素计算，所以透视缩短、UV 翻转和非等比缩放会反映在手势坐标里。任一触点离开原面片、进入另一份贴图、遇到遮挡或失去源控件时，该手势发出一次 `cancelled`。双方抬手前，已经被手势接管的触点继续由手势处理。支持原生缩放和旋转事件的触控板保留设备给出的倍率与角度，中心点映射到源控件。运行 `bazel run //examples/puzzle3d:play_item_texture -- --gestures` 查看示例。

采样记录中的 `wrap-u` 和 `wrap-v` 可选 `"repeat"`、`"mirror"` 或 `"clamp"`。缩小、放大和 mip 过滤使用 `min-filter`、`mag-filter`、`mip-filter`，默认都为 `"linear"`，可选 `"nearest"`，mip 过滤还可设为 `"none"`。底色使用 UV0，其余贴图可通过 `uv-set: int` 选择导入模型的 UV1。

用 `uv-pivot-u: float` 和 `uv-pivot-v: float` 指定 UV 缩放和旋转的中心，默认 `(0, 0)`。围绕该点先应用 `uv-scale-u/v`，再应用以度计的 `uv-rotation`，然后加上 `uv-offset-u/v`。缩放默认 1，偏移和旋转默认 0。最后可用 `uv-flip-u: bool` 或 `uv-flip-v: bool` 将该轴的采样坐标变为 `1 - coordinate`，默认关闭。比如把中心设为 `(0.5, 0.5)`，就能绕单元贴图的中心旋转。运行时将这些参数合成为同一个仿射变换供采样和拾取使用。

普通材质贴图也可以设置 `max-anisotropy: int`，默认 1，范围 1 至 16。当设备支持且缩小、放大和 mip 过滤都为线性时，XRack 使用原生各向异性采样器。其他组合使用相同的纹理和过滤设置，通过 WGSL 沿纹理足迹的长轴采样。基础色贴图在颜色、深度和运动矢量通道中共用这套采样入口。调节强度可复用原图和 mip 层。 [普通材质贴图示例](../examples/puzzle3d/material_map_anisotropy.xr)

内置盒体每个面都有完整 UV，球体使用经纬 UV。声明式法线贴图根据变换后的 UV 计算切线空间。绘制、阴影和拾取共享底色的 alpha 与采样参数。调整 UV 或材质因子时，原有 GPU 网格和贴图继续复用。 [贴图示例](../examples/puzzle3d/authored_texture.xr)

含动画的 glTF 可以用记录字段 `animation: string` 选择片段，`animation-time: float` 以秒采样，`animation-loop: bool` 控制循环。编辑器会为直接绑定到同一记录的 `@mesh-url` 补全片段名。片段可按名字选择，也可以用 `"#0"` 等原文件索引选择。空值或找不到片段时显示初始姿态。时间默认 0，循环默认关闭，超过片段末尾时停在末帧。可以把时间绑定到 `Timer` 驱动的属性，或在编辑器里直接定位播放位置。

同一资产的两个片段可以交叉过渡。用 `animation-to: string` 选择目标，`animation-to-time: float` 和 `animation-to-loop: bool` 控制它自己的时间和循环。`animation-blend: float` 默认为 0，限制在 0 到 1，0、1 分别取原片段和目标片段。把权重从 0 动画到 1 即可切换动作。缺少的轨道使用该节点的初始值，因此空选择器也可用于过渡到初始姿态。两个时间都先按各自轨道的插值规则采样，再混合节点的局部姿态。旋转沿四元数最短路径插值，手动 `morph-weights` 在混合后应用。

蒙皮、拾取、阴影和 glTF 内置相机与灯光共用混合姿态。权重在端点时只采样对应片段。过渡时 GPU 复用顶点数据。VS Code 在 `animation` 和 `animation-to` 字符串里提供片段名和原文件索引补全。 [动画过渡示例](../examples/puzzle3d/animation_blend.xr)

#### glTF 动画层

场景行可用 `animation-layers: [BlendLayer]` 在基础片段或交叉过渡上叠加多个片段。每层需要 `clip: string`，接受唯一名称或 `"#索引"`。可选字段是 `time: float`、`looping: bool`、`weight: float`、`root-node: string` 和 `mode: string`。默认从 0 秒开始、不循环、权重为 1，使用 `"override"` 模式并作用于整个主资产。填入唯一节点名称、完整路径或 `"#索引"` 可只影响该节点及其子树。

```xr
struct BlendLayer { clip: string, time: float, weight: float, root-node: string, mode: string }
// 场景行的字段
animation-layers: [
    BlendLayer { clip: "Turn", time: 1, weight: root.layer-weight, root-node: "#1", mode: "override" },
],
```

层按列表顺序应用，仅处理片段包含的通道。`"override"` 将当前值向片段采样值混合，权重为 1 时采用目标值。`"additive"` 叠加采样值相对初始姿态的差值，旋转用加权的局部四元数增量。两种模式都作用于节点变换、蒙皮关节和 morph 权重，手动 `morph-weights` 在动画之后生效。权重限制在 0 到 1，零权重、无效模式、找不到或不唯一的片段和节点选择器会跳过。每行处理列表的前 16 层。

动画层继续复用场景投影、挂点姿态和 GPU 网格。编辑共享的层列表会使相关场景更新。VS Code 可为行内层记录补全片段、遮罩根节点和模式。 [动画混合示例](../examples/puzzle3d/animation_blend.xr)

`animation-node-overrides: [record]` 在基础片段、交叉过渡和动画层之后覆盖 glTF rig 的节点局部姿态。记录需要 `node: string`，接受唯一名称、完整路径和 `"#源索引"`。可选通道是 `translation: vector3d`、`rotation: quaternion3d` 和 `scale: vector3d`，省略的通道沿用已采样值。可选的 `weight: float` 默认为 1，取值限制在 0 到 1。

覆盖按列表顺序应用，旋转使用最短弧插值。零权重、无效或重名的节点会跳过。矩阵节点可以覆盖平移，旋转和缩放会在可无损分解为 TRS 时覆盖。蒙皮、挂点、导入相机和灯光，以及场景拾取都使用覆盖后的姿态。VS Code 为已知 glTF 的行内覆盖记录补全节点选择器。选择 `NodePoseDemo` 或运行 `bazel run //examples/puzzle3d:play_animation_blend -- --node-pose`，可以在 `Bend` 播放姿态上转动关节。 [关节覆盖示例](../examples/puzzle3d/animation_blend.xr)

节点的平移、旋转和缩放支持 glTF 的 `STEP`、`LINEAR` 和 `CUBICSPLINE` 插值。不同帧复用同一份网格和材质，绘制、投影及拾取使用当帧的节点变换，拾取返回外层记录的 ID。 [glTF 动画示例](../examples/puzzle3d/guide.zh-CN.md#gltf-节点动画) 可以暂停并切换片段。使用 Bazel 时，含动画的 `.glb` 或 `.gltf` 及外置资源与静态模型一样加入 `assets`。

同一套动画字段也适用于 glTF 骨骼蒙皮。每个蒙皮可用最多 128 个关节，每个顶点可通过 `JOINTS_0/WEIGHTS_0` 和 `JOINTS_1/WEIGHTS_1` 使用最多 8 个权重。关节层级和逆绑定矩阵在导入时检查，AOT 嵌入预处理后的数据。GPU 复用顶点、权重和关节缓冲，颜色通道和阴影通道共享蒙皮函数。CPU 根据关节变换更新包围盒，并在射线穿过包围盒时采样三角面做拾取。

#### 自定义三角网格蒙皮

在三角网格记录中声明 `skin-weights: [record]`，每条记录包含 `vertex: int`、`joint: int` 和 `weight: float`。两个索引都从零开始，`vertex` 指向源顶点，`joint` 指向模型行的 `skin-joints` 列表。每个顶点可关联最多 8 个关节，有限的正权重会归一化。索引三角形复用源顶点对应的权重。

`skin-joints` 的每条记录需要 `node: string`，引用同一场景中的唯一节点 ID。它可选填 `inverse-bind`，使用从 `m11` 到 `m44` 的 16 个 `float` 字段，按行、列编号。该矩阵把网格绑定空间映射到关节绑定空间，缺省时采用单位矩阵。通过父子关系、动画绑定或物理位姿驱动关节时，绘制、阴影和拾取共享变形结果。关节变化会复用顶点和权重，修改共享的权重列表会更新受影响的网格。

可在预览里选择 `AuthoredSkinDemo`，或运行 `bazel run //examples/puzzle3d:play_authored_mesh -- --skin`。示例中的肘关节有非零绑定偏移和混合权重，弯曲后可以在上方命中网格。 [自定义蒙皮示例](../examples/puzzle3d/authored_mesh.xr)

glTF 的形变目标（morph targets）通过权重改变网格，适合表情、机关变形和网格之间的过渡。每个网格可用最多 32 个目标，支持位置、法线和切线的稀疏及密集增量。初始权重优先取节点的 `weights`，再取网格的 `weights`，都省略时使用零。动画用同一套 `animation`、`animation-time` 和 `animation-loop` 播放权重轨道，支持三种插值。形变在骨骼蒙皮前应用，颜色、阴影和拾取使用同一顺序。模型形变数据留在 GPU 上，播放时只更新变化的权重或关节矩阵。

要直接用界面或业务状态控制形变，在场景对象记录里添加 `morph-weights`，它的类型是只包含 `float` 字段的自定义记录。例如，让 `Actor` 声明 `morph-weights: PanelWeights`，再把形变绑定到组件属性。

```xr
struct PanelWeights {
    extend: float,
    target-0: float,
}
```

在使用 `Actor` 的记录字面量中写 `morph-weights: PanelWeights { extend <- root.extension, target-0: 0.125 }`。字段 `extend` 对应导出器在 `mesh.extras.targetNames` 里写入的同名目标，`target-0` 对应第一个目标。每个网格按自己的目标顺序解析字段。`target-N` 保留作索引，每个场景对象实例都有自己的权重。同一个目标同时匹配名称和索引时，名称优先。未匹配的字段、超出范围的索引和非有限权重会跳过。模型没有足够明确的目标名时，可用从零开始的 `target-N`。在 VS Code 里悬停 `@mesh-url` 可以查看资源里各网格的索引和导出名称。

手动绑定的目标覆盖动画和初始权重。未绑定的目标继续由片段或初始权重决定，节点动画与蒙皮也可以同时播放。权重 0 表示该目标不参与，1 表示应用该目标的完整增量，也可以用负数或大于 1 的值来外推。 [形变滑块示例](../examples/puzzle3d/animation.xr) 可以暂停后交互调整 `extend`。

#### 自定义三角网格形变

在三角网格的 `geometry` 记录里加入 `morph-deltas: [record]`。每条记录需要 `target: string` 和 `vertex: int`。`vertex` 指向从零开始的源顶点索引，共享索引的三角形使用同一条增量。可选的 `position`、`normal`、`tangent` 都是 `vector3d` 类型的加法增量，省略时为零。切线增量需要源顶点声明 `tangent: vector3d`，表示主 UV 坐标的切线方向。顶点可选填 `tangent-sign: float`，取 `1` 或 `-1`，默认为 `1`。使用其他 UV 坐标或改变 UV 导数的法线贴图会从实际采样坐标推导切线。

```xr
struct Delta { target: string, vertex: int, position: vector3d }
struct Geometry { vertices: [Vertex], indices: [int], morph-deltas: [Delta] }
```

通过模型行上的 `morph-weights` 记录驱动这些目标。目标以首次出现的顺序编号，缺省权重为零。名称优先于 `target-N` 字段。`target-N` 保留给按索引访问，同一个顶点与目标的组合只能定义一次。每个网格最多 32 个目标，空列表表示无形变。写入非有限增量、无效顶点索引或重复条目时，该网格不会进入场景。

权重变化会复用 GPU 顶点和形变数据，直接修改共享的增量列表会重新准备受影响的网格。形变先于蒙皮，绘制、阴影和拾取共用最终姿态。在预览中选择 `AuthoredMorphDemo`，或运行 `bazel run //examples/puzzle3d:play_authored_mesh -- --morph`，可以伸长同一个网格并转动关节。 [自定义形变示例](../examples/puzzle3d/authored_mesh.xr)

每条增量也可用 `u`、`v` 修改第一套 UV，用 `u1`、`v1` 修改第二套 UV。它们是无单位的 `float`。用 `color-r`、`color-g`、`color-b`、`color-a` 添加有符号的线性 RGBA 增量，最终颜色限制在 0 到 1。UV 和透明度的变化同时用于窗口绘制、拾取及阴影和运动向量的遮罩测试。

`binormal: vector3d` 在源顶点法线和切线推导出的副切线上叠加增量，也需要源顶点声明 `tangent`。变形后的副切线可以用 `material-debug: "binormals"` 查看。选择预览里的 `MorphSurfaceDemo` 或运行 `bazel run //examples/puzzle3d:play_authored_mesh -- --surface-morph`，可独立切换各个通道。 [表面形变示例](../examples/puzzle3d/authored_mesh.xr)

glTF 材质默认剔除背面。`doubleSided` 使背面参与绘制和拾取，背面光照和命中法线使用反向法线。导入时保留镜像节点的正面朝向。

使用 Bazel 时，把模型文件、外置二进制缓冲区和纹理都加入 `xr_ui_library(assets = [...])`。AOT 在构建时解析模型并嵌入三角数据和压缩像素，解释器在加载资源时解析。GPU 网格和纹理由引用同一资源的物体共享。

`auto-camera: true` 可以在 `camera` 为空时自动选择场景相机。顺序沿用场景记录，同一记录的声明相机先于它的嵌入相机，`Scene3D.combine` 的共享场景排在局部场景之前。候选相机可以缺省 ID，父节点隐藏时也会跳过其相机。显式指定 `camera` 时按该名称解析，名称无效、相机隐藏或自动模式找不到可见相机时，主 3D 场景显示背景，投影和拾取返回无效结果。自动选择切换到另一个相机来源时会重置时域抗锯齿历史。该开关默认关闭，空 `camera` 沿用绕视和自动构图设置。 [自动相机示例](../examples/puzzle3d/texture_size.xr)

可在布局完成后通过视口的只读查询读取实际选择的相机。`view.has-active-camera()` 区分可用相机和未解析状态，绕视相机也算可用。`view.active-camera()` 返回选择名，自动选中的嵌入相机采用 `模型ID/#节点索引`，无名相机、绕视和未解析状态返回空字符串。`view.active-camera-row()` 返回组合场景中的行索引，`view.active-camera-node()` 返回 glTF 原始节点索引，缺省坐标为 `-1`。这些查询沿用与绘制和拾取相同的相机解析。

视口可以用 `camera: "overview"` 选择模型中的具名相机。相机行设置 `camera-kind: "perspective"` 或 `camera-kind: "orthographic"`，通常用 `mesh: ""` 声明为只提供变换的节点。相机沿局部 −Z 观察，可以随父节点移动、旋转和显隐。父节点的缩放会影响相机位置，镜头方向由局部和父节点的旋转决定。

透视相机的 `camera-fov` 以度为单位，默认 45°。`camera-fov-axis: "vertical"` 固定垂直视角，按视口宽高比调整横向范围。这也是省略该字段或传入空字符串时的行为。设为 `"horizontal"` 时固定水平视角，按视口宽高比调整纵向范围。其他字符串使该透视相机无效。绘制、投影、拾取、裁剪和 LOD 使用同一个取景范围。在 [示例](../examples/puzzle3d/off_axis_camera.xr) 的 `FieldOfViewDemo` 中可切换视角轴和画幅，原生窗口用 `bazel run //examples/puzzle3d:play_off_axis_camera -- --fov-axis` 启动。

正交相机通过 `camera-height` 设定垂直覆盖的世界单位，默认 10。可选的 `camera-near` 和 `camera-far` 裁剪距离默认分别为 0.1 和 100。空相机名使用 `camera-yaw`、`camera-pitch` 和 `camera-distance` 控制的绕视镜头。显式相机找不到、被隐藏或投影参数无效时，视口显示背景且拾取返回空字符串。

#### 绕视与飞行控制器

相机模块导出 `OrbitCameraController` 和 `FlyCameraController`。把控制器放在对应视口上方，尺寸与视口相同。控制器提供 `camera-model: scenemodel3d`、`camera-id: string` 和当前相机位置与朝向。合并相机模型和原场景后，投影、绘制和拾取使用同一个镜头。控制器的 `tapped(point: point2d)` 可以直接传给视口的 `pick` 或 `hit`。

```xr
import { OrbitCameraController } from "camera3d.xr";

// 这两个元素放在同一个组件内。
view := SceneView3D {
    width: 380px; height: 240px;
    model <- Scene3D.combine(root.world, orbit.camera-model);
    camera <- orbit.camera-id;
}
orbit := OrbitCameraController {
    width <- view.layout-width; height <- view.layout-height;
    pivot: Point3D.new(0, 1, 0);
    distance: 6;
    tapped(point) => { root.selected = view.pick(point); }
}
```

`OrbitCameraController` 的主键与单指拖动围绕 `pivot` 旋转，滚轮和双指捏合缩放。中键、右键、Ctrl/Command 加主键拖动及双指中心移动用于平移。可绑定最小和最大距离、旋转灵敏度、方向反转、缩放速度与自动裁剪。

`orthographic: bool` 默认为 `false`。切换为 `true` 会改用正交镜头，保持相机姿态和经过枢轴的平面在画面上的比例。正交取景的垂直范围为两倍实际绕视距离乘以半个垂直视场角的正切。

`zoom-to-cursor: true` 让滚轮以光标在枢轴平面上的位置为缩放中心，让捏合以双指中心为缩放中心。默认以枢轴为缩放中心。应用也可以用 `zoom-at(point: point2d, factor: float)` 从视口局部像素位置定点缩放。倍率小于 1 时放大，大于 1 时缩小，距离仍受 `min-distance` 和 `max-distance` 限制。

`OrbitCameraController.align-view(orientation: quaternion3d)` 可以立即对齐到一个相机朝向，同时保留当前 `pivot` 和 `distance`。对齐后，`yaw` 和 `pitch` 清零，后续拖动相对于新的朝向继续绕视。

`animate-view(orientation, seconds)` 以最短旋转路径平滑对齐。用 `fly-to(pivot, orientation, distance, seconds)` 可以同时过渡到新的枢轴、朝向和距离。`frame-bounds(bounds, margin, seconds)` 按控件已布局的宽高比和当前镜头计算目标距离，使包围盒进入画面。构图保留当前朝向，目标距离沿用控制器已有的限制。

`transitioning` 表示正在过渡。重新设定目标会从当前相机姿态开始。按下绕视区域、缩放或捏合时，手动输入接管当前状态。应用也可以调用 `cancel-transition()`。默认由帧时钟推进，关闭 `auto-view-clock` 后可用 `advance-view(seconds)` 驱动确定性的过渡。

### ViewCube3D

从 `camera3d.xr` 导入 `ViewCube3D`，将它放在视口上方并把 `orientation` 绑定到当前相机朝向。点击立方体的面、边或角时，`view-requested(orientation, direction)` 返回轴向、斜向或等轴视角。方向从枢轴指向相机。正顶视和正底视会使用固定的向上方向。

将 `view-requested` 连接到 `orbit.animate-view(orientation, 0.28)` 可平滑切换绕视相机，`orbit.align-view(orientation)` 提供立即切换。也可以从应用按钮或快捷键调用 `choose-direction(direction)`。立方体按实际几何拾取，空白处的指针事件可以到达下层视口。 [视角立方体示例](../examples/puzzle3d/view_cube.xr)

`FlyCameraController` 点击后接收键盘。用 WASD 或方向键前后移动和横移，R/F 或 PageUp/PageDown 控制升降，Shift 加速，主键拖动调整朝向。移动按帧间隔计算，静止时不请求持续绘制。松开按键或失焦即停止。两个控制器均可用 `active: false` 停用输入，当前相机姿态仍可读取。

模块源码随 `xrack` crate 提供，也可用 `xrackc crates/xrack/ui/camera3d.xr --emit package --output dist/camera3d` 生成模块目录。仓库里的 Bazel 源文件标签是 `//crates/xrack:ui/camera3d.xr`。在 VS Code 打开示例即可预览，原生窗口用 `bazel run //examples/puzzle3d:play_camera_controls`。 [模块源码](../crates/xrack/ui/camera3d.xr) · [双视口示例](../examples/puzzle3d/camera_controls.xr)

#### 第三人称相机避障 SpringArm3D

从 `xrack/ui/game3d.xr` 导入 `SpringArm3D`。绑定角色所在的 `world`、世界坐标下的跟随点 `pivot` 和期望镜头位置 `desired-eye`。组件从跟随点沿镜头方向扫掠球体，遇到障碍就缩短相机臂长。绑定 `eye-position` 和 `eye-orientation` 到 `Camera3D`。朝向始终根据期望镜头方向计算，臂长缩到零时仍可使用同一朝向。

```xr
import { SpringArm3D } from "xrack/ui/game3d.xr";

// 放在拥有物理世界和角色位置的组件内。
arm := SpringArm3D {
    world <- root.world;
    pivot <- root.player-pivot;
    desired-eye <- root.wanted-eye;
    ignore-body <- root.player-handle;
}
SceneView3D {
    camera: "eye";
    eye := Camera3D {
        position <- arm.eye-position;
        orientation <- arm.eye-orientation;
    }
}
```

`radius` 默认是 `0.18`，`margin` 默认是 `0.04`，单位与物理世界一致。用 `group-mask` 选择参与避障的碰撞组，用 `ignore-body` 排除角色刚体。感应区不会缩短臂长。`enabled: false` 或非正半径会使用期望位置。`blocked`、`arm-length` 和 `collision: physicshit3d` 可用于 HUD 和调试。障碍离开路径后，下一次读取就会得到完整臂长。

#### 3D 跟随镜头 FollowCamera3D

从 `xrack/ui/game3d.xr` 导入 `FollowCamera3D`。将角色的世界坐标绑定到 `target`，用 `target-height` 调整瞄准高度，`yaw` 和 `pitch` 设定绕视角度，`distance` 设定期望距离。`shoulder` 是相机的横向偏移，正值在右肩，负值在左肩。把 `eye-position` 和 `eye-orientation` 绑定到 `Camera3D`，也可用 `planar-forward` 将移动输入转换为当前镜头方向。

在物理步进后调用 `advance(seconds: float)`。跟随点、角度、肩位和臂长回伸分别使用 `follow-half-life`、`turn-half-life`、`shoulder-half-life` 和 `return-half-life`。半衰期为零时对应值直接更新。绕视角按较短的方向过渡，例如从 350° 转到 10° 会经过 0°。`max-follow-lag` 限制平滑跟随的距离。

镜头会从角色身上分别检查到滞后跟随点、到期望镜头位置的路径。跟随点遇墙会被限制在角色这一侧，视线被拐角挡住时臂长也会立即收紧。障碍离开后臂长平滑回伸。`blocked`、`pivot-blocked` 和 `recovering` 可用于调试。和 `SpringArm3D` 一样，可以用 `ignore-body` 排除角色刚体。角色传送或重生后调用 `snap()`，立即使用新位置。

在 Relay Outpost 中，用 **WASD / 方向键** 移动、拖动视口或用 **Q / E** 绕视、**空格** 跳跃。用 **C** 或肩位按钮切换左右肩。沿地面灯带离开挡墙后，可以看到镜头逐步回伸。原生窗口入口为 `bazel run //examples/relay-outpost:play`。 [关卡示例](../examples/relay-outpost/outpost.xr) · [模块源码](../crates/xrack/ui/game3d.xr)

#### 3D 弹道运动 Projectile3D

从 `xrack/ui/game3d.xr` 导入 `Projectile3D` 和 `ProjectileState3D`。绑定当前物理世界 `world`，用 `launch(origin, initial-velocity) -> bool` 开始飞行，并在 `GameClock.step` 回调里调用 `projectile.step(delta)`。把 `position` 绑定到 `Model3D`，用 `state` 控制模型和 UI 的显示。

`radius` 默认 `0.1` 世界单位，`lifetime` 默认 `4` 秒，两项在发射时记录。`gravity` 默认沿 Y 轴向下 `9.81` 世界单位每秒平方，计算每一步时读取，也可设为零做直线运动。用 `group-mask` 筛选碰撞层，`ignore-body` 排除发射者。`include-sensors` 默认 `false`，设为 `true` 后，接收区也可以截停飞行体。

每个固定步计算重力下的位移，并沿该段扫掠球体。高速直线运动可命中薄碰撞体，有重力时建议用 60 Hz 或更高频率逼近弧线。命中时 `position` 是球心，`hit.position` 是接触面上的点。状态进入 `Impacted` 后调用一次 `impacted(hit: physicshit3d)`。达到寿命时先推进到最后位置，再进入 `Expired` 并调用一次 `expired(position: point3d)`。可以在事件里施加冲量、更新分数或启动下一次飞行。`reset()` 会清除结果并回到 `Ready`，飞行中再次调用 `launch` 会返回 `false`。

运行 `bazel run //examples/relay-outpost:play_orb_courier`，或在 VS Code 打开示例。直线发射会撞上薄挡板。切换到弧线后，第一发命中会消耗接收器的护盾，第二发命中完成充能。 [Orb Courier 示例](../examples/relay-outpost/orb-courier.xr)

#### 正交视口与 SceneMinimap3D

空 `camera` 且关闭 `auto-camera` 时，给 `SceneView3D` 设置正数 `camera-orthographic-height: float` 可选用正交镜头。它定义垂直覆盖的世界单位。指定有效 `camera-fit: bounds3d` 时，该值是应用留白和缩放前的最小垂直范围。视口按宽高比和观察角度扩展范围，使用 `camera-fit-margin` 留白。可选 `camera-orthographic-zoom: float` 默认为 1，值越大，覆盖范围越窄。正交镜头支持 `camera-pitch: 90` 正上方观察，`camera-yaw` 在极点控制画面方向。显式或自动选择的场景相机沿用各自的镜头设置。

`SceneMinimap3D` 可直接使用主视图绑定的 `scenemodel3d`，分别控制可见图层、航向和缩放。自动取景、绘制和拾取按 `layer-mask` 过滤。设置 `fit-bounds` 可以固定构图，例如移动的目标需要始终与同一片区域对照时。

```xr
import { SceneMinimap3D } from "minimap3d.xr";

// 放在拥有 world 和 selection 属性的组件内。
map := SceneMinimap3D {
    width: 200px;
    height: 144px;
    model <- root.world;
    selected-object <- root.selection;
    map-clicked(position, hit) => {
        root.selection = hit.valid ? hit.object-id : "";
    }
}
```

| 属性 | 类型 | 默认值与用途 |
| --- | --- | --- |
| `model` | `scenemodel3d` | 可与其他视口共享的场景模型 |
| `layer-mask` | `int` | `1`，取景、绘制和拾取的图层掩码 |
| `fit-bounds` | `bounds3d` | 当前图层的场景包围盒 |
| `fit-margin` | `float` | `1.12`，自动取景的留白系数 |
| `minimum-span` | `float` | `1`，取景时的最小垂直范围 |
| `heading` | `float` | `0`，以度表示的相机航向，0 时世界 −Z 朝屏幕上方 |
| `zoom` | `float` | `1`，放大倍率，限制在 0.125 到 16 |
| `ground-height` | `float` | `0`，地图交互对应平面的世界 Y 坐标 |
| `scene-background` | `color` | `#172638`，视口背景 |
| `selected-object` | `string` | 空字符串，绑定要高亮的对象 ID |
| `selected-nodes` | `[string]` | 空列表，绑定要同时高亮的稳定节点引用。可与 `selected-object` 一起使用 |
| `interactive` | `bool` | `true`，启用地图点击 |

`map-clicked(position: point3d, hit: hit3d)` 同时提供地图平面坐标和实际射线命中。点击空白时仍有平面坐标，`hit.valid` 为 false。也可以调用 `ground-at(point: point2d)`、`hit-at(point: point2d)` 和 `project(position: point3d)` 做导航和标记叠层。视口坐标相对于组件左上角，单位为逻辑像素。

从 `xrack` crate 或 Python wheel 的 `ui/minimap3d.xr` 导入。Bazel 的 `xr_ui_library` 可把 `//crates/xrack:ui/minimap3d.xr` 放进 `sources`。在 VS Code 打开示例即可预览，也可运行 `bazel run //examples/puzzle3d:play_minimap`。 [模块源码](../crates/xrack/ui/minimap3d.xr) · [小地图示例](../examples/puzzle3d/minimap.xr)

相机可用 `camera-look-at: string` 跟随同一模型内的可见节点。目标 ID 为空、缺失或隐藏时，使用可选的 `camera-look-at-point: point3d` 作为世界坐标目标。目标缺失、无效或与相机重合时沿用声明的旋转。`camera-up: vector3d` 指定世界向上方向，可以控制俯视地图和镜头滚转。省略时使用相机声明姿态的 +Y。在俯视或仰视的极点，优先用声明姿态的右向保持取景方向。场景准备阶段解析相机朝向，渲染、裁剪、投影和拾取复用该姿态。 [相机跟踪示例](../examples/puzzle3d/camera_aim.xr)

普通场景记录可用 `look-at: string` 让局部 −Z 朝向同一场景内目标节点的世界枢轴，也可用 `look-at-point: point3d` 声明目标坐标或具名目标失效时的回退。`look-at-up: vector3d` 可指定世界向上方向，省略或设为零向量时沿用节点自身的 +Y。该约束绕当前节点的枢轴旋转，保留父级缩放、剪切和镜像。绘制、拾取、碰撞和挂在节点上的子模型及灯光共用解析后的姿态。两个独立节点可以互相朝向。如果目标的枢轴位置依赖当前节点的朝向，依赖环中的具名约束失效，此时可使用坐标目标。由物理刚体控制的节点保持刚体朝向，仍可作为其他节点的目标。

VS Code 可补全同一记录列表里的目标 ID，并跳到声明。选择 `LookAtDemo` 可交互验证，也可运行 `bazel run //examples/puzzle3d:play_camera_aim -- --look-at`。 [节点跟踪示例](../examples/puzzle3d/camera_aim.xr)

使用 `camera-kind: "frustum"` 可声明偏轴透视镜头。在相机记录中添加 `camera-left`、`camera-right`、`camera-bottom` 和 `camera-top` 四个 `float` 字段。它们是 `camera-near` 平面上相对相机光轴的局部坐标，单位与场景一致。每个轴的下界必须小于上界。省略某条边时使用 `±camera-near × tan(22.5°)`，正负号取决于边所在的一侧。四条边会映射到整个视口，独立决定横向和纵向的覆盖范围。一起平移同一轴的两条边可以移动构图，保留相机的位置和朝向。

`camera-kind: "orthographic"` 也支持这四个边界字段。它们直接表示相对光轴的局部坐标，整个观察深度使用同一范围。可用 `camera-width: float` 和 `camera-height: float` 独立指定横纵覆盖范围。显式边界优先，缺省边界取对应覆盖范围的一半并带上该侧符号。省略宽度时，横向默认范围按最终纵向跨度和视口宽高比计算。边界排序无效时该相机视图显示背景，拾取返回空字符串。 [偏轴透视与正交切换示例](../examples/puzzle3d/off_axis_camera.xr)

透视与正交相机都可以用 `camera-clip-normal: vector3d` 倾斜深度裁剪。法向使用相机局部坐标，+X 向右、+Y 向上、−Z 向前。默认法向为 `Vector3D.new(0, 0, -1)`，也可用 `Vector3D.new(0.5, 0, -1)` 让画面右侧的深度裁剪提前。近远裁剪距离仍表示平面与光轴的交点。正交相机的两个裁剪面保持平行，透视相机沿各像素射线与齐次裁剪面求交。法向须有限且 Z 为负，整个有效取景范围的近裁剪交点须位于相机前方。渲染、拾取、AO、屏幕空间反射和间接光、景深及体积雾使用相同的深度裁剪。 [斜裁剪示例](../examples/puzzle3d/oblique_camera.xr)

`camera-kind: "custom"` 使用 `camera-projection` 指定的 4×4 投影矩阵。该记录有 16 个 `float` 字段，从 `m11` 到 `m44`，首位表示行，次位表示列。矩阵将相机局部坐标的列向量映射到齐次裁剪空间，相机仍以 −Z 为前向。矩阵直接覆盖视口，近远裁剪和宽高比都由矩阵给出。可选的 `camera-clip-space` 默认为 `"webgpu"`，深度范围为 0 到 1。Qt 和 OpenGL 风格的矩阵可设为 `"opengl"`，深度范围为 −1 到 1。运行时会把输入矩阵映射到相机实际使用的 GPU 深度方向。有效矩阵须有限且可逆，整个视口的裁剪体须位于相机前方，屏幕射线沿正向深度穿过裁剪体。远平面可延伸到无穷远。 [自定义投影示例](../examples/puzzle3d/custom_camera.xr)

矩阵第一行或第二行取反可镜像画面。颜色、深度和运动向量根据相机投影和对象变换共同确定正面，单面材质和拾取仍使用相同的物理表面。AOT 和解释器按矩阵系数与裁剪深度约定缓存验证结果，节点移动或模型更新时可以复用固定投影。

具名相机的模型记录可声明 `camera-reverse-depth: bool`，默认 `false`。开启后，GPU 深度缓冲把近端映射为 1，把远端和空白映射为 0，并优先保留较大的深度值。透视镜头使用浮点深度缓冲时，这能提高远处贴近表面的深度分辨率。这个字段也适用于自定义矩阵，输入矩阵的深度约定仍由 `camera-clip-space` 指定。拾取和投影查询继续使用正的相机空间距离。 [远距离深度精度示例](../examples/puzzle3d/reverse_depth.xr)

投影、反投影、拾取、视锥裁剪、级联阴影、天空和屏幕空间环境遮蔽使用同一视锥。更改边界会更新受影响的视口，不会重新上传未变化的场景网格和实例缓冲。VS Code 在记录字面量的 `camera-kind` 字符串中补全 `frustum`。 [非对称视锥示例](../examples/puzzle3d/off_axis_camera.xr)

`frustum-culling` 默认开启。视口会根据当前相机、父子变换、蒙皮和形变后的包围盒，跳过完全在视锥外的颜色绘制。横跨裁剪面的实例会保留，阴影继续使用灯光自己的投影范围。刚性场景移动相机时会复用已有的空间索引和实例缓冲；如果一个批次的可见行之间有间隔，渲染器会把这些可见行集中提交，保留原有的绘制顺序和批次数。可设为 `false` 对照画面和提交开销。Rust 端的 `Renderer::scene_draw_stats()` 提供累计的颜色绘制调用、实例提交、裁剪和颜色专用实例缓冲上传次数。

`Camera3D.frustum-culling: bool` 可以覆盖视口开关。相机写 `true` 即启用，写 `false` 即停用，省略时继承 `SceneView3D.frustum-culling`。记录式相机和 glTF 的 `imported-camera-overrides` 使用 `camera-frustum-culling: bool`。具名捕获使用自己选中的镜头。切换开关只影响 CPU 视锥剔除和 GPU 提交量，GPU 裁剪、图层筛选和拾取仍使用实际镜头。打开示例中的 `CameraCullingDemo`，可比较同一画面在主视口和捕获中的实例提交数。 [逐相机裁剪示例](../examples/puzzle3d/spatial_camera_lenses.xr)

同一程序内，共享同一个模型的视口、拾取和射线查询会复用准备好的 3D 场景。具名相机的投影查询也可以复用完整场景。单独改变视口镜头时，可见性和 LOD 按新镜头计算，已准备的层级和网格姿态继续使用。编辑、插入、删除和重排行会更新模型版本，后续查询使用新的行顺序。可通过 Rust 的 `update_profile::measure` 查看 `scene_projections_built` 和 `scene_projection_cache_hits`。

共享准备场景的绘制和查询可以复用相同的 LOD 选择。正交视口按逻辑像素与世界单位的比例选择层级，镜头平移或旋转时可以沿用该选择。透视和自定义投影按各自的投影输入复用，渐变宽度和 LOD 偏差参与选择。图层筛选、视锥裁剪和对象距离限制继续由各视口执行。Rust 的 `update_profile::measure` 可查看 `scene_lod_groups_evaluated` 和 `scene_lod_view_cache_hits`。

`Scene3D.combine(shared, local)` 接收两个 `scenemodel3d`，按共享场景在前、局部场景在后的顺序组合。把结果绑定到 `SceneView3D.model`，也可以将它传给世界射线、碰撞和坐标转换查询。各输入的父子关系和资产挂点沿用准备时的结果。名称查询按输入顺序选取同名条目，行索引在局部场景中加上前面输入的行数，包含隐藏行、相机行和 LOD 声明行。可以嵌套组合，空场景可直接省略。

同一对场景快照的组合结果会复用，已有网格、姿态和 LOD 选择继续由输入场景提供。组合后的绘制与碰撞沿用运行时实例上限。两块视口可共享地标，并分别显示自己的局部模型。运行 `bazel run //examples/puzzle3d:play_content_layers -- --combine`，或在预览中选择 `CombinedSceneDemo`。 [场景组合示例](../examples/puzzle3d/content_layers.xr)

#### SurfaceAnchor3D

`view.surface-anchor(point: point2d) -> surfaceanchor3d` 在输入镜头下捕获一个三角面锚点。`.valid` 表示这次拾取是否得到可跟随的表面，`.position` 是世界坐标。锚点保留三角面和实例身份，可存入 `.xr` 属性或记录。捕获要求稳定的源行身份，例如已挂载的声明式节点，或通过 `Model.set` 更新的场景记录。 [表面锚点示例](../examples/puzzle3d/surface_anchor.xr)

用 `view.resolve-surface-anchor(anchor)` 在当前视口的输入场景中重新定位。已有准备好的场景模型时，可以用 `Scene3D.resolve-surface-anchor(model, anchor)` 读取主几何的位置，并把结果绑定到 3D 标签、模型变换或其他属性。解析结果仍是 `surfaceanchor3d`。目标隐藏、卸载或三角面无法匹配时，`.valid` 为假，`.position` 回到原点，锚点身份仍保留。同一身份的目标恢复后，锚点可以继续解析。默认值表示空锚点。

```xr
in-out property <surfaceanchor3d> pin;
out property <surfaceanchor3d> tracked <- Scene3D.resolve-surface-anchor(root.world, root.pin);

// In a pointer callback on the view's overlay.
root.pin = view.surface-anchor(point);
```

运行 `bazel run //examples/puzzle3d:play_surface_anchor`。点选蓝色方块后，可以重排实例表、移动方块或隐藏后重新显示。示例用模型查询放置标记，并用视口查询读取同一个锚点。

#### 稳定节点引用和场景子树

`view.pick-node(point)` 在当前视口快照中拾取一个节点并返回不透明的字符串引用。`Scene3D.node-reference(scene, row)` 从同一快照的行号取得引用。使用 `Scene3D.resolve-node(new-scene, reference)` 在下一份快照中获取当前行号，可以继续传给 `Scene3D.instance` 或视口的按行拾取。`Scene3D.map-position`、`Scene3D.map-direction` 和 `Scene3D.attach` 也接受指向具名节点的引用。存储模型的插入、排序和坐标修改会保留行身份。目标被删除或在组合中有歧义时返回 `-1`。无稳定源行的临时场景返回空引用。

`view.pick-nodes-in-rect(start: point2d, end: point2d) -> [string]` 将矩形命中的行从同一视口快照转换为稳定节点引用。结果沿用 `view.pick-in-rect` 的顺序，无稳定引用的行会被跳过。

`view.pick-visible-in-rect(start: point2d, end: point2d) -> [int]` 使用当前输入相机，含具名捕获的相机、模型筛选和裁剪。在矩形内逐点测试最近可拾取表面，并检查前方的不透明遮挡。结果按场景行号排序并去重。`view.pick-visible-nodes-in-rect(start, end) -> [string]` 返回对应的稳定节点引用。小框按约一个逻辑像素采样，大框最多采样 16,384 点，稀疏网格可能略过细小的可见区域。

```xr
property <scenemodel3d> door <- Scene3D.fragment(root.door-rows);
property <scenemodel3d> placed <- Scene3D.mount(root.door, "entrance",
    Point3D.new(3, 0, -2), root.enabled);
```

`Scene3D.fragment(rows)` 保存模型定义和父子关系，挂载时才创建可渲染的子树。记录里的尺寸、材质和状态可以绑定到组件属性。`Scene3D.mount(fragment, key, position, active?, orientation?, scale?)` 放置整棵子树。把 `active` 设为假会卸载实例。同一份源模型与实例键可以在重新挂载后恢复引用。`Scene3D.attach(scene, parent, child, key, active?)` 将片段、`Loader3D.scene-model` 或 `Repeater3D.scene-model` 挂到基础场景中的可见节点。子场景现有的位姿作为局部坐标，与父节点的仿射变换合成。可以传具名路径或稳定引用，同一输出场景中重复挂载同一子场景时使用不同的键。停用挂接或隐藏父节点会移除该子场景，加载器可以继续保留组件状态。具名捕获的递归包含和排除都会沿挂接关系扩展到子场景。预览场景树在父节点下显示挂接的根，拾取和碰撞使用转换后的位姿。 [动态挂接示例](../examples/puzzle3d/dynamic_scene_attachment.xr)

`mount`、`repeat` 和 `repeat-rows` 都可摆放由 `Scene3D.combine` 合并的可挂载场景，也支持包含 `Scene3D.attach` 挂接的子场景。每份实例保留内部变换、父子关系和挂点。源行和各级实例键相同时，重排组合部件或摆放行后仍可用原来的节点引用。需要为每份实例单独创建带状态的组件或物理世界时，使用 `Loader3D` 或 `Repeater3D`。在 VS Code 打开示例并选择 **ComposedPlacementDemo**，可切换三种摆放方式。 [组合摆放示例](../examples/puzzle3d/dynamic_scene_attachment.xr)

`Scene3D.repeat(fragment, keys, placements)` 使用一个实例表重复整个子树，键与实例表的行一一对应。每份子树内部保留自己的父级和挂点，同名节点通过实例键区分。空键和重复键会跳过。重排时一起移动键和摆放数据，节点引用就可以在重复场景的下一份快照中继续解析。

`Scene3D.repeat-rows(fragment, rows)` 直接从一份响应式记录模型摆放整棵子树。记录需要 `position: point3d`。可选的 `scale: vector3d` 默认各轴为 1，`rotation: vector3d` 默认各轴为 0，单位是度。声明 `orientation: quaternion3d` 时使用四元数。`active: bool` 缺省时启用该行。

```xr
struct DoorPlacement { position: point3d }

// Inside the component using the existing door fragment.
in-out property <[DoorPlacement]> doors: [
    DoorPlacement { position: Point3D.new(-3, 0, 0) },
    DoorPlacement { position: Point3D.new(3, 0, 0) },
];
property <scenemodel3d> placed-doors <- Scene3D.repeat-rows(root.door, root.doors);
```

缺省使用摆放模型的行身份。对同一模型插入、编辑和重排行时，剩余子树的节点引用仍能解析。如果声明 `key: string`，则用键标识子树，整表替换时也能用同一个键恢复引用。跳过停用、变换无效、键为空或超长的行。多个有效行使用同一个键时，这些行都跳过。共享模型的快照和子树模板都相同时，直接复用准备好的场景。同一个模型修订后，运行时校验各行，复用键和变换相同的子树，并按当前模型顺序组合场景。

#### Loader3D 子场景加载

子组件中的 `animate position`、`animate orientation`、`animate scale` 和对应的状态过渡沿父视口的帧时钟采样。`Loader3D` 和 `Repeater3D` 挂载后的绘制、投影与拾取都使用采样姿态。重复器重排时，动画按节点身份继续推进。卸载一个子场景会结束其动画。 [子场景动画示例](../examples/puzzle3d/spatial_transitions.xr)

`Loader3D` 在宿主帧中构造和卸载组件，其子组件的 2D 根节点不占用布局。候选可以继承 `SceneView3D` 来导出其模型和空间节点，也可以提供公开的 `scenemodel3d` 属性 `scene`。显式的 `scene` 属性优先。加载器默认把子场景挂在原点，并按本次挂载隔离节点引用。`position`（`point3d`）、`orientation`（`quaternion3d`）、`scale`（`vector3d`）和 `pivot`（`point3d`）可移动、旋转或缩放子场景。变换可用于片段以及从场景记录准备的快照。修改变换会更新当前挂载，保留子组件实例。把只读的 `scene-model` 绑定到视口和空间查询即可共享同一个结果。

`Loader3D` 和 `Repeater3D` 都可绑定 `position`、`orientation`、`scale`、`pivot`、`opacity: float` 和 `visible: bool`，控制整个输出分支。`opacity` 默认 1，会与子节点透明度相乘。`visible` 默认真，设为假时隐藏分支并停止视觉拾取，同时保留组件、委托、句柄和节点引用。重复器的组变换先于实例表的行变换，行变换再先于委托内部的局部变换。在 VS Code 预览 `MountGroupDemo` 并点击 **Change group** 可查看四种状态。 [装载组示例](../examples/puzzle3d/spatial_transitions.xr)

```xr
room := Loader3D {
    active <- root.show-room;
    asynchronous: true;
    Room {}
}
SceneView3D { model <- room.scene-model; }
```

多个候选用 `source` 选择具名组件。没有声明候选时，可以用 `source-url` 通过解释器加载文件或 URL 中导出的组件。URL 读取、编译与静态资源准备在后台执行，UI 线程按帧预算创建组件。加载器通过 `status` 提供 `null`、`loading`、`ready` 和 `error`。只读的 `progress` 范围为 0 到 1，已知总长度的外部资源在读取中报告实际进度。总长度未知或加载声明式候选时，准备完毕前保持为 0，进入 `ready` 时为 1。等待或停用时输出空场景。切换来源会取消旧请求，`loaded()` 只在当前实例提交后触发一次。打开示例进行预览时可选择 `Loader3DDemo`。[完整示例](../examples/puzzle3d/loader3d.xr)

`SceneFeedbackDemo` 用视口的 `hit()` 结果和生命周期计数更新状态文字。切换两个外观相同的候选时，`loaded()` 递增，拾取也会返回新实例的节点引用。 [场景反馈示例](../examples/puzzle3d/spatial_transitions.xr)

`room.item()` 返回当前挂载候选的类型化句柄。声明了不同组件类型时，在 `item("Room")` 中写明候选的组件类型名。候选仍在构造、已停用或当前组件类型不符时，返回空句柄。可用 `is-mounted(handle)` 检查句柄，`get(handle, "property", fallback)` 读取公开属性，`set(handle, "property", value)` 写入公开输入，`call(handle, "callback", ...)` 调用回调。带返回值的回调在实参前传同类型默认值。`set` 和 `call` 只能在允许副作用的回调中执行。

句柄属于一次具体挂载。切换来源会立即禁用对旧候选的访问，重新挂载同类型组件也会得到新句柄。移动当前场景或更新它的绑定时继续使用原句柄。外部 URL 组件的 Rust 或解释器宿主可沿用 `loader_item` 访问实例。

##### 装载带物理声明的子场景

让候选组件继承 `SceneView3D`，在其中声明 `RigidBody3D`、`CollisionShape3D` 和 `PhysicsJoint3D`。宿主将 `Loader3D.scene-model` 绑定到自己的视口，并通过宿主视口的 `physics-world` 指定模拟世界。

```xr
component GateModule inherits SceneView3D {
    gate := RigidBody3D {
        CollisionShape3D { size: Vector3D.new(1, 2, 0.2); }
        Model3D { mesh: "primitive:box"; scale: Vector3D.new(1, 2, 0.2); }
    }
}

// 在宿主组件中
gate-loader := Loader3D { GateModule {} }
SceneView3D {
    model <- gate-loader.scene-model;
    physics-world <- root.world;
}
```

同一个组件可通过多个加载器分别实例化。每次挂载拥有独立的刚体和关节。宿主准备帧时才注册物理实体，可以继续用 `Physics3D` 查询碰撞或推进模拟。两个实例有同名刚体时，用空间查询区分对应句柄。移动或旋转挂载会把当前模拟位姿、速度和运动学目标变换到新的坐标系，并保留句柄和关节。停用加载器或把子场景移出视口后，对应刚体和关节会随帧释放。

带物理声明的挂载使用刚性变换，`scale` 需保持单位缩放。修改碰撞尺寸可绑定 `CollisionShape3D.size`。 [双 Loader3D 物理示例](../examples/puzzle3d/loader_physics.xr)

#### Repeater3D 组件委托

`Repeater3D` 接收一个带 `for` 的匿名组件委托。委托可继承 `SceneView3D`，也可用公开的 `scenemodel3d` 属性 `scene` 导出 `Scene3D.fragment(...)` 等子场景。每个模型行拥有独立的组件实例，普通属性绑定可读行值和索引。重复器自身不占用 2D 布局，`scene-model` 是可绑定到视口和空间查询的只读场景。首次读取时才创建委托，最多物化 4096 行。

`for entry[index] in root.table` 也可直接读取 `instancetable3d`。每个委托的 `scene` 在组合前自动应用该行的完整仿射变换，包括平移、旋转、缩放和镜像。委托可以用 `entry.color`、`entry.origin`、`entry.axis-x` 和 `entry.data-x` 等 `instance3d` 字段为自身绑定颜色、数据或交互行为。实例表不可通过行绑定写回。重新设置内容不同的表会卸载旧委托、建立新委托并更新句柄。场景导出与实例表保持稳定时会复用准备好的场景。 [实例表示例](../examples/puzzle3d/instance_repeater.xr)


```xr
exhibits-3d := Repeater3D {
    for exhibit in root.exhibits: Exhibit {
        place-x <- exhibit.x;
        shape <- exhibit.shape;
        tint <- exhibit.tint;
    }
}
SceneView3D { model <- exhibits-3d.scene-model; }
```

组件跟随模型行身份。移动行时复用委托，场景按新顺序组合。移除行会释放对应委托和挂载结果。通过 `Scene3D.fragment` 导出的子树按委托隔离节点引用，重排后仍可用 `Scene3D.resolve-node` 查到新行号。 [完整示例](../examples/puzzle3d/repeater3d.xr)

`count` 返回模型行数，委托会在首次读取场景时按需创建。`object-at(index)` 使用从零开始的索引，返回委托组件对应的 `组件名Handle`。越界或委托尚未创建时，返回无效句柄，可用 `is-mounted(handle)` 检查。保存的句柄跟随原模型行，重排后仍能访问原委托，即使同一索引已换成别的组件。删除行会使句柄失效。

`get(handle, "property", fallback)` 读取公开属性，无效句柄返回默认值。`set(handle, "property", value)` 写入 `in` 或 `in-out` 属性并返回是否成功。`call(handle, "callback", args...)` 调用委托回调，有返回值的回调在参数前传同类型的默认值。这些操作共用类型检查，`set` 与 `call` 只能从允许副作用的回调中执行。

`delegate-model-access` 可设为 `"read-write"`（默认）或 `"read-only"`，也可以绑定一个会变化的字符串。委托在 `in-out` 输入上用 `size-factor <-> exhibit.size-factor` 显式连接模型字段。模型可写时，读写模式允许宿主用 `set` 或委托回调修改这个输入，再按行身份写回模型。只读模式继续更新委托的读取值，并阻止写回。通过句柄写入关联模型的输入时，`set` 返回 `false`。运行时传入其他字符串也会阻止写回。`<-` 单向绑定和委托自身的独立属性沿用原有规则。

`object-added(index, item)` 在新委托的场景提交后触发，传入当前索引和类型化句柄。`object-removed(index, item)` 使用委托上次提交时的索引；回调期间可以读取原委托的属性和最近一次同步的模型字段值。移除的委托停止写回模型，回调结束后句柄失效。仅重排行时，索引跟随模型更新，两个信号都不会触发。如果回调改变模型，宿主会先提交更新后的场景，再继续派发。已经移除且尚未收到新增通知的委托会跳过。

对固定的种子表、资源表或记录快照切片时，`Repeater3D` 按源表身份和原始索引保留重叠委托。移动窗口或改变长度只派发进入和离开窗口的事件。循环索引和 `object-at(index)` 使用窗口内的索引，委托行的 `instance-index` 使用原始索引。离开窗口的委托会释放，再进入会创建新委托。 [实例窗口示例](../examples/puzzle3d/spatial_instance_windows.xr)

#### 视口图层与采样

模型、灯光和探针记录可声明 `layers: int`，默认 `1`。这是一个 64 位掩码，`1` 和 `2` 代表前两层，`3` 同时包含它们，`-1` 表示全部位。对象各自设置层，父子关系仍负责变换和整体显隐。具名相机使用所在记录的 `layers`，绕视相机默认用第一层。`SceneView3D.layer-mask: int` 可为当前视口覆盖相机掩码。

视口会绘制与掩码有交集的对象，并从同一集合取阴影投射体及接收体。显式和导入的灯光也按视口掩码筛选。反射探针从模型和视口的共同层中匹配。拾取函数 `pick`、`hit`、`hit-all` 和具名相机版本都接受可选的尾部 `layer-mask` 参数。需要与视口覆盖值一致时传入同一绑定。`ray-hit` 和 `ray-hit-all` 也接受该参数，省略时使用第一层。

两个视口可以对同一模型使用不同掩码。掩码筛选保留原有模型行和 GPU 实例索引，与视锥裁剪共同缩小绘制集合。变化量可通过 `Renderer::scene_draw_stats().layer_filtered_instances` 查看。 [多视口内容层示例](../examples/puzzle3d/content_layers.xr)

`multisample-count` 为 `SceneView3D` 请求 MSAA 采样数，类型为 `int`。可选 2、4 或 8，设置为 1 可显式关闭。省略或传入其他数值时，`multisampling: true;` 请求 4×，默认单采样。当前 GPU 的颜色、深度或效果附件不支持所请求的档位时，使用不超过请求值的最高可用档位。用预览的视口统计 `samples` 或 Rust 的 `Renderer::scene_draw_stats().last_sample_count` 查看实际样本数。

MSAA 平滑三角形轮廓，场景沿用同一组绘制调用。HDR 视口先解析再做色调映射，开启屏幕空间反射、全局光照或透明合成时，各通道沿用选定的采样数。阴影图和视口外的 2D 控件沿用各自的采样方式。同尺寸同采样数的附件可以复用，`multisample_resolves` 记录累计解析次数。 [屏幕反射示例](../examples/puzzle3d/screen_reflections.xr)

`texture-width` 和 `texture-height` 可分别指定 3D 画幅离屏纹理的物理像素数，类型为 `int`。默认 0，非正值都按自动处理。自动轴跟随画幅的逻辑尺寸、DPI 和画布缩放。`render-scale` 只作用于自动轴，默认 1，范围为 0.125 到 1。例如两轴都自动时设为 `0.5`，光栅面积约为原先的四分之一。设定的纹理尺寸会受设备最大纹理尺寸和额外像素预算限制。

`effective-texture-width` 和 `effective-texture-height` 是 `SceneView3D` 的只读 `int` 属性，返回最近一次成功准备的离屏颜色纹理的实际尺寸，单位为物理像素。它们反映设备和像素预算限制，超采样使用的中间附件尺寸可从渲染统计读取。初次绘制前、直接绘制到窗口时、隐藏视口后，以及仅输出贴图的视口失去所有采样方时返回 0。可将它们绑定到固定尺寸的状态文字，布局或纹理尺寸绑定会检查反馈环。

2D 合成直接将这张纹理映射到相机的逻辑画幅。布局、投影、拾取和 LOD 使用逻辑像素。景深会分别按两个轴的像素比例计算采样半径。开启 `supersampling` 时，会在选定的纹理尺寸上超采样，再解析回该尺寸。Rust 可通过 `Renderer::scene_draw_stats()` 读取最后一个视口的 `last_texture_size`、`last_raster_size` 和累计 `raster_pixels`。 [视口纹理示例](../examples/puzzle3d/texture_size.xr)

设置 `cache-rendering: true` 可以跨帧复用 `SceneView3D` 已完成的颜色纹理。刷新旁边的 2D 控件、平移视口或改变合成透明度时，视口可以直接用该纹理。相机、模型、灯光、上游效果或画幅发生变化时会重新渲染。尺寸和渲染输入相同的视口可以共用已完成的纹理。

#### 原生 3D 渲染扩展

Rust 宿主可用 `xrack::renderer::register_scene_extension` 注册实现了 `SceneRenderExtension` 的对象，并在 UI 线程保留返回的注册句柄。在 `.xr` 中用 `SceneView3D.render-extensions: [string]` 选择扩展。AOT 和解释器使用同一个注册表。重复的名称在同一个视口只运行一次，未注册的名称会跳过，因此可在独立编辑器预览中查看基础场景。

```xr
SceneView3D {
    render-extensions: ["app/selection-outline", "app/overlays"];
    render-extension-revision <- root.overlay-revision;
    cache-rendering: true;
}
```

视口需要重新渲染时，先按列表顺序调用各扩展的 `prepare`，可编码资源准备、计算或独立生产通道。默认的 `SceneExtensionStage::PostColor` 在主场景完成颜色和透明合成后调用 `render`，提供单采样颜色附件、实际颜色格式、渲染像素尺寸、裁剪范围和相机矩阵。MSAA 颜色会在这个阶段前解析。扩展输出参与后续的渐进或时域采样、色调映射及后处理。

宿主可在 `stage()` 返回 `SceneExtensionStage::PreColor`，并实现 `render_pre_color(SceneExtensionPreColor)`。这个阶段在背景和上游深度合成之后、内建不透明模型绘制之前执行。扩展直接向主渲染通道记录绘制，使用相同的颜色附件、原生采样数和可写深度。扩展和内建模型可以互相遮挡。根据参数里的 `color_formats`、`depth_format` 和 `sample_count` 创建管线。屏幕空间光照启用时，管线还需匹配辅助颜色附件。只绘制主颜色时，可将辅助目标的写入掩码设为空。每个阶段内按声明顺序绘制，回调结束后恢复视口和裁剪状态。

视口上的扩展作用于主视口的离屏渲染。具名颜色捕获可以用自己的 `render-extensions: [string]` 显式选择扩展。阴影、反射和 AO 深度预处理保持独立的通道。设置 `render-overrides: "disable-internal-passes"` 时，仍可通过具名捕获组合自己的输出。

扩展在注册时用 `needs_depth()` 请求保留主场景深度。`begin_color_pass()` 使用预乘颜色附件并限制在视口裁剪范围内。单采样深度可作为只读附件，用与相机一致的深度方向进行测试。启用 MSAA 时，扩展仍写入解析后的颜色，并可通过 `texture_depth_multisampled_2d` 读取深度样本。绘制回调可按上报的格式和采样状态缓存 GPU 管线。准备失败的扩展会跳过当帧绘制，错误通过 `tracing` 记录。

扩展可用 `capture_inputs()` 声明它要采样的上游附件。在本视口内填写捕获名，跨视口使用 `capture:视口纹理源/捕获名/附件名`。构建帧时只调度被使用的捕获，按依赖顺序完成后将 GPU 纹理交给扩展。可用附件包括颜色、深度、法线、基础色、发光和自定义材质数据。命名深度是单采样 `R32Float`，可用 WGSL `textureLoad` 读取。

```rust
use xrack::renderer::{
    SceneExtensionAttachment, SceneExtensionCaptureInput, SceneRenderExtension,
};

const DEPTH: SceneExtensionCaptureInput = SceneExtensionCaptureInput {
    name: "capture:terrain-view/prepass/depth",
    attachment: SceneExtensionAttachment::Depth,
};

struct TerrainOverlay;

impl SceneRenderExtension for TerrainOverlay {
    fn capture_inputs(&self) -> &'static [SceneExtensionCaptureInput] {
        &[DEPTH]
    }
}
```

在 `prepare`、`render_pre_color` 或 `render` 中通过 `ctx.frame.capture(DEPTH)` 取用当帧资源。结果包含纹理视图、分配编号、内容版本和可用的生产相机逆投影矩阵。捕获关闭、资源超出预算或反馈边被移除时返回 `None`，扩展可以跳过这次工作或改用自己的替代资源。纹理由渲染器管理，扩展按当帧返回的视图绑定。上游内容变化会使依赖它的捕获和视口更新，其他缓存可以继续复用。 [命名附件原生扩展回归](../tests/custom_render_test.rs)

主视口的扩展可在 `prepare` 中调用 `ctx.take_models(names, recursive)`，为自己的绘制接管指定模型。名称列表接受模型 ID 和稳定节点引用，`ctx.frame.model` 提供当前源场景。准备成功后，主通道的颜色绘制、深度预处理和阴影使用更新后的可见性掩码。可以用 `ctx.replace_models_with_capture(names, recursive, color, depth)` 同时指定替换纹理，由渲染器在主几何前合成。颜色和可选深度来自 `capture_inputs()` 声明的附件，深度须匹配主视口的相机投影。捕获缺失、深度投影不匹配或准备失败时，主通道继续绘制其原有模型。

运行 `bazel run //examples/puzzle3d:play_capture_model_outline -- --native-route`，可通过 Rust 宿主扩展切换模型接管和深度共享。 [原生模型分流示例](../examples/puzzle3d/play_capture_model_outline.rs)

在 `prepare` 中调用 `ctx.draw_opaque_models(names, recursive, state)`，可以在主颜色通道内重绘所选模型的不透明和 Alpha 裁切子网格。重绘安排在原生前置颜色回调之后、默认模型绘制之前，沿用视口模型筛选、图层、相机裁剪与当前 LOD。它复用引擎准备好的顶点、索引、实例、材质、蒙皮及形变。传入的 `CapturePipelineState` 可控制深度比较与写入、剔除、混合及颜色写入掩码。光栅模式和深度附件来自视口。同一次 `prepare` 可配合 `take_models` 完成接管，成功后两个请求一起生效。

运行 `bazel run //examples/puzzle3d:play_capture_model_outline -- --native-redraw`，可以切换一个模型的直接重绘，并观察颜色写入掩码和深度写入对重叠区域的影响。 [原生直接重绘示例](../examples/puzzle3d/play_capture_model_outline.rs)

`draw_opaque_models_with_material` 可为这次重绘指定 `SceneExtensionMaterial::new(SceneMaterial { ... })`。替换材质作用于选中的不透明和裁切子网格，并复用其几何、实例和形变。它覆盖实例的 RGB 调色，保留实例透明度，并按替换材质的设置采样顶点色、贴图与片元钩子。

Rust 宿主可以用 `MaterialHooks::prepare` 准备片元代码。着色器读取的命名捕获须通过 `capture_inputs()` 声明，实时 2D 纹理使用视口已准备好的资源。缺失的命名捕获会使准备返回错误。保持同一个材质句柄时，渲染器可复用已有绑定，捕获内容原地更新后仍由同一绑定采样。运行 `bazel run //examples/puzzle3d:play_capture_model_outline -- --native-material` 可以切换材质重绘。 [原生材质示例](../examples/puzzle3d/play_capture_model_outline.rs)

原生扩展也可以在具名捕获中复用网格。Rust 实现在 `draws_capture_models()` 返回 `true`，再在捕获记录的 `render-extensions` 中填入注册名。这样 `prepare` 可以用同一套 `draw_opaque_models`、`draw_opaque_models_with_material` 和 `take_models`，按捕获自己的相机、图层、模型筛选和 LOD 绘制。接管只影响当前通道。捕获的 `renderables: "none"` 可用来只绘制扩展提交的模型。

当消费者读取捕获的颜色、深度、法线或材质附件时，渲染器按需分配并记录对应通道。兼容的几何附件共享一次准备和绘制。扩展也可以在 `supports_capture_mrt()` 返回 `true`，让设置了 `combine-attachments: true` 的捕获合并颜色和几何附件。此模式下，具名捕获只调用该扩展的 `prepare`，绘制请求须写入深度。准备逻辑应对合并和分开两种调度产生相同的模型绘制请求。捕获同时使用自定义颜色回调、存在通道依赖冲突或设备附件预算不足时，渲染器照常分开处理。

切换相机时沿用已有网格和实例缓冲，稳定帧可以复用结果。运行 `bazel run //examples/puzzle3d:play_capture_model_outline -- --native-capture`，左侧显示颜色捕获，右侧检查其深度、法线和基础色。点击 **合并／分开** 可以切换调度，实际合并次数可通过 `Renderer::scene_draw_stats().scene_capture_mrt_passes` 查看。VS Code 独立预览显示同一组件的声明式场景。 [具名捕获示例](../examples/puzzle3d/native_capture_replay.xr)

启用视口缓存时，干净帧直接复用上一张颜色纹理。宿主修改扩展数据后，可以在 UI 线程调用注册句柄的 `invalidate()`。原生宿主会唤醒使用该扩展的窗口，视口按各自依赖的扩展版本更新。短时间内的多次请求可以合并为一次宿主唤醒。安装和释放注册也会更新相关视口。自行驱动渲染器的宿主在下次绘制时读取新版本。绑定 `render-extension-revision: int` 也可以从界面状态触发重绘。 [GPU 扩展示例与双后端回归](../tests/custom_render_test.rs)

原生动画可在 `prepare`、`render_pre_color` 或 `render` 中调用 `ctx.frame.request_redraw()`。提交当前帧后，宿主继续绘制发出请求的视口，其他缓存视口按原有条件复用纹理。只输出纹理的视口也可以为可见消费者续帧。动画每帧按需请求，结束时保留最后一帧的颜色结果。原生续帧会重新开始该视口的抗锯齿累积。

含显示调节绑定的静态视口还会保留最终通道读入的颜色与泛光纹理。仅修改曝光、色调曲线、LUT、颜色调整、暗角、锐化或抖动时，可以直接重跑最终通道并复用上游结果。显式色调曲线启用 HDR 时会更新上游输入。缓存按渲染器共享 16 MiB 预算，超出时优先释放较早使用的输入。逐帧抗锯齿、历史反馈和几何调试叠加使用完整视口更新。可用 `Renderer::scene_draw_stats().display_input_cache_hits` 查看实际命中次数。

该属性默认关闭。每个渲染器最多保留八张视口纹理，合计至多 32 MiB。可以通过 `Renderer::scene_draw_stats()` 的 `viewport_renders`、`viewport_cache_hits` 和 `viewport_cache_allocations` 分别查看渲染次数、缓存命中次数和缓存纹理分配次数。 [视口缓存示例](../examples/puzzle3d/viewport_cache.xr)

`supersampling: 1.5;` 将视口的内部渲染长宽放大 1.5 倍，再按像素覆盖面积在线性颜色空间缩回窗口尺寸。范围为 1 到 2，默认 1。放大生效时使用单样本的高分辨率附件。设备纹理尺寸限制和额外约 420 万光栅像素的预算会降低实际倍率。如果尺寸无法放大，MSAA 仍可按设置启用。

`fxaa: true;` 在视口分辨率上检测颜色和透明覆盖率的阶梯边缘，沿边缘搜索端点，再用亚像素采样平滑轮廓。低对比度像素会提前退出。FXAA 可以接在 MSAA、超采样以及时间抗锯齿之后。普通 LDR 视口直接从渲染颜色进行一次过滤，HDR、LUT 和其他颜色调整在过滤前完成，8 位抖动在过滤后执行。浮点输出沿用原有精度。

| FXAA 属性 | 默认值与范围 |
| --- | --- |
| `fxaa-edge-threshold: float` | 相对对比度阈值，默认 0.125，范围 0.03125–0.5。 |
| `fxaa-min-threshold: float` | 绝对对比度下限，默认 0.03125，范围 1/255–0.25。 |
| `fxaa-subpixel: float` | 亚像素平滑权重，默认 0.75，范围 0–1。 |
| `fxaa-strength: float` | 效果混合强度，默认 1，范围 0–1。0 跳过 FXAA。 |
| `fxaa-search-steps: int` | 沿边缘双向搜索的步数上限，默认 6，范围 2–8。 |

开启 `cache-rendering` 的静态视口可以从保留的颜色输入切换或调整 FXAA。Rust 可查询 `fxaa_passes`、`fxaa_pixels` 和 `fxaa_input_allocations`。 [FXAA 示例](../examples/puzzle3d/fxaa.xr)

超采样会过滤几何边缘、纹理和着色细节，代价是更多的像素着色和附件显存。加权透明和景深在放大后的画面合成，泛光和色调映射使用缩回后的画面。布局、拾取和 LOD 继续用逻辑视口尺寸。未启用超采样时无需额外解析通道。`Renderer::scene_draw_stats()` 的 `supersample_resolves` 和 `supersample_pixels` 分别记录解析次数与处理的输入像素数。 [画质示例](../examples/puzzle3d/quality.xr)

设置 `progressive-aa: 8;` 后，每次画面变化先显示当前画面。视口稳定时，接下来的帧使用不同的亚像素偏移，并在线性颜色空间累积。可选值为 2、4、8，默认 0，其他值按关闭处理。相机、模型、灯光、反射探针或渲染尺寸变化会重新开始，拾取仍以原相机为准。可与 MSAA、SSAA 一起使用，累积在景深和超采样解析之后、泛光和色调映射之前进行。

原生窗口和 VS Code 预览会自动绘制所需帧。累积完成后释放历史纹理，在视口缓存预算内复用最终结果。`Renderer::scene_draw_stats().progressive_aa_samples` 记录实际累积的样本数。显存预算不足时沿用当前帧的渲染设置。 [画质示例](../examples/puzzle3d/quality.xr)

开启 `temporal-aa: true;` 后，视口在运动时交替偏移亚像素采样位置，并把当前帧与上一帧的原始场景颜色在线性空间等权混合。用 `temporal-aa-strength` 控制每轴偏移的像素量，默认 0.3，最大 1，非正值关闭时域滤波。画幅尺寸、具名相机、内容层、背景或环境切换会清掉历史。快速移动的物体可能残留一帧影像。

视口停稳后补一帧消掉运动历史，随后复用结果。若同时设置 `progressive-aa`，停稳后直接开始渐进累积。请求多采样时暂停时域滤波。时域采样发生在景深和超采样解析之后、色调映射之前。AOT 和解释器共享调度，保留的两个原始颜色纹理受视口缓存预算约束。 [运动对照示例](../examples/puzzle3d/temporal_aa.xr)

使用 `temporal-aa-mode: "motion-vectors";` 可启用运动向量重投影，默认模式为 `"blend"`。运动通道用相机、实例的世界变换以及骨骼和 morph 的前后两帧姿态求出历史坐标。重投影检查物体身份和深度，并用当前邻域限制历史颜色，减少遮挡变化和快速运动时的拖影。天空、透明和透射覆盖区域使用当前帧颜色。

模型记录和声明式 `Model3D` 可单独设置 `motion-vector-enabled: bool` 和 `motion-vector-scale: float`。默认启用，倍率为 1。设为 `false` 时，该模型覆盖的像素使用当前帧颜色，被它遮住的模型也不会为这些像素提供历史。倍率调整相机和物体一起产生的屏幕空间位移，设为 0 时在当前像素位置查找历史，仍检查模型身份和深度。仅运动向量模式读取这两个字段，更新时复用已有网格和颜色实例缓冲。

运动向量模式在静止时独立收敛八个亚像素样本，不进入渐进 AA 序列。运动通道仅在该模式启用且视口需要更新时执行，使用视口输出纹理尺寸，并保留两张身份贴图。可通过 `Renderer::scene_draw_stats()` 的 `motion_vector_draws` 和 `temporal_reprojections` 查看绘制及历史重投影次数。 [运动对照示例](../examples/puzzle3d/temporal_aa.xr)

开启 `screen-space-reflections: true;` 后，视口用不透明场景的颜色、深度和材质法线追踪反射。反射落在可见表面时按材质 BRDF 混合屏幕上的颜色，离屏、被挡住或缺少可信交点时保留天空或局部反射探针。反射接收器使用带 PBR 材质的不透明 glTF 网格，基础层和清漆层中选出较明显的一层做屏幕追踪。混合透明绘制在之后，透射材质可以折射已经合成的屏幕反射。

`ssr-strength` 控制屏幕结果的权重，默认 1。 `ssr-distance` 和 `ssr-thickness` 使用场景世界单位，默认分别为 24 和 0.2。 `ssr-steps` 是单条射线的采样上限，默认 64，可设 8 到 256。 `ssr-roughness-cutoff` 默认 0.65，更粗糙的表面沿用探针。 `ssr-scale` 控制追踪长宽相对于场景光栅的比例，默认 0.5，可设 0.25 到 1。低分辨率结果按深度和法线合成，避免跨越材质边缘。可与 4× MSAA、超采样和时域抗锯齿配合。与 MSAA 配合时，反射追踪读取最近深度，合成会按每个颜色样本的表面信息修正反射，因此几何边缘和后续透明混合仍使用各自的样本覆盖率。

HDR、景深及色调映射继续在反射和透明合成之后处理。可以通过 `Renderer::scene_draw_stats()` 的 `screen_reflection_resolves` 和 `screen_reflection_pixels` 检查实际工作量。 `opaque_depth_captures` 记录最近深度解析次数，屏幕反射和体积透射可以共用一次解析。 `cache-rendering` 可复用已经完成的静态视口。 [屏幕空间反射示例](../examples/puzzle3d/screen_reflections.xr)

可用 `ssr-clip-depth: true` 尝试加速较长的 SSR 射线。普通投影先在裁剪空间排除明显未命中的采样，临界采样与交点细化仍使用视空间深度。`false` 是默认值。斜切、自定义投影和 SSGI 继续使用视空间追踪。收益随场景和设备而变化。 [屏幕反射示例](../examples/puzzle3d/screen_reflections.xr)

开启 `screen-space-global-illumination: true;` 后，视口从可见不透明表面向半球追踪，估算一次漫反射反弹及环境遮蔽。着色器按接收材质的漫反射分量增加间接光，遮蔽仅扣减原有环境漫反射。镜面反射和直接照明分开合成。离屏和被遮挡的几何继续依靠场景原有的环境光。

`ssgi-strength` 默认 1，范围 0 到 8。设为 0 时只计算环境遮蔽。 `ssgi-occlusion` 默认 0.5，范围 0 到 1，大于 0 时接管环境遮蔽。设为 0 时可继续使用原有 `ambient-occlusion`。两者都为 0 时跳过全局光照。 `ssgi-radius` 和 `ssgi-thickness` 的默认值分别为 3 和 0.22，单位为场景世界单位。

用 `ssgi-indirect-light-enabled: false` 可以保留 SSGI 的环境遮蔽并关闭间接光，默认值为 `true`。开启 `ssgi-simulated-bounce-enabled: true` 会从当前帧已降噪的第一次反弹再追踪一次，按命中材质的漫反射响应计算额外间接光。`ssgi-simulated-bounce-factor` 默认 0.5，范围 0–1。只有间接光开启、增益大于零且因子大于零时才提交额外追踪。它沿用 `ssgi-scale` 的分辨率，并复用中间纹理和已有的不透明几何通道。通过 `screen_indirect_bounce_passes` 和 `screen_indirect_bounce_pixels` 可读取额外 GPU 工作量。在 [间接光示例](../examples/puzzle3d/screen_indirect.xr) 中点击 **二次反弹** 可直接比较。

`ssgi-rays` 默认 8，可设 2 到 32。 `ssgi-steps` 默认 24，可设 4 到 64。 `ssgi-scale` 默认为 0.5，可设 0.25 到 1，控制追踪和降噪纹理的长宽。合成按深度和法线保护材质边缘。屏幕反射和全局光照共用一次不透明材质绘制，4× MSAA 时逐样本合成。静态缓存继续适用，`Renderer::scene_draw_stats()` 可查询 `screen_indirect_resolves` 和 `screen_indirect_pixels`。 [间接光示例](../examples/puzzle3d/screen_indirect.xr)

静态模型记录和声明式 `Model3D` 都可以用 `lightmap: image` 绑定预烘焙光照贴图，例如 `lightmap: @image-url("room-bake.png");`。贴图使用 sRGB PNG，RGB 表示经归一化的漫反射光照乘数，`lightmap-intensity: float` 在线性空间缩放，默认 1。网格用 glTF 的 `TEXCOORD_1` 做光照 UV，材质贴图继续使用它们各自的 UV 集。

`lightmap-mode: "indirect"` 用贴图替换运行时环境漫反射，仍计算实时灯的漫反射、阴影和镜面高光。`"diffuse"` 用贴图提供完整漫反射，实时灯仍提供视角相关的镜面高光。适用于不透明或带遮罩的静态 PBR 表面。缺少光照 UV 的三角形继续使用动态光照。启用 SSGI 时，烘焙表面可作为其他表面的光源，其自身继续使用已烘焙的漫反射。

`lightmap-mode: "mixed"` 使用 `--bake-mode mixed` 生成的图集。同一个场景的灯光记录可以分别设置 `bake-mode: string`。

- `"disabled"` 是默认值。灯光完全实时，混合模式烘焙会跳过它。
- `"indirect"` 将这盏灯产生的漫反射反弹写入图集，直接光和阴影继续实时计算。
- `"all"` 烘焙这盏灯的直接漫反射、阴影和反弹。使用图集的表面会跳过它的实时漫反射和镜面高光，未使用图集的表面继续接收实时光照。

图集记录烘焙时的灯光、几何和材质。修改已写入图集的部分后需要重新烘焙。使用 `"disabled"` 的动态灯可直接改变位置、强度和颜色，实时补光继续使用视口的阴影设置。

模型记录和 `Model3D` 用 `bake-role: string` 选择自己参与离线烘焙的方式。

- `"auto"` 是默认值。模型参与烘焙，具有合格光照图表的静态 PBR 表面会获得图集区域。
- `"receiver"` 要求为模型生成图集区域。模型需要 ID 和合格的静态光照图表。
- `"contributor"` 只参与遮挡、反弹和自发光，适合无需分配贴图的静态道具。
- `"excluded"` 让动态物体退出离线烘焙。它继续绘制、拾取，并按原有灯光和材质设置参与实时阴影。

使用 `--bake-receiver` 可以缩小接收贴图的模型范围，参与烘焙的其他静态模型仍会遮挡和反弹光线。显式请求 `"contributor"` 或 `"excluded"` 模型的图集区域会得到包含模型 ID 的诊断。

模型记录和 `Model3D` 可用 `lightmap-size: int` 指定正方形贴图的边长，范围为 8 到 512 像素。设为 0 时，烘焙器使用模型的 `lightmap-texels-per-unit: float`，再依次回退到命令行的 `--bake-texels-per-unit` 和 `--bake-size`。密度使用每世界单位的像素数，烘焙器根据世界空间三角形面积和 UV 覆盖率估算边长。密度估算会保留自动展开所需的最小尺寸。固定尺寸低于该下限时会报告模型 ID 和所需分辨率。

不同分辨率的接收体共享一张图集，每个区域四周保留两个像素的边距。生成的 `lightmaps.json` 中，`atlas_size` 记录图集长宽，`regions[].resolution` 记录模型的实际边长。

同一张图集可供多个实例共享。`lightmap-u`、`lightmap-v`、`lightmap-width`、`lightmap-height` 是归一化的左上角坐标和长宽，默认 `0, 0, 1, 1`。采样限制在对应区域内，使用同一图集的相邻实例仍能合批。AOT 嵌入贴图和光照 UV，解释器从相同资源加载。示例展示手工绑定已有图集。 [光照图集示例](../examples/puzzle3d/lightmaps.xr)

缺少专用光照 UV 时，可以用 `@mesh-url("models/room.gltf", lightmap-uv)` 在静态 glTF 资源准备阶段展开光照图表。生成结果使用独立 UV 通道，原有材质 UV 和顶点顺序保留。图表沿可投影的相邻面展开，遇到重叠会拆分，并在最小烘焙分辨率上保留采样间距。与 `auto-lod` 一起使用时先生成光照 UV，再简化网格。AOT 嵌入生成结果，解释器在加载资源时生成一次。

准备好作者提供的 `TEXCOORD_1` 或生成的光照图表后，可用 `xrackc --emit lightmaps` 重新生成图集。工具从组件的初始状态读取 `SceneView3D`，与实时渲染共用节点变换、灯光层、遮罩和几何射线查询。它追踪点光、聚光和方向光的遮挡，并用确定性的半球路径估算环境遮蔽和漫反射反弹。间接光沿表面降噪，直接光的阴影边界保留。贴图中只存光照，运行时再乘材质漫反射颜色。

烘焙还会读取视口的 HDR 或程序化受光环境、三轴旋转、强度和地平线遮罩。射线离开场景时采样该环境的方向辐射度，把环境颜色、几何遮挡和漫反射反弹写入图集。环境照明与天空盒开关独立。已烘焙表面从图集读取漫反射，镜面环境反射仍由当前视口计算。修改环境烘焙参数后，从源场景重新采样并生成图集。

高对比 HDR 会自动混合余弦半球采样和亮度加权的环境方向采样。两种方式共用 `--bake-samples` 的射线预算，按立方体面像素的立体角和采样概率密度校正光照贡献。亮度变化较小的环境沿用余弦半球采样。

`SceneView3D.bake-denoise-passes: int` 设置间接光降噪的遍数，默认 1，支持 0 到 4。每遍扩大取样间距，同时检查邻域的几何位置、法线和 UV 覆盖。设为 0 可查看原始采样。直接光单独写入图集，保留硬阴影边界。

`SceneView3D.bake-indirect-factor: float` 是有限的非负间接光倍率，默认 1。设为 0 时，烘焙器直接输出所选模式的直接光，并跳过间接采样和降噪。命令行 `--bake-denoise-passes` 和 `--bake-indirect-factor` 可以覆盖视口设置。实际设置写在图集清单的 `sampling` 中。

```sh
bazel run //crates/xrack-compiler:xrackc -- \
  "$PWD/examples/puzzle3d/lightmap_bake_scene.xr" --emit lightmaps \
  --bake-mode mixed \
  --bake-size 64 --bake-samples 48 --bake-bounces 1 \
  -o "$PWD/baked-room"
```

输出为 `atlas.png`、`lighting.xr` 和 `lightmaps.json`。从 `lighting.xr` 导入 `BakedLightmaps`，将 atlas、mode、intensity 和对象的 region 绑定到已有光照贴图字段。输出目录使用新路径。文件有多个可选组件或视口时，用 `--bake-component` 和 `--bake-viewport` 指定。`--bake-mode indirect` 用全部灯光计算反弹并保留实时直接漫反射，`--bake-mode diffuse` 用全部灯光烘焙漫反射。

加上 `--bake-save-samples` 会在输出目录写入 `samples.xrlm`。它保存降噪前的线性直接光、间接光和几何引导数据。可以直接从该文件调整降噪遍数和间接光强度，重建图集并生成可继续导入的 `lighting.xr`。

```sh
bazel run //crates/xrack-compiler:xrackc -- \
  "$PWD/examples/puzzle3d/lightmap_bake_scene.xr" --emit lightmaps \
  --bake-mode mixed --bake-save-samples -o "$PWD/baked-room-samples"
bazel run //crates/xrack-compiler:xrackc -- \
  "$PWD/baked-room-samples/samples.xrlm" --emit lightmaps-from-samples \
  --bake-denoise-passes 3 --bake-indirect-factor 0.8 -o "$PWD/baked-room-tuned"
```

重建时省略后处理选项会沿用采样文件中的设置。改变灯光、几何或射线采样参数后，再从源场景生成采样文件。若初次烘焙把间接光倍率设为 0，启用间接光前需要重新采样。将生成的图集和模块用于常规 AOT 构建或 VS Code 预览。

要在 VS Code 预览混合光照示例，请把上面命令的输出目录设为 `"$PWD/examples/puzzle3d/baked"`，然后打开 `examples/puzzle3d/lightmap_baked_view.xr` 并运行 **XRack: Open Live Preview**。

CPU 烘焙支持解析灯光、环境常量和 HDR 环境光，以及不透明及遮罩网格。启用自动展开的网格会记录图表所需的最小烘焙分辨率。图集生成、AOT 和加载同一图集的解释器路径可在烘焙房间示例中比较。 [源场景](../examples/puzzle3d/lightmap_bake_scene.xr) · [生成图集的使用方式](../examples/puzzle3d/lightmap_baked_view.xr)

`specular-aa: true;` 缓和镜头移动时镜面高光的闪烁，默认关闭。着色器根据相邻片元的法线变化调宽 GGX 高光，在 PBR 基材和清漆层分别计算，方向光、点光、聚光灯的高光以及环境探针反射共用过滤后的粗糙度。法线贴图也参与计算。它只使用当前帧，和 MSAA、超采样及透明合成可以一起使用。高光可能会变宽，视口分辨率和绘制通道与开关关闭时相同。 [镜面高光示例](../examples/puzzle3d/specular_aa.xr)

glTF 材质从采样器读取消除缩小锯齿的过滤方式。显式 `NEAREST` 和 `LINEAR` 只使用原图。四个 `*_MIPMAP_*` 模式分别控制每级的采样，以及级与级之间用最近点还是线性混合。省略 `minFilter` 时用三线性过滤。颜色和发光贴图在线性光空间缩小，法线和材质通道按线性数据缩小，并包含奇数尺寸的边缘像素。

AOT 在构建期生成并嵌入需要的 mip 链，解释器在准备资源时使用同一套算法。一个纹理用于多处时复用同类 mip 链和 GPU 纹理。镜头移动时选择已有的级别，`Renderer::scene_draw_stats().material_mip_levels_uploaded` 可检查上传次数。VS Code 悬停 `@mesh-url` 可查看资源的采样器设定。GPU 以各通道的屏幕覆盖范围采样，几何射线以原图 alpha 测试命中，因此小于一个屏幕像素的透明细节可能出现差别。 [纹理缩小示例](../examples/puzzle3d/texture_mips.xr)

glTF 的 `KHR_texture_transform` 可对同一材质的每张贴图单独设置偏移、旋转、缩放和输入 UV 通道。每个材质最多使用两组源 UV。变换按缩放、旋转、平移的顺序应用，之后才做重复、镜像或夹取。AOT 和解释器在准备资源时计算变换矩阵，渲染、遮罩深度和几何拾取用同一套 UV 映射。法线贴图也沿变换后的坐标建立切线方向。镜头移动时 mip 级别按变换后的纹理覆盖范围选择。在 VS Code 中悬停 `@mesh-url` 可看到模型声明的扩展。 [UV 图集示例](../examples/puzzle3d/uv_atlas.xr)

glTF 的 `KHR_materials_ior` 和 `KHR_materials_specular` 控制介电基材的镜面反射。折射率默认 1.5，正视反射率为 4%。合法值从 1 起，0 表示 glTF 的无限折射率模式。`specularFactor` 和强度贴图的 alpha 通道相乘，`specularColorFactor` 与 sRGB 颜色贴图相乘。两张贴图可以设置独立的 UV 变换。

直接光和 HDR 环境探针共用镜面反射参数。色彩变化也会改变留给漫反射的能量。纯金属使用自身颜色确定反射，清漆层独立计算。AOT 和解释器共用材质数据，VS Code 悬停 `@mesh-url` 会列出这两个扩展。 [镜面反射示例](../examples/puzzle3d/dielectric.xr)

glTF 的 `KHR_materials_transmission` 支持薄壁玻璃。透射强度乘以贴图的线性 R 通道，基材颜色给透出的画面着色，粗糙度控制模糊程度。`alphaMode` 独立控制表面覆盖，透明裁剪孔仍显示原背景。默认的 `OPAQUE` 也可透射。

视口从不透明画面读取背景，玻璃按屏幕位置采样。多层玻璃共用该背景，阴影通道跳过透射面，体积折射和有色透射阴影属于独立能力。有可见玻璃时才保存背景，纯光滑玻璃直接采样原分辨率，需要模糊时才生成低分辨率层。支持 HDR、MSAA、超采样和加权透明合成。开发者可用 `transmission_captures` 和 `transmission_mip_passes` 查看这部分工作量。VS Code 悬停 `@mesh-url` 可查看扩展。 [薄壁透射示例](../examples/puzzle3d/transmission.xr)

厚度和体积吸收可以直接写在 `.xr` 材质记录里。例如 `transmission: 1, thickness: 1.6, attenuation-distance: 1, attenuation-color: #ed804a`。正厚度启用体积折射，设为 0 时回到薄壁。声明式厚度使用 XRack 模型的局部坐标，即 glTF 静态节点变换应用后、场景实例缩放前的坐标。`attenuation-distance` 使用世界单位，设为 0 表示无限距离。正 `dispersion` 可在体积透射中分离颜色。 [光学材质示例](../examples/puzzle3d/material_optics.xr)

导入带厚度的玻璃使用 glTF 的 `KHR_materials_volume`。`thicknessFactor` 以网格坐标为单位，并乘以厚度贴图的线性 G 通道。`attenuationDistance` 以世界坐标为单位，省略时表示无限距离。`attenuationColor` 是光走过该距离后留下的线性颜色。渲染器在入射面折射，使用模型缩放计算光路长度，再按 Beer–Lambert 定律逐通道吸收。`thicknessFactor: 0` 回到薄壁模型。

CPU 在资源编译时保留已烘焙 glTF 节点的逆变换，GPU 与实例变换组合。标准材质仍走不含体积计算的管线。体积从正面入射，并用估算的出射点采样视口的不透明背景。出射点落到视口外、位于不透明前景之后或缺少可用深度时，回退到入射点采样。只有可见体积材质需要额外保存不透明深度，可通过 `volume_depth_captures` 查看次数。VS Code 悬停 `@mesh-url` 可查看扩展。 [体积吸收示例](../examples/puzzle3d/volume.xr)

glTF 的 `KHR_materials_dispersion` 可在体积折射上增加色散。系统从基础折射率和 `dispersion` 值计算 RGB 三条光路，按各自的出射位置采样背景并计算吸收。深度遮挡和离屏回退对每条光路分别判断。三个通道共用同一份背景、深度和模糊层。零厚度、零色散和 glTF 的无限折射率模式会用单条光路。示例采用夸大的色散值，便于在黑白条纹上看清颜色分离。 [色散示例](../examples/puzzle3d/dispersion.xr)

`SceneView3D` 在材质着色阶段计算距离雾和高度雾。`fog-density` 控制整体浓度，范围 0 到 1，默认 0。`fog-color` 默认取 `scene-background`。雾色按线性颜色混合，物体的透明度、天空和拾取沿用各自的规则。

- `fog-depth-enabled` 默认开启。`fog-near` 和 `fog-far` 按相机前向深度定义雾由浅到浓的范围，默认 0 和 100。`fog-depth-curve` 默认 1，越大则雾越集中到远端。远端小于或等于近端时关闭距离雾。
- `fog-height-enabled` 默认关闭。`fog-height-start` 和 `fog-height-end` 分别设世界 Y 轴上由清晰到最浓的高度，默认 10 和 0。互换高度即可反转方向，相同高度时关闭该层。`fog-height-curve` 默认 1，调节两端之间的平滑过渡。
- `fog-transmit-enabled` 默认关闭。距离雾生效时，打开它会让亮于雾色的分量从近处保留到雾区中，远端仍接近雾色。`fog-transmit-curve` 越大，亮部保留得越远，默认 1。三个曲线的有效范围为 0.01 到 16，非正值按默认值处理。

距离雾和高度雾同时打开时，取较强的一层再乘以密度。运行时更新雾参数只使视口颜色失效，网格和实例缓冲继续复用。雾计算在原有颜色通道中完成。 [山谷晨雾示例](../examples/puzzle3d/fog.xr)

`fog-volumes` 接收局部体积雾的记录列表。每条记录需要 `position: point3d`、`size: vector3d`、`density: float` 和 `color: color`。默认用世界坐标指定中心。尺寸是三个轴的完整宽度。可选的 `fog-shape: string` 默认为 `"box"`，`"sphere"` 随三轴尺寸可形成椭球。可用 `visible: bool` 控制显隐，`layers: int` 默认 1，沿用视口的内容掩码。

`parent: string` 可指定场景中的挂点。此时用挂点的局部坐标描述雾体。对于导入的 glTF，可再用 `parent-node: string` 指定其中的节点名或完整路径。雾体跟随父级的仿射变换，缩放、镜像和剪切会改变积分区域。密度单位、高度过渡和噪声仍使用世界坐标。无法解析或已隐藏的挂点会跳过。挂到 LOD 子树时，每个视口和命名捕获使用自己的相机选出占主导的分支，再分配最多八个雾体名额。VS Code 可补全 `parent`、跳到定义，也能补全导入节点选择器。 [双视口与捕获示例](../examples/puzzle3d/subtree_lod_fog.xr)

雾体记录可用 `yaw`、`pitch` 和 `roll` 旋转盒形或椭球边界。旋转顺序与场景物体一致，三个值默认 0，单位为度。遮挡积分在旋转后的区域内进行，视锥筛选和阴影按旋转后的世界范围计算。

记录内的 `fog-height-enabled: true` 启用局部密度过渡。`fog-height-start` 是密度为零的世界 Y，`fog-height-end` 是达到记录密度的世界 Y，默认分别为 10 和 0。两点之间线性过渡，互换高度可倒置雾层。两点相同会采用均匀密度。高度沿世界 Y 计算，可以独立旋转雾体边界。 [旋转与高度衰减示例](../examples/puzzle3d/fog_profiles.xr)

浓度对应每世界单位的消光系数，大于 64 时按 64 处理。透过的背景比例为 `exp(-浓度 × 穿过的距离)`。颜色按线性空间解释为雾体散射的颜色。视口会筛掉掩码和视锥外的记录，最多处理前八个有效雾体。零浓度、无效尺寸和未知形状会跳过。

每条视线按从近到远混合遇到的雾体。重叠处相加消光并按浓度混合颜色。相机裁剪面和模型表面截断积分，因此空背景也能显示雾体，雾体前方的物体保持清晰。普通透明继续做覆盖率混合，屏幕空间折射复用已有背景采样。与材质雾并用时，先对表面着色，再算相机与表面之间的体积雾。

雾体消光按均匀或线性变化的密度解析积分。不同颜色的高度层重叠时，每段以双点积分近似颜色。开启局部雾时复用已有颜色通道，并绘制支持雾效的天空或背景。没有可见雾体时使用普通着色管线。雾记录按绘制属性编译，调整位置或密度可复用网格和实例缓冲。 [局部体积雾示例](../examples/puzzle3d/volumetric_fog.xr)

用 `fog-volume-scattering` 开启场景灯光的单次散射，默认 0，范围 0 到 16。雾色同时给散射光着色。方向光、点光源和聚光灯使用视口当前灯光列表，沿用灯光强度、距离衰减、聚光锥和内容层。开启 `shadows` 时，雾中的采样点查询同一份场景阴影图。移动光源或遮挡物会改变雾里的光斑和阴影。

`fog-volume-anisotropy` 默认为 0，范围 −0.85 到 0.85。正值增强沿入射光方向的散射，负值增强反向散射。`fog-volume-samples` 为每条视线的采样数，默认 8，有效值 1 到 16。采样按整条视线上被雾衰减的光量分配，随雾体重叠仍共用同一预算。消光和恒定雾色仍用解析积分，采样只估算随空间变化的直接散射光。调节浓度、散射强度和采样数时可复用既有阴影图。 [体积光与雾影示例](../examples/puzzle3d/fog_lighting.xr)

在雾体记录中设置 `fog-noise-amount`（0 到 1，默认 0）可调节三维密度变化的强度。`fog-noise-scale` 是噪声格子的世界单位长度，默认 0.8，有效范围 0.05 到 1000。`fog-noise-offset: vector3d` 默认是零向量，沿世界坐标移动噪声。绑定到计时器即可让雾团随风移动。噪声会和高度衰减相乘，在旋转后的雾体内部采样，周期为格子长度的 256 倍。

`SceneView3D.fog-volume-density-samples` 控制噪声密度积分，默认 32，有效值 8 到 64。采样只分配给视线穿过的雾段，每段至少一次，重叠雾共用预算。步长较大时会减弱高频细节。开启受光时，光照继续使用独立的 `fog-volume-samples` 预算。关闭噪声时，消光沿用均匀密度或高度线性过渡的解析积分；调整偏移可复用网格、实例数据和同一份阴影图。 [流动体积雾示例](../examples/puzzle3d/fog_noise.xr)

`ambient-occlusion: true;` 启用屏幕空间环境遮蔽，默认关闭。`ao-strength` 控制强度，范围 0 到 1，默认 0.8。`ao-distance` 是采样半径，默认 1 个世界单位。`ao-bias` 以世界单位抑制小尺度的自遮蔽，默认 0.025。遮蔽调暗接触区域的环境光和环境反射，直射光、自发光、天空和拾取保持原有规则。普通实体和 Alpha Mask 参与深度计算，`BLEND` 继续按自己的透明规则合成。屏幕空间估算使用可见深度，画面外和被遮住的几何只能通过场景原有的灯光与阴影体现。

`ao-sample-rate: int` 的 2、3、4 档分别为每个半分辨率像素提交 16、24、32 个采样候选，默认 2。`ao-dither: bool` 默认关闭，开启后使用固定的像素哈希打散采样角度和半径。`ao-softness: float` 范围 0–50，默认 0。大于 0 时做一次按深度加权的半分辨率滤波，避免跨背景和深度边缘混合。采样档和抖动变化时复用深度。柔化变化时复用原始遮蔽结果。强度变化时只更新合成。Rust 的 `occlusion_sample_slots` 和 `occlusion_softening_passes` 可以读取调度量。 [AO 质量示例](../examples/puzzle3d/occlusion.xr)

开启时，视口使用长宽减半的深度和遮蔽纹理，并按深度差插值，减少轮廓处的串色。灯光和强度变化复用遮蔽结果，半径或偏移变化复用相机深度。强度为 0、半径不大于偏移、没有环境光或没有可见接收面时跳过两个通道。支持透视、正交、HDR、MSAA 与加权透明。 [环境遮蔽示例](../examples/puzzle3d/occlusion.xr)

`scene-hdr: true;` 可以在没有环境探针时使用线性 HDR 渲染和色调映射。`scene-exposure` 默认 1，调节色调映射前的曝光。使用环境探针或开启有效的泛光时也会自动通过 HDR 通道。

`scene-tone-map` 接受 `SceneToneMap` 枚举，显式绑定会开启 HDR。默认 HDR 曲线是 `reinhard`，按最大通道压缩亮部以保留颜色比例。`linear` 应用曝光并裁到显示范围。`none` 直接输出场景颜色，跳过曝光和曲线。`aces` 使用 ACES 风格的拟合曲线，`hejl-dawson` 和 `filmic` 使用各自的电影曲线。`scene-white-point` 默认 11.2，只用于归一化 `filmic` 的白点。

`scene-brightness`、`scene-contrast` 和 `scene-saturation` 的范围都是 0 到 4，默认 1。它们依次调整最终显示颜色的亮度、以 18% 线性灰为中心的对比度，以及按 Rec. 709 亮度计算的饱和度。饱和度为 0 时输出灰度。HDR 视口在色调映射通道内完成调整，LDR 视口保持原有色彩空间。 [色调与颜色调整示例](../examples/puzzle3d/tone.xr)

`scene-lut: @image-url("models/grade.png");` 可为 HDR 或 LDR 视口添加调色表。使用宽 `N²`、高 `N` 的静态 PNG 横条，`N` 可取 2 到 64。每块内红色由左到右增加，绿色由上到下增加，蓝色从第一块到最后一块增加。`scene-lut-size` 默认为 0，从高度推导；显式值必须匹配 PNG。直接绑定的文件在处理资源时检查格式和尺寸，运行时动态提供的无效图片会沿用原画面。

`scene-lut-strength` 默认 1，范围 0 到 1，用于在原色与查表后的 sRGB 显示颜色间混合。查表在泛光、色调映射和颜色调整之后进行，用三线性插值平滑过渡。重复切换已缓存的图片或调整混合强度会复用 GPU 纹理，强度为 0 时跳过查表。 [LUT 调色示例](../examples/puzzle3d/lut.xr)

`scene-sharpness: float` 默认 0，范围 0 到 1。在采样解析和自定义效果之后、色调映射前，按相邻像素的覆盖率增强局部细节。它保留原有 alpha，透明像素不会参与邻域颜色平均。

`scene-vignette-strength: float` 默认 0，范围 0 到 1。`scene-vignette-radius: float` 默认 0.55，按视口中心到角落的距离归一化，半径以内保留原色。1 表示关闭暗角。`scene-vignette-color: color` 默认黑色，alpha 会乘入强度。暗角在调色之后混合颜色，透明背景仍可透出下方 2D 内容。

`scene-dithering: bool` 默认关闭。开启时，在 8 位视口输出量化前加入固定 4×4 有序抖动，幅度小于半个 8 位色阶，保留 alpha。浮点视口继续输出线性浮点值。三个效果与色调映射、泛光合成和 LUT 共用最终全屏通道。无需后处理的 LDR 视口沿用直接渲染路径。 [显示效果示例](../examples/puzzle3d/display_finish.xr)

**镜头光晕**

`lens-flare: true` 从可见的 HDR 亮部生成镜头鬼影和光环。开启有效的光晕会使用 HDR 中间颜色。光晕在线性空间与泛光相加，再进入色调映射、LUT 和显示调整。发光体被场景遮挡后，其光晕随之消失。

| 属性 | 含义与默认值 |
| --- | --- |
| `lens-flare-strength: float` | 合成强度，默认 0.65，范围 0–4。 |
| `lens-flare-threshold: float` | 亮度筛选的线性阈值，默认 1。 |
| `lens-flare-bloom-bias: float` | 非负值启用逐 RGB 通道筛选。各通道减去偏置后将负值归零。默认 −1，沿用亮度阈值。 |
| `lens-flare-bloom-scale: float` | 筛选后的线性增益，默认 1，范围 0–20。0 跳过光晕。 |
| `lens-flare-blur-levels: int` | 亮部滤波级数，默认 3，范围 1–6。 |
| `lens-flare-blur-amount: float` | 光晕生成后的模糊半径，以最终视口光栅像素计，范围 0–50。默认 0。 |
| `lens-flare-ghost-count: int` | 鬼影数量，默认 4，范围 0–20。 |
| `lens-flare-ghost-dispersal: float` | 鬼影沿光轴的间隔，默认 0.42，范围 0–5。 |
| `lens-flare-halo-width: float` | 光环半径，按视口高度归一化，默认 0.30，范围 0–1。 |
| `lens-flare-halo-strength: float` | 光环强度，默认 0.65，范围 0–2。 |
| `lens-flare-distortion: float` | 以亮部纹理像素表示的色散距离，默认 1，范围 0–20。 |
| `lens-flare-aspect-corrected: bool` | 对非方形画幅修正光环和星芒的比例，默认开启。 |
| `lens-flare-stretch-to-aspect: float` | 连续调节画幅校正，范围 0–1。省略时沿用 `lens-flare-aspect-corrected`。 |
| `lens-flare-rotation: float` | 星芒纹理绕视口中心的旋转角度，默认 0。 |
| `lens-flare-camera-direction: vector3d` | 将方向的偏航和俯仰加入星芒纹理旋转，默认沿 −Z。 |
| `lens-flare-apply-dirt-texture: bool`、`lens-flare-apply-starburst-texture: bool` | 独立控制已配置的两种纹理，默认启用。 |

`lens-flare-color-map`、`lens-flare-dirt-map`、`lens-flare-starburst-map` 可分别通过 `@image-url` 指定 PNG 图片。颜色表按到光轴的距离取中间一行，污渍贴图固定在视口坐标，星芒贴图跟随指定角度旋转。单张贴图的最大边长为 1024 像素。

光晕生成使用长宽各为视口四分之一的纹理。启用额外模糊时，水平与垂直滤波也在该分辨率完成。光晕和泛光的亮部提取及过滤设置一致时，共用同一份亮部纹理。

开启 `cache-rendering` 后，静态视口可以复用场景颜色和泛光。调整鬼影、光环、模糊、画幅校正或镜头纹理会复用原有亮部。修改筛选模式、偏置或增益时，只更新对应的亮部和光晕。调整非零合成强度只重做最终输出。 [镜头光晕示例](../examples/puzzle3d/lens_flare.xr)

**自定义后处理**

`scene-effect` 支持为一个 3D 视口运行全屏 WGSL 效果。用 `@shader-url` 引用相对于当前 `.xr` 文件的本地文件。编译器校验 WGSL 接口，构建时将源码嵌入应用，VS Code 预览会在着色器保存后刷新。Bazel 应用在 `xr_ui_library(assets = [...])` 中声明该文件。

```xr
SceneView3D {
    scene-effect <- @shader-url("effects/hologram.wgsl");
    scene-effect-depth <- true;
    scene-effect-strength <- 0.75;
}
```

定义 `fn scene_effect(uv: vec2<f32>) -> vec4<f32>`。输入 UV 的原点在视口左上角，返回直通 alpha 的线性 RGBA。颜色在采样解析之后、泛光和色调映射之前处理，混合时保留透明度。效果可调用以下函数。

| 函数 | 数据 |
| --- | --- |
| `scene_color(uv)` | 线性 RGBA，可读取相邻像素。 |
| `scene_depth(uv)` | GPU 深度缓冲中的归一化深度。默认近端为 0，远端和空白为 1。启用反向深度时近端为 1，远端和空白为 0。开启 `scene-effect-depth` 后保留深度，MSAA 下取最近的采样。 |
| `scene_surface(uv)` | 返回 `XrEffectSurface`，包含最近不透明表面的世界坐标 `position`、世界空间 `normal`、`roughness`、原始 `depth` 和 `valid`。 |
| `scene_size()` | 效果输出纹理的像素宽高。 |
| `scene_input_size()` | 当前通道读入的颜色纹理像素宽高。 |
| `scene_original_color(uv)` | 自定义效果开始前的线性 RGBA。 |
| `scene_effect_frame()` | 从 0 开始的视口效果帧序号，类型为 `u32`。 |
| `scene_effect_time()`、`scene_effect_delta_time()` | 从首次采样起的经过时间与距离上次采样的间隔，单位为秒。 |
| `scene_effect_parameters()` | 当前通道的三个浮点参数，默认全为 0。 |
| `scene_has_camera()` | 当前渲染阶段是否提供可逆的相机投影。 |
| `scene_view_matrix()` | 世界坐标到相机坐标的 `mat4x4<f32>` 矩阵。相机前方为局部 −Z。 |
| `scene_projection_matrix()`、`scene_inverse_projection_matrix()` | 相机坐标和齐次裁剪坐标之间的投影矩阵与逆矩阵。 |

未申请几何数据时，`scene_depth` 返回 1。`scene-effect-strength` 默认是 1，取值限制在 0 到 1，设为 0 时跳过效果。相同着色器和深度模式共享 GPU 管线。 [全息轮廓示例](../examples/puzzle3d/custom_effect.xr) · [WGSL](../examples/puzzle3d/effects/hologram.wgsl)

编译器从 `scene_effect` 出发检查 WGSL 调用链。调用 `scene_surface` 的效果共享一遍按需执行的表面捕获。该缓冲用当前相机在渲染栅格上单采样，屏蔽透明、透射和禁用深度的材质，保留 Alpha 裁切。法线和粗糙度来自材质求值，深度包含蒙皮、形变和顶点程序的结果。同一通道调用 `scene_depth` 时读取匹配的捕获深度。效果缩小分辨率后仍通过视口 UV 读取表面。无表面时 `valid` 为 false、深度为 1。 [表面检查示例](../examples/puzzle3d/effect_surface.xr) · [WGSL 检查函数](../examples/puzzle3d/effects/effect_surface_inspect.wgsl)

在 WGSL 中用 `scene_projection_matrix() * scene_view_matrix() * vec4(world, 1.0)` 把世界点投影到裁剪空间。除以 `w` 后，NDC 的 Y 轴向上，深度范围为 0 到 1。矩阵使用本阶段绘制所用的镜头，包含反向深度、自定义投影、捕获中的视口映射和时域采样偏移。主视口效果读取主相机，具名捕获里的效果读取捕获相机。采样其他捕获的深度时，用 `scene_buffer_world_position(index, uv)` 按深度生产相机重建世界坐标。没有可用相机时 `scene_has_camera()` 返回 `false`，矩阵为单位矩阵。只读矩阵不需要生成深度或材质附件。可运行 `bazel run //examples/puzzle3d:play_custom_camera -- --effect-camera`，查看两个相机各自投影的十字标记。 [相机效果示例](../examples/puzzle3d/effect_camera.xr) · [WGSL](../examples/puzzle3d/effects/effect_camera.wgsl)

需要控制效果四边形的位置或传递逐顶点数据时，可在同一 WGSL 文件中定义顶点函数。它接收默认的齐次裁剪位置与 0–1 UV，返回自定义的 `XrEffectVertex`。结构体必须保留 `@builtin(position) position: vec4<f32>`，可用 WGSL 的 `@location` 和 `@interpolate` 添加插值字段。此时片元函数接收该结构体。

```wgsl
struct XrEffectVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) sample_uv: vec2<f32>,
}

fn scene_effect_vertex(position: vec4<f32>, uv: vec2<f32>) -> XrEffectVertex {
    return XrEffectVertex(position, vec2(1.0 - uv.x, uv.y));
}

fn scene_effect(vertex: XrEffectVertex) -> vec4<f32> {
    return scene_color(vertex.sample_uv);
}
```

顶点函数可读取尺寸、效果参数、相机矩阵和可在 WGSL 顶点阶段采样的输入。效果输出中，四边形未覆盖的区域为透明。只定义 `scene_effect(uv: vec2<f32>)` 时沿用全屏绘制。两种写法都可用于视口、具名捕获和多通道效果。运行 `bazel run //examples/puzzle3d:play_custom_effect -- --effect-vertex`，可移动左边画面的四边形，对照右边由另一相机绘制的捕获。 [顶点效果示例](../examples/puzzle3d/effect_vertex.xr) · [WGSL](../examples/puzzle3d/effects/effect_vertex.wgsl)

WGSL 可声明 `EffectUniforms` 结构体并用 `effect_uniforms()` 读取按名称绑定的参数。单效果用 `scene-effect-uniforms`，效果链和具名捕获用各通道的 `uniforms` 字段。两处均接受任意记录类型，WGSL 的下划线对应 .xr 字段名中的连字符。支持布尔、整数、浮点、点、向量、颜色、四元数及 `transform2d`，颜色通道转换为线性 RGB，保留原来的 alpha。未提供的字段为零。编译器和 VS Code 能静态确定对应着色器时会诊断类型不匹配。修改 .xr 绑定或保存被引用的 .wgsl 后，编辑器会重新检查。对于动态选择的着色器，渲染时检查类型并跳过错误的通道。更新参数可复用现有着色器管线，顶点与片元函数都能读取同一组参数。 [命名参数示例](../examples/puzzle3d/effect_uniforms.xr) · [WGSL](../examples/puzzle3d/effects/effect_uniforms.wgsl)

效果时钟按视口保存。一帧中，主视口和执行中的具名捕获共享帧序号、时间及间隔。顶点和片元函数都可读取。每次成功提交的效果帧只推进一次，复用视口缓存时沿用已有画面。设置 `scene-effect-animate: true` 会为实际绘制的时间效果请求连续帧，即使效果只读取帧序号而不使用历史纹理。切换 `scene-effect-history-revision` 后，下一次绘制从零开始。保留的时钟状态与视口身份绑定，长时间未参与渲染时可回收。运行 `bazel run //examples/puzzle3d:play_custom_effect -- --effect-clock` 可对照主视口、具名捕获和独立视口。 [效果时钟示例](../examples/puzzle3d/effect_clock.xr)

`scene-effects` 接收记录列表，按列表顺序执行。首通道的 `scene_color` 读取场景，后续通道读取上一个实际执行的输出。记录名可自定义，`shader: string` 必填。可选的 `strength: float` 和 `depth: bool` 对应单效果的混合强度和深度开关，`parameters: vector3d` 将绑定值传给 WGSL。`scale: float` 默认为 1，限制在 0.25 到 1，按视口纹理宽高缩放并向上取整。强度为 0 的记录会跳过。视口绑定 `scene-effects` 时，以此列表决定执行内容。

```xr
struct BlurPass { shader: string, scale: float, parameters: vector3d }

export component FilteredView inherits SceneView3D {
    scene-effects <- [
        BlurPass { shader: @shader-url("effects/blur.wgsl"), scale: 0.5, parameters: Vector3D.new(8, 0, 0) },
        BlurPass { shader: @shader-url("effects/blur.wgsl"), scale: 0.5, parameters: Vector3D.new(0, 4, 0) },
        BlurPass { shader: @shader-url("effects/halo.wgsl"), scale: 1, parameters: Vector3D.new(0, 0, 0) }
    ];
}
```

同尺寸的连续通道交替复用中间纹理。最后一个通道以低分辨率输出时，最终合成会做线性采样。示例先用两张半分辨率纹理做横向、纵向模糊，再合回清晰的原始场景。 [多阶段效果示例](../examples/puzzle3d/effect_chain.xr)

`output: string` 可以为当前通道的颜色纹理命名。`input: string` 指定 `scene_color(uv)` 和 `scene_input_size()` 使用的主输入。空名字沿用上一步，指定的名字没有可用输出时使用原始场景。通过 `buffers: [BufferInput]` 可以为着色器额外提供中间纹理，`BufferInput` 是任意带 `name: string` 字段的记录。着色器按列表下标从 0 开始访问前 8 个绑定。

```xr
struct BufferInput { name: string }
struct Pass { shader: string, input: string, output: string, buffers: [BufferInput] }

export component NamedView inherits SceneView3D {
    scene-effects <- [
        Pass { shader: @shader-url("effects/grade.wgsl"), input: "", output: "accent", buffers: [] },
        Pass { shader: @shader-url("effects/blur.wgsl"), input: "accent", output: "soft", buffers: [] },
        Pass {
            shader: @shader-url("effects/named_composite.wgsl"), input: "accent", output: "",
            buffers: [BufferInput { name: "soft" }, BufferInput { name: "accent" }]
        }
    ];
}
```

WGSL 通过 `scene_buffer_color(index, uv)` 读取颜色，通过 `scene_buffer_size(index)` 查询物理像素尺寸，通过 `scene_has_buffer(index)` 判断纹理是否可用。缺失的额外输入返回零尺寸和透明色。默认读取当前帧较早通道的输出。同名输出更新该名字，合成前会根据最后一次读取保留所需的纹理，之后可复用。 [命名纹理示例](../examples/puzzle3d/named_effect_buffers.xr)

**纹理格式与采样**

通道的 `output-format: string` 选择输出格式，默认 `"rgba16f"`。颜色和混合使用线性 RGBA。单通道和双通道适合遮罩、距离场和其他数据，分别把 WGSL 返回值的 `r` 和 `rg` 原样写入可用通道，采样时缺少的颜色分量为 0，alpha 为 1。把数据纹理用于可见合成时，可以在最后一个通道转换成 RGBA。

| 格式 | 每像素数据 | 用途 |
| --- | --- | --- |
| `r8`、`rg8` | 1 或 2 字节 | 归一化到 0 至 1 的遮罩和数据 |
| `r16f`、`rg16f` | 2 或 4 字节 | 可保存负值和超出 1 的浮点数据 |
| `rgba8`、`rgba16f` | 4 或 8 字节 | 线性颜色与 alpha。`rgba16f` 保留 HDR 高光 |

额外输入记录可带 `filter: string`、`wrap-u: string` 和 `wrap-v: string`。过滤可选 `"linear"` 或 `"nearest"`，两个方向的寻址各自可选 `"clamp"`、`"repeat"` 或 `"mirror"`。默认是线性过滤和边缘扩展。采样设置属于读取方，同一张纹理在一个通道中绑定两次时可以分别设置。改变采样选项会复用已分配的纹理和着色器管线。 [采样对照示例](../examples/puzzle3d/effect_buffer_formats.xr)

**文件贴图和实时二维输入**

`buffers` 的记录可以通过 `texture: string` 绑定 `@texture-url` 读入的 PNG、JPEG 或静态 WebP，也可以通过 `item: string` 引用当前窗口里声明了 `texture-source` 的二维矩形。文件贴图用 `color-space: "srgb"`（默认）解释颜色，也可用 `"linear"` 按线性数据读取。在 Bazel 中将文件加入 `xr_ui_library` 的资源清单。

```xr
struct TextureInput { texture: string, item: string, color-space: string, enabled: bool }
struct Effect { shader: string, buffers: [TextureInput] }

export component BufferView inherits SceneView3D {
    scene-effects <- [
        Effect {
            shader: @shader-url("effects/texture_inputs.wgsl"),
            buffers: [
                TextureInput { texture: @texture-url("models/channel-swatch.png"), item: "",
                    color-space: "linear", enabled: true },
                TextureInput { texture: "", item: "live-swatch", color-space: "", enabled: true }
            ]
        }
    ];
}
```

一个输入选用非空的 `capture`、`texture`、`item` 或 `name`，优先级按此顺序。可选的 `enabled: bool` 默认开启，关闭或资源缺失时按缺失输入处理。WGSL 沿用相同的 `scene_buffer_color` 和 `scene_has_buffer`，读取结果为线性 RGB 和直通 alpha。文件贴图可以与模型材质共享 GPU 上传。二维输入沿用 `texture-source` 的离屏捕获与缓存，源内容更新会使引用它的视口重绘。 [文件与二维输入示例](../examples/puzzle3d/effect_texture_inputs.xr)

后处理的 `buffers` 可混合使用二维贴图和 KTX/KTX2 立方体贴图。对立方体槽位用 `scene_has_cubemap(index)`、`scene_buffer_cubemap(index, direction)` 和 `scene_buffer_cubemap_lod(index, direction, lod)`。立方体按文件的颜色空间转换成线性 RGBA16F，保留原始分辨率、直通 alpha 和文件自带的 mip 层。一次上传供使用同一资源的材质和后处理共享。有效输入使用六个正方形面，支持非块压缩的 RGB(A) 色彩格式，KTX2 可使用 ZLIB 数据。 [带多层 mip 的立方体示例](../examples/puzzle3d/shader_cubemap.xr)

**命名场景捕获**

`SceneView3D.scene-captures` 接受记录列表。每条记录用 `name: string` 命名，可选 `camera: string`、`layers: int`、`scale: float`、`background: color` 和 `enabled: bool`。相机默认使用当前视口相机。指定相机时可以使用模型 ID 或导入相机路径。图层默认使用所选相机的掩码，也可以显式选取主视口以外的图层。`scale` 默认 1，范围为 0.25 到 1。固定宽高比的相机按有效画幅输出。背景默认透明，`enabled` 默认开启。

```xr
struct Feed { name: string, camera: string, layers: int, scale: float }
struct FeedInput { capture: string }
struct FeedEffect { shader: string, buffers: [FeedInput] }

export component CameraFeedView inherits SceneView3D {
    scene-captures <- [Feed { name: "detail", camera: "side-eye", layers: 2, scale: 0.5 }];
    scene-effects <- [
        FeedEffect {
            shader: @shader-url("effects/scene_capture_display.wgsl"),
            buffers: [FeedInput { capture: "detail" }]
        }
    ];
}
```

捕获默认以单采样渲染线性 HDR 颜色，采用所选相机下的材质、光照和透明合成。后处理通过 `scene_buffer_color`、`scene_buffer_size` 和 `scene_has_buffer` 读取画面。禁用的捕获、缺失的名称或找不到的相机返回缺失输入。仅活跃通道引用的画面发出绘制，相同相机、图层、尺寸和背景的画面共用纹理。捕获输入稳定时，改变后处理参数可以复用上一帧的画面。 [多相机示例](../examples/puzzle3d/scene_capture.xr)

同一个捕获可供材质与后处理读取。材质在 `shader-textures` 的记录里设置 `capture`，WGSL 用 `material_has_texture`、`material_texture_size` 和 `material_texture` 查询和采样。运行时按参与图层、所选 LOD 和可用纹理槽位解析材质依赖，先渲染生产方，再渲染依赖它的捕获。配置相同的别名共享一张纹理。捕获内容更新时可以保留分配和材质绑定，读取它的下游捕获按内容版本失效。依赖环内的输入按缺失纹理处理，包括捕获自己的别名。场景反射探针也可以读取这些纹理。 [材质与后处理共享示例](../examples/puzzle3d/capture_material.xr)

捕获输入可用 `attachment: string` 选附件，默认是 `"color"`。材质和后处理用各自的现有纹理查询函数读取。

| 附件 | 数据 |
| --- | --- |
| `color` | 线性 HDR 颜色和 alpha。 |
| `depth` | `R32Float` 的 R 通道保存相机设备深度。普通深度从近端 0 到远端 1，反向深度从近端 1 到远端 0。使用最近邻取样。 |
| `normal-roughness` | `RGBA16Float` 的 RGB 保存带符号的世界空间法线，A 保存材质粗糙度。背景为零向量，数据使用直通编码。 |
| `base-color-metalness` | `RGBA16Float` 的 RGB 保存直通的线性基础色，A 保存金属度。 |
| `emissive-occlusion` | `RGBA16Float` 的 RGB 保存线性 HDR 发光，A 保存材质遮蔽系数。无材质遮蔽贴图时表面的 A 为 1。 |

同一相机、图层和尺寸的单采样几何附件可在一遍绘制里输出，按实际读取分配纹理。光照后的 `color` 由单独阶段生成。几何阶段遵守 Alpha 裁切，采集最近的写深度不透明表面，应用网格形变、纹理通道和 `scene_material` 修改。利用几何附件实现延迟光照时，只移动后处理的光源不会使几何捕获失效。材质在读取其他捕获附件时也参与依赖排序。 [深度与法线示例](../examples/puzzle3d/capture_attachments.xr) · [自定义延迟光照](../examples/puzzle3d/capture_material_channels.xr)

从 `depth` 附件重建世界坐标时，后处理可调用 `scene_buffer_world_position(index, uv)`，材质片元函数可调用 `material_texture_world_position(index, uv)`。两者都返回 `XrCapturePosition` 的 `position: vec3<f32>` 与 `valid: bool`。引擎用该深度附件的相机矩阵和所采像素的中心执行反投影，支持正交和透视，包括偏轴视锥。远端背景、缺失输入、无反矩阵的相机和其他附件类型会返回无效位置。只有调用链使用重建函数时才为程序绑定相机矩阵。相同投影表可在材质和后处理之间复用。 [双相机反投影示例](../examples/puzzle3d/capture_positions.xr)

探针需要的命名画面会在立方体捕获前准备，后处理可以读取同一份输出。这个阶段使用静态环境光和全景探针，场景立方体在之后发布。`on-change` 探针追踪这些输入的内容版本，`first-frame` 使用已提交的立方体，直到 `capture-revision` 等捕获设置更新。读实时画面的探针会在同一帧绘制六个方向，分帧配置将预滤波分散到后续帧。所有面完成后一起发布。 [探针与画面依赖示例](../examples/puzzle3d/probe_capture_feed.xr)

**在主视口合成捕获颜色与深度**

`scene-color-capture: string` 和 `scene-depth-capture: string` 分别引用同一 `SceneView3D` 的 `scene-captures` 名称。两项可以独立设置，默认空字符串。颜色和深度在主视口的不透明几何通道里通过一次全屏绘制载入。主视口后续的不透明、透明和粒子绘制用同一个深度缓冲。

```xr
SceneView3D {
    camera <- "eye";
    layer-mask <- 1;
    scene-captures <- [
        Feed { name: "surface", camera: "eye", layers: 2 },
        Feed { name: "lighting", camera: "eye", layers: 4 },
    ];
    scene-color-capture <- "lighting";
    scene-depth-capture <- "surface";
}
```

例子把表面数据放在图层 2，让图层 4 的材质从中计算延迟光照，再用图层 1 绘制前向玻璃。导入的深度按像素参与硬件深度测试，落在捕获表面后方的玻璃会被遮挡。没有声明 `scene-depth-capture` 时会单独合成颜色。缺失或禁用的捕获会跳过，相机投影不一致时跳过深度导入。需要对齐遮挡边缘时，颜色与深度捕获应使用相同相机和分辨率。 [延迟光照与前向透明混合示例](../examples/puzzle3d/capture_composite.xr)

**以自定义通道生成视口**

设置 `render-overrides: "disable-internal-passes";` 后，可用命名捕获和 WGSL 效果生成完整的视口画面。默认值 `"none"` 使用普通视口管线。自定义模式根据 `scene-color-capture` 和效果输入调度捕获及其依赖，直接以选中的颜色纹理作为效果链的初始输入。有名称的捕获可以按各自的相机、图层、附件、管线状态和材质绘制。没有选中的颜色捕获时，效果读取透明输入。没有颜色输入和效果时视口透明。

`SceneView3D.render-models` 可在普通视口管线中筛选绘制的模型。记录可声明 `include: [string]`、`exclude: [string]` 和 `recursive: bool`，沿用捕获的名称、稳定节点引用和子树选择语义。主通道的绘制、深度预处理、阴影、`Item2D` 遮挡和交互贴图输入共用筛选结果。移除交互贴图的最后一个面片后，该来源会失去视口输入，进行中的程序触点会取消。VS Code 可补全本视口的声明式节点路径，并从字符串跳到节点定义。命名捕获、独立反射探针、粒子和 `hit`、`ray-hit` 等普通几何查询各自使用对应的场景输入。 [可见模型与输入示例](../examples/puzzle3d/filtered_viewport_input.xr)

`SceneView3D.input-capture: string` 为视口指定负责输入的本地具名捕获。把它设为 `scene-color-capture` 同一个名称，可在显示副相机时按实际构图操作 `Item2D` 和交互贴图。输入使用该捕获主绘制阶段的相机、图层、模型筛选和绘制类别，屏幕命中还应用捕获的裁剪区域。互动画面由应用做多路合成时，也可以显式指定其中负责输入的一路。空字符串沿用主视口，指定的捕获缺失或停用时，该输入路由关闭。`hit-item`、`ray-hit-item` 和预览点选也使用这条路由。 [副相机交互示例](../examples/puzzle3d/capture_input.xr)

将一个模型从主通道排除后，可以在命名捕获中用自定义材质绘制它，再通过 `scene-color-capture` 和 `scene-depth-capture` 合成进原视口。在相机投影匹配时，原场景和自定义几何可以互相遮挡。主通道复用原有的实例顺序和缓冲区，筛选变化只更新可见性掩码。运行 `bazel run //examples/puzzle3d:play_capture_model_outline -- --route`，可以切换前方模型的绘制通道和深度共享。 [模型分流示例](../examples/puzzle3d/capture_model_outline.xr)

自定义模式跳过内置主场景绘制、实时反射探针更新、视口抗锯齿和环境后处理。效果可以通过 `buffers` 读取显式的颜色、深度及其他附件，最终结果按 `render-format` 输出，继续支持命名纹理、按需显示和静态视口缓存。场景查询和拾取使用声明的模型与相机。 [自定义管线示例](../examples/puzzle3d/custom_pipeline.xr)

**串联命名颜色捕获**

`scene-captures` 的记录还可以声明 `color-source: string` 和 `depth-source: string`，两项都可以留空。颜色捕获可以载入上游颜色。颜色、法线、材质数据和深度捕获都可以载入匹配投影的上游深度，再按当前记录的 `layers` 绘制。硬件深度测试会让被上游遮挡的片元保持未写入。导出下游深度时，未被当前几何覆盖的像素沿用源深度及其清除标记。`renderables: "none"` 可以单独转发深度。

```xr
struct Feed {
    name: string, camera: string, layers: int, color-source: string, depth-source: string,
}

SceneView3D {
    camera: "eye";
    layer-mask: 0;
    scene-captures: [
        Feed { name: "forward", camera: "eye", layers: 1,
            color-source: "lighting", depth-source: "surface" },
        Feed { name: "lighting", camera: "eye", layers: 4, color-source: "", depth-source: "" },
        Feed { name: "surface", camera: "eye", layers: 2, color-source: "", depth-source: "" },
    ];
    scene-color-capture: "forward";
}
```

引擎根据引用确定执行顺序，只生成可达的附件。循环内部的引用按缺失输入处理，投影不匹配的深度也会跳过。引用同一个深度源且设备预算允许时，`combine-attachments: true` 可以让颜色、几何和材质数据共用一次深度装载和几何绘制。上游内容更新时，下游通过内容版本重新绘制，可沿用已有纹理分配。 [离屏合成示例](../examples/puzzle3d/capture_composite.xr) · [共享深度用例](../tests/published_capture.xr)

**在同一捕获上执行多个绘制阶段**

捕获记录可声明 `subpasses: [record]`。先绘制父捕获，再按列表顺序执行最多 32 条子通道。设父级的 `renderables: "none"` 可让父级只初始化目标或导入上游数据。每个子通道可声明 `layers: int`、`renderables: string`、`pipeline-state: record`、`override-material`、`material-mode: string` 和 `enabled: bool`。省略图层时继承父级，管线状态按各子通道自身配置。

| `material-mode` | 子通道的材质来源 |
| --- | --- |
| `inherit` | 优先使用局部 `override-material`，其次使用父级覆盖材质，最后使用模型材质。沿用父级的 `augment-shader`。省略字段或传入其他值时采用这个模式。 |
| `original` | 直接使用模型材质，忽略捕获覆盖材质和父级 `augment-shader`。 |
| `override` | 只读取局部 `override-material`，省略、禁用或传入空快照时回退到模型材质。跳过父级的 `augment-shader`。 |
| `augment` | 基于模型原材质求值，再用子通道的 `augment-shader` 生成数据附件。每个子通道拥有自己的 `augment-parameters` 和 `augment-textures`。 |

各阶段共享父捕获的相机、视口、裁剪和颜色、深度、模板附件。默认在首个阶段清除附件，后续阶段直接加载前面留下的像素和遮罩。后处理及 mip 生成读取所有阶段完成后的颜色。命名的深度和表面数据取自允许写入深度的不透明阶段，供后续通道继续读取。捕获输入稳定时复用整组输出，修改阶段状态时复用已有附件分配。Rust 的 `scene_capture_subpasses` 统计实际执行的附加阶段。 [共享深度与模板示例](../examples/puzzle3d/capture_subpasses.xr)

捕获记录可以用 `preserve-color: bool` 保留上次绘制的颜色及材质附件，用 `preserve-depth-stencil: bool` 保留测试用深度、模板和已输出的深度图。两项默认关闭。启用后，第一次绘制仍清除目标，下一次有变化时会在已有内容上绘制。后处理从保留的原始颜色重新计算输出。每个捕获名独立保留，静止场景继续复用输出。改变 `attachment-reset-revision: int` 会在下一次捕获时清除保留内容。尺寸、投影、附件配置变化或缓存回收也会清除。显式声明的颜色、深度或模板输入仍按捕获通道的规则应用。打开示例，切换「留颜色」后点「移动」可观察累积绘制，再点「清历史」初始化附件。 [跨帧捕获示例](../examples/puzzle3d/capture_subpasses.xr)

设置 `discard-depth-stencil: true` 可在捕获的最后一次深度模板测试后放弃写回临时硬件附件。前面的子通道仍可读写同一缓冲，已发布的深度数据继续可读。跨帧保留、对外发布或借用的模板，以及需要原生扩展继续访问深度的捕获，沿用存储策略。静止帧仍可复用已有颜色输出。 [临时深度与模板示例](../examples/puzzle3d/capture_input.xr)

与 `combine-attachments: true` 一起使用时，兼容的不透明阶段在一次绘制中写出颜色和几何附件。父级可以用 `renderables: "none"` 只初始化目标。明确设置 `depth-write: false` 且只读模板的子通道仍可使用同一个深度和模板缓冲来绘制颜色，几何附件保留前面阶段写出的值。如果纯颜色子通道可能修改模板、附件依赖互相冲突或设备预算不足，系统会分别执行颜色和几何捕获。示例的 **合并／分开** 按钮同时启用下游深度读取，可在 3D Stats 中观察捕获次数。 [逐附件混合示例](../examples/puzzle3d/capture_attachment_blends.xr)

捕获记录可用 `skybox: bool` 控制这个通道的天空背景，省略时继承视口的 `environment-skybox`。设置 `skybox: true` 和 `renderables: "none"` 可单独输出天空，用作下游颜色输入。天空使用视口的独立天空盒来源和方向，可沿用环境贴图。开启天空背景时，颜色与几何输出分别执行。 [天空盒示例](../examples/puzzle3d/skybox.xr)

捕获或子通道可以使用 `renderables: "skybox"` 主动绘制天空盒。把它放在不透明阶段之后时，天空默认只填充深度仍等于捕获清除值的像素。它应用当前捕获的裁剪和阶段的模板测试，并保留深度与模板内容。显式天空阶段使用与普通天空盒相同的来源。子通道含有已启用的天空阶段时，父级省略 `skybox` 会让天空只在指定阶段绘制。 [指定天空绘制顺序的示例](../examples/puzzle3d/capture_input.xr)

**用 WGSL 处理命名捕获**

捕获记录可声明 `render-extensions: [string]` 和可选的 `render-extension-revision: int`。扩展先绘制具名颜色附件，再进入该捕获的 `effects` 和 mip 生成。回调的 `frame.capture_name` 标明当前捕获，`frame.viewport_id` 仍标明生产视口。可以用 `renderables: "none"` 让扩展单独生产颜色。具名颜色附件沿用 `capture:`、`color-source`、材质和效果的读取方式。

```xr
struct NativeFeed { name: string, renderables: string, render-extensions: [string] }

SceneView3D {
    render-overrides: "disable-internal-passes";
    scene-captures: [NativeFeed {
        name: "custom", renderables: "none", render-extensions: ["app/terrain"],
    }];
    scene-color-capture: "custom";
}
```


仅有消费者的捕获才运行扩展。宿主调用注册句柄的 `invalidate()` 或从回调调用 `frame.request_redraw()` 时，对应捕获可以按需更新。声明扩展的颜色通道独立绘制，深度、法线和材质数据附件继续用各自的几何通道。 [原生具名捕获用例](../tests/published_capture.xr)

捕获记录可声明 `effects`，使用和 `scene-effects` 相同的效果记录及 `scene_effect(uv)` 接口。效果链读取该通道的颜色和声明的缓冲，最后一个效果的结果成为同名捕获的 `color` 附件，可供 `capture:`、`color-source`、材质或视口后续效果引用。通过 `buffers` 可以读取其他捕获的深度和材质附件，仍沿用生产相机的坐标信息。

```xr
struct Pass { shader: string }
struct Feed { name: string, renderables: string, color-source: string, effects: [Pass] }

SceneView3D {
    scene-captures: [
        Feed { name: "input", renderables: "opaque", color-source: "", effects: [] },
        Feed { name: "filtered", renderables: "none", color-source: "input",
            effects: [Pass { shader: @shader-url("filter.wgsl") }] },
    ];
    scene-color-capture: "filtered";
}
```

`renderables: "none"` 配合透明背景时，纯效果通道可以直接读取 `color-source`，省去一次场景输入绘制。尺寸与格式匹配时，终端效果直接写入捕获附件。依赖、效果参数和尺寸参与缓存判定，静止时复用上一次结果。每个命名捕获有独立的历史缓冲，第一次被消费时从空白开始。默认在捕获重绘时推进；生产视口设置 `scene-effect-animate: true` 后，有消费者的历史捕获会请求下一帧，包括 `texture-only` 视口导出的附件。同一帧内多个消费者共用一次历史更新。修改生产视口的 `scene-effect-history-revision` 会清空历史后再绘制。窗口启用局部重绘时，直接显示这些附件的图片会按实际更新的附件计算重绘区域。 [全屏效果与几何效果用例](../tests/published_capture.xr)

**过滤捕获阶段的几何**

捕获记录可用 `renderables: string` 与 `layers` 一起选择要绘制的内容。默认 `"all"` 绘制全部类型。`"opaque"` 选择不透明和 Alpha 裁切材质。`"transparent"` 选择混合材质、广告牌粒子和淡入淡出的模型粒子。`"none"` 保留背景和上游输入，用作纯合成阶段。

`"all-3d"` 选择三维模型和粒子，`"transparent-3d"` 选择其中的透明绘制。用 `"item2d"` 可以单独绘制该阶段选中的面板。例如先由父捕获绘制 `"all-3d"`，再由子通道按共享的深度、模板和裁剪绘制 `"item2d"`。独立的 `"item2d"` 捕获还可用作 `input-capture`。在视口启用 `texture-input`，并在面板启用 `controller-input` 后，可以用 `hit-item` 查询该面板。 [独立面板通道示例](../examples/puzzle3d/capture_input.xr)

过滤发生在材质子网格级别，同一个 glTF 模型可以分到不同阶段。被排除的材质不会触发它引用的命名捕获。深度、法线等几何附件取不透明与裁切表面。使用默认清除值时，设置 `"transparent"` 或 `"none"` 的捕获提供颜色附件。自定义深度清除值还可生成常量深度。

捕获和子通道也可以用 `models` 记录按模型 `id` 选择。可选的 `include: [string]` 列出要绘制的模型，空列表选择全部。可选的 `exclude: [string]` 再移除指定模型。选择同时受图层和 `renderables` 约束。指定非空的 `include` 时，只绘制模型，粒子仍可在其他通道绘制。匹配该 ID 的实例和已选 LOD 也随模型进入捕获。

可选的 `models.recursive: bool` 默认关闭。开启后，`include` 和 `exclude` 按已解析的 `parent` 层级扩展到匹配节点的所有后代，排除优先。空的分组节点也可作为子树选择入口。用 `Scene3D.combine` 组合多个场景时，每个场景的匹配分支沿自身层级展开。

`include` 和 `exclude` 也接受 `view.pick-node(point)` 或 `Scene3D.node-reference(scene, row)` 返回的稳定节点引用。同名的 `Repeater3D` 委托可以分别选中，重排后引用继续指向原来的节点。开启 `recursive` 会随该节点选中其后代。同一个源节点上的 GPU 实例共享节点引用。引用为空、目标已卸载或解析有歧义时，该项匹配不到模型。保留仅含旧引用的 `include` 会让捕获在目标移除后只留下背景。 [委托重排示例](../examples/puzzle3d/repeater3d.xr) · [加载器切换示例](../examples/puzzle3d/loader3d.xr)

`models.scale: float` 为捕获中每个匹配网格的局部原点应用统一缩放。默认值为 1，有效范围为 0.0001 到 200。子通道省略 `models` 时继承父记录，声明该字段时使用子通道自己的选择和缩放。不同通道复用网格顶点流，缩放只改变本通道的实例变换。可以先用原尺寸写模板，再绘制扩大的同一模型，并用模板保留外侧轮廓。运行 `bazel run //examples/puzzle3d:play_capture_model_outline`，切换左右分组或开启、关闭递归选择。 [子树描边示例](../examples/puzzle3d/capture_model_outline.xr)

**覆盖捕获阶段的材质**

父捕获和子通道的 `override-material` 都接受材质记录或 `meshmaterial3d`。记录从默认材质开始应用字段，支持基础色、透明模式、贴图、`material-shader` 和 `shader-textures`。可以直接传入 `Scene3D.material(...)`、`Scene3D.mesh-material(...)` 或 `Scene3D.with-material(...)` 返回的快照。运行 `bazel run //examples/puzzle3d:play_capture_subpasses -- --materials` 可观察有效覆盖、原材质与继承三种效果。 [材质模式示例](../examples/puzzle3d/capture_subpasses.xr)

捕获先按图层和原材质筛选子网格，再应用覆盖记录。例如，`renderables: "transparent"` 可以选中透明子网格，随后用不透明材质绘制遮罩。绘制继续使用原顶点流、骨骼和形变数据。覆盖材质自己的透明模式与深度设置决定颜色阶段如何提交。几何附件按覆盖后的不透明表面生成。自定义片元着色器可以通过 `shader-textures` 引用其他命名捕获，引擎仅调度该阶段实际使用的材质输入。

```xr
struct MaskStyle { enabled: bool, base-color: color, unlit: bool, alpha-mode: string }
struct Feed {
    name: string, layers: int, renderables: string, override-material: MaskStyle,
}

SceneView3D {
    scene-captures: [
        Feed { name: "mask", layers: 1, renderables: "transparent",
            override-material: MaskStyle {
                enabled: true, base-color: #fff, unlit: true, alpha-mode: "opaque",
            } },
    ];
    scene-color-capture: "mask";
}
```

**配置捕获阶段的管线状态**

捕获记录可声明 `pipeline-state`。可选的 `enabled: bool` 控制整条记录，未指定的字段沿用材质行为。记录中的深度和剔除设置用于捕获实际绘制的网格与粒子，输入的颜色和深度按捕获自身的合成规则载入。

| 字段 | 含义 |
| --- | --- |
| `depth-test: bool` | 设为 `false` 时深度比较总是通过。深度测试与写入可以独立控制。 |
| `depth-compare: string` | `material`、`never`、`less`、`less-equal`、`equal`、`not-equal`、`greater-equal`、`greater`、`always`。导入深度后可用 `greater` 选出上游表面背后的片元。 |
| `depth-write: bool` | 显式指定捕获几何是否写深度。关闭写入时仍然可以测试导入的深度，该捕获的 `depth` 附件按缺失输入处理。 |
| `cull-mode: string` | `material`、`back`、`front`、`none`。 |
| `polygon-mode: string` | `fill` 填充三角形，`line` 绘制三角形边缘。默认 `fill`。 |
| `blend-mode: string` | `material`、`replace`、`source-over`、`additive`、`multiply`、`screen`。这些设置直接作用于颜色输出，几何数据附件按数值写入。 |
| `viewport: Bounds` | 将相机画面映射到捕获纹理的指定区域。 |
| `scissor: Bounds` | 把网格与粒子的写入限制在指定区域。 |

矩形记录可自定义名称。它需要 `x`、`y`、`width` 和 `height` 四个 `float` 字段，可选 `enabled: bool`。坐标以纹理左上角为原点，纹理宽和高各对应 1。矩形与纹理求交，裁剪还会和视口求交。空裁剪跳过几何绘制，背景和上游颜色仍覆盖整张纹理。

命名深度使用映射后的投影重建世界坐标。导入深度时，来源与消费方的相机和视口映射需要匹配。裁剪范围可以不同。移动矩形复用捕获纹理和 GPU 管线。

显式指定比较或写入时，捕获跳过材质的深度预处理，在颜色通道里执行给定的深度状态。显式混合或强制写深度启用直接透明绘制。透明网格按深度排序，模型粒子和广告牌可通过 `particle-sort-mode` 对粒子批次排序。

```xr
struct GlassState { depth-test: bool, depth-write: bool, blend-mode: string }
struct Feed { name: string, layers: int, pipeline-state: GlassState }

SceneView3D {
    scene-captures: [
        Feed { name: "overlay", layers: 4, pipeline-state: GlassState {
            depth-test: false, depth-write: false, blend-mode: "source-over",
        } },
    ];
    scene-color-capture: "overlay";
}
```

**选择捕获颜色格式**

捕获记录可用 `color-format: string` 选择主颜色附件的存储格式。默认是 `"rgba16f"`。所有格式直接存储场景线性值，可通过 `scene-color-capture`、`color-source`、材质着色器和效果读取。

| 格式 | 通道 | 每像素 |
| --- | --- | ---: |
| `"rgba32f"` | RGBA，32 位浮点 | 16 字节 |
| `"rgba16f"` | RGBA，16 位浮点 | 8 字节 |
| `"rgba8"` | RGBA，8 位归一化 | 4 字节 |
| `"rg32f"` | RG，32 位浮点 | 8 字节 |
| `"rg16f"` | RG，16 位浮点 | 4 字节 |
| `"rg8"` | RG，8 位归一化 | 2 字节 |
| `"r32f"` | R，32 位浮点 | 4 字节 |
| `"r16f"` | R，16 位浮点 | 2 字节 |
| `"r16"` | R，16 位归一化 | 2 字节 |
| `"r8"` | R，8 位归一化 | 1 字节 |

归一化格式将通道值限制在 0 到 1。用单、双通道保存遮罩或其他数据时，读取缺失的 G、B 得到 0，缺失的 A 得到 1。几何与深度附件沿用各自格式。两个同配置捕获只有颜色格式一致时才共享颜色输出。改格式会重新分配该颜色附件，其他捕获可复用已有结果。

运行 `bazel run //examples/puzzle3d:play_capture_composite`，开启 **Offscreen** 后点 **Capture R8** 或 **Capture HDR** 对比。格式字段支持 VS Code 补全。

效果通道的 `output-format` 和捕获的 `material-data-format` 使用同一组格式。32 位浮点需要设备支持渲染和线性过滤。颜色捕获还会按通道是否可能混合检查混合支持。设备能力不足时采用同通道的 16 位浮点，`"r16"` 则回退到 `"r8"`。GPU 纹理缓存、合并附件预算和历史反馈都按实际使用的格式计量。可以在 [效果精度示例](../examples/puzzle3d/effect_buffer_formats.xr) 中放大低位误差，对比 16 位和 32 位浮点的差别。

捕获记录的 `mipmaps: bool` 为颜色附件分配完整的 mip 链，默认关闭。源画面重新绘制时，GPU 将相邻层按线性颜色和预乘 alpha 逐级平均。颜色输出和 mip 层共用同一张纹理，多个消费者及静止帧共享已生成的结果。深度和其他数据附件在第 0 层读取。

捕获的 `multisample-count: int` 可请求 2、4 或 8 个样本，默认 1。各子通道使用设备和附件共同支持的采样数，共享深度和颜色样本。捕获内的天空、`Item2D` 和透明着色会参与解析，后处理、mip 链和采样方读取单样本颜色。使用原生扩展，或同时发布模板并跨帧保留硬件深度的捕获采用单样本。用 `Renderer::scene_draw_stats().last_capture_sample_count` 查看最近颜色捕获的实际样本数。 [捕获抗锯齿示例](../examples/puzzle3d/capture_input.xr)

多采样几何捕获记录各样本的深度、法线和材质数据。解析时为每个像素选出最近的已覆盖样本，从同一个样本读取各几何附件。反向深度选择较大的值。只请求法线或材质数据时，内部深度参与样本选择。输出仍为单样本纹理，`depth` 使用 `R32Float`，反投影以纹理像素中心计算。全部样本为空时保留编码的清除值。跨帧保留深度也会保留对应样本的几何数据。设备格式支持和附件预算决定实际样本数，可用 `last_capture_depth_sample_count` 查看深度输出的样本数。 [多采样几何附件示例](../examples/puzzle3d/capture_sampled_depth.xr)

效果、材质和捕获扩展分别调用 `scene_buffer_color_lod(index, uv, lod)`、`material_texture_lod(index, uv, lod)` 和 `capture_augment_texture_lod(index, uv, lod)` 显式选择层级。输入记录里的 `mip-filter: "linear"` 在相邻 mip 层之间插值，`"nearest"` 使用最近一层。普通采样沿用第 0 层。文件纹理输入也可通过 `mip-filter` 请求 mip 链。

同一组输入提供 `scene_buffer_color_grad(index, uv, dx, dy)`、`material_texture_grad(index, uv, dx, dy)` 和 `capture_augment_texture_grad(index, uv, dx, dy)`。它们用 UV 每像素的变化率选择 mip 层。全屏效果可用 `scene_uv_dx()`、`scene_uv_dy()`，材质与捕获扩展可用 `input.uv0_dx`、`input.uv0_dy`、`input.uv1_dx` 和 `input.uv1_dy`。使用变换后的 UV 时，可以把同一线性变换应用到梯度上。材质梯度在裁切前计算，编译器在着色器引用相应字段时启用这组计算。

输入的 `min-filter` 和 `mag-filter` 分别指定缩小和放大的像素内采样方式，均支持 `"nearest"` 和 `"linear"`，省略时沿用 `filter`。显式梯度采样按足迹选择 mip 层，`mip-filter` 决定层间插值。缺省的层间选择取最近一层。

梯度采样还可以设置 `max-anisotropy: int`，默认 1，取值限制到 1 至 16。大于 1 时会根据纹理足迹的短轴选择 mip 层，并沿长轴布置有上限的取样点。三个着色器入口共用同一套足迹计算。方形足迹、放大以及已落到最粗层的采样沿用单次路径。修改预算只更新采样参数，源捕获、mip 层和编译好的管线继续复用。 [同一捕获供三种着色器采样的示例](../examples/puzzle3d/capture_mipmaps.xr)

**在一次绘制中输出颜色和材质数据**

在捕获记录中声明 `combine-attachments: bool`，并设置 `combine-attachments: true` 和 `renderables: "opaque"`，可以让同一个捕获在一次几何绘制中写出着色颜色、材质数据和深度。颜色仍可作为 `scene-color-capture`，其余附件通过效果或材质的捕获输入读取。只分配有消费者请求的附件。

合并后的附件共享几何覆盖和缓存刷新。颜色写入采用捕获的混合状态，材质数据保留原有编码。调度器会先完成着色器用到的上游捕获，再执行联合绘制。导入的 `color-source` 写到颜色附件，使用相同初始模板的附件共享模板测试。存在传递依赖的结果会分开绘制，避免合并后产生循环。

启用 `multisample-count` 后，兼容的不透明捕获可在同一次绘制中写出颜色、深度、法线和材质数据。GPU 按覆盖率解析颜色，从同一个最近样本解析合并后的各几何附件。合并要求相同的实际样本数和足够的附件预算。示例通过 **Merge** 或 **Split** 切换路径，蓝色用于标出任一几何附件与深度不一致的像素。 [多采样颜色与几何示例](../examples/puzzle3d/capture_sampled_depth.xr)

设备会按附件格式核对每样本的总字节数，超出限制时自动使用独立阶段。合并的通道必须解析到相同的深度源，并且依赖顺序允许合并。材质覆盖、独立背景绘制和透射预处理继续遵循各自的绘制规则。

运行 `bazel run //examples/puzzle3d:play_capture_composite`，开启 **Offscreen** 后点 **MRT**。左边显示着色结果，右边显示从法线和深度附件读取的结果。**Source** 接入上游颜色和数据，**Split** 切换到独立绘制。Rust 的 `scene_capture_mrt_passes` 可观察实际发生的合并。

**读取材质着色器的自定义数据**

`@material-shader-url` 加载的 WGSL 可定义 `scene_material_data`。它接收当前片元的 UV、世界位置、视线、顶点色和材质参数，也能读取材质贴图与已应用 `scene_material` 的表面数据。返回值作为四个线性数据通道保存。

```wgsl
fn scene_material_data(input: XrMaterialInput, surface: XrMaterialSurface) -> vec4<f32> {
    return vec4(input.parameters.x, input.uv0.y, surface.metallic, -0.25);
}
```

将 `attachment: "material-data"` 写进指定 `capture` 的材质 `shader-textures` 或效果 `buffers`，再用 `material_texture` 或 `scene_buffer_color` 读取。没有定义钩子的材质写入零。捕获记录可用 `material-data-format: string` 单独选格式，支持与 `color-format` 相同的值，默认 `"rgba16f"`。浮点格式可保存负数，归一化格式会把值约束在 0 到 1。

同一个捕获可提供三个可编程输出。用 `scene_material_data_at(input, surface, index)` 写入槽位 0、1 和 2。对应的附件名称为 `"material-data"`、`"material-data-1"` 和 `"material-data-2"`，后两个槽位分别通过 `material-data-1-format` 和 `material-data-2-format` 指定格式。仅定义 `scene_material_data` 时，结果写入槽位 0。定义索引钩子时，由该钩子生成各槽位的值。

引擎只运行被读取的槽位。颜色和数据满足合并条件且设备容量足够时，共用一次几何绘制。超出附件数量或每样本字节预算时，按所需槽位拆分捕获。实际采用 32 位浮点的槽位可以保存超出半精度范围的有限值。 [三附件示例](../examples/puzzle3d/capture_data_outputs.xr)

捕获也可以通过 `color-attachments: [record]` 声明具名数据输出。每条记录包含 `name: string` 和可选的 `format: string`，如 `name: "edge_mask", format: "r16f"`。名字使用 ASCII WGSL 标识符。前三个有效且互异的名字按声明顺序占用三个数据槽。捕获的后处理、模型材质和增补着色器可通过 `capture: "feed", attachment: "edge_mask"` 读取。未找到名字时该输入不可用。同一份数据也可以通过对应的 `material-data`、`material-data-1` 或 `material-data-2` 读取。

增补 WGSL 文件可为每个输出定义 `fn scene_capture_output_edge_mask(input: XrMaterialInput, surface: XrMaterialSurface) -> vec4<f32>`。渲染器按声明的名字链接对应函数。一个文件可以定义多个具名函数，也可单独使用索引式 `scene_capture_augment`。具名函数和采样引用随名字绑定，交换数据槽顺序时仍读取对应数据。运行 `bazel run //examples/puzzle3d:play_capture_data_outputs -- --named` 可查看命名输出、格式和跨捕获采样。 [具名附件示例](../examples/puzzle3d/capture_data_outputs.xr)

在 `color-attachments` 的一行设置 `main: true` 可命名主颜色，例如 `name: "beauty", format: "rgba16f", main: true`。采用第一个有效的主颜色声明，主颜色占用原有的 `color` 附件，命名数据仍可使用三个独立槽位。可以把这个名字用于采样、跨视口发布和 `scene-color-capture` 的发布路径。若着色器定义 `scene_capture_output_beauty`，它返回线性直通 RGBA，渲染器按原材质的覆盖率预乘后写入主颜色。无对应函数时沿用模型着色。运行 `bazel run //examples/puzzle3d:play_capture_data_outputs -- --primary` 可比较写入掩码及 MRT 与拆分捕获。 [主颜色附件示例](../examples/puzzle3d/capture_data_outputs.xr)

捕获记录还可以设置 `augment-shader: @material-shader-url("effects/augment_capture.wgsl");`，从独立的 WGSL 文件提供 `scene_capture_augment(input: XrMaterialInput, surface: XrMaterialSurface, index: u32) -> vec4<f32>`。它读取实例、坐标和已经完成贴图与表面求值的材质，生成当前捕获的数据附件。模型的颜色、覆盖率、顶点位移和光照沿用原材质。原材质和扩展可各自声明辅助函数与类型，编译器会隔离扩展的名称。按设备预算合并绘制时，扩展与原材质共用同一次几何绘制。纯颜色捕获跳过扩展。

捕获记录的 `augment-parameters: vector3d` 将三个可绑定的值传给 WGSL 的 `capture_augment_parameters()`，默认零向量。它使用当前捕获的 uniform，模型自己的参数仍通过 `input.parameters` 读取。改变捕获参数时复用现有管线和附件。使用相同着色器但参数不同的捕获分别生成数据，参数和其他输入都相同时可共享捕获。 [捕获扩展示例](../examples/puzzle3d/capture_augment.xr)

`augment-uniforms` 可绑定一个具名记录。WGSL 声明 `struct CaptureAugmentUniforms` 并用 `capture_augment_uniforms()` 读取。WGSL 成员中的下划线对应 .xr 的连字符。支持布尔、整数、标量、向量、颜色、四元数和二维变换，颜色传入场景线性的直通 RGBA，布局上限为 4096 字节。缺失成员默认取零。采用 `material-mode: "inherit"` 的子通道沿用父级的着色器和值，并用自己的记录逐项覆盖。采用自己的增补着色器时使用当前阶段的记录。修改值只更新 uniform 所在的 GPU 缓冲，继续使用已有管线。 [具名参数示例](../examples/puzzle3d/capture_named_uniforms.xr)

捕获及 `subpasses` 可用 `shader-constants: [record]` 为 WGSL `override` 提供编译期值。记录含 `name: string`、可选 `value` 和 `enabled: bool`。`value` 可用 `bool`、`int` 或 `float`，省略时取 `1`。数值按声明的 WGSL 类型转换，布尔值对应 `0` 或 `1`。每个列表读取前 32 条记录，同名取最后一个启用的有效值。子通道继承父通道的常量并可逐项覆盖。模型材质和增补着色器分别按自己声明的名字接收常量，其余 `override` 沿用 WGSL 声明的默认值。相同的有效常量值可复用已编译的管线。运行 `bazel run //examples/puzzle3d:play_capture_data_outputs -- --constants` 可比较两个通道的着色和顶点位移。 [编译参数示例](../examples/puzzle3d/capture_data_outputs.xr)

设子通道的 `material-mode` 为 `"augment"` 后，`augment-shader: string`、`augment-parameters: vector3d` 与 `augment-textures: [record]` 沿用捕获记录的类型和 WGSL 接口。子通道读取自己配置的采样输入，并按设备和材质的采样器预算分配槽位。使用同一附件的子通道按绘制顺序写入各自覆盖的像素。着色器为空时由原材质输出数据。运行 `bazel run //examples/puzzle3d:play_augment_texture_inputs -- --subpasses`，打开 **Data** 可比较两个独立着色器的输出。 [子通道扩展示例](../examples/puzzle3d/augment_texture_inputs.xr)

捕获记录也可声明 `augment-textures` 记录列表。各项可以用 `capture` 与 `attachment` 选择上游附件，用 `item` 引用窗口中的命名纹理，或者用 `texture: @texture-url(...)` 引用资源。WGSL 通过 `capture_augment_texture(index, uv)` 按索引读取，采样可设置 `filter`、`wrap-u`、`wrap-v` 与文件的 `color-space`。`capture_augment_has_texture` 和 `capture_augment_texture_size` 查询可用性与像素尺寸。深度输入按最近像素采样，`capture_augment_texture_world_position(index, uv)` 用该捕获的相机矩阵反投影。

纹理随数据通道一起按需调度。缺失、循环或超出设备槽位预算的输入返回透明色，坐标查询返回无效结果。渲染器按该捕获所选材质的实际绑定布局预留原材质槽位，其余槽位提供给最多四个独立的扩展输入。同一捕获的材质共用这份预算。例如设备只允许 16 个片元纹理时，没有清漆和额外材质纹理的捕获也可以使用三个扩展输入。运行时的命名捕获和二维纹理直接作为 GPU 输入，上游更新刷新依赖它的捕获。 [捕获纹理输入示例](../examples/puzzle3d/augment_texture_inputs.xr)

仅有颜色消费者时，渲染器跳过数据钩子与数据附件。符合 `combine-attachments` 条件且设备容量足够时，颜色和自定义数据会一起写入；其余请求使用单独的数据捕获。运行 `bazel run //examples/puzzle3d:play_capture_composite`，开启 **Offscreen**，再点 **MRT** 和 **Data** 查看效果。

**初始化捕获深度**

`depth-stencil-attachment.format` 选择捕获用的硬件深度格式。可用 `"auto"`、`"depth16"`、`"depth24"`、`"depth32"` 和 `"depth24-stencil8"`。默认 `"auto"` 用 32 位浮点深度。启用模板测试或导入、导出模板时，捕获采用带 8 位模板的组合格式。切换格式会重建相应硬件附件并按实际格式复用已编译的管线。对外采样的深度附件沿用 32 位浮点输出和原有的世界坐标重建规则。 [深度格式示例](../examples/puzzle3d/capture_input.xr)

捕获记录可用 `depth-clear: float` 设置初始深度，默认 1，取值限制在 0 到 1。这个字段与 `pipeline-state.depth-compare` 使用近 0、远 1 的逻辑约定，渲染时映射到相机实际使用的深度方向。例如，把初始深度设为 0，再使用 `pipeline-state.depth-compare: "greater"`，更远的片元就能通过本阶段的深度测试。需要给后续捕获提供统一阈值时，可以创建一个 `renderables: "none"` 且自定义清除值的捕获，再通过 `depth-source` 导入它的深度。导入仍按相机投影和阶段深度合成规则处理。

通过 `material_texture` 或 `scene_buffer_color` 读取命名深度时，空白像素的 R 通道是实际清除值。世界坐标重建用独立的空白标记判断有效性，即使自定义清除值与某个有效表面的深度数值恰好相同，也可以区分两者。自定义深度清除沿用每像素 4 字节的附件。

**在命名捕获间共享模板遮罩**

捕获记录可用 `stencil-clear: int` 指定模板初值，默认 0。`stencil-source: string` 引用同尺寸捕获的模板缓冲，支持本视口的捕获名和跨视口的 `capture:mask-view/mark/stencil`。模板附件只出现在 `stencil-source` 的编辑器候选中，供硬件模板测试使用。遮罩按纹理像素对齐，因此两个捕获可以使用不同相机。模板导入沿用捕获依赖顺序，后续阶段用自己的深度状态绘制。尺寸不匹配或循环回边缺失输入时，当前阶段使用本地模板清除值。

`pipeline-state.stencil` 可声明以下字段。引用值、读掩码、写掩码和清除值的范围为 0 到 255。

| 字段 | 用途 |
| --- | --- |
| `enabled: bool` | 控制该状态记录，默认启用。 |
| `reference: int` | 动态模板引用值，默认 0。 |
| `read-mask: int`、`write-mask: int` | 参与比较和写入的位，默认 255。 |
| `compare: string` | 模板比较函数，接受与深度比较相同的比较名称，默认 `always`。 |
| `fail: string`、`depth-fail: string`、`pass: string` | 模板测试失败、深度测试失败、两项测试均通过时执行的操作，默认 `keep`。也可用 `zero`、`replace`、`invert`、`increment-clamp`、`decrement-clamp`、`increment-wrap`、`decrement-wrap`。 |

例如，一个写入遮罩的捕获可用 `color-write: false`、`pass: "replace"` 和 `reference: 1`，后续读遮罩的捕获可用 `compare: "equal"`、`reference: 1` 和 `write-mask: 0`。只读、采样数匹配且源深度可重用时，消费者直接借用源模板。写入或导出模板时，GPU 复制模板以保留源遮罩。采样数相同会逐样本传递，采样数不同时把源的第 0 个样本扩展到目标样本。设备缺少逐样本着色能力时，交换模板的捕获沿用单样本路径。`scene_capture_stencil_reuses`、`scene_capture_stencil_copies` 和 `scene_capture_stencil_gpu_copies` 可分别查看借用、复制以及其中的 GPU 样本复制次数。 [多样本模板示例](../examples/puzzle3d/capture_input.xr) · [跨视口模板用例](../tests/published_capture.xr)

**查看捕获线框**

`polygon-mode: "line"` 可以在命名捕获中查看模型及粒子的三角形边缘。线框仍按材质着色，深度和模板状态只处理覆盖到的边缘。线框阶段跳过原材质的填充深度预处理。设置 `cull-mode` 可以选择保留哪一侧的边缘，也可与捕获视口和裁剪组合。

渲染器会在可用的设备上使用原生多边形线框并复用索引。其余设备使用 WGSL 计算边缘覆盖，第一次绘制索引网格时建立可复用的展开缓存。开发环境可用 `XRACK_FORCE_SHADER_WIREFRAME=1` 验证 WGSL 路径。

**分别控制 RGB 和 Alpha 混合**

命名捕获的 `pipeline-state.target-blend` 可以覆盖主颜色附件的混合方程与通道写入。RGB 和 Alpha 各自计算 `source × source-factor` 与 `destination × destination-factor`，再应用对应的运算。源颜色是材质输出的场景线性预乘颜色，目标颜色是该附件中已写入的值。

| 字段 | 用途 |
| --- | --- |
| `enabled: bool` | 是否使用此记录，默认启用。设为 `false` 时沿用 `blend-mode` 或材质状态。 |
| `blend-enabled: bool` | 是否执行混合，默认启用。关闭时直接写入选中的通道。 |
| `write-mask: int` | 允许写入的通道位，R 为 1、G 为 2、B 为 4、A 为 8。默认 15，0 保留全部通道。外层 `color-write: false` 会关闭全部写入。 |
| `source-color`、`source-alpha: string` | 源 RGB 与源 Alpha 的混合因子，默认 `"one"`。 |
| `destination-color`、`destination-alpha: string` | 目标 RGB 与目标 Alpha 的混合因子，默认 `"one-minus-src-alpha"`。 |
| `color-operation`、`alpha-operation: string` | 可用 `"add"`、`"subtract"`、`"reverse-subtract"`、`"min"`、`"max"`，默认 `"add"`。最小值和最大值比较缩放前的通道。 |
| `constant: color` | 自定义混合常量，默认透明黑。RGB 转为线性值，Alpha 直接归一化。改变常量会重绘捕获并复用原渲染管线。 |

混合因子可以使用 `"zero"`、`"one"`、`"src"`、`"dst"`、`"src-alpha"`、`"dst-alpha"`、`"constant"`，以及 `"one-minus-src"`、`"one-minus-dst"`、`"one-minus-src-alpha"`、`"one-minus-dst-alpha"`、`"one-minus-constant"` 和 `"src-alpha-saturated"`。后者的 RGB 因子为源 Alpha 与 `1 − 目标 Alpha` 的较小值，Alpha 因子为 1。

```xr
struct TargetBlend { source-color: string, destination-color: string, write-mask: int }
struct OverlayState { target-blend: TargetBlend }
struct Feed { name: string, color-source: string, layers: int, pipeline-state: OverlayState }

// 在 SceneView3D 中，只把发光图层的 RGB 加到现有底图上，保留底图的 Alpha。
scene-captures: [
    Feed { name: "background", layers: 1, pipeline-state: OverlayState {
        target-blend: TargetBlend { source-color: "one", destination-color: "zero", write-mask: 15 },
    } },
    Feed { name: "glow", layers: 2, color-source: "background", pipeline-state: OverlayState {
        target-blend: TargetBlend { source-color: "one", destination-color: "one", write-mask: 7 },
    } },
];
scene-color-capture: "glow";
```

自定义颜色混合按绘制顺序直接写入目标，适用于模型、精灵和粒子。运行 `bazel run //examples/puzzle3d:play_capture_composite`，打开 **Offscreen** 后点击 **Blend** 可以对比材质和自定义混合。

用 `pipeline-state.target-blends` 可以给命名数据附件分别设置混合方程和写入掩码。每行的 `attachment: string` 可取 `"normal-roughness"`、`"base-color-metalness"`、`"emissive-occlusion"`、`"material-data"`、`"material-data-1"` 或 `"material-data-2"`。每行支持上表中除 `constant` 以外的字段。同一阶段的附件共用 `pipeline-state.blend-constant: color`，省略时回退到主颜色的 `target-blend.constant`，默认透明黑。同一附件采用最后一条启用的记录。父捕获与各个 `subpasses` 阶段可以分别设置，合并或拆分绘制时均按附件名称应用。 [命名附件混合示例](../examples/puzzle3d/capture_attachment_blends.xr)

`attachment` 也接受父捕获在 `color-attachments` 中声明的名字。父捕获和各子通道都用这份声明解析名字，调整槽位顺序后，混合方程和写入掩码仍作用于原来的具名附件。具名引用和底层槽位引用若命中同一附件，也按记录顺序应用最后一条启用的配置。运行 `bazel run //examples/puzzle3d:play_capture_attachment_blends -- --named` 可以切换混合、子通道、槽位顺序和 MRT。 [具名配置示例](../examples/puzzle3d/capture_attachment_blends.xr)

`target-blends` 可通过 `"color"` 或 `main: true` 声明的名字指定主颜色。匹配的最后一行替换该阶段的 `target-blend` 方程和掩码，`pipeline-state.color-write: false` 仍可关闭整个主颜色的写入。

**跨帧效果纹理**

在有名字的输出通道上设置 `history: true` 可保存提交成功的结果。额外输入记录设置 `previous-frame: true` 后，同名绑定会读取上一帧的输出，可以引用当前通道自己。第一帧会收到缺失输入，着色器可用 `scene_has_buffer(0u)` 判断是否已有历史。读取与写入交替使用两张 GPU 纹理。

```xr
struct HistoryInput { name: string, previous-frame: bool }
struct HistoryPass { shader: string, output: string, history: bool, buffers: [HistoryInput] }

export component TrailView inherits SceneView3D {
    scene-effects <- [
        HistoryPass {
            shader: @shader-url("effects/feedback.wgsl"), output: "trail", history: true,
            buffers: [HistoryInput { name: "trail", previous-frame: true }]
        }
    ];
}
```

历史按视口保存。视口尺寸、输出格式或着色器源码改变时从空白开始。应用也可以改变 `scene-effect-history-revision: int` 主动重置，同一个修订值下调整强度或参数会继续使用现有历史。启用 `cache-rendering` 时，普通重绘可复用静止视口的画面。`scene-effect-animate: true` 可请求连续帧，让拖影在物体停止后继续衰减，默认只在视口需要重绘时推进。每个渲染器的历史双缓冲预算为 128 MiB，按纹理格式的字节数计算。超出预算的历史输入按缺失处理。 [拖影示例](../examples/puzzle3d/effect_history.xr)

`bloom: true;` 为可见高亮启用泛光，默认关闭。`bloom-threshold` 是曝光前的线性亮度阈值，默认 1，阈值附近使用平滑过渡。`bloom-strength` 默认 0.45，设为 0 可跳过泛光计算。`bloom-levels` 可取 1 到 6，默认 5，更多级别会扩散到更远处。渲染器从合成后的 HDR 画面提取高亮，用长宽逐级减半的纹理过滤，并在色调映射时合入泛光。遮挡、透明和 MSAA 会先结算，泛光留在当前视口内。 [HDR 泛光示例](../examples/puzzle3d/bloom.xr)

| 泛光属性 | 行为 |
| --- | --- |
| `bloom-blend-mode: string` | 默认为 `"additive"`，在线性空间叠加泛光。`"screen"` 提亮暗部并保留原有高光，`"soft-light"` 按柔光曲线提升中间调，`"replace"` 单独显示泛光贡献。镜头光晕仍可独立叠加。 |
| `bloom-level-mask: int` | 位 0 到 6 对应七级过滤，位 0 是最浅一级。`64` 只用最深一级，`0` 关闭泛光，负数沿用 `bloom-levels`。分辨率很小时，超出金字塔尺寸的级别使用最后一级。 |
| `bloom-soft-knee: float` | 阈值附近的过渡宽度相对于阈值的比例，范围 0–1，默认 0.5。 |
| `bloom-hdr-scale: float`、`bloom-hdr-max: float` | 分别乘入亮部提取结果和限制其线性亮度。倍率范围 0–8，默认 1。上限范围 0–65504，默认 65504。任意一项为 0 时跳过泛光。 |
| `bloom-bleed: float` | 将未经阈值筛选的场景亮度混入亮部提取，范围 0–1，默认 0。 |
| `bloom-high-quality: bool` | 缩小各级纹理时使用 13 点滤波，默认关闭。 |
| `bloom-bicubic-upscale: bool` | 最终合成时用四次双线性读取实现双三次滤波，默认关闭。 |

开启视口缓存后，在泛光保持启用的情况下，改变强度、混合模式或最终上采样方法可以复用场景颜色与已有泛光纹理。只在最终显示通道重新合成。示例第二行可以切换混合、缩小滤波、最终上采样和最深一级泛光。

`depth-of-field: true;` 启用景深，默认关闭。`dof-focus-distance` 按相机前向轴测量对焦距离，默认 10 个世界单位。`dof-focus-range` 是焦平面两侧清晰区的总宽度，默认 2。`dof-blur-radius` 设置最大模糊半径，接受逻辑像素长度，默认 `12px`，范围 `0px` 到 `32px`。`0px` 跳过景深通道。

景深读取当前视口的不透明和 Alpha Mask 深度，按半分辨率过滤前后景，再用全分辨率深度合成。透明颜色参与后处理，其对焦距离沿用该像素的不透明深度。MSAA 深度采用最近样本，支持透视和正交相机。LDR 视口保留原色彩空间，HDR 则在泛光和色调映射之前完成景深。拾取仍使用原三角面。 [景深示例](../examples/puzzle3d/focus.xr)

要为物体配置 LOD，先用带唯一 `id` 的场景行声明主网格，再为每个替代网格添加一行。替代行用 `lod-of` 指向主行，用正的 `lod-max-size` 长度设定启用该级别的最大投影尺寸。例如在同一个场景列表里写 `Actor { mesh: @mesh-url("models/rock-medium.glb"), lod-of: "rock", lod-max-size: 140px, ..root.defaults }`，再为远景网格写一个更小的阈值。渲染器选用仍能覆盖投影尺寸的最小阈值。超过所有阈值时使用主网格。阈值采用逻辑像素，正交相机下移动相机的距离不会改变屏幕尺寸。

替代行提供 `mesh`、`lod-of`、`lod-max-size` 和可选的 `visible`。选中后沿用主行的变换、颜色、拾取设置、动画时间、形变权重和场景行索引。替代 mesh 可以是内建形状或 glTF，AOT 会随主网格一起嵌入资源。`lod-bias: float` 可以调节单个物体，`camera-lod-bias: float` 可以调节具名相机。默认乘数为 1，设为 0 使用主网格。LOD 使用主网格的姿态包围盒来估算屏幕大小。

也可在替代行使用 `lod-min-distance: float`，按相机眼点到主网格世界包围盒中心的距离切换。距离达到阈值时使用该级别，达到多个阈值时取最大的一项。正交相机也会随距离切换，调整视口大小或镜头视野不会改变距离选择。同一物体有有效的距离替代行时，使用它的距离级别。场景中的其他物体仍可使用投影尺寸或导入生成的 LOD。正的 `lod-bias` 和 `camera-lod-bias` 会乘入距离，0 使用主网格，固定的 `instancing-lod-factor` 沿用原有优先级。

`lod-fade-distance: float` 在 `SceneView3D` 上设置距离模式的过渡总宽度，单位是世界单位，默认 0。相邻阈值靠近时会缩窄过渡带。具名捕获和反射探针使用各自的相机或探针位置。运行 `bazel run //examples/puzzle3d:play_lod_fade -- --distance` 可拖动正交相机，对照距离淡变和具名捕获。 [距离 LOD 示例](../examples/puzzle3d/lod_fade.xr)

每个视口独立选择 LOD。同一相机的颜色、阴影和视口拾取共用选中的网格，显式世界射线使用主网格。已计算过的网格姿态和相同级别组合可复用。`Renderer::scene_draw_stats()` 还提供替代网格的选择次数和颜色通道提交的顶点数。 [LOD 示例](../examples/puzzle3d/lod.xr)

glTF 资源也可以用 `@mesh-url("models/rock.glb", auto-lod)` 自动生成 LOD。资源加载会在材质分区内减面，把法线、纹理坐标、顶点色和切线纳入误差估算，保留边界与顶点属性断开处。生成的级别根据实测误差设置屏幕阈值。手写替代行优先于自动级别，仍可用 `lod-bias` 和 `camera-lod-bias` 调整。

自动减面适用于静态、节点动画、蒙皮和形变网格。幸存顶点保留原关节权重、形变增量和目标名。蒙皮级别会抽样检查 glTF 动画姿态，形变级别会检查每个目标的位置偏差。形变权重绝对值超过 1 时，自动级别会按当前最大权重缩小启用范围。AOT 把生成结果和阈值嵌入产物，解释器在准备资源时用同一算法生成。无可用蒙皮姿态样本、未能通过误差预算或减面收益不足的网格会沿用主网格。

#### 场景子树的距离 LOD

模型记录可在父行上设置 `lod-switch: true`。直接子行各自代表一个级别，用 `lod-min-distance: float` 设置阈值，单位与场景一致。由 `parent` 关联到这些子行的所有下级网格会一起切换。最小阈值的级别用于近距离，达到较大的阈值时使用满足条件的最高阈值。缺省或无效阈值按 0 处理，重复阈值使用声明顺序中的第一行。可声明一个没有网格和子节点的级别，让物体超过指定距离后消失。

距离从当前相机眼点量到父行的世界原点，父级变换和物理位姿可以移动这个原点。`lod-bias` 和 `camera-lod-bias` 沿用距离 LOD 的倍率语义。多个视口可同时选择同一个场景的不同级别。`SceneView3D.lod-fade-distance` 可平滑切换两棵子树。嵌套淡变时，外层使用淡变覆盖，内层选择占主导的级别。

切换组可用 `lod-camera: string` 指定距离参考相机。相机可以位于同一份准备好的场景、同一挂载片段，或 `Scene3D.combine` 的其他输入中。同一部分的可用相机优先，导入相机沿用 `模型 ID/相机选择器`。主视口、拾取、阴影和捕获都使用参考相机的位置及其 `camera-lod-bias`。字段为空，或相机缺失、隐藏时，使用各自当前的相机。参考相机只控制该组的子树选级。缺省情况下，普通网格 LOD 仍跟随实际绘制的镜头。

切换组的 `lod-fade-distance: float` 可覆盖视口宽度，单位为世界单位。设为 0 立即切换，省略或设为负数时沿用视口配置。多个镜头使用同一参考相机和组宽度时，可共用选级及准备好的几何。VS Code 支持相机名补全和定义跳转。 [参考相机示例](../examples/puzzle3d/subtree_lod_camera.xr)

视口绘制、阴影和拾取共用选级规则。过渡中的拾取选择占主导的级别。不带相机的几何查询、碰撞、包围盒和离线光照使用近距离级别。相机和节点坐标按场景声明求值。

灯光记录可用 `parent` 挂到某个分支节点，节点导入的 glTF 灯光也会跟随该分支。每个视口按所选分支和图层筛选灯光，再分配 GPU 灯光名额。淡变期间由占主导的分支提供灯光。命名捕获和反射捕获按自己的相机位置选择。立方体反射的六个面共用按探针位置选中的子树，分支的网格使用原始细节。灯光分支可以只包含挂点或灯光资源。 [双视口灯光示例](../examples/puzzle3d/subtree_lod_lights.xr)

挂到分支节点的粒子发射器和影响器也按视口选级。淡变时使用占主导的分支，跟随发射要求源发射器所在的分支也有效。绘制名额在选级及图层筛选后分配，每个视口最多绘制 16 个发射器并使用 16 个影响器。返回某个分支时，粒子按原有的 `particle-time` 和种子重新求值，拖尾也沿同一条时间轴重建。捕获按自己的相机选级。具名发射或吸引表面从指定子树取样，因此可以引用远景分支中的网格。 [双视口粒子示例](../examples/puzzle3d/subtree_lod_particles.xr)

所有分支可随 `preload-model` 预准备。相同级别的相机移动和视口尺寸变化复用选级结果与现有 GPU 网格。 [双视口示例](../examples/puzzle3d/subtree_lod.xr)

#### 导入相机

glTF 相机可通过场景行 ID 加选择器引用，例如 `camera: "rig/Hero";` 或 `camera: "rig/#1";`。井号后的数字是原文件的节点索引。名称优先取节点名，其次取相机名，重复名称用节点索引区分。只有相机和动画的 glTF 也可以直接引用。摄像机位置跟随节点和动画，视图方向忽略节点缩放。

`imported-camera-overrides: [record]` 可调整同一模型行内的导入相机。每条编辑的 `node: string` 指定唯一节点名、完整路径或 `"#索引"`。透视镜头可覆盖 `camera-fov`、`camera-fov-axis` 和 `camera-aspect-ratio`。视角单位为度，轴为 `"vertical"` 或 `"horizontal"`，宽高比设为 0 时跟随视口。正交镜头通过 `camera-width`、`camera-height` 调整可见世界范围。两种镜头都可设置 `camera-near`、`camera-far` 和 `camera-reverse-depth`。透视镜头的 `camera-far: 0` 使用无限远裁剪面。

省略字段时继承导入设置。视角及正交宽高使用正值，负的裁剪距离或宽高比表示继承。无效的镜头参数组合沿用导入镜头。`enabled: false` 使相机不参与选择。镜头修改保留节点动画与父级位姿，渲染、投影和拾取共用更新后的相机。独立覆盖在 `MeshLoader3D.asset` 和内嵌 `@mesh-url(...)` 上都可用。VS Code 可补全相机节点。运行 `bazel run //examples/puzzle3d:play_imported_cameras` 后开启「镜头覆盖」，可调整透视相机的视角。 [导入相机示例](../examples/puzzle3d/imported_cameras.xr)

透视镜头可省略远裁剪面。固定宽高比的透视和正交镜头会在控件内居中适配，留边使用 `scene-background`。绘制和拾取使用同一画幅，留边不会命中 3D 物体。投影、反投影、景深和阴影使用同一镜头。VS Code 悬停 `@mesh-url` 可查看可用的相机节点选择器。在同一组件中用字面量声明相机行时，输入 `camera: "rig/` 可补全该行的相机。 [导入镜头示例](../examples/puzzle3d/imported_cameras.xr)

结合 `Scene3D.pick-camera(model, camera, viewport, pointer)` 使用相同的记录模型、相机 ID 和视口尺寸即可拾取，匹配渲染的投影和裁剪面。解谜示例的「俯视地图」可以在正交和绕视镜头之间切换。`selected-object` 高亮给定 ID，`scene-background` 设置视口背景。

如果还需要命中点的信息，使用 `Scene3D.hit(objects, yaw, pitch, distance, viewport, pointer)` 或 `Scene3D.hit-camera(objects, camera, viewport, pointer)`。两个函数按视口当前裁剪面返回最近的可见表面。`Scene3D.ray-hit(objects, origin, direction, max-distance)` 可从任意世界位置发射射线，其中 `origin` 用 `Point3D.new` 构造，`direction` 用 `Vector3D.new` 构造。方向会归一化，最大距离和结果距离均用世界单位。

`hit3d` 的 `valid` 表示是否命中。命中匿名网格时 `valid` 仍为真，`object-id` 为空。`position` 和 `normal` 使用世界坐标，`local-position` 和 `local-normal` 使用网格坐标，形变和蒙皮会参与计算。法线按命中三角形的顶点法线插值，双面材质从背面命中时反转。`u` 和 `v` 是底色贴图或实时面板所选 UV 槽的插值坐标，取值在贴图变换之前。材质没有底色贴图时使用槽 0，未提供 UV 时默认为零。`distance` 是从射线起点到命中点的距离。透视拾取从相机位置出发，正交拾取从相机平面上对应指针的位置出发。

无效射线、无效相机或未命中会返回 `valid: false` 的结果。遮挡、透明裁剪和背面判定与 ID 拾取共用同一套逻辑。多个实例共享刚性导入网格时，可复用网格的三角形包围盒树；正在变形的网格使用当前姿态的三角面。

穿透选择可用 `Scene3D.hit-all`、`Scene3D.hit-all-camera` 或 `Scene3D.ray-hit-all`。它们和对应的单命中查询接受相同参数，返回按距离从近到远排列的 `[hit3d]`，包括前方表面后面的物体。普通子网格取每行最近的命中。glTF 实例按 `row-index`、`mesh-node-index` 和 `instance-index` 保留各自最近的命中。距离相同时沿用单次拾取的绘制顺序规则，因此取列表第一项可得到同一命中。

`row-index` 是在查询发生时命中物体在原场景记录列表中的从零开始的索引。它可以区分匿名行和重名行。未命中或 Rust 直接构造的场景物体使用 `-1`。每个模型行可声明可选的 `pickable: bool`，默认开启。关闭后，该行仍参与绘制和阴影，射线会继续查找它后面的物体。

可用 `Model.count(hits)`、`Model.at(hits, index, miss)` 和 `for hit in hits` 消费结果。这里的 `miss` 可以用没有初值的 `hit3d` 属性提供。解谜示例开启「穿透选择」后，点击场景，再按「下一个命中」就能沿射线切换选择。 [解谜示例](../examples/puzzle3d/puzzle.xr)

要把 2D 标签放在世界中的一个点上，可以用 `Point3D.new(x, y, z)` 创建世界坐标，再调用 `Scene3D.project(yaw, pitch, distance, viewport, world)` 或 `Scene3D.project-camera(model, camera, viewport, world)`。将用于绘制和投影的视口宽高绑定到同一组属性，再用 `Point2D.new(root.view-width, root.view-height)` 得到尺寸。相机参数也使用画面绑定的同一组值。标签的 `x`、`y` 可直接绑定到投影坐标。 [解谜示例](../examples/puzzle3d/puzzle.xr) 用这套接口定位「出口」标签。

投影结果的类型是 `projectedpoint3d`。其中 `point.x`、`point.y` 是相对视口左上角的逻辑像素，`depth` 是从相机沿前向轴测量的世界单位。相机可用且世界点在相机前方时，`valid` 为真。点还要位于视口矩形内、通过近远裁剪，`inside` 才为真。画面外的有效点也有位置，可以据此放置指示箭头。`inside` 表示通过视锥检查，物体遮挡仍由拾取处理。

`Scene3D.unproject(yaw, pitch, distance, viewport, pointer, depth, fallback)` 和 `Scene3D.unproject-camera(model, camera, viewport, pointer, depth, fallback)` 将逻辑像素坐标与正的前向深度还原为 `point3d`。将一次投影的 `point` 和 `depth` 传回同一个相机即可还原世界点。无效相机、坐标或深度返回指定的 `fallback`。两种映射共享渲染与拾取使用的透视或正交镜头。

也可以直接调用 `eye.map-to-viewport(world, fallback?)` 和 `eye.map-from-viewport(point, fallback?)`。两者使用 `Camera3D` 所在视口的布局尺寸，未选中的具名镜头也能参与计算。结果是 `point3d`，X 和 Y 从整个视口的左上角 `(0, 0)` 到右下角 `(1, 1)`，包含画面留白。Z 是从当前像素射线与近裁剪面的交点沿射线量出的带符号世界距离，近裁剪面以前为负。用同一个镜头和视口尺寸可互相还原，透视、正交、偏轴、自定义投影和反向深度沿用该镜头自身的参数。相机隐藏、视口未完成布局或坐标无法求解时返回 `fallback`，省略时返回 `Point3D.new(0, 0, 0)`。 [归一化镜头映射示例](../examples/puzzle3d/spatial_camera_lenses.xr)

`Scene3D.map-position(model, from, to, position, fallback)` 在两个具名场景行之间转换 `point3d`，包含父级变换、缩放和枢轴。`Scene3D.map-direction(model, from, to, direction, fallback)` 转换 `vector3d`，使用节点及父级的旋转并保持向量长度。空 ID 表示世界空间。两个函数接受控制 `SceneView3D.model` 的同一记录列表，也支持作为挂点的空网格行。

查询使用声明的场景行变换，隐藏的节点仍可作为挂点。缺失或重名的节点、无效父级链和非有限坐标返回指定的 `fallback`。可以把挂点的位置和发射方向转换到世界空间后传给 `Scene3D.ray-hit`。 [节点坐标示例](../examples/puzzle3d/node_mapping.xr)

声明式节点的 `forward`、`right`、`up` 分别把局部 −Z、+X、+Y 轴按世界朝向旋转，输出单位向量。需要完整仿射变换时读取 `world-basis-x/y/z`，它们保留缩放、镜像和剪切。把局部点的三个坐标分别乘入对应基向量，再加上 `world-position`，就能得到该点的世界位置。`world-scale` 是三个基向量的长度。

这些属性是只读的。节点的 `world-transform: transform3d` 将同一个世界原点与三列仿射基保存为一个值。节点或所属视口隐藏、卸载，或者该节点的场景帧尚未准备时，`world-pose-ready` 为假，此时读取到单位变换。对于同一份场景模型的多个挂载，用各自目标视口的模型和稳定节点引用查询该挂载的坐标。 [世界位姿与仿射基示例](../examples/puzzle3d/node_world_pose.xr)

| 方法 | 处理的坐标 |
| --- | --- |
| `map-position-to-world(point)` / `map-position-from-world(point)` | `point3d` 点，包含世界原点和完整仿射基。 |
| `map-vector-to-world(vector)` / `map-vector-from-world(vector)` | `vector3d` 位移，按完整仿射基转换。 |
| `map-direction-to-world(vector)` / `map-direction-from-world(vector)` | `vector3d` 方向，只应用朝向并保持向量长度。 |

例如用 `dock.map-position-from-world(target.map-position-to-world(tip))` 把 `target` 局部的点转换到 `dock` 的坐标系。每个方法接受同类型的可选第二个参数 `fallback`。位姿未准备、转换无效或逆变换不可用时返回该值。省略时返回输入。示例同时展示世界原点和转换后的探测点。

#### 保存和组合 3D 仿射变换

`transform3d` 可保存到属性、作为回调参数或由宿主传入。通过 `origin` 和 `basis-x/y/z` 读取它的四个组成部分。`Scene3D.node-transform(model, node, fallback)` 也支持场景行的名称和稳定引用。节点没有可读位姿时使用 `fallback`。默认值为单位变换。

| 函数 | 行为 |
| --- | --- |
| `Transform3D.from-basis(origin, basis-x, basis-y, basis-z)` | 按三列基向量和原点构造仿射变换，可表示剪切和镜像。 |
| `Transform3D.from-trs(position, orientation, scale)` | 依次应用缩放、旋转和平移。 |
| `Transform3D.identity()` / `Transform3D.then(first, second)` | 构造单位变换，或按先 `first` 后 `second` 的顺序组合。 |
| `Transform3D.is-invertible(transform)` / `Transform3D.inverse(transform, fallback)` | 检查可逆性或求逆；无法求得有限逆变换时返回 `fallback`。 |
| `Transform3D.determinant(transform)` | 返回线性部分的带符号行列式。 |
| `Transform3D.map-point(transform, point)` / `Transform3D.map-vector(transform, vector)` | 映射位置或位移，平移只作用于点。 |
| `Transform3D.map-normal(transform, normal, fallback)` | 按逆转置映射法线并归一化，结果无效时返回 `fallback`。 |

示例的 **Save transform** 会保存当前的变换值。继续旋转节点时，实时读数继续更新，保存的变换可用于重放坐标转换。Rust 可使用 `Transform3D`，Python 的 `Transform3D.inverse()` 和 `map_normal()` 在无法计算时返回 `None`。 [保存和重放示例](../examples/puzzle3d/node_world_pose.xr)

`Scene3D.node-position(model, node, fallback)` 返回局部原点的世界位置，包括枢轴偏移。`Scene3D.node-orientation(model, node, fallback)` 返回与 `map-direction` 一致的世界旋转。`Scene3D.node-scale(model, node, fallback)` 返回世界仿射基向量的长度。用 `Scene3D.map-vector(model, from, to, vector, fallback)` 转换位移，保留缩放、镜像和剪切。将三个局部单位向量映射到世界空间即可取得完整的三个基向量。所有接口都支持唯一名称和稳定节点引用，重名时可用引用区分。示例里青色标记显示旋转后的方向，紫色标记显示应用完整仿射变换后的位移。 [节点坐标示例](../examples/puzzle3d/node_mapping.xr)

`Scene3D.sphere-cast(objects, origin, direction, max-distance, radius, layer-mask?)` 沿归一化方向连续移动球体，返回第一个 `hit3d` 接触。距离是球心移动量，`position` 是碰撞面上的接触点，`normal` 是用于分离的几何法线。球体可以接触物体的面、棱或顶点。起始位置已经穿入时返回距离 0。起点刚好相切时，沿表面或远离表面的运动可以继续。扫掠途中相切的接触仍会报告，可通过法线判断运动方向。

`Scene3D.sphere-overlap(objects, center, radius, layer-mask?)` 返回 `[hit3d]`，每条源模型行最多返回一个接触，按模型顺序排列。基础盒体和球体按封闭体检查内部，导入模型和高度图按变换后的三角面检查。可用记录字段 `collidable: bool` 独立控制这两种查询，默认开启。它们使用可见行和指定层掩码，默认第一层。三角面参与双面碰撞，材质透明度继续服务于绘制和射线拾取。

静态查询复用场景和网格的 BVH。蒙皮及形变网格使用当前姿态，碰撞查询始终使用主网格。半径必须为正，距离为非负世界单位。位置、方向或范围无效时返回未命中。想约束移动时，可以用返回距离限制球心的目标位置。 [扫掠与高度图碰撞示例](../examples/puzzle3d/sphere_cast.xr)

场景行可以声明 `collision-shapes: [Collider]`，用一组局部形状作为球体和胶囊查询的碰撞体。每项至少声明 `shape: string`，支持 `"box"`、`"sphere"`、`"cylinder"`、`"cone"`、`"capsule"` 和 `"mesh"`。可选 `position: point3d`、`size: vector3d`、`yaw`、`pitch`、`roll` 描述局部位姿和尺寸，默认位置和角度为零，尺寸为 `(1, 1, 1)`。圆锥的局部原点在底面中心。图元的尺寸向量给出局部外包尺寸，胶囊沿局部 Y 轴，`size.y` 为总高且至少为 `size.x`。网格形状另外声明 `mesh: string`，可用 `@mesh-url(...)` 引用 glTF 或高度图。其 `size` 用作资源局部缩放，glTF 网格使用静止姿态与资源内部节点变换。

形状继承场景行和父行的变换、层及可见状态。非空形状列表为该行提供碰撞几何，空列表回到主视觉网格。场景行也可以只声明碰撞形状。绘制和视觉射线查询使用视觉网格，球体、胶囊与触发区查询使用碰撞几何。复合触发区把同一行的重叠闭合图元视为一个区域，离开一块独立区域再进入下一块时会产生新的事件。三角网格形状用于表面碰撞，触发区使用闭合基础图元。

`Scene3D.sphere-slide(objects, origin, displacement, radius, layer-mask?)` 返回球体移动后的中心 `point3d`。传入本次请求的世界坐标位移。遇到墙时，先推进到接触前，再将剩余位移投影到可移动的方向。多个接触面会一起限制剩余位移，例如进到两面墙的拐角后，仍可沿两面墙的交线移动。

滑移只处理阻挡运动的接触，纯相切和分离方向可以继续移动。球心起始于封闭图元内部时停在原处。每次调用处理最多八次阻挡接触，并在接近表面时沿进入方向留出半径万分之一的间隙。这个函数使用同一场景 BVH、网格 BVH 和 `collidable` 字段。 [沿墙滑移示例](../examples/puzzle3d/sphere_slide.xr)

`Scene3D.sphere-walk(objects, origin, displacement, radius, step-height, snap-distance, max-slope, layer-mask?)` 为空间移动加入贴地规则，返回移动后的球心 `point3d`。Y 轴向上，`max-slope` 是允许向上走的坡度角，范围为 0 到 90 度。过陡的上坡接触会同时限制朝坡内的水平运动，仍可沿坡横向移动。

直立胶囊体有对应的 `Scene3D.capsule-cast`、`capsule-overlap`、`capsule-slide` 和 `capsule-walk`。在球体版本的半径参数之后传入 `segment-height: float`，它是两个半球中心间的距离。胶囊体总高为 `segment-height + 2 * radius`，`origin` 或 `center` 是其中心。轴线长度为 0 时，编译器可把调用化简为等价的球体查询。

胶囊体用整段轴线连续检测场景三角面，返回的接触位置和 UV 均在原始碰撞面上。`capsule-walk` 复用上台阶、坡度限制和贴地规则，抬升时也会检查头顶空间。轴线已经穿过碰撞面时，查询报告距离 0，位移求解停在起点。 [球体与胶囊体行走示例](../examples/puzzle3d/sphere_walk.xr)

盒、球、圆柱和圆锥的模型记录可以设为 `trigger: true`，成为可穿过的触发区。查询默认使用第一层。

- `Scene3D.capsule-trigger-overlap(objects, center, radius, segment-height, layer-mask?)` 查询当前位置重叠的触发区，返回 `[hit3d]`。
- `Scene3D.capsule-trigger-crossings(objects, from, to, radius, segment-height, layer-mask?)` 查询沿直线移动的进入和离开，返回 `[hit3d]`。
- `Scene3D.capsule-walk-result(objects, origin, displacement, radius, segment-height, step-height, snap-distance, max-slope, layer-mask?)` 接受与 `capsule-walk` 相同的参数，一次求解返回 `walkresult3d`。它的 `position: point3d` 是终点，`crossings: [hit3d]` 记录实际滑移、抬升和落地路径上的进入和离开。只需要终点时可调用 `capsule-walk`。

`Scene3D.capsule-walk-with-contacts` 接受同样的参数，并在 `walkresult3d.contacts` 中返回 `[hit3d]` 碰撞明细。每项包含碰撞物体的 ID、模型行、接触点和法线。`distance` 是角色沿实际路线走到该阻挡位置的累计距离。明细按碰撞发生顺序排列，也包含采用路线中上台阶和贴地时的实际撞击。普通 `capsule-walk-result` 的碰撞明细为空列表，适合只读取状态和触发区事件的调用。

`Scene3D.capsule-supports(objects, origin, depth, radius, segment-height, max-slope, limit, layer-mask?)` 在同一 XZ 列向下查找胶囊能站立的位置，返回从高到低的 `[hit3d]`。`limit` 支持 1 到 16，`max-slope` 的单位为度。结果包含桥面下以及同一网格内的多层表面，净空不足或坡度超限的候选会被跳过。`hit.position` 是接触点，`origin.y - hit.distance` 是可站立的胶囊中心高度。感应区不作为支撑面。

#### 3D 低障碍翻越 CapsuleVault3D

从 `xrack/ui/capsule_vault.xr` 导入 `CapsuleVault3D`，将实际碰撞快照绑定给 `scene`。用 `radius`、`segment-height` 和 `layer-mask` 配置角色的碰撞体。调用 `begin(start: point3d, forward: vector3d) -> bool`，传入站稳时的胶囊中心和前方方向。组件在 `reach` 内寻找障碍，用 `min-rise` 和 `max-rise` 筛选障碍高度，再在 `max-distance` 内按 `sample-spacing` 寻找落点。`landing-rise` 和 `landing-drop` 定义落点相对起点的高度范围。距离和速度使用世界单位。

可用的路线会保存到 `path: VaultPath3D`，包含起点、抬升点、落点上方和落点。每段均验证完整胶囊的扫掠和头顶净空。在固定步中调用 `advance(seconds)`，用 `position` 更新角色。每步会使用当前场景重新检查运动方向。如果出现新障碍，角色在接触前停止并探查下方，在 `recovery-depth` 内找到可站立面时会受控下降。已找到落地路径时 `state` 为 `Settling`，结束后为 `Blocked`。正常落地时为 `Arrived`。`issue` 可用于显示拒绝起跳或动作中断的原因。 `cancel()` 请求中止当前动作并尝试落地。`place(point)` 用于重置姿态，会检查摆放处的胶囊净空。

运行 `bazel run --config=vsix //examples/relay-outpost:play_signal_vault`，或在 VS Code 打开示例。用空格或 **Vault** 翻过护栏，再向右走到信标。可以放下低顶板或关闭落点的门来检查翻越条件，也可以在动作进行中关闭门。 [Signal Vault 示例](../examples/relay-outpost/signal-vault.xr) · [组件源码](../crates/xrack/ui/capsule_vault.xr)

#### 3D 胶囊的下蹲与起身 CapsuleStance3D

从 `xrack/ui/capsule_stance.xr` 导入 `CapsuleStance3D` 和 `CapsuleStanceKind3D`。将碰撞快照绑定给 `scene`，用 `radius`、`standing-segment-height` 和 `crouched-segment-height` 指定两种姿态。胶囊总高为轴线高度加两个半径。`place(center, kind)` 检查重置位置是否容得下对应姿态。

每个固定步调用 `apply(center: point3d, kind: CapsuleStanceKind3D, seconds: float) -> CapsuleStanceUpdate3D`。它会保持脚底高度，检查整只候选胶囊的净空。天花板或边缘覆盖身体时，组件保留原来的尺寸和中心，`blocked` 为真。将返回的 `center`、`radius` 和 `segment-height` 交给 `Scene3D.capsule-walk`。可以持续传入 `Standing` 来保留起身意图，走出低顶后角色会自动站起来。

`body-height` 是物理胶囊总高。`view-height` 在进入下蹲时随胶囊立即降低，起身时根据 `rise-half-life` 平滑升高，可绑定到镜头或可视化元素。

运行 `bazel run --config=vsix //examples/relay-outpost:play_service_duct`，或在 VS Code 中打开示例。点场景后用 **A / D** 或方向键移动，用 **C** 或按钮切换下蹲。试着在低通道里起身，继续走出通道后便能站起来修复信标。 [Service Duct 示例](../examples/relay-outpost/service-duct.xr)

详细查询的 `walkresult3d.support` 是终点的支撑接触，类型为 `hit3d`。静止查询也能拿到脚下物体的 ID、接触点和法线。腾空时 `support.valid` 为 `false`。支撑单独保存在结果中，站在平台上可以读到支撑，同时碰撞明细列表保持为空。

`walkresult3d` 还提供三个布尔字段。`grounded` 表示终点有坡度合规的地面支撑，静止时也能查询。`hit-wall` 表示本次采用的路径被侧面或过陡的坡面阻挡。`hit-ceiling` 表示本次路径被朝下的表面阻挡。成功上台阶时，只有实际采用的路线会贡献接触状态。跳跃可以用 `grounded` 决定起跳和落地，用 `hit-ceiling` 清零向上的速度。

交叉事件按行程排列，`hit.entering` 为 `true` 时表示进入，为 `false` 时表示离开。`hit.distance` 是从移动起点累计的世界空间路程。一步跨过一个区域会收到两个事件，留在区内时重叠仍可查询。示例在提交新位置后，按事件顺序调用 `trigger-entered` 和 `trigger-exited`。

起点有地面支撑且位移朝水平或向下时，`step-height` 启用上台阶。系统检查头顶空间、抬高后的水平路线及可行走的落脚点，且台阶路线须比普通滑移推进更远。`snap-distance` 控制下坡或下台阶后的最大贴地距离。两个值均为非负世界单位，设为 0 可分别关闭。向上移动和从空中开始的移动继续使用本次传入的位移，跳过踏步与吸附。恒定零位移在编译时折叠为原位置。 [地面行走示例](../examples/puzzle3d/sphere_walk.xr)

`lights` 接受灯光记录列表，记录名可以自定。以下字段参与类型检查。

```xr
struct SceneLight3D {
    kind: string,
    x: float, y: float, z: float,
    yaw: float, elevation: float,
    intensity: float, color: color,
    range: float, inner-angle: float, outer-angle: float,
}
```

- `"directional"` 提供方向光。偏航和仰角都为 0 时，光沿世界的 −Z 方向传播。
- `"point"` 从 `x`、`y`、`z` 向各方向发光，缺省使用平方反比衰减。
- `"spot"` 在点光基础上沿一个锥形区域发光，`inner-angle` 和 `outer-angle` 是以度为单位的半角。内锥保持最大亮度，外锥边缘平滑衰减到零。

`intensity` 是线性强度，`color` 是 sRGB 颜色。点光和聚光灯的 `range: 0` 表示无限范围，正值表示衰减到零的位置。每个视口读取前 16 条记录，零强度和无效记录会跳过。`ambient-color` 与 `ambient-intensity` 控制常量环境光，默认分别为白色和 1。

点光和聚光灯可在 `Light3D`、`lights` 记录或 `imported-light-overrides` 中设置 `constant-fade`、`linear-fade` 和 `quadratic-fade`。三个字段都是 `float`。对距离 `d`（世界单位），直接光强乘以 `1 / (constant-fade + linear-fade * d + quadratic-fade * d²)`。默认系数为 `(0, 0, 1)`。例如 `(1, 0, 0)` 在光照范围内保持等强度，`(0, 1, 0)` 使用距离反比。负系数归零，非有限值使用原值，三个系数均为零时按 `(1, 0, 0)` 处理。

光源的 `range` 和聚光锥在距离衰减之外继续作用。模型材质、粒子、体积雾与烘焙的直接光共用上述规则。变更系数会更新灯光缓冲，可复用原阴影图。在示例中切换 **Constant**、**Linear**、**Quadratic**，可同时对照声明式点光和记录式聚光灯。 [逐灯距离衰减示例](../examples/puzzle3d/light_falloff.xr)

灯光记录支持可选的 `scope: string`，填入 `model` 中的节点 ID 后，该灯只照亮这个节点和它通过 `parent` 包含的所有后代。组节点可以省略网格，组里的实例表和各级 LOD 都沿用所属节点的作用域。默认空字符串照亮整个视口。找不到节点、ID 重复或节点不可见时，本帧停用该灯。编辑内联灯光记录时，LSP 可补全同一视口中已知的节点 ID，并跳到其定义。

带作用域的灯跳过实时阴影图和体积雾光散射。离线烘焙的直接光按相同子树过滤受光表面与投影物体，反弹光仍可以传播到子树之外。使用混合烘焙时，可给该灯设置 `bake-mode: "all"` 来烘焙直接光和阴影。只换 `scope` 会更新灯光缓冲，保持实例缓冲和绘制批次复用。 [灯光作用域示例](../examples/puzzle3d/light_scope.xr)

在 `Light3D` 或灯光记录中设置 `ambient-color: color` 可给单盏灯增加环境补光，默认黑色。补光以线性 RGB 相加，跟随灯的显隐、图层以及 `scope`，照亮范围内的漫反射材质。补光颜色独立于直射光的 `color`、`intensity`、距离、光锥和阴影。将 `intensity` 设为 0 可以只保留补光，此时该灯也无需阴影图。视口的常量环境光与逐灯补光可以叠加。

补光与环境漫反射共用材质遮蔽和自定义环境着色入口。烘焙光照按照灯的 `bake-mode` 和烘焙模式取样。精灵和拖尾可通过 `particle-lights` 使用逐灯补光，作用域按发射器所属节点判定。运行 `bazel run //examples/puzzle3d:play_light_scope -- --ambient` 可验证蓝色声明式点光、红色记录式方向光及不受漫反射补光影响的纯金属和 unlit 材质。 [逐灯补光示例](../examples/puzzle3d/light_ambient.xr)

灯光记录的可选 `parent: string` 将方向光、点光或聚光灯挂到模型里的节点。点光和聚光灯的局部位置继承父变换。方向光和聚光灯的照射方向继承旋转，光照范围仍以世界单位计。隐藏父节点、无效父引用或灯光行上的 `visible: false` 会停用该光源。移动灯光时，在同一视口的阴影图布局和投影物体保持一致的情况下，可以保留未变化的深度层。

导入 glTF 的 `KHR_lights_punctual` 时，方向光、点光和聚光灯保留线性 RGB、强度、范围和聚光锥。灯光位置跟随节点和动画，方向取旋转，节点缩放只作用于灯光的位置。只包含灯光和动画的 glTF 也可以作为场景行引用。隐藏源行或父节点会隐藏它的灯光。 [导入布光示例](../examples/puzzle3d/punctual_lights.xr)

`imported-lights` 默认为 `true`。同时有手写灯光和导入灯光时，视口先使用 `lights` 中的灯，再使用 glTF 的灯，总数最多 16。启用 `shadows` 时导入灯光也可投影。切换镜头或几何 LOD 时沿用主场景灯光，`light_buffer_uploads` 可查看 GPU 灯光缓冲区上传次数。悬停 `@mesh-url` 可查看 glTF 灯名和类型。

在加载 glTF 的模型行添加 `imported-light-overrides: [record]` 可以调节单盏导入灯。每行的 `node: string` 指向灯光所在节点，支持唯一节点名、完整路径或 `"#索引"`。可选字段包括 `enabled: bool`、`intensity-multiplier: float`、`tint: color`、`casts-shadow: bool` 和三个距离衰减系数。默认启用、强度倍率为 1、色调为白色，投影沿用导入后的设置。倍率为 0 或 `enabled: false` 时跳过该灯。色调先转为线性 RGB 再乘入灯光颜色。多个条目解析到同一节点时采用最后一条，找不到或不唯一的节点会跳过。

更改覆盖会更新灯光和受影响的阴影，灯光的位姿仍随 glTF 动画和父节点更新。`MeshLoader3D.asset` 与内嵌 `@mesh-url(...)` 共用这套设置。应用可以通过 `Scene3D.mesh-node-indices(asset, "light")` 列出灯光节点，VS Code 也会在行内覆盖记录中补全这些选择器。运行 `bazel run //examples/puzzle3d:play_punctual_lights`，打开「调节主灯」后可单独控制点光。 [导入灯光示例](../examples/puzzle3d/punctual_lights.xr)

省略 `lights` 且没有启用的导入灯组时，`light-yaw` 和 `light-elevation` 控制默认方向光。可绑定空灯光列表并关闭 `imported-lights`，只保留环境光。

在视口上设置 `shadows: true` 启用实时阴影，默认关闭。每个视口按灯光列表顺序为前四盏开启投影的灯光生成深度图。方向光默认使用一个深度图，聚光灯使用一个深度图。点光沿六个立方体朝向投影，只渲染与投影物体相交的面。`shadow-map-size` 指定默认深度图的边长，值限制在 128 到 4096 像素，默认 1024。当多个灯和面超过单组 64 MiB 的纹理预算时，渲染器会降低深度图分辨率。`shadow-bias` 控制深度比较的偏移，默认 0.001。出现自阴影时可以稍微提高偏移。

灯光记录也可用 `shadow-map-size: int` 指定这一盏灯的阴影分辨率，值为 0 时沿用视口默认值。不同尺寸的深度图按区域打包在同一个纹理数组中，PCF 采样保持在各自区域内。修改一盏灯的尺寸时，图集容量允许的话，其他灯继续沿用原区域和已经绘制的深度。视口可用 `shadow-map-precision: "depth16"` 选择 16 位归一化深度，或者用默认的 `"depth32"` 保留 32 位浮点深度。相同图集尺寸下，16 位格式的纹理存储是 32 位的一半。Rust 可读取 `shadow_atlas_bytes` 查看当前图集的逻辑纹理与采样缓冲区字节数。

灯光记录可用 `shadow-map-precision: string` 覆盖视口，支持 `"depth16"`、`"depth32"` 和 `"inherit"`。所有灯选择相同精度时，用原生深度纹理和硬件比较采样。混合精度时，32 位图继续使用硬件比较，GPU 将原生渲染的 16 位值按两个一组存入采样缓冲区，再用着色器做深度比较和 PCF。打包只在该阴影图改变时发生。缓冲区扩容时，可以直接复制内容仍然有效的图。Rust 可用 `shadow_packed_passes` 查看打包次数。 [阴影图集示例](../examples/puzzle3d/shadow_atlas.xr)

灯光记录可以声明 `casts-shadow: bool`，物体记录可以声明 `casts-shadow: bool` 和 `receives-shadow: bool`。字段省略时按 `true` 处理。阴影只减弱相应灯光的直接光照。环境光、自发光和 unlit 材质按原有规则显示。`MASK` 按材质的 alpha 阈值投影，`BLEND` 的半透明图元可以接收阴影。绕视和改变光强时复用深度图，移动投影物体、移动点光源或调整光照方向时更新。对于点光源，偏移量按阴影视锥的最远距离缩放，以保留远处遮挡的精度。

当窗口纹理或命名捕获通过 `base-item` 提供透明遮罩时，更新该输入只刷新采样它的阴影图块。环境光遮蔽也会根据深度通道采样的纹理更新遮挡结果。不透明材质更新颜色贴图时，可复用已有深度与阴影。 [实时遮罩用例](../tests/published_capture.xr)

每盏灯的记录可用 `shadow-filter: string` 选择 `"hard"`、`"bilinear"`、`"pcf4"`、`"pcf8"`、`"pcf16"`、`"pcf32"` 或 `"pcf64"`。默认 `"bilinear"` 插值相邻深度比较结果。`"hard"` 比较一个深度像素，PCF 模式按名称执行 4 到 64 次过滤采样。32 和 64 次采样使用同样覆盖整块软边的圆盘分布。点光源按每个采样方向选立方体面，软边可跨面连续过滤。

`Light3D` 和灯光记录都支持 `shadow-sampling: string`。默认 `"fixed"` 在所有接收点使用同一个采样盘方向。`"blue-noise"` 按光照空间的纹素旋转 PCF 采样盘，将软边上的规则条纹打散。采样数量和软边半径由过滤方式和半径决定。方向光、聚光灯和点光源均支持此设置，切换时可沿用已有深度图。硬阴影、双线性过滤和零半径沿用各自的单次比较。

`shadow-radius: float` 以深度图像素为单位控制 PCF 半径，默认 2，范围 0 到 16。可用非负的 `shadow-world-radius: float` 改用世界单位。在方向光的各级联和聚光灯的接收深度处，渲染器使用实际的光投影换算半径。点光沿接收点所在射线的切平面构造采样圆盘。增大阴影分辨率时，世界单位的软边宽度更稳定。把当前半径设为 0 会使用单次双线性比较。省略世界半径或设为负值时使用像素半径。`shadow-strength: float` 控制遮挡量，默认 1，范围 0 到 1，设为 0 时跳过阴影采样。灯光记录的 `shadow-bias: float` 可以覆盖视口的偏移量，有效范围 0 到 0.05。过滤方式、半径、强度和接收偏移都在采样时生效，可继续复用已有深度图。 [阴影过滤示例](../examples/puzzle3d/shadow_filters.xr)

方向光可以用 `shadow-cascades` 将相机深度范围分成 1 到 4 级，默认 1。近处切片覆盖更小的世界范围，能用相同分辨率分辨更细的阴影。级联数量大于 1 时，`shadow-distance` 设置从相机开始的最远投影距离，0 表示按场景范围计算。`shadow-split-balance` 在均匀分割（0）和对数分割（1）之间插值，默认 0.5。`shadow-cascade-blend` 控制相邻切片的过渡比例，范围 0 到 1，默认 0.1。

灯光记录可用正数 `shadow-map-far: float` 限定这一盏灯的阴影距离。方向光从当前相机沿视深度截取范围，即使只有一级阴影图也能限制覆盖距离。点光和聚光灯从光源位置按世界单位量距离，边界外仍保留直接光。默认 0 表示使用视口或场景推导的范围。

方向光记录可覆盖视口的 `shadow-cascades: int`、`shadow-split-balance: float` 和 `shadow-cascade-blend: float`。每盏灯还可以用 `shadow-split-1`、`shadow-split-2`、`shadow-split-3` 指定一个或多个分点。值在 0 和 1 之间，以相机近面到该灯阴影远端为区间。未指定的位置按自动分布在相邻已指定分点之间插值。顺序交错的分点使用自动分布。

`shadow-lock-texels: bool` 默认为 `true`。它用固定宽度及与世界纹素网格对齐的投影，使轻微相机变化可以复用已有深度图。设为 `false` 时使用更贴合相机截面的边界，镜头变化时会更频繁重绘。各灯在固定图集分辨率和剩余容量内可以独立更新阴影。即使点光缩短范围后有空面，其他灯的深度层也可以保持原位置。 [逐灯阴影投影示例](../examples/puzzle3d/shadow_projection.xr)相机画面外的物体也可以给画面内的表面投影。

阴影调试辅助线在 `SceneView3D` 上独立开关，可组合使用。它们从启用的实时阴影通道读取数据，在当前相机下叠加绘制。

| 属性 | 显示内容 |
| --- | --- |
| `shadow-debug-cascades` | 参考相机的级联切分范围，各级用不同颜色。 |
| `shadow-debug-light-volumes` | 保存在阴影图中的投影体，包括各级联和点光源实际绘制的立方体面。 |
| `shadow-debug-casters`、`shadow-debug-receivers` | 投影和接收阴影的物体包围盒。实例表共享的包围盒只绘制一次。 |
| `shadow-debug-intersections` | 物体包围盒与各级联视锥的相交轮廓。 |

启用 `shadow-freeze-camera: true` 后，方向光的级联拟合和着色时的级联选择沿用冻结时的参考相机。当前相机可以继续移动，灯和投影物体变化仍会更新阴影。关闭冻结后，下次绘制使用当前相机。辅助线复用已有阴影图，使用同一参考坐标时也可复用线框缓冲。 [阴影调试示例](../examples/puzzle3d/shadow_debug.xr)

使用 `environment: @environment-url("models/studio.hdr")` 加载 Radiance HDR 环境探针。资源路径相对声明所在的 `.xr`，Bazel 应用要把文件加入 `xr_ui_library(assets = [...])`。探针图像最多 8 Mi 像素，文件最多 16 MiB。编译器预计算漫反射和按粗糙度分层的立方体反射，AOT 嵌入结果，解释器按资源内容缓存。环境光与已有的方向光、聚光灯和点光叠加。

`environment-yaw`、`environment-pitch` 和 `environment-roll` 是以度计的环境探针旋转，默认均为 0。实时光照和离线烘焙共享世界到探针的偏航、俯仰、滚转变换。`environment-intensity` 调整环境光与继承该强度的天空盒，默认 1。`environment-skybox` 默认关闭。加载探针时，视口在线性 HDR 颜色空间完成透明混合，再通过色调映射输出。`scene-exposure` 调整整个 3D 视口的曝光，默认 1。旋转环境、移动相机或调整曝光会复用 GPU 上的环境纹理。

`environment-horizon: float` 默认 0，范围 0–1。它衰减探针局部坐标中地平线以下的光，1 表示屏蔽整个下半球。漫反射混合完整和上半球的球谐系数，镜面反射使用遮罩后预过滤的粗糙度 mip。可见天空盒仍显示完整的天空。烘焙时直接用相同的方向变换、遮罩和采样概率。GPU 会复用同一来源和遮罩强度的结果。Rust 可查询 `environment_horizon_prefilters` 查看 HDR 文件探针的预过滤次数。 [环境探针方向示例](../examples/puzzle3d/probe_controls.xr)

#### 材质环境光探针

材质记录可设置 `light-probe: string`，用 `@environment-url("models/probe-amber.hdr")` 指定自己的 HDR 环境。它为该材质提供漫反射、镜面反射和清漆等环境光。同一个模型可以通过 `material-slots` 为各个槽选择不同的探针。空字符串清除该槽继承的材质探针，回到视口的环境光。

视口的 `environment-intensity` 和 `environment-horizon` 同样应用于材质探针。材质探针以资源自己的方向采样，视口的环境旋转继续控制场景探针。局部反射探针可用时，该模型使用局部的镜面反射和视口的漫反射环境光。若同时指定 `specular-reflection-map`，贴图仍提供显式的镜面反射，漫反射由当前生效的环境探针提供。天空盒和离线光照贴图烘焙使用场景环境。

AOT 与解释器共用 HDR 预处理和 GPU 立方体缓存。多个材质可共享同一个探针，切换已缓存的探针可以复用网格缓冲。 [材质环境光示例](../examples/puzzle3d/material_probe.xr)

#### 程序化天空

`environment-sky` 接受一个自定义记录，用半球渐变和太阳生成 HDR 环境。可按需要声明以下字段，省略的字段使用默认值。开启 `environment-skybox` 可见到同一个环境的背景，漫反射、镜面反射和光照烘焙也读取它。记录省略 `enabled` 时默认启用。设为 `false` 会使用 `environment` 提供的文件探针。

| 字段 | 类型与含义 |
| --- | --- |
| `sky-horizon-color`、`sky-top-color` | `color`，天空地平线和天顶色。 |
| `ground-horizon-color`、`ground-bottom-color` | `color`，地平线下方和地面底色。 |
| `sky-curve`、`ground-curve` | `float`，各半球的渐变指数，默认 0.8、0.9。 |
| `sky-energy`、`ground-energy` | `float`，线性颜色乘数，默认 1、0.6。 |
| `sun-latitude`、`sun-longitude` | `float`，以度计的太阳仰角与方位，默认 25、0。方位 0 沿世界 +Z。 |
| `sun-color`、`sun-energy` | `color` 与 `float`，太阳的线性颜色和能量，能量默认 18。 |
| `sun-angle-min`、`sun-angle-max`、`sun-curve` | `float`，太阳开始衰减的角度、完全衰减的角度和衰减指数，默认 2°、6°、1。 |
| `resolution` | `int`，立方体面尺寸，范围 32–256，向上取 2 的幂，默认 128。 |

程序化天空由 GPU 直接生成含粗糙度 mip 的浮点反射立方体。可见背景按像素用同一套天空函数求值，太阳边缘独立于反射纹理的分辨率。每个渲染器保留最近四种天空参数。相机、全局环境的旋转与强度，以及天空盒可见性使用已有立方体。Rust 可用 `procedural_sky_generations` 查看新生成的纹理数。 [程序化天空示例](../examples/puzzle3d/procedural_sky.xr)

开启 `environment-skybox` 后，可用 `skybox-texture: @texture-url("models/sky.ktx2")` 直接显示预制立方体贴图。输入也可以由六张独立面图组成。这个入口保留文件的面尺寸和 mip，绕过环境贴图的重采样与预过滤。背景、材质、后处理和预制反射探针可共用同一资源的一次 GPU 上传。单层文件始终采样基础层。示例中的 **KTX2** 开关可切换到预制天空盒，勾选 **模糊** 可以看到文件里单独存储的金色 mip。 [独立天空盒示例](../examples/puzzle3d/skybox.xr)

背景依次选择有效的预制立方体、启用的 `skybox-sky` 程序天空、`skybox-source: @environment-url("models/cube.hdr")`，最后沿用受光环境。空资源键、缺失资源或二维图片会沿该顺序回退。背景输入独立于全局环境光和光照烘焙。命名颜色捕获和启用了 `capture-skybox` 的实时反射探针也会看到当前天空盒。

#### WGSL 天空

天空记录可以设置 `shader: @sky-shader-url("effects/sky.wgsl")` 和 `shader-parameters: vector3d`。WGSL 文件定义 `scene_sky(direction: vec3<f32>, parameters: vec3<f32>) -> vec3<f32>`，输入为归一化方向和记录参数，返回场景线性 HDR RGB。路径相对于声明它的 `.xr` 文件，并在 Bazel 的 `assets` 中声明。

绑定 `environment-sky` 可用天空照亮漫反射表面和金属反射。开启 `environment-skybox` 可显示同一张立方体，也可以用 `skybox-sky` 单独指定背景。只显示无模糊背景时，GPU 只生成基础立方体。IBL 的粗糙度 mip 按 `ibl-samples` 过滤，默认 32，上限 1024。天空记录的 `resolution` 使用 32 到 256 的 2 次幂。相机移动可复用已有立方体。CPU 离线光照烘焙使用 HDR 图像或内置解析天空。 [WGSL 天空示例](../examples/puzzle3d/program_sky.xr)

`ibl-render-frames: int` 默认为 0，表示在同一帧完成 IBL。正数将样本分摊到指定数量的帧，最多为样本数。随后还需一帧做归一化和漫反射计算。构建期间使用上一次完成的环境光，无模糊的天空背景可以即时更新。连续编辑时，当前任务完成后再采用最新参数。 [可编程天空示例](../examples/puzzle3d/program_sky.xr)

用 `skybox-mode: string` 选择可见背景的求值方式。默认 `"cubemap"` 采样天空立方体，并支持 `skybox-blur`。`"screen-space-full"`、`"screen-space-half"` 和 `"screen-space-quarter"` 按视口光栅分辨率的全尺寸、每轴一半或每轴四分之一求值。低分辨率背景由 GPU 线性放大。屏幕空间背景沿用天空方向、亮度和雾的设置，IBL 继续使用独立的立方体。只显示屏幕空间背景时，天空着色器直接生成 2D HDR 图像。 [天空模式示例](../examples/puzzle3d/program_sky.xr)

天空记录的 `shader-textures` 接受前四条采样记录。用 `texture: @texture-url(...)` 绑定 PNG、JPEG、静态 WebP 或 KTX/KTX2 立方体，也可用 `data` 绑定 `texturedata2d` 或 `texturedata3d`。采样记录沿用 `color-space`、`enabled`、`filter`、`min-filter`、`mag-filter`、`mip-filter`、`wrap-u` 和 `wrap-v`。二维贴图和体数据的颜色默认按 sRGB 解码。体数据的 W 轴也可配置 `wrap-w`，缺省使用边缘钳位。

WGSL 可以用 `sky_texture(index, uv)`、`sky_cubemap(index, direction)` 和 `sky_volume(index, uvw)` 读取三种资源。索引从 0 开始，`_lod` 版本在最后接收 mip 级别。用 `sky_has_texture`、`sky_has_cubemap` 或 `sky_has_volume` 查询对应类型的槽位。关闭一个输入会保留其索引，读取空槽或维度不同的槽返回零向量。屏幕空间背景和 IBL 共用纹理上传。 [纹理天空示例](../examples/puzzle3d/program_sky.xr)

`shader-uniforms` 可以绑定一个命名记录。WGSL 声明 `struct SkyUniforms` 后，用 `sky_uniforms()` 读取这些字段。字段按名称匹配，`.xr` 名称中的连字符对应 WGSL 的下划线。编译器生成 GPU uniform 布局，修改值时复用着色器管线。记录缺少某个字段或字段值与 WGSL 类型不匹配时，该字段采用零值。

| `.xr` 字段类型 | WGSL 字段类型 |
| --- | --- |
| `bool` | `bool` |
| `int` | `i32`、`u32` 或 `f32` |
| `float`、`length`、`percent` | `f32` |
| `point2d`、`vector2d` | `vec2<f32>` |
| `point3d`、`vector3d` | `vec3<f32>` |
| `color`、`quaternion3d` | `vec4<f32>` |
| `transform2d` | `mat3x3<f32>` |

颜色以线性 RGB 与原始 alpha 传入，四元数按 XYZW 排列，二维变换按齐次矩阵列顺序传入。 [天空参数示例](/Users/sunjiahe/coding/xrack/examples/puzzle3d/program_sky.xr)

`skybox-yaw`、`skybox-pitch`、`skybox-roll` 是角度制的三轴控制，按偏航、俯仰、滚转的顺序把世界方向变换到天空盒局部空间。`skybox-intensity` 为线性强度，范围 0–100。`skybox-blur` 在 0–1 间选择背景 mip，默认 0。预制立方体使用文件里的 mip 级别，并在线性光空间插值。独立来源的角度默认 0、强度默认 1，沿用受光环境时从该环境继承角度和强度。纯程序化背景在清晰模式下直接求值，开启模糊时会准备反射立方体。 [独立天空盒示例](../examples/puzzle3d/skybox.xr)

`@environment-url` 接受 2:1 等距柱状全景、6:1 的六面横条和 4:3 的横向十字图，文件使用 Radiance RGBE `.hdr`。横条从左到右依次为 `+X -X +Y -Y +Z -Z`。十字图的布局如下。

```text
    +Y
-X  +Z  +X  -Z
    -Y
```

`@environment-url` 也接受 `.ktx` 和 `.ktx2` 立方体贴图。每面必须是同尺寸的正方形，按 `+X -X +Y -Y +Z -Z` 存储。支持 RGB/RGBA 的 8 位线性或 sRGB、浮点 16/32 位以及 RGB9E5；KTX2 支持未压缩的像素，以及 Zstandard 或 ZLIB 封装。sRGB 通道先转为线性光，KTX 中声明的轴方向会映射到场景采样方向。XRack 用基础层生成自己的粗糙度 mip。

KTX 与 HDR 走相同的环境资源入口，可绑定到 `environment`、`skybox-source` 或局部反射探针的 `source`。运行 `bazel run //examples/puzzle3d:play_cube_environment`，或选择 `CubeEnvironmentDemo` 的预览，可切换同一组六面的 KTX 和 KTX2 编码，并独立观察 IBL 与局部反射。 [KTX 环境示例](../examples/puzzle3d/cube_environment.xr)

立方体图集按各面的立体角累积漫反射，并跨面采样预过滤镜面 mip。用作背景或受光环境时，同一文件可以共享已加载的 GPU 纹理。

`reflection-probes` 为同一视口中的模型提供局部 HDR 镜面反射。探针记录需要 `position: point3d` 和 `box-size: vector3d`。使用 `source: @environment-url("models/room.hdr")` 加载 HDR 全景。未指定文件来源时会从场景捕获。`position` 是世界空间采样中心。把 `box-size` 设为世界轴对齐盒体的三条边长，三个分量均须大于零。可用 `box-offset: vector3d` 将影响盒相对采样中心平移，默认零。

探针也可以声明 `texture: string` 并绑定 `texture: @texture-url("models/room.ktx2")`。非空的 `texture` 优先于 `source`，需要是一张立方体贴图，支持 KTX、KTX2 或六张独立面图。渲染器直接采样文件里的线性辐射与粗糙度 mip，不再捕获场景或生成过滤层。单层文件在所有粗糙度下均采样基础层。资源与材质、后处理和纹理预加载共用一次 GPU 上传。资源键缺失或指向 2D 贴图时跳过该探针，模型沿用现有的反射回退。将 `texture` 设为空字符串可回到 `source` 或场景捕获。在 [预制反射探针示例](../examples/puzzle3d/reflection_cubemap.xr) 中切换 **Smooth** 和 **Rough**，可看到文件自带的金色粗糙层。点 **Turn probe** 或 **Capture** 可验证挂载旋转和命名捕获。

视口先按可见性、图层和 LOD 筛选，再读取前八个探针。从包含模型原点的盒中选采样中心最近的探针。距离相同时按记录顺序选取。模型行可用 `receives-reflections: false` 关闭局部反射，或通过移动模型进入另一个盒。盒外模型使用全局环境的镜面反射。全局环境还提供天空和漫反射。`parallax-correction: true` 根据反射射线在盒体上的出口方向查找局部纹理，默认关闭。探针记录的 `yaw`、`pitch`、`roll` 以度旋转采样方向，默认均为 0。视差修正先计算盒体出口，再应用采样旋转。只修改采样旋转可复用文件贴图或实时捕获的立方体。`intensity` 和 `visible` 的默认值分别为 1 和 `true`。

探针可用 `parent: string` 挂到场景节点，并用 `parent-node: string` 选择导入资产内的节点名或完整路径。挂载时，`position`、`box-size` 和 `box-offset` 都使用挂点坐标。影响盒、视差校正和调试线框共享同一仿射变换。文件全景和预制立方体跟随挂点旋转，实时立方体仍沿世界轴捕获并使用移动后的采样中心。挂点隐藏、无效或位于未选中的 LOD 分支时跳过该探针。命名颜色捕获使用自己的相机和图层，包括只使用命名捕获的视口。相同采样中心和捕获输入可共用立方体。VS Code 在探针记录中支持挂点补全、定义跳转和导入节点选择器补全。 [挂载探针示例](../examples/puzzle3d/subtree_lod_probes.xr)

局部探针沿用 HDR 预滤波和 GPU 纹理缓存。移动镜头时可以复用网格与实例缓冲。同一批次内相邻且使用同一探针的模型仍可合批。探针绑定属于绘制更新。 [局部反射示例](../examples/puzzle3d/reflection_probes.xr)

探针记录可以用 `debug-view: bool` 显示青色影响盒和橙色采样中心，默认关闭。辅助线按场景深度遮挡，在视口后处理完成后叠加。使用默认的按变化刷新模式时，仅切换辅助线会复用现有反射贴图和命名捕获。运行 `bazel run //examples/puzzle3d:play_live_reflections`，点击 **探针范围** 即可查看。 [实时场景反射示例](../examples/puzzle3d/live_reflections.xr)

场景捕获为匹配接收模型的探针渲染六个 HDR 面，并在 GPU 上为不同粗糙度生成 mip。`capture-size: int` 指定每面请求的像素尺寸，默认 128，范围为 32 到 2048。模型记录可用 `casts-reflections: false` 退出捕获。捕获使用当前视口的场景灯光、全局环境和匹配的层。本地探针从全局环境获取反射输入，避免构成立方体捕获的递归依赖。

实际尺寸受设备限制与每个渲染器 576 MiB 的立方体纹理缓存预算约束。预算包含已发布、正在录制和备用的六面贴图及其 mip。空间不足时先释放备用纹理，再将新捕获的边长减半到可用尺寸。已有贴图会继续用于绘制，直到新一轮捕获与预滤波完成。预算在开始新捕获时检查，已就绪的缓存可继续使用。Rust 端可用 `reflection_last_face_size`、`reflection_cubemap_bytes` 和 `reflection_size_reductions` 查看实际尺寸、缓存逻辑字节数与降档次数。高分辨率仍可用下文的分帧预算控制每帧工作量。

在 [探针背景示例](../examples/puzzle3d/probe_background.xr) 中开启 **Reflect card**，再把 `probe-size` 从 64 改为 512 或 2048，可观察左侧探针的尺寸变化。把 `face-budget` 设为 1 可以每帧捕获一个面，`texel-budget` 控制预滤波进度。

探针记录可用 `clear-color: color` 自定义立方体的清屏色。颜色的 RGB 会转换为线性辐射值，立方体背景保持不透明。省略字段时沿用视口的 `scene-background`。`capture-skybox: bool` 默认开启，允许视口天空盒覆盖探针的清屏色。关掉它会把天空盒从探针捕获中移除，视口天空与环境光继续按各自的设置生效。文件全景直接使用自己的图像。有显式清屏色且没有天空、可反射几何或粒子时，渲染器只清理 6 个单像素面，按原有分帧规则发布结果，无需粗糙度预滤波。 [独立探针背景示例](../examples/puzzle3d/probe_background.xr)

实时反射探针默认继承视口剖切，并按采集图层解析声明式 `SectionPlane3D`。被剖切模型的封口沿用该模型是否参与反射的设置。`ReflectionProbe3D.capture-sections: false` 或反射探针记录里的同名字段可独立关闭剖切。分帧采集的六个面使用同一份剖切状态。移动平面、改变封口颜色或切换捕获选项会让 `on-change` 探针重新采集。`first-frame` 探针沿用已发布的结果，可修改 `capture-revision` 刷新。 [反射剖切示例](../examples/puzzle3d/section_reflections.xr)


`refresh-mode: "on-change"` 在捕获输入变化时刷新，且为默认模式。`"first-frame"` 保留初次捕获的内容，适合静态布景。`"every-frame"` 在视口绘制时更新。`capture-revision: int` 可显式请求刷新。改变探针位置或面尺寸也会更新捕获。仅移动观察相机时，按变化刷新的探针可以复用现有立方体贴图。`cache-rendering` 也会跟踪立方体贴图版本。Rust 可查询 `reflection_cubemap_updates`、`reflection_capture_faces` 和 `reflection_prefilter_passes`。 [实时场景反射示例](../examples/puzzle3d/live_reflections.xr)

`time-slicing: "none"` 默认在同一帧完成捕获和预滤波。`"individual-faces"` 分六帧捕获六面，再分六帧逐面生成 mip。`"all-faces-at-once"` 在第一帧捕获六面，之后每帧为六面生成一级粗糙度 mip。两种分帧模式都按每个探针调度。

分帧捕获使用开始时的场景和探针位置。使用 `"all-faces-at-once"` 刷新同尺寸、同位置的探针时，六个基础面就绪后先更新光滑反射。较粗糙的反射继续使用上一张贴图的 mip。每级 mip 的六面完成后一起更新，临界粗糙度仍使用正常的 mip 插值。视口缓存跟踪每次发布。初次捕获期间使用全局环境。探针改变尺寸或位置、GPU 缓存无法为分帧 mip 预留空间，或采用其他分帧模式时，继续等待完整贴图。按变化刷新时，捕获期间的新输入会安排到下一轮。原生窗口和 VS Code 预览会按需请求帧，直到当前任务收尾。

在 [探针背景示例](../examples/puzzle3d/probe_background.xr) 中把 `compare-roughness` 和 `caster` 设为 `true`，把 `slicing` 设为 `"all-faces-at-once"`。等两个球的初始反射稳定后，点击 **Swap color**。将 `texel-budget` 设为 600 可以放慢变化，便于比较两种粗糙度。

逐面捕获每帧绘制一个基础面，六个基础面共享任务启动时读取的命名捕获与实时 2D 项目纹理。上游重绘被保留的图像时才分配新纹理。启用 2D mip 链时，探针保留它实际采样的 mip 链，原始 2D 捕获可以继续复用。最后一个基础面提交后释放保留的输入，接下来的过滤只读取立方体自身。按变化刷新会跟踪探针实际使用的 2D 源。

运行 `bazel run //examples/puzzle3d:play_probe_capture_feed`，点 **逐面捕获**、**控件贴图** 后切换源画面，可以同时观察实时小窗和分帧更新的镜面。**开启 Mip** 可对照带 mip 的控件贴图。

同一个 `SceneView3D` 的探针可共享四项帧预算。把同名属性设在 `Window` 或 `ApplicationWindow` 上，就能限制这个窗口内所有视口的合计工作量。

| 属性 | 每帧上限 |
| --- | --- |
| `reflection-faces-per-frame: int` | 渲染到立方体的基础面数。 |
| `reflection-capture-texels-per-frame: int` | 基础面像素预算，每个面按实际宽高相乘计费。若一个面的面积大于该范围的预算，该范围可在尚未录制基础面的帧处理这一面。 |
| `reflection-filter-passes-per-frame: int` | 粗糙度预滤波提交次数。每次处理一个完整或部分 mip 面。 |
| `reflection-filter-texels-per-frame: int` | 预滤波处理的 texel 数。预算小于一个 mip 面时按区域分帧。 |

每项默认 0，工作量由 `time-slicing` 决定。正数可进一步限制任何模式。等待最久的探针优先推进，预算中途变化时接着处理原任务。部分面沿用已经写入的区域和同一组滤波采样。跨帧基础面共用任务启动时的输入。采用逐级发布时，跨帧处理的 mip 会先暂存在同尺寸的临时纹理中，六面全部就绪后才进入采样。Rust 可通过 `reflection_prefilter_texels` 读取提交过滤的 texel 数。上游命名捕获沿用自己的调度。

视口预算和整窗预算同时生效时，实际捕获会扣减两者的剩余额度。基础面完整录制后才开始它的后续处理。一个超出额度的整面会用完对应范围当帧的基础面像素预算，预滤波仍使用独立额度。整窗的基础面与预滤波各自按等待顺序轮换视口。Rust 可用 `reflection_capture_texels` 读取实际录制的基础面像素数。在 [探针背景示例](../examples/puzzle3d/probe_background.xr) 中把 `window-face-budget` 设为 1 后，两个视口合计每帧最多捕获一个面。也可以把 `window-capture-budget` 设为 4096，按像素调度不同尺寸的探针。

在 [命名捕获示例](../examples/puzzle3d/probe_capture_feed.xr) 点 **限制帧预算** 可启用两个探针，并将每帧工作量限制为 1 个基础面、2 次过滤和 128 个过滤 texel。

结合 `TouchArea` 的本地指针坐标，可以调用 `Scene3D.pick` 取得最近可见物体的 ID。传入和视口一致的记录模型、相机属性和布局尺寸。空 ID 的物体仍会遮挡后方物体。Rust 宿主可以通过 `xrack_runtime::scene3d::raycast` 发出世界空间射线，获取命中的 ID、距离、位置和法线。查看 [3D 解谜示例](../examples/puzzle3d/README.md) 中的绕视、拾取和原生 Play。

#### 指定模型拾取

可以在拾取参数末尾、可选层掩码之前传入行索引或行索引列表。 `Scene3D.hit-row`、`Scene3D.hit-row-camera` 和 `Scene3D.ray-hit-row` 返回指定行的 `hit3d`。对应的 `Scene3D.hit-subset`、`Scene3D.hit-subset-camera` 和 `Scene3D.ray-hit-subset` 返回候选行的 `[hit3d]`，从近到远排列。 `hit-row` 和 `hit-subset` 使用绕视相机，带 `-camera` 的版本用指定相机，`ray-hit-` 系列用世界射线。重复及越界索引会被忽略，列表可以直接使用框选结果。

行索引从 0 开始。前方模型若不在候选中，仍可以命中后方候选。相机裁剪、`pickable`、层掩码及材质的背面与透明裁切规则继续生效。普通子网格按行合并，属于同一行的不同 glTF 实例可以各自返回命中。大型场景的点选和射线查询共用场景 BVH。 [候选拾取示例](../examples/puzzle3d/filtered_picking.xr)

#### 拾取单个 glTF 实例

`Scene3D.hit-instance`、`Scene3D.hit-instance-camera` 和 `Scene3D.ray-hit-instance` 在相应射线参数之后依次接收 `row-index`、`mesh-node-index`、`instance-index`，最后可以传入层掩码。索引从零开始，可直接使用一次 `hit3d` 的结果。生成的普通几何以 `-1` 表示无导入节点。即使实例在另一个表面之后，也可验证射线是否命中它。相机裁剪、透明度、背面和 `pickable` 继续生效。缺失或无效的地址返回 `valid: false`。 [实例拾取示例](../examples/puzzle3d/instance_picking.xr)

`Scene3D.instance(model, row-index, mesh-node-index, instance-index)` 返回不可变的 `instance3d`。可以直接使用 `hit3d` 的三个索引。普通声明式模型把后两个索引设为 `-1`，普通 glTF 节点保留节点索引并把实例索引设为 `-1`。查询失败时 `valid` 为 `false`。

需要保存一次拾取的实例身份时，用 `view.pick-instance-reference(point)` 或 `view.ray-pick-instance-reference(origin, direction, max-distance)` 取得不透明引用。用 `view.resolve-instance-reference(reference)` 可在之后的帧读出 `instance3d` 的当前变换、颜色和索引。用 `view.hit-instance-reference(point, reference)` 或 `view.ray-hit-instance-reference(origin, direction, max-distance, reference)` 可重测同一个实例的表面。屏幕查询使用当前输入镜头，世界射线沿用视口的世界拾取设置。

记录模型生成的实例表保留源行身份，移行和修改坐标后，保存的引用仍会找到原行。固定表和 glTF 实例使用源节点和原始槽位。目标离开实例窗口、隐藏、卸载或删除时，对应查询返回 `valid: false`。 [实例引用与表面挂点示例](../examples/puzzle3d/surface_anchor.xr)

有效结果提供 `color`、`data-x` 到 `data-w`、`origin`、`axis-x` 到 `axis-z`，以及对象 ID 和源索引。三个世界坐标基保留非均匀缩放和剪切，分别是局部三个单位向量变换后的结果。`Scene3D.instance-camera` 和 `Scene3D.instance-orbit` 使用相应视口选择的 LOD。原始查询使用主网格。相机查询返回模型数据，实例即使被视锥裁掉也可以按索引读取。Python 的 `SceneModel3D` 也提供对应的方法。 [点选读数示例](../examples/puzzle3d/gltf_instance_data.xr)

#### 视口框选

`Scene3D.pick-in-rect(objects, yaw, pitch, distance, viewport, start, end, layer-mask?)` 使用绕视相机，`Scene3D.pick-in-rect-camera(objects, camera, viewport, start, end, layer-mask?)` 使用指定相机。`viewport` 是视口的逻辑尺寸，`start` 和 `end` 是本地逻辑像素中的两个角，任意拖动方向均可。矩形会裁到相机有效画面之内，近远裁剪面和层掩码仍然生效。

返回的 `[int]` 是当前场景模型中从 0 开始的行索引，按行顺序排列。一行中的多个 glTF 子网格只计一次，匿名模型也可框选。可拾取模型的三角面、点或线与框相交时即入选，包括被其他模型遮挡的几何。查询使用当前相机选择的 LOD 和动画姿态，直接计算几何相交。零宽、零高或完全落在画面外的矩形返回空列表。 [框选示例](../examples/puzzle3d/marquee.xr)

#### 最近表面点

`Scene3D.closest-point(objects, origin, radius, layer-mask?)` 在世界空间半径内找最近的可拾取表面。`Scene3D.closest-point-on(objects, object-id, origin, radius, layer-mask?)` 将搜索限定到该 ID 对应的模型。两者返回 `hit3d`，包含命中对象、记录索引、世界与模型坐标、法线、UV 和从查询点到表面的距离。未命中时 `valid` 为 `false`。距离相同时按场景顺序选取。

查询使用动画后、经过父节点与实例变换的三角面。距离使用世界单位，非均匀缩放也会参与计算。它从三角面的任一侧计算几何距离，法线沿用模型朝向。隐藏或 `pickable: false` 的模型会跳过，`collidable` 由球体扫掠等碰撞查询使用。层掩码省略时搜索主层，0 表示任何层都不搜索。半径 0 可查询恰好位于表面上的点。 [吸附标记示例](../examples/puzzle3d/closest_surface.xr)

#### 3D 刚体模拟

`Physics3D.new(gravity: vector3d, timestep: float)` 创建独立的 `physicsworld3d`。重力单位为世界单位每秒平方，固定步长以秒为单位。将世界保存在属性中，后续操作会复用同一模拟和接触状态。

- `Physics3D.add-box(world, center, size, mass, friction, restitution)` 添加盒体，`size` 为完整宽高深。
- `Physics3D.add-sphere(world, center, radius, mass, friction, restitution)` 添加球体。两种形状均以质量 0 创建固定刚体，正质量创建动态刚体。返回的整数句柄属于创建它的世界，0 表示创建失败。
- `Physics3D.add-kinematic-box(world, center, size, rotation, friction, restitution)` 创建由脚本控制的运动学盒体，`rotation` 用度表示偏航、俯仰和滚转。运动学刚体可以推动动态刚体，自身轨迹由脚本决定。
- `Physics3D.set-kinematic-target(world, body, center, rotation)` 将世界空间位姿排入下一步。一次步进前设定多次时，最后一次有效设定生效。读取的位姿在步进后更新。建议每个固定时间步小幅移动平台，让同一步的接触求解带动平台上的物体。
- `Physics3D.step(world)` 推进一步。动态刚体受重力影响，并与同一世界的刚体发生碰撞。动态刚体启用了连续碰撞检测。
- `Physics3D.position(world, body)`、`velocity(world, body)` 和 `rotation(world, body)` 查询位置、线速度和角度。角度向量对应场景行的 `yaw`、`pitch` 和 `roll`，单位为度。绑定会随模拟更新。
- `Physics3D.apply-impulse(world, body, impulse)` 在动态刚体的质心施加冲量。`remove(world, body)` 移除一个刚体，`clear(world)` 清空世界。已移除的句柄不会在同一世界内重新分配。

添加、设定目标、步进、移除和冲量操作写在回调中。示例用 `Timer` 驱动固定步进，也提供暂停和单步。升起平台时，平台的接触力会托起木块。刚体位姿用于更新 `SceneView3D` 的模型行。 [刚体与升降平台示例](../examples/puzzle3d/rigid_bodies.xr)

**刚体触发区**由 `Physics3D.add-box-trigger(world, center, size, rotation)` 创建。它使用同一个物理世界的碰撞形状，`size` 是完整宽高深，`rotation` 使用场景的角度顺序。刚体可以从触发区穿过。触发区之间的重叠不计入报告。

- `Physics3D.trigger-count(world, trigger)` 返回重叠的刚体数量，`trigger-overlaps(world, trigger, body)` 查询指定刚体。
- `Physics3D.trigger-entered(world, trigger)` 和 `trigger-exited(world, trigger)` 返回最近一次已执行步进的调用中发生的刚体句柄列表 `[int]`。推进至少一步后遍历列表即可执行机关逻辑。物体留在区域内时不会重复产生进入报告。
- 删除区域内的刚体会立即更新重叠状态，并在下一次步进报告离开。清空世界也会清除触发区和待处理报告。

示例中，升起的平台将木块送入感应区，降低平台后木块离开。两次变化分别更新界面的进入和离开次数。 [刚体感应区示例](../examples/puzzle3d/rigid_bodies.xr)

**碰撞分组**通过 `Physics3D.set-collision-filter(world, body, group, ignore-groups)` 设置。组索引范围是 0 到 31。忽略掩码使用 32 位无符号整数，第 `i` 位为 1 时忽略第 `i` 组。默认值为组 0、掩码 0。两方中任意一方忽略对方时，该对刚体就不产生接触或感应重叠。连续碰撞检测也使用同一过滤规则。

在回调中设置过滤。步进前仍能读取上一帧的重叠状态。下一次步进会报告过滤引起的离开或进入，物体留在原位也适用。无效句柄或超出范围的数字返回 `false`。示例将木块置于组 1，把感应区设为组 2 并始终忽略组 0。用「感应启用」开关切换是否忽略木块所在的组。 [碰撞分组示例](../examples/puzzle3d/rigid_bodies.xr)

#### 2D 与 3D 的有序触发事件

从 `xrack/ui/trigger_events.xr` 导入 `TriggerEvents`。每个组件观察一个感应区。绑定感应区句柄、已提交的步数和最近一批事件，在物理步进完成后调用 `deliver() -> int`。组件按顺序调用 `entered(body: int)` 和 `exited(body: int)`。需要同时处理两个方向时，可声明 `changed(event: TriggerEvent)`，并读取 `sensor`、`body` 和 `entering`。

```xr
import { TriggerEvents } from "xrack/ui/trigger_events.xr";

reports := TriggerEvents {
    sensor <- root.gate;
    step-count <- Physics3D.step-count(root.world);
    events <- Physics3D.trigger-events(root.world, root.gate);
    entered(body) => { root.gate-open = true; }
}
```

`Physics3D.trigger-events(world, trigger)` 的正数是进入的刚体句柄，负数的绝对值是离开的刚体句柄。`Physics3D.step-count(world)` 统计已执行的固定步，清空世界会重置为 0。2D 使用 `PhysicsWorld2D.step-count` 和 `sensor-events(sensor)` 绑定同一个组件。调用 `PhysicsWorld2D.advance(seconds, max-steps)` 可以推进一批固定步。实际推进后触发一次 `stepped()`，返回值是执行的步数。

在每次有效步进后交付该批事件。对同一批重复调用 `deliver()` 返回 0。推进 0 步会保留上一批快照，适合检查一次进入一旦响应后是否会被重复执行。更换物理世界时，在配置新感应区后先调用 `reset()`，再推进模拟。

**Trigger Relay** 在 2D 与 3D 世界各放两辆小车。A 先占用机关，随后离开，B 穿过并激活检查点。点击 **Advance 0.9 s** 可以在同一批步进内观察顺序 `A− · B+ · B−`。**Repeat delivery** 验证该批已消费。 [Trigger Relay 示例](../examples/relay-outpost/trigger-relay.xr) · [触发事件组件](../crates/xrack/ui/trigger_events.xr)

```sh
bazel run //examples/relay-outpost:play_trigger_relay
```

#### 3D 刚体声明同步

在回调中调用 `Physics3D.sync-bodies(world, bodies)`，把一份刚体记录列表同步到物理世界。每行包含唯一的非空 `id: string`、`body-kind: string`、`position: point3d` 和 `shapes: [Collider]`。`shapes` 使用与 `Physics3D.add-body` 相同的局部碰撞体记录。`body-kind` 可以是 `"fixed"`、`"dynamic"`、`"kinematic"` 或 `"trigger"`。可选字段有 `rotation: vector3d`（默认零角度）、`mass: float`（动态体默认 1）、`friction: float`（默认 0.5）及 `restitution: float`（默认 0）。动态体和感应区接受凸形状。三角网格和高度场用于固定体或运动学刚体，平面只能单独用于固定体。

`Physics3D.body-by-id(world, id)` 可在绑定中读取当前句柄，缺失时返回 0。重排列表或编辑其他行时，内容和碰撞资源均保持一致的行会保留句柄、模拟位姿、速度和接触状态。修改某行会替换其刚体并移除连到旧刚体的关节。删除一行会移除对应刚体。手动添加的刚体可以留在同一世界中。提交遇到重复 ID 或无效碰撞体时，函数返回 `false`，该批声明不会应用。 [刚体声明同步示例](../examples/puzzle3d/authored_physics.xr)

#### 3D 刚体与关节一起同步

在回调里调用 `Physics3D.sync-scene(world, bodies, joints)`，可以一次提交刚体和关节声明。关节记录包含非空 `id: string`、`joint-kind: string`、`first: string`、`second: string`、`first-anchor: point3d` 和 `second-anchor: point3d`。两个端点指向本批刚体的 ID，至少有一个端点声明为动态刚体。锚点和可选的 `first-rotation: vector3d`、`second-rotation: vector3d` 都以各自刚体的局部坐标表达，旋转默认零角度，使用偏航、俯仰和滚转顺序。

关节类型支持 `fixed`、`spherical`、`revolute`、`prismatic` 和 `distance`。旋转和滑动关节沿局部 X 轴，可用 `min: float` 和 `max: float` 限制角度或行程。距离关节要求正的 `max`，`min` 默认 0。`Physics3D.joint-by-id(world, id)` 返回当前关节句柄，缺失时返回 0。

重排或编辑其他项时，未变的刚体和关节保留句柄、速度、限位及马达。替换刚体时，关联的声明式关节会用局部坐标重建并获得新句柄。重建后的关节使用声明中的限位，外部设置的马达可以用新句柄重新配置。提交存在重复 ID、缺失端点、无效刚体或无效限位时，整批返回 `false`。 [门轴与滑轨示例](../examples/puzzle3d/physics_joints.xr)

#### 3D 模型跟随刚体

将世界绑定到 `SceneView3D.physics-world`，在模型记录中添加可选字段 `physics-body: string`，值填 `Physics3D.sync-bodies` 使用的刚体 ID。关联成功时，刚体的世界坐标和旋转覆盖该行的位姿，模型的缩放和枢轴继续生效。子节点继承更新后的变换，场景层级仍决定可见性。若 ID 为空或刚体尚未创建，视图显示原有的模型位姿。通过 `Physics3D.set-pose-interpolation` 开启插值的刚体会按当前插值比例呈现。

`Scene3D.prepare(objects, world?)` 返回 `scenemodel3d` 场景快照。传入 `world` 时解析当前插值位姿，省略时使用记录中的位姿。将同一个快照绑定到 `SceneView3D.model` 并传给 `Scene3D.ray-hit`、`Scene3D.pick`、`Scene3D.map-position` 等查询，即可共享几何、相机、层级和空间索引。绑定会随模型或有关的物理位姿更新。在回调中存下快照，可以在之后的步进里查询当时的场景，或者继续显示当时的画面。

给视图直接传入原始记录时，`SceneView3D.physics-world` 会解析物理位姿。给视图传入快照时，`physics-world` 可用于调试线框，画面使用快照中的位姿。刚体位姿未变时复用场景投影，位姿更新也会复用已准备的网格、材质和实例动画数据。 [刚体模型示例](../examples/puzzle3d/authored_physics.xr)

#### 3D 运动学接触报告

`Physics3D.set-kinematic-contact-reports(world, static-kinematic, kinematic-kinematic)` 分别开启固定体与运动学刚体、两个运动学刚体之间的几何接触报告。两项默认关闭，可在运行时修改。`Physics3D.report-static-kinematic-collisions(world)` 和 `Physics3D.report-kinematic-kinematic-collisions(world)` 可用于绑定读取开关。清空世界会保留这两项配置。

`Physics3D.contacts` 复用原有的发送、接收规则。采集在每个子步提交位姿后进行，使用形状交叠的真实接触点及法线。报告中的 `normal-impulse` 和 `impulse` 为零。各预设目标位置照常提交，碰撞分组与关节的接触限制照常参与筛选。 [两类运动学接触对照](../examples/puzzle3d/kinematic_reports.xr)

#### 3D 世界设置与连续碰撞检测

- `Physics3D.set-ccd-substeps(world, maximum)` 设置世界连续碰撞检测的子步限额，范围 0 到 64，默认 1。0 会关闭世界的 CCD 扫掠。`Physics3D.ccd-substeps(world)` 读取配置。
- `Physics3D.set-body-ccd(world, body, enabled)` 设置刚体是否使用包含动态目标的完整 CCD，`Physics3D.body-ccd(world, body)` 读取配置。世界 CCD 启用时，Rapier 也会自动扫掠高速动态体与固定体的碰撞。
- `Physics3D.set-soft-ccd(world, body, distance)` 设置预测接触的世界空间距离，`Physics3D.soft-ccd(world, body)` 读取该距离。0 关闭预测。预测接触可以在世界扫掠关闭时独立启用，距离越大，宽相位需要考虑的候选越多。
- `Physics3D.set-length-unit(world, length)` 按场景单位设置 Rapier 的几何容差和速度限值。米制场景通常为 1，厘米制场景通常为 100。`Physics3D.length-unit(world)` 读取该值。应用同时用所选单位表达尺寸、位移、速度和重力。
- `Physics3D.set-gravity(world, gravity)` 更新世界重力并唤醒刚体，`Physics3D.gravity(world)` 读取世界加速度。角色默认跟随世界，调用 `Physics3D.set-character-gravity` 可以独立配置，调用 `Physics3D.use-character-world-gravity(world, body)` 恢复跟随。`Physics3D.character-gravity(world, body)` 读取角色的有效重力。

上述设置在回调中执行。世界级配置随 `Physics3D.clear` 保留，可释放的运动学刚体也保留其 CCD 配置。感应区报告反映模拟在各已提交步里的重叠，高速穿越路径可另用形状扫掠查询。 [薄壁、预测接触与单位缩放对照](../examples/puzzle3d/physics_ccd.xr)

#### 3D 碰撞体调试视图

给 `SceneView3D.physics-world` 绑定要查看的 `physicsworld3d`，用 `SceneView3D.physics-debug` 开关碰撞线框。调试默认关闭。`SceneView3D.physics-debug-body` 为 0 时显示该世界的全部有效碰撞体，传入刚体句柄时只显示所属形状。

线框使用求解器的碰撞几何和已提交位姿，包含基础图元、复合体、凸网格、三角网格与高度场。蓝色表示固定体、橙色表示动态体、青色表示运动学刚体、紫色表示感应区。线框在视口合成后叠加，遮挡区域里的轮廓依然可见。视口可以只显示线框，也可以同时绑定视觉模型。 [碰撞体调试示例](../examples/puzzle3d/physics_debug.xr)

#### 帧动画驱动

`FrameAnimation` 是组件根部的命名声明。默认 `running: false`，支持双向绑定和 `start()`、`stop()`、`restart()`。`triggered(frame-time, elapsed-time, current-frame)` 在视图绘制前执行，两个时间参数单位为秒，帧号从 1 开始。启动、重启和窗口恢复绘制时，首帧间隔为 0。窗口被遮挡的时间不计入下一帧间隔。把 `running` 设为 `false` 后再次启动会重新累计帧号与时间。对运行中的 `FrameAnimation` 调用 `restart()` 会重置帧时钟并保留当前 `running` 绑定。

原生窗口按绘制时钟触发回调，编辑器预览按预览帧调度触发。可将 `frame-time` 传给 `Physics3D.advance(world, frame-time, max-steps)`，模拟仍使用世界的固定步长和追帧上限。 [物理时钟示例](../examples/puzzle3d/physics_clock.xr)

#### 游戏固定步进

在组件根部声明一个有 ID 的 `GameClock`。`running` 默认是 `false`，支持双向绑定，以及 `start()`、`stop()`、`restart()`。`steps-per-second: int` 默认为 `60`，范围为 1 到 1000。`max-steps-per-frame: int` 默认为 `4`，范围为 1 到 64。超出范围的值会收敛到最近的边界。

```xr
simulation := GameClock {
    running <-> root.playing;
    steps-per-second: 60;
    time-scale <- root.paused ? 0 : root.speed;
    step(delta, elapsed, tick) => {
        root.distance += root.speed * delta;
    }
}
```

`step(delta: float, elapsed: float, tick: int)` 在绘制前依序执行。`delta` 是固定步长，`elapsed` 是已执行的模拟时间，均以秒计。`tick` 从 1 开始。帧间不足一步的时间会累积，卡顿后超过补步上限的整步会丢弃。窗口挂起时不累计经过的时间。停止后重新启动、调用 `restart()` 或更改有效的步进频率、补步上限时，时钟从头计数。一个回调停止或重启时钟后，旧批次余下的回调作废。

用 `time-scale: float` 控制模拟时间，默认是 `1`。`0.5` 半速，`2` 双速，`0` 暂停并保留步号、已执行的模拟时间和不足一步的累积值。倍率范围为 0 到 64，按 1/65536 量化，非有限值按暂停处理。倍率变化后的首帧建立新采样基准。同一批次中未执行的旧倍率步会丢弃，已经执行的步继续计数。固定步长 `delta` 和每帧上限 `max-steps-per-frame` 仍照常生效。

`FrameAnimation`、`Timer` 和界面动画继续按各自的时钟运行。关卡转场时可用 `time-scale <- transition.busy ? 0 : root.speed;` 暂停玩法，等遮罩揭开后继续。用 `stop()`、`restart()` 控制整段模拟生命周期。

可以在同一个 `step` 里更新 2D 游戏状态和 3D 物理。需要驱动 3D 世界时，在回调里调用 `Physics3D.step(world)`，并把世界的固定步长设成与 `GameClock` 一致。Beacon Relay 用同一份 `.xr` 状态驱动二维棋盘和三维场景。在 VS Code 预览中用方向按钮驾驶小车，或点击棋盘后用方向键，依次收集三个信标。速度按钮轮换 1 倍、半速和双速。`Pause` 保留位置、计数和当前速度。原生窗口可以运行 `bazel run //examples/beacon-relay:play`。 [Beacon Relay 示例](../examples/beacon-relay/relay.xr)

#### 触屏摇杆与动作按钮

从 `xrack/ui/game2d.xr` 导入 `VirtualJoystick2D` 和 `TouchActionButton2D`。摇杆输出 `horizontal`、`vertical` 和 `strength`。两轴在 −1 到 1 之间，向右和向下为正，斜向满杆的合成长度为 1。`dead-zone` 按摇杆行程的比例设置圆形死区，默认 0.15。设 `floating: true` 后，本次按下的位置成为摇杆原点。

每个控件跟踪自己的第一个触点，可同时按住摇杆和动作按钮。摇杆沿用原触点的捕获，拖出控件后仍能更新。松手或触摸取消时回零。通过 `enabled` 停用控件，或调用 `reset()` 取消当前输入。`released(cancelled)` 可以区分正常松手与取消。

动作按钮的 `held` 适合加速等持续动作，`press-count` 和 `release-count` 可锁存两个固定步之间的短按。把摇杆两轴和动作状态读入 `GameClock.step`，也可以编码成 `GameInputFrame` 供回放使用。

运行 `bazel run //examples/beacon-relay:play_pulse_rover`，或打开示例预览。用摇杆把小车开到绿色停靠点，另一指可按住 Boost。桌面也可用方向键和空格操作。 [Pulse Rover 示例](../examples/beacon-relay/pulse-rover.xr) · [组件源码](../crates/xrack/ui/game2d.xr)

#### 游戏生命值与护盾 GameHealth

从 `xrack/ui/health.xr` 导入 `GameHealth`、`DamageMode` 和 `DamageOutcome`。用 `spawn-health: int` 和 `spawn-shield: int` 设置初次生成和重生的满值，默认分别为 100 和 0。生命值上限最少为 1，护盾上限最少为 0。当前一条命的上限保持出生时采样的值。把 `state.health`、`state.max-health`、`state.shield` 和 `state.max-shield` 绑定到血条或角色材质，可用 `alive` 和 `invulnerable` 控制交互。

| 接口 | 用法 |
| --- | --- |
| `apply-damage(amount: int, mode: DamageMode, source: string) -> DamageReport` | 正整数伤害。 `ShieldFirst` 先扣护盾，剩余伤害再扣生命。 `BypassShield` 直接扣生命。报告含结果、来源、实际扣除量和命中后的状态快照。 |
| `damaged(report: DamageReport)` | 状态提交后发送一次。用 `report.outcome == DamageOutcome::Defeated` 触发掉落或检查点重生。无效、无敌期间或已被击败时的攻击只返回对应结果。 |
| `advance(seconds: float)` | 在 `GameClock.step` 中推进受伤保护。 `hit-protection` 默认 0.25 秒，设为 0 可连续承受命中。暂停游戏时停止推进，剩余时间在 `state.protection` 中。 |
| `restore(health: int, shield: int) -> bool` | 给活着的目标回复生命和护盾，最多回满。负数请求拒绝，有实际恢复时返回 `true`。 |
| `respawn()` | 按当前出生配置补满生命、护盾并清除保护时间。位置由游戏决定，可以接到检查点的 `restored` 回调。 |

2D **Checkpoint Courier** 的黄色地砖先耗护盾，红色地砖直接损伤车身并触发检查点重生。3D **Orb Courier** 把弹道命中接到了同一个组件，并用接收器的材质变化显示护盾耗尽。 [2D 示例](../examples/beacon-relay/checkpoint-courier.xr) · [3D 示例](../examples/relay-outpost/orb-courier.xr) · [组件源码](../crates/xrack/ui/health.xr)

#### 动态实体的生命值 GameHealthPool

从 `xrack/ui/health.xr` 导入 `GameHealthPool`。在实体生成时调用 `register(id: string, health: int, shield: int) -> bool`，以稳定的业务 ID 为它创建独立的生命值、护盾和受伤保护状态。空 ID 或重复 ID 会返回 `false`，原状态保持不变。`state-of(id) -> GameHealthState` 可以绑定到血条，找不到时返回生命与上限均为 0 的状态。`entries: [GameHealthEntry]` 提供包含 ID 和生命状态的只读模型。

| 接口 | 用法 |
| --- | --- |
| `apply-damage(id: string, amount: int, mode: DamageMode, source: string) -> DamageReport` | 沿用 `GameHealth` 的伤害规则。未知实体返回 `Invalid`。 `damaged(id, report)` 在该实体状态提交后触发。 |
| `restore(id: string, health: int, shield: int) -> bool`、`advance(seconds: float)` | 回复仍存活的实体，并用固定步进推进各实体独立的受伤保护。 |
| `remove(id: string) -> bool`、`clear()` | 实体退场时清理对应记录。关卡停止时可统一清空。 |

#### 游戏攻击窗口 GameAttack

从 `xrack/ui/attack.xr` 导入 `GameAttack`、`AttackSpec` 和 `AttackTarget`。用 `begin(spec) -> int` 启动一次攻击。 `AttackSpec` 包含攻击者 ID、阵营、是否允许友伤、伤害量与模式，以及 `windup`、`active-time`、`recovery` 三段模拟时间，单位为秒。返回值为正数时是本次攻击的票据，返回 `0` 表示忙碌或参数无效。

在 `GameClock.step` 中调用 `advance(seconds)`，再根据 `phase: AttackPhase` 决定是否查询碰撞。 `Active` 阶段从前摇结束时开始，在后摇开始时结束。一步跳过整个命中期就不会留下有效窗口，固定步长应小于命中期。暂停时停止推进即可。

| 接口 | 用法 |
| --- | --- |
| `contact(ticket: int, target: AttackTarget) -> AttackContact` | 把碰撞体句柄映射成游戏对象的稳定 `id` 和 `team`，再提交候选。每次攻击对同一 ID 只确认一次。自身始终排除，同一非空阵营默认排除。旧票据、非命中期和空目标 ID 各自返回相应结果。 |
| `hit(strike: AttackHit)` | 首次确认目标后触发，票据、攻击者、目标和伤害参数都在事件内。用它调用目标的 `GameHealth.apply-damage`。如果目标被无敌时间保护，本次攻击仍已消耗对该目标的命中机会。 |
| `has-hit(id: string) -> bool` | 查询本次攻击是否已确认该目标。在 `hit` 中读取时已经更新。 |
| `cancel(ticket: int) -> bool` | 取消当前攻击并回到空闲，旧票据随即失效。 |

#### 用动画标记控制攻击窗口

`begin-marked(action: AttackAction, track: AttackMarkerTrack) -> int` 把攻击锁定到单次正向播放的动画。 `AttackAction` 声明攻击者、阵营、友伤规则和伤害量。 `AttackMarkerTrack` 指定片段 `clip`，以及互不相同的 `open-marker` 和 `close-marker`。票据生成后处于前摇，前摇和后摇的长度随片段及播放速率变化。

| 接口 | 用法 |
| --- | --- |
| `animation-marker(ticket: int, clip: string, name: string, position: float) -> AttackMarkerResult` | 从动画的 `marker-reached` 转发标记。 `AnimatedSprite2D` 传 `marker.frame`， `AnimationPlayer3D` 传 `marker.time`。只接受当前票据与片段的正序标记，返回 `Opened`、 `Closed` 或 `Ignored`。 |
| `animation-finished(ticket: int, clip: string) -> bool` | 从 `finished` 结束当前攻击。即使片段少了关闭标记，播放完成后也会结束命中期。中途跳播、停止或替换片段时用 `cancel(ticket)` 结束旧攻击。 |
| `window-opened(ticket: int, position: float)` | 进入命中期后触发，可在标记时刻读取并保存第一个攻击点。 |
| `window-closing(ticket: int, position: float)` | 离开命中期前触发。回调内仍可提交最后一段扫掠的命中，返回后才进入后摇。 |

在 `Opened` 到达时立即查询一次碰撞，之后可以在命中期逐步补查。这样，动画一次推进跨过打开和关闭标记时，打开标记仍有一次采样机会。播放器会先提交整步的视觉姿态，再按顺序交付标记；如果攻击范围依赖动画骨骼的姿态，可按标记位置单独采样。一次攻击中同一目标仍只接受一次命中。

运行 `bazel run //examples/relay-outpost:play_sparring_yard`，或在 VS Code 打开 **Sparring Yard**。左侧用 `PhysicsWorld2D.overlap-box`，右侧用 `Physics3D.shape-overlap`。使用 **Step in** 可够到远处的练习机，**Query** 可切换查询和标记来源，**Speed** 可比较正常和双倍播放。蓝方队友保持满血。 [练习场示例](../examples/relay-outpost/sparring-yard.xr) · [组件源码](../crates/xrack/ui/attack.xr)

#### 动画挂点的连续命中检测

在 `window-opened` 采样起始挂点，在命中期内跟踪上一采样点，并在 `window-closing` 提交最后一段。2D 可把精灵帧序号映射到自定义挂点，用 `PhysicsWorld2D.sweep-circle-all` 查询相邻点之间经过的刚体。3D 可用 `Scene3D.mesh-animation-node` 取得标记时刻的节点姿态，应用模型的摆放后，再用 `Physics3D.shape-cast-all` 扫掠。把命中结果交给原攻击票据去重。

扫掠每次沿两点之间的一段直线推进。弧形轨迹可以增加采样点。循环回绕、传送或离散跳帧时，重新设置前一个采样点，避免把不连续的姿态连成一次移动。

运行 `bazel run //examples/relay-outpost:play_motion_strike`，或在 VS Code 打开 **Motion Strike**。点击 **Step 1 second** 一步跨过两个标记，2D 和 3D 的采样端点都没有与薄靶重叠，但两道扫掠各能确认一次命中。 [连续命中示例](../examples/relay-outpost/motion-strike.xr)

#### 技能、施法和充能 GameAbilities

从 `xrack/ui/abilities.xr` 导入 `GameAbilities`。为每个角色设置 `energy-capacity`，并在 `definitions: [AbilitySpec]` 里声明技能。每项有唯一 `id`、能量 `cost`、施法 `windup`、初始与最大 `charges`、单层 `recharge` 以及释放后的全局 `lockout`。时间字段均以固定逻辑步计，`recharge` 必须为正，`windup` 为 0 表示瞬发。在开始一轮前调用 `configure() -> bool`，成功后能量和充能均为满值。重复或非法定义会保留已有的可运行配置。

`use(id: string, target: AbilityTarget) -> AbilityUse` 可接受施法者、实体 ID、`point2d` 或 `point3d`。用 `availability(id, target)` 预查共享冷却、充能、能量与目标状态。覆盖 `pure callback can-target(id, target) -> bool` 实现射程或视线校验。组件在开始施法前检查目标，并在有施法时间的技能释放前再次检查。

施法中用 `casting` 读票据和剩余步数。一名角色同一时间只能有一次施法。能量在施法期间预留，计入 `energy`，从 `available-energy` 扣除。只有成功释放才正式扣除能量和一层充能。 `interrupt(ticket: int) -> bool` 只取消当前票据，取消或失去目标会立即释放预留。把施法、释放、取消和目标丢失的反馈接到 `event(info: AbilityEvent)`，在 `Released` 时发射弹体、设置状态效果或推进任务。瞬发只发送 `Released` 事件。

在固定步进中调用 `tick()`。每个技能按 `recharge` 一层一层恢复充能，连续使用后续充能会继续当前恢复进度。用 `current(id: string) -> AbilityState` 读取单个技能状态，`restore-energy(amount: int) -> int` 返回实际补充的能量。事件处理器可读到本次已提交的状态。

**Prism Transfer** 在 2D 地图与 3D 视口拾取同一座棱镜，保留各自的目标类型。按 **Prime** 启用一段短暂增幅。点击棱镜开始施法，按 **Step** 推进。施法期间关上护盾会丢失目标，解除预留且不扣充能。等充能恢复后再次释放，直到棱镜充满。运行 `bazel run //examples/relay-outpost:play_prism_transfer`，或在 VS Code 打开示例预览。 [组件源码](../crates/xrack/ui/abilities.xr) · [Prism Transfer 示例](../examples/relay-outpost/prism-transfer.xr)

#### 持续状态和属性修正 GameEffects

从 `xrack/ui/status_effects.xr` 导入 `GameEffects`，并在 `definitions: [EffectSpec]` 中声明每个效果的唯一 `id`。每个角色可以持有一套独立的实例。将 `tick()` 接到 `GameClock.step` 或物理固定子步。 `duration` 和 `interval` 都以固定步数计，前者必须为正，后者为 0 时关闭周期触发。 `interval` 大于 0 时首个周期从应用时开始计算，且不能超过 `duration`。

调用 `apply(id: string) -> EffectApply` 激活状态。 `Ignore` 保持原效果，`Refresh` 把剩余时间补满，`StackAndRefresh` 增加一层并补满时间，达到 `max-stacks` 后仍可刷新。刷新保留下一次周期触发的进度。已激活的效果使用应用时的定义，编辑 `definitions` 后会在下次新激活时读取更新。

`stat(id: string, base: float) -> float` 先把同名 `EffectModifier.add` 按层数累加到基础值，再乘以各个 `multiplier` 的逐层乘积。例如两层 `add: -1, multiplier: 0.5` 会把基础值 10 改为 2。乘数需为非负有限数，计算结果溢出时返回基础值。可以把结果绑定到移速、伤害或项目自己的状态。

`event(info: EffectEvent)` 报告激活、刷新、叠层、周期触发、到期和显式移除。周期事件中的 `amount` 为每层的 `pulse`，`stacks` 为事件发生时的层数，应用可以据此调用 `GameHealth`。同一步按激活顺序派发，同一效果同时触发周期和到期时，先派发周期事件。事件处理器可以读取已提交的状态。用 `active` 或 `current(id: string) -> ActiveGameEffect` 查看状态、层数和剩余步数，用 `remove(id: string) -> bool` 解除指定效果。 `clear()` 清空列表用于重开，期间不派发移除事件。

**Reactor Circuit** 在 2D 路线图和 3D 检修平台同时显示一辆穿梭车。连续按 **Corrode**，再按 **Boost** 和 **Repair**，可以按 **Step** 观察减速、双层周期伤害和修复叠加。用 **Cleanse** 解除腐蚀，按 **Run live** 恢复固定时钟并开往终点。运行 `bazel run //examples/relay-outpost:play_reactor_circuit`，或在 VS Code 打开示例预览。 [组件源码](../crates/xrack/ui/status_effects.xr) · [Reactor Circuit 示例](../examples/relay-outpost/reactor-circuit.xr)

#### 2D 与 3D 对象池 GameSpawnPool

从 `xrack/ui/spawn_pool.xr` 导入 `GameSpawnPool`、`GameSpawnRequest`、`GameSpawnPose`、`GameSpawnSlot` 和 `GameSpawnHandle`。适合浮标、收集物、提示标记等会反复出场和退场的实体。`reserve(capacity)` 预留 0 至 2048 个槽位，容量只能增加。`active-count` 和 `available` 分别显示已占用和空闲的槽位数量。

| 接口 | 用法 |
| --- | --- |
| `spawn(request: GameSpawnRequest) -> GameSpawnHandle` | 在空闲槽位写入非空 `kind`、`pose` 和以游戏 tick 为单位的 `lifetime`。寿命为 0 时保留到显式回收。池满或输入无效时返回 `slot: -1, ticket: 0`。 |
| `get(handle)`、`move(handle, pose)`、`release(handle)` | 句柄含槽位和本次出场的票据，只在所属池使用。槽位再次使用时会取得新票据，旧句柄无法读取、移动或回收新对象。`get` 对无效句柄返回 `active: false` 的空记录，`move` 与 `release` 返回 `false`。 |
| `advance(ticks: int) -> [GameSpawnHandle]` | 可从固定步时钟推进。返回本步已回收的句柄，按槽位排序，便于同步清理业务状态。只推进时钟时，场景模型的槽位行保持原样。 |
| `clear() -> int` | 清空活动对象并返回回收数量，保留预留槽位、时钟和票据序列。 |

`slots` 是供视口绑定的行模型。2D 重复项用 `center` 与 `active` 控制位置和显隐，3D 可以把同一份模型传给 `Scene3D.repeat-rows`，由 `position`、`orientation` 与 `active` 控制场景实例。`Model.set` 更新并保留已有的行身份。预留的是数据槽位，3D 场景按活动行挂载。游戏中的对象引用使用 `GameSpawnHandle`，可以区分使用同一行的前后两次出场。

在 **Buoy Pool** 中，先点 **Reserve 4** 再投放浮标。拖航和回收作用于左右视图里的同一对象，约 6 秒后也会自动回收。运行 `bazel run --config=vsix //examples/beacon-relay:play_buoy_pool`，或在 VS Code 打开 `.xr` 预览。 [组件源码](../crates/xrack/ui/spawn_pool.xr) · [双视口示例](../examples/beacon-relay/buoy-pool.xr)

#### 单关卡波次与实体退场 GameEncounter

从 `xrack/ui/encounter.xr` 导入 `GameEncounter`、`EncounterWave`、`EncounterSpawn` 和 `EncounterPosition`。在 `waves` 声明波次 ID、标题、开波前的 `delay` 和生成表。每条 `EncounterSpawn` 指定实体 `kind`、本波内的 `time` 与出生点。时间使用秒，依次非递减，相同时间按声明顺序生成。出生点可用 `At2D(point2d)` 或 `At3D(point3d)`。组件会在开局时校验并复制整个生成表，游戏中保存的这份配置保持稳定。

| 接口 | 用法 |
| --- | --- |
| `start() -> bool` | 从空闲或已完成状态开始新一轮。 `ticket` 标识本次遭遇战，非法配置返回 `false`。 |
| `advance(seconds: float)` | 通常由 `GameClock.step` 调用。 `max-alive` 默认 16。达到上限时，已到时间的实体留在队首，空出位置后可用 `advance(0)` 继续派出。 |
| `prepare-spawn(spawn, index) -> EncounterSpawnPlan` | 可选纯回调。每当队首到期时决定是否放行及实际出生位置。 `ready: false` 会保留当前请求，`spawn-blocked` 标出等待状态。 |
| `actors: [EncounterActor]`、`spawned(actor)` | `actors` 是可绑定的只读模型，适合驱动 2D 重复项或为 3D 场景增删记录。每个实体有稳定的 `id`、轮次票据、所属波次及出生点。事件在实体加入后触发。 |
| `retire(ticket: int, id: string, reason: EncounterRetirement) -> bool` | 将当前轮仍在场的实体退役。导入 `EncounterRetirement` 后可指定 `EncounterRetirement::Defeated` 或 `EncounterRetirement::Despawned`。 `retired(actor, reason)` 可用于物理清理和计分。过期票据、未知 ID 和重复回执返回 `false`。 |
| `wave-cleared(wave, ticket)` | 本波全部派出并退场后触发一次，随后由时钟推进下一波的等待。最后一波清场后，`phase` 变为 `Completed`。 |
| `cancel(ticket) -> bool`、`stopped(ticket, actors)` | 停止当前轮，事件携带停止时仍在场的实体快照，方便清理它们的物理体或音效。 |

运行 `bazel run //examples/relay-outpost:play_relay_watch`，或在 VS Code 打开 **Relay Watch**。左侧是可点击的 2D 地图，右侧通过真实 3D 拾取拦截同一批实体。切换 **Clock: Manual** 可以分步观察在场上限、队列补位和两波之间的等待。 [示例](../examples/relay-outpost/relay-watch.xr) · [组件源码](../crates/xrack/ui/encounter.xr)

#### 从关卡出生标记调度实体 GameStageEncounter

从 `xrack/ui/stage_encounter.xr` 导入 `GameStageEncounter`、`StageWave` 和 `StageSpawn`。在波次里用 `marker` 引用文本关卡里的 `spawn` ID，并填写本波内的 `time`。 `kind` 为空时，开局从出生标记的标签读取预制体名称。实现纯回调 `placement(id)`，返回 `TileStage3D.placement(id)`。开局时会先验证所有出生标记和调度表，再提交波次。

派出实体时重新读取标记位置。默认一个标记同时只容纳一名在场实体，也可通过 `can-spawn(kind, spawn)` 检查场地里的其他物体。出生条件尚未满足时，队首继续等待。解除占用后可调用 `advance(0)`，无需推进游戏时间。已经出生的实体保留派出时的 2D 与 3D 坐标。

用 `actors` 驱动两种视图。 `spawned(actor)`、`retired(actor, reason)` 和 `stopped(ticket, actors)` 可以创建和清理游戏的刚体或其他资源。退场通过 `retire(ticket, id, reason)` 提交，旧轮次的票据会被拒绝。

**Depot Launch** 可以占用出生点、排队、移动出生标记和归还小车。移动标记后，第一辆车保持原位置，等它退场后再从新位置派车。 [示例](../examples/beacon-relay/depot-launch.xr)

```sh
bazel run //examples/beacon-relay:play_depot_launch
```

#### Relay Defense 防守关卡

运行 `bazel run //examples/relay-outpost:play_relay_defense`，或在 VS Code 打开 **Relay Defense**。两个视图中的塔位共用同一份部署状态。空塔位花费 3 点资源建造，基础塔发射飞行弹体，到达目标后才扣血。花费 2 点升级后，防御塔改用即时脉冲，射程和伤害增加，后续冷却缩短。每拦截一个目标获得 1 点资源。也可以点击移动目标手动发射脉冲。护航载具有护盾，目标抵达终点会损伤基地，守过两波则胜利。

场景用 `Path3D` 声明航线，开局保存视口准备好的路线。每个固定步通过 `Scene3D.path-position` 更新在场实体，地图和 3D 拾取共享位置与 ID。`GameEncounter.spawned` 注册实体生命值，命中通过 `GameAttack` 和 `GameHealthPool` 结算，退场会同步删除模型和生命值记录。到达终点的事件先结算基地损伤，再决定是否清场，防止最后一只漏网目标在摧毁基地的同一帧触发胜利。 [关卡源码](../examples/relay-outpost/relay-defense.xr)

#### 防御塔射程、索敌和冷却 GameTurrets

从 `xrack/ui/turret.xr` 导入 `GameTurrets`、`TurretSpec`、`TurretTarget` 和 `TurretPriority`。 `TurretSpec` 定义塔位 ID、位置、射程、开火间隔、伤害及优先级。候选目标提供稳定 ID、同一坐标系中的位置及路线进度。平面玩法可把目标和塔位放在同一高度。

| 接口 | 用法 |
| --- | --- |
| `deploy(spec: TurretSpec) -> bool`、`configure(spec: TurretSpec) -> bool` | 部署新的塔或修改既有塔的配置。部署使用新的身份，修改保留已经开始的冷却。 |
| `advance(seconds: float, targets: [TurretTarget])` | 按部署顺序更新。 `Nearest` 选择射程内最近的目标；`Frontmost` 优先选择路线进度最大的目标，进度相同再比较距离。同等条件按候选表顺序处理。每塔每步最多发射一次。 |
| `can-engage(turret, target) -> bool` | 可按队伍、遮挡或当前存活状态进一步筛选。前一座塔已击毁的目标，可以在同一步从后续塔的候选中排除。 |
| `fired(shot)`、`turrets: [TurretState]` | 冷却状态提交后发出射击事件。事件携带发射者、目标、坐标、伤害和模式，可交给 `GameHealthPool` 或用于生成弹道。 |
| `remove(id: string) -> bool`、`clear()` | 撤销一个塔位或清空全部部署。 |

#### 多枚制导弹体 GameProjectiles

从 `xrack/ui/projectiles.xr` 导入 `GameProjectiles`、`ProjectileLaunch` 和 `ProjectileTarget`。把塔的发射事件转换为 `launch(spec: ProjectileLaunch) -> string`，指定发射者、目标 ID、出生位置、速度、接触半径、寿命及伤害。有效发射返回新的弹体 ID。 `projectiles` 是只读模型，可以用同一份坐标驱动 2D 和 3D 绘制。

| 接口 | 用法 |
| --- | --- |
| `target-state(id: string) -> ProjectileTarget` | 每步读取同一目标的当前位置。 `valid: false` 表示目标已退场，弹体按 `ProjectileEnd::TargetLost` 结束。 |
| `advance(seconds: float)` | 每枚弹体以指定速度向目标的这步位置移动。使用自身和目标在相邻采样之间的线段计算最早接触点。同一步按发射顺序结算。 |
| `obstruction(start, finish, launch) -> float` | 可接入地图或物理查询。返回 `[0, 1]` 内的最早阻挡比例，返回 `-1` 表示路径通畅。 |
| `impacted(projectile)`、`expired(projectile, reason)` | 弹体退场后发出事件。只有命中事件需要结算伤害；失去目标、碰到遮挡或到达寿命时可以播放独立的效果。 |
| `capacity`、`clear()` | 在场上限默认 128。可在关卡重置时清空当前弹体。 |

在 **Relay Defense** 建一座基础塔并切换手动时钟，逐步观察弹体出现在两个视图中，抵达后才结算命中。如果手动脉冲先击毁目标，仍在路上的弹体会失效。 [演示源码](../examples/relay-outpost/relay-defense.xr)

#### 文本地图与地形编辑 TileLevelCodec

从 `xrack/ui/tile_level.xr` 导入 `TileLevelCodec`、`TileLevel`、`TileLevelDocument` 和 `TileLevelIssue`。地图每行一排格子，以空格或制表符分开，`.` 表示空地，`#` 表示墙，`S` 和 `G` 分别表示入口和终点。

```text
S . #
# . G
```

`decode(text: string) -> TileLevelDocument` 校验矩形尺寸、容量、格子符号和唯一的起终点。默认还检查两点之间是否存在通路。编辑器草稿可设置 `require-route: false`，先调整墙体，再用严格模式确认地图可玩。合法结果的 `issue` 为 `TileLevelIssue::Valid`。`level` 提供列数、按行排列的格子以及起终点索引，可以直接用于 `TileBuildGrid`，也可以用来构建 3D 地板和障碍。`encode(level)` 输出统一的文本格式。

在 Grid Defense 打开 **Map editor…**，点击格子放置或移除墙体，也可以改写文本中的 `S` 和 `G`。点击 **Start on this map** 后，2D 地图与 3D 场景同时切换。Grid Defense 的示例地图是 8 × 5。回放和存档会带上自定义地图，换窗口时一并载入。早期版本的 Grid Defense 回放仍使用原始地图。 [地图组件](../crates/xrack/ui/tile_level.xr) · [关卡编辑示例](../examples/relay-outpost/grid-defense.xr)

#### 种子迷宫 GameMaze

从 `xrack/ui/game_maze.xr` 导入 `GameMaze`、`MazeOptions`、`MazeResult` 和 `MazeIssue`。调用 `generate(options: MazeOptions) -> MazeResult` 生成标准 `TileLevel`，可以传给 `TileWorld3D.apply`，也可以添加关卡标记后传给 `TileStage3D.apply`。将关卡的同一份 `cells` 绑定给 `TileMap2D`，即可同时显示地图、3D 墙体与碰撞。

```xr
generator := GameMaze {}
yard := TileWorld3D {}

Button {
    text: "Generate";
    clicked => {
        let maze = generator.generate(MazeOptions { seed: 41, rooms-wide: 7, rooms-high: 5, shortcuts: 0 });
        if maze.issue == MazeIssue::Valid { yard.apply(maze.level); }
    }
}
```

房间宽高各支持 2 至 24，输出网格大小分别为 `2 * rooms-wide + 1` 和 `2 * rooms-high + 1`。用固定种子连接全部房间，将 `shortcuts` 设为 `0` 时任意两个房间间只有一条通路。额外捷径数可设为 `0` 到 `(rooms-wide - 1) * (rooms-high - 1)`。增加捷径会保留原有通路。种子按 `GameRandom` 的 32 位规则归一，同一组参数在 AOT 和解释器中生成相同布局。

出口选在从入口出发、按最短路距离最远的房间。`route` 给出完整的入口到出口路线，`dead-ends` 列出只有一条出路的房间索引，可用于放置奖励或收集物。无效尺寸或捷径数分别返回 `MazeIssue::Dimensions` 和 `MazeIssue::Shortcuts`，结果中的关卡为空。

**Seed Labyrinth** 支持换种子、开关捷径、显示路线，以及在地图上点击空地安排小车寻路。点击 **Drive to exit** 可看两边的小车沿同一路线抵达出口。运行 `bazel run --config=vsix //examples/beacon-relay:play_seed_labyrinth`，或在 VS Code 打开示例预览。 [生成器源码](../crates/xrack/ui/game_maze.xr) · [双视口示例](../examples/beacon-relay/seed-labyrinth.xr)

#### 分区加载与状态保留 GameChunkStream

从 `xrack/ui/chunk_stream.xr` 导入 `GameChunkStream`、`ChunkCoordinate`、`ChunkFocus`、`ChunkTicket` 和 `ChunkPlan`。使用 `plan(ChunkFocus::Planar(point))` 或 `plan(ChunkFocus::Spatial(point))` 计算玩家附近的分区。2D 使用 X/Y，3D 使用 X/Z，分别按 `planar-size` 和 `spatial-size` 映射到同一个整数网格。负数坐标向下取整。

`load-radius` 指定需要加载的邻域，`retain-radius` 指定现有实例可保留的范围，后者至少等于前者，最大为 6。`request-budget` 限制一次规划发出的请求数，`max-pending` 限制新发请求时允许的在途总数。新请求从中心向外按圈发出。`ChunkPlan` 同时返回本次的 `requests`、`cancelled` 和 `evicted`，方便工作队列停掉过期请求，以及应用清理离开的区域。无效位置或配置会保持当前驻留状态。

加载完成后用原请求调用 `complete(request, available)`。成功的区块进入 `loaded`，失败的区块可在下次 `plan` 时重试。被取消或已完成的票据不能再次提交。把 `loaded` 绑定给 2D 重复项和 `Repeater3D`，留在范围内的分区保持原有模型行身份，离开的分区会释放对应委托。

机关状态改变时可调用 `remember(chunk, snapshot)`，保存 `CheckpointSnapshot`，其 `id` 使用区块的 `key`，出生位置可设为 `Unset`。每个快照最多 64 项字段。移出加载范围后，仍可用 `checkpoint(key)` 读出业务状态，重新加载时按快照恢复。写入需要当前驻留票据，旧实例无法改动重新加载的同名区块。

可以实现纯回调 `can-request(coordinate: ChunkCoordinate) -> bool`，控制哪些候选允许发出新请求。例如文件失败后暂停该区块，等资源修复再重新规划。

#### 分区网格的后台导入 ChunkMeshSlot3D

从 `xrack/ui/chunk_mesh.xr` 导入 `ChunkMeshSlot3D` 和 `ChunkMeshResult`。在资源所属的 `.xr` 文件中声明 `MeshLoader3D`，使相对文件路径以该文件为基准。一对槽位和加载器可以反复使用。

```xr
reader := ChunkMeshSlot3D {
    loader-revision <- importer.request-revision;
    loader-status <- importer.status;
    loader-asset <- importer.asset;
    loader-error <- importer.error;
}
importer := MeshLoader3D {
    source <- reader.source;
    revision <- reader.revision;
}
```

取到分区请求后调用 `reader.start(request, source)`，在工作循环读取 `reader.take()`。返回 `Waiting` 表示还没有结果，`Ready(request, asset)` 携带加载完成的网格，`Failed(request, error)` 携带错误。槽位按配置版本核对读取到的状态，完成后可以接受新请求。`cancel(ticket)` 释放匹配的槽位。将 `Ready` 里的票据提交给 `GameChunkStream.complete`，提交成功后再绑定网格和摆放位置。

#### 已加载分区内的角色移动 ChunkWalker3D

从 `xrack/ui/chunk_walker.xr` 导入 `ChunkWalker3D`，将 `terrain` 绑定到实际绘制分区的 `scenemodel3d`。分区驻留变化后传入 `prepare(chunks: [ChunkTicket])`，用相同的 `chunk-size` 更新临时边界。它只在相邻分区尚未驻留的边缘建立碰撞面，边界模型只供移动查询使用。

用 `warp(point)` 在已驻留的空位置放置角色，再在固定步回调里用 `walk(dx, dz)` 传入本步水平位移。组件用胶囊体和地形求解移动与贴地。`center` 可同时绑定到 2D 地图的标记和 3D 角色。`waiting` 表示本步被分区边界挡住，`terrain-blocked` 表示被关卡内的网格或物体挡住。相邻区加载后重新规划边界，下一步即可从原位置继续。

**Outpost Traverse** 使用两条后台导入槽读取 `sector-assets` 中的 glTF。点击 **Begin survey** 后用方向键、WASD 或 **Walk east** 向前走。关着的舱门会阻挡角色，打开后可以继续进入邻区。**Far outpost** 和 **Return base** 可验证卸载和状态恢复，导入失败时可点 **Retry files**。运行 `bazel run --config=vsix //examples/beacon-relay:play_outpost_traverse`，或在 VS Code 打开示例预览。 [双视口示例](../examples/beacon-relay/outpost-traverse.xr) · [角色组件](../crates/xrack/ui/chunk_walker.xr) · [导入槽实现](../crates/xrack/ui/chunk_mesh.xr)

也可以点击左侧地图。角色沿标出的路点绕行，3D 视口显示同一个角色的实际位置。目标暂未加载时，角色先沿已知路线前进，在已加载区域的可达点等待。所需分区加载或舱门切换后会重新规划。方向键和 **Walk east** 接管行走，**Escape** 取消目的地。

#### 分区世界存档 ChunkWorldSaveCodec

`xrack/ui/chunk_save.xr` 中的 `ChunkWorldSaveCodec` 将世界 ID、`CheckpointSpawn::At2D` 或 `At3D` 玩家位置，以及各分区的 `CheckpointSnapshot` 写入现有的游戏存档格式。`decode(world, tokens)` 校验版本和世界 ID，返回可供应用验证的存档。`GameChunkStream.restore(checkpoints, focus)` 整批校验分区坐标和字段后才替换快照，并返回旧的取消和卸载列表。接着调用 `plan(focus)` 为存档位置启动新一轮加载。新的加载票据继续递增，旧任务的回执会被拒绝。

**Outpost Traverse** 会在存档位置的分区加载好后放回角色，并恢复各分区的舱门。原生窗口用 `--save-file PATH` 读取与写入 JSON 存档。点击 **Save world** 保存，重新启动同一命令会自动读取。VS Code 预览工具栏的 **Open Game Save…** 和 **Save Game…** 使用同一种文件格式。 [存档组件](../crates/xrack/ui/chunk_save.xr) · [双视口示例](../examples/beacon-relay/outpost-traverse.xr)

```sh
bazel run --config=vsix //examples/beacon-relay:play_outpost_traverse -- --save-file outpost.save.json
```

用 Bazel 构建可分发的原生游戏包。

```sh
bazel build --config=vsix //examples/beacon-relay:outpost_traverse_bundle
```

解压 `outpost-traverse.zip` 后，将 `sector-assets` 留在可执行文件旁边。程序从这个目录读取 glTF，从任意工作目录启动都可使用 `--save-file` 指定存档。通过 Bazel 直接运行示例时，程序从 runfiles 查找资源。

#### 同步图块地图、墙体与碰撞 TileWorld3D

从 `xrack/ui/tile_world3d.xr` 导入 `TileWorld3D` 和 `TileWorldResult`。把 `TileLevelCodec` 读出的关卡交给 `apply(level)`，以提交后的 `level` 驱动 `TileMap2D`，以 `scene` 驱动 `SceneView3D`。组件会生成同一套 3D 地板和墙体碰撞。以 `origin` 为网格左上角，列沿 +X、行沿 +Z 增长。`cell-size`、`wall-height` 和 `floor-depth` 使用世界单位。通过 `cell-center(index)` 可取得格子地面的中心。

用 `set-wall(index, blocked)` 编辑单格。用 `replace-tiles(tiles) -> TileWorldResult` 整批提交相同长度的图块数组，沿用当前网格、入口、终点和几何配置。默认要求入口到终点始终可达。设置 `occupant-groups` 后，新墙会检查指定碰撞层内的占用者。组件的地板和墙体使用第 0 层，应用可以将活动角色放到第 1 层，并用掩码 `2` 保护角色。编辑失败会保留已提交的地图、路线和碰撞体。

组件把一行中连续的墙格合并为一个盒体。`body-at(index)` 返回墙体句柄，无墙时返回 0。未受编辑影响且几何相同的墙体继续沿用原句柄。应用可在同一个 `world` 添加活动物体并按固定步推进。`changed(revision)` 在地图、路线和碰撞都提交后触发。

**Tile Fabric** 在左侧地图点击格子，或用 **Close gate** 临时关门。2D 路线会绕行，3D 视口中的墙和碰撞同时更新。**Try occupied tile** 可以验证小车占用的格子无法放墙，**Show hitboxes** 可把实际碰撞体叠加到 3D 视口。 [示例](../examples/beacon-relay/tile-fabric.xr)

```sh
bazel run //examples/beacon-relay:play_tile_fabric
```

#### 2D 图块灯光与遮挡

从 `xrack/ui/tile_lighting.xr` 导入 `TileLight2D`。把碰撞地图的 `tiles`、`map-columns` 和格子尺寸绑定给灯，用地图局部坐标设置 `center` 和 `radius`。`blocking` 默认是 `[1]`，可指定多个不透光的图块编号。`strength` 从 0 到 1，控制灯心去除暗层的比例。

```xr
import { Canvas, Canvas2D } from "xrack/ui/canvas.xr";
import { TileLight2D } from "xrack/ui/tile_lighting.xr";

lamp := TileLight2D {
    tiles <- root.collision; map-columns: 12;
    center <- root.player-position; radius: 135px;
}
night := Canvas {
    width: 384px; height: 288px;
    commands <- [Canvas2D.rectangle(0px, 0px, 384px, 288px, #070d1eda), lamp.cutout];
}
```

把 Canvas 放在地图和受光角色上方，并使用同一套局部坐标。每个灯的 `cutout` 在暗层里挖出带径向衰减的可见区域。把多盏灯的命令按顺序放进同一列表即可叠加，之后仍可绘制界面和文字。`visibility-path` 是闭合的可见轮廓，也可以用 `Canvas2D.is-point-in-path` 查询目标是否被墙挡住。径向衰减由画布命令负责，轮廓计算使用灯心周围裁到地图边缘的方形范围。

`Tiles2D.visibility-path` 可独立用于绘制和视野查询。地图缺格按遮挡处理，灯心落在墙内、坐标无效，或单次局部范围超过 4096 格、单边超过 128 格时返回空路径。

在 **Tile Fabric** 加载地图后点 **Turn on lights**，再关闭或打开中央门。2D 阴影和信标的可见状态会更新，右侧 3D 场景同时显示对应的墙体。 [示例](../examples/beacon-relay/tile-fabric.xr)

#### 2D 探索迷雾

从 `xrack/ui/tile_exploration.xr` 导入 `TileExploration2D`、`TileSightSource2D` 和 `TileFog2D`。把碰撞地图与格子尺寸绑定给探索组件，在玩家、队友或侦察点移动后调用 `observe(sources)`。每个观察者提供局部坐标 `position` 和 `radius`。同一步内最多 16 个观察者的视野会合并。墙体会挡住后方的格子；墙面所在的第一格可以被看见。图块可见性按格心计算，遮挡规则与图块灯光一致。

`state-at(cell)` 返回 `Hidden`、`Remembered` 或 `Visible`。视野离开后，该格保留为已探索。可以用这个状态控制敌人和动态标记是否显示。把 `states` 绑定给放在地图上方的 `TileFog2D`，使用 `hidden-color` 和 `remembered-color` 控制两层暗度。迷雾用一张纹理绘制，每格一个像素，最多覆盖 65536 个纹理像素，任意一边最多 4096 格。`Tiles2D.visible-cells` 也可单独用于游戏逻辑。

`save-state()` 返回带版本、`map-key`、地图尺寸和已探索格号的字符串列表，可放进 `GameSaveSection.tokens`。`load-state(tokens)` 校验地图身份和尺寸，再恢复已探索状态。当前视野由下一次 `observe` 重新确定。打开不同关卡时，给 `map-key` 设置不同的值。

在 **Tile Fabric** 里先关门，再点 **Turn on fog**。门后信标起初未探索。开门后，车载观察者能看到它；再关门，信标会变暗并保留为已探索。右上角的固定观察点仍提供视野。 [示例](../examples/beacon-relay/tile-fabric.xr)

#### 文本关卡对象 TileStageCodec 与 TileStage3D

从 `xrack/ui/tile_stage.xr` 导入 `TileStageCodec`。在现有文本地图之后可添加 `[markers]` 段。每行依次填写类型、唯一 ID、列、行和可选标签，列和行从 0 开始。类型包括 `spawn`、`pickup`、`trigger` 和 `waypoint`。标签可以是游戏自己的物品 ID、触发器名称或路点分组。

```text
S . G
. . .
[markers]
spawn rover 0 1
pickup cache 1 1 battery
trigger exit-signal 2 0 arrival
```

`decode(text)` 仍可读取只有地形的旧地图。对象必须落在可通行格，ID 和标签为不含空白的单个词，最长 64 个字符。对象重复、越界或在墙中时，`TileStageDocument.line` 指出出错的行。地形错误通过 `map-issue` 查询。用 `encode(stage)` 导出统一格式。

将 `document.stage` 交给 `TileStage3D.apply(stage)`，再把组件的 `stage.level` 和 `scene` 分别绑定给 2D 地图和 3D 视口。用 `placement(id)` 查询标记的类型、标签和两套坐标。 `move-marker(id, cell)` 保留 ID 和标签。 `set-wall(cell, blocked)` 拒绝在标记所在格放墙，并沿用 `TileWorld3D` 的通路与碰撞占用检查。

对一次笔画或多对象修改，调用 `edit(commands: [TileStageCommand]) -> TileStageEdit`。按顺序提交命令，`Wall(TileWallChange { cell, blocked })` 修改墙格，`PutMarker(TileStageMarker { id, kind, cell, tag })` 按 ID 新增或更新标记，`RemoveMarker(id)` 删除标记。验证以该批命令执行后的关卡为准，所以可以在同一个批次里搬走标记并封住原格。批次成功时，2D 图块、3D 模型和刚体采用同一份关卡数据，只提高一次 `revision`。标记被压住、入口到出口的通路被切断，或墙体与指定碰撞层中的角色重叠时，批次保留上一份关卡。

给 `TileStage3D` 设置 `history-limit: 32` 可记录最多 32 次编辑，支持范围为 0 到 64，默认 0。用 `can-undo` 和 `can-redo` 控制按钮，再调用 `undo()` 和 `redo()`。一次撤销或重做会还原整个批次，并重新检查当前的物理占用。成功应用新关卡会清空历史。撤销后提交实际变更会丢弃旧的重做分支。

**Marker Workshop** 可以用 **Paint walls** 或 **Erase walls** 在 2D 地图上拖出一个矩形，松手一次提交并同步刷新 3D 视口。用 **Move and seal** 同时移动补给并封住原格，再点 **Go to supply** 试跑改过的关卡。 [示例](../examples/beacon-relay/marker-workshop.xr)

示例用 `@text-file("marker-workshop.xrstage")` 内嵌样例关卡。桌面窗口的 **Save as…** 会把当前关卡保存成 UTF-8 的 `.xrstage` 文件，**Open…** 会验证并打开同一格式。也可以在启动时传入 `--stage PATH`。文件包含图块和标记，重新打开时会从出生点开始试跑。

VS Code 的 **Open Stage…** 和 **Save Stage…** 与桌面窗口使用同一种文件格式。预览通过 `import-stage(contents)` 和 `export-stage()` 交换关卡文本。 [预览关卡编辑](editor.md#在预览里编辑和保存关卡)

```sh
bazel run //examples/beacon-relay:play_marker_workshop
```

#### 2D 关卡装饰层

`.xrstage` 可以在地形和标记之后附带最多八个装饰层。图层与地形使用相同的行列数，`.` 是透明格，`0` 至 `4095` 是图集帧号。每层有唯一 ID，`below` 和 `above` 分别排在角色前后的绘制位置。同一位置的层按文件顺序绘制。

```text
S . G
. . .
[layer decals below]
. 0 .
. . .
[layer canopy above]
. . 2
. . .
```

`TileStageCodec.decode` 在 `document.layers` 返回图层，`encode-with-layers(stage, layers)` 把它们和地形写在同一份文本里。将两项交给 `TileStage3D.apply-with-layers(stage, layers)`。一笔修改可用 `TileStageCommand::PaintLayer(TileStageLayerPaint { id, plane, frame, cells })` 加入编辑批次，`frame: -1` 擦除，`RemoveLayer(id)` 删除整层。同一个历史可撤销笔画、移动标记和改墙。碰撞和寻路共用地形，`terrain-revision` 记录地形提交。

方向随装饰格写入文件，例如 `2@6` 表示第 2 帧顺时针旋转 90°，普通的 `2` 仍使用原方向。`TileStageLayer.transforms` 可以留空，也可以与 `frames` 等长。批次可以用 `PaintTransformedLayer(TileStageLayerBrush { paint, transform })` 一次提交帧和方向。Marker Workshop 的 **Rotate** 和 **Mirror brush** 操作当前笔刷。

留下底层的地形 `TileMap2D`，在角色前后分别放置 `TileStageLayerView2D`，并将 `layers` 绑定到关卡。给两组视图设置相同图集和格子尺寸，再用 `plane` 选择绘制位置。Marker Workshop 的 **Floor art** 和 **Canopy** 选择图层，**Brush** 切换图块或擦除。 [示例](../examples/beacon-relay/marker-workshop.xr)

#### 图块关卡的 3D 寻路 TileStageNavigator3D

从 `xrack/ui/stage_navigation.xr` 导入 `TileStageNavigator3D` 和 `TileStageTravelState3D`。把 `TileStage3D.stage.level` 和 `revision` 绑定给导航组件，用 `cell-at(feet)` 将世界脚点映射到格号，用 `cell-center(cell)` 返回该格中心的地面坐标。`destination` 是目标格号，可绑定到标记的 `placement(id).marker.cell`。

从真实脚点调用 `start(feet) -> bool`。固定步开始时用 `ground-steer(feet, seconds) -> vector3d` 计算水平速度并传给 `Physics3D.set-character-movement`，步进后用 `observe-ground(feet)` 回传真实位置。行走时遇到关卡修订或目标改变，下次计算速度会从当前真实格重规划。可用 `route` 绘制当前计划的格子列表，用 `state` 区分行走、到达和不可达。到达后可再次调用 `start`，或用 `stop()` 清除路线。

与 2D 代理共用同一份 `travel-costs` 即可采用相同的地形代价。修改权重后同时更新 `cost-revision`，3D 角色会在下一次 `ground-steer` 从真实位置重新寻路。

Marker Workshop 在同一个物理世界里推进角色。用 `TileStage3D.map-position(point)` 把连续的世界位置投到 2D 地图，步进后再把真实格号交给 `GameStageObjects` 处理拾取。试玩途中可以封住前方的格子，角色会绕路。新墙碰到角色胶囊时，编辑保留原关卡。 [标准模块源码](../crates/xrack/ui/stage_navigation.xr) · [试玩示例](../examples/beacon-relay/marker-workshop.xr)

#### 关卡补给与触发 GameStageObjects

从 `xrack/ui/stage_objects.xr` 导入 `GameStageObjects`、`StageActorCell` 和 `StageObjectEvent`。绑定 `TileStage3D.stage`，在每个逻辑步用 `sample(actors)` 提交角色 ID 和格号。2D 角色用 `TileStage3D.map-cell(point)`，3D 角色用 `world-cell(point)` 转换成同一套格号。3D 投影按 XZ 平面取格。暂时离场的角色可从采样列表移除。

当角色进入或离开 `trigger` 格时，`event(event)` 会报告 `Entered` 或 `Exited`。一批状态提交后，按离开、进入、领取的顺序派发事件。补给按标记顺序处理，同时进入同一格的角色按 `actors` 的顺序尝试领取。`grant(actor, marker)` 可将补给交给背包，返回 `true` 才提交领取并报告 `PickedUp`。拒收的补给在下次采样时可重试。

补给用 ID 和标签识别，移动格子保留领取状态。`picked-up(id, tag)` 可绑定 2D 和 3D 物体的可见性。`stage-key` 区分不同关卡的状态。`save-state()` 与 `load-state(tokens)` 提供已领取补给的带版本列表，可与背包状态一起保存。读档后的第一次采样重新建立触发区占用。 `reset()` 可在重开关卡时清除领取和占用记录。

**Stage Dispatch** 让左侧 2D 巡检员和右侧 3D 小车同时进入继电区、竞争同一箱电池。移动触发器可以验证离开事件。背包满时尝试另一个补给，再用掉电池，仍停在补给格的角色会自动重试领取。 [示例](../examples/beacon-relay/stage-dispatch.xr)

```sh
bazel run //examples/beacon-relay:play_stage_dispatch
```

#### 图块关卡试玩 TileStagePlayer

从 `xrack/ui/stage_player.xr` 导入 `TileStagePlayer`。将 `@text-file("stage.xrstage")` 绑定给 `stage-text`，把图集绑定给 `art-atlas`，再配置图集行列、间距、边距和裁剪尺寸。`tile-aspect` 是 2D 格子的宽高比。2D 图层显示原图集和单格方向，3D 视口同步显示地形碰撞和同一个角色。

点击 2D 地图时，从角色当前的物理脚点向该格寻路。`go-to-exit()` 也可在回调中驱动试玩，`actor-cell`、`pickups`、`last-marker` 和 `reached-exit` 提供可观察的游戏状态。用 **Reload stage** 回到入口。来回切换原生程序和 VS Code 预览时，可以共用 `.xrstage`。 [导入 Tiled 地图](editor.md#导入-tiled-地图)

`TileStagePlayer` 也接受 `travel-costs` 与 `cost-revision`。**ImportedWeightedStage** 用橙色显示高代价格、绿色点显示当前 `route`。先点 **Go to exit**，再点 **Move terrain hazard**，可以边走边观察 3D 角色选择新的路线。 [试玩源码](../examples/beacon-relay/tiled-play.xr)

```sh
bazel run //examples/beacon-relay:play_tiled_stage -- --weighted
```

#### 建筑占格与路线保护 TileBuildGrid

从 `xrack/ui/build_grid.xr` 导入 `TileBuildGrid`、`GridBuilding`、`GridRoute` 和 `GridTraveler`。用 `tiles` 和 `columns` 配置矩形网格，`0` 为可通行格，其余值为障碍。 `routes` 列出必须保留的入口到出口路线，格子按行编号，从 `0` 开始。

| 接口 | 用法 |
| --- | --- |
| `reset() -> bool` | 校验初始地图并保存地图和保护路线。配置非法时保留当前状态。 |
| `place(building: GridBuilding, live-routes: [GridRoute]) -> GridBuildResult` | 用左上格及宽高申请矩形占地。整块可用且保护路线均可达时才提交。重复 ID、越界、已有障碍和切断路线各返回相应结果。 |
| `remove(id: string) -> bool`、`path(start, goal) -> [int]` | 移除建筑并恢复它占用的格子，以当前布局用 A* 查询路线。成功的修改增加 `revision`，`buildings` 可驱动两个视图的建筑显示。 |
| `walk(traveler: GridTraveler, goal: int, distance: float) -> GridTraveler` | 用格为单位推进。 `cell` 是最近经过的中心格，`next` 与 `fraction` 描述正在走的边。有剩余距离时先到下一中心，再按当前图继续走。 |

把正在移动的实体的当前格、下一格到出口的路线一并传给 `place`，避免在移动途中占掉它脚下或即将到达的位置。**Grid Defense** 将同一个网格画在 2D 地图和 3D 地面上。点击空格建塔会改变路线，点击已有建筑拆除并恢复通路。通过 **Clock: Manual** 可以逐步观察前进中的实体完成已走的一段，再采用新路线。界面还提供录制、暂停回放和单步。运行 `bazel run //examples/relay-outpost:play_grid_defense` 或在 VS Code 打开示例。 [关卡源码](../examples/relay-outpost/grid-defense.xr)

#### 多关卡进度 GameCampaign

从 `xrack/ui/campaign.xr` 导入 `GameCampaign` 和 `GameLevel`。`levels` 按通关顺序声明，每个条目有稳定且唯一的 `id` 及用于显示的 `title`。`start()` 开始新进度并进入第一关。把 `campaign.level.id` 绑定到 `Loader.source`，令候选名称与关卡 ID 对应。候选既可以包含 2D 控件，也可以包含 `SceneView3D`。

| 接口 | 用法 |
| --- | --- |
| `entered(level, ticket)` | 进入关卡后触发。将 `ticket` 保存到本次尝试的状态和异步操作里。 |
| `complete(ticket) -> bool` | 当前尝试首次完成时提交进度、解锁下一关，并触发 `level-cleared(level, ticket)`。过期或重复的票据会被拒绝。 |
| `advance() -> bool`、`retry() -> bool` | 通关后进入下一关，或重新开始当前关。两者都会分配新的票据。 |
| `play(id) -> bool`、`unlocked(id) -> bool` | 重玩任一已解锁关卡，或查询关卡是否可选。 |

`cleared` 表示本次尝试是否完成，`completed-count` 统计已通关的关卡，`finished` 表示整个关卡列表已通关。重试和重玩保留已解锁的进度。对于复用同一个 Loader 候选的重试，可在 `entered` 重置玩法状态，或让关卡按票据区分每次尝试。

`save-state()` 返回带版本的 `[string]`，包含当前关卡 ID、当前尝试的通关状态和已完成关卡的有序 ID。用 `load-state(state)` 载入后会分配新票据，恢复进度和通关状态。刚通关时保存，读档后可以直接推进下一关。旧格式的存档按未通关的当前尝试载入，保留原有的解锁进度。版本、关卡或顺序校验失败时返回 `false`。

运行 `bazel run //examples/beacon-relay:play_relay_circuit`，或在 VS Code 打开示例。对三个开关分组操作，让所有继电器断电，再进入下一关。中途用 **Retry room** 可以重新摆好当前关的开关。 [Relay Circuit 示例](../examples/beacon-relay/relay-circuit.xr)

#### 游戏分支对话

从 `xrack/ui/dialogue.xr` 导入 `GameDialogue`、`DialogueLine`、`DialogueChoice` 和 `DialogueFlag`。每页 `DialogueLine` 有唯一 ID、说话者和文本。顺序对话用 `next` 指向下一页，分支页用 `choices` 声明多个选项。任一分支都可以回到前面的页。顺序页或选项的 `next` 为空时，继续或选择它会结束对话。`start(id)` 校验页面引用和选项 ID，通过后才切换当前对话。

`option(index)` 返回带 `id`、`text`、`enabled` 和 `ticket` 的 `DialogueOption`。用它绘制按钮并调用 `choose(ticket, id)`。选项的 `requires` 指向 `flags` 中的条件 ID，空字符串表示始终可选。条件会随背包或任务状态实时变化，执行选择时会再次确认。无选项页用 `advance(ticket)` 继续，用 `cancel(ticket)` 主动关闭。每次切页会生成新票据，异步操作应携带发起时的票据。

`transitioned(change)` 在状态提交后触发，包含前一页、当前页、所选项、作者定义的 `action` 和结束原因。应用可用 `action` 提交道具、记录任务或启动场景机关。无效、锁定或过期的选择只返回相应的 `DialogueResult`。

运行 `bazel run //examples/relay-outpost:play_harbor_signal`，或在 VS Code 打开示例。点击 3D 场景中的工程师可询问电池位置。在对话打开时拿起电池，交付选项会立即解锁。交出电池后，信号灯点亮。 [Harbor Signal 示例](../examples/relay-outpost/harbor-signal.xr)

#### 游戏任务目标与进度

从 `xrack/ui/objectives.xr` 导入 `GameObjectives` 和 `ObjectiveDefinition`。每个目标声明唯一的 `id`、标题、正整数 `target` 和前置目标 ID 列表 `requires`。目标可按任意顺序声明，`begin()` 会验证所有前置引用并拒绝依赖环。没有前置条件的目标可以并行推进，其他目标要等全部前置目标完成。

调用 `record(ticket, id, key, amount)` 写入一次游戏事件。用这次任务运行的 `ticket`，以及该运行内唯一的事件键 `key`。例如每个地图信标用自己的 ID 作为键，重复进入感应区也只记一次。返回值区分已记录、无效、锁定、已完成、重复键和过期票据。成功时数量最多累加到 `target`，提交完成后触发 `recorded(progress)`。可以绑定 `progress(id)`、`completed-count` 和 `finished` 来显示任务状态。

`snapshot()` 返回独立的 `[ObjectiveEvent]` 记录。`restore(events)` 按当前目录重放并验证顺序，成功后生成新票据，不重发 `recorded`。重复、未知或顺序不合法的事件会让恢复失败，原任务进度仍可使用。被锁定的上报不会占用事件键，解锁后可以用同一个键重试。

运行 `bazel run //examples/beacon-relay:play_beacon_survey`，或在 VS Code 打开示例。用按钮派巡检车到各站，车辆进入 `Area2D` 才会上报任务。扫描两个信标并启动发电机后，再去上行站上传调查结果。 [Beacon Survey 示例](../examples/beacon-relay/beacon-survey.xr)

#### 游戏背包与道具交换

从 `xrack/ui/inventory.xr` 导入 `GameInventory`、`InventoryItem`、`InventoryStack` 和 `InventoryResult`。用 `catalog` 声明道具 ID 和各自的 `stack-limit`，用 `capacity` 限制槽位数。例如堆叠上限为 2 的道具有 3 件时，占用两个槽位。`quantity(id)` 可直接绑定到界面，`slots-used` 和 `kinds` 分别表示占用的槽位和道具种类数。

| 接口 | 用法 |
| --- | --- |
| `add(id, count)`、`take(id, count)` | 拾取或消耗同一种道具。 |
| `exchange(costs, rewards)` | 一次提交多项消耗和产出。先检查库存，再计入消耗腾出的槽位，最后检查完整产出是否能放下。 |
| `exchange-with-tools(costs, rewards, tools)`、`can-exchange-with-tools(costs, rewards, tools)` | 扣除材料后检查工具是否仍在，再判断产物能否放入背包。`can-exchange-with-tools` 执行同样的检查，保留库存且不触发 `changed()`。 |
| `snapshot()`、`restore(stacks)` | 导出独立的 `[InventoryStack]` 清单，或按当前目录和容量恢复。应用可以把清单随存档保存。 |

写操作返回 `InventoryResult`。`Applied` 表示提交成功，`MissingItems` 表示库存不足，`NoSpace` 表示槽位不足，`Invalid` 表示目录、道具 ID 或数量非法。失败时，已经试算的消耗和产出不会写入背包。成功提交后才触发 `changed()`，回调读到的是本次提交后的数量和槽位。

运行 `bazel run //examples/relay-outpost:play_relay_foundry`，或在 VS Code 打开示例。点击 3D 工作台上的零件可拾取，也可以使用面板按钮。两块金属板合占一个槽位。若废料占了第二个槽位，先归还废料再拿电池。合成继电器后点击控制台安装。 [Relay Foundry 示例](../examples/relay-outpost/relay-foundry.xr)

#### 配方与批量合成 GameCrafting

从 `xrack/ui/crafting.xr` 导入 `GameCrafting` 和 `CraftRecipe`。配方有唯一 `id`，并声明 `ingredients`、`tools` 和 `products`。合成多批时，材料和产物按批数倍增，工具只需在工作台保留配方指定的数量。用 `unlocked(id)` 接入蓝图、任务进度或技能等级。

现有背包可直接接入配方组件。把 `inspect(costs, rewards, tools)` 转给 `GameInventory.can-exchange-with-tools`，把 `exchange(costs, rewards, tools)` 转给 `GameInventory.exchange-with-tools`。工具检查发生在扣除材料之后、加入产物之前，所以同一物品可以同时是材料和工具，工具所需的份数必须单独保留。

`quote(id: string, batches: int) -> CraftQuote` 返回试算结果、所需材料、工具和产物。 `craft(id: string, batches: int) -> CraftQuote` 会用当前蓝图和库存重新检查，成功时只提交一次交换并触发 `crafted(receipt)`。批数非法、配方缺失、材料或工具不足、容量不足时可从 `result` 读取原因。

**Workshop Relay** 用 2D 背包和 3D 工作台显示同一次合成。先装货并解锁蓝图，满背包时尝试合成会保留原库存。点 **Trim ore** 去掉一件多余的矿石，材料消耗就能腾出产物的槽位。成品出现在 3D 工作台，校准器留在背包。运行 `bazel run //examples/relay-outpost:play_workshop_relay`，或在 VS Code 打开示例。 [组件源码](../crates/xrack/ui/crafting.xr) · [Workshop Relay 示例](../examples/relay-outpost/workshop-relay.xr)

#### 加权掉落与拾取 GameLootTable

从 `xrack/ui/game_loot.xr` 导入 `GameLootTable`。每条 `LootEntry` 声明整数 `weight`，结果可为 `LootOutcome::Item(id, minimum, maximum)` 或 `Nothing`。权重为 0 的条目不会被抽中，正权重总和最多为 2147483648。数量区间含两端，可包含最多 2147483648 个值。

`roll(draws: int) -> LootRoll` 一次抽取 1 到 256 次，合并同一道具的数量，并记录空结果次数。 `LootDrawMode::WithReplacement` 允许条目重复出现，`WithoutReplacement` 在本轮抽中后移除该条目。通过 `reset(seed)`、`snapshot()` 和 `restore(state)` 重现结果。无效的表、无效抽数和数量溢出均保留原随机状态。

将掉落清单交给 `GameLootPickup.publish(rewards) -> int`，取得标识这份掉落的票据。用 `claim(ticket: int) -> LootClaim` 拾取。接到 `receive(rewards)` 时可让背包调用 `exchange([], rewards)`。背包满时会保留掉落和原票据，成功提交才会触发一次 `claimed(ticket, rewards)`。用 `clear()` 让掉落从场景消失。

**Cache Relay** 用固定种子产生补给。可以从 2D 补给格或 3D 货箱拾取同一份掉落。背包满时先点 **Free pack slot**，再拾取刚才抽到的物品。运行 `bazel run //examples/relay-outpost:play_cache_relay`，或在 VS Code 打开预览。 [组件源码](../crates/xrack/ui/game_loot.xr) · [Cache Relay 示例](../examples/relay-outpost/cache-relay.xr)

#### 装备槽与配装 GameEquipment

从 `xrack/ui/equipment.xr` 导入 `GameEquipment`。用 `EquipmentSlot { id, kind }` 声明槽位，用 `EquipmentItem { id, kind, modifiers }` 声明可装备物品及其数值修正。同一种类可以有多个槽位，每个槽位只有一件装备。可用纯回调 `allows(slot, item)` 检查角色资格或解锁条件。

`equip(slot: string, item: string)` 替换指定槽位，`unequip(slot)` 把装备放回背包，`apply-loadout(selections)` 替换整套装备。将 `exchange(costs, rewards)` 转给背包的 `GameInventory.exchange`。一次配装只按每种道具的净增减提交，交换两个槽位可以沿用已经装备的物品。容量不足、槽位不兼容或未解锁时保留原背包和装备。 `changed()` 在装备和数值更新后触发一次。

可用 `equipped(slot)` 读取物品 ID，`snapshot()` 取得独立的槽位与道具清单。数值修正在装备时复制。 `stat(id, base)` 先累加装备加值，再乘装备系数。和临时状态一起使用时，可调用 `effects.stat-with("speed", base, gear.modifier("speed"))`，让两种来源的加值在乘系数前统一结算。

`can-restore-loadout(selections)` 可预先校验存档中的槽位与物品。`restore-loadout(selections)` 用于恢复可信存档的装备，按当前定义重算数值加成。背包余量由同一份存档独立提供。正常换装仍由 `allows` 和 `exchange` 检查。

**Loadout Relay** 在 2D 面板和 3D 跑道演示同一辆小车。装满背包后卸下旧马达会被拒绝，换装时却可以用新马达腾出的槽位放回旧件。换上增强马达后速率从 2.5 变为 4.5，安装护甲后两个视图都会显示新的防护状态。运行 `bazel run //examples/relay-outpost:play_loadout_relay`，或在 VS Code 打开示例预览。 [组件源码](../crates/xrack/ui/equipment.xr) · [Loadout Relay 示例](../examples/relay-outpost/loadout-relay.xr)

#### 游戏检查点与重生

从 `xrack/ui/checkpoints.xr` 导入 `GameCheckpoint`、`CheckpointSnapshot`、`CheckpointSpawn`、`CheckpointField`、`CheckpointValue` 和 `CheckpointData`。用 `capture(snapshot)` 保存当前运行中的一个检查点。快照包含非空的 `id`、`CheckpointSpawn::At2D(position)` 或 `At3D(position)`，以及应用选择保存的有名字段。字段值支持布尔、整数、浮点、字符串和 2D／3D 坐标。

`capture` 成功后才替换旧检查点并触发 `captured(id)`。重复字段名、缺失值和无效坐标会让捕获返回 `false`。字段列表会复制，修改原始列表或 `snapshot()` 返回的拷贝后，保存的数据仍可用于重生。

调用 `restore()` 会触发 `restored(snapshot)`。在处理器里用 `match` 读出重生位置，再更新角色和关卡状态。2D 图块角色可调用 `teleport`，3D 物理角色可调用 `Physics3D.teleport-character`。`CheckpointData.value(snapshot, key)` 读取指定字段，`CheckpointData.flag(snapshot, key, fallback)` 读取布尔字段。`available`、`active-id` 和 `restore-count` 可绑定到状态面板。用 `clear()` 开始一轮新游戏。

运行 `bazel run //examples/beacon-relay:play_checkpoint_courier`，或打开示例预览。点 **Run lane** 依次拿到钥匙、激活检查点、给门充能。踩到红色格后，角色回到检查点并保留钥匙，检查点之后取得的电量和门状态随快照恢复。 [Checkpoint Courier 示例](../examples/beacon-relay/checkpoint-courier.xr) · [模块源码](../crates/xrack/ui/checkpoints.xr)

#### 游戏存档与读档

`GameCheckpoint.save-state()` 把当前检查点编码为带版本的 `[string]`，供应用保存。字符串、整数、浮点和坐标会保留各自的字段类型。还没有激活检查点时，返回空列表。用 `load-state(state)` 导入一份存档，再调用 `restore()` 将其中的位置和字段应用到关卡。版本、结构或字段校验失败时，原检查点仍可使用。

在 Checkpoint Courier 中，**Save** 保存已激活的检查点，**Continue** 读入并恢复它。VS Code 预览的存档槽随当前会话保留。原生示例可以指定存档文件，启动时会读取已有记录。

```sh
bazel run //examples/beacon-relay:play_checkpoint_courier -- --save-file ./courier-save.json
```

示例宿主将字符串列表写为 JSON。写入使用同目录临时文件和原子替换，读写上限为 1 MiB。 [文件存储源码](../examples/beacon-relay/checkpoint_storage.rs)

#### 组合存档

从 `xrack/ui/game_save.xr` 导入 `GameSaveCodec` 和 `GameSaveSection`。每个分区有唯一的 `id` 和一个 `[string]` 载荷。`encode(sections)` 打包成带版本和长度的字符串列表，`decode(tokens)` 校验整体格式，`section(bundle, id)` 按名称取分区。载荷中的字符串可以包含换行、分隔符和 Unicode 字符。

关卡可直接使用 `GameCampaign.save-state()`。背包和任务的类型化快照可通过 `encode-inventory` 和 `encode-objectives` 编为载荷，读档时用相应的 `decode` 接口还原。应用可先调用 `GameCampaign.can-load-state`、`GameInventory.can-restore` 和 `GameObjectives.can-restore`，全部通过后再在同一回调提交。出生点可用 `GameCheckpoint.save-state()` 保存，通过 `can-load-state` 预校验。

**Archive Run** 在一份存档中保存塔台关卡、扫描器和任务进度。预览里的 **Save** 和 **Continue** 使用会话内存。原生示例指定路径后会保存 JSON，重启时自动尝试续玩。演示先校验三个分区，再提交经过校验的状态。 [Archive Run 示例](../examples/beacon-relay/archive-run.xr)

```sh
bazel run //examples/beacon-relay:play_archive_run -- --save-file ./archive-run.json
```

#### 玩家档案 GamePlayerProfile

从 `xrack/ui/player_profile.xr` 导入 `GamePlayerProfile` 和 `ProfileLoadResult`。玩家档案管理背包、装备槽和掉落随机序列，可以直接用在 2D 和 3D 游戏里。用 `catalog` 和 `capacity` 配置背包，用 `slots` 和 `items` 定义装备，用 `loot-entries` 定义掉落。用 `exchange`、`equip` 和 `unequip` 更新背包与装备，用 `roll-loot` 抽取奖励，再按玩法决定是否将奖励放入背包。

`save-state() -> [string]` 将背包数量、装备槽里的物品 ID 和下一次抽取使用的随机状态打包。宿主可将字符串列表保存到文件。加载同一份存档时使用相同的掉落表、抽取模式和随机流，就能复现下一次抽取。

`fresh-state(seed) -> [string]` 可以生成指定种子的空档案。`can-load-state(tokens)` 校验但不提交；`load-state(tokens) -> ProfileLoadResult` 先按当前物品目录、背包容量及装备槽规则校验，再一起恢复三个部分。已装备物品的属性加成按当前定义重算。成功后触发一次 `changed()`，在回调中即可读取恢复后的背包、装备和随机状态。格式损坏返回 `Malformed`，背包或装备不符合当前规则时分别返回 `InventoryRejected`、`EquipmentRejected`，原状态保留。

**Convoy Archive** 同时展示 2D 货单和 3D 车体。保存后可以换发动机并抽取补给，读档后会恢复原来的发动机并复现同一次抽取。VS Code 预览使用会话内存。原生示例接受存档路径，重启后会尝试续玩。 [Convoy Archive 示例](../examples/beacon-relay/convoy-archive.xr)

```sh
bazel run //examples/beacon-relay:play_convoy_archive -- --save-file ./convoy-save.json
```

#### 跨关卡续局 GameRun

从 `xrack/ui/game_run.xr` 导入 `GameRun` 和 `RunLoadResult`。用 `levels` 配置关卡，用 `objectives` 配置可选的任务日志。背包目录、装备槽和掉落表沿用 `GamePlayerProfile` 的类型。用 `start(seed)` 开局，`complete(ticket)` 通关，`advance()` 进入下一关。重玩、推进和续局都会分配新票据，任务记录和检查点只接受当前关卡的票据。

| 接口 | 用法 |
| --- | --- |
| `capture-checkpoint(ticket, snapshot)` | 登记本关的检查点。位置可用 `CheckpointSpawn::At2D` 或 `At3D`，也可附带机关开关等类型化字段。切换关卡会清除上一关的检查点。 |
| `save-state() -> [string]` | 编码当前关卡、任务日志、玩家档案和可选的检查点。由应用选择存储位置和写入时机。 |
| `load-state(tokens) -> RunLoadResult` | 在当前规则下校验各分区和检查点归属。全部通过后才恢复，失败时保留进度、票据和当前位置。 |
| `entered(level, ticket)` | 开局、推进或重玩后可初始化关卡，也可用 `level.id` 绑定自己的 `Loader`。 |
| `restored(level, ticket)` | 读档后触发一次。在回调里读取 `checkpoint()`、任务、物品或装备，将恢复的位置及字段应用到游戏场景。回调期间可以读取和保存档案，变更进度的操作等回调结束后再调用。 |

**Crossing Archive** 从 2D 码头开始，安装线圈后进入 3D 塔台。可在码头刚通关时保存，进入塔台后读回码头，并继续推进。也可在塔台发报后存档，重启时恢复塔台位置、信号灯、任务进度和补给。VS Code 预览通过会话内存保存。 [Crossing Archive 示例](../examples/beacon-relay/crossing-archive.xr)

```sh
bazel run //examples/beacon-relay:play_crossing_archive -- --save-file ./crossing-archive.json
```

#### 游戏场景转场 GameSceneTransition

从 `xrack/ui/scene_transition.xr` 导入 `GameSceneTransition`、`SceneTransitionPhase` 和 `SceneTransitionResult`。把 `Loader` 或关卡视图放进组件，转场期间内部控件暂停输入，父组件可把游戏时钟的 `running` 绑定到 `!transition.busy`。默认由帧时钟推进。重放和测试可设置 `automatic: false`，再用 `advance(seconds)` 驱动。用 `cover-seconds`、`reveal-seconds` 和 `curtain` 配置遮罩，`load-timeout` 为等待新关卡的秒数，设为 0 可一直等待。

| 接口 | 用法 |
| --- | --- |
| `request(target) -> int` | 发起转场并返回票据。目标为空或已有转场时返回 0。 |
| `covered(target, ticket)` | 遮罩到达全不透明后触发一次。用这个回调启动加载，并保留票据。 |
| `ready(ticket)`、`fail(ticket)` | 在 `Loader.loaded()` 中确认新实例已挂载，或用 `fail` 报告加载失败。旧票据及已处理的请求会被拒绝。 |
| `commit(target, ticket) -> bool` | 收到有效的就绪确认后，在遮罩后提交关卡切换。返回 `false` 会按失败处理。 |
| `cancel(ticket)` | 在淡出或等待读取时撤销当前请求。 |
| `settled(target, ticket, result)` | 成功、失败、超时或取消时回调一次。可在这里清理待加载分支。 |
| `finished(target, ticket, result)` | 遮罩退出并恢复输入后触发。可在这里把焦点交给当前的 Loader。 |

**Fade Relay** 用异步 Loader 加载 2D 码头和 3D 山脊站。等待期间保留原关卡的 Loader，只在新关卡实际挂载并提交后切换。点击 **Try missing** 可验证超时之后，原关卡的线圈充电次数仍在。 [Fade Relay 示例](../examples/beacon-relay/fade-relay.xr)

```sh
bazel run //examples/beacon-relay:play_fade_relay
```

#### 主动交互与长按确认 GameInteraction

从 `xrack/ui/interaction.xr` 导入 `GameInteraction`、`InteractionTarget`、`InteractionAim` 和 `InteractionLocation`。用 `InteractionAim::In2D(position, forward)` 或 `In3D(position, forward)` 提供玩家位置和朝向。目标的 `location` 使用对应的 `InteractionLocation` 变体，并用 `length` 指定 2D 有效距离、用世界单位的 `float` 指定 3D 有效距离。

目标包含稳定的唯一 `id`、提示 `prompt`、`enabled`、`priority` 和以秒计的 `hold-time`。组件先按距离和 `field-of-view` 检查候选项，再通过可选的纯回调 `can-see(target)` 检查遮挡。优先级较高的候选项优先。同优先级选择距离最近的目标，平局时保留仍有效的当前目标，否则沿用列表顺序。把 `target.prompt`、`available` 和 `progress` 绑定到提示与进度指示。

- 玩家、目标或障碍变化时调用 `refresh()`。用 `PhysicsWorld2D.ray-cast` 或 `Physics3D.ray-cast` 实现 `can-see` 时，可只查询会阻挡交互的碰撞层。
- 按下时调用 `press()`，松手或取消时调用 `release()`。零秒目标立即触发 `activated(target)`。持续按下期间，每个固定步调用 `advance(seconds)` 推进长按。
- 长按保留原目标。目标消失、超出距离、被遮挡或禁用时清除进度，需要松开后再次按下才能确认。重复的按下事件只消费一次。

**Airlock Relay** 将同一段走廊画成 2D 和 3D 两个视图。用 **Aim in 2D** 或 **Aim in 3D** 切换物理视线查询，挡板关闭时会挡住视线。拾起电池并移动到气闸旁，再长按操作按钮。确认后从背包取出电池并开启气闸。 [气闸示例](../examples/relay-outpost/airlock-relay.xr) · [交互组件源码](../crates/xrack/ui/interaction.xr)

```sh
bazel run //examples/relay-outpost:play_airlock_relay
```

#### 压力板与关卡电路 GameCircuit

从 `xrack/ui/game_circuit.xr` 导入 `PhysicsPressurePlate`。将 `world` 绑定到 3D 物理世界或 `PhysicsWorld2D.physics-world`，并绑定触发区的 `sensor` 句柄与参与称重的 `bodies: [int]`。每次物理步进后调用 `sample()`，按当前重叠的刚体质量更新 `load`、`occupant-count` 与 `pressed`。重复的句柄只计一次。载荷达到 `press-at` 时压下，降到 `release-at` 或更低才松开，可避免重量在临界值附近波动时反复触发。

`GameCircuit.configure(nodes: [CircuitNode])` 检查接线并计算执行顺序。每个节点用 `id`、`rule: CircuitRule` 和 `inputs: [string]` 声明。节点可按任意顺序编排。空或重复 ID、未知或重复输入、无效参数和环路会返回对应的 `CircuitBuild`，保留上一份有效电路的状态。成功应用新配置会清空旧的计时与锁存状态。每个电路最多 256 个节点，每个节点最多 32 条输入。

| 规则 | 行为 |
| --- | --- |
| `Input` | 读取本步提供的同名开关。未提供时为假。 |
| `All`、`Any`、`Not`、`AtLeast(count)` | 取全部、任一、单输入取反或至少指定数量。 |
| `Hold(ticks)` | 输入连续为真的步数达到阈值才输出真。中断后重新计时。 |
| `Latch` | 两个输入依次为置位与复位。当它们同时为真时，复位优先。 |

在 `GameClock.step` 中把本次采样的 `CircuitSignal { id, active }` 列表传给 `circuit.step(inputs)`。一次调用代表一个游戏 tick，下游节点读取同一 tick 内已计算的上游状态。`CircuitStep.edges` 只返回本步发生变化的信号，按依赖顺序排列，可用于开门音效、计分或任务事件。忽略边沿时，也可直接绑定 `active(id)` 或读取 `outputs`。重复、未知或指向非输入节点的读数会拒绝整批采样，并保持 tick 和输出。

**Relay Locks** 用 2D 压力板测量两块配重，用 3D 压力板确认另一只箱子。两边持续满足条件后，电路升起带真实碰撞体的门。取走箱子后门仍保持打开，直到点击 **Reset latch**。运行 `bazel run --config=vsix //examples/beacon-relay:play_relay_locks`，或打开 VS Code 预览。 [组件源码](../crates/xrack/ui/game_circuit.xr) · [双视口示例](../examples/beacon-relay/relay-locks.xr)

#### 固定步进输入回放

从 `xrack/ui/replay.xr` 导入 `GameReplay` 和 `GameInputFrame`。在每个 `GameClock.step` 把游戏实际会消费的动作传给 `tape.advance(live)`，再用返回的 `input` 推进一步。`available` 表示本步是否有输入可消费。记录的是仿真步里的输入，短按应先通过按下计数或应用队列锁存到当前步。

`GameInputFrame` 提供 `movement`、`look` 和三个动作掩码 `held`、`pressed`、`released`。应用为每个动作分配不同的正整数旗标，使用 1、2、4、8 等 2 的幂。可用 `GameInput.has(input.pressed, flag)` 检查某个动作有没有在这一步按下。3D 程序也可以用同一份回放记录移动和视角输入。

调用 `record()` 开始一次新的记录。连续相同的输入会合并成一条带步数的 `GameReplayRun`。默认最多记录 36,000 步。`stop()` 结束记录并保留录像，`play()` 开始回放。`steps-per-second` 要与 `GameClock` 一致。回放到最后一步后进入 `Finished`，继续调用 `advance()` 会返回无输入。

回放过程中用 `pause()` 保留当前游标，`resume()` 从原位置继续。在 `Paused` 状态下，定时调用 `advance()` 不消费录像。调试按钮可以调用 `step()` 取出一份输入，再执行恰好一个游戏步。最后一个单步仍会返回输入，然后进入 `Finished`。调用 `step()` 时如果步频不匹配，录像会保持暂停和原游标。

`snapshot()` 返回独立的帧序列，`load(tape, rate)` 可载入由宿主保存的序列。应用负责在录制和回放开始前恢复同一份初始游戏状态、随机种子和关卡。Ledge Hop 的 **Record** 从起点开始录制，**Stop** 可提前结束，**Replay** 重放这段操作。完成关卡时也会自动结束录制。 [Ledge Hop 示例](../examples/beacon-relay/ledge-hop.xr) · [回放模块源码](../crates/xrack/ui/replay.xr)

Depot Patrol 将调度、开关实体门和移箱操作编码为输入动作。录制和回放都从重建后的物理世界开始。用 **Pause** 冻结画面，点击 **Step** 可观察下一物理步如何提交门的位置并更新路线，再用 **Resume** 继续到站。 [Depot Patrol 示例](../examples/depot-patrol/patrol.xr)

#### 游戏命令回放 GameCommandReplay

从 `xrack/ui/command_replay.xr` 导入 `GameCommandReplay`、`GameCommand` 和 `GameCommandValue`。命令由应用提供名称和参数，参数支持索引、文本、2D 或 3D 点以及空值。 `context` 可标记地图、规则版本和随机种子，和固定步频一起用于校验可回放性。

| 接口 | 用法 |
| --- | --- |
| `record()`、`submit(command: GameCommand) -> bool` | 开始记录，按提交顺序保存当前模拟步边界上的命令。应用可选择只记录成功的玩法操作。 |
| `record-tick() -> bool` | 每实际推进一个固定模拟步时调用一次。空步也会保留，连续操作可以发生在同一边界。 |
| `stop()`、`snapshot() -> GameCommandTape`、`load(tape: GameCommandTape) -> bool` | 结束录制或回放并清零游标。快照包含上下文、步频、总步数和稀疏命令批次，批次及其中的命令都独立复制。加载校验批次顺序、容量和兼容性，失败时保留原回放。 |
| `play()`、`pause()`、`resume()`、`next()`、`step()` | 从头回放或控制回放游标。播放时用 `next()`，暂停时用 `step()` 取一帧。 `cursor` 表示已取出的模拟步数。 |
| `branch() -> bool` | 从应用已消费的位置继续记录。保留已应用的命令和固定步，丢弃游标后尚未取出的命令。同一步的末尾命令如果已经取出，也会保留。 |

收到 `GameCommandFrame` 后，先按顺序应用 `commands`，再在 `simulate` 为真时执行一个固定步。停止前、最后一个模拟步之后的命令也会交付，此时 `simulate` 为假。容量溢出或录制中变更上下文、步频会使本次采集不可回放。应用在播放前负责恢复与录制一致的初始状态。

在 **Grid Defense** 点击 **Record new round**，建造、拆除并推进关卡，然后停止录制。 **Replay** 从初始地图开始并保持暂停， **Step replay** 可以看到建造改变路线的那一步， **Resume** 则按原步频播放剩余部分。 [回放模块源码](../crates/xrack/ui/command_replay.xr) · [关卡示例](../examples/relay-outpost/grid-defense.xr)

从同一模块导入 `GameCommandCodec`，可用 `encode(tape: GameCommandTape) -> string` 导出快照。文本带有格式版本，保留命令顺序、Unicode、换行和 2D/3D 点坐标。`decode(text: string) -> GameCommandDocument` 检查格式、容量、步数和批次顺序。结果的 `valid` 为真后，将 `tape` 交给 `GameCommandReplay.load()` 校验当前关卡上下文和步频。应用也可在载入前校验玩法命令和参数范围。

在 Grid Defense 点击 **Replay & checkpoint…**，用 **Copy text** 复制录完的对局。也可以把这段文本存为文件。另开原生窗口或 VS Code 预览，用 **Paste text** 和 **Replay from start** 从第 0 步开始。格式错误或地图定义无效时保留当前棋盘和已有录像。

#### 回放状态校验 GameReplayAudit

从 `xrack/ui/replay_audit.xr` 导入 `GameReplayAudit`，从 `xrack/ui/checkpoints.xr` 导入 `CheckpointField` 和 `CheckpointValue`。用 `CheckpointField` 给待校验的状态命名。可以记录人物位置、任务计数、布尔状态和下次抽取的随机数状态。每个采样点里的键应唯一，校验按键名匹配。数值与坐标逐值比较。需要容忍浮点误差时，可以在采样表达式里先归一化或量化坐标。

| 操作 | 约定 |
| --- | --- |
| `record()`、`capture(tick, fields)` | 第一个采样点为 0，记录执行第一条命令或第一步模拟之前的状态。之后可每步记录，或只选关键步，并记录最后一个边界。 |
| `snapshot() -> [ReplayAuditSample]`、`load(samples)` | 快照独立复制采样点和字段。载入校验顺序、容量、字段键和字段值。载入失败时保留当前记录和游标。 |
| `check()`、`verify(tick, fields)` | 恢复录制时的初始世界后开始校验。按录制时的边界顺序读状态，未记录的中间步可以经过。 |
| `finish(tick)` | 确认终点。所有采样点均已匹配，且最终步号一致时，模式变为 `Passed`。 |
| `diverged(difference)` | 首次失败时回调一次。用 `difference.tick`、`key`、`expected` 和 `actual` 查看差异。玩法可停止继续推进。 |

**Drift Replay** 用同一套回放驱动二维遥测和三维刚体，校验位置、电量和随机状态。点击 **Record route** 记录一段路线，再用 **Replay from start** 和 **Step** 检查每一步。启用 **Inject drift** 后，回放会停在第 3 步并列出位置差异。两个视图都用绿色标出预期位置，用橙色标出实际位置。 [Drift Replay 示例](../examples/beacon-relay/drift-replay.xr)

```sh
bazel run //examples/beacon-relay:play_drift_replay
```

#### 分享游戏复现文件 GameReplayArchiveCodec

从 `xrack/ui/replay_archive.xr` 导入 `GameReplayArchiveCodec` 和 `GameReplayArchive`。用 `encode(archive) -> [string]` 把游戏自己的初始状态、`GameCommandTape` 和 `GameReplayAudit.snapshot()` 的采样点写进同一份带版本的文件。初始状态是游戏提供的 `[string]`，可以直接放入现有的 `GameRun.save-state()` 或适合当前玩法的种子与出生位。宿主可以将结果保存成 JSON 字符串数组。

`decode(tokens) -> ReplayArchiveDocument` 校验分区、命令、采样顺序和终点。最后一个采样点对应最后一个回放帧。仅包含收尾命令的帧也占一个校验边界，物理步数照常以 `GameCommandTape.ticks` 为准。导入后可以再按当前关卡的规则检查初始状态、命令兼容性和第 0 个采样点，再一次提交命令与采样。

**Drift Replay** 可用 **Save replay** 和 **Load replay** 管理应用内的存档槽。VS Code 实时预览工具栏的 **Open Replay…** 和 **Save Replay…** 可以直接读写本地文件。原生程序指定路径后会在启动时读取已有文件，写入采用原子替换。成功导入后停在第 0 步，可以单步或连续播放。 [示例](../examples/beacon-relay/drift-replay.xr)

```sh
bazel run //examples/beacon-relay:play_drift_replay -- --replay-file ./drift.replay.json
```

#### 中途存档和续局

Grid Defense 的普通对局也会记录成功的建造、拆除和开局命令。战斗进行时打开 **Replay & checkpoint…**，点击 **Save checkpoint** 保存到当前存档槽。**Continue saved** 读取槽位，**Continue from text** 从粘贴的命令日志恢复。恢复会在独立对局中分批重建战场，全部命令应用成功后才切换。取消或遇到无法执行的命令时，继续保留原对局。在恢复位置用 **Step 0.25 s** 单步，或切换到 **Clock: Live** 继续玩。后续命令会接着写入日志，可以再次保存。

预览使用当前会话内的存档槽，跨预览可以复制存档文本。原生示例指定路径后会把存档原子写入磁盘，下次启动自动尝试恢复。 [关卡示例](../examples/relay-outpost/grid-defense.xr) · [命令回放组件](../crates/xrack/ui/command_replay.xr)

```sh
bazel run //examples/relay-outpost:play_grid_defense -- --save-file ./grid-defense.save
```

#### 可复现的游戏随机数 GameRandom

从 `xrack/ui/game_random.xr` 导入 `GameRandom`。每个实例有自己的随机状态。用 `reset(seed: int)` 开始一局，为刷怪、掉落或纯视觉效果分配独立的组件实例，并通过 `stream` 设置各自的序列。未显式重置的实例使用种子 0。修改 `stream` 后，通过 `reset` 启用新序列。

| 接口 | 行为 |
| --- | --- |
| `next() -> int` | 推进一次并返回范围为 0 到 4294967295 的整数。 |
| `unit() -> float` | 推进一次并返回范围为 [0, 1) 的浮点数。 |
| `index(count: int) -> int` | 推进一次并按比例映射到 `[0, count)`。支持 1 到 2147483648 个候选项。参数超出范围时返回 -1 并保留状态。 |
| `snapshot() -> int`、`restore(state: int) -> bool` | 读取和恢复随机状态，用于存档和热重载后的状态恢复。恢复只接受 0 到 4294967295，失败时保留当前状态。 |

生成器的状态递推为 `(state * 1664525 + 1013904223) % 4294967296`。相同种子、序列编号和抽取顺序可在解释器及 Rust AOT 中复现。把抽取放在固定步或玩法事件里。界面的绑定可以读取结果或快照。

Grid Defense 的 **Next seed** 设置下一局种子。该种子会随开局命令一起录制，回放时同时复现 2D 和 3D 的侦察机配色以及击落获得的 **Salvage**。旧回放里的无参数开局命令使用种子 0。 [随机数组件](../crates/xrack/ui/game_random.xr) · [关卡示例](../examples/relay-outpost/grid-defense.xr)

#### 合并游戏输入来源

从 `xrack/ui/replay.xr` 导入 `GameInputMixer` 和 `GameInputSource`。键盘、触屏和宿主输入各用一个稳定的来源 ID，通过 `submit(source)` 提交自己的 `GameInputFrame`。每个来源可以配置 `dead-zone`。移动和视角分别选择归一化后幅度最强的来源，同幅度时沿用登记顺序。

一个动作由任一来源按住时就保持 `held`。最后一个来源释放或 `disconnect(id)` 时才产生全局释放。把短按的 `pressed` 和 `released` 一起提交，两个边沿都会保留到下一次 `consume()`。应按输入更新顺序提交边沿。每个固定步调用一次 `consume()` 取出并清除边沿，保留轴和按住状态。返回值可以直接传给 `GameReplay.advance()`。

运行 `bazel run //examples/beacon-relay:play_input_relay`，或在 VS Code 打开示例。方向键和触屏摇杆可以移动小车。macOS、Windows、Linux 原生窗口和获焦的 VS Code 预览面板可以接收各自平台支持的手柄输入。也可以用 **Sim pad right** 和 **Tap sim pad pulse** 模拟手柄输入。点 **Record input** 录下移动和脉冲，再点 **Replay input** 重放。 [Input Relay 示例](../examples/beacon-relay/input-relay.xr)

#### 原生手柄事件

在根 `Window` 或 `ApplicationWindow` 声明 `gamepad-changed(device, connected, left-stick, right-stick, buttons, left-trigger, right-trigger)` 即可订阅。macOS 宿主使用系统已连接且支持 Extended Gamepad 的设备。Windows 宿主使用系统 XInput，最多跟踪四个控制器，在获焦的输入会话中采样已连接的设备。当前焦点窗口收到初始快照和后续变化。断开、失焦和窗口被遮蔽时发送 `connected == false` 的中性快照。设备 ID 在当前窗口输入会话内保持稳定，重新取得焦点后应根据新收到的快照登记来源。 [Microsoft XInput 文档](https://learn.microsoft.com/en-us/windows/win32/xinput/getting-started-with-xinput)

Linux x64 和 arm64 宿主从当前用户可读的 `/dev/input/event*` 发现标准 evdev 手柄。数字方向键和 Hat 轴共用同一组方向标志，摇杆与扳机按设备报告的范围归一化。宿主沿内核的事件帧交付状态变化。输入队列发生溢出时，会读取设备的当前状态并重新同步。失焦后关闭该会话的设备句柄。 [Linux 手柄规范](https://docs.kernel.org/input/gamepad.html)

`left-stick`、`right-stick` 是无单位的 `vector3d`，X 向右、Y 向下，范围为 −1 到 1，Z 为 0。模拟扳机范围是 0 到 1。`buttons` 是 `int` 位掩码，用 `GameInput.has(buttons, GamepadButtons.south)` 读取位置对应的按键。向混合器提交每次变化的快照，并用设备 ID 区分多个手柄。遇到断开快照时调用 `disconnect(id)`。死区和按键到游戏动作的映射由 `.xr` 游戏配置，录制文件保存映射后的 `GameInputFrame`。 [Apple Game Controller 设备说明](https://developer.apple.com/documentation/gamecontroller/discovering-game-controllers)

3D 的 Gap Runner 同样使用这套事件。左摇杆或方向键控制移动，下方的面键请求缓冲跳跃。游戏在固定物理步消费短按，断开后移除该手柄的移动输入。 [Gap Runner 示例](../examples/relay-outpost/gap-runner.xr)

#### 手柄动作映射与改键

从 `xrack/ui/replay.xr` 导入 `GamepadInputMapper`、`GamepadButtonBinding`、`GamepadButtons` 与 `GamepadMovement`。在 `default-bindings` 中声明按钮到游戏动作的映射，每个 `action` 是一个正的单比特标志，例如 `1` 表示跳跃。多个按钮可以绑定同一动作，松开其中一个时，其余按钮仍可保持该动作。

在 Window 回调中调用 `submit-gamepad(device, connected, left-stick, right-stick, buttons)`。左摇杆用于移动，右摇杆用于视角。移动可以选择 `Horizontal`、`XY`、`XZ` 或 `Disabled`。摇杆位于死区内时可以用方向键移动，通过 `dpad-movement` 控制。键盘和触屏可以继续向同一个组件调用 `submit(source)`，固定步调用 `consume()`。

`configure-buttons(bindings)` 可以在运行中整体替换映射，并返回配置是否有效。无效配置会保留原映射。换键会释放手柄原有动作，已按住的物理键需要松开后再次按下。摇杆和其他输入来源继续生效。回放保存游戏动作标志，旧录像仍能按原动作播放。

`begin-rebind(action)` 开始等待玩家按键，`cancel-rebind()` 取消。等待期间会将手柄在游戏内的动作和轴归零，键盘与触屏继续沿用各自的输入。已按住的按钮，以及新连接手柄首次报告为按住的按钮，需要松开再按。若按键已分配给其他动作，`conflicting-button` 会给出对应标志，并继续等待。成功时替换目标动作的旧绑定并调用 `button-rebound(device, button, action)`，让设置界面更新提示或保存配置。可以用 `GamepadButtons.label(button)` 显示按键名称。

小车示例中点击 **Pulse** 后可按任意可用手柄键，或点击 **Sim East press** 演示。再次点击 **Cancel binding** 会取消。成功改键后，预览热重载会保留该按键。 [Input Relay 示例](../examples/beacon-relay/input-relay.xr)

#### 保存手柄配置

`active-profile` 可读取当前生效的 `GamepadProfile`。设置界面可用 `configure-profile(profile)` 一次应用按键映射、移动平面、摇杆死区和方向键开关。修改摇杆设置会按当前采样重新计算输入，仍按住的动作继续保持。

`save-profile()` 返回带版本的 `[string]`，可以由宿主存盘，也可以作为 `GameSaveSection.tokens` 写进现有游戏存档。重新启动时调用 `load-profile(tokens)`。版本、字段或映射无效时，函数返回 `false`，当前配置继续生效。存档只包含配置，运行时的按住状态和回放游标在新会话中重新建立。

运行 `bazel run //examples/beacon-relay:play_input_relay -- --profile-file .tools/input-profile.json`。点击 **Pulse** 改键后，示例会保存配置，再次以同一路径启动会恢复。 [小车宿主实现](../examples/beacon-relay/play_input_relay.rs)

#### 本地多人手柄输入

从 `xrack/ui/replay.xr` 导入 `GamepadPlayerRouter` 和 `GamepadSnapshot`。把窗口的手柄事件封装成快照并交给 `submit-gamepad(snapshot)`。路由器通过 `player-input(player, snapshot)` 把每份输入送给持有该手柄的玩家。每位玩家可以有自己的 `GamepadInputMapper`、动作映射和存档配置。

默认有两个槽位。手柄先上报初始状态，之后新按下菜单键才能加入首个空位。加入时已按住的按钮会等到松开再生效。也可以用 `assign(device, player)` 指定空槽，用 `release(player)` 主动离开，或通过 `device-for(player)` 和 `player-for(device)` 查询归属。值为 `0` 表示暂无对应项。手柄断开或离开时，原槽位会收到一次中性断开快照，其余玩家保留原槽位。

运行 `bazel run //examples/beacon-relay:play_duo_relay` 或在 VS Code 打开示例。两台小车分别移动到各自的中继台，玩家一用南侧面键、玩家二用东侧面键发出脉冲。两座中继台都充能后即完成连接。界面也能为两位玩家分别模拟手柄。 [Duo Relay 示例](../examples/beacon-relay/duo-relay.xr)

#### 3D 物理时钟与渲染插值

- `Physics3D.advance(world, elapsed, max-steps)` 接收实际经过的秒数，按创建世界时指定的固定时长执行子步，并返回执行步数。限额为 1 到 128。超过限额的完整子步计入 `Physics3D.dropped-time(world)`，不足一步的时间累积到下一次调用。可用 `Physics3D.simulation-time(world)` 读取已提交的模拟秒数。
- `Physics3D.advance-realtime(world, max-steps)` 使用单调时钟，可由 `Timer` 驱动。第一次调用建立基准。暂停、恢复、变速、手动步进、清空世界或切到显式秒数时重新建立基准。
- `Physics3D.set-running(world, running)` 和 `Physics3D.set-time-scale(world, scale)` 控制是否消耗经过时间及消耗速率，初始为开启和 1 倍。倍率为非负有限数，0 倍冻结推进。`Physics3D.is-running(world)` 和 `Physics3D.time-scale(world)` 供绑定读取。`Physics3D.step(world)` 随时提交一次固定步进，并清空待累计的不足一步时间。
- `Physics3D.set-pose-interpolation(world, body, enabled)` 为指定刚体保留上一次位姿。`Physics3D.interpolated-position(world, body)` 和 `Physics3D.interpolated-rotation(world, body)` 用 `Physics3D.interpolation-alpha(world)` 在最新两次提交的位姿之间采样，包括最短路径的四元数插值。普通位置、碰撞查询和刚体控制使用已提交的物理位姿。手动步进及传送从准确的新位置采样。

事件报告覆盖最近一次至少执行一步的调用。一次批量调用内发生的感应区进入、离开、刚体接触和角色碰撞都会保留。推进返回 0 时可以继续显示插值，用返回步数来决定是否消费事件。 [卡顿帧、插值与单步示例](../examples/puzzle3d/physics_clock.xr)

#### 3D 刚体接管与释放

`Physics3D.set-kinematic(world, body, true)` 将动态刚体切换为运动学控制，同时清除已有速度以及一次性和持续的力与扭矩。调用 `Physics3D.set-kinematic(world, body, false)` 释放刚体，沿用上一次已提交的运动学步进的质心线速度和角速度。没有移动的步进对应零速度。释放前尚未执行的目标会丢弃。模式切换沿用原句柄、碰撞体、关节和质量属性，状态可通过 `Physics3D.is-kinematic(world, body)` 绑定读取。

`Physics3D.set-kinematic-target-with-pivot(world, body, position, rotation, pivot)` 在下一次步进绕局部枢轴转动。若目标旋转为 R，最终刚体原点为 `position + pivot - R * pivot`，因此局部枢轴的世界位置为 `position + pivot`。同一步进前多次提交时采用最后一个目标。枢轴为零时等价于 `Physics3D.set-kinematic-target`。

由凸形或其复合体组成的运动学刚体可以释放为动态刚体，也可以在接管期间设置质量。三角网格和高度图运动学刚体支持目标位姿。其释放请求与固定刚体、感应区、角色控制器的切换请求会返回 `false`。 [枢轴、接管和释放示例](../examples/puzzle3d/physics_kinematic.xr)

#### 3D 刚体质量属性

质量设置用于动态刚体和可释放的凸体运动学刚体。创建时给定的正质量按碰撞体的均匀密度分配，质量为 0 时创建固定刚体。下面的设置在回调中执行，写入成功后立即参与下一次力或冲量的计算。

| 内建函数 | 作用 |
| --- | --- |
| `Physics3D.set-mass(world, body, mass)` | 指定总质量，并按碰撞体重新计算质心和惯量。 |
| `Physics3D.set-density(world, body, density)` | 用指定密度从碰撞体的体积计算质量、质心和惯量。密度单位为质量每立方世界单位。 |
| `Physics3D.use-default-density(world, body)` | 使用世界默认密度，并跟随其后续修改。选择其他质量设置后退出跟随。 |
| `Physics3D.set-default-density(world, density)` | 修改世界默认密度，初始为 1。一次更新所有跟随的动态刚体。 |
| `Physics3D.set-mass-properties(world, body, mass, local-center, principal-inertia, principal-rotation)` | 指定局部质心、三个主惯量和主轴朝向。朝向使用场景的 yaw、pitch、roll 顺序，单位为度。 |
| `Physics3D.set-inertia-matrix(world, body, mass, local-center, column-x, column-y, column-z)` | 用三列向量指定绕局部质心的 3×3 惯量矩阵。矩阵必须对称正定。 |

质量和密度必须有限且为正。显式主惯量取有限非负值，其中零表示对应主轴具有无限惯量。无效参数或刚体句柄返回 `false`。`Physics3D.mass`、`Physics3D.default-density`、`Physics3D.center-of-mass`、`Physics3D.local-center-of-mass`、`Physics3D.principal-inertia` 与 `Physics3D.inertia-column` 可用于绑定。质心有世界坐标和刚体局部坐标两种读法，惯量矩阵列索引从 0 到 2。 [质量、偏心质心和惯量矩阵示例](../examples/puzzle3d/physics_mass.xr)

动态 `RigidBody3D` 可以绑定 `mass-mode: string`，在帧准备时更新现有刚体的质量属性。默认模式 `"mass"` 由 `mass` 和碰撞体形状计算质心与惯量。`"density"` 使用 `density: float`，默认 1。`"default-density"` 采用并跟随场景所在世界的默认密度。

`"inertia-tensor"` 使用 `mass`、`center-of-mass-position: point3d`、`center-of-mass-orientation: quaternion3d` 和 `inertia-tensor: vector3d`。`"inertia-matrix"` 使用 `mass`、`center-of-mass-position` 和惯量矩阵记录。记录的 `column-x`、`column-y` 和 `column-z` 都是 `vector3d`，表示刚体局部坐标中绕质心的三列惯量，矩阵须对称正定。省略质心、主轴朝向或惯量时，分别沿用原点、单位旋转和单位惯量。

切换模式保留刚体的位置、速度、碰撞形状、句柄和关节。有无效配置的帧保留上一次有效的质量属性。在 VS Code 选择 `RigidBodyMassModesDemo`，点击 **Next mass mode** 查看五种模式；选择 `default-density` 后点击 **Set world density**，可看到质量按碰撞体总体积更新。 [声明式质量模式示例](../examples/puzzle3d/spatial_physics.xr)

#### 3D 物理材质

`Physics3D.set-material(world, body, static-friction, dynamic-friction, restitution)` 在回调中设置固定、动态或运动学刚体的材质，应用到这个刚体的所有碰撞体。摩擦系数必须有限且大于等于 0，弹性范围为 0 到 1。无效参数、失效句柄和感应区返回 `false`。创建刚体时传入的 `friction` 同时初始化两个摩擦系数。

`Physics3D.static-friction(world, body)`、`Physics3D.dynamic-friction(world, body)` 与 `Physics3D.restitution(world, body)` 读取当前值，可直接用于绑定。修改后立即读到新值，下一步使用新材质求解接触。更换材质会唤醒接触中的刚体，并保留原有位置、速度和碰撞形状。

双方的系数按 Rapier 默认规则取平均。静止或近静止的接触使用静摩擦。当流形中任一接触的切向相对速度超过 0.03 世界单位每秒时切换到动摩擦，低于 0.01 时恢复静摩擦。速度包含接触点处的转动贡献。这个切换在更新接触时发生。两个系数相等的刚体直接使用求解器的普通材质路径。 [轻推、滑动和回弹对比](../examples/puzzle3d/physics_materials.xr)

当前 Rapier 版本在某些轴锁组合下会失去切向摩擦，例如同时锁定全部转动轴与平面接触的一个切向平移轴。示例给方块保留两个切向平移自由度。

#### 3D 物理射线查询

`Physics3D.ray-cast(world, origin, direction, max-distance, group-mask?, ignore-body?, include-sensors?)` 返回最近的 `physicshit3d`，包含 `body: int`、`distance: float`、`position: point3d`、`normal: vector3d` 和 `sensor: bool`。未命中时 `body` 为 0。`Physics3D.ray-cast-all` 参数相同，返回 `[physicshit3d]`。每个刚体保留最近的一个交点，按世界空间距离从近到远排列，距离相同时按刚体句柄递增。

查询归一化非零方向，距离使用世界单位。起点位于闭合碰撞体内部时，沿射线查找前方的出射面。位置和分组按查询时的世界读取，因此立即发生的插入、删除、位姿重置或分组修改无需先步进。运动学目标和物理速度仍在步进时推进实际位姿。查询使用物理世界中真实的基础碰撞体、复合体和导入碰撞网格。

默认查询所有 32 个分组，`group-mask` 的第 i 位可选择第 i 组。可用 `ignore-body` 跳过发出射线的角色，默认 0 表示不跳过任何刚体。`include-sensors` 默认关闭。开启后，感应区的交点也出现在距离排序中，`sensor` 为真。模型接口支持 `Model.count`、`Model.at` 和迭代。 [物理射线示例](../examples/puzzle3d/physics_ray_cast.xr)

#### 3D 物理体积查询

`Physics3D.shape-cast(world, center, rotation, shapes, direction, max-distance, group-mask?, ignore-body?, include-sensors?)` 沿世界方向平移整个体积，在扫掠中保持朝向。返回的 `physicshit3d` 包含碰撞体上的接触点和朝向探测体的法线，`distance` 是探测体移动的世界单位。起点已经重叠时距离为 0。相同参数的 `Physics3D.shape-cast-all` 每个刚体保留一个最早的接触，按距离和句柄排序。

`Physics3D.shape-overlap(world, center, rotation, shapes, group-mask?, ignore-body?, include-sensors?)` 在指定姿态检查实际形状是否相交，返回按句柄排序的 `[int]`，一个刚体最多出现一次。三种查询共享射线查询的默认分组、排除刚体和感应区规则，并可在同一个回调内观察刚发生的碰撞体修改。

`shapes` 沿用 `add-body` 的记录列表。探测体可由盒、球、胶囊、圆柱、圆锥、凸网格及其组合构成，每个部件沿用局部位姿和尺寸。世界内的地形、三角网格和平面也能作为查询目标。空探测体、非法尺寸或把平面、凹网格或高度图作为探测体时返回未命中或空列表。 [物理空间查询示例](../examples/puzzle3d/physics_ray_cast.xr)

#### 3D 物理角色控制

`Physics3D.add-character(world, center, radius, segment-height)` 创建直立胶囊角色并返回刚体句柄。胶囊总高为 `segment-height + 2 * radius`。角色沿世界 +Y 轴直立，初始采用世界重力，通过 `Physics3D.position` 读取步进后的中心位置。

- `Physics3D.set-character-movement(world, body, velocity)` 设置持续的目标速度，单位为世界单位每秒。每次 `step` 根据世界里的碰撞体求出可行位移。
- `Physics3D.set-character-options(world, body, step-height, snap-distance, max-slope, push-mass)` 设置台阶高度、贴地距离、可爬坡度和推物时使用的有效质量。坡度为 0 到 90 度之间的角度。台阶高度、贴地距离或推物质量为 0 时关闭对应功能。
- `Physics3D.set-character-shape(world, body, radius, segment-height) -> bool` 调整现有角色的胶囊尺寸，保持胶囊底部的世界 Y 坐标。半径必须为正，轴线高度可以为零。新形状与其他实体碰撞时返回 `false`，查询遵守角色和障碍双方的碰撞分组并忽略感应区。成功改形后，角色句柄、移动输入、跳跃计数和跳跃缓冲都保留。位置和空间查询立即反映新形状，接触状态随后按正常物理步进更新。
- `Physics3D.set-character-climbing(world, body, enabled) -> bool` 切换攀爬运动模式。`Physics3D.character-climbing(world, body)` 读取当前模式。攀爬时，角色按调用方设置的速度做带碰撞的扫掠，暂停重力、贴地和自动上台阶。模式切换会清除前一模式的速度、跳跃缓冲和离地宽限。角色保留配置的重力与跳跃计数，离梯后恢复正常物理运动。
- `Physics3D.set-character-gravity(world, body, gravity)` 设置角色重力。使用零向量会清除累计下落速度。`Physics3D.set-character-mid-air-control(world, body, enabled)` 决定空中是否接受新速度，默认开启。关闭后用离地时的输入继续移动。
- `Physics3D.set-character-inherit-platform-velocity(world, body, enabled)` 为程序创建的角色设置同样的离台惯性。速度取自上一物理步角色实际被带动的位移，因此也包含旋转平台在该位置产生的速度。保留水平和向上的分量，落地、瞬移、切换攀爬或关闭开关时清除。角色在空中的输入和继承的速度可以叠加。
- `Physics3D.jump-character(world, body, speed)` 在接地时沿 +Y 跳起。`Physics3D.teleport-character(world, body, center)` 直接移动到新中心并清除下落和支撑状态。
- `Physics3D.request-character-jump(world, body, speed, buffer-seconds, coyote-seconds)` 接收一次按下事件。当前接地或刚离地且仍在 `coyote-seconds` 内时立即起跳。其余情况下，如果 `buffer-seconds` 大于零，请求可保留到接地，再在下一物理子步起跳。两段窗口都使用物理模拟时间，设为零可关闭对应的辅助。返回 `true` 表示已起跳或请求已排队。新接受的请求会替换旧请求，传送会清除请求和离地宽限。
- `Physics3D.character-jump-count(world, body)` 只统计实际起跳，包含缓冲请求触发的起跳。传送后从零开始。可在计数增加时启动动画或音效。
- `Physics3D.character-grounded`、`Physics3D.character-hit-wall` 和 `Physics3D.character-hit-ceiling` 查询接地、侧面碰撞和撞顶。它们都接收 `(world, body)`。`Physics3D.character-collisions(world, body)` 将侧面、上方和地面编码为 1、2 和 4，`Physics3D.character-support(world, body)` 返回当前支撑刚体的句柄。

`Physics3D.set-character-hit-reports(world, body, enabled)` 开启角色撞击报告，默认关闭。`Physics3D.character-hits(world, body)` 返回最近一批已执行步进中角色扫掠得到的 `[physicscontact3d]`。每项包含被撞刚体句柄、世界坐标接触点和朝向角色的表面法线。推动动态刚体时，`impulse` 记录刚体接收冲量的反向量，`normal-impulse` 是沿法线的分量。静态和运动学表面的冲量为零。同一刚体可以产生多个撞击点。关闭报告或传送角色会清除快照。

运动学平台在当前步进执行目标位姿时，角色按同一次变换被带动。角色和动态刚体、感应区共用一个世界，感应区通过 `Physics3D.trigger-entered` 和 `Physics3D.trigger-exited` 报告进入与离开。在角色示例中切换 **平台惯性** 后点击 **随平台起跳**，可以对比两条腾空轨迹。 [台阶、升降平台与推箱示例](../examples/puzzle3d/physics_character.xr)

运行 `bazel run //examples/relay-outpost:play_gap_runner`，或在 VS Code 打开示例。按 **Run right**，离开起点平台后仍有短暂时间可以跳到对岸。也可按 **Drop test**，落地前按 **Jump**，观察缓冲的跳跃在接地后执行。 [Gap Runner 示例](../examples/relay-outpost/gap-runner.xr)

运行 `bazel run --config=vsix //examples/relay-outpost:play_maintenance_run`，或在 VS Code 打开 **Maintenance Run**。点场景后用 **A / D** 移动，用 **C** 下蹲或起身。可以在矮顶下尝试站起来，再走出通道继续用 **空格** 跳上平台。也可在通道里点 **Raise roof**，用同一个角色验证起身请求能否立即通过。 [Maintenance Run 示例](../examples/relay-outpost/maintenance-run.xr)

#### 3D 贴墙滑落与蹬墙跳

用 `Physics3D.set-character-wall-options(world, body, slide-speed, jump-speed, lock-seconds)` 为程序创建的胶囊设置墙面动作。角色在空中朝近竖直的碰撞面移动时可限速滑落，起跳沿接触面的水平外法线推出。滑落速度和水平推出速度使用世界单位每秒，跳跃的竖直速度仍由跳跃请求指定。普通地面起跳、离地宽限期和缓冲请求沿用原有接口。缓冲会在模拟步开始时重新检查墙面接触。

`Physics3D.character-wall-normal` 返回沿水平面的单位外法线，`character-wall-sliding` 可驱动滑落动画，`character-wall-jump-count` 累计实际的蹬墙跳次数，瞬移时归零。

在 **Wall Chamber** 里点击 **Practice route**，角色会沿两面旋转过的墙交替蹬墙，抵达上方信标。也可以用 **← / →** 移动、**↑** 起跳。 [示例](../examples/puzzle3d/wall-chamber.xr)

```sh
bazel run //examples/puzzle3d:play_wall_chamber
```

#### 3D 梯子 LadderMotion3D

从 `xrack/ui/ladder_motion.xr` 导入 `LadderMotion3D` 和 `LadderRegion3D`。将角色句柄绑定给 `character`，并绑定对应的 `world` 和当前胶囊总高 `body-height`。梯子区域的 `origin` 是底部脚点，`height` 从底部量到顶部脚点，`grab-radius` 指定可抓梯的水平半径。用 `top-exit` 的 X/Z 指定上梯后走向的平台出口，将顶部脚点布置在平台表面略上方，为离梯留出碰撞间隙。各区域使用唯一的 `id`。

每个固定步先调用 `prepare(axis: float, seconds: float) -> bool`，再步进物理世界。轴值为正时向上，负值时向下。攀爬时归零可停在梯子上，已开始的对准和离梯动作会继续完成。返回 `true` 表示梯子已为当步设置角色速度。角色靠实际位移对准梯子、攀爬和迈上平台。也可从上层出口按下行方向对准梯子并下降。`state` 区分对准、攀爬和离梯，`obstructed` 反映角色的墙面或撞顶状态。调用 `release()` 可主动松手，恢复重力。梯子区域或角色句柄被替换时，当前攀爬会释放。

运行 `bazel run --config=vsix //examples/relay-outpost:play_relay_ladder`，或在 VS Code 打开 **Relay Ladder**。用 **A / D** 靠近梯子、**W / S** 上下攀爬。遇到顶部门板后点击 **Open gate**，继续攀爬并走到上层信标。用 **空格** 或 **Drop** 可以在梯子中段松手。 [Relay Ladder 示例](../examples/relay-outpost/relay-ladder.xr)

打开门板后点击 **Route up** 或 **Route down**，同一个物理角色会自动走到梯口、攀爬并从实际落脚点继续走。上行途中关门，角色会在门板下方停住，开门后继续同一次跨越。用 **Stop route** 可以停止当前路线并松开梯子。

#### 3D 动态刚体控制

下列操作在回调中调用，输入的力、冲量、速度和施力点使用世界坐标。有效的动态刚体返回 `true`。句柄失效、刚体类型不适用或输入超出范围时返回 `false`。

| 内建函数 | 作用 |
| --- | --- |
| `Physics3D.apply-force(world, body, force)`、`Physics3D.apply-force-at(world, body, force, point)` | 为下一次步进累加质心力或偏心力。偏心施力也会产生扭矩。 |
| `Physics3D.apply-torque(world, body, torque)` | 为下一次步进累加扭矩。 |
| `Physics3D.set-continuous-load(world, body, force, torque)`、`Physics3D.clear-forces(world, body)` | 替换持续载荷，或同时清除待执行和持续载荷。逐步载荷叠加到持续载荷上。 |
| `Physics3D.apply-impulse-at(world, body, impulse, point)`、`Physics3D.apply-torque-impulse(world, body, impulse)` | 立即改变动量或角动量。 |
| `Physics3D.set-linear-velocity(world, body, velocity)`、`Physics3D.set-angular-velocity(world, body, velocity)` | 设置世界线速度或角速度，角速度为绕 X、Y、Z 的弧度每秒。用 `Physics3D.angular-velocity(world, body)` 读取。 |
| `Physics3D.set-gravity-scale(world, body, scale)`、`Physics3D.set-damping(world, body, linear, angular)` | 重力倍率 1 表示使用世界重力，0 表示关闭，负值反转方向。线性和角阻尼均为非负数。 |
| `Physics3D.set-axis-locks(world, body, linear-mask, angular-mask)` | 用 1、2、4 对应世界 X、Y、Z 轴，可分别组合平移和旋转掩码。锁定的轴保留零速度。 |
| `Physics3D.reset-body(world, body, center, rotation)` | 直接重置位姿、速度和载荷。角度向量沿用场景的 yaw、pitch、roll，单位为度。 |
| `Physics3D.is-sleeping(world, body)` | 查询动态刚体当前是否休眠。待执行载荷在下一次步进唤醒刚体。 |

[逐步施力与偏心冲量示例](../examples/puzzle3d/body_dynamics.xr) 同时显示线速度和角速度。

#### 2D 与 3D 物理抓取

从 `xrack/ui/physics_grab.xr` 导入 `PhysicsGrab2D`、`PhysicsGrab3D` 和 `PhysicsGrabResult`。用 `GameInteraction` 或物理射线查询选中对象后，在选中的世界坐标调用 `grab(body, point)`。抓取点保存为刚体局部坐标，随物体旋转。成功时返回一个正数票据，失败时返回 0。固定体和运动学刚体无法抓取，应用可以继续用各自的位姿接口控制它们。

3D 直接绑定 `world: physicsworld3d`。2D 将 `world` 绑定到 `PhysicsWorld2D.physics-world`，交互位置和 `max-reach` 用逻辑像素，两者内部按每 100px 一个世界单位换算。`body`、`ticket`、`active` 和 `grip-point` 可用于显示当前对象、抓取光标和连线。

| 接口 | 用法 |
| --- | --- |
| `advance(ticket, target, seconds) -> PhysicsGrabResult` | 在每次物理步进前调用。朝目标施加限幅冲量，刚体继续参与接触求解。同一物理步内第二次成功驱动请求返回 `AlreadyDriven`，只施加一次冲量。 |
| `release(ticket) -> bool` | 松开抓取并保留刚体当前线速度和角速度，旧票据无法释放后续抓取。 |
| `frequency`、`damping-ratio`、`max-force` | 分别控制弹簧频率、阻尼比例和最大拉力，默认 3 Hz、1 和 80 世界力单位。两种维度使用相同的物理参数。 |
| `max-reach` | 抓取点与目标超过此距离时自动松开并返回 `OutOfReach`。默认 300px 或 3 世界单位。删除刚体或替换物理世界后推进会返回 `Lost`，并释放旧抓取。 |

**Cargo Grip** 用两个独立的物理世界显示同一操作。依次点击 **Set up**、**Grip cargo** 和 **Pull to dock**，两个箱子都会被中间的挡板拦住。用 **Via bypass**、**Cross yard** 再 **Pull to dock** 可以绕过去。抓取期间也可点击 2D 地图设定目标。运行 `bazel run --config=vsix //examples/beacon-relay:play_cargo_grip`，或在 VS Code 打开示例预览。 [组件源码](../crates/xrack/ui/physics_grab.xr) · [双视口示例](../examples/beacon-relay/cargo-grip.xr)

#### 3D 刚体接触报告

在回调中用 `Physics3D.set-contact-reports(world, body, send, receive)` 配置刚体。两个方向默认关闭。一方发送而另一方接收时，接收方会得到该次求解的接触点。感应区继续使用进入和离开报告。

`Physics3D.contacts(world, body)` 返回最近一次 `step` 收到的接触点列表 `[physicscontact3d]`，可在执行步进后直接遍历或用 `Model.count`、`Model.at` 读取。每个 `physicscontact3d` 包含对方句柄 `body`、接触点的世界坐标 `position`、朝向接收刚体的世界空间法线 `normal`、法向冲量大小 `normal-impulse`，以及法向乘以该大小得到的向量 `impulse`。

每次实际推进模拟的调用都会替换报告快照。持续受力的接触也会报告，批内的子步都可以产生报告。可以在回调里保存影响最大的接触，供动画、音效或游戏规则使用。删除刚体或清空世界也会清除相关报告。 [接触点与冲量示例](../examples/puzzle3d/body_contacts.xr)

`RigidBody3D` 和 `CharacterController3D` 可分别绑定 `send-contact-reports` 和 `receive-contact-reports`，两项默认关闭。接收方声明 `body-contact(body, contacts)` 后，每个固定子步按对方刚体分组投递。`body` 是对方句柄，`contacts` 是含位置、法线和冲量的 `[physicscontact3d]`。`Physics3D.contacts` 仍可读取整个步进批次的快照。回调在场景接受该物理步进后投递，回调内可继续更新界面或模拟状态。 [声明式报告示例](../examples/puzzle3d/spatial_physics.xr)

#### 2D 和 3D 撞击事件 GameImpactEvents

从 `xrack/ui/impact_events.xr` 导入 `GameImpactEvents`。绑定接收刚体的 `receiver`、物理世界的 `step-count` 和该刚体的 `contacts`。2D 用 `PhysicsWorld2D.contact-points(body)`，3D 用 `Physics3D.contacts(world, body)`。物理步进后调用 `deliver() -> int`。对同一接收刚体，同一个步号只处理一次。切换接收刚体会重置跟踪，也可以显式调用 `reset()`。

每份报告按对方刚体分组，每组取法向冲量最大的接触点，达到 `threshold` 后触发一次 `impacted(event: ImpactEvent)`。事件包含接收者、步号和原始接触点，可用于结算伤害、播放音效或生成粒子。用纯回调 `accepts(contact) -> bool` 过滤参与结算的接触点。

同一对方刚体经过连续 `quiet-samples` 份报告，且每份中都缺席或冲量不超过 `release-threshold` 后，才会重新触发事件。默认阈值分别为 0.5 和 0.1，需要两份安静报告。 `impacts` 保留最近一次接受的报告所产生的事件。逐固定步投递可以区分反弹；一次投递多子步报告时，同一刚体共享一次峰值判定。

**Impact Yard** 在 2D 与 3D 同时落下两个刚体。低处落地保持生命值，高处落地各应用一次伤害，随后持续接触保持安静。运行 `bazel run //examples/relay-outpost:play_impact_yard`，或在 VS Code 打开示例预览。 [组件源码](../crates/xrack/ui/impact_events.xr) · [Impact Yard 示例](../examples/relay-outpost/impact-yard.xr)

#### 3D 实体接触事件

`Physics3D.set-contact-events(world, body, enabled)` 在回调中订阅一个实体刚体的接触变化，默认关闭。接触事件独立于冲量报告。每个刚体句柄在一次接触中只计一次，复合碰撞体的多个碰撞点不会重复计数。事件沿用物理世界的碰撞分组、关节接触规则和运动学接触开关。感应区使用 `trigger-entered` 和 `trigger-exited`。

- `Physics3D.contact-bodies(world, body)` 返回最近一个已执行子步结束时仍在接触的刚体。
- `Physics3D.contact-entered(world, body)` 和 `Physics3D.contact-exited(world, body)` 返回最近一批实际步进中的接触与分离。每个子步按句柄记录变化，同一刚体在不同子步重新接触时可以再次出现。推进 0 步会保留上一批报告。
- 删除接触中的对方会立即更新当前列表，并在下一次实际步进报告一次分离。关闭订阅或清空世界会清除相应状态。

接触变化在固定子步结束时采样。同一个子步内完成的短时撞击可用冲量报告观察。 [反弹与批量步进示例](../examples/puzzle3d/body_contacts.xr)

##### 声明式感应区与接触回调

在 `SceneView3D` 下放置 `Trigger3D`。它通过 `position`、`orientation` 和子 `CollisionShape3D` 定义非阻挡感应区。两个回调都接收对方刚体的 `int` 句柄。

```xr
gate := Trigger3D {
    position: Point3D.new(0, 1, 0);
    CollisionShape3D { size: Vector3D.new(0.4, 2, 1); }
    trigger-entered(body) => { root.last-body = body; }
    trigger-exited(body) => { root.last-body = 0; }
}
```

`RigidBody3D` 和 `CharacterController3D` 可用 `contact-entered(body)`、`contact-exited(body)` 观察实体接触。声明任一回调即启用该刚体的接触跟踪。对同一刚体手动开启或关闭 `Physics3D.set-contact-events` 时，声明式回调继续生效。既有的 `body-kind: "trigger"` 刚体也支持两个感应区回调。

被感应的刚体或角色可绑定 `receive-trigger-reports` 并声明 `entered-trigger-body(trigger)`、`exited-trigger-body(trigger)`，参数为感应区句柄。`send-trigger-reports` 控制该物体是否进入感应区的报告和计数。默认发送开启、接收关闭。两个方向都在第一次重叠时取样，设置变化从下一次进入起生效。复合形状的首个重叠报告进入，最后一个重叠结束才报告离开。移除感应区会清除重叠记录。试用 VS Code 中的 `PhysicsReportsDemo`，点击 **Step** 进入感应区，再用 **Advance** 观察离开、落地和接触点投递。 [声明式报告示例](../examples/puzzle3d/spatial_physics.xr)

回调在宿主提交场景后派发。连续步进、一次步进中的多个子步，以及在两帧之间进入又离开的情况都会保留顺序。复合形状按对方刚体去重，同一实体跨越同一感应区的形状接缝时，重叠持续有效。加载器的每次挂载分别接收回调。卸载会丢弃该实例尚未派发的事件，存活实例继续收到自己的事件。回调改变挂载状态时，宿主先提交新场景，再继续派发。查询接口仍可读取最近一次步进批次。 [双感应区和接触事件示例](../examples/puzzle3d/physics_transitions.xr)

#### 3D 复合碰撞形状

`Physics3D.add-body(world, center, rotation, shapes, mass, friction, restitution)` 在指定的世界位姿创建刚体。质量 0 表示固定，正数表示动态刚体的总质量。`Physics3D.add-kinematic-body(world, center, rotation, shapes, friction, restitution)` 创建用 `Physics3D.set-kinematic-target` 驱动的刚体。`Physics3D.add-trigger(world, center, rotation, shapes)` 创建可穿过的固定感应区。三种接口都返回一个句柄。

`shapes` 是记录列表，必填 `shape: string`，可选 `position: point3d`、`size: vector3d`、`yaw: float`、`pitch: float` 和 `roll: float`。位置和角度以刚体局部坐标表示，默认都是零。角度单位为度，尺寸默认是 `(1, 1, 1)`，并表示完整外包尺寸。

| `shape` | 尺寸约定 |
| --- | --- |
| `"box"` | 三个方向的完整边长。 |
| `"sphere"` | 三个方向的直径相同。 |
| `"cylinder"`、`"cone"` | Y 为高度，X 和 Z 为相同的直径。圆锥的局部原点在底面中心。 |
| `"capsule"` | Y 为包含两端半球的总高，X 和 Z 为相同的直径，总高至少等于直径。 |
| `"plane"` | 无限平面，局部 +Y 指向外侧，尺寸不参与计算。通过 `add-body` 以质量 0 单独创建。 |

创建时读取形状列表，并在物理世界中保留合成结果。两个立柱之间的空隙仍然可以通过。感应区的部件共用重叠状态，物体同时碰到多个部件时只报告一次进入。空列表、无效尺寸或不支持的形状组合返回 0。 [复合门框示例](../examples/puzzle3d/compound_bodies.xr)

#### 3D 资源碰撞形状

碰撞形状记录可声明 `mesh: string`，通过 `@mesh-url(...)` 引用场景资源。这三类形状的 `size` 是资源的 X、Y、Z 缩放，默认 `(1, 1, 1)`。

| `shape` | 资源与适用刚体 |
| --- | --- |
| `"convex-mesh"` | 使用资源顶点的凸包。可用于固定、动态、运动学刚体和感应区，也能和其他凸形状组合。 |
| `"mesh"` | 保留资源的三角表面和间隙，用于固定或运动学刚体。可以和同一刚体的其他形状配合。 |
| `"heightfield"` | 把灰度 PNG 的高度样本交给原生高度场，X、Z 缩放控制覆盖范围，Y 缩放控制高度，用于固定或运动学刚体。 |

glTF 碰撞体读取静止姿态的主几何，包含资源内部的节点变换和镜像。渲染动画照常播放，碰撞几何在创建时固定。同一资源、缩放和形状类型近期创建过时，会复用准备好的几何。混合网格刚体的不同部件共用一个句柄和感应状态。 [模型与地形碰撞示例](../examples/puzzle3d/mesh_colliders.xr)

#### 3D 刚体关节

关节用两个刚体句柄连接同一世界里的物体，至少一端需要是动态刚体。锚点和轴在创建时用世界坐标指定，之后随各自刚体移动。相连的两端默认不产生接触，仍能与其他允许碰撞的物体交互。创建成功返回关节句柄，失败返回 0。

| 内建函数 | 约束 |
| --- | --- |
| `Physics3D.add-fixed-joint(world, first, second, anchor)` | 保持两个刚体创建时的相对位姿。 |
| `Physics3D.add-spherical-joint(world, first, second, anchor)` | 保持锚点重合，允许绕锚点自由转动。 |
| `Physics3D.add-revolute-joint(world, first, second, anchor, axis, min, max)` | 只允许绕给定轴旋转，初始角度为 0，限位范围为 −180 到 180 度。 |
| `Physics3D.add-prismatic-joint(world, first, second, anchor, axis, min, max)` | 只允许沿给定轴滑动，限位使用相对于初始位置的世界单位。 |
| `Physics3D.add-distance-joint(world, first, second, first-anchor, second-anchor, min, max)` | 约束两个锚点之间的距离。下限须非负，上限须为正数。 |

在回调里调用 `Physics3D.set-joint-limits(world, joint, min, max)` 可以更新旋转、滑动或距离关节的限位。两种轴向关节还可以用 `Physics3D.set-joint-motor(world, joint, velocity, max-force)` 驱动，速度单位分别为度每秒和世界单位每秒，最大力或扭矩为 0 时关闭马达。更新在下一次步进生效。

`Physics3D.set-joint-position-motor(world, joint, target, stiffness, damping, max-force) -> bool` 对旋转关节使用相对角度，对滑动关节使用有符号的世界单位位移。设置马达时，目标会裁剪到当前限位。刚度须为正，阻尼须非负。最大力或扭矩为零时关闭马达，此时可将刚度设为零。马达会在物理步进中持续施力，关节遇到实体障碍仍会受碰撞约束。Python 的 `PhysicsWorld3D.set_joint_position_motor` 使用相同参数。

`Physics3D.joint-position(world, joint)` 可绑定界面，读取旋转角度、滑动行程或锚点距离。其他类型或失效句柄返回 0。用 `Physics3D.remove-joint(world, joint)` 单独解除约束。删除任一端刚体或清空世界也会清理相应关节。 [刚体关节示例](../examples/puzzle3d/physics_joints.xr)

**Servo Lock** 用一个指令驱动 2D 滑门和 3D 铰链门。点 **Insert stop** 再开门，滑门会被实体挡块卡住，铰链门会先到达目标角度。移开挡块后，滑门继续完成剩余行程。运行 `bazel run //examples/relay-outpost:play_servo_lock`，或在 VS Code 打开示例预览。 [Servo Lock 示例](../examples/relay-outpost/servo-lock.xr)

##### 过载断开

`Physics3D.set-joint-break-impulse(world, joint, linear-limit, angular-limit) -> bool` 为关节登记两个非负阈值。0 关闭对应的检测。固定步结束时，约束、限位和马达在同一轴上的冲量绝对值相加，再分别计算线性与角向三个轴的模长。任一启用的阈值被超过时解除关节，刚体可继续运动和碰撞。

在步进后用 `Physics3D.broken-joints(world)` 读取这一批断开的关节句柄，或用 `joint-broken(world, joint)` 查询指定关节。 `joint-linear-impulse(world, joint)` 和 `joint-angular-impulse(world, joint)` 可读当前写回值，也可读取这一批报告中的断开载荷。线性和角向读数分别使用求解器的线性冲量与角冲量单位。下一批实际推进的步进会清除上一批报告。显式移除关节或刚体属于正常卸载。

Rapier 在整个固定步末尾写回最后求解阶段的值。持续施力、持续扭矩和马达负载可用这组值调节阈值。瞬时冲击可能在更早的内部求解阶段已被抵消。由场景声明创建的关节会保持断开，重新添加声明、更改关节配置或替换连接的刚体可以创建新关节。Python 的 `PhysicsWorld3D` 提供对应的设定与查询方法。

在 **Overload Bay** 点击 **Load** 施加低于阈值的载荷，再点 **Overload** 和 **Step**。2D 与 3D 面板会脱开并落下。点 **Sync 3D** 后，原关节声明仍保持断开。运行 `bazel run //examples/relay-outpost:play_overload_bay`，或在 VS Code 中打开示例。 [Overload Bay 示例](../examples/relay-outpost/overload-bay.xr)

#### 3D 粒子

精灵、拖尾和模型粒子沿用各自视口的剖切面。声明式发射器和附着到节点的记录发射器可随所属分支局部裁切，独立记录发射器沿用场景级切面。剖切作用于渲染中的粒子表面，发射时钟和轨迹继续推进。主视口、具名捕获、实时反射以及模型粒子的实时阴影共用该次绘制的平面。 [粒子剖切示例](../examples/puzzle3d/particle_sections.xr)


##### 声明式粒子组件

在 `SceneView3D` 或其他空间节点下放置 `ParticleSystem3D`，可把效果封装成一个组件重复使用。每个系统有独立的 `time: float`（单位秒，默认 0）、`seed: int` 和 `enabled: bool`。通过绑定、动画或帧回调推进 `time`，也可以固定、倒放或跳转到任意时刻。

```xr
sparks := ParticleSystem3D {
    position: Point3D.new(1, 0, 0);
    time <- root.elapsed;

    source := ParticleEmitter3D {
        rate: 16;
        size: 0.18;
        lifetime: 1.4;
        color: #f6a855;
        velocity: Vector3D.new(0, 0.85, 0);
    }
    trail := ParticleEmitter3D {
        follow-emitter: "source";
        rate: 4;
        lifetime: 0.6;
    }
    ParticleAffector3D {
        affector-kind: "gravity";
        strength: 0.5;
        direction: Vector3D.new(0, 1, 0);
    }
}
```

发射器和影响器使用自身的局部变换，继承所在系统的变换。可以用发射器的元素 ID 或显式 `emitter-id` 在同一系统内建立跟随关系。影响器也只作用于其所属系统。系统的 `particle-emitters` 和 `particle-affectors` 接受下文的记录格式，可与直接声明的成员组合。带显式 `parent` 的记录按子场景内部的名字解析挂点。

以 `SceneView3D` 为根的组件经 `Loader3D` 装载时，其粒子系统跟随挂载变换和组件生命周期。系统和视口使用同一套粒子预算、捕获、反射和模型粒子阴影。视口记录式发射器继续使用 `particle-time`。 [粒子系统与 Loader3D 示例](../examples/puzzle3d/particle_systems.xr)

##### 视口粒子记录


`particle-emitters` 接受使用自定义记录名的发射器列表。`particle-time` 是秒为单位的播放位置，默认 0，可以绑定 `Timer`、滑块或业务状态。发射器参数、种子和时间一致时会得到同一帧粒子，可以暂停、倒回和直接跳到目标时间。重设某个发射器的 `start-time` 会重启它的时间线。

`particle-budget: int` 控制每个 `SceneView3D` 主视口、具名捕获或反射探针一次准备最多使用多少粒子候选。默认 8192，取值限制到 0–8192。设置为 0 会跳过粒子候选准备、GPU 计算和绘制。超出预算时，按发射器声明顺序分配额度，同一发射器保留较新的出生记录。精灵、拖尾和模型粒子共享一个额度。

发射器记录可选的 `max-particles: int` 将该发射器的候选数限制在 0–4096，默认 4096。先应用发射器上限，再由视口剩余预算约束。连续发射、定时爆发和跟随发射都保留最近的候选。设为 0 时该发射器停止绘制，但其他发射器仍可沿其出生时间线跟随发射。修改上限后按当前时间重新取样，回拨到相同时间和上限可以重现画面。

通过 `view.render-stats()` 或 VS Code 的 **3D Stats** 查看主视口当前帧的 `particle-budget`、`particle-candidates`、`particle-submitted` 和 `particle-prepare-micros`。候选达到预算上限时，可据此调整预算或发射量。提交量包含精灵、拖尾和模型粒子的实例数，GPU 仍会处理各自的寿命和可见性。准备耗时包括 CPU 的出生区间采样和批次准备，只有启用统计时才计时。复用渲染结果时，本帧候选量、提交量和准备耗时都为 0。VS Code 还会按发射器显示上限和本帧实际分配的候选数。使用 `emitter-id` 可以为条目标注名称。运行 `bazel run //examples/puzzle3d:play_particle_affectors -- --budget` 调整额度、推进时间或只采样当前帧。 [粒子预算示例](../examples/puzzle3d/particle_affectors.xr)

| 记录字段 | 类型和含义 |
| --- | --- |
| `position`, `color`, `size`, `lifetime` | 必填。世界坐标 `point3d`、含透明度的 `color`、世界单位直径和秒为单位的寿命。后两项为 `float`。 |
| `rate`, `start-time` | 连续发射的每秒速率和起始秒数，均为 `float`，默认 0。连续发射的首个粒子在起始后一个发射间隔出现。 |
| `bursts` | 同一发射器中的定时爆发列表，默认为空。连续发射和多个爆发可以同时运行。 |
| `velocity`, `velocity-spread`, `gravity` | 三个 `vector3d`，默认为零向量。分量为世界坐标方向的初速度、随机速度幅度和加速度。 |
| `end-size`, `fade-in`, `fade-out` | 三个 `float`，分别为末尾直径、淡入秒数、淡出秒数，默认是初始直径、0 和 0.25。 |
| `intensity`, `seed`, `layers`, `enabled` | 发光倍数 `float` 默认 1，限制在 0 到 64。随机种子和层掩码为 `int`，默认 0 和 1。启用状态为 `bool`，默认启用。 |

用 `fade-in-effect` 和 `fade-out-effect` 分别选择 `"opacity"`、`"scale"` 或 `"none"`。默认 `"opacity"` 在指定的秒数内改变透明度。`"scale"` 改变精灵直径、模型尺寸或拖尾宽度。`"none"` 保持尺寸和透明度，直到粒子寿命结束。淡入和淡出的效果可以组合，拖尾按轨迹上各点的年龄应用效果。全不透明的模型在尺寸淡入或淡出期间仍可绘制不透明颜色和阴影。

`color-variation` 接收 RGBA 记录，可声明任意组合的 `red: float`、`green: float`、`blue: float` 和 `alpha: float`，范围是 0–1，缺省为 0。出生时各通道按相应幅度把原值和一个 0–1 的随机值混合。RGB 在作者指定的 sRGB 空间取样，再转换为线性颜色进行绘制。默认每个通道分别取样。设置 `unified-color-variation: true` 时，四个通道共用一个随机值。随机值随出生 ID 和种子一起确定，回拨时可重现。含 Alpha 随机量的模型会使用透明合成。 [淡入淡出与颜色示例](../examples/puzzle3d/particle_affectors.xr)

每颗粒子可在出生时固定自己的寿命和尺寸。 `lifetime-variation: float` 以秒为单位，在标称寿命两侧取样。 `size-variation: float` 在初始尺寸两侧取样。声明 `end-size-variation: float` 可单独指定末尾尺寸的变动幅度。省略这一字段时，末尾尺寸沿用初始尺寸的随机偏移。初末尺寸相同且共用偏移时，每颗粒子的尺寸在自身寿命内保持恒定。三个字段默认不增加变化量。寿命限制在 1 微秒至 1 亿秒，尺寸限制在 0 至 1 亿世界单位。

随机值来自出生 ID 和发射器种子。连续发射、瞬时爆发和持续爆发都可使用这些字段。GPU 按每颗粒子的实际寿命计算淡出、缺省序列帧周期和拖尾冻结时间。CPU 取最大可能寿命计算候选区间。开启寿命扰动后，已过期但仍处于候选区间的粒子会占用候选预算，GPU 会跳过它们的可见绘制。

发射器可选字段 `reversed: bool` 默认为 `false`。开启后，每颗粒子从自身寿命曲线的末端开始，沿速度、重力、旋转、尺寸、透明度、颜色表、精灵序列和影响器的曲线倒放。有寿命扰动时使用该粒子抽到的实际寿命。出生时间、死亡时间和按出生时间的排序仍沿着全局时钟，连续发射和爆发可以正常混用。拖尾保留已经走过的路径，跟随发射在实际发生的时刻采样源粒子，包括倒放后回到起始位置的死亡事件。运行 `bazel run //examples/puzzle3d:play_sprite_particles -- --reverse-life`，可在精灵、定时拖尾、定长拖尾和模型之间切换。 [寿命倒放示例](../examples/puzzle3d/sprite_particles.xr)

每条 `bursts` 记录必填 `time: float` 和 `count: int`。时间以相对 `start-time` 的秒数计。省略 `duration: float` 或设为 0 时，全部粒子在 `time` 一起发射。持续时间为正且至少发射两颗粒子时，第一颗在 `time` 出生，最后一颗在 `time + duration` 出生，中间按等间隔分布。单颗粒子在 `time` 出生。可选 `count-variation: int` 默认 0，按发射器种子为每条记录计算确定性的数量偏移。`enabled: bool` 默认启用。每个发射器最多可声明 128 条记录。起始即发射可以写成 `bursts: [Burst { time: 0, count: 24 }]`。 [定时爆发示例](../examples/puzzle3d/animation_blend.xr)

爆发记录可通过 `position: point3d` 指定固定的世界坐标，并可用 `orientation: quaternion3d` 设置出生朝向，默认单位旋转。这条记录在自身姿态下解释发射形状、速度、重力和目标点，同一次持续爆发的所有粒子使用同一姿态。其余连续发射和未指定位置的爆发继续沿用各自的挂点或出生轨道。挂点移动或消失后，已记录的位置仍然固定在世界坐标中。

交互中可在回调读取 `view.hit(point)` 的世界命中位置，再用 `Model.append` 把时间、数量、持续时间和位置写入绑定给发射器的模型。每条事件默认以模型中的稳定行标识取样。移动事件或移除其他事件时，保留事件的粒子轨迹可重复。也可以声明 `seed: int` 明确指定事件种子，便于以相同数据重建发射。运行 `bazel run //examples/puzzle3d:play_particle_trails -- --impacts`，可点击墙面添加爆发并拖动时间轴回放。示例也通过 `burst-at(point)` 回调接受视口内的逻辑像素坐标。 [点击发射示例](../examples/puzzle3d/particle_trails.xr)

发射器可以添加 `parent: string` 指定视口模型中的具名可见行，再用 `parent-node: string` 选择资产中的 glTF 挂点。选择器支持唯一名称、完整路径和 `"#索引"`。空选择器使用父行自身。挂点消失、被隐藏或重名时，对应发射器暂停绘制。同一视口内的行内发射器记录支持父行和 glTF 挂点补全。父行名称可跳到场景记录声明。

绑定后，出生点、发射形状、目标、速度和重力使用挂点的局部空间。GPU 按当前挂点位姿将整条轨迹变换到世界空间，再应用世界空间的影响器。已有粒子和拖尾一同跟随挂点，可以确定性地回拨时间。粒子尺寸和模型自身的旋转仍由发射器独立设置。挂点随 glTF 动画混合、层叠和物理位姿更新，主视口、捕获和模型粒子阴影复用同一份场景姿态。 [动画挂点粒子示例](../examples/puzzle3d/animation_blend.xr)

发射器还可声明 `emission-track: [EmissionKey]`，以每颗粒子的出生时间读取世界位姿。关键帧必填 `time: float` 和 `position: point3d`，可以加 `orientation: quaternion3d`，省略时使用单位旋转。时间以相对 `start-time` 的秒数计，非负且严格递增。位置线性插值，朝向沿最短四元数弧插值，超出范围时使用端点。

连续粒子和爆发粒子都按各自的发射时刻采样。关键帧旋转应用到局部发射偏移、速度和重力，已经发出的粒子沿世界空间轨迹继续运动。直接跳到某个时间或回拨可以重建同一帧。非空轨道提供完整的出生位姿，空列表沿用发射器原有的位置和挂点。每个轨道最多含 4096 个关键帧。无效轨道会停用对应发射器。

设置发射器的 `emission-loop: true` 可让手写轨道或 glTF 烘焙轨道循环。周期为最后一个关键帧的相对时间，周期整点从首个姿态重新采样。播放跨过周期整点时，发射时钟和已有粒子的年龄继续推进，已发射粒子沿各自的轨迹运动。切换循环开关会按新规则重建当前帧。零时长轨道保持静止。每条爆发在发射器的时间线上执行一次。循环开关和时间回拨都复用原有 GPU 关键帧。

关键帧在 GPU 上传后可跨帧和同轨道的发射器复用，仅推进时间时不会再上传。精灵、拖尾和模型粒子都使用该轨道。运行 `bazel run //examples/puzzle3d:play_particle_trails -- --birth-track` 可拖动时间轴，观察移动的白色发射器在不同位置留下粒子。 [出生轨道示例](../examples/puzzle3d/particle_trails.xr)

出生轨道也可从 glTF 动画生成。为 `emission-animation` 声明一个记录，填写 `mesh: string`（例如 `@mesh-url("models/animated-panel.glb")`）或 `mesh-asset: meshasset3d`，再用 `clip: string` 选择片段，`node: string` 选择节点。两者接受唯一名称或 `"#索引"`，节点还接受完整路径。运行时优先使用已加载的 `mesh-asset`。非空的手写 `emission-track` 优先于动画来源。

记录可选 `position: point3d`、`orientation: quaternion3d` 和 `scale: vector3d`，分别指定模型在世界中的平移、旋转和缩放。祖先缩放计入挂点位置，出生朝向来自层级旋转。动画从片段 0 秒开始，相对于发射器的 `start-time` 播放，默认在片段结束后使用末帧。`sample-rate: float` 控制采样密度，默认每秒 60 次，范围 1–240。烘焙保留祖先链上的原始关键时刻和阶跃瞬间，其他位置在采样点之间插值。接近 4096 帧预算时优先保留原始关键点。无效资产、片段或节点会停用该发射器。

渲染帧复用准备好的轨道。VS Code 可在行内 `emission-animation` 记录里补全 glTF 片段和节点。运行 `bazel run //examples/puzzle3d:play_animation_blend -- --birth-animation` 可切换平移、阶跃与转向片段，拖动时间轴查看出生位置。 [glTF 动画发射示例](../examples/puzzle3d/animation_blend.xr)

粒子使用面向相机的精灵，在 GPU 上按时间和种子算出位置、大小和淡出。CPU 每帧提交发射器参数和当前存活的发射批次。使用相同材质和资源的批次可合并到一次 GPU 绘制。每个视口最多处理 16 个发射器、8192 个粒子候选槽，单个发射器最多 4096 个并优先保留较新的出生记录。

精灵接受不透明几何的深度遮挡，并参与 HDR、泛光和 MSAA。开启 `order-independent-transparency` 时，精灵与半透明网格一起参与加权合成。普通模式下先绘制透明网格，再按发射器顺序混合精灵。精灵和拖尾可参与反射探针，拾取与碰撞使用场景模型。 [粒子示例](../examples/puzzle3d/particles.xr)

常规透明混合可通过 `particle-sort-mode: string` 设定画序。`"none"` 沿用默认绘制顺序。`"newest"` 和 `"oldest"` 分别先画较新和较早出生的粒子。`"distance"` 按相机深度从远到近绘制，深度取施加影响器后的粒子中心或拖尾头部。同一材质和采样资源的粒子会一起排序，同键沿用原有顺序。材质或资源不同的批次采用各自的画序。距离键可加 `depth-bias: float`，正值在同批次中较早绘制。偏移只参与排序，深度测试和阴影使用实际位置。

透明模型粒子可以用视口的 `oit-method: "sorted"` 进入常规混合路径。排序在 GPU 上按组排列索引，再合并成绘制顺序。出生 ID 及随机外观保持稳定。加权透明与逐像素链表合成使用各自的顺序规则，设备资源不足时沿用原有画序。运行 `bazel run //examples/puzzle3d:play_particle_affectors -- --sorting`，可比较不同画序、深度偏移和镜头方向。 [透明粒子排序示例](../examples/puzzle3d/particle_affectors.xr)

`depth-fade-distance: float` 让精灵和拖尾靠近不透明表面时逐渐变淡。默认 0，使用常规深度测试。正值表示沿相机深度轴开始淡化的距离，单位为世界单位。距离小于该值时，粒子透明度从完全可见平滑过渡到相交处的零值。表面背后的粒子仍被遮挡，空白像素保持原透明度。可以与贴图、粒子排序和透明混合模式组合。

只在可见粒子和场景深度都存在时准备 GPU 深度快照，同一视口的发射器与其他需要该快照的效果共用它。带粒子的视口采用离屏合成。MSAA 下淡化使用像素内最近的场景深度，遮挡仍使用各个采样点的深度。运行 `bazel run //examples/puzzle3d:play_sprite_particles -- --soft`，拖动「表面距离」和「淡化范围」观察相交边缘。 [粒子相交淡化示例](../examples/puzzle3d/sprite_particles.xr)

发射器可以用 `sprite: image` 绑定 `@image-url("sprites.png")`。PNG 从左到右排列等宽的帧，单帧图片也可以直接用。精灵的高度由 `size` 控制，宽度按单帧比例计算，`color` 和 `intensity` 再乘上贴图颜色。无可用贴图时使用软圆精灵。

| 序列字段 | 类型和含义 |
| --- | --- |
| `sprite-frames` | `int`，默认 1，范围 1–256，应整除图片宽度。 |
| `sprite-frame` | `int`，起始帧从 0 编号。未声明时正放从首帧开始，倒放从末帧开始。 |
| `sprite-duration`, `sprite-duration-variation` | `float`，单位为秒，控制完整播放周期及每颗粒子的随机时长偏移。周期默认等于寿命，一个往返计作一周期。 |
| `sprite-playback` | `string`，可选 `"loop"`、`"reverse"`、`"ping-pong"`、`"ping-pong-reverse"`、`"once"`、`"single-frame"`，默认循环。 |
| `sprite-interpolate`, `sprite-random-start` | `bool`，默认开启相邻帧插值，默认关闭按粒子种子随机起帧。 |

上传时把贴图转换为线性预乘颜色，帧采样限制在单元格内。时间推进和换帧复用 GPU 上的贴图。加权透明下，同一贴图的发射器可以跨行合为一次实例化 draw。普通混合只合并相邻且共用贴图的发射器。Bazel 应用将 PNG 加入 `xr_ui_library(assets = [...])`。 [序列帧示例](../examples/puzzle3d/sprite_particles.xr)

`color-table: image` 接收静态 PNG。横轴从出生映射到寿命结束，RGBA 与发射器颜色和贴图相乘。多行颜色表会按种子为每颗粒子固定选一行，水平插值让颜色和透明度随年龄连续变化。改时间、速度或混合模式时复用驻留在 GPU 上的颜色表。

`particle-blend-mode: string` 默认是 `"source-over"`，使用常规透明合成。可选 `"additive"` 累加发光、`"screen"` 滤色提亮和 `"multiply"` 正片叠底。混合在线性颜色空间执行。HDR 保留加色后的高亮，滤色和正片叠底把粒子自身的直通 RGB 限制在 0–1。

所有模式都测试场景深度。打开加权透明时，加色、滤色和正片叠底先写入场景底色，常规透明粒子与透明网格随后参与加权合成。直接绘制的粒子默认沿用发射器顺序，可通过 `particle-sort-mode` 调整批次内画序。共享混合模式、精灵贴图和颜色表的发射器可以合批。 [混合与颜色表示例](../examples/puzzle3d/particle_materials.xr)

`emitter-shape: string` 支持 `"point"`、`"box"`、`"sphere"` 和 `"cylinder"`，默认从 `position` 发射。`emitter-extents: vector3d` 是各轴的半尺寸，球体支持椭球，圆柱沿局部 Y 轴，X 和 Z 是截面半径。三个分量默认为 0。`emitter-fill: bool` 默认为 `true`，设为 `false` 可从面、外壳或端盖发射。表面采样考虑缩放后的面积。`emitter-yaw`、`emitter-pitch`、`emitter-roll` 以度旋转发射范围，顺序与场景物体一致。

| `velocity-mode` | 出生时的速度 |
| --- | --- |
| `"vector"` | 默认。以 `velocity` 为中心，按 `velocity-spread` 扰动各个分量。 |
| `"normalized-vector"` | 使用扰动后的方向，速度大小取 `velocity` 的长度。 |
| `"cone"` | 在以 `velocity` 为轴的锥内按立体角采样。`velocity-cone-angle: float` 是半角，范围 0–180 度。 |
| `"target"` | 从每颗粒子的实际出生点瞄准世界坐标 `velocity-target: point3d`。`velocity-target-spread: vector3d` 可逐轴扰动目标。 |
| `"surface-normal"` | 沿外表面或网格三角面的几何法线发射。 |
| `"surface-reflected"` | 沿入射速度关于表面法线的镜面反射方向发射。 |

`"normalized-vector"`、`"cone"` 和 `"target"` 默认使用 `velocity` 的长度作为标称速度。可用 `velocity-speed-variation: float` 设置出生时的随机变化幅度。发射范围和速度都按粒子身份与种子采样，向前播放或回拨能重现轨迹。修改参数会按当前时间重算存活粒子，普通点发射保留原有顶点路径。

目标模式可用 `velocity-target-magnitude: float` 直接设置带符号的标称速率。`velocity-target-normalized: bool` 默认为 `true`，速度大小独立于目标距离，单位为世界单位每秒。设为 `false` 后，实际初速度是目标位移乘以该倍率，单位为每秒，离目标越远的粒子初速度越大。负值使粒子远离目标，出生点与目标重合时初速度为零。出生位置计入挂点、出生轨道及跟随发射，目标保持在世界坐标。发射后按初速度和 `gravity` 运动。运行 `bazel run //examples/puzzle3d:play_particle_emitters`，切换「目标聚拢」，用「固定速率」和「倍率」比较轨迹。 [空间发射示例](../examples/puzzle3d/particle_emitters.xr)

网格发射使用 `emitter-shape: "mesh"` 和 `emitter-mesh: @mesh-url("models/shape.gltf")`。也可以使用上表中的内置图元。发射范围取 glTF 初始姿态下的主网格表面，计入节点层级和初始变形。`emitter-mesh-scale: vector3d` 是三个轴各自的缩放，默认 `Vector3D.new(1, 1, 1)`。`position` 和发射器角度会把该范围摆放到场景中。资源键无法解析或缩放后没有有效三角形时，该发射器跳过。

网格模式始终从表面发射。GPU 先按缩放后的三角面面积选面，再在面内取均匀的点。移动、旋转和拖时间轴会复用采样表。共享网格、缩放与材质的发射器可以合批。单张采样表最多包含 300,000 个有效三角面。 [网格发射示例](../examples/puzzle3d/particle_mesh_emitters.xr)

场景表面采样可用 `emitter-shape: "scene"` 从当前场景发射，或用 `attractor-shape: "scene"` 将粒子吸引到场景表面。两者使用 `SceneView3D.model` 中已求值的场景姿态和可见网格。形状采样独立于视口的绘制图层遮罩，所以可以在画面中隐藏源网格，保留粒子效果。

| 发射器字段 | 吸引器对应字段 | 作用 |
| --- | --- | --- |
| `emitter-scene-root: string` | `attractor-scene-root: string` | 从指定节点及其子树取样。空字符串表示整个场景。名称缺失或重名时该形状跳过。 |
| `emitter-scene-exclude: [string]` | `attractor-scene-exclude: [string]` | 排除指定节点和它们的子树。 |
| `emitter-scene-center: point3d` | `attractor-scene-center: point3d` | 裁剪盒中心，默认原点。 |
| `emitter-scene-extents: vector3d` | `attractor-scene-extents: vector3d` | 裁剪盒的半尺寸。三个轴都为零时使用完整表面。跨过边界的三角形按交集裁剪。 |

命名子树在根节点局部空间内取样，默认随该根节点定位。显式挂点或发射轨道可以用自己的变换放置采样结果。整场景形状使用世界坐标。发射器与吸引器共享面积采样表。同一程序内，实际取样的三角面、姿态及裁剪和缩放设置一致时，新场景快照可继续使用已有的 CPU 和 GPU 采样表。移动相机或改变粒子时间时可以复用这份数据。运行 `bazel run //examples/puzzle3d:play_particle_mesh_emitters -- --scene`，切换发射、吸引、排除与裁剪。 [场景表面示例](../examples/puzzle3d/particle_mesh_emitters.xr)

自定义点集使用 `emitter-shape: "points"` 或 `attractor-shape: "points"`。通过 `@particle-shape-url("models/shape.cbor")` 读取 Qt Quick 3D 的 `QQ3D_SHAPE` v1 CBOR 文件。文件相对于声明方，和其他场景资源一样列在构建目标的 `assets` 里。点集最多包含 1,000,000 个有限 XYZ 坐标，AOT 嵌入已解码的坐标。

| 发射器字段 | 吸引器对应字段 | 作用 |
| --- | --- | --- |
| `emitter-point-source: string` | `attractor-point-source: string` | 指定点集资源键。 |
| `emitter-point-scale: vector3d` | `attractor-point-scale: vector3d` | 在点集局部坐标里逐轴缩放，默认各轴为 1。 |
| `emitter-point-randomize: bool` | `attractor-point-randomize: bool` | 默认按文件顺序循环取点。开启时按该记录的 `seed` 打乱顺序，回拨保持相同排列。 |

点集的表面法线方向取从缩放后质心指向采样点的方向。发射器和吸引器可共用同一张常驻 GPU 点表，混合使用点和三角面时保持各自的取样规则。运行 `bazel run //examples/puzzle3d:play_particle_mesh_emitters -- --points` 体验顺序、打乱和吸引。 [点集示例](../examples/puzzle3d/particle_mesh_emitters.xr)

`velocity-mode: "surface-normal"` 沿采样点的表面法线发射。盒体、椭球和圆柱会采样外表面，网格使用三角面的几何法线。点发射器与无有效表面的退化形状使用发射器局部 +Z，经发射器角度旋转后作为法线。这一模式使用 `velocity` 的长度和 `velocity-speed-variation` 决定速度。

`velocity-mode: "surface-reflected"` 用同样的表面法线对 `velocity` 做镜面反射。每颗粒子的入射速度先应用 `velocity-spread` 和 `velocity-speed-variation`。非均匀缩放下使用变换逆转置对应的世界法线，镜像后仍沿真实表面的方向发射。这两种模式的速度都会计入挂点对初速度长度的缩放。反射结果作为出生初速度，轨迹继续受重力和影响器控制。实时挂点变化会重新摆放轨迹，出生轨道按各粒子的出生位姿计算。可运行 `bazel run //examples/puzzle3d:play_particle_mesh_emitters -- --bounce` 对照普通、缩放和镜像挂点的轨迹。 [反射示例](../examples/puzzle3d/particle_mesh_emitters.xr)

`SceneView3D.particle-affectors` 接收自定义记录列表，必填字段为 `affector-kind: string`。GPU 先计算发射器的轨迹，再按列表顺序应用匹配的影响器。每个视口最多应用 16 个影响器。

| `affector-kind` | 作用 |
| --- | --- |
| `"attractor"` | 在 `duration: float` 秒内线性拉向 `position: point3d`。默认时长 −1 表示余下寿命。可用 `position-variation: vector3d` 和 `duration-variation: float` 随机扰动终点和时长，默认 0。`hide-at-end: bool` 默认关闭，开启后到达时隐藏。 |
| `"repeller"` | 以 `position` 为中心径向推开粒子。`radius: float` 内施加全量位移 `strength: float`，到 `outer-radius: float` 平滑衰减至零。默认内半径为 0，外半径和位移强度为 1，单位为世界单位。 |
| `"gravity"` | 沿单位 `direction: vector3d` 添加匀加速位移。`strength` 默认 1，单位为世界单位每秒平方，可为负数。默认方向为 −Y。 |
| `"point-rotator"` | 围绕经过 `position`、指向 `direction` 的轴旋转。`angular-speed: float` 默认 10 度每秒，可为负数。默认轴为 +Y。 |
| `"wander"` | 在出生轨迹上叠加公共和每粒子波形，适合烟尘、萤火和漂浮物。 |
| `"scale"` | 按粒子年龄周期性地将精灵直径、拖尾宽度或模型尺寸乘以倍率。 |

吸引器可以把粒子拉向形状。用 `attractor-shape: string` 选择 `"box"`、`"sphere"`（椭球）、`"cylinder"`、`"mesh"`、`"scene"`、`"points"` 或 `"point"`。省略形状时使用 `position-variation`。指定形状后，`position` 是形状原点。

| 字段 | 用法 |
| --- | --- |
| `attractor-extents: vector3d` | 盒体半边长、椭球半轴或圆柱半径与半高。圆柱沿 Y 轴，默认三个轴都为 1。 |
| `attractor-fill: bool` | 默认 `true`，在图元体积内取点。设为 `false` 时按表面积取点。 |
| `attractor-yaw`、`attractor-pitch`、`attractor-roll: float` | 以度为单位旋转目标形状。挂点变换在其上叠加。 |
| `attractor-mesh: string` | 网格模式使用 `@mesh-url("models/target.gltf")` 或内置图元。按网格初始姿态和三角面积在表面采样。 |
| `attractor-mesh-scale: vector3d` | 网格各轴的缩放，默认都是 1。面积按缩放后的三角形计算。 |
| `attractor-samples: int` | 默认 0，每颗粒子根据身份和种子取样。设为正数时从该数量的固定候选位置中选择，上限 8,192。 |

形状选择对拖尾、模型粒子和跟随发射生效，回拨时间会复用同一组目标位置。GPU 可共享发射器和吸引器的三角面采样表。只改变时间或目标位姿时，网格采样表仍可复用。同一视图中多个网格目标的采样表合计预算为 40 MiB。可用 `bazel run //examples/puzzle3d:play_particle_affectors -- --shape` 体验。 [形状吸引器示例](../examples/puzzle3d/particle_affectors.xr)

`position` 默认在世界原点。`start-age: float` 是从粒子出生算起的启用秒数，默认 0。`layers: int` 默认为 −1，会与发射器和视口的图层取交集。`enabled: bool` 默认开启。`seed: int` 默认 0，用于固定吸引扰动，回拨时间可以得到同样的粒子位置。编辑影响器会用新参数重算存活粒子在当前时间的位置。只改变时间时复用影响器参数的 GPU 缓冲。 [粒子影响器示例](../examples/puzzle3d/particle_affectors.xr)

影响器也可以用 `parent` 和 `parent-node` 绑定场景行或 glTF 挂点。绑定后，方向、目标、扰动范围、排斥半径和旋转轴都在挂点局部空间计算。GPU 将位移变换回世界空间，再继续应用列表里的下一项影响器。父级有缩放时，局部排斥球可以在世界空间呈现为椭球。父行或挂点不可用，或局部坐标无法反解时，该影响器暂停生效。模型粒子的阴影以变换后的保守包围盒拟合。

发射器和影响器都可声明 `particle-group: string`。空的影响器组名接收所有兼容图层的粒子。填写组名后，只影响同组发射器，仍须通过双方与视口的图层掩码。分组和年龄筛选在 CPU 生成发射器掩码时完成，GPU 跳过不匹配的影响器。仅时间变化时，已投影的影响器参数继续复用 GPU 缓冲。VS Code 为行内影响器补全父行、glTF 节点以及同视口里已声明的粒子组。 [挂点力场示例](../examples/puzzle3d/animation_blend.xr)

游动用 `global-amount`、`global-pace` 和 `global-pace-start` 指定公共振幅、每秒周期数和初始相位（弧度）。`unique-amount`、`unique-pace` 分别为每颗粒子的波形提供独立参数，可用 `unique-amount-variation` 和 `unique-pace-variation` 在标称值的两侧随机变化，范围均为 0–1。五个向量字段均为 `vector3d`，默认零向量。振幅或频率为零的轴不产生对应波形。粒子身份和种子决定每个随机值，时间回拨会复现。`fade-in-duration` 和 `fade-out-duration` 是秒为单位的线性包络，分别从 `start-age` 淡入、在粒子寿命结束前淡出，默认 0。有挂点时，游动沿挂点的局部轴施加位移。

缩放读取 `min-size`、`max-size` 和 `duration`，单位分别为倍率、倍率与秒。倍率范围为 0–64，默认 1。周期默认 1 秒，从 `start-age` 开始计算。多个缩放影响器的倍率相乘，结果上限为 4096。用 `scale-mode` 选择波形。

| `scale-mode` | 一个周期内的行为 |
| --- | --- |
| `"linear"` | 默认。从最小值增长到最大值，再复位。 |
| `"triangle"` | 前半周期增长，后半周期回落。 |
| `"sine"` | 从区间中值出发，按正弦波经过最大值和最小值。 |
| `"abs-sine"` | 按绝对值正弦波产生两次平滑脉冲。 |
| `"step"` | 半周期前使用最小值，之后使用最大值。 |
| `"smooth-step"` | 从最小值平滑过渡到最大值，再复位。 |

对 `"linear"` 与 `"triangle"`，可用 `scale-easing` 选择 `"linear"`、`"ease-in"`、`"ease-out"` 或 `"ease-in-out"`。渲染器在 GPU 计算波形。仅拖动时间轴时共用影响器参数缓冲；模型粒子的阴影范围计入游动位移与缩放。可运行 `bazel run //examples/puzzle3d:play_particle_affectors -- --waves`。 [游动与缩放示例](../examples/puzzle3d/particle_affectors.xr)

发射器可用 `trail-segments: int` 绘制面向视口的粒子拖尾。默认 0 使用普通精灵，1–16 指定条带段数。GPU 以 `trail-duration: float` 秒为历史窗口，默认 0.25。在窗口内按时间取样各个轨迹点，并在段间插值颜色和透明度。条带包含粒子受影响器作用后的轨迹，回拨时间可重建同一形状。尚未移动的粒子会随位移逐渐展开拖尾。

| 字段 | 用法 |
| --- | --- |
| `trail-end-scale: float` | 尾端宽度倍率，范围 0–2，默认 0.12。头部宽度由粒子尺寸决定。 |
| `trail-fade: float` | 尾端透明度损失，范围 0–1，默认 1。设为 0 保留粒子在对应年龄的透明度。 |
| `trail-eol-fade: float` | 寿命结束后冻结最后一条轨迹，再用指定秒数淡出，默认 0。淡出中的拖尾仍计入粒子预算。 |

拖尾沿用粒子深度测试和透明混合。序列帧取头部年龄，颜色表按各轨迹点的年龄取色。相同段数并共用贴图和材质的粒子会合批。 [粒子拖尾示例](../examples/puzzle3d/particle_trails.xr)

发射器也可沿另一种粒子的轨迹发射独立的烟雾、火花或模型。给源发射器设置唯一的 `emitter-id: string`，再在同一个视口的另一个发射器上填写 `follow-emitter: string`。VS Code 在行内发射器列表里补全源名称，可跳转到对应的 `emitter-id`。

| 字段 | 跟随发射时的含义 |
| --- | --- |
| `rate: float` | 每颗源粒子存活期间，每秒发射的子粒子数。 |
| `start-time: float` | 从源事件开始算起的发射延迟，单位为秒。连续发射以源粒子出生为起点。 |
| `follow-burst-at: string` | `"birth"` 从源粒子出生处爆发，`"death"` 从源粒子寿命结束的位置爆发。默认 `"birth"`。爆发记录的 `time` 和 `duration` 在该事件之后计时。 |

子粒子的出生位置由 GPU 在源轨迹上取样，再叠加子发射器自己的出生位置和形状。子粒子之后按各自的速度和寿命运动。源发射器可以只参与取样，子粒子在源隐藏或死亡后仍可见。每个跟随发射器最多取最近 256 颗候选源粒子，子粒子计入视口粒子预算。源名称缺失、重复或指向另一个跟随发射器时暂停跟随发射。时间轴回拨时使用当前场景参数重建粒子。可运行 `bazel run //examples/puzzle3d:play_particle_trails -- --follow`。 [跟随发射示例](../examples/puzzle3d/particle_trails.xr)

跟随发射器可用 `velocity-mode: "surface-normal"` 沿源粒子采样到的表面法线发射。用 `"surface-reflected"` 时，以源粒子的出生速度方向作为入射方向，围绕表面法线反射，子粒子的配置决定速度大小。子发射器有自己的表面时使用自己的法线。源粒子没有表面法线时，子粒子沿用自己的表面或本地前向。源出生速度为零时使用子粒子的入射速度。法线在源粒子的挂点和出生轨道变换后传给子粒子，计入非均匀缩放和镜像。启用表面方向的跟随发射才传输法线和方向。运行 `bazel run //examples/puzzle3d:play_particle_trails -- --follow-surface` 可比较三个方向模式。

用 `trail-texcoord-mode: string` 控制贴图沿纵向的分布，横向仍跨越一帧贴图的宽度。

| 模式 | 纵向纹理坐标 |
| --- | --- |
| `"stretch"` | 默认。在可见时间区间均匀拉伸，保持直接绘制路径。 |
| `"fill"` | 按可见拖尾的世界空间长度均匀填满。 |
| `"relative"` | 从当前头部沿轨迹按世界距离平铺。纹理相位随头部移动。 |
| `"absolute"` | 按粒子自出生以来的世界行程平铺。直线轨迹的纹理相位固定在轨迹上，弯曲轨迹使用有上限的距离估算。 |

`trail-texcoord-multiplier: float` 默认 1。`"stretch"` 和 `"fill"` 用它指定跨整条拖尾的平铺次数。`"relative"` 和 `"absolute"` 用它指定每世界单位的平铺次数。负值反转纹理方向。循环采样保留当前精灵序列帧的边界。

`trail-length: float` 设置可见拖尾的最大世界长度，默认 −1。设为非负值后，GPU 会从头部按长度上限除以段数得到的间距取点。`trail-length-variation: float` 为每颗粒子的长度上限增加出生时固定的对称随机偏移，结果最小为 0。长度上限为 0 时，拖尾收拢到头部。

长度未设时，可用 `trail-length-delta-min: float` 指定取点的世界距离，默认 0 沿用按时间取点。正值开启距离采样。完整段按指定间距分布，历史耗尽时保留较短的尾段。`trail-duration` 决定可向后查找的时间范围，`trail-segments` 决定最多生成多少段。直线轨迹直接按速度求点，弯曲轨迹通过有上限的取样重建行程。距离采样适用于纯色和贴图拖尾。

`trail-scale-multiplier: float` 范围为 0–2，默认 1。第 `n` 段末端的宽度乘以该值的 `n` 次方，从头部的 0 开始编号。`trail-alpha-fade: float` 范围为 0–1，默认 0，根据 `(1 - alphaFade)^n` 调整透明度。它们可以和线性的 `trail-end-scale`、`trail-fade` 叠加，也可以单独使用。

按长度采样和裁剪使用一份可复用的 GPU 轨迹缓冲。反射探针同一捕获步骤的各面共享此次准备。回拨时间时重新生成相同的轨迹，寿命结束后的淡出沿用冻结的长度和纹理相位。运行 `bazel run //examples/puzzle3d:play_particle_trails -- --mapping`，可切换贴图映射与长度限制。 [拖尾映射示例](../examples/puzzle3d/particle_trails.xr)

发射器可用 `particle-model: string` 绘制模型粒子。接受 `@mesh-url("models/shape.glb")` 或上表中的任意内置图元。模型几何取 glTF 初始姿态，沿用模型材质、贴图、深度测试和光照，并接收场景阴影。粒子颜色与模型颜色相乘，`size` 和 `end-size` 是模型缩放倍率。粒子使用同一套发射位置、速度、影响器、颜色表和时间回拨。

`particle-model-scene: scenemodel3d` 可引用由 `Scene3D.prepare` 或 `Scene3D.combine` 生成的模型。发射器把当前姿态下可见的网格、局部摆放、材质及顶点属性作为粒子原型。源模型只需在声明里准备，场景视图可以单独绘制粒子。粒子上的发射位置、尺寸和旋转叠加到这份原型上。

同一份姿态由发射器的粒子共享。只推进粒子时钟时复用原型缓冲，源模型姿态变化时更新受影响的网格。空场景可以回退到 `particle-model` 资源，两个来源都为空时该发射器没有可绘制的模型。预览里选择 `SceneParticleDemo`，或运行 `bazel run //examples/puzzle3d:play_authored_mesh -- --scene-particles`。 [场景模型粒子示例](../examples/puzzle3d/authored_mesh.xr)

`SceneView3D.particle-instance-models` 把独立场景模型绑定到视图中的粒子实例。每条记录含 `emitter: string` 和 `model: scenemodel3d`。发射器用 `emitter-id` 提供唯一名称。多条记录可以引用同一发射器，它们的网格会共用一份 GPU 实例数据，包括挂点、跟随、出生轨迹、影响器、大小、旋转和淡出。发射器自身的模型也可以与绑定模型一同绘制。

将发射器的 `particle-instances-only: bool` 设为 `true`，可让它在没有模型绑定时作为不可见的实例与跟随源。空模型、缺失的名称和重名发射器不建立绑定。绑定采用发射器的层和阴影设置。源模型的局部摆放、材质和当前变形仍会保留。预览中选择 `ParticleInstanceDemo`，或运行 `bazel run //examples/puzzle3d:play_authored_mesh -- --particle-instances`。 [共享粒子实例示例](../examples/puzzle3d/authored_mesh.xr)

`particle-rotation: vector3d` 分别指定 X、Y、Z 轴的初始角度，默认 0 度，按 X、Y、Z 顺序应用。`particle-rotation-variation: vector3d` 为各轴增加按种子固定的对称随机角度，`particle-angular-velocity: vector3d` 为每秒转过的角度。两者默认零向量。
`particle-angular-velocity-variation: vector3d` 给各轴的每秒旋转角度添加对称随机扰动。面向相机的精灵读取初始角度、角度扰动、角速度和角速度扰动的 Z 分量，绕视线方向旋转。模型使用三轴，拖尾沿轨迹展开。改时间或回拨会复现每次出生时确定的参数。运行 `bazel run //examples/puzzle3d:play_sprite_particles -- --variation`，可对照固定发射和启用出生变体的发射。 [出生变体示例](../examples/puzzle3d/sprite_particles.xr)

精灵和拖尾默认用 `sprite-billboard: true` 面向相机。精灵在该模式下使用 Z 轴旋转。设为 `false` 时，精灵的四边形和拖尾的条带在世界空间应用三轴旋转。固定平面精灵、世界空间拖尾和模型支持以下 `particle-align-mode: string`。

| 模式 | 朝向 |
| --- | --- |
| `"none"` | 默认。使用粒子自身的三轴旋转。 |
| `"start-velocity"` | 以世界空间出生速度为局部 +Z，包括挂点变换和表面反射后的出射速度。 |
| `"velocity"` | 局部 +Z 沿当前世界轨迹的切线。基础抛物线直接求速度，有影响器时用邻近时刻估算切线。可随重力和力场转向，回拨到相同时间时恢复相同的朝向。 |
| `"target"` | 局部 +Z 由当前粒子位置指向 `particle-align-target: point3d` 指定的世界坐标。 |

方向为零时以世界 +Z 为基础。实时挂点使用当前姿态下的轨迹方向。初始旋转、角速度和它们的随机扰动在对齐后的坐标系中应用。世界空间拖尾按各轨迹点的年龄求姿态，以轨迹切线和局部法线决定条带宽度方向。沿当前速度对齐的拖尾使用取样后的轨迹切线。镜头从侧面观察时，世界空间条带会呈现实际的透视缩短。它可以和同材质、同段数的面向相机拖尾合批。运行 `bazel run //examples/puzzle3d:play_sprite_particles -- --orientation`，打开「力场」并拖动时间轴，可对比「沿出生速度」和「沿当前速度」。 [粒子朝向示例](../examples/puzzle3d/sprite_particles.xr)

`sprite-offset-x` 和 `sprite-offset-y` 是精灵局部平面上的 `float` 偏移，默认 0。以精灵完整的宽度、高度为单位，正值向局部右侧、上方移动。比如 `sprite-offset-x: 0.5` 将粒子中心放在绘制四边形的左边缘。偏移和四边形一起受尺寸、贴图宽高比和旋转影响。运动轨迹、灯光采样和排序仍以粒子中心为基准，实际绘制使用变换后顶点的深度。运行 `bazel run //examples/puzzle3d:play_sprite_particles -- --pivot` 可对照偏移、绕轴旋转和条带朝向。 [精灵偏移示例](../examples/puzzle3d/sprite_particles.xr)

同一模型及颜色表的粒子可以合批。GPU 批量写入常规 3D 实例变换，几何和贴图保留在 GPU 上。带透明材质或正在淡出的模型粒子默认启用视口的加权透明，可以通过 `oit-method` 指定合成模式。 [模型粒子示例](../examples/puzzle3d/particle_models.xr)

`particle-casts-shadow: bool` 将模型粒子加入方向光、聚光和点光的阴影贴图，需要在视口启用 `shadows`。默认关闭。投影使用不透明或 Alpha 裁切的模型材质，粒子自身的不透明度至少为 0.5 时写入阴影。可通过 `particle-receives-shadow: bool` 独立控制粒子接收阴影，默认开启。

##### 模型三角面粒子

在声明式 `Model3D` 或 `SceneView3D.model` 记录上绑定 `model-blend-mode`，可把刚性三角网格的各个面作为独立片段。片段保留原模型的材质、贴图和深度遮挡。屏幕拾取和射线查询使用当前片段位置。

| 字段 | 用法 |
| --- | --- |
| `model-blend-mode: string` | `"explode"` 从原模型散开并停在飞行终点，`"construct"` 从一个点发射并聚合成模型，`"transfer"` 从原模型散开后在目标变换处聚合。空字符串表示普通模型。 |
| `model-blend-time: float` | 当前时间，单位为秒。可以绑定到滑块或 `FrameAnimation`，回拨可重建相同画面。 |
| `model-blend-duration`、`model-blend-stagger`、`model-blend-arrival` | 单个片段的飞行时长、整个网格的发射时间跨度、末段向目标变换过渡的时长。单位都是秒，默认分别为 1、0、0.35。 |
| `model-blend-order: string` | `"sequential"` 按三角面顺序，`"random"` 按种子打散，`"activation"` 沿 `model-blend-axis: vector3d` 从低投影到高投影扫过模型。各片段的发射时刻分布在 stagger 指定的区间内。 |
| `model-blend-origin: point3d` | 聚合模式的发射点，默认为原点。 |
| `model-blend-offset: vector3d`、`model-blend-orientation: quaternion3d`、`model-blend-scale: vector3d` | 聚合和转移的目标变换，默认为零偏移、单位旋转和单位缩放。 |
| `model-blend-velocity`、`model-blend-spread`、`model-blend-gravity`、`model-blend-spin` | 均为 `vector3d`。分别控制初速度、逐轴速度扰动、加速度及每秒角速度。角速度向量给出旋转轴和角度，默认零。 |
| `model-blend-seed: int` | 控制速度扰动和随机发射顺序，默认 0。 |
| `model-blend-end-node: string` | 指定同一场景中的节点。聚合或转移时，目标节点的世界变换取代手写的目标偏移、朝向和缩放，同时保留原模型各子网格的相对变换。 |
| `model-blend-activation-node: string` | 在 `"activation"` 顺序下，把节点局部 XY 平面作为时间轴起点的激活平面。片段中心进入局部 Z 正半空间时开始飞行。 |
| `model-blend-activation-speed: float` | 命名激活平面沿自身负 Z 方向移动的每秒局部单位数，默认 1。设为 0 时平面静止，只释放起始时位于正半空间的片段。 |

手写目标、发射点及运动向量使用各刚性网格的局部坐标。命名节点读取场景图里解析后的变换，节点缺失或名称有歧义时回退到手写参数。目标可位于带缩放或镜像的父节点下。命名激活平面的发射时刻由初始节点变换和扫掠速度重算，拖动时间轴即可回拨。飞行时保持网格拓扑，并复用 GPU 原始顶点流和输出缓冲。聚合与转移完成后回到普通模型绘制路径。可运行 `bazel run //examples/puzzle3d:play_model_blend`，勾选「场景锚点」后拖动时间轴。 [模型三角面示例](../examples/puzzle3d/model_blend.xr)

声明式 `Model3D` 的两个节点引用先找同一父节点下的同名兄弟，再找视口场景根下的名称。也可用 `"rig/landing"` 指定从场景根开始的路径。通过两个 `Loader3D` 装载同一组件时，每个实例各自解析发射平面和落点。VS Code 能补全字段、模式和同场景中的节点路径，也能跳到目标声明。 [声明式三角面示例](../examples/puzzle3d/spatial_model_blend.xr)

精灵和拖尾可用 `particle-lights: [Light]` 选择灯光。`Light` 是与 `SceneView3D.lights` 同一结构的记录，可以把组件上的灯光属性同时引用到两个列表。省略字段或传空列表会使用精灵自身的颜色。非空列表使用视口的环境光及选中的方向光、点光源和聚光灯。灯光启用状态、照射范围和图层遮罩沿用场景灯光规则，灯光的 `parent` 可绑定同一视口里的场景节点。

方向光合并为统一的基础光照。GPU 在精灵中心和拖尾的各个轨迹采样点计算点光源的距离衰减，以及聚光灯的距离衰减和光锥。光照调整 RGB，粒子透明度继续来自贴图、渐变、淡入淡出和相交淡化。模型粒子沿用网格材质的光照与阴影。采用相同灯光和材质的精灵可以合批，仅改变粒子时间会复用灯光缓冲。运行 `bazel run //examples/puzzle3d:play_particle_lighting -- --sprite-lights`，用「方向光 / 点光源 / 聚光灯」和「灯光位置」对比。 [精灵灯光示例](../examples/puzzle3d/particle_lighting.xr)

`particle-casts-reflections: bool` 将模型、精灵和拖尾粒子加入实时场景反射探针的捕获，默认关闭。探针的层遮罩、刷新模式和分帧设置同样生效。逐面捕获共用开始捕获时的粒子时间和发射器状态。精灵和拖尾随立方体面的视角展开，按距离排序时使用当前面的相机深度，同一帧更新的各面共用粒子批次及按出生时间得到的画序，静止的探针可跨帧复用相机缓冲。

捕获中的常规透明粒子可以按深度排序或用加权透明。视口选用逐像素链表时，探针使用加权合成。存在透明模型粒子时，探针也使用加权合成。加色、滤色和正片叠底的粒子使用各自的混合模式。运行 `bazel run //examples/puzzle3d:play_particle_lighting`，切换「精灵粒子」或「拖尾粒子」，可对照「进入反射」和「逐面捕获」。 [粒子阴影与反射示例](../examples/puzzle3d/particle_lighting.xr)

### SoundEffect

`SoundEffect` 在组件根部以具名的非视觉对象声明，组件挂载时会异步预加载本地
WAV。桌面端通过 Cargo 的 `media` feature 或 Bazel 的 `--config=media` 启用音效。
相对路径以声明所在的 `.xr` 文件为准。支持 8、16、24、32 位整数 PCM
和 32、64 位浮点 WAV。短音效最多 10 秒，文件最多 16 MiB。

```xr
confirmation := SoundEffect {
    source <- "click.wav";
    volume <- 0.35;
}
confirm := Button {
    text <- "确认";
    clicked => { confirmation.play(); }
}
```

`volume` 的范围为 0 到 1，默认 1。`muted` 默认 false。`ready`、
`playing`、`status` 和 `error` 为只读。`status` 可为 `empty`、`loading`、
`ready`、`playing` 或 `failed`。加载中的 `play()` 会在音效就绪后触发一次播放。
回调中切换 `source` 后可以直接调用 `play()`，新文件加载完成后开始播放。
同一实例连按时从头重播，不同实例可以同时播放。
`loops` 默认 1，0 也播放一次，-1 持续循环。播放中修改它会更新剩余次数，
并从当前采样位置继续。只读的 `loops-remaining` 包含正在播放的这一轮，
无限循环时为 -1。`stop()` 会停止当前音效，也可取消预加载期间排队的 `play()`。

`low-pass-cutoff` 以 Hz 指定低通截止频率。默认值 0 直接播放原声。播放中调整音量或截止频率时，立体声混音器会在 5 毫秒内过渡到新设置，并保留播放位置和剩余循环次数。

运行 `bazel run --config=media //examples/sound_effect`，也可以在 VS Code
打开 [示例](../examples/sound_effect/sound_effect.xr) 并启动实时预览。
点击按钮或在聚焦的预览面板按 F2 触发音效。勾选「循环播放」可持续播放，
点击停止按钮或按 F3 结束。

Android 和 iOS 的 Bazel 独立应用与嵌入 SDK 也支持 `SoundEffect`。移动端用 miniaudio 预加载本地 WAV，在首次播放时打开输出设备。离开前台后停止当前音效。iOS 输出沿用宿主应用的音频会话设置。 [移动端运行与验证](../examples/sound_effect/MOBILE.md)

当 iOS 音频输出中断，或 Android 的 XRack 播放器失去音频焦点时，正在播放的短音效会结束。再次触发 `play()` 会从头播放。Android UI 音效可以跟随宿主混音。

#### 游戏音频分组与对白压低

从 `xrack/ui/audio_mix.xr` 导入 `GameAudioMix`、`AudioBus` 和 `AudioDuck`。在 `buses` 中声明带 `id`、`volume` 和 `muted` 的分组。可以分别为环境、音效和对白配置音量与静音，并用 `master-volume` 和 `muted` 调整整个混音。将 `gain(id: string) -> float` 的结果绑定到 `SoundEffect.volume` 或 `MediaPlayer.volume`。未知分组返回 0。

`ducks` 中每条 `AudioDuck` 指定请求 ID、目标 `bus`、`active` 状态、目标 `gain` 以及单位为秒的 `attack` 和 `release`。在 `GameClock.step` 调用 `advance(delta)`。请求激活时按 attack 时长降低目标分组增益，停用或移除时按 release 时长恢复。多个请求作用于同一组时，使用各自当前增益中的最低值。把请求改到另一组时，原分组继续完成自己的恢复过程。`duck-gain(id)` 只读取压低增益，`gain(id)` 还乘以分组和主音量。

```xr
mix := GameAudioMix {
    buses: [AudioBus { id: "ambience", volume: 0.6, muted: false }];
    ducks: [AudioDuck {
        id: "radio", bus: "ambience", active: radio.playing,
        gain: 0.3, attack: 0.2, release: 0.4,
    }];
}
```

**Game Audio Console** 使用两路提示音模拟重叠对白。播放环境循环，依次触发 **Radio cue** 和 **Priority cue**，即可看到更强的压低请求接管环境音量。停止其中一路后，其余活动请求继续生效。运行 `bazel run --config=media //examples/sound_effect:play_audio_console`，或打开 VS Code 预览。 [混音组件](../crates/xrack/ui/audio_mix.xr) · [示例](../examples/sound_effect/audio-console.xr)

#### 游戏环境音频区域 GameAudioZones

从 `xrack/ui/audio_zones.xr` 导入 `GameAudioZones`、`AudioZone`、`AudioZoneShape` 和 `AudioZoneListener`。区域可用 2D 矩形或圆形、3D 轴对齐盒或球体表示。设置监听者的位置，通过 `configure(zones)` 应用带稳定 ID 的区域列表。形状参数中的最后一个值是边缘渐变宽度，2D 用逻辑像素，3D 用世界单位。值为 0 时，从边界直接切换。

重叠处优先给高优先级区域分配权重，剩余权重继续交给低优先级和区外背景。同优先级的区域按各自在边缘的位置分配权重。 `gain(id)` 与 `outside-gain` 给出等功率混音的幅度增益，可直接绑定到各自的环境循环。 `low-pass-cutoff` 汇总当前区域的低通设置，0 表示旁路。

在 `GameClock.step` 中调用 `advance(delta)`。 `half-life` 定义了离目标还有一半距离所需的秒数。用 `snap()` 可立刻采样当前区域，用于初始化或跳转。配置无效会保留上一份区域；删除区域时，已有声音按当前半衰时间淡出。

**Beacon Rooms** 在左侧 2D 地图和右侧 3D 场景中展示同一听者的位置。移动到 **Door** 可以观察院外声与室内声的混合比例和低通频率，再切换 **Listener 2D/3D** 对照结果。 [示例](../examples/sound_effect/beacon-rooms.xr)

```sh
bazel run --config=vsix //examples/sound_effect:play_beacon_rooms
```

#### 3D 立体声定位

在 `SoundEffect` 中设置 `spatial: true`，就可以按听者的位置和朝向播放点声源。`position` 和 `listener-position` 都是世界坐标 `point3d`。`listener-right: vector3d` 指定听者的右方，缺省为世界 +X。可将它们绑定到 `Scene3D.map-position` 和 `Scene3D.map-direction`，使声音跟随场景中的相机、角色或机关。

| 属性 | 含义 |
| --- | --- |
| `distance-model: string` | 默认 `"logarithmic"`，按反距离曲线衰减。也支持 `"linear"` 和 `"manual"`。 |
| `reference-distance: float`、`distance-cutoff: float` | 参考距离内保持原增益，达到 cutoff 时静音。默认分别为 1 和 32，使用场景单位。 |
| `manual-attenuation: float` | 手动模式下的增益，范围 0 到 1，默认 1。手动模式按此增益控制距离效果。 |
| `emitter-forward: vector3d` | 发声方向，默认世界 −Z。 |
| `directivity: float`、`directivity-order: float` | 前向发声的权重和聚焦程度。权重默认 0，范围 0 到 1。聚焦程度默认 1，范围 1 到 16。 |
| `occlusion-attenuation: float` | 额外的声源增益，范围 0 到 1，默认 1。可绑定到业务逻辑或物理遮挡结果。 |

空间声源将 WAV 折叠到单声道，再用等功率左右声像混入立体声。音量和静音继续生效。改变位置、朝向或衰减时，混音器在 5 毫秒内平滑到新增益，保持播放位置和剩余循环次数。默认 `spatial: false`，保留普通 WAV 的两个声道。

运行 `bazel run --config=media //examples/sound_effect -- --spatial`，点击「Play」，然后移动橙色声源、蓝色听者或转动听者。 [空间音效示例](../examples/sound_effect/sound_effect.xr)

#### 2D 立体声定位与遮挡

在 `SoundEffect` 上设置 `spatial: true` 和 `spatial-mode: "2d"`。声源与听者位置使用 `position-2d` 和 `listener-position-2d`，类型为 `point2d`。用 `listener-right-2d` 和 `emitter-forward-2d` 指定平面朝向，类型为 `vector2d`。`reference-distance-2d` 与 `distance-cutoff-2d` 使用逻辑像素，默认分别为 `100px` 和 `3200px`。

```xr
beacon := SoundEffect {
    source: "beacon.wav";
    spatial: true;
    spatial-mode: "2d";
    position-2d <- root.beacon-position;
    listener-position-2d <- root.player-position;
    listener-right-2d <- root.player-right;
    reference-distance-2d: 90px;
    distance-cutoff-2d: 800px;
}
```

2D 沿用相同的距离曲线、指向性、等功率声像和播放中增益过渡。`spatial-mode` 的默认值 `"3d"` 继续使用世界坐标属性。

从 `xrack/ui/game2d.xr` 导入 `AcousticOcclusion2D`。设置 `source-position` 和 `listener-position`，把纯回调 `trace(origin, direction, distance, mask, ignore)` 绑定到 `PhysicsWorld2D.ray-cast(origin, direction, distance, mask, ignore, false)`。用 `group-mask` 选择遮挡层，并用 `source-body` 与 `listener-body` 排除端点刚体。将组件的 `attenuation` 和 `low-pass-cutoff` 分别绑定到音效的 `occlusion-attenuation` 和 `low-pass-cutoff`。放置或移除墙体时，正在循环的音效会更新增益和截止频率。

运行 `bazel run --config=media //examples/sound_effect:play_planar_acoustics`，或在 VS Code 打开示例。移动信标、转动听者或者放置墙体，可以对照距离、左右声像和遮挡。 [Planar Acoustics 示例](../examples/sound_effect/planar-acoustics.xr)

#### 3D 声音遮挡

从 `xrack/ui/game3d.xr` 导入 `AcousticOcclusion3D`。给它绑定物理世界 `world`、声源 `source-position` 和听者 `listener-position`。它沿直达声路径查询碰撞体，用 `group-mask` 选择参与遮挡的层。若听者或声源有碰撞体，可分别用 `listener-body` 和 `source-body` 排除它们。查询范围由 `max-distance` 控制。

把 `attenuation` 绑定到 `SoundEffect.occlusion-attenuation`，把 `low-pass-cutoff` 绑定到同名音效属性。遮挡时使用 `blocked-gain` 和 `blocked-cutoff`，默认分别为 0.35 和 850 Hz。直达路径恢复时使用原增益并解除滤波。`occluded` 可驱动界面提示，`occluder` 提供命中物体及位置。

运行 `bazel run --config=media //examples/sound_effect:play_acoustic_lab`，或打开示例预览。播放信标后移动发声位置，再放置挡板，可比较左右声像、距离衰减和遮挡造成的闷声。 [Acoustic Lab 示例](../examples/sound_effect/sound-occlusion.xr) · [组件源码](../crates/xrack/ui/game3d.xr)

### MediaPlayer

`MediaPlayer` 接收本地文件或 HTTP(S) URL。相对路径以声明控件的 `.xr` 文件所在目录为准。`autoplay` 默认为 `false`，`volume` 范围是 0 到 1，`muted` 可静音。`playback-rate` 支持 0.25 到 4 倍速，当前倍速会改变音高。`loops` 默认为 1，设为 -1 可循环播放可定位的媒体。

在 Android 和 iOS 上，用 `--config=mobile-media` 构建带播放能力的独立应用或嵌入 SDK。移动端沿用 FFmpeg 解码、miniaudio 输出和 XRack 场景中的视频绘制。应用进入后台时播放器暂停，回到前台后可用 `play()` 从原进度继续。 [移动端示例和验证命令](../examples/video/MOBILE.md)

Android 上，有音轨的播放器开始播放时向系统申请音频焦点，同一个应用的播放器共用该请求。焦点被拒绝时保留暂停状态，原因可从 `audio-error` 读取。Android 焦点丢失或 iOS 音频会话中断时，播放器保留进度并暂停，用户再次调用 `play()` 后继续。

使用 `xrackc --emit mlir -o` 导出时，编译器会记录媒体声明相对于输出文件的位置。移动 MLIR 和媒体文件时，保持二者的相对目录关系即可。

用 `play()`、`pause()`、`stop()` 和 `seek(seconds)` 控制播放。`position`、`duration` 以秒为单位。可绑定的 `status` 值有 `empty`、`loading`、`seeking`、`buffering`、`paused`、`playing`、`stopped`、`ended` 和 `failed`，`buffer-progress` 在 0 到 1 之间。拖动进度时可用 `Slider { live: false; }`，根据 `seekable` 启禁滑块，绑定 `minimum: player.seek-start;` 和 `maximum: player.seek-end;`，在 `changed(seconds)` 中定位。

`has-audio`、`has-video`、`media-title` 和 `audio-tracks` 提供基本元数据。`audio-track: -1;` 自动选轨，非负整数按音轨顺序从 0 开始选轨。播放支持纯音频。`subtitle-tracks` 提供内嵌字幕轨道数量，`subtitle-track` 可选取其中的文本轨，-1 关闭内嵌字幕。`subtitle-file` 可覆盖为本地 UTF-8 SRT 或 WebVTT 文件，`subtitle` 可绑定到 `Label`。音频设备或字幕异常可分别读 `audio-error` 和 `subtitle-error`。

```sh
bazel run --config=media //examples/video:video
bazel run --config=media //examples/video:video -- /absolute/path/to/video.mp4
bazel build --config=media //crates/xrack-preview
bazel test --config=media //crates/xrack-media:media_test //tests:media_player_test //tests:gpu_test
```

媒体配置包含 MP4、Matroska/WebM、MP3、WAV、Ogg、FLAC 和 HLS 的基础播放链路。HTTPS 校验证书和主机名。如果运行环境缺少默认 CA 信任链，可以通过 `SSL_CERT_FILE` 指定 PEM 证书文件。

HLS 点播和直播都支持动态码率。多码率源从低码率开始，在缓冲稳定时升档，在音频供给不足时降档。`bitrate` 展示当前选择。视频通过 RGBA 帧更新复用的 GPU 纹理。解释器和 Rust AOT 共用该运行时。

`network-bandwidth` 可用于调试 HTTP(S) HLS。它以 bit/s 为单位限制压缩数据送入播放缓冲的速度，设为 `0` 则解除限制。修改它会保留当前媒体会话。

直播时 `live` 为真，`seek-start` 和 `seek-end` 随服务器保留的完整分片滑动，`position` 和回看范围使用同一条秒数时间线。定位会限制在当前可播放范围内。`go-live()` 跳到安全直播位置并开始播放。`at-live-edge` 表示已到达或接近该位置，判定容许播放列表前进约一个分片的误差。点播的回看范围是 0 到 `duration`，直播的 `duration` 为 0。

## 焦点作用域

`FocusScope` 可包裹复合控件。用 `initial-focus: editor;` 指定首次进入时优先选择的后代。作用域默认记住最后聚焦的有效子控件，`restore-focus: false;` 可让每次进入都采用初始目标。Tab 和 Shift+Tab 可以离开作用域。`focus-on-tab-navigation` 和 `focus-on-click` 控制作用域本身是否接管这两种入口，子控件保留各自的输入行为。

iOS 将有可访问子控件的 `FocusScope` 作为 UIKit 无障碍容器。辅助技术可逐个聚焦、编辑或激活其中的控件。

事件处理器可以调用 `scope.focus()` 或 `scope.clear-focus()`。窗口在回调结束后用当前布局处理命令。隐藏、禁用或被模态弹层挡住的目标不会获得焦点。每个组件实例保存独立的请求身份和焦点记录。运行 `bazel run //examples/layout:layout -- --focus-scopes`，在两个编辑区域之间跳转，按 Escape 清除当前区域的焦点。

`has-focus` 表示当前控件直接持有键盘焦点。`FocusScope` 的 `focus-within` 在作用域或其子控件持有焦点时为真。同一区域内切换子控件时，依赖 `focus-within` 的样式保持有效。窗口失活会清除这两个读值，重新激活后恢复有效的逻辑焦点。`focus-gained(reason)`、`focus-lost(reason)`、`focus-changed-event(reason)` 和 `focus-within-changed(focused, reason)` 可读取有类型的 `FocusReason`。回调运行时，失焦和得焦两侧的读值均已发布。

`capture-key-pressed(event)` 和 `capture-key-released(event)` 沿当前焦点路径从外到内运行。窗口和控件处理后，剩余按键通过 `key-pressed(event)` 和 `key-released(event)` 从内到外传递。返回 `EventResult.accept` 停止传递，返回 `EventResult.reject` 则继续。`KeyEvent` 提供 `key`、`text`、`repeat` 和 `modifiers`。逻辑键名可用 `"F2"`、`"Escape"` 或 `"ArrowLeft"`，`modifiers.primary` 在 macOS 上对应 Command，其他桌面平台对应 Ctrl。

#### 游戏键盘动作

`FocusScope.game-actions` 接受带 `action: string` 和 `key: string` 字段的记录列表。同一动作可以绑定多个逻辑键，单个英文字母忽略大小写。比如把 `ArrowRight` 和 `d` 都绑定为 `east`，松开其中一个键时，只要另一个还按着，`east` 就保持按下。

在 `GameClock.step` 里用 `input.action-pressed("east")` 读取按住状态。`input.action-axis("west", "east")` 返回 `-1`、`0` 或 `1`，反向键同时按下时抵消。`action-press-count` 和 `action-release-count` 各自记录动作从未按下到按下、从按下到松开的次数。比较前一次记录的计数，可以处理两个固定步之间已经完成的短按。系统按键重复不会增加按下次数。

只有当前焦点路径里最内层且启用的游戏动作域接收键盘输入。进入文本编辑或菜单、窗口失焦、失去游戏焦点或更换映射时，已按住的动作会释放。`game-enabled` 和 `game-key-capture` 默认均为 `true`。映射键默认在普通键盘回调前处理，`game-key-capture: false` 允许它们继续传递。带 Ctrl、Alt 或 Command 的按下事件继续走快捷键处理。 [Beacon Relay 的方向轴与短按示例](../examples/beacon-relay/relay.xr)

键盘路由以事件开始时的焦点为准。回调改变焦点后，新控件从下一个事件开始接收。模态弹层和菜单限制分发范围，IME 预编辑沿用原输入路径。运行 `bazel run //examples/layout:layout -- --key-routing`，聚焦输入框后比较 `x` 被拦截、`a` 正常输入和 `F2` 冒泡。

[Android 焦点作用域示例](../examples/android/guide.zh-CN.md#焦点作用域与按键路由回归) 用嵌套录入区域演示 Tab 导航、按键捕获和冒泡，以及原输入框禁用后的焦点回退。

#### 键盘改键与统一输入配置

从 `xrack/ui/game_controls.xr` 导入 `GameKeyboardMapper`、`GameKeyBinding` 和 `GameControlsCodec`。在映射器上提供 `default-bindings`，把输出 `bindings` 绑定给 `FocusScope.game-actions`。用 `capture-key-pressed(event) => { keys.capture(event) }` 将键盘事件交给映射器，并在 `rebind-action` 非空时关闭作用域的 `game-enabled`。

用 `begin-rebind(action)` 开始改键，Esc 取消。已分配给其他动作的键会显示在 `conflicting-action`，设置界面继续等待下一个键。捕获成功时替换该动作的整组旧键，可用 `configure-bindings(bindings)` 一次设置多个备用键。预览和原生窗口使用相同的逻辑空格键 `Space`。Ctrl、Alt 和 Command 组合仍由快捷键路由处理。

`GameControlsCodec.encode(keyboard, gamepad)` 把两个映射器的 `save-profile()` 放进同一份版本化存档。加载时先用 `decode(tokens)` 拆出两部分，再分别调用 `can-load-profile(tokens)`。两部分都通过后再应用，避免损坏的配置只覆盖其中一套。应用可将结果作为 JSON 字符串列表保存。

**Control Deck** 可以重新绑定方向键和脉冲键，用真实手柄或 **Simulate East** 给脉冲动作换键。两种输入控制同一个 2D 图标和 3D 车辆。原生示例可以用一个文件保存两套映射。 [示例](../examples/beacon-relay/control-deck.xr)

```sh
bazel run //examples/beacon-relay:play_control_deck -- --profile-file ./controls.json
```

## 窗口内拖放

`DragArea` 通过 `data` 绑定字符串载荷，通过 `drag-key` 标记用途。鼠标或触摸移动 6 个逻辑像素后开始拖动并冻结载荷，短距离按放仍可点击子控件。`allow-copy`、`allow-move`、`allow-link` 声明源允许的操作。按 Ctrl 请求复制，按 Shift 请求移动，同时按两键请求链接。源可以用 `drag-finished(DragAction)` 根据最终结果更新模型。取消时结果为 `none`。

触摸设备可在 `DragArea` 设置 `touch-drag-delay: 420;`，单位为毫秒。手指需先保持在按下位置附近，再移动达到拖放阈值。等待结束前越过阈值会放弃本次拖放，让外层列表继续处理滚动。默认 `0`，负值也按 `0` 处理，鼠标仍按移动距离启动。iOS 的普通列表重排示例使用这个属性。

`ListView`、`StandardListView` 和 `GridView` 可设置 `drag-auto-scroll: true;`。在窗口内拖放中，指针停在可接收区域的列表上边缘或下边缘时，列表会持续滚动，并更新指针下的落点。虚拟列表按源行标识继续追踪移出视口的记录，松手时才提交到当前落点。源记录被移除后取消拖放。属性默认关闭。

虚拟列表根据记录标识识别同一个落点。记录换到新显示槽位时，原有悬停保持有效。拖离仍在模型中的记录时，即使它已经滚出视口，`exited()` 也会清理该记录的落点状态。成功释放时，目标仍通过 `dropped(...)` 完成操作并清理预览。

`DropArea` 用 `keys` 过滤拖动源，也可以用 `drop-action` 限制操作。嵌套目标优先匹配最深的可接收区域。`entered(string, DragAction)`、`position-changed(length, length)`、`exited()` 和 `dropped(string, DragAction)` 提供有类型的事件，位置坐标相对于目标区域。成功释放时先调用目标的 `dropped`，再通知源。拖动复用窗口的裁剪、弹层范围和虚拟行标识。设置任一区域的 `enabled: false;` 只停用该区域的拖放行为，子控件仍可交互。

[Android 应用内拖放回归](../examples/android/guide.zh-CN.md#应用内拖放回归) 覆盖真实触点、拒绝与外层目标回退、复制和移动，以及应用切到后台时取消未提交的拖放。

运行 `bazel run //examples/form:form -- --drag`，把编号拖到右侧。移动后左侧编号消失，按 Ctrl 拖动则保留编号。当前载荷是窗口内的字符串，适用于卡片、条目和同窗口控件之间的操作。

macOS 上，`DropArea { accept-files: true; }` 也可接收 Finder 或其他应用拖入的本地文件。`file-extensions: ["png", "jpg"];` 可筛选扩展名，匹配忽略大小写，可带前导点。整个批次必须符合规则。`files-entered([string])` 和 `files-dropped([string])` 收到有序的 UTF-8 路径列表。外部文件操作按复制处理，应用按收到的路径自行读取文件。运行 `bazel run //examples/form:form -- --drop-files`，分别向图片区和文档区拖入一个或多个文件。

iOS 使用同一套 `DropArea` 接收系统文件拖放。拖动时可用 `position-changed` 和 `exited` 提供反馈。系统给出的扩展名用于预判，缺少扩展名时以实际文件为准。松手后，宿主异步复制整批文件并复查原目标。复制成功才依次触发 `files-entered` 和 `files-dropped`，并按原顺序提供沙箱副本的路径。窗口关闭时清理这些副本。应用需要长期保存的文件应复制到自己的存储目录。[iPad 文件拖放示例](../examples/ios/guide.zh-CN.md#文件拖放)

独立 Android 应用的 `XRackActivity` 也支持系统文件拖放。分屏中的源应用通过系统拖放事件授予临时 URI 读取权限。XRack 根据松手位置选择目标，在后台复制后复查目标和文件扩展名。每批最多 32 个文件，共用 64 MiB 的上限。已接收的副本会保留到应用关闭组件。[Android 分屏拖放示例](../examples/mobile-file-drop/README.md)

Kotlin 和 Swift SDK 的嵌入视图也能通过同一组 `DropArea` 属性和回调接收系统文件。副本与所在 XRack 视图同寿命。[移动 SDK 文件拖放](mobile-sdk.md#嵌入视图的文件拖放)

如果 iOS 已接受释放，随后读取或保存文件失败，仍有效的原接收区域会收到一次 `files-failed(string)`。回调参数用于显示失败原因。文件批次按整体交付，应用可以保留上一次成功接收的内容。

## 声明式计时器

`Timer` 是组件根部的命名声明，`interval` 使用整数毫秒，默认 1000，非正数暂停调度。`running` 默认关闭，可双向绑定。默认触发一次并在 `triggered()` 前清除 `running`，设置 `repeat: true;` 可循环。`triggered-on-start: true;` 会在启动时额外触发一次。处理器可调用 `timer.start()`、`timer.stop()` 或 `timer.restart()`。

计时器随拥有它的组件进入或离开活动布局而启动或撤销。回调在 UI 线程运行，间隔变化会重新计时，重复计时器错过的周期合并为一次回调。运行 `bazel run //examples/controls:controls -- --timer` 体验倒计时、暂停和单次触发。

[Android 采样示例](../examples/android/guide.zh-CN.md#计时与进度回归) 用计时器驱动进度条和圆形进度，并在等待报告时显示忙碌指示器。关闭面板会撤销单次报告的调度，重新打开时，仍处于运行状态的计时器从一个新的间隔开始等待。

## 首版边界

当前的状态转场作用于视觉属性及组件实例的布局属性。标准控件仍在扩充。文件扩展名约定为 `.xr`，语法取 Slint 风格子集。

桌面宿主通过 AccessKit 发布可见控件、当前焦点和活动模态窗口的无障碍树。`accessible-name` 和 `accessible-description` 可补充控件语义，例如纯图标按钮的名称。当前支持聚焦、点击、文本值替换和数值步进。`ComboBox` 和菜单公开弹层内的可见选项，子菜单会跟随当前展开层级。滚动容器公开偏移和范围，可按项、按页或指定偏移滚动。

单行和多行文本框及可编辑 `ComboBox` 公开已提交的文本、光标和选区。辅助技术可读取文本范围并设置选区，操作沿用编辑器的 Unicode 字素边界与视觉换行。可见文本按方向拆分范围并发布字符坐标。IME 预编辑期间保留已提交的文本，选区操作在预编辑结束后恢复。

`xrack-layout` 计算线性布局、绝对坐标和祖先裁剪。隐藏元素不占布局空间。鼠标点击需要在同一目标内按下和释放，禁用或被裁剪的控件不会触发点击。winit 将鼠标、Tab / Shift+Tab 和 Enter / Space 事件交给该状态机。绑定变化、窗口缩放和 DPI 变化会触发重绘。

原生 GPU 路径目前在 macOS / Metal 验证。离屏 GPU 测试需要适用的图形适配器和支持中文的系统字体，需显式运行。单行文本输入已接入 IME 预编辑和提交。
