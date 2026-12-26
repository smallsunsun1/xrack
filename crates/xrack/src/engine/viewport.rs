//! Bridge ECS projection and authored scene trees without editing the UI's
//! own extension list. Only the path to the selected viewport is copied.
use super::*;
use crate::runtime::{Component, ItemKind, Node, Value};

pub(super) fn locate(root: &Node, target: Option<&str>) -> Result<Vec<usize>, String> {
    fn walk(
        node: &Node,
        target: Option<&str>,
        path: &mut Vec<usize>,
        found: &mut Option<Vec<usize>>,
    ) -> Result<(), String> {
        if node.kind == ItemKind::SceneView3D
            && target.is_none_or(|name| node.element_id() == Some(name))
        {
            if found.is_some() {
                return Err(
                    "multiple matching SceneView3D nodes, select a unique viewport id".into(),
                );
            }
            *found = Some(path.clone());
        }
        for (i, child) in node.materialized_children() {
            path.push(i);
            walk(child, target, path, found)?;
            path.pop();
        }
        Ok(())
    }
    let mut path = None;
    walk(root, target, &mut Vec::new(), &mut path)?;
    path.ok_or_else(|| format!("missing SceneView3D viewport {target:?}"))
}

fn bind(root: &Node, target: Option<&str>, names: Vec<String>) -> Result<Node, String> {
    let mut result = root.clone();
    if names.is_empty() {
        return Ok(result);
    }
    let path = locate(root, target)?;
    bind_at(&mut result, &path, names)?;
    Ok(result)
}

pub(super) fn bind_at(root: &mut Node, path: &[usize], names: Vec<String>) -> Result<(), String> {
    let mut view = root;
    for &i in path {
        view = view
            .child_at_mut(i)
            .ok_or("viewport disappeared during extraction")?;
    }
    if view.scene_internal_passes_disabled() {
        return Err("the viewport disables internal render passes".into());
    }
    let mut extensions = view.strings("render-extensions").to_vec();
    for name in names {
        if !extensions.contains(&name) {
            extensions.push(name);
        }
    }
    view.properties
        .insert("render-extensions", Value::StringList(extensions));
    Ok(())
}

impl RenderWorld {
    /// Return a copy-on-write snapshot for a renderer. Pass None when the
    /// component has one scene viewport. Always start from the authored root.
    pub fn scene(&self, root: &Node, target: Option<&str>) -> Result<Node, String> {
        bind(root, target, self.extensions())
    }
}

impl<H: GameHost, S: WorldStage> GameRuntime<H, S> {
    /// Advance once, publish the latest ECS projection into the selected
    /// viewport, then submit the authored scene including its UI and HUD.
    pub fn render_frame<C: Component + ?Sized, R>(
        &mut self,
        elapsed: Duration,
        renderer: &mut Renderer,
        component: &C,
        viewport: Option<&str>,
        submit: impl FnOnce(&mut Renderer, &Node) -> Result<R, String>,
    ) -> Result<(R, FrameSample), GameError> {
        self.frame(elapsed, renderer, |renderer, names| {
            let scene = bind(&component.render_shared(), viewport, names)?;
            submit(renderer, &scene)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn automatic_mount_is_scoped_and_preserves_the_source() {
        let mut root = Node::new("Window", None);
        let mut a = Node::new("SceneView3D", Some("one"));
        a.properties
            .insert("render-extensions", Value::StringList(vec!["tools".into()]));
        root.children.push(a);
        root.children.push(Node::new("SceneView3D", Some("two")));
        assert!(bind(&root, None, vec!["asset".into()]).is_err());
        assert!(bind(&root, Some("missing"), vec!["asset".into()]).is_err());
        let bound = bind(&root, Some("one"), vec!["asset".into(), "tools".into()]).unwrap();
        assert_eq!(
            bound.children[0].strings("render-extensions"),
            ["tools", "asset"]
        );
        assert!(bound.children[1].strings("render-extensions").is_empty());
        assert_eq!(root.children[0].strings("render-extensions"), ["tools"]);
    }
}
