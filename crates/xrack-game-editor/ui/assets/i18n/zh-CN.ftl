material = 材质
animation = 动画
particles = 粒子
save = 保存
undo = 撤销
redo = 重做
reload = 重新加载
preview = 预览
pause = 暂停
play = 播放
properties = 属性
scrub = 时间轴
reset = 重置
next-clip = 下一片段
choose-model = 通过 --model 指定预览模型
preset = 下个预设
saved = 已保存
dirty = 已修改
hint = 修改字段并按回车键确认。
discard-title = 放弃修改？
discard-text = 本资源尚未保存的修改会丢失。
show-box = 预览立方体
show-sphere = 预览球体
mat-graph = 材质图
node-palette = 添加节点
node-preview = 单独预览
arrange = 自动布局
wire-guide = 将输出端拖至输入端。点击已连接的输入端可断开连线。
wire-active = 已选择输出 { $id }。点击一个输入端进行连接。
add-color = 颜色
add-mix = 混合
add-multiply = 相乘
add-add = 相加
add-invert = 反相
add-fresnel = 菲涅耳
add-checker = 棋盘格
add-stripes = 条纹
add-emission = 自发光
add-orm = 打包 ORM
add-finish = 表面输出
duplicate = 复制节点
output = 设为输出
unlink = 断开连线
delete = 删除
track-editor = 动画片段与关键帧
next-track = 下一轨道
prev-track = 上一轨道
key-time = 关键帧秒数
apply = 应用
capture = 插入帧
crossfade = 混合至 { $clip }
blend = 混合
loop = 循环
step = 阶梯
linear = 线性
smooth = 平滑
clear-track = 重置轨道
set-cue = 设置动作标记
layer-index = 发射器 { $index } / { $count }   ›
add-layer = 添加发射器
slopes = { $axis } 轴  ·  入切线 / 出切线（每秒）
incoming = 入切线
outgoing = 出切线
set-slopes = 应用切线
auto-slopes = 自动切线
sibling-image = 选择材质所在目录的 PNG 文件
png-filter = PNG 图片 (*.png)
texture = 纹理
normal = 法线
extract = 提取函数
insert-fn = 插入函数
wrap-fn = 包装节点
function-filter = 材质函数 (*.xrmaterial)
mix-title = 音频混音器
mix-music = 音乐
mix-dialogue = 对话
mix-fx = 音效
mix-ambient = 环境
mix-cut = 增益衰减 { $percent }%
mix-bounce = 导出 WAV
mix-wav = 波形音频 (*.wav)
mix-mute = 静音
mix-unmute = 取消静音
mix-wet = 已启用效果
mix-dry = 旁通效果
mix-duck = 音乐闪避
mix-guide = 参考音调 · 峰值和均方根电平
mix-add = 加载 WAV
mix-attach = 当前总线无输入
mix-loading = 正在处理 WAV…
mix-summary = { $count } 路输入   ·   { $ms } 毫秒
mix-clear = 清除
mix-solo = 独奏
mix-position = 空间声
mix-stereo = 立体声
mix-pan = 声像 { $value }%
mix-distance = 距离 { $value } 米
mix-blocked = 遮挡 { $value }%
mix-input-hint = 选中总线后可加载 WAV。长音轨使用临时磁盘缓存，输入仅用于本次会话。
mix-stereo-hint = 立体声保留双声道。选择空间声可在 40 米范围内定位合并后的单声道音源。
mix-listen = 试听
mix-stop = 停止
mix-repeat = 循环

fx-title = XRack 创作台
fx-fx = 特效
fx-rig = 骨骼与形变
fx-map = 地图
fx-open = 打开
fx-output = 导出
fx-group = 子图
fx-views = 预览
fx-preview = 视口
fx-live = 画布
fx-world = 三维
fx-nodes = 特效图
fx-stats = 模拟
fx-entities = 发射器
fx-layers = 图层
fx-data = 属性
fx-node = 节点
fx-debug = 追踪
fx-timeline = 时间轴
fx-marks = 撞击暂停
fx-slot = 粒子
fx-brush = 画笔
fx-shape = 形变
fx-weights = 权重
fx-mesh = 网格
fx-reload = 重新导入
fx-paint = 绘制
fx-erase = 擦除
fx-break = 破碎
fx-reveal = 烘焙光照
fx-light = 光照
fx-bake = 序列图
fx-cache = 缓存
fx-routing = 事件连接
fx-listen = 输入
fx-screen = 场景
fx-sheet = 图集
fx-lifetime = 生命周期
fx-previous = 上一帧
fx-following = 下一帧
fx-tools = 工具
fx-add = 插入
fx-remove = 移除
fx-source = 源文件
fx-parameter = 参数
fx-solo = 独显
fx-switch = 切换示例
fx-exported = 已导出
fx-choose = 选择文件
fx-flow = 流场
fx-image = 精灵图集
fx-example = 示例
fx-start = 重新播放
fx-focus = 聚焦
fx-enter = 修改数值并按回车确认。
fx-titlegraph = 节点图
fx-fxfilter = 创作资源 (*.xrvfx *.psd *.psb *.aseprite *.ase *.png *.tmj *.tmx *.xreffect *.xrsprite *.xratlas *.xrworld *.xrwater *.xrstage *.xrskill)

fx-reset-brush = 重置画笔

fx-gi = 实时间接光

fx-sheetfilter = 特效序列图 (*.xratlas)

fx-other-language = English

fx-outfit = 换装

fx-tool-caption = { $code ->
    [stage-motion] 复制动作输入
    [stage-channel] 切换入口
    [stage-fork] 独立副本
    [stage-resume] 恢复控制
    [stage-owners] 技能引用者
    [stage-animate] 播放动作
    [map-collider] 绘制碰撞
    [map-apply-collider] 应用轮廓
    [map-reset-collider] 重置轮廓
    [stage-fire] 火焰
    [stage-ripple] 浪花
    [stage-entry] 入水
    [stage-fracture] 精灵破碎
    [stage-reflect] 反射水面
    [stage-copy] 复制实例
    [stage-delete] 移除实例
    [stage-event] 新增事件
    [stage-camera-key] 镜头关键帧
    [stage-delete-key] 删除事件
    [liquid-planar] 二维水箱
    [liquid-space] 三维水池
    [liquid-shore] 浅水岸线
    [liquid-inject] 激起水花
    [liquid-mark] 显示泡沫
    [liquid-clear] 移除扰动
    [op-lookup] 采样 { $name }
    [op-formula] { $name }
    [skin-contour] 手绘投影
    [skin-finish] 应用投影
    [skin-reset-outline] 重置投影
    [skin-material] 材质
    [map-bake-region] 烘焙当前分区
    [obj-move] 选择对象
    [obj-box] 矩形区域
    [obj-line] 巡逻路径
    [obj-trigger] 多边形区域
    [obj-tile] 图块对象
    [obj-save] 完成路径
    [obj-delete] 删除对象
    [auto-match] 地形规则
    [skin-pose] 姿态帧
    [skin-child] 绘制子骨骼
    [skin-root] 绘制根骨骼
    [skin-smooth] 平滑权重
    [skin-bind-area] 局部重新绑定
    [skin-mirror] 镜像分支
    [skin-remove] 移除末端骨骼
    [skin-goal] IK 目标
    [skin-spring] 弹簧
    [skin-states] 动作状态图
    [skin-cues] 事件轨道
    [map-lamp] 布置灯光
    [map-unlight] 删除灯光
    [map-copy] 截取笔刷
    [map-paste] 绘制图案
    [map-discard] 删除笔刷
    [skin-paint] 增加权重
    [skin-subtract] 擦除权重
    [skin-sculpt] 雕刻形态
    [skin-pivot] 设置锚点
    [skin-grid] 网格绑定
    [skin-alpha] 按轮廓绑定
    [skin-motion] 动作预览
    [skin-solo] 独显图层
    [skin-lock] 锁定关节
    [skin-wear] 切换装扮
    [skin-fit] 绑定配饰
    [map-stamp] 绘制
    [map-erase] 擦除
    [map-split] 破碎
    [map-fill] 填充
    [map-pan] 平移
    [map-rotate] 旋转
    [map-mirror] 镜像
    [map-new] 新建样条
    [map-apply] 应用条带
    [map-close] 闭合并填充
    [map-remove] 删除控制点
    [map-cancel] 取消样条
    [map-delete] 删除样条
    [op-curve] 曲线
    [op-value] 常量
    [op-add] 加法
    [op-multiply] 乘法
    [op-mix] 插值
    [op-subtract] 减法
    [op-sin] 正弦
    [op-cos] 余弦
    [op-saturate] 限制范围
    [op-curl] 旋度噪声
    [op-normalize] 归一化
    [op-greater] 比较
    [op-select] 选择
    [op-swizzle] 分量重排
    [op-min] 最小值
    [op-max] 最大值
    [op-dot] 点积
    [op-cross] 叉积
    [op-abs] 绝对值
    [op-kill] 销毁粒子
    [op-store] 写入 { $name }
    [op-signal] 发送 { $name }
    [op-field] 采样 { $name }
    [op-call] { $name }
   *[other] { $name }
    }
fx-tool-explain = { $code ->
    [stage-motion] 从骨骼与形变复制按帧记录
    [stage-channel] 按声明切换触发通道
    [stage-fork] 仅为当前实例复制技能
    [stage-resume] 淡出后恢复原动作控制器
    [stage-owners] 切换场景与角色预览
    [stage-animate] 在此处加入动作覆盖
    [map-collider] 从任一图块开始点击
    [map-apply-collider] 闭合并更新所有同类图块
    [map-reset-collider] 使用默认网格形状
    [stage-fire] 带场景光源的火焰
    [stage-ripple] 生成波浪和水面倒影
    [stage-entry] 水花与水面扰动同步
    [stage-fracture] 将选中道具打散为碎片
    [stage-reflect] 为场景加入浅水模拟
    [stage-copy] 复用角色和绑定的技能
    [stage-delete] 移除所选实例及其关联项
    [stage-event] 在当前帧触发特效
    [stage-camera-key] 从当前帧开始镜头偏移
    [stage-delete-key] 删除当前技能的选中关键帧
    [liquid-planar] 平面粒子与网格求解
    [liquid-space] 三维自由液面
    [liquid-shore] 变水深与波浪传播
    [liquid-inject] 在画布点击加入扰动
    [liquid-mark] 查看水滴和泡沫
    [liquid-clear] 保留水体初始状态
    [op-lookup] 数据表或矩阵
    [op-formula] 自定义表达式
    [skin-contour] 在图层上点击添加顶点
    [skin-finish] 闭合并预览投影
    [skin-reset-outline] 恢复网格轮廓
    [skin-material] 设置贴图和动态阴影
    [map-bake-region] 保留其他区域的光照页
    [obj-move] 拖动标记或形状
    [obj-box] 拖出矩形触发区
    [obj-line] 按顺序放置路径点
    [obj-trigger] 点击设置各顶点
    [obj-tile] 放置当前图块
    [obj-save] 保存对象形状
    [obj-delete] 或放弃绘制中的路径
    [auto-match] 按邻居匹配所选笔刷
    [skin-pose] 拖动关节设置关键帧
    [skin-child] 从根部拖到末端
    [skin-root] 拖动建立独立分支
    [skin-smooth] 保留锁定关节的权重
    [skin-bind-area] 重算笔刷内的权重
    [skin-mirror] 对称复制关节和动画
    [skin-remove] 将权重转给父关节
    [skin-goal] 拖动设置末端目标
    [skin-spring] 启用或移除次级运动
    [skin-states] 创建并预览状态过渡
    [skin-cues] 编辑当前帧的事件
    [map-lamp] 点击放置或拖动灯光
    [map-unlight] 移除选中的灯光
    [map-copy] 拖选图块区域
    [map-paste] 使用已选的笔刷
    [map-discard] 移除选中的图案
    [skin-paint] 涂抹当前关节的权重
    [skin-subtract] 将权重分给其他关节
    [skin-sculpt] 拖动网格变形
    [skin-pivot] 选择旋转和缩放中心
    [skin-grid] 自动生成骨骼链和权重
    [skin-alpha] 沿不透明区域生成网格
    [skin-motion] 开关骨骼动画
    [skin-solo] 只显示当前图层
    [skin-lock] 保护已绘制的权重
    [skin-wear] 换到下一个装扮
    [skin-fit] 将其他图层绑定到插槽
    [map-stamp] 绘制选中的图块
    [map-erase] 清除图块
    [map-split] 打碎为独立刚体
    [map-fill] 填充可见的连通区域
    [map-pan] 拖动视图
    [map-rotate] 将笔刷转一个角度
    [map-mirror] 翻转笔刷
    [map-new] 拖动控制切线
    [map-apply] 生成开放路径
    [map-close] 生成封闭地形
    [map-remove] 删除选中的点
    [map-cancel] 放弃当前草稿
    [map-delete] 移除选中地形
   *[other] { $count } 个输入接口
    }
fx-property = { $code ->
    [states-groups] 状态层级
    [states-regions] 并行状态机
    [light-ambient] 环境光颜色
    [light-position] 灯光位置
    [light-color] 线性 RGB
    [light-power] 强度
    [light-radius] 照射范围
    [light-height] 高度
    [light-softness] 阴影软度
    [light-shadow] 投射阴影
    [light-mask] 灯光通道
    [light-blend] 混合方式
    [light-shape] 灯光形状
    [stamp-name] 笔刷名称
    [stamp-holes] 复制空白格
    [view-scale] 视图缩放
    [view-pan] 视图偏移  /  像素
    [chain-count] 关节数量
    [chain-solver] 求解器  /  Limb、Fabrik、Ccd
    [chain-at] 目标位置
    [chain-pole] 弯曲参考点
    [chain-weight] IK 权重
    [chain-goals] 所有 IK 约束
    [chain-springs] 弹簧参数
    [chain-transfer] 复用动作，输入 .xrsprite 路径
    [states-name] 当前状态名
    [states-start] 初始状态
    [states-key] 混合参数
    [states-line] 动作和阈值
    [states-route] 触发后切换到
    [states-links] 状态过渡条件
    [states-data] 完整状态图
    [states-parameters] 预览参数
    [cue-sound] 播放声音
    [cue-effect] 触发特效
    [cue-hit] 攻击判定
    [cue-foot] 脚步接触
    [cue-signal] 发送信号
    [cue-all] 动作事件列表
    [object-id] 对象编号
    [object-name] 名称
    [object-class] 对象类
    [object-visible] 可见
    [object-at] 坐标
    [object-size] 尺寸
    [object-rotation] 旋转角度
    [object-shape] 几何形状
    [object-data] 自定义属性
    [tile-group] 相连地形组
    [tile-rules] 地形规则
    [path-details] 沿线装饰与转角
    [live-weight] 实时间接光权重
    [mat-asset] 共享材质  /  .xrm2d
    [mat-normal] 法线贴图
    [mat-orm] 遮蔽、粗糙度、金属、高度
    [mat-emission] 自发光贴图
    [mat-opacity] 透明度贴图
    [mat-tint] 线性颜色
    [mat-radiance] 自发光强度
    [mat-depth] 视差偏移  /  像素
    [mat-metal] 金属度
    [mat-roughness] 粗糙度
    [mat-receive] 接收光照通道
    [mat-cast] 投影通道
    [mat-shadow] 阴影不透明度
    [mat-cutoff] 透明度阈值
    [annotation] 节点注释
    [node-group] 节点分组
    [preview-event] 预览事件
    [event-names] 可用事件
    [event-position] 触发位置 (XYZ)
    [event-velocity] 速度 (XYZ)
    [event-normal] 接触法线
    [event-impact] 撞击强度
    [states-axis] 纵轴参数
    [states-sync] 同步参考动作
    [states-clip] 当前采样点动作
    [states-layer] 所选关节的动作
    [states-overlays] 遮罩动作层
    [states-transition-priority] 过渡优先级
    [states-transition-ms] 过渡时长 / 毫秒
    [states-transition-mode] 打断策略
    [states-transition-ease] 过渡曲线
    [states-condition] 过渡条件
    [mat-smooth] 平滑采样
    [mat-source] 投影轮廓来源
    [mat-outline] 投影轮廓
    [mat-dissolve] 溶解比例
    [mat-rim] 溶解发光边缘
    [mat-blend] 表面混合
    [mat-water] 水面响应
    [canvas-plane] 绘制层
    [canvas-order] 层内顺序
    [canvas-mask] 精灵遮罩
    [halo-enabled] 光晕
    [lamp-enabled] 照亮场景
    [lamp-setup] 场景光源参数
    [platform-one-way] 单向平台
    [platform-travel] 往返位移 / 像素
    [platform-period] 往返周期 / 毫秒
    [platform-conveyor] 传送带 / 像素每秒
    [tile-contours] 图块碰撞轮廓
    [stage-file] 放置外部资源
    [stage-item] 按名称选择
    [stage-filter] 筛选资源、实例、标记或绑定
    [marker-foot] 脚步 · { $label }
    [marker-effect] 特效 · { $label }
    [marker-sound] 音效 · { $label }
    [marker-hit] 命中 · { $label }
    [marker-signal] 信号 · { $label }
    [stage-duration] 时长 / 帧
    [stage-camera] 相机中心 / 像素
    [stage-view] 视口尺寸
    [stage-ambient] 环境光 RGB
    [stage-map] 地图 .xrworld
    [stage-water] 水体与倒影
    [stage-bg] 背景 PNG
    [stage-gravity] 重力 / 像素每秒²
    [stage-scale] 每米像素数
    [stage-casts] 全部技能实例
    [stage-actors] 全部角色
    [actor-id] 角色名称
    [actor-at] 世界坐标 / 像素
    [actor-scale] 局部缩放
    [actor-angle] 旋转 / 度
    [actor-layer] 排序层
    [actor-order] 层内顺序
    [actor-atlas] 外部图集
    [actor-sequence] 动画序列
    [actor-frame] 静态精灵
    [actor-clip] 初始动作
    [actor-outfit] 装扮
    [actor-path] 移动关键帧
    [actor-tint] 颜色
    [actor-mask] 受光通道
    [actor-cast] 投影通道
    [actor-clip-mask] 遮罩
    [cast-id] 实例名称
    [cast-asset] 技能资源
    [cast-owner] 关联角色
    [cast-socket] 骨骼或挂点
    [cast-start] 起始帧
    [cast-offset] 局部偏移 / 像素
    [cast-target] 世界坐标目标
    [cast-tint] 实例颜色
    [cast-critical] 保护关键技能
    [cast-parameters] 实例参数
    [skill-cues] 共享时间轴
    [skill-action] 选中事件
    [skill-bindings] 场景数据绑定
    [skill-parameter] 共享参数
    [skill-class] 质量分级文件
    [skill-graph] 共享特效图
    [cast-local] 跟随挂点移动
    [tile-material] 导入 .xrm2d，留空清除
    [actor-controller] 动作输入轨道
    [cast-event] 事件入口
    [cast-layer] 碰撞层 · null 自动选择
    [cast-options] 可选事件
    [skill-motion] 动作片段
    [skill-end] 结束 · Auto / Return / Hold / Loop
    [skill-fade-in] 淡入毫秒
    [skill-fade-out] 淡出毫秒
    [skill-priority] 打断优先级
    [skill-mask] 关节分支根节点
    [stage-path] 镜头路径
    [stage-streaming] 额外镜头和预取
    [event-unused] 尚未读取的事件字段
    [preview-scale] 每单位像素数
    [imports] 共享模块
    [instantiate] 发射器  /  路径=名称
    [preset] 应用参数预设
    [types] 参数类型
    [kernels] 计算表达式
    [tables] 矩阵、纹理和缓冲区
    [passes] 模拟阶段
    [first-row] 起始粒子槽
    [attribute-column] 属性列
    [particle-surface] 粒子材质操作
    [layer-soft_depth] 深度交界羽化
    [liquid-radius] 扰动半径  /  米
    [liquid-spray] 扰动强度
    [liquid-ior] 折射率
    [liquid-tint] 水体颜色
    [liquid-rough] 粗糙度
    [liquid-light] 透射率
    [liquid-level] 液面密度阈值
    [liquid-cues] 定时扰动
    [liquid-flip] FLIP 权重
    [liquid-solve] 压力迭代次数
    [liquid-body] 障碍物
    [liquid-fill] 初始注水区
    [liquid-pool] 水箱参数
    [liquid-gravity] 重力加速度
    [liquid-drag] 水底摩擦
    [motion-name] 动作名称
    [motion-angle] 旋转角度  /  度
    [motion-offset] 关节偏移  /  像素
    [motion-scale] 缩放
    [motion-ease] 插值  /  Linear、Smooth 或 Hold
    [motion-shape] 变形权重，留空删除关键帧
    [motion-duration] 时长  /  毫秒
    [motion-loop] 循环
    [motion-clip] 选择已有动作
    [radius] 笔刷半径  /  像素
    [strength] 强度
    [name] 变形目标
    [weight] 变形权重
    [joint-name] 关节名称
    [joint-rest] 绑定偏移
    [parent] 父关节编号或 null
    [tip] 末端坐标
    [pivot] 锚点或 null
    [sockets] 插槽坐标
    [outfit] 当前装扮
    [wardrobe] 配饰插槽与装扮
    [atlas] 图集边长  /  像素
    [collision] 自动提取透明度轮廓
    [brush] 图块编号
    [zoom] 缩放
    [center] 视图中心
    [hp] 耐久度
    [solid] 阻挡移动
    [occlude] 投射阴影
    [action] 破坏事件
    [sound] 破碎音效
    [path-at] 位置
    [path-in] 入切线
    [path-out] 出切线
    [path-period] 贴图重复距离
    [path-tolerance] 曲线容差
    [path-solid] 实体边界
    [path-shadow] 投射阴影
    [brush-radius] 流场笔刷半径  /  像素
    [brush-force] 加速度
    [graph-channels] 命名通道
    [graph-payloads] 消息字段类型
    [graph-links] 事件连线
    [graph-parameters] 参数默认值
    [graph-attributes] 自定义属性
    [graph-frequency] 模拟频率  /  Hz
    [graph-seed] 随机种子
    [graph-event_capacity] 事件容量
    [graph-colliders] 碰撞形状
    [node-kind] 节点定义
    [layer-rate] 每秒发射数
    [layer-burst] 初始爆发数
    [layer-lifetime] 生命周期  /  秒
    [layer-capacity] 粒子容量
    [layer-name] 发射器名称
    [layer-enabled] 启用
    [layer-delay] 延迟步数
    [layer-duration] 持续步数
    [layer-priority] 优先级
    [layer-minimum_quality] 最低画质
    [layer-near] 近端距离
    [layer-far] 远端距离
    [layer-position] 初始位置
    [layer-velocity] 初速度
    [layer-spread] 速度随机范围
    [layer-gravity] 重力加速度
    [layer-color] 颜色
    [layer-size] 直径
    [layer-collision] 碰撞响应
    [layer-outputs] 渲染输出
    [link-count] 每次事件生成粒子数
    [link-velocity] 继承速度
    [link-normal_speed] 法向速度
    [link-tint] 继承颜色
    [link-inherit] 继承属性
    [input-value] 输入 { $index }
    [input-binding] 输入 { $index } 绑定
    [key-time] 关键帧 { $index }  ·  时间
    [key-value] 关键帧 { $index }  ·  向量值
    [key-incoming] 关键帧 { $index }  ·  入斜率
    [key-outgoing] 关键帧 { $index }  ·  出斜率
    [key-hold] 关键帧 { $index }  ·  保持
    [graph-medium-grid] 流体网格
    [graph-medium-jets] 喷射源
    [graph-medium-emitters] 粒子耦合
    [graph-medium-iterations] 压力迭代次数
    [graph-medium-wind] 风速
    [graph-medium-buoyancy] 浮力
    [graph-medium-dissipation] 耗散率
    [graph-medium-cooling] 冷却率
    [graph-medium-drag] 阻尼
    [graph-medium-ignition] 点火温度
    [graph-medium-reaction] 反应速率
    [graph-medium-heat_yield] 放热量
    [graph-medium-soot_yield] 烟尘产量
    [graph-medium-speed_limit] 速度上限
    [graph-medium-confinement] 涡量约束
    [graph-medium-turbulence] 湍流强度
    [graph-medium-wave_number] 空间波数
    [graph-medium-optics] 光学参数
   *[other] { $label }
    }
fx-guide-rig = 选择关节，在网格上涂抹权重。关闭动作预览即可检查绑定姿势。
fx-guide-map = 选择“破碎”后点击木箱。使用绘制或撤销可以恢复地形。
fx-guide-fx = 选择节点开始编辑。拖动输出连线，点击已连接的输入可断开。
fx-guide-marks = 已选择输出 #{ $pin }，点击输入进行连接。
fx-guide-events = 将输出拖到事件接口，在属性面板中设置触发信号和发射数量。
fx-guide-node = 拖动标题可以移动节点。选择左侧工具后，点击“插入”添加节点。
fx-guide-weight = 选择关节以绘制权重，或拖动网格编辑变形。每次撤销还原一笔。
fx-guide-fill = 选中下方图块，在视图中绘制。破碎会触发粒子特效并产生刚体碎片。
fx-rig-document = { $file }   /   蒙皮
fx-rig-scope = 骨骼   /   绑定姿势
fx-map-scope = 图块   /   { $count }°
fx-rig-subject = 关节 { $number }   ·   { $name }
fx-map-subject = 图块 #{ $number }   ·   { $name }
fx-skin-kind = 蒙皮
fx-raster-kind = 像素层

fx-motion-toggle = 动作帧
fx-motion-prep = 选择关节，在画布里拖动旋转，或在右侧输入数值。金色标记表示关节关键帧。
fx-motion-key = 加帧
fx-motion-drop = 删帧
fx-motion-new = 新建动作
fx-motion-delete = 删除动作
fx-motion-scope = 动作   /   { $clip }
fx-motion-keys = 关节 { $index }   /   { $count } 帧

fx-onion = 洋葱皮
fx-motion-note = { $clip }   ·   第 { $tick } 步   /   { $zoom }%

fx-copy-region = 截取笔刷
fx-stamp-guide = 拖选地图区域创建笔刷，起点即为锚点。点击下方笔刷卡片即可复用。

fx-metric = { $kind ->
    [stage-markers] 第 { $a } 帧   ·   { $b }   ·   { $c }
    [stage-count] { $a } 个角色   ·   { $b } 个技能实例
    [stage-rate] 粒子 { $a }   ·   水面扰动 { $b }
    [stage-deps] 外部资源 { $a }   ·   场景绑定 { $b }
    [reload-art] 已重载贴图 { $a }   ·   网格 { $b }
    [pool] 存活 { $a } / { $b }   ·   发射器 { $c }
    [traffic] 生成 { $a }   ·   撞击 { $b }   ·   事件 { $c }
    [fluid] { $a } × { $b } × { $c }   /   烟雾
    [memory] { $a } MiB   /   拖尾采样 { $b }
    [drag] 拖动绘制流场，点击可擦除。
    [inject] 点击注入燃料和热量
    [trigger] 点击触发爆发   ·   实时粒子
    [timeline] 画布与三维视图使用同一时钟
    [holes] 丢失 { $a }   ·   拒绝 { $b }   ·   无效 { $c }
    [joints] 关节 { $a }   ·   顶点 { $b }
    [skin] 变形目标 { $a }   ·   三角形 { $b }
    [layers] 图层 { $a }   ·   图像 { $b }
    [bind] 选择网格绑定后绘制权重
    [state-time] { $a }   ·   状态时间 { $b } 毫秒   ·   最近提示 { $c }
    [contour-points] 轮廓草稿   ·   { $a } 个顶点   ·   撤销可移除末点
    [shadow-mode] { $a }   ·   受光掩码 { $b }   ·   投影掩码 { $c }
    [frame] 第 { $a } 帧   /   共 { $b } 帧
    [brush] 笔刷   ·   { $a } 像素   /   { $b }%   ·   { $c }
    [water-stats] 扰动 { $a }  ·  时长 { $b } 帧
    [water-click] 在画布点击可激起水花
    [water-pick] 点击水面或河床可添加扰动
    [water-volume] 水量   { $a } m³
    [water-load] 样本 { $a }   ·   子步 { $b }
    [water-speed] 波速 { $a } m/s
    [water-div] 投影后散度 { $a }
    [warnings] 导入警告 { $a }
    [world] 图块 { $a }   /   分块 { $b }
    [stamp] { $a }   ·   笔刷 { $b }   /   { $c }×
    [stage-pieces] 碎片 { $a }   ·   接触点 { $b }   ·   入水 { $c }
    [pieces] 碎片 { $a }   ·   接触 { $b }
    [lamps] 光源 { $a }   ·   边界 { $b }
    [sheet] 烘焙预览   ·   点击图集回到实时模拟
    [atlas] 帧数 { $a }   /   纹理页 { $b }
    [tick] 源时间步 { $a }
    [fracture] 切面材质   ·   刚体碎片   ·   撞击事件
    [save] 已保存 { $a }
    [export] 已导出 { $a }
    [cache] 已记录 { $a }
    [breakpoint] 在第 { $a } 步断点暂停
    [play] 播放中 { $a }
    [direct] 直接光照
    [diffuse] 实时间接光和环境光遮蔽
    [dynamic] 仅显示动态灯光
    [baked] 已按当前姿势烘焙六次漫反射及环境光遮蔽
    [reload] 保留 { $a } 项修改   ·   缩放 { $b }   ·   移除 { $c }
   *[other] { $a }
    }

fx-place-lamp = 布置灯光
fx-place-note = 单击画布放置灯光，拖动中心移动光源。右侧可以设置形状和阴影。
fx-unbake = 移除烘焙

fx-lamp-collection = 场景灯光
fx-lamp-subject = { $shape ->
    [point] 点光源 { $number }
    [spot] 聚光灯 { $number }
    [freeform] 自由形状光 { $number }
    [sprite] 投影光 { $number }
    [sun] 平行光 { $number }
   *[other] 环境光
    }

fx-refresh-art = 重载素材

fx-search = 搜索节点
fx-multi = 多选
fx-related = 选择整组
fx-duplicate = 复制
fx-library = 模块库
fx-attach-module = 引用模块
fx-export-module = 导出模块

fx-table = 粒子属性表
fx-single = 单粒子追踪
fx-pin-frame = 以当前帧为对照

water-title = 水体
water-start = 回到开头
water-solvers = 求解器

water-order = 每个子步都按上图顺序求解。拖动时间轴可以回放扰动。
water-workspace = 点击预览区添加扰动，调整压力或水面材质后可以导出水体场景。
water-step = { $code ->
    [particles] 粒子传输
    [grid] MAC 交错网格
    [pressure] 压力投影
    [surface] 液面重建
    [bed] 河床地形
    [flux] 界面通量
    [gravity] 重力与摩擦
    [wave] 波面重建
   *[other] { $code }
}

fx-trigger-event = 触发

fx-eight-directions = 八方向混合
fx-blend-samples = 混合采样点
fx-blend-guide = { $clip }  ·  拖动采样点调整位置，拖动空白区域预览动作。

stage-title = 场景装配
stage-place = 放入资源
stage-filter-files = 场景资源 (*.xratlas *.xrworld *.xrwater *.xrvfx *.xrskill *.png)
stage-drop = 将地图、图集、特效或技能拖到此处
stage-guide = 拖动演员调整位置，选中技能后点击画布设置目标，拖动时间轴事件可调整所有共用此技能的实例。
stage-open-take = 打开录制
stage-cache = 录制场景
stage-unfreeze = 实时模拟
stage-freeze = 烘焙回放
stage-sequence = 技能时间轴
stage-actions = 角色与特效
stage-save = 导出场景
stage-duplicate = 复制实例
stage-use = 新增事件
stage-desktop = 桌面
stage-compute = 移动 GPU
stage-cpu = 移动 CPU
stage-help = 可直接拖入外部资源，保存后写入场景和已编辑的技能。
stage-summary = 预览与回放使用同一份模拟数据

stage-apply = 绑定
stage-reset-value = 默认值
stage-port = 输入 · { $name }
stage-prompt = 来源 · { $name }
stage-take-hint = 已录制水体与碰撞。需要改变游戏输入时，请切回实时模拟。
stage-binding-source = { $name ->
    [Time] 相对时间
    [Velocity] 挂点速度
    [RelativeVelocity] 相对速度
    [ContactPoint] 接触位置
    [SurfaceId] 表面编号
    [Normal] 表面法线
    [Socket] 骨骼或挂点
    [Target] 撞击目标
    [Material] 地表编号
    [SplinePoint] 样条位置
    [SplineDirection] 样条切线
    [WaterDepth] 水深
    [WaterLevel] 水面高度
   *[other] 常量
    }

stage-owner-heading = 选择共享技能的预览场景
stage-owner-description = 选择场景和技能实例。若只修改当前角色，可在工具中选择「独立副本」。
stage-owner-pick = 打开实例
stage-event-add = 新增 · { $name }

work-title = 制作工具
work-open = 打开制作工具
work-batch = 批量编辑
work-assets = 项目资源
work-motion = 动画调试
work-groups = 节点组合
work-space = 空间绑定
work-monitor = 特效诊断
work-export = 导出报告
work-close = 返回编辑
work-folder = 选择项目目录
work-loading = 正在建立资源索引…
work-search = 按名称、路径或值筛选
work-run = 播放至下一断点
work-list = 载入选集
work-copy = 连同依赖复制
work-destination = 选择新资源目录的上级文件夹
work-cancel = 取消复制
work-progress = 正在复制项目资源   { $done } / { $count }
work-tree = 选取上游节点
work-all = 全选筛选结果
work-none = 清空
work-prev = 上一页
work-next = 下一页
work-pages = 第 { $page } / { $pages } 页
work-count = 筛选结果 { $shown }   /   共 { $total } 项
work-marked = 已选 { $count } 项
work-no-match = 未找到匹配项，试试缩短或清空搜索条件。
work-disk = 索引反映磁盘中已保存的资源。保存后可增量刷新，也可完整重读所有清单。
work-time = 帧 { $tick }    ·    { $start } – { $end }
work-help = { $tab ->
    [0] 勾选多行，选择属性并输入新值。先预览逐项差异，再一次性应用。
    [1] 从资源追溯使用者，查看依赖链，或直接打开支持的工作文档。
    [2] 选择关节并采集一段动作，可以跳转到状态切换和事件，也可固定姿势进行对照。
    [3] 勾选相连的表达式，单击结果行指定输出。已被其他分支使用的节点会保留在上层。
    [4] 选择有类型的输入，切换采样方式并检查范围，再绑定到技能。默认只改当前实例。
    [5] 采集时间区间，按异常、峰值或事件数排序，追到具体发射器和首次异常帧。
   *[other] —
    }
work-foot = { $tab ->
    [0] 输入新值将更新预览设置。移动角色会同时移动路径上的全部关键点。一次撤销可回退整批修改。
    [1] ↑ 直接使用者    ↓ 直接依赖    ·    再点一次关系筛选按钮即可返回项目列表。
    [2] 曲线表示关节角度，橙色标记表示断点。单击时间轴定位，固定姿势后可查看位移与角度差。
    [3] 填写引脚名可公开当前输入或重命名参数。展开只影响当前调用。单击页名按钮切换非空图页。
    [4] 距离单位为画布像素。实时探针使用当前姿势，录像读数来自到达当前帧的那次模拟。
    [5] CPU 模拟统计。曲线显示存活粒子数，橙色标记表示生成受阻、事件丢失、数据无效或使用了默认值。
   *[other] —
    }
work-empty = { $tab ->
    [0] 此分类中没有可编辑项。可以在角色与技能实例间切换。
    [1] 请选择项目目录，或切换资源筛选条件。
    [2] 请先选择已绑定骨骼的精灵图层、带动画角色的场景，或切换断点类型。
    [3] 当前页没有表达式。请切换图页，或在节点编辑区添加节点。
    [4] 当前场景没有匹配的输入。请为特效图添加有类型的参数，或为技能增加带字段的事件。
    [5] 当前视图中没有系统。请切换筛选条件，或向场景添加技能实例。
   *[other] —
    }
work-column = { $tab ->
    [1] 使用者  /  依赖  /  大小
    [2] 断点
    [4] 输入类型
    [5] 当前或峰值  /  容量
   *[other] { "" }
    }
work-message = { $code ->
    [recipe-opened] 已打开预设库。
    [recipe-stored] 预设已保存到库。
    [fx-applied] 效果已应用。撤销会恢复之前的节点图和布局。
    [disk-ready] 写入前请核对目标目录和变更。完整文件列表可导出查看。
    [disk-saved] 文件已写入。编辑受影响的文档前请重新打开。可撤销最近一次写入。
    [disk-undone] 已撤销最近一次文件变更。
    [motion-updated] 动作已写入当前文档，可撤销。
    [armed] 选中接收节点和输入后点“连接到此输入”。在原节点点击可取消连线。
    [streamed] 已在当前帧写入数据，之前的取值保留在记录中。
    [restored] 已载入保存的资源选集。
    [copied] 已将选集和索引中的依赖复制到新目录。
    [cancelled] 已取消复制并清理本次未完成的文件。
    [original] 画面显示修改前的版本，列表保留待应用的变更。
    [review] 请核对修改前后的值，当前仍为预览。
    [applied] 已应用到当前文档。确认后可返回编辑区保存。
    [history] 已刷新历史状态，请核对当前结果。
    [exported] 报告已保存。
   *[other] —
    }
work-label = { $code ->
    [compute-time] 按模拟耗时
    [draw-time] 按绘制耗时
    [residency] 按显存占用
    [collection] 当前选集
    [documents] 创作文档
    [systems] 全部系统
    [all] 全部文件
    [broken] 仅看异常
    [roots] 无直接使用者
    [largest] 按大小排序
    [popular] 按引用数量排序
    [used-by] 使用者  /  返回列表
    [deps] 依赖  /  返回列表
    [actors] 角色
    [casts] 技能实例
    [move] 移动
    [scale] 缩放
    [angle] 旋转
    [plane] 绘制层
    [order] 绘制顺序
    [tint] 染色
    [delay] 平移起始帧
    [stagger] 错峰启动
    [follow] 跟随挂点
    [critical] 关键实例
    [visibility] 可见性
    [opacity] 不透明度
    [pivot] 轴心
    [material] 复制当前层材质
    [restore] 恢复源图显示
    [enabled] 启用
    [capacity] 容量
    [rate] 发射速率
    [burst] 爆发数量
    [priority] 优先级
    [start] 平移延时
    [any-stop] 所有断点
    [transition] 状态切换
    [marker] 动画标记
    [action] 技能动作
    [joints] 关节列表
    [stops] 断点列表
    [page] 下一张图页
    [socket] 输入 { $index }
    [private] 仅当前实例
    [shared-skill] 共享技能
    [position] 最近位置
    [centroid] 群体中心
    [velocity] 最近目标速度
    [direction] 指向最近目标
    [distance] 最近距离
    [count] 范围内数量
    [detected] 范围内有目标
    [falloff] 线性衰减
    [severity] 按异常排序
    [peak] 按峰值排序
    [events] 按事件数排序
   *[other] { $code }
    }
work-field = { $code ->
    [recipe-key] 预设名 / 命名空间
    [recipe-seed] 随机种子
    [fix-file] 替换文件的项目相对路径
    [import-project] 目标项目
    [import-folder] 子目录
    [group-key] 分组或并行层名称
    [branch-root] 遮罩根关节（可选）
    [motion-source] 源角色文件
    [motion-layer] 源图层
    [slot-name] 动作槽名称
    [section-clip] 动作片段
    [fn-name] 函数键名
    [data-name] 数据键名
    [coord] 采样坐标 X, Y, Z
    [slot] 粒子槽位（可选）
    [move] 偏移 X, Y（像素）
    [scale] 缩放倍率
    [angle] 旋转增量（度）
    [plane] 绘制层编号
    [order] 顺序增量
    [tint] 线性 R, G, B, A
    [delay] 起始帧增量
    [stagger] 依次追加的间隔帧数
    [follow] 1 跟随挂点，0 保持世界位置
    [critical] 1 关键，0 普通
    [visibility] 1 显示，0 隐藏
    [opacity] 不透明度，0 – 100 %
    [pivot] 归一化轴心 X, Y，取值 0 – 1
    [enabled] 1 启用，0 关闭
    [capacity] 每个发射器的粒子容量
    [rate] 每秒发射的粒子数
    [burst] 首批粒子数
    [priority] 优先级
    [start] 延时增量（帧）
    [range] 起始帧..结束帧（单次最多 3600 帧）
    [name] 新子图名
    [pin] 引脚名
    [radius] 半径（像素）
    [plane-mask] 指定层或 *
   *[other] —
    }
work-action = { $code ->
    [hide-field] 显示调节项
    [generate] 程序化预设
    [fluid] 流体与体积光
    [vary] 生成变体
    [preview-fx] 预览草稿
    [edit-fx] 编辑参数
    [replace-fx] 替换整张图
    [append-fx] 追加至当前图
    [open-recipes] 打开预设库
    [save-recipe] 保存到预设库
    [apply-medium] 应用流体设置
    [plus-jet] 添加流体源
    [plus-lamp] 添加体积光
    [change-integrator] 切换输运算法
    [audit-fluid] 查看 CPU 场数据
    [exchange] 跨项目导入
    [recook] 批量重导入
    [repair] 修复引用
    [catalog] 资源索引
    [check-disk] 预览变更
    [publish-disk] 写入文件
    [undo-disk] 撤销文件变更
    [redo-disk] 重做文件变更
    [clear-draft] 取消预览
    [auto-link] 匹配唯一同名项
    [pair-link] 指定替换路径
    [import-target] 选择目标项目
    [cancel] 取消
    [analyze] 回放跟踪
    [machine] 状态机
    [retarget] 动作重定向
    [sequencer] 动作编排
    [wrap-states] 编为子状态机
    [layer-states] 复制为并行层
    [open-rig] 选择角色
    [inspect-map] 预览映射
    [append-section] 追加片段
    [stop-action] 插入收招
    [apply-motion] 写入文档
    [multi] 多输出提取
    [arm] 选取输出
    [connect] 连接到此输入
    [result] 编辑输出名
    [graph] 图页
    [wgsl] WGSL 函数
    [data] 数据接口
    [install] 写入定义
    [insert-fn] 写入并插入节点
    [new-def] 新建草稿
    [reload-def] 重载定义
    [stream] 发布到当前帧
    [counters] CPU 模拟
    [device] GPU 与显存
    [live] 实时运行
    [freeze] 冻结
    [probe] 推进一帧
    [gpu-pin] 固定显存基线
    [reset-device] 清空采样
    [folder] 选择目录
    [refresh] 增量刷新
    [rescan] 完整重扫
    [impact] 反查使用者
    [dependencies] 查看依赖链
    [open-asset] 打开文档
    [original] 查看原图
    [proposed] 查看改后效果
    [discard] 取消预览
    [invert] 反选筛选结果
    [preview] 预览差异
    [apply] 应用整批修改
    [locate] 返回编辑区定位
    [undo] 撤销
    [redo] 重做
    [none] 清空选择
    [extract] 提取子图
    [enter] 进入子图
    [inline] 展开当前调用
    [back] 返回调用方
    [expose] 公开或重命名引脚
    [bind] 绑定采样
    [target] 中心 · 目标点
    [origin-socket] 中心 · 挂点
    [owner-on] 包含自身
    [owner-off] 排除自身
    [unbind] 重置绑定
    [sample] 定位事件采样帧
    [capture] 采集时间区间
    [previous-stop] 上一个断点
    [next-stop] 下一个断点
    [pin] 固定参考姿势
    [at-pin] 跳转到参考帧
    [peak] 跳转峰值
    [issue] 首次异常
    [up] 返回实例列表
    [drill] 下钻到发射器
    [show-all] 恢复全部显示
    [solo] 单独显示实例
   *[other] —
    }
work-reading = { $code ->
    [lattice] 网格 / 频率
    [integrator] 输运算法
    [jets] 流体源 / 局部灯
    [rays] 视线 / 阴影步数
    [mixing] 黏性 / 扩散
    [pressure] 散度误差
    [flow-max] 峰值速度 / 热量
    [density] 帧 / 网格数 / 烟尘
    [fuel] 燃料总量
    [pattern] 形态 / 密度
    [scale-trails] 缩放 / 拖尾点数
    [spread-speed] 扩散 / 速度 / 扭转
    [recipe-file] 预设库
    [processed] 已暂存文件
    [dependent] 引用方
    [dependency] 依赖
    [replacement] 候选文件
    [sprite-count] 角色工程
    [planned] 待写入
    [committed] 已写入
    [rolled-back] 已撤销
    [writes] 文件数 / 大小
    [create-file] 新增
    [replace-file] 更新
    [reuse-file] 复用
    [report-total] 报告文件总数
    [hierarchy] 分组 / 入口
    [mapped] 已映射关节
    [keys] 关键帧
    [cue-count] 事件数
    [replace-clip] 覆盖片段
    [new-clip] 新增片段
    [skill-users] 受影响的实例
    [section] 动作段
    [stop-slot] 收招
    [montage] 动作槽
    [parallel] 并行状态机
    [armed] 待连接输出
    [primary] 主输出
    [result] 命名输出
    [exposed] 子图输出
    [signature] 引脚类型
    [equations] 指令数
    [compute-time] GPU 模拟
    [draw-time] GPU 绘制
    [residency] 本实例 / 总占用
    [no-timestamps] 无时间戳支持
    [no-device] 尚未驻留
    [buffers] 粒子 / 拖尾 / 事件
    [work-bytes] 工作区 / 数据 / 流体
    [art-bytes] 图像 / 网格
    [readbacks] 样本 / 待读 / 丢弃
    [clock] 已模拟 / 目标
    [slot] 粒子槽位
    [velocity] 速度
    [instant] 本帧存活 / 出生 / 异常
    [bundle] 复制文件数 / 大小
    [copied] 复制到
    [transition] 状态切换
    [interrupted] 混合被打断
    [rule] 触发条件
    [fade] 优先级 / 混合 / 策略
    [root] 项目目录
    [origin] 追踪起点
    [size] 文件数 / 总大小
    [cache] 读取 / 复用 / 跳过
    [issues] 受影响文件数
    [problem] 请检查
    [format] 格式 / 大小
    [used-by] 直接使用者
    [deps] 直接依赖
    [parent] 使用者
    [child] 依赖
    [selected] 已选
    [available] 可选数量
    [source] 来源
    [socket] 输入
    [pins] 子图输入数
    [shared] 上层保留节点
    [uses] 引用次数
    [consumer] 输出连接
    [override] 已被实例值覆盖
    [nearest] 最近目标
    [hits] 范围内数量
    [sample] 当前采样
    [fallback] 使用默认值
    [default] 默认值
    [bound] 当前绑定
    [recorded] 已记录读数
    [joint] 关节
    [state] 状态 / 已用时间
    [world] 位置 / 角度
    [delta] 相对参考帧
    [marker] 动画标记
    [action] 技能动作
    [masked] 被遮罩排除
    [unkeyed] 未写入该关节
    [mix] 权重 → 最终贡献
    [parameter] 控制参数
    [solve] 求解器
    [gap] 隐藏或无曝光
    [stops] 断点数
    [high] 峰值 / 帧
    [born] 出生 / 碰撞 / 事件
    [over] 受阻 / 丢失 / 无效
    [system] 实例 / 峰值 / 异常
    [solo] 单独显示
    [capacity] 容量 / 申请量
    [substeps] 模拟步数
    [received] 外部事件
    [sent] 发出信号
    [now] 存活 / 容量
   *[other] { "" }
    }

work-gpu-help = 实时运行可采集 GPU 命令时间戳。选中实例可查看粒子槽位和驻留资源。
work-gpu-foot = 时间戳区间以微秒计。显存包含驻留缓冲区和图像数据量，不含驱动开销。横杠表示尚无有效样本。
work-gpu-column = 平均耗时或驻留大小

work-code = { $code ->
    [recipe] 生成配方 JSON
    [medium] 流体与体积光 JSON
    [repair] 缺失路径与替换路径 JSON
    [machine] 动画状态图 JSON
    [retarget] 重定向配置 JSON
    [sequencer] 技能时间线 JSON
    [wgsl] WGSL 函数源码
   *[other] 数据网格源码
    }
work-instructions = { $code ->
    [generate] 独立预演。可按名称追加，或替换整张图，支持撤销。
    [recipe] 调整参数和 HDR 色板，预览后再应用。
    [fluid] 比较流体求解、检查 CPU 场数据或调整光学与灯光。
    [medium] 调整子步、输运算法、流体源与灯光。草稿不修改现有效果。
    [repair] 按唯一同名文件匹配或指定替换，保留同名对象。
    [exchange] 勾选源资源并选择已有的目标项目。相同内容自动复用。
    [recook] 勾选角色或改动的素材，重建外置图集与索引。
    [machine] 勾选同级状态并选中入口，可编组或复制到独立的遮罩层。
    [retarget] 选择源角色并设置名称映射。预览会检查片段、事件关节和遮罩。
    [sequencer] 在当前时间向同一动作槽追加片段。编辑共享技能会影响所有引用实例。
    [wgsl] 编辑一个纯数值函数，最多 16 个浮点或向量输入。写入前会校验所有调用位置。
    [data] 以 JSON 编辑网格。先写入定义，再在需要更新时发布采样值，录像会保留每次写入。
   *[other] 选择一项查看或编辑。
    }
work-no-items = { $code ->
    [repair] 该项目没有缺失的资源引用。
    [recook] 项目中没有角色工程。
    [machine] 还没有状态，可编辑草稿或在画布创建混合图。
    [sequencer] 请先为带动画的角色绑定技能。
    [wgsl] 尚无自定义函数。可直接修改右侧示例，写入或插入当前图页。
    [data] 尚无数据网格。可直接试用示例，或修改尺寸、采样方式和数值。
   *[other] 当前没有匹配项。
    }

work-rig-filter = 角色工程 (*.xrsprite)

work-detail-column = { $code ->
    [sequencer] 起始帧 / 标记数
    [retarget] 关节编号
    [wgsl] 调用次数
   *[other] 详情
    }

work-library-filter = 特效模块 (*.xrvfxlib)

work-increase = 增加{ $name }
work-decrease = 减小{ $name }
work-dial = { $code ->
    [density] 密度
    [arms] 分支 / 流体源
    [speed] 速度
    [scale] 缩放
    [twist] 扭转
    [spread] 扩散
    [trails] 拖尾采样
    [gain] 峰值颜色
    [steps] 子步数
    [pressure] 压力迭代
    [turbulence] 湍流
    [confinement] 涡度约束
    [extinction] 消光
    [exposure] 发光强度
    [detail] 细节
    [thermal] 热辐射混合
   *[other] { $code }
    }

work-wires-help = 先选输出，再选接收端口。
