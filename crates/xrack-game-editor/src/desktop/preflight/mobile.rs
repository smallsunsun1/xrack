//! A generated package only imports native labels explicitly registered by
//! the trusted Studio distribution. A catalog may select but never define one.
use super::{GameProfile, invalid};
use std::{
    collections::BTreeSet,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::Path,
};

impl GameProfile {
    pub fn allow_mobile<M: crate::GameModule>(
        self,
        label: &'static str,
        ty: &'static str,
    ) -> io::Result<Self> {
        if !label.starts_with("//")
            || !label.contains(':')
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_/-:.".contains(&b))
            || !ty.contains("::")
            || !ty.split("::").all(|part| {
                part.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                    && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
        {
            return Err(invalid(
                "Expected a local Bazel target and a Rust module type path",
            ));
        }
        let mut profile = self.allow::<M>()?;
        profile.mobile.insert(M::ID, (label, ty));
        Ok(profile)
    }
}

pub(super) fn write(
    source: &Path,
    out: &Path,
    cooked: &Path,
    profile: &GameProfile,
) -> io::Result<()> {
    let mut deps = BTreeSet::new();
    let mut registrations = String::new();
    for module in profile.modules() {
        let Some(&(target, ty)) = profile.mobile.get(module.id.as_str()) else {
            return Err(io::Error::other(format!(
                "Register {} with allow_mobile before exporting a player",
                module.id
            )));
        };
        deps.insert(target);
        registrations.push_str(&format!(".allow::<{ty}>()?"));
    }
    let index = xrack_assets::cook::CookIndex::read(cooked)?;
    let mut files = String::new();
    let mut names = BTreeSet::new();
    for file in index.paths() {
        let name = file
            .to_str()
            .ok_or_else(|| invalid("Non-Unicode package path"))?;
        if name.split('/').any(|s| {
            s.starts_with('.')
                || matches!(
                    s.to_ascii_lowercase().as_str(),
                    "build" | "build.bazel" | "module.bazel" | "workspace" | "workspace.bazel"
                )
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
        }) || !names.insert(name.to_ascii_lowercase())
        {
            return Err(io::Error::other(format!(
                "Non-portable mobile package path: {name}"
            )));
        }
        files.push_str(&format!(
            "        {name:?} => Ok(include_bytes!(\"bundle/payload/{name}\")),\n"
        ));
    }
    let mut id = DefaultHasher::new();
    source.hash(&mut id);
    let build = include_str!("../../../../../templates/studio-mobile/BUILD.bazel.in")
        .replace("@ID@", &format!("dev.xrack.player.p{:016x}", id.finish()))
        .replace("@DEPS@", &serde_json::to_string(&deps)?);
    let main = include_str!("../../../../../templates/studio-mobile/main.rs.in")
        .replace("@MODULES@", &registrations)
        .replace("@FILES@", &files);
    fs::create_dir(out)?;
    fs::write(out.join("BUILD.bazel"), build)?;
    fs::write(out.join("main.rs"), main)?;
    fs::rename(cooked, out.join("bundle"))
}
