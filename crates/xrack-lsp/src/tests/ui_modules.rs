use super::*;

#[test]
fn canvas_drawing_and_region_methods_complete_from_the_standard_module() {
    let root = workspace_fixture("canvas-drawing-completion");
    std::fs::write(
        root.join("canvas.xr"),
        include_str!("../../../xrack/ui/canvas.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let source = r#"import { Canvas, Canvas2D, CanvasBlend, CanvasHatch, CanvasFontStyle, CanvasShape, CanvasRenderStrategy as RenderMode } from "canvas.xr";
        component App inherits Window {
            drawing := Canvas {}
            callback exercise();
            exercise => { COMMAND; }
        }"#;
    let complete = |marker: &str| {
        let (before, after) = marker.split_once('|').unwrap();
        let line = before.bytes().filter(|&byte| byte == b'\n').count();
        let character = before.rsplit('\n').next().unwrap().encode_utf16().count();
        completion::complete(
            &format!("{before}{after}"),
            line,
            character,
            Some(&workspace),
        )
    };
    let path_space = complete(
        &source
            .replace(
                "Canvas, Canvas2D",
                "Canvas, CanvasCommand as DrawCommand, Canvas2D",
            )
            .replace(
                "drawing := Canvas {}",
                "drawing := Canvas { commands: [DrawCommand { path-in-canvas-s| }]; }",
            ),
    );
    assert!(
        path_space
            .iter()
            .any(|item| item["label"] == "path-in-canvas-space" && item["detail"] == "bool"),
        "{path_space:?}"
    );
    let pixels = complete(&source.replace("COMMAND", "drawing.get-image-d|"));
    assert!(
        pixels.iter().any(|item| item["label"] == "get-image-data"
            && item["detail"]
                .as_str()
                .is_some_and(|text| text.contains("width: float"))),
        "{pixels:?}"
    );
    let antialiasing =
        complete(&source.replace("drawing := Canvas {}", "drawing := Canvas { antial| }"));
    assert!(
        antialiasing
            .iter()
            .any(|item| item["label"] == "antialiasing"),
        "{antialiasing:?}"
    );
    let smooth = complete(&source.replace("drawing := Canvas {}", "drawing := Canvas { smoo| }"));
    assert!(
        smooth.iter().any(|item| item["label"] == "smooth"
            && item["detail"]
                .as_str()
                .is_some_and(|text| text.contains("bool"))),
        "{smooth:?}"
    );
    let viewport =
        complete(&source.replace("drawing := Canvas {}", "drawing := Canvas { view-| }"));
    for axis in ["view-width", "view-height"] {
        assert!(
            viewport.iter().any(|item| item["label"] == axis
                && item["detail"]
                    .as_str()
                    .is_some_and(|text| text.contains("length"))),
            "{viewport:?}"
        );
    }
    let lazy_context = complete(&source.replace(
        "drawing := Canvas {}",
        "drawing := Canvas { auto-activate-con| }",
    ));
    assert!(
        lazy_context
            .iter()
            .any(|item| item["label"] == "auto-activate-context"
                && item["detail"]
                    .as_str()
                    .is_some_and(|text| text.contains("bool"))),
        "{lazy_context:?}"
    );
    let active_context = complete(&source.replace("COMMAND", "drawing.context-act|"));
    assert!(
        active_context
            .iter()
            .any(|item| item["label"] == "context-active"),
        "{active_context:?}"
    );
    let availability =
        complete(&source.replace("drawing := Canvas {}", "drawing := Canvas { avail| }"));
    assert!(
        availability
            .iter()
            .any(|item| item["label"] == "available-changed"),
        "{availability:?}",
    );
    let strategy = complete(&source.replace(
        "drawing := Canvas {}",
        "drawing := Canvas { effective-render-strategy-ch| }",
    ));
    assert!(
        strategy
            .iter()
            .any(|item| item["label"] == "effective-render-strategy-changed"),
        "{strategy:?}"
    );
    let imports = complete(&source.replacen(
        "CanvasRenderStrategy as RenderMode",
        "CanvasRenderStrat|",
        1,
    ));
    assert!(
        imports
            .iter()
            .any(|item| item["label"] == "CanvasRenderStrategy"),
        "{imports:?}"
    );
    for (input, expected) in [
        ("drawing.avai|", "available"),
        ("drawing.resource-direct|", "resource-directory"),
        ("drawing.request-paint-r|", "request-paint-region"),
        ("drawing.clip-p|", "clip-path"),
        ("drawing.clip-local-r|", "clip-local-rect"),
        ("drawing.replace-image-r|", "replace-image-region"),
        ("drawing.compac|", "compact"),
        ("drawing.request-animation-fr|", "request-animation-frame"),
        (
            "drawing.animation-timestamp-m|",
            "animation-timestamp-millis",
        ),
        ("CanvasFrames.timestamp-m|", "timestamp-millis"),
        ("CanvasFrames.next-ha|", "next-handle"),
        ("CanvasFrames.delivery-cut|", "delivery-cutoff"),
        ("CanvasFrames.source-item-s|", "source-item-size"),
        ("Canvas2D.with-bl|", "with-blend"),
        ("Canvas2D.with-stroke-p|", "with-stroke-paint"),
        ("Canvas2D.tangent-arc-t|", "tangent-arc-to"),
        ("Canvas2D.append-ar|", "append-arc"),
        ("Canvas2D.rounded-rect-pa|", "rounded-rect-path"),
        ("Canvas2D.image-dat|", "image-data"),
        ("Canvas2D.dashed-len|", "dashed-lengths"),
        ("Canvas2D.pixel-pattern-p|", "pixel-pattern-paint"),
        ("Canvas2D.hatch-p|", "hatch-paint"),
        ("CanvasHatch::Cro|", "Cross"),
        ("Canvas2D.tex|", "texture"),
        ("drawing.request-text-pa|", "request-text-path"),
        ("drawing.put-image-d|", "put-image-data"),
        ("Canvas2D.replace-image-d|", "replace-image-data"),
        ("CanvasPixels.put-image-r|", "put-image-region"),
        ("Canvas2D.is-point-in-p|", "is-point-in-path"),
        ("Canvas2D.text-sty|", "text-style"),
        ("Canvas2D.with-conic-f|", "with-conic-fill"),
        ("Canvas2D.with-patt|", "with-pattern"),
        ("drawing.request-image-d|", "request-image-data"),
        ("drawing.get-image-d|", "get-image-data"),
        ("drawing.get-content-im|", "get-content-image-data"),
        ("CanvasPixels.read-v|", "read-viewport"),
        ("drawing.create-image-d|", "create-image-data"),
        ("drawing.create-image-data-l|", "create-image-data-like"),
        (
            "drawing.create-image-data-from-im|",
            "create-image-data-from-image",
        ),
        (
            "drawing.create-image-data-from-u|",
            "create-image-data-from-url",
        ),
        ("drawing.image-from-u|", "image-from-url"),
        ("TextureData2D.trans|", "transparent"),
        ("CanvasPixels.from-im|", "from-image"),
        ("CanvasPixels.image-u|", "image-url"),
        ("Canvas2D.create-linear-g|", "create-linear-gradient"),
        ("Canvas2D.create-radial-g|", "create-radial-gradient"),
        ("Canvas2D.create-conic-g|", "create-conic-gradient"),
        ("Canvas2D.add-color-s|", "add-color-stop"),
        ("CanvasGradient.with-st|", "with-stop"),
        ("Transform2D.mat|", "matrix"),
        ("drawing.she|", "shear"),
        ("drawing.snapshot-im|", "snapshot-image"),
        ("drawing.to-data-u|", "to-data-url"),
        ("drawing.context-render-str|", "context-render-strategy"),
        ("drawing.effective-render-str|", "effective-render-strategy"),
        ("drawing.save-to-fi|", "save-to-file"),
        ("drawing.save-to-file-si|", "save-to-file-sized"),
        ("CanvasPixels.data-u|", "data-url"),
        ("CanvasPixels.re|", "read"),
        ("drawing.save-pn|", "save-png"),
        ("drawing.load-image-si|", "load-image-sized"),
        ("drawing.is-image-loa|", "is-image-loaded"),
        ("drawing.unload-im|", "unload-image"),
        ("drawing.save-im|", "save-image"),
        ("drawing.export-im|", "export-image"),
        ("drawing.save-image-scal|", "save-image-scaled"),
        ("drawing.save-image-siz|", "save-image-sized"),
        ("drawing.export-image-scal|", "export-image-scaled"),
        ("drawing.export-image-siz|", "export-image-sized"),
        ("drawing.snapshot-sourc|", "snapshot-source"),
        ("drawing.snapshot-source.layout-a|", "layout-axes"),
        (
            "drawing.snapshot-source.layout-axes.viewport-w|",
            "viewport-width",
        ),
        ("CanvasBlend::Cl|", "Clear"),
        ("CanvasBlend::Destinatio|", "Destination"),
        ("CanvasShape::StrokeTe|", "StrokeText"),
        ("Canvas2D.stroke-pa|", "stroke-path"),
        ("drawing.begin-pa|", "begin-path"),
        ("drawing.arc-t|", "arc-to"),
        ("drawing.current-pa|", "current-path"),
        ("drawing.clip-current-pa|", "clip-current-path"),
        ("drawing.set-fill-sty|", "set-fill-style"),
        ("drawing.set-line-dash-off|", "set-line-dash-offset"),
        ("drawing.get-line-da|", "get-line-dash"),
        ("drawing.stroke-te|", "stroke-text"),
        ("drawing.text-w|", "text-width"),
        ("drawing.te|", "text"),
        ("CanvasText.out|", "outline"),
        ("CanvasText.wi|", "width"),
        ("drawing.set-small-ca|", "set-small-caps"),
        ("Canvas2D.small-ca|", "small-caps"),
        ("drawing.set-font-sty|", "set-font-style"),
        ("Canvas2D.with-font-sty|", "with-font-style"),
        ("CanvasFontStyle::Obl|", "Oblique"),
        ("drawing.drawing-sty|", "drawing-style"),
        ("Canvas2D.brush-pa|", "brush-paint"),
        ("Canvas2D.dash-fa|", "dash-factor"),
        ("drawing.draw-with-str|", "draw-with-stroke"),
        ("drawing.tile-w|", "tile-width"),
        ("drawing.tile-h|", "tile-height"),
        ("drawing.draw-im|", "draw-image"),
        ("drawing.set-image-sam|", "set-image-sampling"),
        ("Canvas2D.image-a|", "image-at"),
        ("Canvas2D.image-data-a|", "image-data-at"),
        (
            "drawing.is-point-in-current-pa|",
            "is-point-in-current-path",
        ),
        ("PathGeometry.last-po|", "last-point"),
        ("Transform2D.inverse-or-iden|", "inverse-or-identity"),
        ("Transform2D.is-non|", "is-nonsingular"),
        ("Transform2D.unmap-d|", "unmap-direction"),
        ("RenderMode::Coo|", "Cooperative"),
        ("TextureData2D.pix|", "pixel"),
        ("TextureData2D.rgba-by|", "rgba-bytes"),
    ] {
        let items = complete(&source.replace("COMMAND", input));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{expected} at {input}: {items:?}"
        );
    }
    let options = complete(&source.replace("COMMAND", "CanvasText.wid|"));
    assert!(
        options.iter().any(|item| item["label"] == "width"
            && item["detail"]
                .as_str()
                .is_some_and(|text| text.contains("small-caps?: bool"))),
        "{options:?}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn remote_image_completes_import_inputs_callbacks_and_status() {
    let root = workspace_fixture("remote-image-completion");
    std::fs::write(
        root.join("remote_image.xr"),
        include_str!("../../../xrack/ui/remote_image.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, candidate) in [
        (r#"import { Rem| } from "remote_image.xr";"#, "RemoteImage"),
        (
            r#"import { RemoteImage } from "remote_image.xr"; component App inherits Window { RemoteImage { source-u| } }"#,
            "source-url",
        ),
        (
            r#"import { RemoteImage } from "remote_image.xr"; component App inherits Window { RemoteImage { fai| } }"#,
            "failed",
        ),
        (
            r#"import { RemoteImage, ImageLoadStatus } from "remote_image.xr"; component App inherits Window { picture := RemoteImage {} property <bool> ready <- picture.status == ImageLoadStatus::Re|; }"#,
            "Ready",
        ),
    ] {
        let (before, after) = source.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{before}{after}"),
            0,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == candidate),
            "{source}: {items:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn pdf_view_module_completes_properties_callbacks_and_methods() {
    let root = workspace_fixture("pdf-view-module-completion");
    std::fs::write(
        root.join("pdf.xr"),
        include_str!("../../../xrack/ui/pdf.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            "import { Pdf| } from \"pdf.xr\"; component App inherits Window {}",
            "PdfView",
        ),
        (
            "import { PdfView } from \"pdf.xr\"; component App inherits Window { viewer := PdfView { page-c| } }",
            "page-count",
        ),
        (
            "import { PdfView } from \"pdf.xr\"; component App inherits Window { viewer := PdfView { page-r| } }",
            "page-requested",
        ),
        (
            "import { PdfView } from \"pdf.xr\"; component App inherits Window { viewer := PdfView {} go := Button { clicked => { viewer.next-pa| } } }",
            "next-page",
        ),
        (
            "import { PdfMulti| } from \"pdf.xr\"; component App inherits Window {}",
            "PdfMultiPageView",
        ),
        (
            "import { PdfMultiPageView } from \"pdf.xr\"; component App inherits Window { viewer := PdfMultiPageView { viewport-c| } }",
            "viewport-changed",
        ),
        (
            r#"import { PdfMultiPageView } from "pdf.xr"; component App inherits Window { viewer := PdfMultiPageView { page-po| } }"#,
            "page-pointer",
        ),
        (
            r#"import { PdfMultiPageView } from "pdf.xr"; component App inherits Window { viewer := PdfMultiPageView {} go := Button { clicked => { viewer.set-til| } } }"#,
            "set-tile",
        ),
        (
            r#"import { PdfMultiPageView } from "pdf.xr"; component App inherits Window { viewer := PdfMultiPageView {} go := Button { clicked => { viewer.remove-til| } } }"#,
            "remove-tile",
        ),
        (
            r#"import { PdfMultiPageView } from "pdf.xr"; component App inherits Window { viewer := PdfMultiPageView {} go := Button { clicked => { viewer.set-selection-bo| } } }"#,
            "set-selection-box",
        ),
        (
            r#"import { PdfMultiPageView } from "pdf.xr"; component App inherits Window { viewer := PdfMultiPageView {} go := Button { clicked => { viewer.remove-selection-bo| } } }"#,
            "remove-selection-box",
        ),
        (
            r#"import { PdfMultiPageView } from "pdf.xr"; component App inherits Window { viewer := PdfMultiPageView {} go := Button { clicked => { viewer.clear-sele| } } }"#,
            "clear-selection",
        ),
    ] {
        let (before, after) = source.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{before}{after}"),
            0,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn charts3d_module_completes_imports_properties_and_methods() {
    let root = workspace_fixture("charts3d-module-completion");
    for (file, source) in [
        ("charts3d.xr", include_str!("../../../xrack/ui/charts3d.xr")),
        ("camera3d.xr", include_str!("../../../xrack/ui/camera3d.xr")),
    ] {
        std::fs::write(root.join(file), source).unwrap();
    }
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            "import { Surf| } from \"charts3d.xr\"; component App inherits Window {}",
            "Surface3D",
        ),
        (
            "import { Bars3D } from \"charts3d.xr\"; component App inherits Window { Bars3D { seri| } }",
            "series",
        ),
        (
            "import { Scatter3D } from \"charts3d.xr\"; component App inherits Window { chart := Scatter3D {} go := Button { clicked => { chart.reset-ca| } } }",
            "reset-camera",
        ),
        (
            "component App inherits Window { property <[int]> indices <- Scene3D.grid-ind|",
            "grid-indices",
        ),
    ] {
        let (before, after) = source.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{before}{after}"),
            0,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn split_screen_completes_imported_slots_and_adaptive_controls() {
    let root = workspace_fixture("split-screen");
    std::fs::write(
        root.join("split_screen.xr"),
        include_str!("../../../xrack/ui/split_screen.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameSplitSc| } from "split_screen.xr"; component App inherits Window {}"#,
            "GameSplitScreen",
        ),
        (
            r#"import { GameSplitScreen as Views } from "split_screen.xr"; component App inherits Window { Views { slot sec| {} } }"#,
            "secondary",
        ),
        (
            r#"import { GameSplitScreen as Views } from "split_screen.xr"; component App inherits Window { Views { split-dis| } }"#,
            "split-distance",
        ),
        (
            r#"import { SplitScreenAxis as Axis } from "split_screen.xr"; component App inherits Window { property <Axis> arrangement: Axis::Sta|; }"#,
            "Stacked",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameSplitScreen } from "split_screen.xr"; component App inherits Window { views := GameSplitScreen {} Button { clicked => { views.advance("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "advance(seconds: float) -> bool"
    );

    let module_uri = workspace_file_uri(&root.join("derived.xr"));
    let derived = r#"import { GameSplitScreen as Base } from "split_screen.xr";
export component Derived inherits Base { @slot(overlay); }"#;
    let workspace =
        completion::Workspace::new(&uri, [(module_uri.as_str(), derived)].into_iter()).unwrap();
    let source = r#"import { Derived as Views } from "derived.xr"; component App inherits Window { Views { slot | {} } }"#;
    let items = complete_in(source, Some(&workspace));
    for slot in ["primary", "secondary", "overlay"] {
        assert!(
            items.iter().any(|item| item["label"] == slot),
            "{slot}: {items:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn completes_named_slots_and_typed_function_parameters() {
    let source = r#"struct Item { title: string }
component Card inherits VerticalLayout {
    @slot(toolbar);
    pure function caption(item: Item) -> string { item.title }
}
component Demo inherits Window { Card { slot toolbar {} } }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let slots = complete_at(&source.replace("slot toolbar {}", "slot to|"));
    assert!(
        slots.iter().any(|item| item["label"] == "toolbar"),
        "{slots:?}"
    );
    let fields = complete_at(&source.replace("item.title", "item.ti|"));
    assert!(
        fields.iter().any(|item| item["label"] == "title"),
        "{fields:?}"
    );
}

#[test]
fn adaptive_list_detail_completes_imported_slots_and_navigation() {
    let dir = workspace_fixture("adaptive-list-detail");
    std::fs::write(
        dir.join("adaptive_list_detail.xr"),
        include_str!("../../../xrack/ui/adaptive_list_detail.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&dir.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let header = "import { AdaptiveListDetail as Panes } from \"adaptive_list_detail.xr\";";
    for (body, label) in [
        (
            "component App inherits Window { Panes { slot de| {} } }",
            "detail",
        ),
        (
            "component App inherits Window { Panes { slot place| {} } }",
            "placeholder",
        ),
        (
            "component App inherits Window { Panes { viewp| } }",
            "viewport-width",
        ),
        (
            "component App inherits Window { panes := Panes {} Button { clicked => { panes.show-d| } } }",
            "show-detail",
        ),
    ] {
        let items = complete_in(&format!("{header} {body}"), Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn selection_model_completes_public_members_in_an_unsaved_consumer() {
    let dir = workspace_fixture("shared-selection");
    std::fs::write(
        dir.join("selection_model.xr"),
        include_str!("../../../xrack/ui/selection_model.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&dir.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let header = "import { SelectionModel } from \"selection_model.xr\";";
    for (body, label) in [
        (
            "component App inherits Window { shared := SelectionModel {} out property <[int]> keys <- shared.sel|; }",
            "selected-keys",
        ),
        (
            "component App inherits Window { shared := SelectionModel {} clear := Button { clicked => { shared.tog| } } }",
            "toggle",
        ),
    ] {
        let items = complete_in(&format!("{header} {body}"), Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
