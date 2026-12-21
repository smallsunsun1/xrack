# 3D puzzle room

Open `puzzle.xr` on macOS and run **XRack: Open Live Preview**. Drag the mouse within the scene to orbit around the view, zoom with the mouse wheel, and click on objects to select them. The sidebar displays the object ID and hit distance, with small dots on the screen indicating the world position of the last click. When "Through Selection" is enabled, click the scene, then press "Next Hit" to select the object behind the occluded object. The "Top-View Map" switches to the orthographic camera, and objects in the scene can still be clicked. The "Exit" tab projects along the world coordinates through the same camera. Changing to `light-yaw` or `panel-width` allows immediate changes in lighting or layout.

Select **XRack: Play 3D Puzzle** in VS Code's **Tasks: Run Task** section, or run from the root directory of the repository:

```sh
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false --run_env=XRACK_LIVE_PROJECT="$PWD" //examples/puzzle3d:play_live
```

The direction keys, WASD, and sidebar buttons can be moved. Approach the amber or blue spherical mechanisms, click them in sequence, or press E after selecting them to make the door swing around the `gate-hinge` parent node, then move to the exit. There are also mechanism buttons in the sidebar that can be directly focused on.

In VS Code, after executing **XRack: Sync Editor to Running App**, you can edit the lighting or sidebar dimensions. The scenes within the window will be synchronized, but the position of characters and the status of mechanisms will still be controlled by the Rust host. Any invalid changes will retain the previous executable scene.

The room uses `SceneView3D.lights` to bind a directional light and a warm-colored point light. The angle of the directional light is controlled by `light-yaw`, while the warm-colored point light hangs on the player's `player-rig` and moves with the player. Triggering the amber mechanism will increase the intensity of the point light. Both the directional light and the point light cast shadows on the room, characters, and mechanisms. The directional light has a three-level cascade coverage of 24 world units from the camera. The depth map of the warm-colored point light is reused when the view is rotated, and the relevant shadows are updated when the door is moved or opened. The room also uses `models/studio.hdr` to provide low-intensity ambient lighting, and program-generated HDR probes are distributed with the example.

`//examples/puzzle3d:play` uses the same AOT output as `.xr`. The room is described using `[SceneObject3D]`, which includes object IDs, mesh resource keys, transformations, and colors. The Amber mechanism's `models/amber.glb` contains JPEG background colors and PNG normal maps, with tangents generated during import. The exit markers come from `models/exit.gltf`, `models/exit.bin`, and `models/exit.png` with alpha clipping. The colored glass behind the door in `models/glass.gltf` has a two-layer transparent sub-mesh. `SceneView3D.model` and `Scene3D.pick` use the same model. The renderer reuses the GPU mesh and texture, and then combines the offscreen results with regular 2D controls.

For a public record list, an AOT host can attach a mutable model through the generated `bind_model_*`. An interpreter host can bind `RecordList` with `Instance::set`. Changes to coordinates, mesh asset keys or colors affect subsequent drawing and picking. The live-reload example binds `room` in `.xr`. Its Rust host updates the model from the player position and mechanism state. Rust can also construct `SceneObject` and use `Ray3D::new` and `raycast` to query intersections with a mesh surface.

## Node coordinates and attachment points

Run `bazel run //examples/puzzle3d:play_node_mapping`, or preview [node_mapping.xr](node_mapping.xr) in VS Code. The golden ball shows the position of the attachment point, while the green ball indicates the aiming direction in the world space. Rotate the frame, drag the zoom slider, or hide the frame to observe how the position and direction of the attachment point change. The button on the right allows switching between world coordinates and local coordinates of the orange base.

## glTF node animation

Run `bazel run //examples/puzzle3d:play_animation` to open the animation example, and you can also preview [animation.xr](animation.xr) in VS Code. The timer drives `animation-time`, and the window can be paused, with switching between deformation, skeleton skinning, node translation, and node rotation segments. The default segment uses two panels to demonstrate separate deformations and overlapping skinning. Dragging the "Deformation" slider allows you to control both meshes' `extend` targets simultaneously, while other targets continue to play the segment. After pausing, you can adjust the deformation using the slider, and you can also modify the initial values of `time` in VS Code to view the specified animation pose.


## glTF animation transitions

Run `bazel run //examples/puzzle3d:play_animation_blend`, or preview [animation_blend.xr](animation_blend.xr) in VS Code. The slider on the top row mixes the two segments, while the sliders on the bottom row adjust their respective times. From left to right, you can observe the node's translation and rotation, the transition of the skeleton animation to its initial position, as well as the transition between the two deformation segments.

## Mesh LOD

Run `bazel run //examples/puzzle3d:play_lod_fade`, or preview [lod_fade.xr](lod_fade.xr) in VS Code. Drag the slider to change the vertical coverage of the viewport. Observe how the panel transitions from the main mesh to a smaller alternative mesh. You can switch between "Smooth Transition" and "MSAA" for comparison.

Run `bazel run //examples/puzzle3d:play_lod`, or preview [lod.xr](lod.xr) in VS Code. Drag the camera distance slider, and the blue objects will use spheres, octahedrons, and boxes in sequence. When switching to the orthographic camera, the projection size and detail level of the objects remain consistent as the camera distance changes. "Always use the main mesh" is used to compare images from the same perspective.

In the example, the "auto scale-down" will be applied to a dense glTF sphere with two materials, and the level generated by `@mesh-url(..., auto-lod)` will be used. "Always use the main mesh" allows for image comparison at the same camera position.

After opening "Skinning and Deformation", you can drag the pose slider to view the mesh with two joints and two deformation targets. The camera distance and "Always Use the Main Mesh" can be used to compare different detail levels at the same animation moment.

## Viewport quality

Run `bazel run //examples/puzzle3d:play_quality`, or preview [quality.xr](quality.xr) in VS Code. Switch between the "MSAA" and "SSAA" preview modes. When SSAA is enabled, the viewport is rendered at 1.5 times its original size, then reduced in size. Enable "Distance Fog" to compare the different depths of the two boxes. Additionally, enable "HDR" and "Glass" to see the effects of tone mapping and transparent blending.

## Shadow filtering

Run `bazel run //examples/puzzle3d:play_shadow_filters`, or preview [shadow_filters.xr](shadow_filters.xr) in VS Code. You can switch between three types of lighting and up to 64 samples. When the "World Units" option is checked, you can switch between 128 and 512 pixels in shadow maps, and adjust the contrast of the soft edges. The soft shadows of point lights can cross the seams of cube faces.

## Shadow atlas

Run `bazel run //examples/puzzle3d:play_shadow_atlas`, or preview [shadow_atlas.xr](shadow_atlas.xr) in VS Code. Enable "mixed resolution". The red light continues to use 512 pixels, while the green and blue lights each use 128 pixels, sharing a common atlas layer. You can individually increase the shadows of the green light, switch to 16-bit depth, or switch the blue light to point light to observe the shadows of multiple cube faces. The two switches at the bottom can be used to specify 16-bit depth for the green or blue light respectively, while the red light continues to use the viewport precision.

## Opaque depth prepass

Run `bazel run //examples/puzzle3d:play_material_depth`, or preview [material_depth.xr](material_depth.xr). Switch the "Depth prepass" to compare the occlusion results. The striped surface uses a transparent texture, and the button in the lower left can switch the depth writing mode of this material.

## Material debugging

Run `bazel run //examples/puzzle3d:play_material_debug`, or preview [material_debug.xr](material_debug.xr) in VS Code. The drop-down menu allows you to switch between material and lighting-related diagnostic channels. The right panel allows you to modify the background color, shine, roughness, and metallicness of custom materials. The left panel retains the built-in materials. Check "Wireframe" to combine the material channels and triangular topology for viewing. Switching between "Post-Processing Effects" and "Transparent Faces" allows you to see the differences between the diagnostic colors and the final rendered image.

After opening "Thin Film Rainbow", you can drag the slider on the right to adjust the thickness. Check "Rainbow Map" to observe the effects of intensity and thickness channels separately. Check "glTF" to switch between the mesh and material in the left panel. You can compare the normal reflection colors of the thin film using the `f0` view.

Run `bazel run //examples/puzzle3d:play_material_sheen`, or preview [material_sheen.xr](material_sheen.xr) in VS Code. The left panel allows switching between fabric gloss, segmented texture maps, and the glTF's built-in materials. The right panel retains the basic materials for comparison. Two sliders are used to adjust the glossiness and viewing angle. Direct light and ambient light can be turned on and off independently.

## Shadow debugging

Run `bazel run //examples/puzzle3d:play_shadow_debug`, or preview [shadow_debug.xr](shadow_debug.xr) in VS Code. Click the button in the upper left corner to view the cascading segmentation, light projection, the bounding box of the projected object and the illuminated object, as well as the cascading intersection contours. Select "Freeze Shadow Camera" and check "Side View" or "Move Camera Far", so that you can view the same set of projections from another position.

## Per-light shadow casting

Run `bazel run //examples/puzzle3d:play_shadow_projection`, or preview [shadow_projection.xr](shadow_projection.xr) in VS Code. For directional lights, only the nearby projection is preserved when shadows are shortened. For point lights and spotlights, the nearby panels still receive red direct light when shadows are shortened. You can switch between manual point lighting, and use the slider to rotate the camera to observe locked and unlocked shadows.

## Light scope

Run `bazel run //examples/puzzle3d:play_light_scope`, or preview [light_scope.xr](light_scope.xr) in VS Code. Click the button on the left repeatedly to limit the red light to the left group, right group, the entire scene, or an non-existent node. Check "Move the model from the left group to the right group". The model position remains fixed, and the lighting range updates with the new parent node. The blue fill light illuminates the entire viewport.

## Mixed lighting

Run `bazel run //examples/puzzle3d:play_baked_room`. Bazel generates a catalog from the model roles in [Baking source scenario](lightmap_bake_scene.xr). The wall and the model on the right generate textures. The red panel only contributes to the reflected light, and the sphere is baked out. Keep "Use Offline Baked Lighting" checked, enable "Real-Time Shadows", and then drag the "Sphere Position". The shadows with cool colors will move as the sphere does, and the warm baked light continues to use the same catalog.

The wall is specified to be 96 pixels in size. The textures on the right side of the model are allocated according to the world space density. The `models/studio.hdr` and its rotation and intensity settings are shared between baking and runtime. The `baked/lightmaps.json`, which is the built-out result, records the size of the packaged atlas and the resolution allocated to each model.

## Walking with spheres and capsules

Run `bazel run //examples/puzzle3d:play_sphere_walk`, or preview [sphere_walk.xr](sphere_walk.xr) in VS Code. The amber-colored shape indicates the end point of the movement. Click "Sphere" to switch to the upright capsule mode, and compare the results of the two shapes passing through the beam. The direction keys and WASD can be used to move step by step, and the interface can also switch to the upper step and ground level.

The purple inspection area can be crossed. When using "take a step" to cross the entire area, entry and exit counts are recorded separately. Enter the inspection area step by step using the direction keys. When staying in the area, the "Area Overlap" will display the current overlap level. For example, when calling `Scene3D.capsule-walk-with-contacts`, the end point, collision details, and triggering events are calculated at once. After submitting the location, these results will be distributed accordingly. Close the "Staircase" and then click "Take a Step" to see the contact markers on the side of the stairs and the object ID.

Click "Jump" or press the spacebar to test the jump and landing. The example uses a 16 ms timing step with a gravity value, and the jump ends when `grounded` is released. When "Low Ceiling" is enabled, the jump starts from the ground. `hit-ceiling` will reset the upward velocity. "Top Collision" will be retained until the next jump or reset.

After reaching the steps, clicking "Lift Platform" or "Translate Platform" allows the character to move. For example, using `support.object-id` to detect objects beneath the character, the character is swept through the surrounding scene using the collision layer mask, and then the position of the character relative to the steps is determined. If the character's path is blocked, the positions of both the character and the steps remain unchanged.

## Dynamic rigid bodies

Run `bazel run //examples/puzzle3d:play_rigid_bodies`, or preview [rigid_bodies.xr](rigid_bodies.xr) in VS Code. Click "Step by Step" to observe the wooden block falling onto the platform. After clicking "Apply Impulse", run the experiment and observe the orange ball pushing the green ball. When raising or lowering the platform, the wooden block will enter and exit the semi-transparent sensing area. When the wooden block is in the area, switch "Sensing Enable", and then click "Step by Step" to see the separation or entry caused by the filter. Both running and stepping use the same fixed time step, and the reset retains the gravity and step length of the world.

## Declarative rigid bodies

Run `bazel run //examples/puzzle3d:play_authored_physics` or preview [authored_physics.xr](authored_physics.xr). Launch the sphere to create the scene and set its velocity. Reordering declarations retains the sphere and barrier handles. Moving the barrier updates its handle while the sphere continues from its current position. Submitting duplicate IDs rejects the update and preserves the previous scene. Three model rows reference bodies through `physics-body`. The marker follows the sphere through its parent transform. Ray queries use the displayed snapshot. Freeze the viewport and advance the simulation to inspect the frozen view and query results.

## Kinematic contact reports

Run `bazel run //examples/puzzle3d:play_kinematic_reports`, or preview [kinematic_reports.xr](kinematic_reports.xr). "Move towards thin walls" allows two kinematic rigid bodies to contact a fixed thin wall and a kinematic thin wall respectively. After opening the two reports, you can see the corresponding contact points and zero normal impulse values.

## Continuous collision detection and world units

Run `bazel run //examples/puzzle3d:play_physics_ccd`, or preview [physics_ccd.xr](physics_ccd.xr). Both channels advance the test ball at the same speed. The golden channel can choose between a full CCD or predicted contact. It can be replaced with a dynamic thin wall that locks the pose, and the dimensions, speed, and solver tolerances can be changed to centimeter scale. The results on both sides can be observed.

## Collider debugging

Run `bazel run //examples/puzzle3d:play_physics_debug` or preview [physics_debug.xr](physics_debug.xr). Choose **Load colliders** to inspect wireframes of the fixed floor, compound body, kinematic platform, trigger volume and imported triangle mesh. Isolate the compound body, or hide the render models and move the colliders to inspect the solver geometry.

## Physics clock and interpolation

Run `bazel run //examples/puzzle3d:play_physics_clock`, or preview [physics_clock.xr](physics_clock.xr). The example deliberately uses a lower physical update frequency. The yellow squares represent the interpolated pose, and the blue dots indicate the committed positions. "Stutter frames" are input within 1.37 seconds, with 8 substeps limited. The entry and exit events of the sensing area are displayed simultaneously at the top. "Real-time playback" uses `FrameAnimation` to obtain the actual frame interval, and can also be paused for detailed inspection.

## Taking and releasing rigid body control

Run `bazel run //examples/puzzle3d:play_physics_kinematic`, or preview [physics_kinematic.xr](physics_kinematic.xr). Click "Take Over" and "Rotate around an axis" to make the rigid body move around the yellow axis. Click "Release" to see the inherited speed, and then click "Continue Simulation" to observe the same rigid body continuing its movement. The top display shows the handle, mass, and the number of times the sensing area has been entered.

## Mass properties

Run `bazel run //examples/puzzle3d:play_physics_mass`, or preview [physics_mass.xr](physics_mass.xr). When the world density is changed, the mass of the orange blocks changes with the world. The blue blocks use the specified density. In the eccentric centroid mode, the centroid is marked with a yellow ball, and the impulse is applied to the geometric center of both blocks. In the inertia matrix mode, the same torsional impulse is applied to both blocks, allowing you to observe the angular velocity response of the orange block in the other axis.

## Physics materials

Run `bazel run //examples/puzzle3d:play_physics_materials`, or preview [physics_materials.xr](physics_materials.xr). When pushed lightly, the orange block remains in place due to high static friction, while the blue block slides. When the force is increased, the orange block will also slide. You can adjust or restore the static friction of the orange block during the run, and observe different elastic collisions using the "ball drop comparison" method.

## Spatial queries

Run `bazel run //examples/puzzle3d:play_physics_ray_cast`, or preview [physics_ray_cast.xr](physics_ray_cast.xr). After clicking "Reset Scene", the light blue lines represent the world rays, and yellow dots indicate the nearest physical intersections. The list at the top displays the rigid bodies and detection areas based on distance. You can move the front box, skip its handle, query by group, or enable detection areas. Clicking the mode button allows switching between ray sweep, sphere sweep, compound body sweep, and overlap query. Spheres and compound bodies will hit the elevated area above the rays. The overlap mode only checks the rigid bodies within the specified area.

## Character control

Run `bazel run //examples/puzzle3d:play_physics_character`, or preview [physics_character.xr](physics_character.xr) in VS Code. The three entries demonstrate climbing stairs with a capsule character, hitting a wall, riding a kinematic platform, and pushing a dynamic cuboid through an induction zone. The top status bar shows the number of landings, collisions, and triggers. When "Impact Details" is enabled, the scene is marked with contact points and normal directions, and the status bar displays the number of impacts and the maximum normal impulse.

## Controlling dynamic bodies

Run `bazel run //examples/puzzle3d:play_body_dynamics`, or preview [body_dynamics.xr](body_dynamics.xr) in VS Code. After clicking "Apply Step-by-Step", the line speed increases only once. When "Continuous Thrust" is enabled, the acceleration continues with each step. "Eccentric Impulse" generates both translation and rotation. You can turn on "Lock Rotation" for comparison.

## Rigid body contact reports

Run `bazel run //examples/puzzle3d:play_body_contacts`, or preview [body_contacts.xr](body_contacts.xr) in VS Code. After launching the ball, the contact points with the highest impulse will be marked, along with the normal. The "Contact Report" switch controls whether to record impulses. If turned off, the ball will still bounce off the wall. The "Contact Event" records the separation between entities independently, and "Batch Step" advances 40 sub-steps in one call, allowing for simultaneous observation of both contact and separation.

## Compound collision shapes

Run `bazel run //examples/puzzle3d:play_compound_bodies`, or preview [compound_bodies.xr](compound_bodies.xr) in VS Code. The two columns and crossbeam of the door frame share a rigid body. The point "Through Channel" will pass through the door frame, recording one entry and one exit. The point "Collide with Column" will stop before the sensing area. "Lift the Door Frame" moves the three collision parts of the door frame together.

## Mesh and terrain collision

Run `bazel run //examples/puzzle3d:play_mesh_colliders`, or preview [mesh_colliders.xr](mesh_colliders.xr) in VS Code. The sphere can fall onto a PNG-like terrain. After the amber bump is emitted, it can pass through the gap between the two glTF panels, or be intercepted by the triangular mesh corresponding to the mirror node.

## Rigid body joints

Run `bazel run //examples/puzzle3d:play_physics_joints`, or preview [physics_joints.xr](physics_joints.xr) in VS Code. Observe the movement of the hinge and slider during runtime. The door handle is connected to the door panel by a fixed joint. Click "Push the Hanging" to compare the movements of spherical joints and distance joints. Changing the limit value in reverse or tightening it will display new angles, strokes, and anchor distances at the top.

The scenario is submitted together through `Physics3D.sync-scene` for five types of joints and their rigid bodies. "Replacement doorposts" will update the door axis handle, while the running slide and other constraints continue to use the original handle.

## Multi-viewport layers

Run `bazel run //examples/puzzle3d:play_content_layers`, or preview [content_layers.xr](content_layers.xr) in VS Code. Both viewports use the same scene. The left side allows you to switch between main layer, target layer, all layers, or clear the view. The right side allows you to view the second layer through named cameras. Click the model on the left to observe the picked results.

## Transparent 3D viewports

Run `bazel run //examples/puzzle3d:play_transparent_view`, or preview [transparent_view.xr](transparent_view.xr) in VS Code. Switch between transparent, semi-transparent, and solid backgrounds, and observe how the 2D background color and labels appear around the 3D objects. The image quality buttons on the right allow you to compare MSAA, HDR, depth of field, and glow effects. The glass switch allows you to see the 2D background color after it has been transmited.

## Live 2D textures

Run `bazel run //examples/puzzle3d:play_item_texture`, or preview [item_texture.xr](item_texture.xr) in VS Code. The two 3D pieces share the 2D console in the lower left corner. You can click on any button on a piece or drag the slider to operate the same console. Use "Zoom In for Observation" to switch to a detailed overview, and toggle "Overview Filtering" to compare the effects with the mip chain. "Display Only on Piece" removes the 2D copy from the window, but buttons, sliders, and keyboard focus on the pieces remain available. When switching to "Scroll Console", you can use the mouse wheel to operate the nested scrolling area and slider. Touch or hold down the mouse middle button to scroll the console, and the scroll continues with inertia after releasing the button.

Click "Original UV" to cycle through viewing texture swapping axes, repeated tiling, and mirror tiling. Each copy can be operated using the original console, and dragging across copies will end the current gesture. "Sample Mip Layers" controls whether the material uses the already generated mip layers.

## Viewport texture size

Run `bazel run //examples/puzzle3d:play_texture_size`, or preview [texture_size.xr](texture_size.xr) in VS Code. The button switches between automatic, half-resolution, and 192×96 fixed textures. The slider on the right changes the logical viewport width.

## 3D viewport texture cache

Run `bazel run //examples/puzzle3d:play_viewport_cache`, or preview [viewport_cache.xr](viewport_cache.xr) in VS Code. Click "Auto Count" to continuously refresh the 2D control, switch the cache using the button on the left, and rotate the main camera with a slider. The viewport on the right uses a fixed camera.

## Declarative PBR materials

```sh
bazel run //examples/puzzle3d:play_authored_material
```

The sphere on the left uses the material record of `.xr` directly. You can change the roughness, metallicness, and varnish, or switch between cutting, translucent, and transmissive effects. The glTF on the right retains the source texture, and you can switch the material factor coverage. When the "Mirror Shade Workflow" is enabled, the sphere on the left can have adjustable gloss and gloss channels, while the glTF imported mirror shade panel is displayed on the right. VS Code can directly preview `authored_material.xr`.

## Programmable materials

Run `bazel run //examples/puzzle3d:play_material_shader` or preview [material_shader.xr](material_shader.xr). The shell generates stripes using WGSL, and continues to use PBR lighting. The decorative strips use a separate lighting-free program, and the right-side slots use imported materials. Switches and sliders allow you to view the effects of shaders, parameters, and transparent cutting.

Run `bazel run //examples/puzzle3d:play_material_texture_inputs` or preview [material_texture_inputs.xr](material_texture_inputs.xr). The two panels on the left are reading the same image in sRGB and linear modes. The two-dimensional source is shown in the material sampling window on the right. The button can update the color of the two-dimensional source, and the switch can disable the texture input.

Run `bazel run //examples/puzzle3d:play_vertex_program` or preview [vertex_program.xr](vertex_program.xr). The basic geometry of the red model is located on the right side of the camera. The vertex program moves it into the view. The button and slider can be used to modify the displacement parameters, and the shadows are updated accordingly. You can switch to the motion vector TAA to view the result of the reprojection.

Run `bazel run //examples/puzzle3d:play_material_lighting` or preview [material_lighting.xr](material_lighting.xr). On the left, customize the diffuse reflection, highlights, and ambient reflection of direct lighting through WGSL. On the right, display the built-in PBR. Four buttons allow switching between light sources. The projection switch is used to observe the shadows of custom lighting.

## Primitives

```sh
bazel run //examples/puzzle3d:play_primitive_meshes
```

The three models use rectangles, cylinders, and cones respectively. A higher perspective can reveal the individually colored cylinder top cover. You can switch between rectangular cutouts or enable the particles emitted from the surface of the cone. VS Code can directly preview `primitive_meshes.xr`.

## Materials by slot

```sh
bazel run //examples/puzzle3d:play_material_slots
```

A glTF mesh has three side-by-side panels. The left-side shell can be modified and trimmed by name or original index `#2`. The middle decorative strip uses `#0`, while the right side corresponds to the default material of the source model. VS Code allows for previewing of `material_slots.xr` and viewing slot completion.

## Declarative material maps

```sh
bazel run //examples/puzzle3d:play_authored_texture
```

Drag the tile and rotation sliders to see the changes in UVs. Enable "Eccentric Rotation" to move the center to the `(0.7, 0.5)` of the UVs. "Horizontal Flip" and "Vertical Flip" mirror the corresponding axes. Combine "Background Color Cutoff" to observe how the transparent areas move together in both the surface and shadows. On the right side, you can switch the normal map, or replace it with the UVs imported from the model. VS Code can directly preview `authored_texture.xr`.

## glTF material comparison

Run `bazel run //examples/puzzle3d:play_materials` or preview [materials.xr](materials.xr) in VS Code. The upper row shows matte, clearcoat and clearcoat with intensity and roughness maps. The lower row shows baseline emission, fivefold emission and clearcoat with a separate normal map. Drag the slider to change the incident direction and enable HDR to compare emission under tone mapping.

## Thin glass in glTF

Run `bazel run //examples/puzzle3d:play_transmission`, or preview [transmission.xr](transmission.xr) in VS Code. The left side controls the transparency of the glass with the R channel, while the right side uses a rough texture and colors the checkerboard pattern behind it. The upper half of the frosted glass is cut out using alpha clipping. The switch allows for comparison between the foreground transparent layer and the HDR synthesis.

## Volumetric refraction in glTF

Run `bazel run //examples/puzzle3d:play_volume`, or preview [volume.xr](volume.xr) in VS Code. The two glass blocks share the same material. The glTF node on the right block is enlarged twice along the depth axis. You can adjust the thickness slider to see the degree of absorption. You can also switch between checkerboard pattern and volume refraction to observe the displacement of the background.

## Local reflection probes

Run `bazel run //examples/puzzle3d:play_reflection_probes`, or preview [reflection_probes.xr](reflection_probes.xr) in VS Code. The spheres use cold-colored probes from left to right, the closest probe in the overlapping area, warm-colored probes, and global HDR. Switch between local reflection and parallax correction, or rotate the camera to align with the highlight positions.

## Real-time scene reflections

Run `bazel run //examples/puzzle3d:play_live_reflections`, or preview [live_reflections.xr](live_reflections.xr) in VS Code. Switch the color card behind the main camera, causing the reflection on the sphere to change accordingly. After switching to "Fixed First Frame", click "Refresh Probe" to explicitly update the cube map.

The right-side button allows switching between updating in the same frame, updating per face, and hierarchical pre-filtering. During the frame division, the ball will display the previous complete reflection, until the new texture is completed.

Run `bazel run //examples/puzzle3d:play_probe_capture_feed` or preview [probe_capture_feed.xr](probe_capture_feed.xr). The probe on the sphere reflects the reflection from the screen behind the main camera. The texture of the screen is sampled from another camera's name screen. You can switch between the source layer, fix or refresh the probe, and also open the postprocessing window to read the same texture.

## Import glTF cameras

Run `bazel run //examples/puzzle3d:play_imported_cameras`, or preview [imported_cameras.xr](imported_cameras.xr) in VS Code. Switch between perspective, orthographic, and infinite perspective cameras. Adjust the glTF animation time of the perspective camera using the slider.

## Asymmetric frusta

Run `bazel run //examples/puzzle3d:play_off_axis_camera`, or preview [off_axis_camera.xr](off_axis_camera.xr) in VS Code. Drag the slider to adjust the near clipping plane of the camera composition, and click the square that appears at the edge to select it. Use "Center" to restore the symmetric visual cone.

## Reversed depth

Run `bazel run //examples/puzzle3d:play_reverse_depth`, or preview [reverse_depth.xr](reverse_depth.xr) in VS Code. The two panels are approximately 100 scene units away from the camera, with a separation of only 0.02 along the depth direction. Switching to "reverse depth" allows you to compare the occlusion results of the blue far panel and the orange near panel. Additionally, switching to "MSAA" enables you to verify the multi-sample depth selection. In both depth modes, the picking at the center of the screen hits the near panel.

## Preload 3D resources

Run `bazel run //examples/puzzle3d:play_resource_preload`, or preview [resource_preload.xr](resource_preload.xr) in VS Code. Enabling "preloading" will upload the main mesh of the three models, the two alternative meshes of the central model, and their textures in frames. Click "Show Model", and then use the button on the right to switch the level of detail of the central model. Rust can view the number of times the preloaded files are uploaded through `Renderer::scene_draw_stats().preloaded_meshes`.

## Inline 3D in a window

Run `bazel run //examples/puzzle3d:play_inline_view`, or preview [inline_view.xr](inline_view.xr) in VS Code. Switch to "Inline Window" to compare the two rendering paths. Enable "Second Viewport" to observe the order of overlapping viewports and 2D annotations. When "MSAA" is enabled, the main viewport will use a non-screen rendering path. When "Clipping" is enabled, 3D content is only rendered within the logical rectangle of the main viewport, while the background outside the rectangle remains clear.

Run `bazel run //examples/puzzle3d:play_window_layers`, or preview [window_layers.xr](window_layers.xr). After switching between the underlying and top-level layers, click the area where the viewport overlaps with the button. Observe the number of clicks received by the 2D button and the 3D viewport. Turn on "MSAA" to compare the order of operations during offscreen synthesis.

## Use a 3D viewport as a texture

Run `bazel run //examples/puzzle3d:play_viewport_texture`, or preview [viewport_texture.xr](viewport_texture.xr). The right panel reads the color output from the left side through a hidden viewport. Switching between source color schemes allows you to observe the updates that are transmitted along two levels of dependency. Turning on "Output Only for Texture" can hide the source viewport, while still continuing to update the right panel.

Run `bazel run //examples/puzzle3d:play_viewport_image`, or preview [viewport_image.xr](viewport_image.xr). The left image directly samples the hidden 3D viewport, while the right image is forwarded through a named 2D layer. You can switch the color scheme to see both the translucent backgrounds on both sides updated together. You can also individually color the right image.

## Import glTF lighting

Run `bazel run //examples/puzzle3d:play_punctual_lights`, or preview [punctual_lights.xr](punctual_lights.xr) in VS Code. The red dot light and green spotlight are driven by glTF animation, while the blue directional light provides the background color. The slider allows you to adjust the animation duration, as well as switch between importing lighting and handcrafted ambient light.

## Volume dispersion in glTF

Run `bazel run //examples/puzzle3d:play_dispersion`, or preview [dispersion.xr](dispersion.xr) in VS Code. Switch to "Volume Dispersion" and compare the black-and-white stripes after using the same glass block. Drag the tilt angle slider to see the separation of red, green, and blue light paths.

## Dielectric specular reflection in glTF

Run `bazel run //examples/puzzle3d:play_dielectric`, or preview [dielectric.xr](dielectric.xr) in VS Code. The top row shows four types of refractive indices, while the bottom row displays reflection intensity and color maps, mirror coloring, as well as a comparison with pure metals. You can switch between direct light and HDR environment probes.

## glTF texture coordinates

Run `bazel run //examples/puzzle3d:play_uv_atlas`, or preview [uv_atlas.xr](uv_atlas.xr) in VS Code. The two image cards above use the same texture. The texture on the right is read from another set of UVs, and the pattern is rotated, mirrored, and offset. The transparent holes move with the new coordinates. The normal map on the right side is mirrored. Drag the slider to see the opposite direction of the highlights on both sides.

## Texture minification

Run `bazel run //examples/puzzle3d:play_texture_mips`, or preview [texture_mips.xr](texture_mips.xr) in VS Code. The two cards share the same odd-sized grid. The left side uses nearest-neighbor algorithms, while the right side uses three-dimensional mipmaps. Adjust the movement distance and the perspective slider to compare the textures of the two cards from different perspectives.

## FXAA

Run `bazel run //examples/puzzle3d:play_fxaa` or preview [fxaa.xr](fxaa.xr) in VS Code. Use two anti-aliasing switches to control the blending of edges and thin lines, and you can combine MSAA with FXAA. "Transparent" allows the background color to show through the outline, while "Jitter" takes effect when the final color is rendered.

## Specular antialiasing

Run `bazel run //examples/puzzle3d:play_specular_aa`, or preview [specular_aa.xr](specular_aa.xr) in VS Code. From left to right, there are a polished metal object, a translucent sphere with varnish, and a unlit reference. Drag the slider to move the camera, and compare the highlights before and after turning on the contrast switch. Select "Environmental Reflection" and switch to the HDR probe lighting.

## Intersecting transparent surfaces

Run `bazel run //examples/puzzle3d:play_transparency` or preview [transparency.xr](transparency.xr) in VS Code. Under the default sub-mesh sorting, reversing the order of model rows will change the blending result of the two intersecting pieces. You can use the "Default Sorting" button to apply a positive or negative depth offset to the red piece, and then reverse the row order to verify the explicit sorting. When "Weighted Transparency" is enabled, you can compare the colors on both sides of the intersection point. The opaque box in front still occludes the two pieces. Selecting "Per-Pixel Transparency" allows you to see how the two pieces are synthesized at different actual depths on both sides of the intersection line. HDR and 4× MSAA can be switched independently. When 4× MSAA is enabled, you can compare the effect of per-sample synthesis at the geometric edge. "Clipping" can reduce the coverage area of the transparent list, while retaining the color mixing and occlusion relationships within the retained area.

## Screen-space ambient occlusion

Run `bazel run //examples/puzzle3d:play_occlusion` or preview [occlusion.xr](occlusion.xr) in VS Code. Use "Environment Shadows" to switch between shadow effects, and drag the slider on the right to adjust the sampling radius. You can compare the effects when perspective, orthographic, HDR, and transparent patches appear together. Transparent patches support 4× MSAA and weighted transparency.

## Procedural sky

Run `bazel run //examples/puzzle3d:play_procedural_sky` or preview [procedural_sky.xr](procedural_sky.xr) in VS Code. The left ball shows diffuse reflection, while the right ball shows specular reflection from metal surfaces. "Twilight" changes the color of the sky, and "Move the Sun" changes the elevation angle of the sun. "Show Sky" allows you to hide the background separately, and "Program Sky" switches to the file probe of the same scene.

By running `bazel run //examples/puzzle3d:play_program_sky` or previewing [program_sky.xr](program_sky.xr), it is possible to compare the background and ambient light of the same WGSL sky. Moving the sun will update the sky and the illuminated areas of the two spheres. Adjusting the camera observation cube separately is also possible.

Selecting "Frame-based construction" will divide 32 filtered samples into 4 frames. When moving the sun, the background will be updated first, and the complete ambient light of the two spheres will be updated together after they are ready.

The "Background Mode" allows switching between cubes and three screen space resolutions. When "Ambient Light" is turned off, the clarity of the sun in the background can be observed independently. When "Ambient Light" is enabled, switching to the background mode reuses the same IBL result.

When the "Texture Sky" option is checked, the same sky shader will mix two-dimensional band data, KTX2 cubes, and three-dimensional data. You can switch the background mode first, and then turn on the ambient light to see how both approaches use the same texture input.

Run `bazel run //examples/puzzle3d:play_skybox` or preview [skybox.xr](skybox.xr), and switch between the HDR cross-section, procedural backgrounds, and illuminated environments. You can rotate and blur the backgrounds separately, and use the two spheres in the front to compare with the illuminated area.

Run `bazel run //examples/puzzle3d:play_probe_controls` or preview [probe_controls.xr](probe_controls.xr). Use "pitch" and "roll" to change the light direction of the two balls. Use "horizon" to compare the light from the lower half of the probe. Switch between "global probe", "local HDR", and "real-time reflection" to observe the local reflection of the metal ball on the right side.

## HDR bloom

Run `bazel run //examples/puzzle3d:play_bloom` or preview [bloom.xr](bloom.xr) in VS Code. The orange glowing material is taken from a model with a glTF glow intensity extension. You can switch between ambient light, occlusion, and foreground glass, and drag the "Intensity" slider. The glass will enable 4× MSAA and weighted transparency.

Run `bazel run //examples/puzzle3d:play_lens_flare` or preview [lens_flare.xr](lens_flare.xr). Open "Glow" to observe the ghost shadows and halos on the opposite side of the light source. Switch between "Bounce" and "Camera Texture" to see the overlapping effects. Turn on "Oclusion" to cover the light source.

## Depth of field and focus plane

Run `bazel run //examples/puzzle3d:play_focus` or preview [focus.xr](focus.xr) in VS Code. The three cards are located at the foreground, focal plane, and background respectively. Drag the "Focal" slider to switch between the clear areas of the three cards. The glass will enable 4× MSAA and weighted transparency, while HDR will enable the floodlighting effect of the top light spots.

## Tone mapping and color adjustment

Run `bazel run //examples/puzzle3d:play_tone` or preview [tone.xr](tone.xr) in VS Code. Click the curve name to switch the display of the curve in the HDR viewport on the left, while keeping the LDR reference of the same material group on the right. The sliders for brightness, contrast, and saturation affect both viewports.

Run `bazel run //examples/puzzle3d:play_display_finish` or preview [display_finish.xr](display_finish.xr). Compare the left viewport with the vignette, sharpening and 8-bit dithering on the right. Enable each effect individually or combine them.

## LUT color grading

Run `bazel run //examples/puzzle3d:play_lut` or preview [lut.xr](lut.xr) in VS Code. Click the preset name to switch between original color, identity, warm tone, and inverse tone. Use the "Mix" slider to adjust the proportions. Select "HDR + Bounce" to see how the same LUT affects the final colors in the HDR synthesis.

## Custom 3D postprocessing

Run `bazel run //examples/puzzle3d:play_custom_effect`, or preview [custom_effect.xr](custom_effect.xr) in VS Code. Open "Holographic" and "Read Depth" to observe the contours and scan lines of objects. Adjust the slider to change the mixing intensity, while keeping the mesh background of the underlying interface. Save [hologram.wgsl](effects/hologram.wgsl) to update the effects in the preview.

Run `bazel run //examples/puzzle3d:play_effect_chain`, or preview [effect_chain.xr](effect_chain.xr). After two times of half-resolution blur, the composite channel retains clear objects and a soft halo. Switching between "Composite Original" and "First Composite" allows you to see results in different order, with the slider adjusting the blur radius.

Run `bazel run //examples/puzzle3d:play_named_effect_buffers`, or preview [named_effect_buffers.xr](named_effect_buffers.xr). The composite channel can simultaneously display both the clear shaded branch and the blurred result. Turning off "Cooler Shaded Branch" allows you to check the fallback when missing named textures occur. Turning off "Retain Clear Branch" enables you to observe the effect of using the previous channel.

Run `bazel run //examples/puzzle3d:play_effect_history`, or preview [effect_history.xr](effect_history.xr). Click "Move Block" to see the ghosting effect left by the previous frame. "Continuous fading" will continue to advance the effect frame, and "Clear Ghosting" will reset the history. The slider controls the retention ratio of the historical colors.

Run `bazel run //examples/puzzle3d:play_effect_buffer_formats`, or preview [effect_buffer_formats.xr](effect_buffer_formats.xr). The two half-screen views display the same texture. On the left side, you can switch between filtering and addressing. On the right side, you can see examples of nearest neighbor and edge extension. Changing the output format allows you to observe single-channel masks, signed dual-channel data, and HDR colors.

Run `bazel run //examples/puzzle3d:play_effect_texture_inputs`, or preview [effect_texture_inputs.xr](effect_texture_inputs.xr). The first two columns display the same PNG image in different color spaces. The third column shows the real-time 2D source in the window. The last column displays the model material that uses the same PNG image.

Run `bazel run //examples/puzzle3d:play_effect_surface` or preview [effect_surface.xr](effect_surface.xr). The button allows you to view the material's normal, the roughness read from the two postprocessing resolutions, as well as the world coordinates of the depth reconstruction. Perspective cameras, transparent layers, and surface sampling can all be switched independently.

Run `bazel run //examples/puzzle3d:play_scene_capture` or preview [scene_capture.xr](scene_capture.xr). The two effects above use different sampling methods to read the same side camera image. The button allows you to switch between cameras, layers, or turn off capturing. The content of the main camera is displayed below.

Run `bazel run //examples/puzzle3d:play_capture_material` or preview [capture_material.xr](capture_material.xr). The two screens each read the intermediate capture and the original image. The small window at the top is sampled by postprocessing. Switching between layers will refresh all three places simultaneously, and the cycle switch will display the fallback color for missing textures.

Run `bazel run //examples/puzzle3d:play_capture_attachments` or preview [capture_attachments.xr](capture_attachments.xr). The postprocessing bar above and the material below read the depth and normal attributes of the same camera. The moving source model can be used to compare the changes in depth. Turning off the normal and postprocessing allows us to observe the configuration with only depth settings.

Run `bazel run //examples/puzzle3d:play_capture_positions` or preview [capture_positions.xr](capture_positions.xr). The effects above and the material below display the world coordinates reconstructed from depth by two separate cameras, with colors indicating their distinctness. You can move the left-capturing camera, adjust the plane, or switch to the right-side perspective view.

Run `bazel run //examples/puzzle3d:play_capture_material_channels` or preview [capture_material_channels.xr](capture_material_channels.xr). The delayed lighting above retrieves the normal, roughness, base color, metallicness, emission, and occlusion from the world coordinates at the original depth. The two material panels below each display the RGB and A values of an attachment. Moving the point light source reuses the geometric attachment, and switching the metallicness will refresh the material data. The "Show Only Emission" mode only retrieves the emission and occlusion attachments.

Run `bazel run //examples/puzzle3d:play_capture_composite` or preview [capture_composite.xr](capture_composite.xr). The delayed lighting image and its corresponding depth are brought into the main viewport. The glass is synthesized in the forward channel. Clicking "Front" allows the glass to cross the blue surface. "Depth" controls the import of depth data, and "Weighted" switches the viewport's transparent blending mode. "Offscreen" makes the glass a separate named capture, reading the upstream lighting and depth, and then sending the synthesized image to the main viewport. In offscreen mode, you can use the "All" button to cycle between all, opaque, transparent, and only synthesis input. Selecting "Override" allows for independent material rendering of the currently selected geometry. Selecting "Pipeline" enables the glass to pass through depth testing, allowing you to see the occlusion results when importing depth. In this mode, you can use "Viewport" to shrink the glass to the central viewport, and then use "Scissor" to keep only a part of it. In offscreen mode, "Clear near" and "Clear far" use `greater` to pause the depth import, demonstrating how the same geometry is affected by the initial depth. Selecting "Stencil" creates a template mask using the first camera, and then allows the glass in the second camera to be synthesized only within the mask. Clicking "Wireframe" creates triangular edges, and clicking "Fill" restores the filling. Both modes can use template masks.

## Heightmap terrain

```sh
bazel run //examples/puzzle3d:play_heightfield
```

Use `@mesh-url("models/ridge.png", lightmap-uv, auto-lod)` to load a 16-bit grayscale terrain. Point terrain will place golden markers at the target points. Drag the slider to adjust the perspective. Selecting "Flatten the terrain" will change the height, and markers will move along the ground based on the ray query results. You can directly preview `heightfield.xr` in VS Code.

## Morning fog in a valley

```sh
bazel run //examples/puzzle3d:play_fog
```

Compare the markings of height and distance in the same valley. You can independently switch between height fog and distance fog, adjust the curve, invert the height range, and enable highlight transmission. VS Code can preview `fog.xr` in real time.

## Local volumetric fog

```sh
bazel run //examples/puzzle3d:play_volumetric_fog
```

An example uses a blue box-shaped fog and an amber ellipsoidal fog, comparing objects before, during, and after the fog. You can switch between fog and geometric displays, and drag the slider around the view. VS Code allows real-time preview of `volumetric_fog.xr`.

## Volumetric light and fog shadows

```sh
bazel run //examples/puzzle3d:play_fog_lighting
```

Switch between point lights, directional lights, and spotlights. Drag the slider to adjust the brightness of the lights. When fogging is enabled, the baffle will leave dark areas in the fog. VS Code can directly preview `fog_lighting.xr`.

## Fog rotation and height falloff

```sh
bazel run //examples/puzzle3d:play_fog_profiles
```

Drag the slider on the right to rotate the box-shaped fog body, and switch between height attenuation and reverse direction. The overlapping warm-colored ellipsoids have their own world height ranges. VS Code can directly preview `fog_profiles.xr`.

## Moving volumetric fog

```sh
bazel run //examples/puzzle3d:play_fog_noise
```

Switch between "Fog Cloud" to compare uniform fog with 3D noise, adjust the slider to control the noise, or turn on "With Wind" to start the animation. For example, combine height attenuation, volume light, and occlusion onto the same fog. VS Code can directly preview `fog_noise.xr`.

## Candidate picking

```sh
bazel run //examples/puzzle3d:play_filtered_picking
```

The two blocks that are clicked together. When "Only pick the one behind" is enabled, only the candidate behind is hit. If this option is unchecked, the blocks in front will appear at the beginning of the hit results. You can also pick the anonymous model by opening the layer where the orange model is located. VS Code can directly preview `filtered_picking.xr`.

## 3D marquee selection

```sh
bazel run //examples/puzzle3d:play_marquee
```

Drag the rectangle in any direction in the viewport. The labels will display the models in the box, including those hidden behind the front blocks and the anonymous model on the right. Switching between orthogonal camera, content layer, or animation pose can help you observe the changes in the selected results. VS Code can directly preview `marquee.xr`.

## Nearest surface point

```sh
bazel run //examples/puzzle3d:play_closest_surface
```

Drag the slider to move the purple probe. The yellow marker snaps to the nearest triangle within the radius. Restrict the search to the left panel, enable deformation or skeletal animation and scrub time to watch the point follow the mesh. Enable the right model to include its layer in the search. Preview `closest_surface.xr` directly in VS Code.

## Sphere sweeps

```sh
bazel run //examples/puzzle3d:play_sphere_cast
```

Change the radius of the sphere and the distance of the request movement. Observe the sphere stopping at the edge of the wall. When "Independent Collider Shape" is enabled, the sphere will touch the collider composed of two boxes in advance. Turning on "Capsule Collider Shape" allows switching to two capsules, with orange dots indicating the actual contact points. The terrain sweep uses a separate height map collision row. When "Wall Blocking" is turned off, the sphere can pass through, and the wall can still be picked up. The example also queries the height map contact points and overlapping records. VS Code can directly preview `sphere_cast.xr`.

## Wall sliding

```sh
bazel run //examples/puzzle3d:play_sphere_slide
```

The yellow ball indicates the final point after the oblique displacement is constrained by the wall. Switch to "Corner Wall" to view the length of the displacement along the wall. Press "Take a Step" to submit the displacement. The direction keys and WASD can be used to move the cyan ball. The two sliders on the right adjust the preview of the displacement. VS Code can directly preview `sphere_slide.xr`.

## Ground movement

```sh
bazel run //examples/puzzle3d:play_sphere_walk
```

The yellow ball indicates the next landing point. Switch to "Step Up" to compare with the shorter steps, and switch to "On Ground" to compare with the landing point after the lower step. Press "Take a Step" to submit the displacement. The direction keys and WASD can be used to control the ball's movement along the platform and slopes. VS Code can directly preview `sphere_walk.xr`.

## 3D particles

```sh
bazel run //examples/puzzle3d:play_particles
```

The fountain on the left continuously emits orange particles, while the blue-colored burst is triggered by the button on the right. You can drag the slider to select any frame during the pause. Switching between occlusion, weighted transparency, HDR, and 4× MSAA allows you to compare the rendering effects. When previewing `particles.xr` in VS Code, you can adjust the initial speed or color while observing the particle distribution at the same time.

## Particle sprite sheets

```sh
bazel run //examples/puzzle3d:play_sprite_particles
```

On the left side, the sprite shows the current frame of the horizontal PNG. In the middle, a single-frame image is displayed. On the right side, different particles are shown playing the same image with different phases and speeds. You can drag the timeline to cycle, reverse, loop, or interpolate. When previewing `sprite_particles.xr` in VS Code, you can adjust the image, playback cycle, and starting frame.

## Particle blending and color ramps

```sh
bazel run //examples/puzzle3d:play_particle_materials
```

The button on the left allows you to switch between normal mixing, adding color, filtering, and overlay. Drag the lifespan slider to see the impact of the color palette on the soft circle sprite and the circular texture's color and transparency. The particles on the right select rows from the color palette based on their seeds. VS Code can preview `particle_materials.xr` and refresh the effect after modifying the PNG file.

## Spatial particle emission

```sh
bazel run //examples/puzzle3d:play_particle_emitters
```

On the left side, switch between box, sphere, and cylinder. Choose whether to emit from the volume or surface. Use the slider to rotate it. On the right side, switch between conical, target, and constant velocity vector modes. Drag the timeline to observe the trajectory of each particle approaching the target. VS Code can directly preview `particle_emitters.xr`.

## Mesh surface emission

```sh
bazel run //examples/puzzle3d:play_particle_mesh_emitters
```

The example glTF has two triangular faces with different areas and orientations. The top display shows the birth positions, while the bottom shows the particle trajectories separated along the normal of each face. You can cut to the target direction, box mesh, or adjust rotation, scaling, and time. VS Code can directly preview `particle_mesh_emitters.xr`, and also edit glTF to see the results in real time.

## Particle affectors

```sh
bazel run //examples/puzzle3d:play_particle_affectors
```

The blue particles are controlled by the effector, while the orange particles move along their original trajectory. Click the button on the left to switch between attraction, repulsion, gravity, and rotation around a point. Drag the time slider to view particles of different ages. When "Stacking Gravity" is enabled, swapping the order of effectors can show two results: attraction first, then falling, and finally a concentrated focus at the target. VS Code can directly preview `particle_affectors.xr`.

## Particle trails

```sh
bazel run //examples/puzzle3d:play_particle_trails
```

The blue bands show the historical positions of the particles, while the orange sprites are used to compare the current positions of the particles. By switching between different segments, you can see the difference between straight lines and curves. When the rotation effector is enabled, the bands will bend along the new trajectory. Dragging over the end of the lifespan allows you to view the remaining traces after fading. VS Code can directly preview `particle_trails.xr`.

## Model particles

```sh
bazel run //examples/puzzle3d:play_particle_models
```

Two particles share a cube or glTF mesh. You can drag the time slider to observe their independent movement, scaling, and rotation. Switch between occlusion and transparency to see the combined result of the model particles and ordinary meshes in the same viewport. VS Code can directly preview `particle_models.xr`.

```sh
bazel run //examples/puzzle3d:play_particle_lighting
```

In `particle_lighting.xr`, the model's particle shadows are projected onto the wall, and the probe reflects in the scene next to the mirror ball. Dragging the time slider allows you to observe how the shadows and reflections move along with the particles. Switching between capturing each layer enables you to see the probe updates per frame.

### Material texture channels

```sh
bazel run //examples/puzzle3d:play_material_channels
```

By opening `material_channels.xr`, you can preview it in VS Code. The button on the left allows switching between RGB and four single-channel settings. The same image can provide data for background color, self-luminescence, and metal roughness. Enabling shadows allows you to see how the background color channel affects transparent cutting and projection.

### Vertex color masks

```sh
bazel run //examples/puzzle3d:play_vertex_masks
```

In `vertex_masks.xr`, click the button on the left to switch between vertex RGBA and pure material colors. After disabling vertex colors, the buttons in the middle and right can be used to test metalness, roughness, highlights, and transmission masks using the same vertex data.

### Optical materials

```sh
bazel run //examples/puzzle3d:play_material_optics
```

In the `material_optics.xr` preview, you can switch between Thin and Thick to observe the absorption effect. Select highlights and occlusion, then turn on Maps to compare different material parameters. Enable the striped background and adjust `dispersion` to see how the glass with thickness separates colors.

### Fresnel reflection

```sh
bazel run //examples/puzzle3d:play_material_fresnel
```

On the left side is the underlying material, and on the right side is the varnish. By clicking on each button, you can compare the standard curves and offsets of each material. After enabling Sphere and Light probe, adjusting `base-power` or `coat-power` allows you to observe how edge reflection changes with the perspective.

### Brushed metal

```sh
bazel run //examples/puzzle3d:play_material_anisotropy
```

In `material_anisotropy.xr`, switch between horizontal and vertical highlights. The Direction map allows the upper half of the texture to display different drawing directions, while the lower half remains isotropic. When Sphere and Light probe are enabled, you can observe the changes in the direction of environmental reflections.

### Parametric meshes

```sh
bazel run //examples/puzzle3d:play_parametric_geometry
```

In `parametric_geometry.xr`, you can switch the shape and drag the slider to change the radius of rings, spheres, or cylinders. You can also place another instance with the same mesh, and observe how the shape changes affect the shadows.

### Custom triangle meshes

```sh
bazel run //examples/puzzle3d:play_authored_mesh
```

In `authored_mesh.xr`, "Move corner" modifies the vertex table separately, while "Move triangle" modifies the index table separately. Both operations will change the panel outline and the collision area. The instance is placed again, using the same mesh.

### Mesh material sections

```sh
bazel run //examples/puzzle3d:play_mesh_subsets
```

In `mesh_subsets.xr`, the Move badge moves the material slot to the middle set of triangles. The Hide badge shows the alpha clipping of this slot and its impact on picking. The Second UV switches the coordinate group used by the right-side texture.
