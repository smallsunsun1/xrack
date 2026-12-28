//! Publish only the active Cargo package's cooked view and declared world.
//! The platform linker sees neither archive.
use super::{build::WebFont, invalid, studio};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
use xrack_assets::native::{Pack, Source, Writer};

fn project_inputs(root: &Path) -> io::Result<BTreeSet<String>> {
    let mut names = BTreeSet::from([String::from("game.json")]);
    for level in studio::ProjectDocument::levels(root)? {
        names.insert(format!("{level}.tmj"));
    }
    if root.join("assets.json").try_exists()? {
        names.insert("assets.json".into());
        let library = studio::game_content::Library::open(root)?;
        library.validate()?;
        for (_, asset) in library.db.iter() {
            for input in &asset.inputs {
                names.insert(
                    input
                        .to_str()
                        .ok_or_else(|| invalid("Invalid game asset name"))?
                        .to_owned(),
                );
            }
        }
    }
    Ok(names)
}

/// Read project files only under the selected root. Do not follow a moved
/// or linked input after validating the project.
fn regular(root: &Path, name: &str) -> io::Result<PathBuf> {
    let mut path = root.to_owned();
    for component in name.split('/') {
        if matches!(component, "" | "." | "..") || component.contains(['\\', ':', '\0']) {
            return Err(invalid("Invalid project path"));
        }
        path.push(component);
        let meta = path.symlink_metadata()?;
        if meta.is_symlink() {
            return Err(invalid("Linked files cannot be packaged"));
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(invalid("Linked files cannot be packaged"));
            }
        }
    }
    if !path.is_file() || !path.canonicalize()?.starts_with(root) {
        return Err(invalid("Project file escapes its package"));
    }
    Ok(path)
}

fn package_fonts(
    writer: &mut Writer,
    root: &Path,
    dest: &Path,
    fonts: &[WebFont],
) -> io::Result<()> {
    if fonts.is_empty() {
        return Ok(());
    }
    // TextSystem::from_fonts accepts eight fallback faces.
    if fonts.len() > 8 {
        return Err(invalid("Choose at most eight web fonts"));
    }
    let root = root.canonicalize()?;
    let notices = dest.join("licenses").join("fonts");
    fs::create_dir_all(&notices)?;
    for (i, spec) in fonts.iter().enumerate() {
        let file = regular(&root, &spec.file)?;
        let notice = regular(&root, &spec.license)?;
        if !matches!(
            file.extension().and_then(|v| v.to_str()),
            Some("ttf" | "otf")
        ) || !matches!(
            notice.extension().and_then(|v| v.to_str()),
            Some("txt" | "md")
        ) || fs::read_to_string(&notice)?.trim().is_empty()
        {
            return Err(invalid("Choose a TTF or OTF file and its text license"));
        }
        let mut font = File::open(&file)?;
        use std::io::{Read, Seek};
        let mut header = [0; 4];
        font.read_exact(&mut header)?;
        if !matches!(&header, b"OTTO" | b"\x00\x01\x00\x00") {
            return Err(invalid("Invalid web font header"));
        }
        font.rewind()?;
        writer.project_file(&format!("xrack/fonts/{i}"), font)?;
        fs::copy(notice, notices.join(format!("{i}.txt")))?;
    }
    Ok(())
}

pub(super) fn stage(
    root: &Path,
    native: &Path,
    dest: &Path,
    package: &Path,
    fonts: &[WebFont],
) -> io::Result<()> {
    let root = root.canonicalize()?;
    let native = native.canonicalize()?;
    let output = dest.join("content");
    fs::create_dir(&output)?;
    let view = output.join("xrack_ui.xra");
    fs::copy(regular(&native, "xrack_ui.xra")?, &view)?;
    Pack::verify_view(Source::file(File::open(&view)?)?)?;
    let world = output.join("world.xra");
    let mut writer = Writer::create(
        &world,
        |_| Err("Unexpected image in project archive".into()),
    )?;
    for name in project_inputs(&root)? {
        writer.project_file(&name, File::open(regular(&root, &name)?)?)?;
    }
    package_fonts(&mut writer, package, dest, fonts)?;
    writer.finish()?;
    let installed = Pack::project(Source::file(File::open(&world)?)?)?;
    installed.verify()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_font_is_staged_as_data_with_its_notice() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let face = b"\x00\x01\x00\x00fixture";
        fs::write(root.join("font.ttf"), face)?;
        fs::write(root.join("notice.txt"), "License fixture")?;
        let file = root.join("world.xra");
        let mut writer = Writer::create(&file, |_| Err("unexpected image".into()))?;
        writer.project_file("game.json", &b"{}"[..])?;
        let font = WebFont {
            file: "font.ttf".into(),
            license: "notice.txt".into(),
        };
        let mut missing = font.clone();
        missing.license = "../missing.txt".into();
        assert!(package_fonts(&mut writer, root, root, &[missing]).is_err());
        assert!(package_fonts(&mut writer, root, root, &vec![font.clone(); 9]).is_err());
        package_fonts(&mut writer, root, root, &[font])?;
        writer.finish()?;
        let world = Pack::project(Source::file(File::open(file)?)?)?;
        assert_eq!(world.project_file("xrack/fonts/0")?, face);
        assert_eq!(
            fs::read_to_string(root.join("licenses/fonts/0.txt"))?,
            "License fixture"
        );
        assert!(world.project_file("notice.txt").is_err());
        Ok(())
    }
}
