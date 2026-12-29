show-characters = 显示字符数
insert-image = 插入图片…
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
