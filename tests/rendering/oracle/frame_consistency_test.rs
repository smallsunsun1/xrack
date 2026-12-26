mod responsive;

use frame_cases::{BACKENDS, Result, State, exercise, seeds};
use xrack_layout::{FramePreparation, Interaction, LayoutNode, Point, PreparedFrame};
use xrack_runtime::Node;

fn compare(a: &Node, al: &LayoutNode, b: &Node, bl: &LayoutNode, context: &str) {
    assert_eq!(a.kind, b.kind, "{context}");
    assert_eq!(a.color("background"), b.color("background"), "{context}");
    assert_eq!(
        (al.bounds, al.clip, al.visible, al.enabled),
        (bl.bounds, bl.clip, bl.visible, bl.enabled),
        "{context}"
    );
    assert_eq!(al.world_transform(), bl.world_transform(), "{context}");
    assert_eq!(
        (a.children.len(), al.children.len()),
        (b.children.len(), bl.children.len()),
        "{context}"
    );
    assert_eq!(a.children.len(), al.children.len(), "{context}");
    for i in 0..a.children.len() {
        compare(
            &a.children[i],
            &al.children[i],
            &b.children[i],
            &bl.children[i],
            &format!("{context}/{i}"),
        );
    }
}

fn check_hits(frame: &PreparedFrame, state: State, context: &str) {
    let input = Interaction::default();
    let start = 12 + state.shift;
    let end = start + state.width.min(72);
    for x in [start - 1, start, end - 1, end, 44, 90] {
        for y in [15, 16, 24, 31, 32] {
            let point = Point {
                x: x as f32 + 0.5,
                y: y as f32 + 0.5,
            };
            let hit = input.target_at(frame.scene(), frame.layout(), point);
            let meter = hit.is_some_and(|target| {
                frame
                    .scene()
                    .at_path(&target.path)
                    .is_some_and(|n| n.kind == xrack_runtime::ItemKind::TouchArea)
            });
            let expected = !state.passive
                && state.interactive
                && (start..end).contains(&x)
                && (16..32).contains(&y);
            assert_eq!(meter, expected, "{context} point=({x},{y})");
        }
    }
}

#[test]
fn incremental_layout_and_hits_match_fresh_components() -> Result {
    let mut used = [[false; 3]; 2];
    exercise(
        &seeds(&[0, 1, 42, 101, 2026, 65535, u64::MAX])?,
        48,
        |seed, step, state, pair| {
            let reference = &pair.rebuilt[0];
            for (i, backend) in BACKENDS.iter().enumerate() {
                let current = &pair.incremental[i];
                let context = format!("seed={seed} step={step} {backend} {state:?}");
                for frame in [current, &pair.rebuilt[i]] {
                    compare(
                        frame.scene(),
                        frame.layout(),
                        reference.scene(),
                        reference.layout(),
                        &context,
                    );
                    check_hits(frame, state, &context);
                }
                used[i][match current.preparation() {
                    FramePreparation::LaidOut => 0,
                    FramePreparation::Reused => 1,
                    FramePreparation::Reprojected => 2,
                }] = true;
            }
            Ok(())
        },
    )?;
    frame_cases::translated(|step, pair| {
        for (i, backend) in BACKENDS.iter().enumerate() {
            let current = &pair.incremental[i];
            if step > 0 {
                assert_eq!(
                    current.preparation(),
                    FramePreparation::Reprojected,
                    "{backend} translation {step}: {:?}",
                    current.reason()
                );
                used[i][2] = true;
            }
            for rebuilt in &pair.rebuilt {
                compare(
                    current.scene(),
                    current.layout(),
                    rebuilt.scene(),
                    rebuilt.layout(),
                    &format!("{backend} translated step={step}"),
                );
            }
        }
        Ok(())
    })?;
    assert_eq!(
        used, [[true; 3]; 2],
        "the fixture must exercise all three preparation paths"
    );
    Ok(())
}
