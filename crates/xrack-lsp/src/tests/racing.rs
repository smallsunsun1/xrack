use super::*;

#[test]
fn vehicle_completes_imported_wheel_records_and_prepare_signature() {
    let root = workspace_fixture("vehicle3d");
    std::fs::write(
        root.join("vehicle3d.xr"),
        include_str!("../../../xrack/ui/vehicle3d.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { RaycastVeh| } from "vehicle3d.xr"; component App inherits Window {}"#,
            "RaycastVehicle3D",
        ),
        (
            r#"import { RaycastVehicle3D as Rover } from "vehicle3d.xr"; component App inherits Window { Rover { grou| } }"#,
            "ground-mask",
        ),
        (
            r#"import { VehicleWheel3D as Wheel } from "vehicle3d.xr"; component App inherits Window { property <Wheel> wheel: Wheel { steering-a| }; }"#,
            "steering-angle",
        ),
        (
            r#"import { VehicleWheelContact3D as Contact } from "vehicle3d.xr"; component App inherits Window { property <Contact> contact; property <float> reading <- root.contact.comp|; }"#,
            "compression",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { RaycastVehicle3D as Rover } from "vehicle3d.xr"; component App inherits Window { rover := Rover {} Button { clicked => { rover.prepare("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "prepare(throttle: float, steering: float, brake: float) -> VehicleStep3D"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn race_course_completes_gate_records_and_dimensional_sample_signatures() {
    let root = workspace_fixture("race-course");
    std::fs::write(
        root.join("race_course.xr"),
        include_str!("../../../xrack/ui/race_course.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { RaceCou| } from "race_course.xr"; component App inherits Window {}"#,
            "RaceCourse2D",
        ),
        (
            r#"import { RaceGate3D as Gate } from "race_course.xr"; component App inherits Window { property <Gate> gate: Gate { half-h| }; }"#,
            "half-height",
        ),
        (
            r#"import { RaceCourse2D as Course } from "race_course.xr"; component App inherits Window { race := Course {} property <string> next <- race.next-g|; }"#,
            "next-gate",
        ),
        (
            r#"import { RaceCourse3D } from "race_course.xr"; component App inherits Window { RaceCourse3D { crossed(split) => { if split.lap-e| {} } } }"#,
            "lap-ended",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    for (kind, point) in [("RaceCourse2D", "point2d"), ("RaceCourse3D", "point3d")] {
        let source = format!(
            r#"import {{ {kind} as Course }} from "race_course.xr"; component App inherits Window {{ race := Course {{}} Button {{ clicked => {{ race.sample("#,
        );
        let help = completion::signature_help(&source, (0, source.len()), Some(&workspace));
        assert_eq!(
            help["signatures"][0]["label"],
            format!("sample(position: {point}, time: float) -> bool")
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn race_ghost_completes_aliases_and_dimensional_capture_signatures() {
    let root = workspace_fixture("race-ghost");
    for (name, source) in [
        (
            "race_course.xr",
            include_str!("../../../xrack/ui/race_course.xr"),
        ),
        (
            "race_ghost.xr",
            include_str!("../../../xrack/ui/race_ghost.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { RaceGho| } from "race_ghost.xr"; component App inherits Window {}"#,
            "RaceGhost2D",
        ),
        (
            r#"import { RaceGhost3D as Ghost } from "race_ghost.xr"; component App inherits Window { Ghost { max-fr| } }"#,
            "max-frames",
        ),
        (
            r#"import { RaceGhostPose2D as Pose } from "race_ghost.xr"; component App inherits Window { property <Pose> pose: Pose { an| }; }"#,
            "angle",
        ),
        (
            r#"import { RaceGhost2D as Ghost } from "race_ghost.xr"; component App inherits Window { ghost := Ghost {} property <bool> compared <- ghost.gap.avai|; }"#,
            "available",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    for (kind, pose) in [
        ("RaceGhost2D", "RaceGhostPose2D"),
        ("RaceGhost3D", "RaceGhostPose3D"),
    ] {
        let source = format!(
            r#"import {{ {kind} as Ghost }} from "race_ghost.xr"; component App inherits Window {{ ghost := Ghost {{}} Button {{ clicked => {{ ghost.capture("#,
        );
        let help = completion::signature_help(&source, (0, source.len()), Some(&workspace));
        assert_eq!(
            help["signatures"][0]["label"],
            format!("capture(time: float, pose: {pose}, cut: bool) -> bool")
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn race_ghost_archive_completes_the_codec_and_restore_record() {
    let root = workspace_fixture("race-ghost-archive");
    for (name, source) in [
        (
            "race_course.xr",
            include_str!("../../../xrack/ui/race_course.xr"),
        ),
        (
            "race_ghost.xr",
            include_str!("../../../xrack/ui/race_ghost.xr"),
        ),
        (
            "race_ghost_archive.xr",
            include_str!("../../../xrack/ui/race_ghost_archive.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { RaceGhostArch| } from "race_ghost_archive.xr"; component App inherits Window {}"#,
            "RaceGhostArchiveCodec",
        ),
        (
            r#"import { RaceGhostRecording as Tape } from "race_ghost.xr"; component App inherits Window { property <Tape> tape: Tape { spl| }; }"#,
            "splits",
        ),
        (
            r#"import { RaceGhostArchive as Archive } from "race_ghost_archive.xr"; component App inherits Window { property <Archive> save; property <int> frames <- Model.count(root.save.recording.fra|); }"#,
            "frames",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { RaceGhostArchiveCodec as Codec } from "race_ghost_archive.xr"; component App inherits Window { archive := Codec {} Button { clicked => { archive.decode("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "decode(track-key: string, tokens: [string]) -> RaceGhostArchive"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn race_driver_completes_waypoints_and_dimensional_update_signatures() {
    let root = workspace_fixture("race-driver");
    std::fs::write(
        root.join("race_driver.xr"),
        include_str!("../../../xrack/ui/race_driver.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { RaceDriv| } from "race_driver.xr"; component App inherits Window {}"#,
            "RaceDriver2D",
        ),
        (
            r#"import { RaceDriver3D as Driver } from "race_driver.xr"; component App inherits Window { Driver { braking-d| } }"#,
            "braking-deceleration",
        ),
        (
            r#"import { RaceDriverWaypoint2D as Waypoint } from "race_driver.xr"; component App inherits Window { property <Waypoint> waypoint: Waypoint { spe| }; }"#,
            "speed",
        ),
        (
            r#"import { RaceDriverState } from "race_driver.xr"; component App inherits Window { property <RaceDriverState> state: RaceDriverState::OffL|; }"#,
            "OffLine",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    for (kind, point, vector, speed) in [
        ("RaceDriver2D", "point2d", "vector2d", "length"),
        ("RaceDriver3D", "point3d", "vector3d", "float"),
    ] {
        let source = format!(
            r#"import {{ {kind} as Driver }} from "race_driver.xr"; component App inherits Window {{ driver := Driver {{}} Button {{ clicked => {{ driver.update("#,
        );
        let help = completion::signature_help(&source, (0, source.len()), Some(&workspace));
        assert_eq!(
            help["signatures"][0]["label"],
            format!("update(position: {point}, forward: {vector}, speed: {speed}) -> bool")
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}
