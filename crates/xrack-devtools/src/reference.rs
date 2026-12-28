//! Read-only references have a closed URI grammar. No URI maps to a file path.
use crate::{Workspace, language};
use serde_json::{Value, json};

const COMPONENTS: &str = "xrack://builtin/components";
const COMPONENT: &str = "xrack://builtin/components/";

impl Workspace {
    fn project_uri(&self) -> String {
        format!("xrack://workspace/{}/project", self.id())
    }

    pub fn resources(&self) -> Value {
        json!([
            {"uri":self.project_uri(), "mimeType":"application/json", "name":"XRack project",
             "description":"Bound workspace, supported sources and enabled operations."},
            {"uri":COMPONENTS,"mimeType":"application/json","name":"XRack built-in components",
             "description":"Sorted component names for the installed compiler."}
        ])
    }

    pub fn resource_templates() -> Value {
        json!([{"uriTemplate":"xrack://builtin/components/{component}","name":"XRack component reference",
                "mimeType":"application/json","description":"Exact built-in name from the component index."}])
    }

    pub fn read_resource(&self, uri: &str) -> Option<Value> {
        if uri == self.project_uri() {
            return Some(self.describe());
        }
        if uri == COMPONENTS {
            return Some(json!({"components":language::component_names()}));
        }
        let name = uri.strip_prefix(COMPONENT)?;
        if !language::component_names().contains(&name) {
            return None;
        }
        language::component(name, None).ok()
    }
}
