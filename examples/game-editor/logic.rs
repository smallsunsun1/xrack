//! Visual editing of an XRack Object. Source is the only serialized logic.
pub(crate) mod assets;
mod debug;
mod fields;
mod functions;
mod library;
mod marks;
pub(crate) use marks::{Marks, SceneMarks};
pub(super) mod host;
mod ports;
mod source;
mod view;
use crate::{Editor, invalid};
use source::{EXAMPLE, Projection};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    path::PathBuf,
};
use studio_ui::Studio;
use xrack_ecs::{Component, Reflect};

pub(super) const NAME: &str = "XRack";
#[derive(Component, Reflect, Clone)]
pub(super) struct ActorSource {
    #[inspect(label = "源码 .xr")]
    source: String,
    #[inspect(label = "共享组件")]
    shared: String,
    blueprint: String,
    parameters: String,
}
impl Default for ActorSource {
    fn default() -> Self {
        Self {
            source: source::EXAMPLE.into(),
            shared: String::new(),
            blueprint: String::new(),
            parameters: String::new(),
        }
    }
}

#[derive(Default)]
pub(super) struct Canvas {
    actor: Option<u32>,
    doc: Option<Projection>,
    selected: usize,
    // Output selected by click. Drag and drop uses the same (node,pin) pair.
    order: Option<(usize, usize)>,
    data: Option<(usize, usize)>,
    positions: BTreeMap<usize, (i64, i64)>,
    pub(super) follow: bool,
    review: Option<debug::Review>,
    trace: Option<host::Trace>,
    cursor: Option<usize>,
}
fn read_file(ui: &Studio) -> io::Result<PathBuf> {
    let path = PathBuf::from(ui.get_xr_file().trim());
    if path.extension().is_none_or(|s| s != "xr") {
        return Err(invalid("请输入 .xr 文件路径"));
    }
    Ok(path)
}
fn token(raw: f64, pending: Option<(usize, usize)>) -> io::Result<(usize, usize)> {
    if raw == -1. {
        return pending.ok_or_else(|| invalid("请从相同形状的输出端口连线"));
    }
    if !raw.is_finite() || raw.fract() != 0. || !(0.0..160.).contains(&raw) {
        return Err(invalid("无效的输出端口"));
    }
    Ok((raw as usize / 4, raw as usize % 4))
}
impl Canvas {
    fn choose(&mut self, ui: &mut Studio, key: usize) {
        if let Some(doc) = &self.doc {
            let event = doc.event(key);
            let trigger = event.map_or("tick", |p| p.name.as_str());
            if trigger != ui.get_xr_trigger() {
                if let Some(p) = event {
                    let arg = |i: usize| {
                        p.parameters
                            .get(i)
                            .map_or("", |(_, ty)| ports::default(*ty))
                            .to_string()
                    };
                    ui.set_xr_frame(arg(0));
                    ui.set_xr_hp(arg(1));
                } else if !ui.get_xr_trigger().is_empty() {
                    ui.set_xr_frame("24".into());
                    ui.set_xr_hp("45".into());
                }
                self.trace = None;
                self.cursor = None;
            }
        }
        self.selected = key;
        self.order = None;
        self.data = None;
        let value = |i: usize| {
            self.doc
                .as_ref()
                .and_then(|d| {
                    d.nodes
                        .get(key)?
                        .inputs
                        .get(i)
                        .map(|p| d.text[p.text.clone()].to_string())
                })
                .unwrap_or_default()
        };
        ui.set_xr_left(value(0));
        ui.set_xr_right(value(1));
    }
    fn load(&mut self, ui: &mut Studio, id: u32, text: &str, key: usize) {
        *self = Self {
            follow: self.follow,
            actor: Some(id),
            ..Default::default()
        };
        ui.set_xr_source(text.into());
        ui.set_xr_buffer(text.into());
        let key = match Projection::parse(text) {
            Ok(doc) => {
                let selected = key.min(doc.nodes.len() - 1);
                self.doc = Some(doc);
                selected
            }
            Err(e) => {
                ui.set_xr_result(e.to_string());
                ui.set_xr_cards(vec![]);
                ui.set_xr_exec(String::new());
                ui.set_xr_values(String::new());
                ui.set_xr_hot(String::new());
                ui.set_xr_selection("请切换到源码检查".into());
                ui.set_xr_inputs(0);
                ui.set_xr_info("当前文件不属于可编辑的 XRack 子集".into());
                0
            }
        };
        self.choose(ui, key);
    }
}
impl Editor {
    pub(super) fn debug_plan(&self) -> host::live::Plan {
        host::live::Plan::new(
            self.scene_marks(self.levels.index),
            self.panels.xr.follow.then_some(self.selected).flatten(),
        )
    }
    pub(super) fn xr_action(
        &mut self,
        ui: &mut Studio,
        action: &str,
        a: [f64; 2],
        b: [f64; 2],
    ) -> io::Result<&'static str> {
        let id = self
            .selected
            .ok_or_else(|| invalid("请先选择要编辑的对象"))?;
        if action == "xr-open" {
            self.panels.mode = 10;
            ui.set_xr_shelf(false);
            ui.set_asset_shelf(false);
            ui.set_xr_component_name(String::new());
            self.panels.xr.order = None;
            self.panels.xr.data = None;
            if let Some(s) = self.session.as_mut() {
                s.runtime.set_profiling(self.panels.detached);
            }
            if self.panels.xr.follow {
                self.monitor_actor(ui, true)?;
            } else {
                ui.set_xr_debug(false);
            }
            return Ok("从端口拖线，或先点输出再点输入。图中的修改会写入场景草稿。");
        }
        let canvas = &mut self.panels.xr;
        if self.panels.mode != 10 || canvas.actor != Some(id) {
            return Err(invalid("请重新打开蓝图"));
        }
        if action == "xr-search" {
            return Ok("字段和方法会插入到选定的执行端口。订阅事件可添加独立入口。");
        }
        let key = a[0] as usize;
        let pin = a[1] as usize;
        let mut select = 0;
        let source = ui.get_xr_source();
        let draft = ui.get_xr_buffer();
        if source != draft
            && !matches!(
                action,
                "xr-apply" | "xr-export" | "xr-preview" | "xr-select" | "xr-layout"
            )
        {
            return Err(invalid("源码尚未应用，请先检查并应用，或还原文本"));
        }
        if action.starts_with("xr-bp-") {
            return self.asset_logic(ui, id, action, key);
        }
        if action == "xr-locate" {
            let doc = canvas.doc.as_ref().ok_or_else(|| invalid("请先修复源码"))?;
            if !a[0].is_finite()
                || a[0] < 0.
                || a[0].fract() != 0.
                || !doc.text.is_char_boundary(key)
            {
                return Err(invalid("无效的光标位置"));
            }
            // The graph is pre-order. Prefer the most deeply nested statement.
            let (target, _) = doc
                .nodes
                .iter()
                .enumerate()
                .rev()
                .find(|(_, n)| n.range.contains(&key) || key == n.range.end)
                .ok_or_else(|| invalid("请把光标放在 tick 函数或事件处理块内"))?;
            canvas.choose(ui, target);
            return Ok("已定位光标所在的蓝图节点");
        }
        if action == "xr-find" {
            let doc = canvas
                .doc
                .as_ref()
                .ok_or_else(|| invalid("没有可搜索的节点"))?;
            let target = doc.search_key(&ui.get_xr_query(), key)?;
            canvas.choose(ui, target);
            ui.set_xr_palette(false);
            return Ok("已定位节点");
        }
        if action == "xr-edit-function" {
            let doc = canvas
                .doc
                .as_ref()
                .ok_or_else(|| invalid("没有可编辑的函数"))?;
            let port = doc.function_row(ui, key)?;
            let def = doc
                .defs
                .get(&port.name)
                .ok_or_else(|| invalid("函数已移除"))?;
            ui.set_xr_function(port.name.clone());
            ui.set_xr_expression(doc.text[def.body.clone()].trim().into());
            return Ok("修改表达式会同时更新本对象内的所有调用");
        }
        if action == "xr-debug" {
            if !ui.get_xr_attached() {
                return Err(invalid("请先挂载蓝图"));
            }
            let enabled = !ui.get_xr_debug();
            self.monitor_actor(ui, enabled)?;
            return Ok(if enabled {
                "已开启试玩调试，记录当前对象的真实调用"
            } else {
                "已关闭跟踪，已设置的断点仍有效"
            });
        }
        if action == "xr-watch" {
            let message = self.edit_marks(ui, action, key, b)?;
            self.monitor_actor(ui, true)?;
            ui.set_xr_palette(true);
            return Ok(message);
        }
        if action == "xr-rule-edit" {
            let key = canvas
                .doc
                .as_ref()
                .and_then(|doc| doc.anchors.get(canvas.selected))
                .cloned()
                .ok_or_else(|| invalid("请先选择节点"))?;
            let rule = self
                .session
                .as_ref()
                .and_then(|s| s.transient_marks.get(&id))
                .or_else(|| self.scene_marks(self.levels.index).and_then(|m| m.get(&id)))
                .and_then(|m| m.rules.get(&key));
            ui.set_xr_rule_source(rule.map_or_else(|| "tick".to_owned(), |r| r.source.clone()));
            ui.set_xr_rule_limit(rule.map_or(1, |r| r.threshold).to_string());
            ui.set_xr_rule_every(rule.map_or(1, |r| r.every).to_string());
            ui.set_xr_rule_op(rule.map_or(0, |r| i64::from(r.comparison)));
            return Ok("条件只读取调试快照，不执行额外脚本");
        }
        if matches!(
            action,
            "xr-line" | "xr-break" | "xr-clear-breaks" | "xr-rule-apply" | "xr-rule-reset"
        ) {
            if action == "xr-line" {
                canvas
                    .doc
                    .as_ref()
                    .ok_or_else(|| invalid("缺少源码"))?
                    .node(key)?;
                canvas.choose(ui, key);
            }
            let message = self.edit_marks(
                ui,
                if action == "xr-line" {
                    "xr-break"
                } else {
                    action
                },
                key,
                b,
            )?;
            self.monitor_actor(ui, true)?;
            return Ok(message);
        }
        if matches!(
            action,
            "xr-goto"
                | "xr-older"
                | "xr-newer"
                | "xr-history"
                | "xr-watch-back"
                | "xr-over"
                | "xr-out"
                | "xr-latest"
                | "xr-prev"
                | "xr-step"
        ) && ui.get_xr_debug()
        {
            if let Some(s) = self.session.as_mut() {
                return canvas.inspect_history(ui, s, id, action, key);
            }
            if action == "xr-goto" {
                let rows = ui.get_xr_stack();
                let target = rows.get(key).ok_or_else(|| invalid("未找到断点"))?.key as usize;
                canvas.choose(ui, target);
                return Ok("已定位断点");
            }
        }
        match action {
            "xr-export" => {
                let path = read_file(ui)?;
                let mut file = std::fs::File::create_new(path)?;
                file.write_all(draft.as_bytes())?;
                return Ok("已另存为 .xr 文件");
            }
            "xr-layout" => {
                return self.edit_marks(ui, action, key, b);
            }
            "xr-select" => {
                canvas
                    .doc
                    .as_ref()
                    .ok_or_else(|| invalid("没有可选节点"))?
                    .node(key)?;
                canvas.choose(ui, key);
                if b[0].abs().max(b[1].abs()) > 2. {
                    return self.edit_marks(ui, action, key, b);
                }
                return Ok("选择输出端口添加后续节点，或编辑输入表达式");
            }
            "xr-preview" => {
                if source != draft {
                    return Err(invalid("请先应用修改，让节点图与源码保持一致"));
                }
                let doc = canvas.doc.as_ref().ok_or_else(|| invalid("请先修复源码"))?;
                if let Some(s) = self.session.as_mut()
                    && s.actors.monitor.plan.focus.is_some()
                {
                    let mut plan = s.actors.monitor.plan.clone();
                    plan.focus = None;
                    s.actors
                        .monitor
                        .configure(plan, &s.scene, self.inspector.registry())?;
                }
                ui.set_xr_debug(false);
                canvas.follow = false;
                canvas.review = None;
                canvas.trace = None;
                canvas.cursor = None;
                canvas.trace = Some(host::preview(
                    doc,
                    canvas.selected,
                    [ui.get_xr_frame(), ui.get_xr_hp()],
                    self.inspector.registry(),
                    self.session
                        .as_ref()
                        .map_or(self.doc.current(), |s| &s.scene),
                    id,
                    self.session.as_ref(),
                )?);
                return Ok("已在 XRack 解释器中触发所选入口，按「下一语句」检查执行记录");
            }
            "xr-step" => {
                let n = canvas.trace.as_ref().map_or(0, |t| t.steps.len());
                if n == 0 {
                    return Err(invalid("请先运行预览，并确认函数内有可执行语句"));
                }
                canvas.cursor = Some(canvas.cursor.map_or(0, |i| (i + 1) % n));
                return Ok("查看解释器记录的语句和局部变量");
            }
            _ => {}
        }
        if self.session.is_some() {
            return Err(invalid("停止试玩后可编辑逻辑"));
        }
        let current = crate::play::read::<ActorSource>(self.doc.current(), id, NAME);
        if current.as_ref().map_or(EXAMPLE, |s| s.source.as_str()) != source {
            return Err(invalid("对象源码已更改，请重新选择"));
        }
        if current.as_ref().is_some_and(|s| !s.blueprint.is_empty()) && action != "xr-detach" {
            return Err(invalid("请在项目蓝图中覆盖参数，或先转为独立源码再修改"));
        }
        let mut shared = current
            .as_ref()
            .map(|a| a.shared.clone())
            .unwrap_or_default();
        let next = match action {
            "xr-publish" if current.is_some() && shared.is_empty() => {
                shared = library::named(self.doc.current(), &ui.get_xr_component_name())?;
                source
            }
            "xr-unique" if !shared.is_empty() => {
                shared.clear();
                source
            }
            "xr-mount" => {
                let template = library::instance(self.doc.current(), ui, key as u32)?;
                if template.shared == shared {
                    return Err(invalid("已经使用这个组件"));
                }
                shared = template.shared;
                template.source
            }
            "xr-detach" => {
                self.doc.edit(|map| {
                    let mut data = map.scene.components(id).cloned().unwrap_or_default();
                    self.inspector
                        .registry()
                        .detach_data(&mut data, NAME)
                        .map_err(io::Error::other)?;
                    map.set_components(id, data)
                })?;
                canvas.load(ui, id, EXAMPLE, 0);
                return Ok("已从对象移除逻辑，可撤销");
            }
            "xr-create" if current.is_none() => EXAMPLE.to_owned(),
            "xr-apply" => draft,
            "xr-import" => {
                let path = read_file(ui)?;
                if !path.is_file() {
                    return Err(invalid("请选择本地 .xr 文件"));
                }
                let mut text = String::new();
                std::fs::File::open(path)?
                    .take(source::LIMIT as u64 + 1)
                    .read_to_string(&mut text)?;
                text
            }
            _ => {
                let doc = canvas
                    .doc
                    .as_ref()
                    .ok_or_else(|| invalid("请先修复 XRack 源码"))?;
                let selected = canvas.selected;
                match action {
                    "xr-pin" | "xr-data" => {
                        let node = doc.node(key)?;
                        if action == "xr-pin" {
                            node.insert(pin)?;
                        } else if pin >= node.outputs.len() {
                            return Err(invalid("数据输出不存在"));
                        }
                        canvas.choose(ui, key);
                        if action == "xr-pin" {
                            canvas.order = Some((key, pin));
                            return Ok("点目标执行输入可移动整条语句，也可以用上方按钮插入新节点");
                        }
                        canvas.data = Some((key, pin));
                        return Ok("点击目标数据输入，将表达式替换为此变量");
                    }
                    "xr-bind" => {
                        let (from, which) = token(b[0], canvas.data)?;
                        let name = doc
                            .node(from)?
                            .outputs
                            .get(which)
                            .ok_or_else(|| invalid("数据输出不存在"))?;
                        if doc.event(from) != doc.event(key) {
                            return Err(invalid("不能跨事件连接局部变量"));
                        }
                        if from >= key {
                            return Err(invalid("变量必须在使用前定义，不能形成环路"));
                        }
                        select = key;
                        doc.replace(key, &[(pin, name)])?
                    }
                    "xr-connect" => doc.remove(key, Some(token(b[0], canvas.order)?))?,
                    "xr-delete" => doc.remove(selected, None)?,
                    "xr-set" => {
                        select = selected;
                        let left = ui.get_xr_left();
                        let right = ui.get_xr_right();
                        let node = doc.node(selected)?;
                        let changes = [(0, left.as_str()), (1, right.as_str())];
                        if node.inputs.is_empty() {
                            return Err(invalid("请选择有输入的节点"));
                        }
                        doc.replace(selected, &changes[..node.inputs.len()])?
                    }
                    "xr-extract" => {
                        select = selected;
                        doc.extract(selected, &ui.get_xr_function())?
                    }
                    "xr-update-function" => {
                        select = selected;
                        doc.change_function(
                            ui.get_xr_function().trim(),
                            Some(&ui.get_xr_expression()),
                        )?
                    }
                    "xr-remove-function" => {
                        select = selected;
                        let port = doc.function_row(ui, key)?;
                        doc.change_function(&port.name, None)?
                    }
                    "xr-use-function" => {
                        let port = doc.function_row(ui, key)?;
                        let (anchor, pin) = canvas.order.unwrap_or((selected, 0));
                        let at = doc.insertion(anchor, pin)?.0;
                        select = doc.nodes.iter().take_while(|n| n.range.start < at).count();
                        doc.call(anchor, pin, port)?
                    }
                    "xr-call" | "xr-subscribe" | "xr-unsubscribe" => {
                        let rows = ui.get_xr_fields();
                        let row = rows
                            .get(key)
                            .filter(|_| ui.get_xr_palette())
                            .ok_or_else(|| invalid("请选择组件接口"))?;
                        let native =
                            ports::attached(self.inspector.registry(), self.doc.current(), id)
                                .find(|c| {
                                    c.port.name == row.path
                                        && c.owner() == row.owner
                                        && c.port.event == (action != "xr-call")
                                })
                                .ok_or_else(|| invalid("接口已变化"))?;
                        let port = native.port;
                        if action == "xr-call" {
                            let (anchor, pin) = canvas.order.unwrap_or((selected, 0));
                            let at = doc.insertion(anchor, pin)?.0;
                            select = doc.nodes.iter().take_while(|n| n.range.start < at).count();
                            doc.call(anchor, pin, &port)?
                        } else if let Some(key) = doc
                            .nodes
                            .iter()
                            .position(|n| n.parent.is_none() && n.port.as_ref() == Some(&port.name))
                        {
                            if action == "xr-subscribe" {
                                canvas.choose(ui, key);
                                ui.set_xr_palette(false);
                                return Ok("已定位事件入口");
                            }
                            doc.remove(key, None)?
                        } else if action == "xr-subscribe" {
                            select = doc.nodes.len();
                            doc.subscribe(&port)?
                        } else {
                            return Err(invalid("事件未订阅"));
                        }
                    }
                    "xr-read" | "xr-write" => {
                        let rows = ui.get_xr_fields();
                        let row = rows
                            .get(key)
                            .filter(|_| ui.get_xr_palette())
                            .ok_or_else(|| invalid("请重新选择字段"))?;
                        let catalog = if ui.get_xr_mode() == 5 {
                            fields::linked(
                                self.inspector.registry(),
                                self.doc.current(),
                                id,
                                None,
                                None,
                            )?
                        } else {
                            fields::catalog(
                                self.inspector.registry(),
                                self.doc.current(),
                                id,
                                None,
                            )?
                        };
                        let field = catalog
                            .iter()
                            .find(|f| {
                                f.access.display_owner() == row.owner
                                    && f.access.path == row.path
                                    && f.access.kind.name() == row.kind
                            })
                            .ok_or_else(|| invalid("组件或类型已更改，请重新选择"))?;
                        let (anchor, port) = canvas.order.unwrap_or((selected, 0));
                        let at = doc.insertion(anchor, port)?.0;
                        select = doc.nodes.iter().take_while(|n| n.range.start < at).count();
                        let (access, statement) =
                            field.statement(action == "xr-write", &doc.local()?)?;
                        doc.add_field(anchor, port, &access, &statement)?
                    }
                    "xr-let" | "xr-if" | "xr-pose" | "xr-tilt" | "xr-drive" => {
                        let (anchor, port) = canvas.order.unwrap_or((selected, 0));
                        let at = doc.insertion(anchor, port)?.0;
                        select = doc.nodes.iter().take_while(|n| n.range.start < at).count();
                        let event = doc.event(anchor).is_some();
                        let statement = match action {
                            "xr-let" if event => format!("let {} = 0;", doc.local()?),
                            "xr-if" if event => "if true {\n} else {\n}".into(),
                            "xr-pose" if event => "root.pose.emit(0, 100);".into(),
                            "xr-let" => format!("let {} = frame;", doc.local()?),
                            "xr-if" => "if hp < 50 {\n} else {\n}".into(),
                            "xr-pose" => "root.pose.emit(frame, 100);".into(),
                            "xr-drive" => "root.drive.emit(2, 0);".into(),
                            _ => "root.tilt.emit(15, 0);".into(),
                        };
                        doc.add(anchor, port, &statement)?
                    }
                    _ => return Err(invalid("无效的蓝图操作")),
                }
            }
        };
        let checked = Projection::parse(&next)?;
        let instances = library::targets(self.doc.current(), id, &shared);
        for &target in &instances {
            library::check_member(
                self.inspector.registry(),
                self.doc.current(),
                target,
                &checked,
            )
            .map_err(|e| io::Error::other(format!("#{target} 无法使用此蓝图 · {e}")))?;
        }
        host::check(&checked, self.inspector.registry())?;
        let registry = self.inspector.registry();
        let changes = if action == "xr-mount" {
            vec![id]
        } else {
            instances
        };
        self.doc.edit(|map| {
            for &target in &changes {
                self.inspector.edit_many(
                    map,
                    target,
                    NAME,
                    &[
                        xrack_ecs::FieldEdit::Set("source", &next),
                        xrack_ecs::FieldEdit::Set("shared", &shared),
                    ],
                )?;
            }
            map.validate_references(registry)
        })?;
        if matches!(action, "xr-mount" | "xr-unique" | "xr-publish") {
            ui.set_xr_component_name(String::new());
            ui.set_xr_shelf(false);
        }
        canvas.load(ui, id, &next, select);
        if matches!(
            action,
            "xr-read"
                | "xr-write"
                | "xr-call"
                | "xr-subscribe"
                | "xr-unsubscribe"
                | "xr-use-function"
                | "xr-extract"
        ) {
            ui.set_xr_palette(false);
        }
        Ok(if changes.len() > 1 {
            "已校验全部实例并同步共享蓝图，可一次撤销"
        } else {
            "XRack 编译通过，已更新对象草稿。保存场景即可持久化。"
        })
    }
}
