//! Headless parity checks for a single fixture. Keep compiler dependencies
//! test-only so application users of xrack-testing don't link MLIR.
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Component, ComponentExt, ControlAction, Node, Value};
use xrack_testing::{Size, UiDriver};

pub struct ParityHarness<C> {
    pub aot: UiDriver<C>,
    pub interpreter: UiDriver<Instance>,
}

/// A pair of immutable input snapshots for testing a stale press/release.
pub struct CapturedTarget {
    aot: (std::rc::Rc<Node>, Vec<usize>),
    interpreter: (std::rc::Rc<Node>, Vec<usize>),
}

impl<C: Component> ParityHarness<C> {
    #[track_caller]
    pub fn new(aot: C, source: &str, file: &str, export: &str, viewport: Size) -> Self {
        let preview = xrack_compiler::prepare_preview(source, file, Default::default())
            .unwrap_or_else(|e| panic!("{file}: {e:?}"));
        let instance = Program::from_module(&preview.module)
            .and_then(|program| program.create(export))
            .unwrap_or_else(|e| panic!("{file} ({export}): {e:?}"));
        let harness = Self {
            aot: UiDriver::headless(aot, viewport),
            interpreter: UiDriver::headless(instance, viewport),
        };
        harness.check("initial render");
        harness
    }

    #[track_caller]
    fn check(&self, step: &str) {
        assert_same_scene(self.interpreter.scene(), self.aot.scene());
        assert_eq!(
            self.interpreter.component().take_error(),
            None,
            "interpreter at {step}"
        );
        assert_eq!(
            self.interpreter.focused(),
            self.aot.focused(),
            "focus at {step}"
        );
        assert_eq!(
            self.aot.input().choice_open(),
            self.interpreter.input().choice_open(),
            "popup at {step}"
        );
        assert_eq!(
            self.aot.menus().len(),
            self.interpreter.menus().len(),
            "menu depth at {step}"
        );
        assert_eq!(
            self.aot.input().text_composition_active(),
            self.interpreter.input().text_composition_active(),
            "IME at {step}"
        );
    }

    /// Check the public state of one control without exposing native handles.
    #[track_caller]
    pub fn control_snapshot(&self, id: &str) -> xrack_testing::ControlSnapshot {
        let observed = self.aot.control_snapshot(id);
        assert_eq!(
            observed,
            self.interpreter.control_snapshot(id),
            "control {id}"
        );
        observed
    }

    #[track_caller]
    pub fn escape(&mut self) -> bool {
        let handled = self.aot.try_escape();
        assert_eq!(self.interpreter.try_escape(), handled, "escape");
        self.check("escape");
        handled
    }

    #[track_caller]
    pub fn activate(&mut self, key: xrack_testing::ActivationKey) -> bool {
        let handled = self.aot.activate(key);
        assert_eq!(
            self.interpreter.activate(key),
            handled,
            "activation {key:?}"
        );
        self.check("activation");
        handled
    }

    #[track_caller]
    pub fn clipboard(
        &mut self,
        command: xrack_runtime::TextCommand,
        clipboard: &mut String,
    ) -> bool {
        let mut other = clipboard.clone();
        let handled = self.aot.text_clipboard(command, clipboard);
        assert_eq!(
            self.interpreter.text_clipboard(command, &mut other),
            handled,
            "{command:?}"
        );
        assert_eq!(&other, clipboard, "clipboard after {command:?}");
        self.check("clipboard");
        handled
    }

    #[track_caller]
    pub fn assert_local_drawing(&self, id: &str, check: impl Fn(&xrack_runtime::PaintNode)) {
        use xrack_layout::item::{ItemPaintCache, ItemPaintStyle, ItemRef, visual::Content};
        use xrack_runtime::Color;
        let style = || ItemPaintStyle {
            border: Color(0x646e7cff),
            disabled: Color(0x868686ff),
            disabled_text: Color(0x808080ff),
            accent: Color(0x2593abff),
            text: Color(0x222222ff),
            hover: Color(0x46678aff),
            inset: Color(0xedf0f6ff),
            focus: Color(0x4583c7ff),
            divider: Color(0x6e8298ff),
        };
        for (scene, layout, path, input) in [
            (
                self.aot.scene(),
                self.aot.layout(),
                self.aot.path(id),
                self.aot.input(),
            ),
            (
                self.interpreter.scene(),
                self.interpreter.layout(),
                self.interpreter.path(id),
                self.interpreter.input(),
            ),
        ] {
            let item = ItemRef {
                node: scene
                    .at_path(&path)
                    .unwrap_or_else(|| panic!("missing node for {id} at {path:?}")),
                layout: layout
                    .at_path(&path)
                    .unwrap_or_else(|| panic!("missing layout for {id} at {path:?}")),
            };
            let mut cache = ItemPaintCache::default();
            for warm in [false, true] {
                let visual = cache.update_paint_node(item, &path, &style, input, None);
                let Content::Drawing { commands, reused } = &visual.content else {
                    panic!("missing local commands for {id}")
                };
                assert_eq!(*reused, warm);
                check(commands);
            }
        }
    }

    #[track_caller]
    pub fn click(&mut self, id: &str) {
        self.aot.click(id);
        self.interpreter.click(id);
        self.check(id);
    }

    #[track_caller]
    pub fn navigate(&mut self, key: xrack_testing::NavigationKey) -> bool {
        let handled = self.aot.navigate(key);
        assert_eq!(
            self.interpreter.navigate(key),
            handled,
            "navigation {key:?}"
        );
        self.check("navigation");
        handled
    }

    #[track_caller]
    pub fn capture(&self, id: &str) -> CapturedTarget {
        CapturedTarget {
            aot: (self.aot.prepared_frame().scene().clone(), self.aot.path(id)),
            interpreter: (
                self.interpreter.prepared_frame().scene().clone(),
                self.interpreter.path(id),
            ),
        }
    }

    #[track_caller]
    pub fn control(&mut self, target: &CapturedTarget, action: ControlAction) -> bool {
        let aot = self
            .aot
            .batch(|ui| ui.update(|c| c.control_at(&target.aot.0, &target.aot.1, action)));
        let actual = self.interpreter.batch(|ui| {
            ui.update(|c| c.control_at(&target.interpreter.0, &target.interpreter.1, action))
        });
        assert_eq!(actual, aot, "handled {action:?} at {:?}", target.aot.1);
        self.check("control");
        actual
    }

    #[track_caller]
    pub fn set(&mut self, name: &str, value: impl Into<Value>, write: impl FnOnce(&mut C)) {
        self.aot.update(write);
        self.interpreter.update(|instance| {
            instance
                .set(name, value.into())
                .unwrap_or_else(|e| panic!("set {name}: {e:?}"));
        });
        self.check(name);
    }

    /// The typed getter keeps renamed or removed AOT properties compile-checked.
    #[track_caller]
    pub fn assert_property<T: Into<Value>>(
        &self,
        name: &str,
        read: impl FnOnce(&C) -> T,
        expected: T,
    ) {
        let expected = expected.into();
        assert_eq!(read(self.aot.component()).into(), expected, "AOT {name}");
        assert_eq!(
            self.interpreter.component().get(name),
            Ok(expected),
            "interpreter {name}"
        );
        self.check(name);
    }

    /// Count events using an observable counter on the fixture.
    #[track_caller]
    pub fn assert_event_count(&self, counter: &str, read: impl FnOnce(&C) -> i64, expected: i64) {
        self.assert_property(counter, read, expected);
    }
}

/// Compare observable scene data, including model projections and animated images.
pub fn assert_same_scene(interpreted: &Node, generated: &Node) {
    assert_eq!(interpreted.kind, generated.kind);
    assert_eq!(interpreted.application_window, generated.application_window);
    assert_eq!(interpreted.key_handlers(), generated.key_handlers());
    assert_eq!(
        interpreted.scroll_event_handler(),
        generated.scroll_event_handler()
    );
    assert_eq!(
        interpreted.press_and_hold_handler(),
        generated.press_and_hold_handler()
    );
    assert_eq!(
        interpreted.element_id(),
        generated.element_id(),
        "{}",
        generated.kind
    );
    assert!(
        interpreted
            .properties
            .keys()
            .eq(generated.properties.keys()),
        "{} properties differ: {:?} vs {:?}",
        generated.kind,
        interpreted.properties.keys().collect::<Vec<_>>(),
        generated.properties.keys().collect::<Vec<_>>(),
    );
    for (name, value) in &generated.properties {
        if name == "__picker-session" {
            assert!(interpreted.int(name).is_some_and(|id| id > 0));
            assert!(generated.int(name).is_some_and(|id| id > 0));
        } else if matches!(value, xrack_runtime::PropertyRef::Choice(_)) {
            assert!(matches!(
                interpreted.properties.get(name),
                Some(xrack_runtime::PropertyRef::Choice(_))
            ));
            use xrack_runtime::{
                choice_enabled, combo_count, combo_index, combo_label, combo_value,
            };
            assert_eq!(combo_count(interpreted), combo_count(generated));
            assert_eq!(combo_index(interpreted), combo_index(generated));
            for index in 0..combo_count(generated) {
                assert_eq!(
                    combo_label(interpreted, index),
                    combo_label(generated, index)
                );
                assert_eq!(
                    combo_value(interpreted, index),
                    combo_value(generated, index)
                );
                assert_eq!(
                    choice_enabled(interpreted, index),
                    choice_enabled(generated, index)
                );
            }
        } else if matches!(value, xrack_runtime::PropertyRef::Image(_)) {
            let interpreted = interpreted
                .image_asset(name)
                .unwrap_or_else(|| panic!("missing interpreter image {name}"));
            let generated = generated
                .image_asset(name)
                .unwrap_or_else(|| panic!("missing AOT image {name}"));
            if matches!(
                value,
                xrack_runtime::PropertyRef::Image(xrack_runtime::Image::Animated(_))
            ) {
                assert_eq!(interpreted.size(), generated.size(), "{name}");
                assert_eq!(interpreted.frame_count(), generated.frame_count(), "{name}");
                for index in 0..generated.frame_count() {
                    assert_eq!(
                        interpreted.frame(index),
                        generated.frame(index),
                        "{name} frame {index}"
                    );
                }
            } else {
                assert_eq!(interpreted, generated, "{name}");
            }
        } else {
            assert_eq!(
                interpreted.properties.get(name),
                Some(value),
                "{} {:?}.{name}",
                generated.kind,
                generated.element_id()
            );
        }
    }
    assert_same_item_view(interpreted, generated);
    assert_eq!(
        interpreted.common.animations(),
        generated.common.animations()
    );
    assert_eq!(
        interpreted.common.state_timings(),
        generated.common.state_timings()
    );
    assert_eq!(interpreted.children.len(), generated.children.len());
    for (interpreted, generated) in interpreted.children.iter().zip(&generated.children) {
        assert_same_scene(interpreted, generated);
    }
}

/// Model stamps, action IDs and row identities are local to each instance.
/// Compare the projections visible to layout, painting and event routing.
#[track_caller]
fn assert_same_item_view(a: &Node, b: &Node) {
    use xrack_runtime::ItemViewState;
    let left = a.item_view_state();
    let right = b.item_view_state();
    assert_eq!(
        std::mem::discriminant(left),
        std::mem::discriminant(right),
        "view family for {:?} {:?}: interpreter {left:?}, AOT {right:?}",
        b.kind,
        b.element_id()
    );
    match right {
        ItemViewState::List(_) | ItemViewState::Table(_) | ItemViewState::Tree(_) => {
            let (x, y) = (a.list_view(), b.list_view());
            assert_eq!(x.metrics, y.metrics);
            assert_eq!(x.frozen_row_count, y.frozen_row_count);
            assert_eq!(x.row_heights, y.row_heights);
            assert_eq!(x.model.stamp.is_some(), y.model.stamp.is_some());
            let sections = |view: &xrack_runtime::ListViewState| {
                view.sections.as_deref().map(|s| {
                    s.iter()
                        .map(|section| {
                            (section.index, section.label.clone(), section.heading_count)
                        })
                        .collect::<Vec<_>>()
                })
            };
            assert_eq!(sections(x), sections(y));
            let selection = |view: &xrack_runtime::ListViewState| {
                view.selection.as_ref().map(|s| {
                    (
                        s.target(),
                        s.current_column(),
                        s.multiple(),
                        s.selection_count(),
                        s.drag_range(),
                        s.columns().clone(),
                    )
                })
            };
            assert_eq!(selection(x), selection(y));
            assert_eq!(a.table_columns(), b.table_columns());
            let headers = (
                a.table_view().header.as_ref(),
                b.table_view().header.as_ref(),
            );
            assert_eq!(headers.0.is_some(), headers.1.is_some());
            if let (Some(x), Some(y)) = headers {
                assert_eq!(x.sort, y.sort);
                assert_eq!(x.column_widths, y.column_widths);
                assert_eq!(x.columns.len(), y.columns.len());
                for (left, right) in x.columns.iter().zip(y.columns.iter()) {
                    assert_same_scene(left, right);
                }
            }
            let tree = |node: &Node| {
                node.tree_view().snapshot.as_ref().map(|t| {
                    (
                        t.root_key(),
                        t.rows()
                            .iter()
                            .map(|row| {
                                (
                                    row.key,
                                    row.model_index,
                                    row.parent,
                                    row.depth,
                                    row.has_children,
                                    row.expanded,
                                )
                            })
                            .collect::<Vec<_>>(),
                    )
                })
            };
            assert_eq!(tree(a), tree(b));
        }
        ItemViewState::Row(_) => assert_eq!(a.table_columns(), b.table_columns()),
        ItemViewState::Cell(_) => assert_eq!(a.cell_view(), b.cell_view()),
        ItemViewState::Split(_) => assert_eq!(a.split_view(), b.split_view()),
        ItemViewState::Stack(_) => {
            let (x, y) = (a.stack_view(), b.stack_view());
            assert_eq!(
                x.snapshot.as_ref().map(|s| (s.routes(), s.arguments())),
                y.snapshot.as_ref().map(|s| (s.routes(), s.arguments()))
            );
            assert_eq!(x.model.stamp.is_some(), y.model.stamp.is_some());
            assert_eq!(x.swipe_preview.is_some(), y.swipe_preview.is_some());
            let page = |node: &Node| {
                node.stack_view()
                    .swipe_preview
                    .as_ref()
                    .and_then(|p| p.page.as_ref())
                    .map(|(slot, _)| *slot)
            };
            assert_eq!(page(a), page(b));
        }
        ItemViewState::Button(_) => {
            let button = |node: &Node| {
                (
                    node.button_view().action.is_some(),
                    node.button_view().group.as_ref().map(|g| g.index),
                )
            };
            assert_eq!(button(a), button(b));
        }
        ItemViewState::Editor(_) => assert_eq!(a.editor_view(), b.editor_view()),
        ItemViewState::Media(_) => assert_eq!(
            a.media_view().frame.as_ref().map(|f| f.size()),
            b.media_view().frame.as_ref().map(|f| f.size())
        ),
        // Render hints and delegate key blocks are backend-local. Their
        // materialized children are compared recursively in assert_same_scene.
        ItemViewState::Repeat(_)
        | ItemViewState::RadioGroup(_)
        | ItemViewState::Canvas(_)
        | ItemViewState::Empty => {}
    }
}
