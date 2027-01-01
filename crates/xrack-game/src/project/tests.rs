use super::*;
use crate::{
    Game,
    map::{MAX_MAP_BYTES, WorldMap},
};

fn manifest() -> Manifest {
    Manifest {
        version: 1,
        game: "trial".into(),
        entry: "north".into(),
        levels: vec!["south".into(), "north".into()],
        requires: vec![],
        scene_schema: None,
        workspace: None,
    }
}

#[test]
fn entry_choice_and_host_checks_precede_payload_reads() -> io::Result<()> {
    let game = Game::new("trial")?;
    let mut index = manifest();
    let data = WorldMap::new([6, 6], [16, 16])?.to_tiled()?;
    let load = |file: &str, limit: usize| {
        assert_eq!(file, "north.tmj");
        assert_eq!(limit, MAX_MAP_BYTES);
        Ok(data.as_slice())
    };
    let result = game.load_from(&index, None, load)?;
    assert_eq!(
        result,
        game.load_embedded(&serde_json::to_vec(&index)?, &[("north.tmj", &data)], None)?
    );
    let unexpected = |_: &str, _: usize| -> io::Result<Vec<u8>> {
        panic!("invalid selection must not read a map")
    };
    assert!(
        game.load_from(&index, Some("../north"), unexpected)
            .is_err()
    );
    assert!(game.load_from(&index, Some("unknown"), unexpected).is_err());
    assert!(
        game.load_from(&index, Some("south"), |_, _| Ok(vec![
            0u8;
            MAX_MAP_BYTES + 1
        ]))
        .is_err()
    );
    index.game = "other".into();
    assert!(game.load_from(&index, None, unexpected).is_err());
    index = manifest();
    index.scene_schema = Some(2);
    assert!(game.load_from(&index, None, unexpected).is_err());
    index = manifest();
    index.requires.push("tools".into());
    assert!(game.load_from(&index, None, unexpected).is_err());
    index = manifest();
    index.workspace = Some(1);
    assert!(index.check_game("trial").is_ok());
    assert!(game.load_from(&index, None, unexpected).is_err());
    Ok(())
}

#[test]
fn embedded_catalog_rejects_duplicates_and_decodes_only_selected_files() -> io::Result<()> {
    let game = Game::new("trial")?;
    let index = serde_json::to_vec(&manifest())?;
    let world = WorldMap::new([4, 7], [32, 32])?;
    let scene = world.to_tiled()?;
    let valid = ("south.tmj", scene.as_slice());
    let files = [("north.tmj", b"bad".as_slice()), valid];
    assert!(game.load_embedded(&index, &files, None).is_err());
    assert_eq!(game.load_embedded(&index, &files, Some("south"))?, world);
    assert!(
        game.load_embedded(&index, &[valid, valid], Some("south"))
            .is_err()
    );
    assert!(game.load_embedded(&index, &[], None).is_err());
    Ok(())
}
