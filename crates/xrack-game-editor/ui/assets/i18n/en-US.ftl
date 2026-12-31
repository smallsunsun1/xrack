material = Material
animation = Animation
particles = Particles
save = Save
undo = Undo
redo = Redo
reload = Reload
preview = Preview
pause = Pause
play = Play
properties = Properties
scrub = Scrub
reset = Reset
next-clip = Next clip
choose-model = Choose --model to preview a mesh
preset = Next preset
saved = Saved
dirty = Edited
hint = Edit the selected property and press Enter.
discard-title = Discard changes?
discard-text = Unsaved changes to this resource will be lost.
show-box = Show box
show-sphere = Show sphere
mat-graph = Material graph
node-palette = Add node
node-preview = Solo node
arrange = Auto layout
wire-guide = Drag an output to an input. Click a connected input to remove its wire.
wire-active = Output { $id } selected. Choose an input to connect.
add-color = Color
add-mix = Mix
add-multiply = Multiply
add-add = Add
add-invert = Invert
add-fresnel = Fresnel
add-checker = Checker
add-stripes = Stripes
add-emission = Emission
add-orm = Packed ORM
add-finish = Surface
duplicate = Duplicate
output = Set output
unlink = Disconnect
delete = Delete
track-editor = Clip and keyframes
next-track = Next track
prev-track = Previous track
key-time = Key time in seconds
apply = Apply
capture = Add key
crossfade = Mix → { $clip }
blend = Blend
loop = Loop
step = Step
linear = Linear
smooth = Smooth
clear-track = Reset track
set-cue = Set action cue
layer-index = Emitter { $index } of { $count }   ›
add-layer = Add emitter
slopes = { $axis }   ·   In / out tangents per second
incoming = Incoming tangent
outgoing = Outgoing tangent
set-slopes = Apply tangents
auto-slopes = Auto tangents
sibling-image = Choose a PNG in the material folder
png-filter = PNG images (*.png)
texture = Texture
normal = Normal
extract = Extract
insert-fn = Insert function
wrap-fn = Wrap
function-filter = Material functions (*.xrmaterial)
mix-title = Audio mixer
mix-music = Music
mix-dialogue = Dialogue
mix-fx = Effects
mix-ambient = Ambience
mix-cut = Reduction { $percent }%
mix-bounce = Export WAV
mix-wav = Wave audio (*.wav)
mix-mute = Mute
mix-unmute = Unmute
mix-wet = Effects on
mix-dry = Bypassed
mix-duck = Duck music
mix-guide = Reference tones · Peak and RMS levels
mix-add = Load WAV
mix-attach = No input on this bus
mix-loading = Processing WAV…
mix-summary = { $count } inputs    ·    { $ms } ms
mix-clear = Clear
mix-solo = Solo
mix-position = Spatial
mix-stereo = Stereo
mix-pan = Pan { $value }%
mix-distance = Distance { $value } m
mix-blocked = Occlusion { $value }%
mix-input-hint = Select a bus to load a WAV for this session. Long tracks use temporary disk space.
mix-stereo-hint = Stereo keeps both channels. Select Spatial to position a mono source within 40 m.
mix-listen = Listen
mix-stop = Stop
mix-repeat = Loop

fx-title = XRack Atelier
fx-fx = Effects
fx-rig = Rig & shape
fx-map = Tile world
fx-open = Open
fx-output = Export
fx-group = Subgraph
fx-views = PLAYBACK
fx-preview = Viewport
fx-live = Canvas
fx-world = World
fx-nodes = Effect graph
fx-stats = Simulation
fx-entities = Emitters
fx-layers = LAYERS
fx-data = PROPERTIES
fx-node = Node
fx-debug = Inspect
fx-timeline = Timeline
fx-marks = Break on impact
fx-slot = Slot
fx-brush = Brush
fx-shape = Sculpt
fx-weights = Weights
fx-mesh = Wireframe
fx-reload = Reimport
fx-paint = Paint
fx-erase = Erase
fx-break = Fracture
fx-reveal = Light bake
fx-light = Lighting
fx-bake = Flipbook
fx-cache = Cache
fx-routing = Event links
fx-listen = Input
fx-screen = Scene
fx-sheet = Sheet
fx-lifetime = Lifetime
fx-previous = Previous frame
fx-following = Next frame
fx-tools = TOOLS
fx-add = Insert
fx-remove = Remove
fx-source = Source
fx-parameter = Parameters
fx-solo = Isolate
fx-switch = Next sample
fx-exported = Exported
fx-choose = Choose file
fx-flow = Flow field
fx-image = Sprite sheet
fx-example = Sample
fx-start = Restart
fx-focus = Focus
fx-enter = Edit a value and press Enter.
fx-titlegraph = Graph
fx-fxfilter = Workshop assets (*.xrvfx *.psd *.psb *.aseprite *.ase *.png *.tmj *.tmx *.xreffect *.xrsprite *.xratlas *.xrworld *.xrwater *.xrstage *.xrskill)

fx-reset-brush = Reset brush

fx-gi = Live GI

fx-sheetfilter = Effect flipbooks (*.xratlas)

fx-other-language = 简体中文

fx-outfit = Outfit

fx-tool-caption = { $code ->
    [stage-motion] Copy rig inputs
    [stage-channel] Next event
    [stage-fork] Make unique
    [stage-resume] Release pose
    [stage-owners] Skill references
    [stage-animate] Play motion
    [map-collider] Draw collider
    [map-apply-collider] Apply collider
    [map-reset-collider] Reset collider
    [stage-fire] Flame
    [stage-ripple] Breaking wave
    [stage-entry] Water entry
    [stage-fracture] Break sprite
    [stage-reflect] Water surface
    [stage-copy] Duplicate
    [stage-delete] Remove
    [stage-event] Add event
    [stage-camera-key] Camera cue
    [stage-delete-key] Remove cue
    [liquid-planar] 2D tank
    [liquid-space] 3D reservoir
    [liquid-shore] Shore
    [liquid-inject] Splash
    [liquid-mark] Show spray
    [liquid-clear] Clear pulses
    [op-lookup] Read { $name }
    [op-formula] { $name }
    [skin-contour] Draw shadow
    [skin-finish] Apply outline
    [skin-reset-outline] Reset outline
    [skin-material] Material
    [map-bake-region] Bake region
    [obj-move] Object select
    [obj-box] Region
    [obj-line] Route
    [obj-trigger] Polygon
    [obj-tile] Tile object
    [obj-save] Finish path
    [obj-delete] Delete object
    [auto-match] Terrain rule
    [skin-pose] Edit pose
    [skin-child] Draw child
    [skin-root] Draw root
    [skin-smooth] Smooth weights
    [skin-bind-area] Local rebind
    [skin-mirror] Mirror branch
    [skin-remove] Remove tip
    [skin-goal] IK target
    [skin-spring] Spring
    [skin-states] State graph
    [skin-cues] Event track
    [map-lamp] Place light
    [map-unlight] Delete light
    [map-copy] Capture
    [map-paste] Paint pattern
    [map-discard] Delete brush
    [skin-paint] Add weight
    [skin-subtract] Erase weight
    [skin-sculpt] Sculpt
    [skin-pivot] Set pivot
    [skin-grid] Bind grid
    [skin-alpha] Bind alpha
    [skin-motion] Motion
    [skin-solo] Solo layer
    [skin-lock] Lock joint
    [skin-wear] Next outfit
    [skin-fit] Fit accessories
    [map-stamp] Stamp
    [map-erase] Erase
    [map-split] Fracture
    [map-fill] Fill
    [map-pan] Pan
    [map-rotate] Rotate
    [map-mirror] Mirror
    [map-new] New spline
    [map-apply] Apply strip
    [map-close] Close and fill
    [map-remove] Remove point
    [map-cancel] Cancel spline
    [map-delete] Delete spline
    [op-curve] Curve
    [op-value] Value
    [op-add] Add
    [op-multiply] Multiply
    [op-mix] Mix
    [op-subtract] Subtract
    [op-sin] Sine
    [op-cos] Cosine
    [op-saturate] Clamp
    [op-curl] Curl noise
    [op-normalize] Normalize
    [op-greater] Compare
    [op-select] Select
    [op-swizzle] Swizzle
    [op-min] Min
    [op-max] Max
    [op-dot] Dot
    [op-cross] Cross
    [op-abs] Absolute
    [op-kill] Kill
    [op-store] Write { $name }
    [op-signal] Signal { $name }
    [op-field] Sample { $name }
    [op-call] { $name }
   *[other] { $name }
    }
fx-tool-explain = { $code ->
    [stage-motion] Use the rig preview recording
    [stage-channel] Cycle the declared graph events
    [stage-fork] Copy this skill for the selected instance
    [stage-resume] Blend back to the underlying motion
    [stage-owners] Choose an owning scene and actor
    [stage-animate] Add an animation override
    [map-collider] Start on an occupied tile
    [map-apply-collider] Update every matching tile
    [map-reset-collider] Use the grid shape
    [stage-fire] Torch with receiver light
    [stage-ripple] Make a wave and a reflection
    [stage-entry] Start a splash and a pulse
    [stage-fracture] Fracture the selected prop
    [stage-reflect] Add a shallow water solver
    [stage-copy] Reuse the same skill or actor
    [stage-delete] Remove selection and attachments
    [stage-event] Trigger an effect on this tick
    [stage-camera-key] Start a camera impulse
    [stage-delete-key] Remove selected skill key
    [liquid-planar] Planar FLIP / PIC
    [liquid-space] Volumetric FLIP surface
    [liquid-shore] Variable bed and waves
    [liquid-inject] Then click the canvas
    [liquid-mark] Toggle surface tracers
    [liquid-clear] Keep initial conditions
    [op-lookup] Table or matrix
    [op-formula] Validated expression
    [skin-contour] Click to place shadow points
    [skin-finish] Close and preview the shadow
    [skin-reset-outline] Use the mesh boundary
    [skin-material] Surface maps and shadows
    [map-bake-region] Keep other lighting pages
    [obj-move] Drag a marker or shape
    [obj-box] Drag a trigger rectangle
    [obj-line] Add waypoints in sequence
    [obj-trigger] Click to place each vertex
    [obj-tile] Place the current sprite
    [obj-save] Commit object geometry
    [obj-delete] Or discard the draft
    [auto-match] Apply brush to matching cells
    [skin-pose] Rotate a joint at this frame
    [skin-child] Drag from base to tip
    [skin-root] Start an independent branch
    [skin-smooth] Respect locked influences
    [skin-bind-area] Regenerate weights in brush
    [skin-mirror] Copy tracks across the center
    [skin-remove] Transfer weights to parent
    [skin-goal] Drag the selected tip
    [skin-spring] Toggle secondary motion
    [skin-states] Build or preview transitions
    [skin-cues] Edit cues at current tick
    [map-lamp] Click or drag a lamp
    [map-unlight] Remove selected lamp
    [map-copy] Drag a block of cells
    [map-paste] Use selected brush
    [map-discard] Remove selected pattern
    [skin-paint] Paint selected influence
    [skin-subtract] Redistribute to other joints
    [skin-sculpt] Drag to deform
    [skin-pivot] Pick the origin
    [skin-grid] Automatic chain and weights
    [skin-alpha] Tessellate opaque pixels
    [skin-motion] Toggle joint animation
    [skin-solo] Toggle isolation
    [skin-lock] Protect painted weights
    [skin-wear] Switch appearance
    [skin-fit] Bind unrigged layers
    [map-stamp] Paint selected tile
    [map-erase] Clear cells
    [map-split] Break into rigid shards
    [map-fill] Connected visible cells
    [map-pan] Move the view
    [map-rotate] Turn one step
    [map-mirror] Reflect the brush
    [map-new] Drag to set tangents
    [map-apply] Commit an open path
    [map-close] Finish a closed terrain
    [map-remove] Delete a selected key
    [map-cancel] Discard sketch
    [map-delete] Remove selected terrain
   *[other] { $count ->
        [one] 1 input
       *[many] { $count } inputs
        }
    }
fx-property = { $code ->
    [light-ambient] Ambient RGB
    [light-position] Light position
    [light-color] Linear RGB
    [light-power] Intensity
    [light-radius] Range
    [light-height] Elevation
    [light-softness] Shadow softness
    [light-shadow] Cast shadows
    [light-mask] Light channels
    [light-blend] Blend
    [light-shape] Light shape
    [stamp-name] Brush name
    [stamp-holes] Copy empty cells
    [view-scale] View zoom
    [view-pan] View offset  /  px
    [chain-count] Chain length
    [chain-solver] Solver  /  Limb, Fabrik, Ccd
    [chain-at] IK target
    [chain-pole] Bend direction point
    [chain-weight] IK weight
    [chain-goals] All IK goals
    [chain-springs] Spring settings
    [chain-transfer] Load motion from .xrsprite
    [states-name] State
    [states-start] Entry state
    [states-key] Blend parameter
    [states-line] Clips and thresholds
    [states-route] Trigger destination
    [states-links] Transition conditions
    [states-data] Controller
    [states-parameters] Preview parameters
    [cue-sound] Play sound
    [cue-effect] Trigger effect
    [cue-hit] Hit window
    [cue-foot] Foot contact
    [cue-signal] Signal
    [cue-all] Timeline events
    [object-id] Object ID
    [object-name] Name
    [object-class] Class
    [object-visible] Visible
    [object-at] Origin
    [object-size] Size
    [object-rotation] Rotation
    [object-shape] Geometry
    [object-data] Custom properties
    [tile-group] Connected terrain set
    [tile-rules] Terrain rules
    [path-details] Decorations
    [live-weight] Live GI weight
    [mat-asset] Shared .xrm2d
    [mat-normal] Normal PNG
    [mat-orm] AO / roughness / metal / height
    [mat-emission] Emission PNG
    [mat-opacity] Opacity PNG
    [mat-tint] Linear tint
    [mat-radiance] Emission gain
    [mat-depth] Parallax shift / px
    [mat-metal] Metalness
    [mat-roughness] Roughness
    [mat-receive] Light channels
    [mat-cast] Shadow channels
    [mat-shadow] Shadow opacity
    [mat-cutoff] Alpha cutoff
    [annotation] Note
    [node-group] Card group
    [preview-event] Preview event
    [event-names] Available events
    [event-position] Event position (XYZ)
    [event-velocity] Velocity (XYZ)
    [event-normal] Contact normal
    [event-impact] Impact strength
    [states-axis] Vertical parameter
    [states-sync] Timing clip
    [states-clip] Selected clip
    [states-layer] Action on selected joint
    [states-overlays] Masked actions
    [states-transition-priority] Transition priority
    [states-transition-ms] Transition duration / ms
    [states-transition-mode] Interrupt policy
    [states-transition-ease] Transition curve
    [states-condition] Transition conditions
    [mat-smooth] Smooth sampling
    [mat-source] Shadow source
    [mat-outline] Shadow contours
    [mat-dissolve] Dissolve
    [mat-rim] Dissolve edge
    [mat-blend] Surface blend
    [mat-water] Water response
    [canvas-plane] Canvas layer
    [canvas-order] Within layer
    [canvas-mask] Sprite mask
    [halo-enabled] Halo
    [lamp-enabled] Illuminate receivers
    [lamp-setup] Scene light settings
    [platform-one-way] One-way platform
    [platform-travel] Travel / px
    [platform-period] Round trip / ms
    [platform-conveyor] Conveyor / px per second
    [tile-contours] Tile colliders
    [stage-file] Place external asset
    [stage-item] Select by ID
    [stage-filter] Filter assets, instances, cues or bindings
    [marker-foot] Footstep · { $label }
    [marker-effect] Effect · { $label }
    [marker-sound] Sound · { $label }
    [marker-hit] Hit · { $label }
    [marker-signal] Signal · { $label }
    [stage-duration] Duration / ticks
    [stage-camera] Camera center / px
    [stage-view] Viewport size
    [stage-ambient] Ambient RGB
    [stage-map] Map .xrworld
    [stage-water] Water & reflection
    [stage-bg] Backdrop PNG
    [stage-gravity] Gravity / px per second²
    [stage-scale] Pixels per meter
    [stage-casts] All skill instances
    [stage-actors] All actors
    [actor-id] Actor ID
    [actor-at] World position / px
    [actor-scale] Local scale
    [actor-angle] Rotation / degrees
    [actor-layer] Layer
    [actor-order] Order
    [actor-atlas] Atlas
    [actor-sequence] Sequence
    [actor-frame] Static sprite
    [actor-clip] Starting motion
    [actor-outfit] Outfit
    [actor-path] Waypoints
    [actor-tint] Tint
    [actor-mask] Receive light mask
    [actor-cast] Cast shadow mask
    [actor-clip-mask] Clipping
    [cast-id] Instance ID
    [cast-asset] Skill asset
    [cast-owner] Actor attachment
    [cast-socket] Joint or socket
    [cast-start] Start tick
    [cast-offset] Local offset / px
    [cast-target] Target in world
    [cast-tint] Instance tint
    [cast-critical] Protect this skill
    [cast-parameters] Instance parameters
    [skill-cues] Shared timeline
    [skill-action] Selected cue
    [skill-bindings] Live data bindings
    [skill-parameter] Shared parameters
    [skill-class] Effect type
    [skill-graph] Shared effect graph
    [cast-local] Local simulation space
    [tile-material] Import .xrm2d / empty clears
    [actor-controller] Motion input track
    [cast-event] Event name
    [cast-layer] Collision layer · null for automatic
    [cast-options] Available events
    [skill-motion] Motion clip
    [skill-end] Exit · Auto, Return, Hold, Loop
    [skill-fade-in] Fade in (ms)
    [skill-fade-out] Fade out (ms)
    [skill-priority] Interruption priority
    [skill-mask] Branch root joint
    [stage-path] Camera track
    [stage-streaming] Additional views and prefetch
    [event-unused] Unused event fields
    [preview-scale] Preview pixels per unit
    [imports] Shared modules
    [instantiate] Emitter  /  path=name
    [preset] Apply preset
    [types] Parameter types
    [kernels] Expressions
    [tables] Matrices, textures and buffers
    [passes] Simulation stages
    [first-row] First particle slot
    [attribute-column] Attribute column
    [particle-surface] Material operations
    [layer-soft_depth] Soft depth fade
    [liquid-radius] Pulse radius  /  m
    [liquid-spray] Impulse strength
    [liquid-ior] Refraction index
    [liquid-tint] Water color
    [liquid-rough] Roughness
    [liquid-light] Transmission
    [liquid-level] Density threshold
    [liquid-cues] Timed impulses
    [liquid-flip] FLIP fraction
    [liquid-solve] Pressure iterations
    [liquid-body] Obstacles
    [liquid-fill] Initial fill
    [liquid-pool] Tank
    [liquid-gravity] Gravity
    [liquid-drag] Bed friction
    [motion-name] Clip name
    [motion-angle] Rotation  /  degrees
    [motion-offset] Joint offset  /  px
    [motion-scale] Scale
    [motion-ease] Ease  /  Linear, Smooth, Hold
    [motion-shape] Weight or blank to remove
    [motion-duration] Duration  /  ms
    [motion-loop] Loop
    [motion-clip] Select clip
    [radius] Brush radius  /  px
    [strength] Strength
    [name] Morph target
    [weight] Morph weight
    [joint-name] Joint
    [joint-rest] Rest offset
    [parent] Parent index or null
    [tip] Tip
    [pivot] Pivot or null
    [sockets] Socket map
    [outfit] Outfit
    [wardrobe] Named slots and outfits
    [atlas] Page edge  /  px
    [collision] Automatic alpha outline
    [brush] Tile ID
    [zoom] Zoom
    [center] View center
    [hp] Hit points
    [solid] Solid
    [occlude] Cast shadows
    [action] On break
    [sound] Break sound
    [path-at] Position
    [path-in] Incoming tangent
    [path-out] Outgoing tangent
    [path-period] Texture repeat distance
    [path-tolerance] Curve tolerance
    [path-solid] Solid boundary
    [path-shadow] Cast shadows
    [brush-radius] Field brush radius  /  px
    [brush-force] Acceleration
    [graph-channels] Named channels
    [graph-payloads] Typed payload fields
    [graph-links] Routes
    [graph-parameters] Parameter defaults
    [graph-attributes] Custom lanes
    [graph-frequency] Simulation rate  /  Hz
    [graph-seed] Seed
    [graph-event_capacity] Event capacity
    [graph-colliders] Collision shapes
    [node-kind] Operation definition
    [layer-rate] Particles per second
    [layer-burst] Initial burst
    [layer-lifetime] Lifetime  /  s
    [layer-capacity] Slot capacity
    [layer-name] Emitter name
    [layer-enabled] Enabled
    [layer-delay] Delay  /  ticks
    [layer-duration] Duration  /  ticks
    [layer-priority] Priority
    [layer-minimum_quality] Minimum quality
    [layer-near] Near distance
    [layer-far] Far distance
    [layer-position] Origin
    [layer-velocity] Velocity
    [layer-spread] Spread
    [layer-gravity] Gravity
    [layer-color] Color
    [layer-size] Diameter
    [layer-collision] Collision response
    [layer-outputs] Render outputs
    [link-count] Children per event
    [link-velocity] Inherit velocity
    [link-normal_speed] Speed along normal
    [link-tint] Inherit color
    [link-inherit] Inherited attributes
    [input-value] Input { $index }
    [input-binding] Input { $index } binding
    [key-time] Key { $index }  ·  time
    [key-value] Key { $index }  ·  value
    [key-incoming] Key { $index }  ·  in slope
    [key-outgoing] Key { $index }  ·  out slope
    [key-hold] Key { $index }  ·  hold
    [graph-medium-grid] Grid
    [graph-medium-jets] Jets
    [graph-medium-emitters] Emitters
    [graph-medium-iterations] Iterations
    [graph-medium-wind] Wind
    [graph-medium-buoyancy] Buoyancy
    [graph-medium-dissipation] Dissipation
    [graph-medium-cooling] Cooling
    [graph-medium-drag] Drag
    [graph-medium-ignition] Ignition
    [graph-medium-reaction] Reaction
    [graph-medium-heat_yield] Heat yield
    [graph-medium-soot_yield] Soot yield
    [graph-medium-speed_limit] Speed limit
    [graph-medium-confinement] Confinement
    [graph-medium-turbulence] Turbulence
    [graph-medium-wave_number] Wave number
    [graph-medium-optics] Optics
   *[other] { $label }
    }
fx-guide-rig = Select a joint and paint on the mesh. Toggle Motion to see the rest pose.
fx-guide-map = Choose Fracture and click a crate. Use Stamp or Undo to restore the terrain.
fx-guide-fx = Select a node to edit. Drag an output to connect it or click a connected input to detach it.
fx-guide-marks = Output #{ $pin } selected. Click an input to connect it.
fx-guide-events = Drag an output to an event socket. Set the signal and emission count in Properties.
fx-guide-node = Drag a node header to move it. Choose a tool and click Insert to add a node.
fx-guide-weight = Choose a joint, then paint weights or drag a morph. Undo reverses one stroke.
fx-guide-fill = Choose a tile, then stamp it in the viewport. Fracture triggers a burst and physical debris.
fx-rig-document = { $file }   /   Skin
fx-rig-scope = Skeleton   /   bind pose
fx-map-scope = Tiles   /   { $count }°
fx-rig-subject = Joint { $number }   ·   { $name }
fx-map-subject = Tile #{ $number }   ·   { $name }
fx-skin-kind = Skinned
fx-raster-kind = Raster

fx-motion-toggle = Pose keys
fx-motion-prep = Choose a joint, then drag to rotate it or edit its values. The gold ticks mark joint keys.
fx-motion-key = Add key
fx-motion-drop = Remove key
fx-motion-new = New clip
fx-motion-delete = Drop clip
fx-motion-scope = Motion   /   { $clip }
fx-motion-keys = Joint { $index }   /   { $count } keys

fx-onion = Onion skin
fx-motion-note = { $clip }   ·   Tick { $tick }   /   { $zoom }%

fx-copy-region = Copy brush
fx-stamp-guide = Drag across the map to create a brush. The first cell becomes its pivot. Click a palette card to reuse it.

fx-metric = { $kind ->
    [stage-markers] Frame { $a }   ·   { $b }   ·   { $c }
    [stage-count] { $a } actors   ·   { $b } skill instances
    [stage-rate] { $a } particles   ·   { $b } splashes
    [stage-deps] { $a } assets   ·   { $b } live bindings
    [reload-art] Reloaded textures { $a }   ·   Meshes { $b }
    [pool] Live { $a } / { $b }   ·   Emitters { $c }
    [traffic] Born { $a }   ·   Hits { $b }   ·   Events { $c }
    [fluid] { $a } × { $b } × { $c }   /   Smoke
    [memory] { $a } MiB   /   Trail points { $b }
    [drag] Drag to paint flow. Click to erase.
    [inject] Click to inject fuel and heat
    [trigger] Click to trigger a burst   ·   Live particles
    [timeline] Canvas and world share one clock
    [holes] Lost { $a }   ·   Rejected { $b }   ·   Invalid { $c }
    [joints] Joints { $a }   ·   Vertices { $b }
    [skin] Morphs { $a }   ·   Triangles { $b }
    [layers] Layers { $a }   ·   Images { $b }
    [bind] Choose Bind grid to paint weights
    [state-time] { $a }   ·   Local time { $b } ms   ·   Last cue { $c }
    [contour-points] Outline draft   ·   { $a } vertices   ·   Undo removes the last point
    [shadow-mode] { $a }   ·   Light mask { $b }   ·   Shadow mask { $c }
    [frame] Frame { $a }   /   { $b }
    [brush] Brush   ·   { $a } px   /   { $b }%   ·   { $c }
    [water-stats] { $a } pulses   ·   { $b } frames
    [water-click] Click the canvas to displace the surface
    [water-pick] Click the water or bed to add a pulse
    [water-volume] Volume   { $a } m³
    [water-load] Samples { $a }   ·   Substeps { $b }
    [water-speed] Wave speed { $a } m/s
    [water-div] Divergence { $a }
    [warnings] Import warnings { $a }
    [world] Tiles { $a }   /   Regions { $b }
    [stamp] { $a }   ·   Brush { $b }   /   { $c }×
    [stage-pieces] Shards { $a }   ·   Contacts { $b }   ·   Entries { $c }
    [pieces] Shards { $a }   ·   Contacts { $b }
    [lamps] Lamps { $a }   ·   Edges { $b }
    [sheet] Baked view   ·   Select Sheet to simulate again
    [atlas] Frames { $a }   /   Pages { $b }
    [tick] Source tick { $a }
    [fracture] Cut surfaces   ·   Rigid bodies   ·   Impact events
    [save] Saved { $a }
    [export] Exported { $a }
    [cache] Recorded { $a }
    [breakpoint] Breakpoint at tick { $a }
    [play] Playing { $a }
    [direct] Direct lighting
    [diffuse] Live diffuse lighting and ambient occlusion
    [dynamic] Dynamic lights only
    [baked] Baked six diffuse bounces and occlusion from this pose
    [reload] Edits kept { $a }   ·   Resized { $b }   ·   Removed { $c }
   *[other] { $a }
    }

fx-place-lamp = Place light
fx-place-note = Click to place a lamp. Drag its center to move it. Edit its shape and shadow settings on the right.
fx-unbake = Clear bake

fx-lamp-collection = World lights
fx-lamp-subject = { $shape ->
    [point] Point light { $number }
    [spot] Spot light { $number }
    [freeform] Polygon light { $number }
    [sprite] Projected light { $number }
    [sun] Sun { $number }
   *[other] Ambient light
    }

fx-refresh-art = Reload art

fx-search = Find a node
fx-multi = Multi
fx-related = Select set
fx-duplicate = Duplicate
fx-library = Library
fx-attach-module = Link asset
fx-export-module = Save module

fx-table = Particle table
fx-single = Single slot
fx-pin-frame = Compare with this frame

water-title = Water
water-start = Rewind
water-solvers = SOLVERS

water-order = Each substep follows this order. Scrub the timeline to replay a pulse.
water-workspace = Click to disturb the surface. Adjust the solver and material before exporting the scene.
water-step = { $code ->
    [particles] Particles
    [grid] MAC grid
    [pressure] Pressure
    [surface] Surface
    [bed] Terrain
    [flux] Flux
    [gravity] Gravity and drag
    [wave] Wave surface
   *[other] { $code }
}

fx-trigger-event = Trigger

fx-eight-directions = 8 directions
fx-blend-samples = Blend samples
fx-blend-guide = { $clip }  ·  Drag a point to position it, or drag the background to preview motion.

stage-title = Stage
stage-place = Add asset
stage-filter-files = Stage assets (*.xratlas *.xrworld *.xrwater *.xrvfx *.xrskill *.png)
stage-drop = Drop maps, atlases, effects or skills here
stage-guide = Drag an actor to move it. Select a skill and click its target. Drag a cue to retime every instance.
stage-open-take = Open take
stage-cache = Record take
stage-unfreeze = Live
stage-freeze = Bake
stage-sequence = Skill timeline
stage-actions = Actors & effects
stage-save = Export stage
stage-duplicate = Duplicate
stage-use = Add event
stage-desktop = Desktop
stage-compute = Mobile GPU
stage-cpu = Mobile CPU
stage-help = Drop external assets into the view. Changes stay local until saved.
stage-summary = Two views share one simulation

stage-apply = Bind
stage-reset-value = Default
stage-port = Input · { $name }
stage-prompt = Source · { $name }
stage-take-hint = Recorded water and contacts • Return to live mode to change gameplay input.
stage-binding-source = { $name ->
    [Time] Stage time
    [Velocity] Socket velocity
    [RelativeVelocity] Relative velocity
    [ContactPoint] Contact point
    [SurfaceId] Surface ID
    [Normal] Surface normal
    [Socket] Joint or socket
    [Target] Impact target
    [Material] Surface ID
    [SplinePoint] Spline position
    [SplineDirection] Spline tangent
    [WaterDepth] Water depth
    [WaterLevel] Surface height
   *[other] Constant
    }

stage-owner-heading = Choose a preview for this shared skill
stage-owner-description = Choose a scene and instance. Use Make unique before changing just one actor.
stage-owner-pick = Open
stage-event-add = Add · { $name }
