//! Intrinsic graphics.
use super::*;

builtin_item!(
    ANIMATED_IMAGE => AnimatedImage,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "colorize": Brush => Binding,
        "current-frame": Int => ReadOnly,
        "frame-count": Int => ReadOnly,
        "horizontal-alignment": ImageHorizontalAlignment => Binding,
        "horizontal-tile-mode": ImageTileMode => Binding,
        "image-fit": ImageFit => Binding,
        "image-rendering": ImageRendering => Binding,
        "loops": Int => Binding,
        "paused": Bool => Binding,
        "playing": Bool => Binding,
        "source": Image => Binding,
        "source-clip-height": Int => Binding,
        "source-clip-width": Int => Binding,
        "source-clip-x": Int => Binding,
        "source-clip-y": Int => Binding,
        "speed": Float => Binding,
        "texture-input": String => Binding,
        "vertical-alignment": ImageVerticalAlignment => Binding,
        "vertical-tile-mode": ImageTileMode => Binding,
    }
    events {
        "finished"(),
    }
);

builtin_item!(
    AREA_2D => Scene,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM],
    [],
    properties {
        "area-shape": String => Binding,
        "area-sweep-epoch": Int => Binding,
        "area-tag": String => Binding,
        "collision-layer": Int => Binding,
        "collision-mask": Int => Binding,
        "enabled": Bool => Binding,
        "monitorable": Bool => Binding,
        "monitoring": Bool => Binding,
        "overlap-count": Int => ReadOnly,
        "overlap-handles": IntList => ReadOnly,
        "overlap-tags": StringList => ReadOnly,
    }
    events {
        "area-crossed"("other": String, "handle": Int, "fraction": Float) via Area with OptionalLast,
        "area-entered"("other": String, "handle": Int) via Area,
        "area-exited"("other": String, "handle": Int) via Area,
    }
);

builtin_item!(
    CAMERA_2D => Scene,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [Camera2D],
    properties {
        "background": Brush => Binding,
        "center": Point2D => Binding,
        "limit-max": Point2D => Binding,
        "limit-min": Point2D => Binding,
        "rotation": Float => Binding,
        "screen-center": Point2D => ReadOnly,
        "zoom": Float => Binding,
    }
    events {}
);

builtin_item!(
    CUSTOM_ITEM => CustomItem,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "accepted-buttons": PointerButtons => Binding,
        "data": String => Binding,
        "focusable": Bool => Binding default Bool(true),
        "implementation": String => Binding,
        "multi-touch": Bool => Binding,
        "press-and-hold-interval": Int => Binding,
        "revision": Int => Binding,
    }
    events {
        "capture-key-pressed"(KeyEvent) -> EventResult,
        "capture-key-released"(KeyEvent) -> EventResult,
        "clicked"() via Pointer,
        "double-clicked"(),
        "focus-changed-event"(FocusReason),
        "focus-gained"(FocusReason),
        "focus-lost"(FocusReason),
        "focus-within-changed"(Bool, FocusReason),
        "key-pressed"(KeyEvent) -> EventResult,
        "key-released"(KeyEvent) -> EventResult,
        "moved"(),
        "pointer-event"(PointerEvent),
        "press-and-hold"(),
        "scroll-event"(WheelEvent) -> EventResult,
    }
);

builtin_item!(
    CUSTOM_RENDER => CustomDrawing,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "data": String => Binding,
        "fragment-shader": String => Binding,
        "renderer": String => Binding,
        "revision": Int => Binding,
        "shader-uniforms": Record("EffectUniforms") => Binding via Uniforms,
        "texture-input": String => Binding,
        "texture-inputs": StringList => Binding,
    }
    events {}
);

builtin_item!(
    DRAG_AREA => DragDrop,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "allow-copy": Bool => Binding,
        "allow-link": Bool => Binding,
        "allow-move": Bool => Binding,
        "data": String => Binding,
        "drag-key": String => Binding,
        "enabled": Bool => Binding,
        "touch-drag-delay": Int => Binding,
    }
    events {
        "drag-finished"(DragAction),
        "drag-started"(),
    }
);

builtin_item!(
    DROP_AREA => DragDrop,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "accept-files": Bool => Binding,
        "drop-action": DragAction => Binding,
        "enabled": Bool => Binding,
        "file-extensions": StringList => Binding,
        "keys": StringList => Binding,
    }
    events {
        "dropped"(String, DragAction),
        "entered"(String, DragAction),
        "exited"(),
        "files-dropped"(StringList),
        "files-entered"(StringList),
        "files-failed"(String),
        "position-changed"(Length, Length),
    }
);

builtin_item!(
    FRAME_ANIMATION => Clock,
    [],
    [Clock],
    properties {
        "canvas-offscreen": Bool => Internal,
        "running": Bool => TwoWay,
    }
    events {
        "triggered"("frame-time": Float, "elapsed-time": Float, "current-frame": Int),
    }
);

builtin_item!(
    GAME_CLOCK => Clock,
    [],
    [Clock],
    properties {
        "initial-tick": Int => Binding,
        "max-steps-per-frame": Int => Binding,
        "running": Bool => TwoWay,
        "steps-per-second": Int => Binding,
        "tick": Int => ReadOnly,
        "time-scale": Float => Binding,
    }
    events {
        "step"("delta": Float, "elapsed": Float, "tick": Int),
    }
);

builtin_item!(
    HOVER_HANDLER => Gesture,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "blocking": Bool => Binding,
        "cursor-shape": CursorShape => Binding,
        "enabled": Bool => Binding,
        "hover-x": Length => ReadOnly,
        "hover-y": Length => ReadOnly,
        "hovered": Bool => ReadOnly,
    }
    events {
        "entered"(),
        "exited"(),
        "moved"(),
    }
);

builtin_item!(
    IMAGE => Display,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "colorize": Brush => Binding,
        "horizontal-alignment": ImageHorizontalAlignment => Binding,
        "horizontal-tile-mode": ImageTileMode => Binding,
        "image-fit": ImageFit => Binding,
        "image-rendering": ImageRendering => Binding,
        "source": Image => Binding affects FixedImage,
        "source-clip-height": Int => Binding,
        "source-clip-width": Int => Binding,
        "source-clip-x": Int => Binding,
        "source-clip-y": Int => Binding,
        "texture-input": String => Binding affects Paint,
        "vertical-alignment": ImageVerticalAlignment => Binding,
        "vertical-tile-mode": ImageTileMode => Binding,
    }
    events {}
);

builtin_item!(
    MEDIA_PLAYER => Media,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [Media],
    properties {
        "at-live-edge": Bool => ReadOnly,
        "audio-error": String => ReadOnly,
        "audio-track": Int => Binding,
        "audio-tracks": Int => ReadOnly,
        "autoplay": Bool => Binding,
        "bitrate": Int => ReadOnly,
        "buffer-progress": Float => ReadOnly,
        "duration": Float => ReadOnly,
        "ended": Bool => ReadOnly,
        "error": String => ReadOnly,
        "has-audio": Bool => ReadOnly,
        "has-video": Bool => ReadOnly,
        "image-fit": ImageFit => Binding,
        "live": Bool => ReadOnly,
        "loops": Int => Binding,
        "media-title": String => ReadOnly,
        "muted": Bool => Binding,
        "network-bandwidth": Int => Binding,
        "playback-rate": Float => Binding,
        "playing": Bool => ReadOnly,
        "position": Float => ReadOnly,
        "ready": Bool => ReadOnly,
        "seek-end": Float => ReadOnly,
        "seek-start": Float => ReadOnly,
        "seekable": Bool => ReadOnly,
        "source": String => Binding,
        "status": String => ReadOnly,
        "subtitle": String => ReadOnly,
        "subtitle-error": String => ReadOnly,
        "subtitle-file": String => Binding,
        "subtitle-track": Int => Binding,
        "subtitle-tracks": Int => ReadOnly,
        "volume": Float => Binding,
    }
    events {}
);

builtin_item!(
    PATH => Display,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "commands": String => Binding,
        "fill": Brush => Binding,
        "fill-even-odd": Bool => Binding,
        "fit": ImageFit => Binding,
        "stroke": Brush => Binding,
        "stroke-dash-offset": Length => Binding,
        "stroke-dashes": IntList => Binding,
        "stroke-line-cap": String => Binding,
        "stroke-line-join": String => Binding,
        "stroke-miter-limit": Float => Binding,
        "stroke-width": Length => Binding,
        "viewbox-height": Float => Binding,
        "viewbox-width": Float => Binding,
        "viewbox-x": Float => Binding,
        "viewbox-y": Float => Binding,
    }
    events {}
);

builtin_item!(
    RECTANGLE => Display,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {}
    events {
        "canvas-frame-result"(Int, TextureData2D, String, Length, String, Image) via Internal,
    }
);

builtin_item!(
    SCALE_ROTATE_GESTURE_HANDLER => Gesture,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "active": Bool => Output,
        "center-x": Length => Output,
        "center-y": Length => Output,
        "enabled": Bool => Binding,
        "rotation": Float => Output,
        "scale": Float => Output,
    }
    events {
        "cancelled"(),
        "ended"(),
        "started"(),
        "updated"(),
    }
);

builtin_item!(
    SOUND_EFFECT => Media,
    [],
    [Sound],
    properties {
        "directivity": Float => Binding,
        "directivity-order": Float => Binding,
        "distance-cutoff": Float => Binding,
        "distance-cutoff-2d": Length => Binding,
        "distance-model": String => Binding,
        "emitter-forward": Vector3D => Binding,
        "emitter-forward-2d": Vector2D => Binding,
        "error": String => ReadOnly,
        "listener-position": Point3D => Binding,
        "listener-position-2d": Point2D => Binding,
        "listener-right": Vector3D => Binding,
        "listener-right-2d": Vector2D => Binding,
        "loops": Int => Binding,
        "loops-remaining": Int => ReadOnly,
        "low-pass-cutoff": Float => Binding,
        "manual-attenuation": Float => Binding,
        "muted": Bool => Binding,
        "occlusion-attenuation": Float => Binding,
        "playing": Bool => ReadOnly,
        "position": Point3D => Binding,
        "position-2d": Point2D => Binding,
        "ready": Bool => ReadOnly,
        "reference-distance": Float => Binding,
        "reference-distance-2d": Length => Binding,
        "source": String => Binding,
        "spatial": Bool => Binding,
        "spatial-mode": String => Binding,
        "status": String => ReadOnly,
        "volume": Float => Binding,
    }
    events {}
);

builtin_item!(
    SPRITE_2D => Display,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "colorize": Brush => Binding,
        "flip-x": Bool => Binding,
        "flip-y": Bool => Binding,
        "frame-columns": Int => Binding,
        "frame-index": Int => Binding,
        "frame-rows": Int => Binding,
        "frame-spacing-x": Int => Binding,
        "frame-spacing-y": Int => Binding,
        "horizontal-alignment": ImageHorizontalAlignment => Binding,
        "image-fit": ImageFit => Binding,
        "image-rendering": ImageRendering => Binding,
        "source": Image => Binding,
        "source-clip-height": Int => Binding,
        "source-clip-width": Int => Binding,
        "source-clip-x": Int => Binding,
        "source-clip-y": Int => Binding,
        "vertical-alignment": ImageVerticalAlignment => Binding,
    }
    events {}
);

builtin_item!(
    TILE_MAP_2D => Display,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "frame-columns": Int => Binding,
        "frame-rows": Int => Binding,
        "frame-spacing-x": Int => Binding,
        "frame-spacing-y": Int => Binding,
        "map-columns": Int => Binding,
        "source": Image => Binding,
        "source-clip-height": Int => Binding,
        "source-clip-width": Int => Binding,
        "source-clip-x": Int => Binding,
        "source-clip-y": Int => Binding,
        "tile-height": Length => Binding,
        "tile-transforms": IntList => Binding via TileStream,
        "tile-width": Length => Binding,
        "tiles": IntList => Binding via TileStream,
    }
    events {}
);

builtin_item!(
    TIMER => Clock,
    [],
    [Clock],
    properties {
        "interval": Int => Binding,
        "repeat": Bool => Binding,
        "running": Bool => TwoWay,
        "triggered-on-start": Bool => Binding,
    }
    events {
        "triggered"(),
    }
);

builtin_item!(
    TOUCH_AREA => Pointer,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "accepted-buttons": PointerButtons => Binding,
        "active-touch-count": Int => ReadOnly,
        "contains-press": Bool => ReadOnly,
        "cursor-shape": CursorShape => Binding,
        "enabled": Bool => Binding,
        "has-hover": Bool => ReadOnly,
        "mouse-x": Length => ReadOnly,
        "mouse-y": Length => ReadOnly,
        "multi-touch": Bool => Binding,
        "press-and-hold-interval": Int => Binding,
        "pressed": Bool => ReadOnly,
        "pressed-x": Length => ReadOnly,
        "pressed-y": Length => ReadOnly,
        "touch-points": TouchPoints => ReadOnly,
    }
    events {
        "clicked"() via Pointer,
        "double-clicked"(),
        "hit-test"(Point2D) -> Bool,
        "moved"(),
        "pointer-event"(PointerEvent),
        "press-and-hold"(),
        "scroll-event"(WheelEvent) -> EventResult,
    }
);

builtin_item!(
    WHEEL_HANDLER => WheelHandler,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "enabled": Bool => Binding,
        "orientation": Orientation => Binding,
    }
    events {
        "wheel"(WheelEvent) -> EventResult,
    }
);
