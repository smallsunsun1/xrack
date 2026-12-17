//! Per-object script editor. Only the checked graph is authored content.
//! Node selection, wire gestures and breakpoints stay in this workspace.
mod runtime;
mod view;
use super::{Editor, WorldMap, invalid};
pub(crate) use runtime::{Drive, Runner};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_ecs::Inspection;
use xrack_game::rules::flow::{MAX_NODES, MAX_VARIABLES, Node, Op, Script, Variable};

pub(super) const PANEL: u8 = 10;
#[derive(Default)]
pub(super) struct Tools {
    owner: Option<(usize, u32)>,
    node: u32,
    variable: usize,
    link: Option<(u32, usize)>,
    breaks: BTreeMap<(usize, u32), BTreeSet<u32>>,
}
impl Tools {
    pub(super) fn arm(&self, scene: usize, runner: &mut Runner) {
        runner.breaks.clear();
        for (&(level, actor), ids) in &self.breaks {
            if level == scene {
                runner.breaks.extend(ids.iter().map(|&id| (actor, id)));
            }
        }
    }
    fn select(&mut self, owner: (usize, u32), g: &Script) {
        if self.owner != Some(owner) || g.node(self.node).is_none() {
            self.owner = Some(owner);
            self.node = g.nodes.first().map_or(0, |n| n.id);
            self.link = None;
            self.variable = 0;
        }
        self.variable = self.variable.min(g.variables.len().saturating_sub(1));
    }
}
fn title(op: &Op) -> &'static str {
    match op {
        Op::Start => "开始",
        Op::Every(_) => "定时事件",
        Op::Cast => "施放技能",
        Op::Hit => "受到伤害",
        Op::Manual => "手动事件",
        Op::Set { .. } => "赋值",
        Op::Add { .. } => "累加",
        Op::Multiply { .. } => "相乘",
        Op::IfLess { .. } => "条件分支",
        Op::Function(_) => "函数入口",
        Op::Call(_) => "调用函数",
        Op::Return => "返回",
        Op::Wait(_) => "等待",
        Op::Read { .. } => "读取属性",
        Op::Write { .. } => "写入属性",
        Op::Trace { .. } => "输出日志",
    }
}

fn example() -> Script {
    use Op::*;
    let nodes = [
        (Every(25), 2, 0, 14, 28),
        (Add { var: 0, value: 45 }, 3, 0, 188, 28),
        (IfLess { var: 0, limit: 360 }, 4, 5, 362, 28),
        (Call(6), 0, 0, 536, 28),
        (Set { var: 0, value: 0 }, 4, 0, 362, 131),
        (Function("ApplyYaw".into()), 7, 0, 14, 241),
        (
            Write {
                var: 0,
                field: "Appearance.yaw".into(),
            },
            8,
            0,
            188,
            241,
        ),
        (
            Trace {
                var: 0,
                label: "转向".into(),
            },
            9,
            0,
            362,
            241,
        ),
        (Return, 0, 0, 536, 241),
        (Manual, 2, 0, 14, 131),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (op, next, otherwise, x, y))| Node {
        id: i as u32 + 1,
        x,
        y,
        op,
        next,
        otherwise,
    })
    .collect();
    Script {
        variables: vec![Variable {
            name: "Angle".into(),
            initial: 0,
        }],
        nodes,
    }
}

fn operation(kind: u32, var: u32, id: u32, g: &Script) -> io::Result<Op> {
    use Op::*;
    Ok(match kind {
        0 => Start,
        1 => Every(50),
        2 => Cast,
        3 => Hit,
        4 => Manual,
        5 => Set { var, value: 0 },
        6 => Add { var, value: 1 },
        7 => Multiply { var, value: 2 },
        8 => IfLess { var, limit: 10 },
        9 => Read {
            var,
            field: "Tick".into(),
        },
        10 => Write {
            var,
            field: "Appearance.yaw".into(),
        },
        11 => Trace {
            var,
            label: "数值".into(),
        },
        12 => Wait(25),
        13 => Call(
            g.nodes
                .iter()
                .find(|n| matches!(n.op, Function(_)))
                .ok_or_else(|| invalid("请先创建函数入口"))?
                .id,
        ),
        14 => Function(format!("Function{id}")),
        15 => Return,
        _ => return Err(invalid("未知脚本节点")),
    })
}
fn node_mut(g: &mut Script, id: u32) -> io::Result<&mut Node> {
    g.nodes
        .iter_mut()
        .find(|n| n.id == id)
        .ok_or_else(|| invalid("节点已移除"))
}
fn wire(g: &mut Script, from: u32, slot: usize, to: u32) -> io::Result<()> {
    let n = node_mut(g, from)?;
    if slot >= n.op.ports() {
        return Err(invalid("不存在这个执行输出口"));
    }
    if slot == 0 {
        n.next = to
    } else {
        n.otherwise = to
    }
    Ok(())
}
fn cycle(op: &mut Op, count: u32, functions: &[u32], target: bool) -> io::Result<()> {
    fn next(field: &mut String, options: &[&str]) {
        let i = options
            .iter()
            .position(|&k| k == field)
            .map_or(0, |i| (i + 1) % options.len());
        *field = options[i].into();
    }
    if !target {
        let var = match op {
            Op::Set { var, .. }
            | Op::Add { var, .. }
            | Op::Multiply { var, .. }
            | Op::IfLess { var, .. }
            | Op::Trace { var, .. }
            | Op::Read { var, .. }
            | Op::Write { var, .. } => var,
            _ => return Err(invalid("此节点没有变量")),
        };
        *var = (*var + 1) % count;
    } else {
        match op {
            Op::Read { field, .. } => next(field, &runtime::INPUTS),
            Op::Write { field, .. } => next(field, &runtime::OUTPUTS),
            Op::Call(id) if !functions.is_empty() => {
                let i = functions
                    .iter()
                    .position(|n| n == id)
                    .map_or(0, |i| (i + 1) % functions.len());
                *id = functions[i];
            }
            _ => return Err(invalid("此节点没有可切换的目标")),
        }
    }
    Ok(())
}
fn edit_value(op: &mut Op, input: &str) -> io::Result<()> {
    let input = input.trim();
    match op {
        Op::Every(n) | Op::Wait(n) => {
            *n = input.parse().map_err(|_| invalid("请输入正整数帧数"))?
        }
        Op::Set { value, .. }
        | Op::Add { value, .. }
        | Op::Multiply { value, .. }
        | Op::IfLess { limit: value, .. } => {
            *value = input.parse().map_err(|_| invalid("请输入有效整数"))?;
        }
        Op::Trace { label, .. } | Op::Function(label) => *label = input.to_owned(),
        _ => return Err(invalid("此节点没有可编辑的值")),
    }
    Ok(())
}
pub(super) fn read(map: &WorldMap, id: u32) -> io::Result<Option<Script>> {
    use xrack_ecs::Reflect;
    map.scene
        .components(id)
        .and_then(|c| c.get("Script"))
        .map(|v| Script::from_fields(v).map_err(io::Error::other))
        .transpose()
}
pub(super) fn validate(map: &WorldMap, reg: &xrack_ecs::Registry) -> io::Result<()> {
    for p in &map.objects {
        if let Some(g) = read(map, p.id)? {
            runtime::compile(&g, reg)?;
        }
    }
    Ok(())
}

impl Editor {
    fn install_script(&mut self, id: u32, g: &Script) -> io::Result<()> {
        let reg = self.inspector.registry();
        runtime::compile(g, reg)?;
        let data = Inspection::collect(g).stored;
        self.doc.edit(|map| {
            let mut fields = map.scene.components(id).cloned().unwrap_or_default();
            reg.attach_data(&mut fields, "Script")
                .map_err(io::Error::other)?;
            fields.insert("Script".into(), data);
            map.set_components(id, fields)?;
            map.to_tiled().map(|_| ())
        })?;
        Ok(())
    }
    pub(super) fn script_edit(
        &mut self,
        object: i64,
        node: i64,
        key: &str,
        value: &str,
    ) -> io::Result<&'static str> {
        let id = self.selected.ok_or_else(|| invalid("请选择对象"))?;
        if self.panels.mode != PANEL
            || object != i64::from(id)
            || node != i64::from(self.flow.node)
            || self.flow.owner != Some((self.levels.index, id))
        {
            return Err(invalid("脚本目标已改变，请重新选择"));
        }
        if let Some(session) = self.session.as_mut() {
            if key != "watch" || !session.runtime.app.paused() {
                return Err(invalid("只能在暂停时更改运行变量"));
            }
            let number = value
                .trim()
                .parse::<i32>()
                .map_err(|_| invalid("变量值需要整数"))?;
            let entity = session.entity(id).ok_or_else(|| invalid("对象不存在"))?;
            let state = session
                .runtime
                .app
                .world
                .get_mut::<xrack_game::rules::flow::State>(entity)
                .ok_or_else(|| invalid("缺少脚本状态"))?;
            state
                .set_value(self.flow.variable, number)
                .map_err(io::Error::other)?;
            let tick = session.runtime.app.time().tick;
            session
                .scripts
                .trace
                .push_front((id, format!("{tick}   调试赋值   {number}")));
            session.scripts.trace.truncate(64);
            return Ok("已修改当前实例的运行值，初始值保持不变");
        }
        let mut g = read(self.doc.current(), id)?.ok_or_else(|| invalid("请先添加脚本"))?;
        match key {
            "value" => edit_value(&mut node_mut(&mut g, self.flow.node)?.op, value)?,
            "name" | "initial" => {
                let var = g
                    .variables
                    .get_mut(self.flow.variable)
                    .ok_or_else(|| invalid("变量不存在"))?;
                if key == "name" {
                    var.name = value.trim().to_owned()
                } else {
                    var.initial = value
                        .trim()
                        .parse()
                        .map_err(|_| invalid("初始值需要整数"))?;
                }
            }
            _ => return Err(invalid("未知脚本字段")),
        }
        self.install_script(id, &g)?;
        Ok("脚本参数已更新")
    }

    pub(super) fn focus_script_stop(&mut self) {
        let Some(stop) = self.session.as_ref().and_then(|s| s.scripts.stopped) else {
            return;
        };
        self.selected = Some(stop.actor);
        self.multiple = false;
        self.selected_set.clear();
        self.panels.mode = PANEL;
        self.flow.owner = Some((self.levels.index, stop.actor));
        self.flow.node = stop.node;
        self.flow.link = None;
    }
    fn debug_script(&mut self, verb: &str, id: u32) -> io::Result<&'static str> {
        let session = self
            .session
            .as_mut()
            .ok_or_else(|| invalid("请先开始试玩"))?;
        self.flow.arm(self.levels.index, &mut session.scripts);
        let paused = session.runtime.app.paused();
        let mode = match verb {
            "flow-trigger" => {
                session
                    .scripts
                    .trigger(&mut session.runtime.app.world, id)
                    .map_err(io::Error::other)?;
                Drive::Continue
            }
            _ if !session.scripts.pending => return Err(invalid("没有暂停的脚本指令")),
            "flow-into" => Drive::Into,
            "flow-over" => Drive::Over,
            "flow-out" => Drive::Out,
            "flow-continue" => Drive::Continue,
            _ => return Err(invalid("无效脚本调试操作")),
        };
        let result = session.run_script(mode);
        if session.scripts.stopped.is_some() {
            self.focus_script_stop();
            return result.map(|_| "已在执行前暂停").map_err(io::Error::other);
        }
        result.map_err(io::Error::other)?;
        session.runtime.app.pause(if verb == "flow-trigger" {
            paused
        } else {
            mode != Drive::Continue
        });
        Ok(if mode == Drive::Continue {
            "脚本已继续执行"
        } else {
            "当前事件已完成，模拟保持暂停"
        })
    }
    pub(super) fn script_action(
        &mut self,
        action: &str,
        a: [f64; 2],
        b: [f64; 2],
    ) -> io::Result<&'static str> {
        if action == "flow-locate" {
            if self
                .session
                .as_ref()
                .is_none_or(|s| s.scripts.stopped.is_none())
            {
                return Err(invalid("没有暂停的指令"));
            }
            self.focus_script_stop();
            return Ok("已定位到暂停的节点");
        }
        let id = self.selected.ok_or_else(|| invalid("请选择场景对象"))?;
        let owner = (self.levels.index, id);
        if action == "flow-open" {
            self.panels.mode = PANEL;
            self.brush = None;
            self.catalog = false;
            self.properties = false;
            self.flow.link = None;
            return Ok("从事件节点开始连接执行线，断点仅用于当前编辑器");
        }
        if matches!(
            action,
            "flow-trigger" | "flow-into" | "flow-over" | "flow-out" | "flow-continue"
        ) {
            return self.debug_script(action, id);
        }
        if self.panels.mode != PANEL || a.into_iter().chain(b).any(|v| !v.is_finite()) {
            return Err(invalid("请先打开事件脚本"));
        }
        let map = self
            .session
            .as_ref()
            .map_or(self.doc.current(), |s| &s.scene);
        let script = read(map, id)?;
        if matches!(action, "flow-empty" | "flow-example")
            && self.session.is_none()
            && script.is_none()
        {
            let g = if action == "flow-example" {
                example()
            } else {
                Script::default()
            };
            self.install_script(id, &g)?;
            self.flow.select(owner, &g);
            self.flow.node = if action == "flow-example" { 4 } else { 1 };
            return Ok("已添加可执行脚本");
        }
        let mut g = script.ok_or_else(|| invalid("当前对象没有脚本"))?;
        self.flow.select(owner, &g);
        let key = a[0] as u32;
        let selected = self.flow.node;
        let live = self.session.is_some();
        let mut after = selected;
        match action {
            "flow-jump" => {
                let Some(Node {
                    op: Op::Call(target),
                    ..
                }) = g.node(selected)
                else {
                    return Err(invalid("请选择函数调用"));
                };
                self.flow.node = *target;
                self.flow.link = None;
                return Ok("已定位函数入口");
            }
            "flow-check" => {
                runtime::compile(&g, self.inspector.registry())?;
                return Ok("脚本校验通过");
            }
            "flow-break" => {
                let target = if key == 0 { selected } else { key };
                if g.node(target).is_none() {
                    return Err(invalid("节点不存在"));
                }
                let breaks = self.flow.breaks.entry(owner).or_default();
                return Ok(if breaks.insert(target) {
                    "已设置执行前断点"
                } else {
                    breaks.remove(&target);
                    "断点已清除"
                });
            }
            "flow-clear-breaks" => {
                self.flow.breaks.remove(&owner);
                return Ok("已清除本对象的全部断点");
            }
            "flow-variable" => {
                if g.variables.get(key as usize).is_none() {
                    return Err(invalid("变量不存在"));
                }
                self.flow.variable = key as usize;
                return Ok("已选择变量");
            }
            "flow-node" => {
                if g.node(key).is_none() {
                    return Err(invalid("节点不存在"));
                }
                if let Some((from, port)) = self.flow.link.take().filter(|_| !live) {
                    wire(&mut g, from, port, key)?;
                    after = from;
                } else if !live && b[0].hypot(b[1]) >= 3. {
                    let n = node_mut(&mut g, key)?;
                    n.x = (f64::from(n.x) + b[0]).round().clamp(0., 3950.) as u32;
                    n.y = (f64::from(n.y) + b[1]).round().clamp(0., 4024.) as u32;
                    after = key;
                } else {
                    self.flow.node = key;
                    if let Some(var) = g.node(key).and_then(|n| n.op.variable()) {
                        self.flow.variable = var as usize;
                    }
                    return Ok("已选择脚本节点");
                }
            }
            _ if live => return Err(invalid("请停止试玩后编辑脚本")),
            "flow-pin" => {
                let port = a[1] as usize;
                if !g.node(key).is_some_and(|n| port < n.op.ports()) {
                    return Err(invalid("无效输出口"));
                }
                self.flow.node = key;
                self.flow.link = if self.flow.link == Some((key, port)) {
                    None
                } else {
                    Some((key, port))
                };
                return Ok(if self.flow.link.is_some() {
                    "请选择目标节点，再点一次端口可取消"
                } else {
                    "已取消连接"
                });
            }
            "flow-link" => {
                wire(&mut g, key, a[1] as usize, b[0] as u32)?;
                after = key;
            }
            "flow-unlink" => wire(&mut g, selected, key as usize, 0)?,
            "flow-add" | "flow-clone" => {
                if g.nodes.len() >= MAX_NODES {
                    return Err(invalid("最多 48 个脚本节点"));
                }
                let uid = g
                    .nodes
                    .iter()
                    .map(|n| n.id)
                    .max()
                    .unwrap_or(0)
                    .checked_add(1)
                    .ok_or_else(|| invalid("节点编号已耗尽"))?;
                let op = if action == "flow-clone" {
                    let mut op = g
                        .node(selected)
                        .ok_or_else(|| invalid("请选择节点"))?
                        .op
                        .clone();
                    if let Op::Function(name) = &mut op {
                        *name = format!("Function{uid}");
                    }
                    op
                } else {
                    operation(key, self.flow.variable as u32, uid, &g)?
                };
                let (x, y) = (0..192)
                    .map(|i| (14 + 174 * (i % 4), 18 + 106 * (i / 4)))
                    .find(|&(x, y)| {
                        y <= 4024
                            && g.nodes
                                .iter()
                                .all(|n| n.x.abs_diff(x) >= 142 || n.y.abs_diff(y) >= 74)
                    })
                    .ok_or_else(|| invalid("请先整理节点"))?;
                g.nodes.push(Node {
                    id: uid,
                    x,
                    y,
                    op,
                    next: 0,
                    otherwise: 0,
                });
                after = uid;
            }
            "flow-delete" => {
                if g.nodes
                    .iter()
                    .any(|n| matches!(n.op,Op::Call(target) if target==selected))
                {
                    return Err(invalid("请先移除对该函数的调用"));
                }
                g.nodes.retain(|n| n.id != selected);
                for n in &mut g.nodes {
                    if n.next == selected {
                        n.next = 0
                    }
                    if n.otherwise == selected {
                        n.otherwise = 0
                    }
                }
                after = g.nodes.first().map_or(0, |n| n.id);
            }
            "flow-cycle" => {
                let targets: Vec<_> = g
                    .nodes
                    .iter()
                    .filter(|n| matches!(n.op, Op::Function(_)))
                    .map(|n| n.id)
                    .collect();
                let count = g.variables.len() as u32;
                let op = &mut node_mut(&mut g, selected)?.op;
                cycle(op, count, &targets, key != 0)?;
                if let Some(var) = op.variable() {
                    self.flow.variable = var as usize;
                }
            }
            "flow-new-variable" => {
                if g.variables.len() >= MAX_VARIABLES {
                    return Err(invalid("最多 8 个变量"));
                }
                let name = (1..=9)
                    .map(|n| format!("Value{n}"))
                    .find(|name| g.variables.iter().all(|v| v.name != *name))
                    .ok_or_else(|| invalid("变量名称已用尽"))?;
                g.variables.push(Variable { name, initial: 0 });
                self.flow.variable = g.variables.len() - 1;
            }
            "flow-drop-variable" => {
                let slot = self.flow.variable as u32;
                if g.variables.len() == 1 || g.nodes.iter().any(|n| n.op.variable() == Some(slot)) {
                    return Err(invalid("请保留至少一个变量，且不能删除被引用的变量"));
                }
                g.variables.remove(self.flow.variable);
                for n in &mut g.nodes {
                    if let Some(var) = n.op.variable()
                        && var > slot
                    {
                        match &mut n.op {
                            Op::Set { var, .. }
                            | Op::Add { var, .. }
                            | Op::Multiply { var, .. }
                            | Op::IfLess { var, .. }
                            | Op::Read { var, .. }
                            | Op::Write { var, .. }
                            | Op::Trace { var, .. } => *var -= 1,
                            _ => {}
                        }
                    }
                }
                self.flow.variable = 0;
            }
            "flow-arrange" => view::arrange(&mut g),
            _ => return Err(invalid("无效脚本操作")),
        }
        self.install_script(id, &g)?;
        if action == "flow-delete"
            && let Some(ids) = self.flow.breaks.get_mut(&owner)
        {
            ids.remove(&selected);
        }
        self.flow.node = after;
        self.flow.link = None;
        Ok("脚本已更新")
    }
}
