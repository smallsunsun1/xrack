use super::*;

#[test]
fn swipe_view_verifies_static_pages_and_its_index_link() {
    let source = r#"
        component App inherits Window {
            in-out property <int> page: 0;
            views := SwipeView {
                current-index <-> root.page;
                orientation <- vertical;
                interactive <- true;
                changed(index) => {}
                SwipePage { Text { text <- "first"; } }
                SwipePage { visible <- false; Text { text <- "second"; } }
            }
        }
    "#;
    let raw = lower(source, "swipe.xr");
    assert!(
        mlir::process(&raw)
            .unwrap()
            .to_mlir()
            .contains("xr.control_link")
    );
    assert!(compile(source, "swipe.xr").is_ok());
    let invalid_child = raw.replace(
        "kind = #xr.item_kind<SwipePage>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(
        mlir::process(&invalid_child)
            .unwrap_err()
            .contains("requires a SwipePage child")
    );
    let repeat = source.replace("SwipePage { Text", "for page in 3 : SwipePage { Text");
    assert!(
        compile(&repeat, "swipe.xr")
            .err()
            .unwrap()
            .contains("a repeated SwipePage must be the only option")
    );
    let invalid_event = raw.replace("name = \"changed\"", "name = \"released\"");
    assert!(
        mlir::process(&invalid_event)
            .unwrap_err()
            .contains("one int parameter")
    );
}

#[test]
fn swipe_view_accepts_one_repeated_page_with_component_content() {
    let source = r#"
        component Editor inherits Rectangle {
            in property <string> title;
            Label { text <- root.title; }
        }
        export component App inherits Window {
            view := SwipeView {
                current-value <- "two";
                for title in ["one", "two"] : SwipePage {
                    value <- title;
                    Editor { title <- title; }
                }
            }
        }
    "#;
    let compiled = compile(source, "model_pages.xr").unwrap();
    assert!(compiled.mlir.contains("xr.repeat"));
    assert!(
        compiled
            .rust
            .to_string()
            .contains("append_navigation_pages")
    );
    let invalid = source.replace(
        "Editor { title <- title; }",
        "editor := Editor { title: title; }",
    );
    assert!(compile(&invalid, "model_pages.xr").is_err());
}

#[test]
fn page_indicator_verifies_count_style_and_index_binding() {
    let source = r#"
        component App inherits Window {
            in-out property <int> page: 0;
            indicator := PageIndicator {
                count <- 8;
                current-index <-> root.page;
                orientation <- vertical;
                dot-size <- 10px;
                spacing <- 4px;
                color <- #abc;
                current-color <- #345;
                interactive <- true;
                changed(index) => {}
            }
        }
    "#;
    let raw = lower(source, "indicator.xr");
    assert!(
        mlir::process(&raw)
            .unwrap()
            .to_mlir()
            .contains("xr.control_link")
    );
    assert!(compile(source, "indicator.xr").is_ok());
    let invalid_type = raw.replace("name = \"count\"", "name = \"dot-size\"");
    assert!(
        mlir::process(&invalid_type)
            .unwrap_err()
            .contains("incorrect PageIndicator property type")
    );
    let invalid_child = source.replace("count <- 8;", "count: 8; Rectangle {}");
    assert!(
        compile(&invalid_child, "indicator.xr")
            .err()
            .unwrap()
            .contains("only accepts Tooltip children")
    );
}

#[test]
fn swipe_transition_duration_is_verified_in_source_and_mlir() {
    let source = r#"
        export component App inherits Window {
            pages := SwipeView {
                interactive <- true;
                transition-duration <- 180;
                SwipePage { Rectangle {} }
                SwipePage { Rectangle {} }
            }
        }
    "#;
    assert!(compile(source, "swipe-transition.xr").is_ok());
    let invalid = source.replace("transition-duration <- 180", "transition-duration: true");
    let error = compile(&invalid, "swipe-transition.xr").err().unwrap();
    assert!(error.contains("type mismatch"), "{error}");
    let raw = lower(
        &source.replace("transition-duration <- 180;", ""),
        "swipe-transition.xr",
    );
    let invalid = raw.replace("name = \"interactive\"", "name = \"transition-duration\"");
    let error = mlir::process(&invalid).unwrap_err();
    assert!(
        error.contains("transition-duration requires an integer"),
        "{error}"
    );
}
