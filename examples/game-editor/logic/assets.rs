//! Portable, explicitly published XRack templates. Instances retain their
//! compiled source snapshot until the user pulls a revision into a scene.
use super::{ActorSource, NAME, Projection, Studio, host, invalid, library};
use crate::{Editor, play};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::Path,
};
use xrack_ecs::{FieldEdit, Registry};
use xrack_game::map::WorldMap;

pub(crate) const FILE: &str = "blueprints.json";
const LIMIT: usize = 2 * 1024 * 1024;
type Params = BTreeMap<String, String>;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Template {
    Source(String),
    Variant { parent: String, defaults: Params },
}
#[derive(Default, Clone)]
pub(crate) struct Catalog {
    entries: BTreeMap<String, Template>,
    baseline: Option<Vec<u8>>,
    selected: String,
}

fn bytes(root: &Path) -> io::Result<Option<Vec<u8>>> {
    let file = root.join(FILE);
    match file.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
        Ok(m) if !m.is_file() || m.len() > LIMIT as u64 => Err(invalid("项目蓝图文件无效或过大")),
        Ok(_) => Ok(Some(fs::read(file)?)),
    }
}

fn kind(text: &str) -> Option<&'static str> {
    if matches!(text, "true" | "false") {
        Some("bool")
    } else if text.parse::<i64>().is_ok() {
        Some("int")
    } else if text.contains(['.', 'e', 'E']) && text.parse::<f64>().is_ok_and(f64::is_finite) {
        Some("float")
    } else {
        None
    }
}

// Use source ranges supplied by the graph projection. Only literal top-level
// locals in tick are parameters. Expressions and event locals stay private.
fn parameters(doc: &Projection) -> BTreeMap<String, std::ops::Range<usize>> {
    doc.nodes
        .iter()
        .skip(1)
        .take_while(|n| n.parent.is_some())
        .filter_map(|n| {
            if n.depth != 2 || !n.label.starts_with("let  ") {
                return None;
            }
            let r = n.inputs.first()?.text.clone();
            kind(doc.text[r.clone()].trim())?;
            Some((n.outputs.first()?.clone(), r))
        })
        .collect()
}
fn apply(source: &str, params: &Params) -> io::Result<String> {
    if params.is_empty() {
        return Ok(source.to_owned());
    }
    let doc = Projection::parse(source)?;
    let keys = parameters(&doc);
    let mut changes = Vec::new();
    for (key, value) in params {
        let range = keys
            .get(key)
            .ok_or_else(|| io::Error::other(format!("参数 {key} 缺失或不再是字面量")))?;
        if kind(value) != kind(source[range.clone()].trim()) {
            return Err(io::Error::other(format!("参数 {key} 的类型不匹配")));
        }
        changes.push((range.clone(), value));
    }
    changes.sort_by_key(|v| std::cmp::Reverse(v.0.start));
    let mut result = source.to_owned();
    for (range, value) in changes {
        result.replace_range(range, value);
    }
    Ok(result)
}
fn decode(s: &str) -> io::Result<Params> {
    if s.is_empty() {
        Ok(Params::new())
    } else {
        serde_json::from_str(s).map_err(io::Error::other)
    }
}
fn check(name: &str) -> io::Result<()> {
    if name.is_empty()
        || name.chars().count() > 40
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(invalid(
            "请输入 1 至 40 个字母、数字、下划线或短横线作为名称",
        ));
    }
    Ok(())
}

impl Catalog {
    pub(crate) fn load(root: &Path, registry: &Registry) -> io::Result<Self> {
        let Some(data) = bytes(root)? else {
            return Ok(Self::default());
        };
        let entries = serde_json::from_slice(&data).map_err(io::Error::other)?;
        let catalog = Self {
            entries,
            baseline: Some(data),
            selected: String::new(),
        };
        catalog.validate(registry)?;
        Ok(catalog)
    }
    fn resolve(&self, name: &str) -> io::Result<String> {
        let mut key = name;
        let mut chain = Vec::new();
        loop {
            if chain.len() > 16 {
                return Err(invalid("蓝图继承链循环或超过 16 层"));
            }
            match self
                .entries
                .get(key)
                .ok_or_else(|| io::Error::other(format!("找不到项目蓝图 {key}")))?
            {
                Template::Source(text) => {
                    let mut values = Params::new();
                    for params in chain.into_iter().rev() {
                        values.extend(params);
                    }
                    return apply(text, &values);
                }
                Template::Variant { parent, defaults } => {
                    chain.push(defaults.clone());
                    key = parent;
                }
            }
        }
    }
    fn validate(&self, registry: &Registry) -> io::Result<()> {
        if self.entries.len() > 128 {
            return Err(invalid("项目蓝图超过 128 个"));
        }
        for key in self.entries.keys() {
            check(key)?;
            let doc = Projection::parse(&self.resolve(key)?)?;
            host::check(&doc, registry)?;
        }
        Ok(())
    }
    fn save(&mut self, root: &Path) -> io::Result<()> {
        let data = serde_json::to_vec_pretty(&self.entries).map_err(io::Error::other)?;
        if data.len() > LIMIT {
            return Err(invalid("项目蓝图超过 2 MiB"));
        }
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        file.write_all(&data)?;
        file.as_file().sync_all()?;
        if bytes(root)? != self.baseline {
            return Err(invalid("项目蓝图已被其他窗口修改，请重新打开项目"));
        }
        if self.baseline.is_some() {
            file.persist(root.join(FILE)).map_err(|e| e.error)?;
        } else {
            file.persist_noclobber(root.join(FILE))
                .map_err(|e| e.error)?;
        }
        self.baseline = Some(data);
        Ok(())
    }
    pub(crate) fn export(&self, output: &Path) -> io::Result<()> {
        if let Some(data) = &self.baseline {
            fs::write(output.join(FILE), data)?;
        }
        Ok(())
    }
    pub(crate) fn display(&self, ui: &mut Studio, map: &WorldMap, id: u32) {
        let actor = play::read::<ActorSource>(map, id, NAME).unwrap_or_default();
        ui.set_asset_link(actor.blueprint.clone());
        if !ui.get_asset_shelf() {
            return;
        }
        ui.set_bp_entries(
            self.entries
                .iter()
                .enumerate()
                .map(|(i, (key, t))| studio_ui::Entry {
                    key: i as i64,
                    slot: i as i64,
                    chosen: key == &self.selected,
                    label: match t {
                        Template::Source(_) => key.clone(),
                        Template::Variant { parent, .. } => format!("{key}   ←   {parent}"),
                    },
                })
                .collect(),
        );
        let mut rows = Vec::new();
        if let Ok(text) = self.resolve(&self.selected)
            && let Ok(doc) = Projection::parse(&text)
        {
            let params = if actor.blueprint == self.selected {
                decode(&actor.parameters).unwrap_or_default()
            } else {
                Params::new()
            };
            for (i, (key, r)) in parameters(&doc).into_iter().enumerate() {
                let v = text[r].trim();
                rows.push(studio_ui::Entry {
                    slot: i as i64,
                    key: i as i64,
                    label: format!(
                        "{key}  ·  {}    {}{}",
                        kind(v).unwrap_or(""),
                        v,
                        params
                            .get(&key)
                            .map(|x| format!("  →  {x}"))
                            .unwrap_or_default()
                    ),
                    chosen: params.contains_key(&key),
                });
            }
        }
        ui.set_bp_params(rows);
        ui.set_bp_active(self.selected.clone());
    }
}

fn checked(
    c: &Catalog,
    reg: &Registry,
    map: &WorldMap,
    id: u32,
    name: &str,
    params: &Params,
) -> io::Result<String> {
    let text = apply(&c.resolve(name)?, params)?;
    let doc = Projection::parse(&text)?;
    library::check_member(reg, map, id, &doc)?;
    host::check(&doc, reg)?;
    Ok(text)
}

impl Editor {
    pub(super) fn asset_logic(
        &mut self,
        ui: &mut Studio,
        id: u32,
        action: &str,
        index: usize,
    ) -> io::Result<&'static str> {
        if self.session.is_some() || self.peer.is_some() {
            return Err(invalid("项目蓝图需要本地编辑模式"));
        }
        let actor = play::read::<ActorSource>(self.doc.current(), id, NAME);
        let reg = self.inspector.registry();
        let catalog = &self.levels.blueprints;
        let selected = catalog.selected.clone();
        let current = actor
            .as_ref()
            .filter(|a| a.blueprint == selected && !selected.is_empty());
        let mut params = current
            .map(|a| decode(&a.parameters))
            .transpose()?
            .unwrap_or_default();
        let mut link = selected.clone();
        let parameter = ui.get_bp_key().trim().to_string();
        let value = ui.get_bp_value().trim().to_string();
        match action {
            "xr-bp-open" => {
                self.levels.blueprints.selected = actor
                    .map(|a| a.blueprint)
                    .filter(|s| !s.is_empty())
                    .or_else(|| catalog.entries.keys().next().cloned())
                    .unwrap_or_default();
                ui.set_asset_shelf(true);
                ui.set_xr_shelf(false);
                ui.set_bp_key(String::new());
                ui.set_bp_value(String::new());
                ui.set_bp_name(String::new());
                return Ok("项目资产独立保存。实例变更由场景撤销和保存。");
            }
            "xr-bp-select" => {
                let key = catalog
                    .entries
                    .keys()
                    .nth(index)
                    .ok_or_else(|| invalid("所选资产已变化"))?
                    .clone();
                self.levels.blueprints.selected = key;
                ui.set_bp_key(String::new());
                ui.set_bp_value(String::new());
                return Ok("已选择项目蓝图");
            }
            "xr-bp-param" => {
                let doc = Projection::parse(&catalog.resolve(&selected)?)?;
                let (key, r) = parameters(&doc)
                    .into_iter()
                    .nth(index)
                    .ok_or_else(|| invalid("参数已变化"))?;
                ui.set_bp_value(
                    params
                        .get(&key)
                        .cloned()
                        .unwrap_or_else(|| doc.text[r].trim().into()),
                );
                ui.set_bp_key(key);
                return Ok("可修改标量参数值");
            }
            "xr-bp-create" | "xr-bp-derive" | "xr-bp-update" => {
                let name = if action == "xr-bp-update" {
                    selected.clone()
                } else {
                    ui.get_bp_name().trim().to_string()
                };
                check(&name)?;
                if action != "xr-bp-update" && catalog.entries.contains_key(&name) {
                    return Err(invalid("同名项目资产已存在"));
                }
                let item = if action == "xr-bp-derive" {
                    if !parameter.is_empty() {
                        params.insert(parameter, value);
                    }
                    if params.is_empty() {
                        return Err(invalid("请设置至少一个派生参数"));
                    }
                    Template::Variant {
                        parent: selected,
                        defaults: params,
                    }
                } else {
                    if action == "xr-bp-update"
                        && !matches!(catalog.entries.get(&name), Some(Template::Source(_)))
                    {
                        return Err(invalid("只能更新基础蓝图源码"));
                    }
                    Template::Source(actor.ok_or_else(|| invalid("请先挂载 XRack 逻辑"))?.source)
                };
                let mut next = catalog.clone();
                next.entries.insert(name.clone(), item);
                next.selected = name;
                next.validate(reg)?;
                if action == "xr-bp-update" {
                    for (file, map) in self.documents() {
                        for p in &map.objects {
                            if let Some(instance) = play::read::<ActorSource>(map, p.id, NAME)
                                && !instance.blueprint.is_empty()
                            {
                                checked(
                                    &next,
                                    reg,
                                    map,
                                    p.id,
                                    &instance.blueprint,
                                    &decode(&instance.parameters)?,
                                )
                                .map_err(|e| {
                                    io::Error::other(format!(
                                        "{} #{} · {e}",
                                        file.path().display(),
                                        p.id
                                    ))
                                })?;
                            }
                        }
                    }
                }
                let root = self
                    .levels
                    .directory
                    .as_deref()
                    .ok_or_else(|| invalid("请在项目中发布蓝图资产"))?;
                next.save(root)?;
                self.levels.blueprints = next;
                ui.set_bp_name(String::new());
                ui.set_bp_key(String::new());
                ui.set_bp_value(String::new());
                return Ok("已写入项目蓝图。已有实例可在对应场景拉取更新。");
            }
            "xr-bp-mount" => params.clear(),
            "xr-bp-override" if current.is_some() && !parameter.is_empty() => {
                params.insert(parameter, value);
            }
            "xr-bp-reset" if current.is_some() => {
                if parameter.is_empty() {
                    params.clear();
                } else {
                    params.remove(&parameter);
                }
            }
            "xr-bp-pull" if current.is_some() => {}
            "xr-bp-fork" if current.is_some() => {
                link.clear();
                params.clear();
            }
            _ => return Err(invalid("请选择已挂载的项目蓝图和参数")),
        }
        let source = if link.is_empty() {
            actor.ok_or_else(|| invalid("对象没有蓝图"))?.source
        } else {
            checked(catalog, reg, self.doc.current(), id, &link, &params)?
        };
        let encoded = if params.is_empty() {
            String::new()
        } else {
            serde_json::to_string(&params).map_err(io::Error::other)?
        };
        self.doc.edit(|m| {
            self.inspector.edit_many(
                m,
                id,
                NAME,
                &[
                    FieldEdit::Set("source", &source),
                    FieldEdit::Set("shared", ""),
                    FieldEdit::Set("blueprint", &link),
                    FieldEdit::Set("parameters", &encoded),
                ],
            )
        })?;
        self.panels.xr.load(ui, id, &source, 0);
        Ok("项目蓝图实例已更新，可撤销")
    }
}
