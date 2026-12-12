//! File references for an ordinary texture or six cubemap faces.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TextureMipmaps {
    Authored,
    Generate,
}

impl TextureMipmaps {
    pub fn from_operation(name: &str) -> Option<Self> {
        Self::from_operation_kind(crate::operation::OperationKind::parse(name))
    }

    pub fn from_operation_kind(operation: crate::operation::OperationKind) -> Option<Self> {
        use crate::operation::OperationKind;
        match operation {
            OperationKind::TextureUrl => Some(Self::Authored),
            OperationKind::TextureMipUrl => Some(Self::Generate),
            _ => None,
        }
    }
}

pub const CUBE_FACE_NAMES: [&str; 6] = ["posx", "negx", "posy", "negy", "posz", "negz"];
pub const CUBE_FACE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "hdr"];

/// Expand a cubemap reference in +X, -X, +Y, -Y, +Z, -Z order.
pub fn cubemap_paths(source: &str) -> Result<Option<[String; 6]>, &'static str> {
    if source.contains(';') {
        let paths: [&str; 6] = source
            .split(';')
            .collect::<Vec<_>>()
            .try_into()
            .map_err(|_| "a cubemap requires exactly six image paths")?;
        if paths
            .iter()
            .any(|path| path.is_empty() || path.contains("%p"))
        {
            return Err("cubemap face paths must be nonempty and cannot contain %p");
        }
        Ok(Some(paths.map(str::to_owned)))
    } else if source.contains("%p") {
        Ok(Some(CUBE_FACE_NAMES.map(|face| source.replace("%p", face))))
    } else {
        Ok(None)
    }
}

/// Rebase each listed face while retaining the original source expression.
pub fn map_paths<E>(
    source: &str,
    mut map: impl FnMut(&str) -> Result<String, E>,
) -> Result<String, E> {
    if !source.contains(';') {
        return map(source);
    }
    source
        .split(';')
        .map(|path| {
            if path.is_empty() {
                Ok(String::new())
            } else {
                map(path)
            }
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|paths| paths.join(";"))
}
