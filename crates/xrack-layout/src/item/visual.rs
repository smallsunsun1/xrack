//! A built-in produces a backend-independent node in paint order. Commands
//! borrow the current prepared scene during replay. They never retain an input
//! reference, layout subtree or GPU handle across frames.
use super::{ButtonStyle, PaintUpdate};
use std::rc::Rc;
use xrack_runtime::{IndicatorState, Node, PaintNode};

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Surface {
    pub boxed: bool,
    pub field: bool,
    pub frame_border: bool,
    pub group: Option<bool>,
    pub focus: bool,
    pub invalid: bool,
    pub button: Option<ButtonStyle>,
    pub delegate: bool,
    pub row: bool,
    pub checked: bool,
    pub hovered: bool,
    pub pressed: bool,
    pub delay: Option<(f32, bool)>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Editor {
    Line,
    Area,
    Search,
    Spin,
    Cell { editing: bool },
    Combo { editable: bool, open: bool },
}

/// Local paths are immutable while any prepared node references them.
pub struct Drawing(pub(super) Rc<PaintNode>);
impl PartialEq for Drawing {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl std::ops::Deref for Drawing {
    type Target = PaintNode;
    fn deref(&self) -> &PaintNode {
        &self.0
    }
}

#[derive(Default, PartialEq)]
pub enum Content {
    #[default]
    Empty,
    Drawing {
        commands: Drawing,
        reused: bool,
    },
    Native,
    External,
    Scene,
    Video,
    Image {
        animated: bool,
    },
    Tiles,
    Path,
    ColorPlane,
    Text {
        button: bool,
    },
    Label,
    Styled,
    Editor(Editor),
    Toggle,
    Title,
    Tabs {
        standalone: bool,
    },
    Menu {
        active: bool,
    },
    Wheel {
        background: bool,
    },
    Calendar,
    Slider {
        active: bool,
        preview: Option<f64>,
    },
    Dial {
        active: bool,
    },
    Interval {
        preview: Option<(usize, f64)>,
    },
    Progress {
        state: IndicatorState,
        phase: Option<f32>,
    },
    RowLabel,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Children {
    #[default]
    Normal,
    Viewport,
    Tab,
    Hidden,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Overlay {
    pub outline: bool,
    pub list_row: bool,
    pub scroll_focus: bool,
    pub indicator: bool,
}

/// A composite node can combine a shared surface, native or retained content,
/// child traversal and overlays. Backend batches may consume a compatible
/// subset directly without allocating a retained command list for every row.
#[derive(Default, PartialEq)]
pub struct ItemPaintNode {
    pub surface: Option<Surface>,
    pub content: Content,
    pub children: Children,
    pub overlay: Overlay,
}

impl PaintUpdate<'_> {
    /// Combine common surface behavior with the content chosen by the item.
    pub fn compose(&self, mut surface: Surface, content: Content) -> ItemPaintNode {
        surface.boxed |= surface.field;
        surface.focus = (surface.focus || surface.boxed || surface.button.is_some())
            && self.enabled
            && self.input.is_focused(self.path);
        surface.delegate = self.node.is_item_delegate();
        if surface.button.is_some() || surface.delegate {
            surface.resolve_button(self.node, self.input, self.path);
        }
        ItemPaintNode {
            surface: Some(surface),
            content,
            ..Default::default()
        }
    }
    pub fn content(&self, content: Content) -> ItemPaintNode {
        self.compose(Surface::default(), content)
    }
    pub fn plain(&self) -> ItemPaintNode {
        self.content(Content::Empty)
    }
    pub fn framed(&self, boxed: bool, content: Content) -> ItemPaintNode {
        self.compose(
            Surface {
                boxed,
                ..Default::default()
            },
            content,
        )
    }
    pub fn focus_ring(&self, content: Content) -> ItemPaintNode {
        self.compose(
            Surface {
                focus: true,
                ..Default::default()
            },
            content,
        )
    }
    pub fn editor(&self, editor: Editor) -> ItemPaintNode {
        self.compose(
            Surface {
                field: true,
                ..Default::default()
            },
            Content::Editor(editor),
        )
    }
    pub fn progress(&self, state: IndicatorState) -> ItemPaintNode {
        if self.node.has_progress_parts() {
            return self.plain();
        }
        self.content(Content::Progress {
            state,
            phase: self.phase.filter(|_| {
                self.enabled
                    && self
                        .node
                        .field(xrack_runtime::fields::progress_indicator::ANIMATED)
                        .unwrap_or(true)
            }),
        })
    }
}

impl Surface {
    fn resolve_button(&mut self, node: &Node, input: &crate::Interaction, path: &[usize]) {
        let delay = self.button == Some(ButtonStyle::Delay);
        self.row = self.delegate
            && (self.button.is_none()
                || !node
                    .properties
                    .contains_key(xrack_runtime::fields::button::PRIMARY.key())
                    && !node
                        .properties
                        .contains_key(xrack_runtime::fields::button::FLAT.key()));
        self.checked = self.button.is_some()
            && ((delay || node.boolean(xrack_runtime::PropertyId::CHECKABLE, false))
                && node.boolean(xrack_runtime::PropertyId::CHECKED, false)
                || self.delegate
                    && !self.row
                    && node.boolean(
                        xrack_runtime::fields::item_delegate::HIGHLIGHTED.key(),
                        false,
                    ));
        self.hovered = input.is_hovered(path);
        self.pressed = input.is_pressed(path)
            || node
                .button_press_handle()
                .as_ref()
                .is_some_and(xrack_runtime::ButtonPressHandle::is_synthetic_pressed);
        if delay {
            self.delay = Some(input.delay_progress(path).unwrap_or((0., false)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::ItemPaint;
    use crate::item::{ItemPaintCache, ItemPaintStyle, ItemRef};
    use crate::{Interaction, LayoutNode, Rect};
    use xrack_runtime::{Color, ItemKind};

    #[test]
    fn all_language_items_build_visual_nodes() {
        let bounds = Rect::new(0., 0., 160., 48.);
        let input = Interaction::default();
        let mut cache = ItemPaintCache::default();
        let style = || ItemPaintStyle {
            border: Color(1),
            disabled: Color(2),
            disabled_text: Color(3),
            accent: Color(4),
            text: Color(5),
            hover: Color(6),
            inset: Color(7),
            focus: Color(8),
            divider: Color(9),
        };
        let mut default_roles = Vec::new();
        for kind in ItemKind::language_items().chain([
            ItemKind::ColorPlane,
            ItemKind::ColorPreview,
            ItemKind::ListRow,
            ItemKind::StandardListItem,
        ]) {
            // semantic::element lowers the four delegate spellings before layout.
            let node = Node::new(kind.delegate_base().unwrap_or(kind), None);
            let layout = LayoutNode::leaf(&node, bounds, bounds, true, true, None, 14.);
            let source = ItemRef {
                node: &node,
                layout: &layout,
            };
            let visual = cache.update_paint_node(source, &[0], &style, &input, None);
            if matches!(crate::item::paint(&node), ItemPaint::Default) {
                default_roles.push(kind);
            }
            assert!(
                visual.surface.is_some() || !matches!(visual.content, Content::Empty),
                "{kind:?}"
            );
            if !matches!(visual.content, Content::Drawing { .. }) {
                let again = cache.update_paint_node(source, &[0], &style, &input, None);
                assert!(
                    Rc::ptr_eq(&visual, &again),
                    "unchanged visual rebuilt for {kind:?}"
                );
            }
            match kind {
                k if k.is_indexed_selector()
                    || matches!(
                        k,
                        ItemKind::SplitHandle | ItemKind::ToolSeparator | ItemKind::ColorPreview
                    ) =>
                {
                    assert!(matches!(
                        visual.content,
                        Content::Drawing { reused: false, .. }
                    ));
                    let again = cache.update_paint_node(source, &[0], &style, &input, None);
                    let third = cache.update_paint_node(source, &[0], &style, &input, None);
                    assert!(Rc::ptr_eq(&again, &third));
                    assert!(matches!(
                        again.content,
                        Content::Drawing { reused: true, .. }
                    ));
                }
                ItemKind::Button | ItemKind::ItemDelegate => {
                    assert!(matches!(visual.content, Content::Text { button: true }))
                }
                ItemKind::SceneView3D => assert!(matches!(visual.content, Content::Scene)),
                ItemKind::CustomItem => assert!(matches!(visual.content, Content::Native)),
                ItemKind::CustomRender => assert!(matches!(visual.content, Content::External)),
                _ => {}
            }
        }
        // Parts, containers and runtime-only registrations that do not
        // contribute independent content. Review additions intentionally.
        assert_eq!(
            default_roles,
            [
                ItemKind::Action,
                ItemKind::ActionGroup,
                ItemKind::ButtonGroup,
                ItemKind::ColorPickerPopup,
                ItemKind::MeshLoader3D,
                ItemKind::ComboContent,
                ItemKind::ComboIndicator,
                ItemKind::ComboOption,
                ItemKind::ComboPopup,
                ItemKind::ContextMenuArea,
                ItemKind::DatePickerPopup,
                ItemKind::DayCell,
                ItemKind::DialogButtonBox,
                ItemKind::DragArea,
                ItemKind::FileDialog,
                ItemKind::EmptyState,
                ItemKind::FontPickerPopup,
                ItemKind::HoverHandler,
                ItemKind::Loader,
                ItemKind::SoundEffect,
                ItemKind::MenuItem,
                ItemKind::MenuSeparator,
                ItemKind::MessageDialog,
                ItemKind::Page,
                ItemKind::PageFooter,
                ItemKind::PageHeader,
                ItemKind::PathViewOption,
                ItemKind::RangeLowerHandle,
                ItemKind::RangeUpperHandle,
                ItemKind::ScaleRotateGestureHandler,
                ItemKind::SelectionEndHandle,
                ItemKind::SelectionStartHandle,
                ItemKind::SecondaryWindow,
                ItemKind::SectionHeader,
                ItemKind::SliderHandle,
                ItemKind::SpinDownIndicator,
                ItemKind::SpinUpIndicator,
                ItemKind::StackItem,
                ItemKind::StackLayout,
                ItemKind::StackPage,
                ItemKind::StackView,
                ItemKind::StandardButton,
                ItemKind::SwipeContent,
                ItemKind::SwipeGestureHandler,
                ItemKind::SwipeLeft,
                ItemKind::SwipePage,
                ItemKind::SwipeRight,
                ItemKind::SystemTrayIcon,
                ItemKind::Tab,
                ItemKind::TimePicker,
                ItemKind::TimePickerPopup,
                ItemKind::Timer,
                ItemKind::FrameAnimation,
                ItemKind::ToggleIndicator,
                ItemKind::Tooltip,
                ItemKind::TouchArea,
                ItemKind::TreeDisclosure,
                ItemKind::TumblerOption,
                ItemKind::DynamicContainer,
                ItemKind::WheelHandler,
                ItemKind::WindowMoveArea,
                ItemKind::Repeater3D,
                ItemKind::Loader3D,
                ItemKind::Node3D,
                ItemKind::Model3D,
                ItemKind::Camera3D,
                ItemKind::Item2D,
                ItemKind::Light3D,
                ItemKind::ReflectionProbe3D,
                ItemKind::RigidBody3D,
                ItemKind::CollisionShape3D,
                ItemKind::PhysicsJoint3D,
                ItemKind::ParticleSystem3D,
                ItemKind::ParticleEmitter3D,
                ItemKind::ParticleAffector3D,
                ItemKind::CharacterController3D,
                ItemKind::Trigger3D,
                ItemKind::FogVolume3D,
                ItemKind::SectionPlane3D,
                ItemKind::Path3D,
                ItemKind::PathFollower3D,
                ItemKind::Decal3D,
                ItemKind::PlanarReflection3D,
                ItemKind::GameClock,
                ItemKind::Area2D,
                // Projection replaces the slot with its real item before layout.
                ItemKind::LayoutItemProxy
            ]
        );
    }
}
