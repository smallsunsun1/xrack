//! Validate both storage layouts, live and frozen MLIR instructions.
use xrg_plans::graph::{Backend, shader};
const LIBRARY: &str = concat!(
    include_str!("src/scene3d/world/shared.wgsl"),
    "\n",
    include_str!("src/scene3d/world/visibility.wgsl"),
    "\n",
    include_str!("src/scene3d/world/radiance.wgsl")
);

#[test]
fn generated_shader_and_binding_masks_agree() -> Result<(), String> {
    for aligned in [false, true] {
        let p = shader::compile(LIBRARY, aligned, false)?;
        assert_eq!(p.module.entry_points.len(), 15);
        if Backend::Mlir.available() {
            let live = shader::compile(LIBRARY, aligned, true)?;
            assert!(live.entries().eq(p.entries()));
        }
        for (entry, (name, roles)) in p.module.entry_points.iter().zip(p.entries()) {
            assert_eq!(entry.name, name);
            assert_eq!(entry.workgroup_size, [4, 4, 4]);
            assert!(roles.windows(2).all(|s| s[0] < s[1]));
            assert!(roles.len() <= 8 && roles[0] == 0);
            assert_eq!(
                roles.contains(&12),
                name.starts_with("xrs_record") || name == "xrs_replay"
            );
            assert_eq!(roles.contains(&8), name.ends_with("_cached"));
            let mut expected = if name.starts_with("xrs_seed") {
                vec![0, 1, 2, 3, 7, 11]
            } else if name == "xrs_replay" {
                vec![0, 6, 12]
            } else {
                let mut slots = vec![0, 3, if name.ends_with("_cached") { 8 } else { 2 }];
                if !name.contains("_seed") {
                    slots.push(9);
                }
                if name.starts_with("xrs_step") {
                    slots.push(10);
                } else {
                    slots.push(6);
                }
                if name.starts_with("xrs_record") {
                    slots.push(12);
                }
                slots
            };
            if name == "xrs_seed_cached" {
                expected.push(8);
            }
            expected.sort_unstable();
            assert_eq!(expected, roles, "{name}");
        }
    }
    Ok(())
}
