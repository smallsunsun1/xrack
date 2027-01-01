use xrack_interpreter::{LiveComponent, LiveUi, Program, ReloadableInstance, load_mlir};
use xrack_runtime::{
    ColorScheme, Component, ComponentExt, Image, ImageFormat, InputPurpose, LayoutDirection,
    ReturnKey, SystemAppearance, SystemAppearanceContext,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn open<T: LiveUi>(program: &Program, name: &str) -> Result<(T, ReloadableInstance)> {
    let live = ReloadableInstance::for_live::<T>(program.create(name)?)?;
    let page = T::from_live(LiveComponent::with_session(live.clone(), ()));
    Ok((page, live))
}

#[test]
fn appearance_changes_reach_the_same_typed_getter_after_reload() -> Result<()> {
    let source = include_str!("../../examples/mobile-shared/consumer.xr");
    let compiled = xrack_compiler::compile(source, "mobile.xr")?;
    let (live, host) = open::<consumer_live::AppearanceConsumer>(
        &load_mlir(&compiled.mlir)?,
        "AppearanceConsumer",
    )?;
    let generated = consumer_aot::AppearanceConsumer::new();
    let appearance = SystemAppearanceContext::default();
    generated.set_system_appearance_context(appearance.clone());
    live.set_system_appearance_context(appearance.clone());
    let contract = consumer_live::AppearanceConsumer::HOST_INTERFACE.ok_or("missing contract")?;
    assert!(contract.contains("AppearanceConsumer"));
    assert!(!contract.contains("StoredSettingsConsumer"));
    assert!(!contract.contains("MobileOrder"));
    for direction in [LayoutDirection::RightToLeft, LayoutDirection::LeftToRight] {
        appearance.update(SystemAppearance {
            layout_direction: direction,
            ..Default::default()
        });
        assert_eq!(generated.get_system_direction(), direction);
        assert_eq!(live.get_system_direction(), direction);
        host.reload(&load_mlir(&compiled.mlir)?)?;
        assert_eq!(live.get_system_direction(), direction);
    }
    Ok(())
}

#[test]
fn typed_properties_records_and_callbacks_round_trip_on_both_hosts() -> Result<()> {
    macro_rules! round_trips {
        ($page:ident, $($set:ident, $get:ident, $ty:ident::$value:ident;)+) => {
            $(
                $page.$set(xrack_runtime::$ty::$value);
                assert_eq!($page.$get(), xrack_runtime::$ty::$value);
            )+
        };
    }
    macro_rules! exercise {
        ($module:ident, $page:expr) => {{
            let mut page = $page;
            assert_eq!(page.get_image(), Image::Empty);
            page.set_image(Image::Embedded {
                format: ImageFormat::Svg,
                bytes: br#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="8"/>"#,
                size: [12, 8],
            });
            assert_eq!(page.get_image().size(), [12, 8]);
            round_trips!(page,
                set_image_fit, get_image_fit, ImageFit::Cover;
                set_image_tile_mode, get_image_tile_mode, ImageTileMode::Repeat;
                set_image_horizontal_alignment, get_image_horizontal_alignment, ImageHorizontalAlignment::Center;
                set_image_vertical_alignment, get_image_vertical_alignment, ImageVerticalAlignment::Center;
                set_image_rendering, get_image_rendering, ImageRendering::Pixelated;
                set_button_display, get_button_display, ButtonDisplay::TextOnly;
                set_layout_alignment, get_layout_alignment, LayoutAlignment::Center;
                set_cross_axis_alignment, get_cross_axis_alignment, CrossAxisAlignment::Stretch;
                set_flick_direction, get_flick_direction, FlickDirection::Horizontal;
                set_flick_bounds_behavior, get_flick_bounds_behavior, FlickBoundsBehavior::DragOverBounds;
                set_flick_bounds_movement, get_flick_bounds_movement, FlickBoundsMovement::StopAtBounds;
                set_layout_direction, get_layout_direction, LayoutDirection::RightToLeft;
                set_flexbox_layout_direction, get_flexbox_layout_direction, FlexboxLayoutDirection::RowReverse;
                set_flexbox_layout_wrap, get_flexbox_layout_wrap, FlexboxLayoutWrap::NoWrap;
                set_dial_input_mode, get_dial_input_mode, DialInputMode::Horizontal;
                set_scroll_bar_policy, get_scroll_bar_policy, ScrollBarPolicy::AlwaysOn;
                set_scroll_snap_mode, get_scroll_snap_mode, ScrollSnapMode::Always;
                set_scroll_alignment, get_scroll_alignment, ScrollAlignment::Center;
                set_text_wrap, get_text_wrap, TextWrap::NoWrap;
                set_mouse_selection_mode, get_mouse_selection_mode, MouseSelectionMode::Words;
                set_input_validity, get_input_validity, InputValidity::Intermediate;
                set_text_horizontal_alignment, get_text_horizontal_alignment, TextHorizontalAlignment::End;
                set_text_vertical_alignment, get_text_vertical_alignment, TextVerticalAlignment::Center;
                set_text_overflow, get_text_overflow, TextOverflow::Elide;
                set_input_type, get_input_type, InputType::Email;
                set_input_purpose, get_input_purpose, InputPurpose::Email;
                set_keyboard_capitalization, get_keyboard_capitalization, KeyboardCapitalization::Words;
                set_return_key, get_return_key, ReturnKey::Send;
                set_accessible_live, get_accessible_live, AccessibleLive::Polite;
                set_cursor_shape, get_cursor_shape, CursorShape::Pointer;
                set_color_scheme, get_color_scheme, ColorScheme::Dark;
                set_scene_tone_map, get_scene_tone_map, SceneToneMap::Linear;
                set_file_dialog_mode, get_file_dialog_mode, FileDialogMode::OpenFiles;
                set_message_level, get_message_level, MessageLevel::Warning;
                set_message_buttons, get_message_buttons, MessageButtons::OkCancel;
                set_dialog_role, get_dialog_role, DialogRole::Reject;
                set_standard_button_kind, get_standard_button_kind, StandardButtonKind::Open;
                set_swipe_side, get_swipe_side, SwipeSide::Left;
                set_drag_action, get_drag_action, DragAction::Copy;
                set_drawer_edge, get_drawer_edge, DrawerEdge::Right;
                set_popup_placement, get_popup_placement, PopupPlacement::Above;
                set_selection_target, get_selection_target, SelectionTarget::Cells;
                set_selection_gesture, get_selection_gesture, SelectionGesture::Drag;
            );
            page.set_style($module::EditorStyle {
                direction: page.get_layout_direction(),
                scheme: page.get_color_scheme(),
                purpose: page.get_input_purpose(),
            });
            let style = page.get_style();
            assert_eq!(style.direction, LayoutDirection::RightToLeft);
            assert_eq!(style.scheme, ColorScheme::Dark);
            assert_eq!(style.purpose, InputPurpose::Email);
            page.on_choose_key(|direction, purpose| {
                assert_eq!(direction, LayoutDirection::RightToLeft);
                assert_eq!(purpose, InputPurpose::Email);
                ReturnKey::Next
            });
            assert_eq!(page.invoke_submit_key(), ReturnKey::Next);
        }};
    }
    exercise!(options_aot, options_aot::DeviceOptions::new());
    let (live, _) = open::<options_live::DeviceOptions>(&options_program()?, "DeviceOptions")?;
    exercise!(options_live, live);
    Ok(())
}

fn options_program() -> Result<Program> {
    prepare_options(include_str!("fixtures/live_types.xr"))
}

fn prepare_options(source: &str) -> Result<Program> {
    let filename = "tests/mobile/fixtures/live_types.xr";
    let prepared = xrack_compiler::prepare_preview(source, filename, Default::default())?;
    Ok(Program::from_module_with_file_resources(&prepared.module, filename, None)?.0)
}

#[test]
fn wallet_windows_share_globals_only_inside_their_own_tree() -> Result<()> {
    use std::{cell::RefCell, rc::Rc};
    macro_rules! exercise {
        ($new:expr) => {{
            let mut wallet = $new;
            let other = $new;
            let mut account = wallet.global_Account();
            let summary = account.global_Summary();
            let seen = Rc::new(RefCell::new(Vec::new()));
            let events = seen.clone();
            wallet.on_notify(move |n| events.borrow_mut().push(("window", n)));
            let events = seen.clone();
            account.on_notify(move |n| events.borrow_mut().push(("account", n)));
            let events = seen.clone();
            let _connection = account
                .changed()
                .connect(move |n| events.borrow_mut().push(("signal", *n)));
            account.set_points(6);
            assert_eq!(wallet.get_shown(), 12);
            assert!(wallet.dispatch("earn", "clicked"));
            assert_eq!(summary.get_total(), 14);
            assert_eq!(other.get_shown(), 4);
            assert_eq!(
                &*seen.borrow(),
                &[("account", 7), ("signal", 7), ("window", 14)]
            );

            let weak = wallet.global_Account().as_weak();
            let weak_summary = summary.as_weak();
            let weak_window = wallet.as_weak();
            drop(account);
            drop(summary);
            let mut held = weak_summary.upgrade().unwrap();
            drop(wallet);
            assert!(weak_window.upgrade().is_none());
            held.invoke_earn();
            assert_eq!(weak.upgrade().unwrap().get_points(), 8);
            drop(held);
            assert!(weak.upgrade().is_none());
            assert!(weak_summary.upgrade().is_none());
        }};
    }
    exercise!(options_aot::Wallet::new());
    let program = options_program()?;
    exercise!(open::<options_live::Wallet>(&program, "Wallet")?.0);
    Ok(())
}

#[test]
fn stored_global_handles_callbacks_and_signals_follow_only_accepted_generations() -> Result<()> {
    use std::{cell::Cell, rc::Rc};

    let source = include_str!("fixtures/live_types.xr");
    let (mut page, host) = open::<options_live::Wallet>(&options_program()?, "Wallet")?;
    let mut account = page.global_Account();
    let weak = account.as_weak();
    let window = page.as_weak();
    let summary = page.global_Summary();
    let old = host.current().global("Account")?;
    let count = Rc::new(Cell::new(0));
    let target = count.clone();
    let connection = account
        .changed()
        .connect(move |n| target.set(target.get() + *n));
    let last = Rc::new(Cell::new(0));
    let target = last.clone();
    account.on_notify(move |n| target.set(n));
    let target = last.clone();
    page.on_notify(move |n| target.set(target.get() + n));
    account.set_points(40);

    let changed = prepare_options(
        &source
            .replace("root.points * 2", "root.points * 3")
            .replace(
                "export global Account {",
                "export global Account { in property <string> nickname;",
            ),
    )?;
    assert!(!host.reload_if_current(&changed, || false)?);
    assert_eq!(summary.get_total(), 80);
    assert!(page.dispatch("earn", "clicked"));
    assert_eq!(count.get(), 41);
    assert_eq!(last.get(), 123);
    host.reload(&changed)?;
    assert_eq!(account.get_points(), 41);
    assert_eq!(summary.get_total(), 123);
    assert_eq!(window.upgrade().unwrap().get_shown(), 123);
    old.invoke("earn", &[])?;
    assert_eq!(
        count.get(),
        41,
        "a retired tree must not emit to the new host"
    );
    assert!(page.dispatch("earn", "clicked"));
    assert_eq!(last.get(), 42 + 126);
    assert_eq!(count.get(), 41 + 42);
    assert_eq!(weak.upgrade().unwrap().get_points(), 42);
    assert!(connection.is_connected());

    let invalid = prepare_options(
        &source.replace("in-out property <int> points", "out property <int> points"),
    )?;
    let error = host.reload(&invalid).unwrap_err().to_string();
    assert!(
        error.contains("Account") && error.contains("points"),
        "{error}"
    );
    assert!(open::<options_live::Wallet>(&invalid, "Wallet").is_err());
    // Wallet never refers to EditorStyle itself, but its global accessor
    // exposes the type to Rust even before the first call to get_style().
    let retyped =
        prepare_options(&source.replace("purpose: InputPurpose,", "purpose: ReturnKey,"))?;
    let error = host.reload(&retyped).unwrap_err().to_string();
    assert!(
        error.contains("Account") && error.contains("EditorStyle"),
        "{error}"
    );
    assert!(open::<options_live::Wallet>(&retyped, "Wallet").is_err());
    let once = prepare_options(&source.replace("int> discount;", "int> discount: 1;"))?;
    let error = host.reload(&once).unwrap_err().to_string();
    assert!(
        error.contains("discount") && error.contains("reset"),
        "{error}"
    );
    assert!(open::<options_live::Wallet>(&once, "Wallet").is_err());
    account.set_discount(10);
    account.reset_discount();
    assert_eq!(account.get_discount(), 0);
    assert_eq!(account.get_balance(), 126);
    host.reload(&options_program()?)?;
    assert_eq!(summary.get_total(), 84);
    account.invoke_earn();
    assert_eq!(last.get(), 43);
    assert_eq!(count.get(), 41 + 42 + 43);
    Ok(())
}

#[test]
fn preview_and_live_keep_ui_edits_but_recompute_untouched_global_defaults() -> Result<()> {
    let source = include_str!("fixtures/live_types.xr");
    let initial = options_program()?;
    let update = prepare_options(
        &source
            .replace("points: 2;", "points: 100;")
            .replace("root.points * 2", "root.points * 3"),
    )?;
    // Touch the globals only from .xr. No Rust accessor registers a handle.
    let (mut wallet, host) = open::<options_live::Wallet>(&initial, "Wallet")?;
    let (untouched, second) = open::<options_live::Wallet>(&initial, "Wallet")?;
    assert_eq!(untouched.get_shown(), 4);
    assert!(wallet.dispatch("earn", "clicked"));
    let preview = update.create("Wallet")?;
    preview.restore_preview_state(&host.current())?;
    assert_eq!(preview.get("shown")?, xrack_runtime::Value::Int(9));
    host.reload(&update)?;
    second.reload(&update)?;
    assert_eq!(wallet.get_shown(), 9);
    assert_eq!(untouched.get_shown(), 300);
    Ok(())
}

#[test]
fn file_images_keep_all_frames_across_the_typed_live_boundary() -> Result<()> {
    use std::{cell::RefCell, rc::Rc};
    let generated = options_aot::DeviceOptions::new();
    let program = options_program()?;
    let (mut live, host) = open::<options_live::DeviceOptions>(&program, "DeviceOptions")?;
    let expected = generated.get_animation();
    let image = live.try_get_animation()?;
    assert!(image.frame_count() > 1);
    assert_eq!(image, expected);
    assert_eq!(image.frame_count(), expected.frame_count());
    for frame in 0..expected.frame_count() {
        assert_eq!(image.clone().frame(frame), expected.clone().frame(frame));
    }
    assert_eq!(live.try_get_still()?, generated.get_still());
    assert_eq!(live.try_get_card()?.source, expected);
    assert_eq!(live.try_invoke_source_image()?, expected);
    let received = Rc::new(RefCell::new(Vec::new()));
    let events = received.clone();
    let _slot = live
        .preview()
        .connect(move |image| events.borrow_mut().push(image.clone()));
    live.on_process_image(|image| image);
    assert_eq!(live.try_invoke_send_image()?, expected);
    live.set_image(image);
    host.reload(&options_program()?)?;
    assert_eq!(live.get_image(), expected);
    assert_eq!(live.try_invoke_send_image()?, expected);
    assert_eq!(*received.borrow(), [expected.clone(), expected]);
    Ok(())
}
