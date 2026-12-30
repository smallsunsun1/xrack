show-characters = 显示字符数
insert-image = 插入图片…
insert-inline-image = 行内图片…
image-description = 图片替代文本
alt-help = 请说明图片传达的信息，方便使用屏幕阅读器的人理解。
apply = 应用
cancel = 取消
document = 文档
preview = 文档预览
editing-section = 正在编辑第 { $number } 节
section-label = 第 { $number } 节
edit-section = 编辑第 { $number } 节
image-label = 图片 { $number }
edit-alt = 编辑图片 { $number } 的替代文本
alt-text = 替代文本…
remove = 移除
remove-image = 移除图片 { $number }
edit = 编辑
replace-with = 替换为
open = 打开…
open-document = 打开文档
save-as = 另存为…
save-document = 保存文档
discard = 放弃未保存的修改？
lost = 当前修改将会丢失。
bold = 粗体
italic = 斜体
underline = 下划线
strike = 删除线
mono = 等宽
color = 文字颜色…
reset = 自动颜色
clear = 清除样式
text-color = 文字颜色
undo = 撤销
redo = 重做
find = 查找
find-document = 在文档中查找
find-next = 查找下一个
replace = 替换
replace-all = 全部替换
draft-unsaved = Draft · 未保存
draft-title = Draft · XRack
count-characters = { $count } 个字符
count-words = { $count } 个词
word-goal = { $count } / { $goal } 个词
status = { $state ->
    [ready] 就绪
    [editing] 正在编辑
    [opened] 已打开
    [saved] 已保存
    [exported] 已导出副本
    [undo] 已撤销
    [redo] 已重做
    [not-found] 未找到匹配项
    [match] 已选中匹配项
    [replace-one] 已替换一处
    [replace-all] 已替换 { $count } 处
    [select-first] 请先选中需要设置格式的文字
    [formatted] 已更新选区格式
    [inserted] 已插入图片
    [removed] 已移除图片
    [described] 已更新图片替代文本
   *[other] { $state }
    }

mark-mixed = − { $name }
mark-all = 已应用此格式
mark-some = 仅部分选中文字应用了此格式
link-preview = 链接目标为 { $href }

demo-window = Draft · 实时预览
demo-title = 实时预览
demo-source = 原文
demo-output = 预览
demo-select = 全选
demo-copy = 复制选区
demo-lines = { $count } 行
demo-composing = 正在输入“{ $text }”
demo-target = 已选链接　{ $href }
demo-hint = 在左侧编辑，在右侧选择文字。将鼠标悬停在链接上可查看目标地址。
demo-markdown-source = **沿河散步**

    周六早上 8:30 在公园的 *南门* 集合。沿着旧铁路向下走，就能看见河面。

    记得带上相机，穿一双好走的鞋。最后 500 米是一段碎石路。

    查看[路线图](#map)和[集合地点](#gate)。
demo-html-source =
    <p><b>雨后的栈道</b></p>
    <p>木栈道重新开放了。从观鸟亭旁的<i>东侧小径</i>出发，一直走到小桥。</p>
    <p>日落前的光线最适合拍照，桥边偶尔能看到翠鸟。</p>
    <p><a href="#bridge">查看小桥的位置</a></p>

pad-window = Draft · 富文本便笺
pad-title = 富文本便笺
pad-insert = 插入摘录
pad-copy = 复制
pad-paste = 粘贴
pad-paragraph = 普通段
pad-heading-one = 标题 1
pad-heading-two = 标题 2
pad-left = 左对齐
pad-center = 居中
pad-right = 右对齐
pad-inherit-align = 默认对齐
pad-gap = 段后间距
pad-list-tools = 列表
pad-links = 链接
pad-address = 链接目标
pad-link-hint = https://、mailto: 或 #段落
pad-remove-link = 移除链接
pad-duplicate = 复制到选区后
pad-table = 表格
pad-new-table = 插入 2 × 2
pad-add-row = 加行
pad-drop-row = 删行
pad-add-column = 加列
pad-drop-column = 删列
pad-header = 表头
pad-drop-table = 移除表格
pad-cell = 第 { $row } 行 · 第 { $col } 列
pad-table-hint = 按 Tab 在单元格间移动
pad-table-done = 完成
pad-add-picture = 插入日出插图
pad-picture = 运河日出
pad-paragraph-tools = 段落
pad-bullets = 项目符号
pad-numbers = 编号
pad-tasks = 任务
pad-toggle = 切换完成
pad-outdent = 减少缩进
pad-indent = 增加缩进
pad-unlist = 移除列表
pad-level = 第 { $level } 级 · { $marker }
pad-font = 字体
pad-inherit = 默认字体
pad-body = 正文
pad-size-small = 15 px
pad-size-large = 24 px
pad-size-title = 32 px
pad-superscript = 上标
pad-subscript = 下标
pad-ink = 赭红
pad-ink-description = 将文字设为赭红色
pad-highlight = 高亮
pad-highlight-description = 用黄色高亮显示文字
pad-no-highlight = 取消高亮
pad-selection = 已选文字
pad-insertion = 输入样式
pad-hint = 选中文字来修改格式，也可以先选择样式再输入。此便笺不会保存到文件。
pad-excerpt = <b>观察记录</b>　<i>一只翠鸟从树枝上飞向水面。</i><br>
pad-source =
    <p style="margin-bottom:10px"><span style="font-family:'Microsoft YaHei';font-size:26px"><b>沿着运河，寻找第一束光</b></span></p><p style="margin-bottom:10px">星期六清晨，沿着老电车线往东走。穿过<span style="color:#b3452c"><b>红砖拱门</b></span>，就能看到停在岸边的木船。</p><p style="margin-bottom:10px">我们在 <span style="background-color:#ffeb9d"><b>07:30</b></span> 于<a href="#bridge">石桥北侧</a>集合。带上相机和一壶热茶，沿栈道慢慢走到芦苇荡。</p><p align="center" style="margin-bottom:10px"><i>“太阳从水里升起时，连桥上的影子都染成了金色。”</i></p><p style="margin-bottom:10px"><u>沿岸记录</u>　芦苇荡面积 2.4 km<sup>2</sup>　·　水样 H<sub>2</sub>O　·　表层水温 17 °C</p><ul><li class="checked">查好日出时间</li><li class="unchecked">记得带望远镜和记录本</li></ul>
pad-layout = 排版
pad-typography = 高级字体
pad-justify = 两端对齐
pad-blockquote = 引用
pad-indent-first = 首行缩进
pad-insets = 左右边距
pad-spacing = 1.5 倍行距
pad-shade = 段落底色
pad-rule = 分隔线
pad-letter-gap = 字距
pad-word-gap = 词距
pad-semi = 半粗体
pad-tabular = 等宽数字
pad-no-ligatures = 关闭连字
pad-axes = 字重轴
pad-cells = 单元格
pad-merge-right = 向右合并
pad-merge-down = 向下合并
pad-split = 拆分
pad-fit = 铺满宽度
pad-air = 内边距
pad-edge = 边框
pad-span = 跨 { $rows } 行 { $cols } 列
pad-try-axis = 只有所选字体支持该字重轴时，外观才会改变。
pad-flow-hint = 按 Enter 在单元格内换行，按 Tab 移到下一格。
pad-overline = 上划线
pad-cell-top = 顶端对齐
pad-cell-middle = 垂直居中
pad-cell-bottom = 底端对齐
