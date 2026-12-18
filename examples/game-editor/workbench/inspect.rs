use super::{BenchData, Editor, Entry, Studio, WorldMap, invalid, materials, play, row, title};
use std::{fmt::Write, io};
use xrack_game::animation::Animator;
use xrack_runtime::scene3d::{MeshAsset3D, MeshInterpolation};
const COMMANDS: [(i64, &str); 9] = [
    (2, "预制体    隔离与变体"),
    (3, "资源    依赖与重新关联"),
    (4, "材质    预览与诊断"),
    (5, "动画    片段与关键帧"),
    (6, "物理    碰撞体与关节"),
    (7, "动画    移动混合空间"),
    (8, "动画    骨骼重定向"),
    (9, "粒子    发射层与拖尾"),
    (10, "材质    实例参数与父材质对比"),
];

pub(super) fn geometry(
    map: &WorldMap,
    key: u32,
    name: &str,
    mesh: Option<&MeshAsset3D>,
    state: &mut BenchData,
) {
    state.asset_name = name.into();
    let Some(mesh) = mesh else { return };
    let bounds = mesh.bounds();
    if !bounds.valid() {
        return;
    }
    let size = bounds.size();
    let k = 2.2 / size.x.max(size.y).max(size.z).max(0.001);
    state.k = k;
    state.ox = -bounds.center().x * k;
    state.oy = -bounds.center().y * k;
    state.oz = -bounds.center().z * k;
    state.model = mesh.clone();
    state.has_mesh = true;
    let factor = f64::from(play::appearance(map, key).scale) * 0.01;
    state.visual_size = 1.5 * factor;
}

fn animation(
    data: &mut BenchData,
    rows: &mut Vec<Entry>,
    lines: &mut Vec<Entry>,
    slot: usize,
    track: usize,
    requested: Option<usize>,
    bones: &mut Vec<studio_ui::BoneMarker>,
) {
    let clips = data.model.animation_clip_selectors().snapshot();
    for (i, clip) in clips.iter().enumerate() {
        row(
            rows,
            i as i64,
            format!(
                "{}   ·   {:.2} s",
                clip,
                data.model.animation_duration(clip)
            ),
            i == slot,
        );
    }
    let Some(name) = clips.get(slot) else {
        data.info = "当前对象没有动画片段。请先在场景中选择导入的动画模型。".into();
        return;
    };
    data.clip = name.clone();
    data.duration = data.model.animation_duration(name);
    let Some(rig) = super::motion::rig(&data.model) else {
        return;
    };
    let Some(clip) = rig.clips().get(slot) else {
        return;
    };
    let joints: usize = rig.skins().iter().map(|s| s.joints.len()).sum();
    let joint_nodes: std::collections::BTreeSet<_> = rig
        .skins()
        .iter()
        .flat_map(|s| s.joints.iter().map(|j| j.node))
        .collect();
    for &i in joint_nodes.iter().take(128) {
        let n = &rig.nodes()[i];
        let marker = studio_ui::BoneMarker {
            node: i as i64,
            selector: format!("#{}", n.source_node),
            parent_node: n
                .parent
                .map(|parent| format!("#{}", rig.nodes()[parent].source_node))
                .unwrap_or_default(),
            label: data.model.node_at(i64::from(n.source_node)).name,
            selected: clip.tracks.get(track).is_some_and(|t| t.node == i),
            track: clip
                .tracks
                .iter()
                .position(|t| t.node == i)
                .map_or(-1, |t| t as i64),
        };
        bones.push(marker);
    }
    for (i, n) in rig.nodes().iter().take(512).enumerate() {
        let info = data.model.node_at(i64::from(n.source_node));
        let kind = if joint_nodes.contains(&i) {
            "关节"
        } else if n.mesh.is_some() {
            "网格"
        } else {
            "节点"
        };
        let parent = n.parent.map_or("根".into(), |v| format!("#{v}"));
        let _ = writeln!(data.rig, "#{i}   {kind}   {}    ←   {parent}", info.name);
    }
    if rig.nodes().len() > 512 {
        data.rig.push_str("仅显示前 512 个节点");
    }

    data.stats = format!(
        "{} 个节点    ·    {} 个关节    ·    {} 条变换轨道    ·    {} 条形态轨道",
        rig.nodes().len(),
        joints,
        clip.tracks.len(),
        clip.morph_tracks.len()
    );
    for (i, t) in clip.tracks.iter().enumerate() {
        let label = rig
            .nodes()
            .get(t.node)
            .map(|n| data.model.node_at(i64::from(n.source_node)).name)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("节点 {}", t.node));
        row(
            lines,
            i as i64,
            format!("{}  /  {:?}  ·  {} 键", label, t.property, t.times.len()),
            i == track,
        );
    }
    let Some(t) = clip.tracks.get(track) else {
        return;
    };
    let cubic = t.interpolation == MeshInterpolation::CubicSpline;
    let count = if t.property == xrack_runtime::scene3d::MeshAnimationProperty::Rotation {
        4
    } else {
        3
    };
    let mut ranges = [(f32::INFINITY, f32::NEG_INFINITY); 4];
    for key in t
        .values
        .iter()
        .skip(usize::from(cubic))
        .step_by(if cubic { 3 } else { 1 })
    {
        for (i, (lo, hi)) in ranges.iter_mut().take(count).enumerate() {
            *lo = lo.min(key[i]);
            *hi = hi.max(key[i]);
        }
    }
    let axis = requested.filter(|i| *i < count).unwrap_or_else(|| {
        (0..count)
            .max_by(|&a, &b| {
                let span = |i: usize| ranges[i].1 - ranges[i].0;
                span(a).total_cmp(&span(b)).then(b.cmp(&a))
            })
            .unwrap_or_default()
    });
    data.axis = axis as i64;
    data.axes = count as i64;
    let keys = t
        .times
        .iter()
        .enumerate()
        .filter_map(|(i, &time)| {
            let v = t.values.get(if cubic { i * 3 + 1 } else { i })?;
            Some((time as f64, v[axis] as f64))
        })
        .collect::<Vec<_>>();
    data.info = format!(
        "轨道 {}    ·    {:?}    ·    {} 个关键帧    ·    {} 分量",
        track + 1,
        t.interpolation,
        keys.len(),
        ["X", "Y", "Z", "W"][axis]
    );
    if keys.is_empty() {
        return;
    }
    let min = keys.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let max = keys.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    let mut previous = None;
    let step = keys.len().div_ceil(400);
    for (i, &(time, value)) in keys.iter().enumerate() {
        if i % step != 0 && i + 1 != keys.len() {
            continue;
        }
        let x = 4. + 432. * (time / data.duration.max(1e-6)).clamp(0., 1.);
        let y = if max > min {
            56. - 50. * (value - min) / (max - min)
        } else {
            31.
        };
        if let Some(prior) = previous
            && t.interpolation == MeshInterpolation::Step
        {
            let _ = write!(data.curve, " L{x:.1} {prior:.1}");
        }
        let _ = write!(
            data.curve,
            "{} {x:.1} {y:.1}",
            if i == 0 { "M" } else { " L" }
        );
        if step == 1 && keys.len() < 80 {
            let _ = write!(data.dots, "M{x:.1} {:.1} v5 ", y - 2.5);
        }
        previous = Some(y);
    }
}

impl Editor {
    pub(super) fn material_info(&self, id: u32, map: &WorldMap, data: &mut BenchData) {
        let Some(graph) = (match materials::effective(map, id) {
            Ok(v) => v,
            Err(e) => {
                data.info = e.to_string();
                data.warning = true;
                return;
            }
        }) else {
            data.info = "此对象没有材质图。可进入节点编辑器创建材质。".into();
            return;
        };
        let program = match graph.surface_program() {
            Ok(v) => v,
            Err(e) => {
                data.info = format!("材质编译失败 · {e}");
                data.warning = true;
                return;
            }
        };
        if let Err(reason) = xrack_resources::prepare_material_shader(&program.source) {
            data.warning = true;
            data.info = "WGSL 校验失败，请查看着色器诊断".into();
            data.code = format!("{reason}\n\n{}", program.source);
            return;
        }
        data.finish = program.bind(play::visual(map, id).unwrap_or_default().tint, |key| {
            self.images.get(key).cloned()
        });
        data.code = program.source.to_string();
        let textures = program
            .textures
            .iter()
            .chain(program.normal.iter().map(|(key, _)| key))
            .collect::<Vec<_>>();
        data.stats = format!(
            "{} / {} 活跃节点    ·    {} 个纹理输入    ·    WGSL {} 行",
            program.active_nodes,
            graph.graph.nodes.len(),
            textures.len(),
            program.source.lines().count()
        );
        let mut report = Vec::new();
        for key in textures {
            if !self.images.contains_key(key) {
                report.push(format!("纹理未加载   {key}"));
            }
        }
        let unused = graph.graph.nodes.len().saturating_sub(program.active_nodes);
        if unused != 0 {
            report.push(format!("{unused} 个节点未接入输出"));
        }
        data.warning = !report.is_empty();
        if report.is_empty() {
            report.push("图结构和 WGSL 校验通过".into());
        }
        data.info = format!(
            "粗糙度  {:.2}    金属度  {:.2}    发光  {:.2}\n{}",
            program.roughness as f64 / 255.,
            program.metal as f64 / 255.,
            program.glow as f64 / 255.,
            report.join("\n")
        );
    }

    pub(super) fn publish_work(&mut self, ui: &mut Studio) -> io::Result<()> {
        let state = &self.bench;
        let id = state.actor.unwrap_or_default();
        let map = self.doc.current();
        let mesh_key = play::visual(map, id)
            .and_then(|v| v.model.key().map(str::to_string))
            .or_else(|| {
                map.objects
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.kind.clone())
            })
            .unwrap_or_default();
        let mut data = BenchData {
            title: if id == 0 {
                "未选择对象".into()
            } else {
                title(map, id)
            },
            k: 1.,
            visual_size: 1.5,
            ..Default::default()
        };
        let model = self.assets.get(&mesh_key).map(|m| {
            self.edited_models
                .model(map, id, &mesh_key, m, &self.assets)
        });
        geometry(map, id, &mesh_key, model.as_ref(), &mut data);
        let mut rows = vec![];
        let mut lines = vec![];
        let mut bones = Vec::new();
        match state.mode {
            1 => {
                data.shortcuts = self.shortcut_rows().into();
                for (key, name) in COMMANDS {
                    row(&mut rows, -key, name.into(), false)
                }
                for (object, depth) in map.hierarchy() {
                    row(
                        &mut rows,
                        object.into(),
                        format!("{}{}", "  ".repeat(depth.min(5)), title(map, object)),
                        object == id,
                    )
                }
                data.stats = format!(
                    "{} 个对象    ·    {} 个预制体    ·    {} 个模型",
                    map.objects.len(),
                    map.scene.prefabs().len(),
                    self.assets.len()
                );
                data.info = "用 .Animator 查找组件，用 @ 查找模型。点击结果可跳到所在场景。".into();
            }
            2 => {
                if let Some(instance) = map.scene.parent(id) {
                    let index = instance.prefab();
                    let def = &map.scene.prefabs()[index];
                    let parent = def.base().map(|k| map.scene.prefabs()[k].name.as_str());
                    data.variant = parent.is_some();
                    data.stats = format!(
                        "{}    ·    {} 个直接成员    ·    {} 处覆盖",
                        def.name,
                        def.len(),
                        map.prefab_overrides(id)?.len()
                    );
                    data.info = format!(
                        "基础模板   {}\n嵌套 {} 项    ·    共 {} 个实例",
                        parent.unwrap_or("无"),
                        def.nested_count(),
                        map.scene
                            .instances()
                            .iter()
                            .filter(|g| g.prefab() == index)
                            .count()
                    );
                    let scope = super::members(map, id)?;
                    for (member, depth) in map
                        .hierarchy()
                        .into_iter()
                        .filter(|(k, _)| scope.contains(k))
                    {
                        row(
                            &mut rows,
                            member.into(),
                            format!("{}{}", "  ".repeat(depth.min(5)), title(map, member)),
                            member == id,
                        )
                    }
                } else {
                    data.info = "选中一个子树并点击视口下方的「创建预制体」。".into();
                }
            }
            3 => {
                for (i, key) in self.assets.keys().enumerate() {
                    row(
                        &mut rows,
                        i as i64,
                        key.clone(),
                        state.model.as_ref() == Some(key),
                    );
                }
                if let Some(key) = &state.model {
                    let asset = self.assets.get(key).ok_or_else(|| invalid("未找到模型"))?;
                    geometry(map, id, key, Some(asset), &mut data);
                    data.title = key.clone();
                    if let Some(study) = state.study.as_ref().filter(|s| s.matches(asset)) {
                        data.study_open = true;
                        data.study_pending = study.pending;
                        data.study_rows = study
                            .rows
                            .iter()
                            .enumerate()
                            .map(|(i, label)| Entry {
                                slot: i as i64,
                                key: i as i64,
                                chosen: !label.contains("未通过"),
                                label: label.clone(),
                            })
                            .collect::<Vec<_>>()
                            .into();
                    }
                    let source = self
                        .sources
                        .source(key)
                        .ok_or_else(|| invalid("未找到源文件"))?;
                    let mut bad = 0;
                    for (i, input) in source.inputs.iter().enumerate() {
                        let missing = !input.is_file();
                        bad += usize::from(missing);
                        row(
                            &mut lines,
                            i as i64,
                            format!(
                                "{}{}   ·   {} 个模型",
                                if missing { "失效  " } else { "" },
                                input.file_name().unwrap_or_default().to_string_lossy(),
                                self.sources.affected(input).count()
                            ),
                            missing,
                        );
                    }
                    data.inputs = lines.len() as i64;
                    let model = self
                        .palette
                        .iter()
                        .position(|k| k == key)
                        .ok_or_else(|| invalid("资源不在目录"))?;
                    for (index, scene) in self.levels.catalog.names().iter().enumerate() {
                        if let Some(level) = self.level_map(index) {
                            let count = self.users_of(level, model).len();
                            let layers = level
                                .scene
                                .foliage_meshes
                                .values()
                                .filter(|v| *v == key)
                                .count();
                            if count + layers > 0 {
                                row(
                                    &mut lines,
                                    index as i64,
                                    format!("{scene}   ·   {count} 个对象 / {layers} 层"),
                                    index == self.levels.index,
                                );
                            }
                        }
                    }
                    for item in &lines {
                        let y = 21
                            + 51 * if item.slot < data.inputs {
                                item.slot
                            } else {
                                item.slot - data.inputs
                            };
                        if item.slot < data.inputs {
                            let _ = write!(data.curve, "M222 {y} C248 {y} 249 89 280 89 ");
                        } else {
                            let _ = write!(data.curve, "M452 89 C478 89 480 {y} 509 {y} ");
                        }
                    }
                    data.warning = bad != 0;
                    data.stats = format!(
                        "{} 个输入    ·    {} 个场景    ·    {} 个失效文件",
                        data.inputs,
                        lines.len() as i64 - data.inputs,
                        bad
                    );
                    data.info = source.file.to_string_lossy().into_owned();
                    if let Some(review) = self.impact.as_ref().filter(|p| p.key == *key) {
                        data.info = review.summary.clone();
                        data.review_import = true;
                    }
                } else {
                    data.info = "项目内没有模型，请先通过内容浏览器导入。".into();
                }
            }
            4 => {
                for p in &map.objects {
                    if id == p.id
                        || map.scene.components(p.id).is_some_and(|c| {
                            c.contains_key("MaterialGraph") || c.contains_key("MaterialInstance")
                        })
                    {
                        row(&mut rows, p.id.into(), title(map, p.id), p.id == id);
                    }
                }
                self.material_info(id, map, &mut data);
            }
            5 => {
                animation(
                    &mut data,
                    &mut rows,
                    &mut lines,
                    state.clip,
                    state.channel,
                    state.axis,
                    &mut bones,
                );
                let control = &state.rig;
                let profile = play::read::<xrack_game::motion::ControlRig>(map, id, "ControlRig")
                    .unwrap_or_default();
                data.live_rig = profile.live;
                data.limit = 180;
                let mut report = String::new();
                let label = |node: u32| data.model.node_at(i64::from(node)).name;
                if let Some(node) = control.source {
                    let _ = writeln!(report, "驱动源   {}", label(node));
                }
                for d in &profile.drivers {
                    let _ = writeln!(
                        report,
                        "{} → {}   {}%",
                        label(d.source),
                        label(d.target),
                        d.weight
                    );
                }
                for f in &profile.contacts {
                    let _ = writeln!(
                        report,
                        "{}   ·   {}   ·   {} 段",
                        label(f.node),
                        if f.ground { "贴地" } else { "固定" },
                        f.links
                    );
                }
                for l in &profile.limits {
                    let _ = writeln!(report, "{}   ·   限制 {}°", label(l.node), l.degrees);
                }
                data.rig.insert_str(0, &report);
                if let Some(i) = control.node
                    && let Some(n) = super::motion::rig(&data.model).and_then(|r| r.nodes().get(i))
                    && let Some(l) = profile.limits.iter().find(|l| l.node == n.source_node)
                {
                    data.limit = l.degrees.into();
                }
                let library =
                    play::read::<xrack_game::motion::MotionMatching>(map, id, "MotionMatching")
                        .unwrap_or_default();
                data.gait_count = library.clips.len() as i64;
                data.gait_member = library.clips.iter().any(|p| p.clip == data.clip);
                data.driving =
                    play::read::<xrack_game::motion::RootMotion>(map, id, "RootMotion").is_some();
                data.rig_mode = control.mode;
                data.rig_axis = control.axis as i64;
                data.rig_links = control.links as i64;
                data.rig_flip = control.flip;
                for marker in &mut bones {
                    if let Some(i) = control.node {
                        marker.selected = marker.node == i as i64;
                    }
                    if marker.selected {
                        data.joint = marker.label.clone();
                    }
                }
                ui.set_work_seconds(ui.get_work_seconds().clamp(0., data.duration));
                if let Some(anim) = play::read::<Animator>(map, id, "Animator") {
                    data.binding = format!(
                        "待机  {}    移动  {}    施放  {}    受击  {}    倒地  {}",
                        anim.idle, anim.travel, anim.cast, anim.hurt, anim.fallen
                    );
                }
            }
            10 => {
                if let Err(e) = self.instance_preview(id, &mut data, &mut rows, &mut lines) {
                    data.info = e.to_string();
                    data.warning = true;
                }
            }
            9 => state.effect.publish(&mut data, &mut rows, &mut lines),
            8 => self.publish_transfer(&mut data, &mut rows, &mut lines),
            7 => self.publish_space(&mut data, &mut rows, &mut lines),
            6 => {
                data.radius = state.shape.radius.into();
                data.bounce = state.shape.bounce.into();
                data.sphere = state.shape.shape == play::Geometry::Sphere;
                data.gravity = state.gravity;
                data.spherical = state.joint.spherical;
                let target = state.joint.target.id();
                row(&mut rows, 0, "无关节".into(), target.is_none());
                for p in map
                    .objects
                    .iter()
                    .filter(|p| p.id != id && play::collider(map, p.id).is_some())
                {
                    row(
                        &mut rows,
                        p.id.into(),
                        title(map, p.id),
                        target == Some(p.id),
                    );
                }
                data.stats = format!(
                    "{}    ·    半径 {} cm    ·    回弹 {}%",
                    if data.sphere { "球形" } else { "立方体" },
                    data.radius,
                    data.bounce
                );
                data.info = target.map_or_else(
                    || "独立刚体    /    选择左侧碰撞体可连接关节".into(),
                    |key| {
                        format!(
                            "{}关节    →    {}     ·     锚点  ({}, {}, {}) cm",
                            if data.spherical { "球形" } else { "固定" },
                            title(map, key),
                            state.joint.anchor_x,
                            state.joint.anchor_y,
                            state.joint.anchor_z
                        )
                    },
                );
            }
            _ => return Err(invalid("无效的工作台页面")),
        }
        let query = ui.get_work_query().trim().to_lowercase();
        rows.retain(|r| r.label.to_lowercase().contains(&query));
        if state.mode == 1 {
            if query.starts_with(['#', '@', '.', '/', '!']) {
                rows.clear();
            }
            self.append_matches(&query, &mut rows);
        }
        for (i, r) in rows.iter_mut().enumerate() {
            r.slot = i as i64;
        }
        self.show_tabs(ui);
        ui.set_work_bones(bones);
        ui.set_work_rows(rows);
        ui.set_work_lines(lines);
        ui.set_work_data(data);
        ui.set_work_mode(state.mode);
        Ok(())
    }
}
