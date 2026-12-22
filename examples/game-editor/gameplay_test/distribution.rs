use super::{projects, studio};
use std::{collections::BTreeSet, fs, io, path::PathBuf};
use xrack_assets::{AssetDatabase, cook::CookIndex};
use xrack_game::scenes::ModuleRequirement;

#[test]
fn kit_checks_dependent_modules_and_portable_names() -> io::Result<()> {
    let profile = studio::GameProfile::new()?;
    let required = ModuleRequirement {
        id: "studio.birds".into(),
        version: 2,
    };
    let mut kit = studio::PlayerKit::host(&profile, &[])?;
    kit.optional_modules.insert(required.id.clone(), 2);
    let check = |k: &studio::PlayerKit| {
        k.check(
            &k.platform,
            &k.architecture,
            std::slice::from_ref(&required),
        )
    };
    check(&kit)?;
    kit.optional_modules.insert(required.id.clone(), 1);
    assert!(check(&kit).is_err());
    kit.fixed_modules.push(required.clone());
    check(&kit)?;
    kit.libraries = vec!["View.dll".into(), "view.dll".into()];
    assert!(check(&kit).is_err());
    for file in [
        "../data",
        "runtime.",
        "CONTENT.xrgame",
        "con.txt",
        "LPT1.dll",
        "PLAYER-KIT.json",
    ] {
        kit.libraries = vec![file.into()];
        assert!(check(&kit).is_err(), "{file}");
    }
    Ok(())
}

#[test]
fn assemble_foreign_kits_without_executing_them_or_overwriting_user_files() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("input");
    projects::create(&root, "patrol")?;
    let profile = studio::GameProfile::new()?;
    // Intentionally invalid executables. Only the local host may be used for
    // content validation, including when the metadata matches this machine.
    for (os, arch, exe) in [
        ("macos", "aarch64", "xrack-player"),
        ("windows", "x86_64", "xrack-player.exe"),
        ("linux", "x86_64", "xrack-player"),
    ] {
        let stage = tmp.path().join(format!("stage-{os}"));
        let archive = tmp.path().join(format!("kit-{os}"));
        let out = tmp.path().join(format!("shipping-{os}"));
        fs::create_dir(&stage)?;
        let mut kit = studio::PlayerKit::host(&profile, &[])?;
        kit.platform = os.into();
        kit.architecture = arch.into();
        fs::write(stage.join("player-kit.json"), serde_json::to_vec(&kit)?)?;
        fs::write(stage.join(exe), b"opaque test payload")?;
        let mut db = AssetDatabase::default();
        db.register(
            "player",
            "player-kit.json".into(),
            BTreeSet::from([PathBuf::from(exe)]),
        )?;
        CookIndex::build(&db, &stage, "xrack-desktop-kit-v1")?.publish(&stage, None, &archive)?;
        let assemble = |target: &str, abi: &str| {
            studio::assemble_player(&root, &archive, &out, target, abi, 2, profile.clone())
        };
        assert!(assemble(os, "wrong-arch").is_err());
        assert!(!out.exists());
        assert!(assemble("unknown", arch).is_err());
        assert!(!out.exists());
        let report = assemble(os, arch)?;
        assert_eq!(report.kit.platform, os);
        assert_eq!(report.kit.architecture, arch);
        assert!(!report.target_executed);
        assert_eq!(report.checked_on, std::env::consts::OS);
        assert_eq!(fs::read(out.join(exe))?, b"opaque test payload");
        assert!(out.join("content.xrgame/assets.json").is_file());
        assert_eq!(
            studio::installed_content_path(&out.join(exe)),
            out.join("content.xrgame")
        );
        fs::write(out.join("mine"), b"untouched")?;
        assert!(assemble(os, arch).is_err());
        assert_eq!(fs::read(out.join("mine"))?, b"untouched");
        if os == "macos" {
            let bundle = tmp.path().join("River & Stone.app");
            let assemble_app = |id: &str| {
                studio::assemble_macos_app(&root, &archive, &bundle, id, arch, 2, profile.clone())
            };
            assert!(assemble_app("missing..section").is_err());
            assert!(!bundle.exists());
            let id = "dev.xrack.field-kit";
            assert_eq!(assemble_app(id)?.bundle_id.as_deref(), Some(id));
            let binary = bundle.join("Contents/MacOS").join(exe);
            assert!(binary.is_file());
            let data = studio::installed_content_path(&binary);
            assert!(data.join("assets.json").is_file());
            assert_eq!(data, bundle.join("Contents/Resources/content.xrgame"));
            assert!(
                fs::read_to_string(bundle.join("Contents/Info.plist"))?
                    .contains("River &amp; Stone")
            );
            assert!(assemble_app(id).is_err());
        }
    }
    Ok(())
}
