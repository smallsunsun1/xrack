title = 潮灯行者
quay = 晨曦栈桥
bay = 月下断桥
tower = 潮汐灯塔
chapter = 0{ $part }   /   { $place }
pause = 暂停
sentinel = 守塔者  ·  玄钟
saved = 灯笼已点亮  ·  记录复活点
defeat = 击败守塔者，重新点亮灯塔
open = 穿过潮汐门
need = 还差 { $n } 枚灯火
gear = 换装
reset = 回灯
watching = 演示中  ·  移动即可接管
ready = 潮汐门已开启，向右前进
warning = 断桥会坍塌，使用二段跳和冲刺
objective = 收集至少 { $n } 枚灯火，前往右侧潮汐门
proceed = 演示将自动进入下一关
stats = 得分 { $score }     /     { $seconds } 秒
slash = 挥剑
dash = 冲刺
wave = 潮击
jump = 跳跃
story = 穿过浮城与断桥，把散落的灯火送回海上灯塔。
start = 启程
demo = 观看演示
bindings = A / D 移动   ·   W 或空格二段跳   ·   J 挥剑   ·   K 冲刺   ·   L 潮击
paused = 潮息
lost = 灯火熄灭
clear = 穿过潮汐门
won = 归航  ·  灯塔重燃
pause-hint = 挥剑可弹回敌方火球。游戏中按 F 可查看特效数据。
epilogue = 光束再次划过海面，归来的船队找到了航道。
retry-hint = 从最后点亮的灯笼处满血复活。
next-hint = 灯火与罗盘印记将带入下一关。
totals = 灯火 { $gold }    /    罗盘 { $seals } 枚    /    得分 { $score }
resume = 继续
retry = 从灯笼复活
next = 前往下一关
again = 再次启程
restart-level = 重玩本关
menu = 返回首页
muted = 静音
audio = 音效
indirect = 间接光
drop = 下落
fx-clock = 特效  #{ $n }   ·   { $backend }   ·   已提交 { $t }
fx-slots = 第 { $t } 步存活 { $n } 个粒子   /   回读事件 { $events }
fx-delivery = 发送 { $a }   /   投递 { $b }   /   跳过 { $c }
fx-art = 实时   绘制 { $a }   分批 { $b }   骨骼 { $c }
fx-water = 实时   破坏 { $a }   信号 { $b }   水量 { $c } m³
fx-prev = 上一帧
fx-next = 下一帧
fx-hold = 冻结特效数据
fx-live = 返回实时数据
promise = 灯塔之约

fx-source-row = { $name }   ·   目标帧 { $n }
fx-earlier-layer = 上一发射器
fx-later-layer = 下一发射器
fx-last-event = 最近事件
fx-region-row = { $name }   { $used } / { $wanted }  ·  { $reason ->
    [Required] 交互保留
    [Visible] 可见
    [Reduced] 降档运行
    [OutsideView] 镜头外
    [VolumeBudget] 体积预算受限
    [ParticleBudget] 粒子预算受限
   *[other] 等待
    }
fx-trace-row = { $channel }  ·  { $status ->
    [Delivered] 已送达
    [NoEvent] 本帧没有收到事件
    [NotSubscribed] 无订阅者
    [OutsideBounds] 超出订阅区域
    [NoCapacity] 事件队列已满
    [MissingAsset] 资源缺失
    [Disabled] 发射器未启用
    [Culled] 已隐藏
    [Sheet] 使用烘焙序列图
    [Reduced] 容量受限
    [AwaitingReadback] 等待设备回读
    [AwaitingSimulation] 等待模拟
    [TraceTruncated] 记录超限
   *[other] 没有实例
    }

rehearsal = 场景预演   { $tick } / { $total }
stage-to-live = 切换到实时模拟
stage-to-bake = 烘焙并播放
stage-pause = 暂停
stage-start = 从头播放

fx-fold = 收起场景列表
fx-show = 查看场景列表
fx-selection = 场景   ·   { $n } 个发射器
fx-any = 全部
fx-clear = 清除筛选
by-asset = 资源   { $v }
by-source = 实例   { $v }
by-camera = 镜头   { $v }
by-event = 事件   { $v }
by-emitter = 发射器   { $v }
fx-columns = 实例    /    发射器    /    事件    /    已分配与请求的槽位
fx-select-row = #{ $n }      { $title }      ·      { $event }      ·      { $used } / { $wanted }
fx-no-matches = 本帧没有匹配的发射器
fx-pager = 第 { $n } 页   /   共 { $total } 页
fx-previous-page = 上一页
fx-next-page = 下一页

fx-budget-row = { $tier }   ·   槽位上限 { $slots }   ·   灯光上限 { $lamps }   { $source ->
    [cpu] 设备回退到 CPU
   *[requested] { "" }
    }
