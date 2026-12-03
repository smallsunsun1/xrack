# XRack painter

This crate owns the 2D painter used by `xrack-renderer-wgpu`. It records paths,
glyphs, images, clips and compositing operations and encodes them on the
renderer's wgpu device. Higher-level layout, draw ordering, damage tracking,
and 2D/3D composition live in `xrack-renderer-wgpu`.

The path, text, and GPU algorithms were adapted from FemtoVG 0.28.0
(Cargo archive SHA-256 `bdd6dfbb6f827356c8a284b9b7ab83828d6d630fe5457aa59f56092ee49f407a`).
This integration retains the wgpu backend and the text configuration used by
XRack and includes the original MIT license in `LICENSE-MIT`.
