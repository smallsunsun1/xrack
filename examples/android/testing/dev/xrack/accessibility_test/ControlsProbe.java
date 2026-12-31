package dev.xrack.accessibility_test;

import android.accessibilityservice.AccessibilityService;
import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.Activity;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.PointF;
import android.graphics.Rect;
import android.os.Bundle;
import android.os.SystemClock;
import android.provider.Settings;
import android.view.InputDevice;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.WindowManager;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction;
import android.view.accessibility.AccessibilityWindowInfo;
import java.io.PrintWriter;
import java.io.StringWriter;
import java.util.ArrayDeque;
import java.util.concurrent.TimeoutException;
import java.util.function.Predicate;

public final class ControlsProbe extends Instrumentation {
    private String scenario;
    private String packageName;
    private UiAutomation automation;

    @Override public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        scenario = arguments.getString("scenario", "controls");
        packageName = switch (scenario) {
            case "embedded-sdk", "embedded-accessibility-ime", "embedded-hardware-composition", "embedded-live-status", "embedded-gestures", "embedded-geometry", "embedded-edit-menu", "embedded-selection", "embedded-back", "embedded-restore", "embedded-windows", "embedded-keyboard", "embedded-haptics" -> "dev.xrack.sdk.consumer";
            case "embedded-prediction" -> "dev.xrack.sdk.consumer";
            case "standalone-prediction" -> "dev.xrack.keyboard_scroll";
            case "anchored-file-drag" -> arguments.getString("source", "dev.xrack.sdk.consumer");
            case "inventory" -> "dev.xrack.android_table";
            case "text", "traversal" -> "dev.xrack.android_demo";
            default -> "dev.xrack.android_controls";
        };
        start();
    }

    @Override public void onStart() {
        Bundle result = new Bundle();
        try {
            automation = getUiAutomation();
            String coverage;
            switch (scenario) {
                case "embedded-prediction", "standalone-prediction" -> {
                    AccessibilityServiceInfo service = automation.getServiceInfo();
                    service.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
                    automation.setServiceInfo(service);
                    verifyPrediction("standalone-prediction".equals(scenario));
                    coverage = scenario + " cursor markers, mixed preedit, floating keyboard and commit";
                }
                case "embedded-sdk" -> {
                    verifyEmbeddedSdk();
                    coverage = "embedded SDK button, slider, native IME, host callbacks and record models";
                }
                case "embedded-accessibility-ime" -> {
                    verifyEmbeddedAccessibilityIme();
                    coverage = "embedded SDK commits marked text before accessibility click";
                }
                case "embedded-hardware-composition" -> {
                    verifyEmbeddedHardwareComposition();
                    coverage = "embedded SDK commits marked text and delivers hardware keys";
                }
                case "standalone-accessibility-ime" -> {
                    AccessibilityServiceInfo service = automation.getServiceInfo();
                    service.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
                    automation.setServiceInfo(service);
                    verifyStandaloneAccessibilityIme();
                    coverage = "standalone IME preserves composition while configuring and commits before apply";
                }
                case "embedded-live-status" -> {
                    verifyEmbeddedLiveStatus();
                    coverage = "embedded SDK live region priority, virtual text events and retained focus";
                }
                case "embedded-gestures" -> {
                    verifyEmbeddedGestures();
                    coverage = "embedded SDK contact IDs, pinch, rotation, cancellation and tap";
                }
                case "embedded-geometry" -> coverage = verifyEmbeddedGeometry();
                case "embedded-keyboard" -> {
                    verifyEmbeddedHardwareKeyboard();
                    coverage = "embedded SDK hardware typing, caret, Tab, activation and primary shortcut";
                }
                case "embedded-haptics" -> {
                    verifyEmbeddedHaptics();
                    coverage = "embedded SDK haptic selection, impact, success and error requests";
                }
                case "embedded-windows" -> {
                    AccessibilityServiceInfo service = automation.getServiceInfo();
                    service.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
                    automation.setServiceInfo(service);
                    verifyEmbeddedWindows();
                    coverage = "embedded SDK split windows, independent drafts and counts, retired input connection";
                }
                case "native-file-drop", "anchored-file-drag" -> {
                    AccessibilityServiceInfo service = automation.getServiceInfo();
                    service.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
                    automation.setServiceInfo(service);
                    if (scenario.equals("anchored-file-drag")) {
                        dragFiles(packageName, "Drag two documents", "Drop text files", 760);
                        waitForWindowNode("dev.xrack.file_drop", "Batches: 1");
                        waitForWindowNode("dev.xrack.file_drop", "巡检.TXT: first | next.md: second");
                        coverage = "Android cross-app file drag from an XRack layout anchor";
                    } else {
                        verifyNativeFileDrop();
                        coverage = "Android cross-app file drop, target clipping, extension filtering and ordered copies";
                    }
                }
                case "embedded-restore" -> {
                    verifyEmbeddedRestoration();
                    coverage = "embedded SDK Bundle recreation, Unicode draft, record list and navigation";
                }
                case "embedded-back" -> {
                    verifyEmbeddedBack();
                    coverage = "embedded SDK system Back, modal priority, page leave guard and root fallback";
                }
                case "embedded-edit-menu", "embedded-selection" -> {
                    AccessibilityServiceInfo service = automation.getServiceInfo();
                    service.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
                    automation.setServiceInfo(service);
                    if ("embedded-selection".equals(scenario)) {
                        verifyEmbeddedSelectionDrag();
                        coverage = "embedded SDK selection handle drag and expanded clipboard selection";
                    } else {
                        verifyEmbeddedEditMenu();
                        coverage = "embedded SDK cut, paste, password permissions and HTML clipboard";
                    }
                }
                case "inventory" -> {
                    verifyInventory();
                    coverage = "inventory collections, frozen cells, tree expansion, scroll events and stale actions";
                }
                case "text" -> {
                    verifyTextSelection();
                    coverage = "UTF-16 selection, selection events, clipboard, backspace and read-only text";
                }
                case "password" -> {
                    verifyPasswordClipboard();
                    coverage = "password clipboard permissions and reveal";
                }
                case "traversal" -> {
                    verifyTextTraversal();
                    coverage = "character and word traversal, movement events and selection extension";
                }
                default -> {
                    verify();
                    coverage = "tree, native focus, slider, switch, modal actions, expander and Set text";
                }
            }
            result.putString("stream", "\nPASS accessibility " + coverage + "\n");
            finish(Activity.RESULT_OK, result);
        } catch (AssertionError | RuntimeException | TimeoutException error) {
            StringWriter details = new StringWriter();
            error.printStackTrace(new PrintWriter(details));
            result.putString("stream", "\nFAIL " + details + "\n");
            finish(Activity.RESULT_CANCELED, result);
        }
    }

    private void verifyEmbeddedLiveStatus() throws TimeoutException {
        int polite = android.view.View.ACCESSIBILITY_LIVE_REGION_POLITE;
        int assertive = android.view.View.ACCESSIBILITY_LIVE_REGION_ASSERTIVE;
        waitFor("Sync pending", node -> node.getLiveRegion() == polite);
        waitFor("Connection ready", node -> node.getLiveRegion() == assertive);
        AccessibilityNodeInfo regular = waitFor("Regular status", node ->
                node.getLiveRegion() == android.view.View.ACCESSIBILITY_LIVE_REGION_NONE);
        require(regular.performAction(AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS),
                "could not focus the stable status node");
        waitFor("Regular status", AccessibilityNodeInfo::isAccessibilityFocused);

        verifyLiveChange("Update sync status", "Sync complete", polite);
        verifyLiveChange("Update connection status", "Connection lost", assertive);
        waitFor("Regular status", AccessibilityNodeInfo::isAccessibilityFocused);

        verifyNoLiveChange("Update sync status");
        verifyNoLiveChange("Update regular status");
        waitFor("Regular status updated", AccessibilityNodeInfo::isAccessibilityFocused);
        verifyNoLiveChange("Clear sync status");
        require(find("Sync complete", node -> true) == null, "clearing a status left its old accessibility content");
    }

    private void verifyLiveChange(String trigger, String label, int liveRegion) throws TimeoutException {
        AccessibilityNodeInfo button = waitFor(trigger, AccessibilityNodeInfo::isClickable);
        AccessibilityEvent update = automation.executeAndWaitForEvent(
                () -> click(button),
                candidate -> isLiveTextUpdate(candidate)
                        && candidate.getText().stream().anyMatch(label::contentEquals),
                15_000);
        AccessibilityNodeInfo source = update.getSource();
        require(source != null && source.getLiveRegion() == liveRegion,
                "the virtual source did not expose the expected live region");
        require(label.contentEquals(source.getText()), "unexpected live region text");
    }

    private void verifyNoLiveChange(String trigger) throws TimeoutException {
        AccessibilityNodeInfo button = waitFor(trigger, AccessibilityNodeInfo::isClickable);
        try {
            automation.executeAndWaitForEvent(() -> click(button), this::isStatusTextUpdate, 800);
            throw new AssertionError("Unexpected live-region update after " + trigger);
        } catch (TimeoutException expected) {
            // The virtual live text did not change.
        }
    }

    private boolean isStatusTextUpdate(AccessibilityEvent event) {
        return event.getEventType() == AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED
                && event.getPackageName() != null && packageName.contentEquals(event.getPackageName())
                && (event.getContentChangeTypes() & (AccessibilityEvent.CONTENT_CHANGE_TYPE_TEXT
                    | AccessibilityEvent.CONTENT_CHANGE_TYPE_CONTENT_DESCRIPTION)) != 0;
    }

    private boolean isLiveTextUpdate(AccessibilityEvent event) {
        if (!isStatusTextUpdate(event)) return false;
        AccessibilityNodeInfo source = event.getSource();
        return source != null && source.getLiveRegion() != android.view.View.ACCESSIBILITY_LIVE_REGION_NONE;
    }

    private void verifyEmbeddedHaptics() {
        String[] labels = {"Selection feedback", "Light impact", "Success feedback", "Error feedback"};
        int[] codes = {0, 1, 4, 6};
        for (int i = 0; i < labels.length; i++) {
            click(waitFor(labels[i], AccessibilityNodeInfo::isClickable));
            waitFor("Feedback count: " + (i + 1), node -> true);
            require(find("Feedback requested: " + codes[i], node -> true) != null
                    || find("Feedback unavailable: " + codes[i], node -> true) != null,
                    "the host did not handle feedback " + codes[i]);
        }
    }

    private int cursorInEditor(String field, int position, int mark) {
        String key = "Caret " + position + " " + position + " " + mark + (mark < 0 ? " none" : " mixed");
        AccessibilityNodeInfo label = waitForWindowNode("dev.xrack.share_test", key);
        String[] point = String.valueOf(label.getText()).split(" ");
        require(point.length == 3, "Expected insertion marker coordinates");
        int x = Integer.parseInt(point[0]);
        int top = Integer.parseInt(point[1]);
        int bottom = Integer.parseInt(point[2]);
        Rect frame = bounds(waitFor(field, AccessibilityNodeInfo::isFocused));
        frame.inset(-2, -2);
        require(bottom > top && frame.contains(x, top) && frame.contains(x, bottom - 1),
                key + " marker outside editor " + frame + " at " + label.getText());
        return x;
    }

    private void verifyPrediction(boolean standalone) {
        String keyboard = "dev.xrack.share_test";
        String field = standalone ? "Reading note" : "Rich paste destination";
        int base = standalone ? 5 : 0;
        tapWindowNode(waitFor(field, AccessibilityNodeInfo::isEditable));
        click(waitForWindowNode(keyboard, "Watch"));
        int initial = cursorInEditor(field, base, -1);
        click(waitForWindowNode(keyboard, "Mark"));
        int end = cursorInEditor(field, base + 4, base);
        require(end > initial, "No advance after composing mixed text");
        verifyRocket(field, initial, end, true);
        if (standalone) waitFor("Draft: [draft]", node -> true);

        Rect before = bounds(waitForWindowNode(keyboard, "Watch"));
        click(waitForWindowNode(keyboard, "Float"));
        waitForWindowNode(keyboard, "Dock");
        long deadline = SystemClock.uptimeMillis() + 5_000;
        while (true) {
            Rect moved = bounds(waitForWindowNode(keyboard, "Watch"));
            if (moved.left > before.left && moved.top < before.top) break;
            require(SystemClock.uptimeMillis() < deadline, "IME did not detach from the bottom edge");
            SystemClock.sleep(60);
        }
        click(waitForWindowNode(keyboard, "Predict"));
        int inside = cursorInEditor(field, base + 3, base);
        require(inside > initial && inside < end, "Prediction caret did not move before the last glyph");
        click(waitForWindowNode(keyboard, "Dock"));
        waitForWindowNode(keyboard, "Float");
        click(waitForWindowNode(keyboard, "Commit"));
        int committed = cursorInEditor(field, base + 4, -1);
        verifyRocket(field, initial, committed, false);
        String expected = (standalone ? "draft" : "") + "你好🚀";
        waitFor(field, node -> expected.equals(String.valueOf(node.getText())));
        if (standalone) {
            waitFor("Draft: [" + expected + "]", node -> true);
            return;
        }

        // Keep one IME reference through an actual change of editor session.
        tapWindowNode(waitFor("Paste destination", AccessibilityNodeInfo::isEditable));
        waitFor("Paste destination", AccessibilityNodeInfo::isFocused);
        click(waitForWindowNode(keyboard, "Retired"));
        waitForWindowNode(keyboard, "Retired attempt sent");
        click(waitForWindowNode(keyboard, "Commit"));
        waitFor("Pasted: [" + expected + "]", node -> true);
        waitFor(field, node -> expected.equals(String.valueOf(node.getText())));
    }

    private void verifyEmbeddedSdk() {
        click(waitFor("Increment", AccessibilityNodeInfo::isClickable));
        waitFor("Count: 1", node -> true);
        AccessibilityNodeInfo slider = waitFor("Embedded level", node -> rangeIs(node, 20));
        Bundle progress = new Bundle();
        progress.putFloat(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE, 55);
        require(slider.performAction(AccessibilityAction.ACTION_SET_PROGRESS.getId(), progress),
                "Embedded slider rejected Set progress");
        waitFor("Embedded level", node -> rangeIs(node, 55));
        click(waitFor("Probe XRack host bridge", AccessibilityNodeInfo::isClickable));
        waitFor("XRack host bridge passed", node -> true);
        waitFor("Orders: 第三🚀 (2)", node -> true);
        click(waitFor("Increment", AccessibilityNodeInfo::isClickable));
        waitFor("Count: 2", node -> true);
        waitFor("Host confirmed 订单🚀", node -> true);
        AccessibilityNodeInfo editor = waitFor("Embedded input", AccessibilityNodeInfo::isEditable);
        require(editor.performAction(AccessibilityNodeInfo.ACTION_FOCUS), "could not focus SDK editor");
        waitFor("Embedded input", AccessibilityNodeInfo::isFocused);
        click(waitFor("Probe XRack input method", AccessibilityNodeInfo::isClickable));
        waitFor("XRack input method passed", node -> true);
        waitFor("Embedded input", node -> "a你好cd".contentEquals(node.getText()));
    }

    private void stageEmbeddedComposition() {
        AccessibilityNodeInfo editor = waitFor("Embedded input", AccessibilityNodeInfo::isEditable);
        require(editor.performAction(AccessibilityNodeInfo.ACTION_FOCUS), "could not focus SDK editor");
        waitFor("Embedded input", AccessibilityNodeInfo::isFocused);
        click(waitFor("Probe XRack input method", AccessibilityNodeInfo::isClickable));
        waitFor("XRack composition pending", node -> true);
        waitFor("Embedded input", node -> "ab🚀cd".contentEquals(node.getText()));
    }

    private void verifyEmbeddedAccessibilityIme() {
        stageEmbeddedComposition();
        AccessibilityNodeInfo submit = waitFor("Increment", AccessibilityNodeInfo::isClickable);
        if (!submit.isAccessibilityFocused()) {
            require(submit.performAction(AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS),
                    "could not move accessibility focus to the button");
        }
        click(submit);
        waitFor("Count: 1", node -> true);
        waitFor("a候選🚀cd", node -> !node.isEditable());
    }

    private void verifyEmbeddedHardwareComposition() {
        stageEmbeddedComposition();
        pressHardwareKey(KeyEvent.KEYCODE_X, 0);
        pressHardwareKey(KeyEvent.KEYCODE_Y, 0);
        waitFor("Embedded input", node -> node.isFocused() && "a候選🚀xycd".contentEquals(node.getText()));
    }

    private void verifyStandaloneAccessibilityIme() throws TimeoutException {
        String keyboard = "dev.xrack.share_test";
        String committed = "你好🚰";
        click(waitFor("Open profile", AccessibilityNodeInfo::isClickable));
        changeExpansion(waitFor("Advanced target", node -> hasAction(node, AccessibilityAction.ACTION_EXPAND)),
                "Advanced target", true);
        tapWindowNode(waitFor("Server target", AccessibilityNodeInfo::isEditable));
        click(waitForWindowNode(keyboard, "Commit Unicode"));
        waitFor("Server target", node -> committed.contentEquals(node.getText()));
        click(waitForWindowNode(keyboard, "Reverse select"));
        waitFor("Server target", node -> hasAction(node, AccessibilityAction.ACTION_COPY));
        click(waitForWindowNode(keyboard, "Compose ni"));
        waitFor("Server target", node -> node.isFocused() && committed.contentEquals(node.getText())
                && !hasAction(node, AccessibilityAction.ACTION_COPY));

        click(waitFor("Enable TLS", AccessibilityNodeInfo::isClickable));
        waitFor("Disable TLS", AccessibilityNodeInfo::isClickable);
        waitFor("Server target", node -> node.isFocused() && committed.contentEquals(node.getText())
                && !hasAction(node, AccessibilityAction.ACTION_COPY));
        click(waitForWindowNode(keyboard, "Read buffer"));
        waitForWindowNode(keyboard, "At end with 2 chars ni");

        click(waitFor("Apply target", AccessibilityNodeInfo::isClickable));
        waitFor("Saves 1", node -> true);
        waitFor("Draft ni", node -> true);
        waitFor("Applied ni", node -> true);
    }

    private void verifyEmbeddedGestures() {
        Rect surface = bounds(waitFor("Gesture surface", node -> true));
        PointF left = pointIn(surface, 0.22f, 0.46f);
        PointF right = pointIn(surface, 0.68f, 0.46f);
        PointF leftOut = pointIn(surface, 0.10f, 0.22f);
        PointF rightOut = pointIn(surface, 0.85f, 0.72f);
        long down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 0, left);
        touch(down, pointerAction(MotionEvent.ACTION_POINTER_DOWN), 0, left, right);
        touch(down, MotionEvent.ACTION_MOVE, 0, leftOut, rightOut);
        touch(down, pointerAction(MotionEvent.ACTION_POINTER_UP), 0, leftOut, rightOut);
        touch(down, MotionEvent.ACTION_UP, 0, leftOut);
        waitFor("Gestures: 1/1/0", node -> true);
        waitFor("Pinch observed · Rotation observed", node -> true);

        down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 0, left);
        touch(down, pointerAction(MotionEvent.ACTION_POINTER_DOWN), 0, left, right);
        touch(down, MotionEvent.ACTION_MOVE, 0, leftOut, rightOut);
        touch(down, MotionEvent.ACTION_CANCEL, MotionEvent.FLAG_CANCELED, leftOut, rightOut);
        waitFor("Gestures: 2/1/1", node -> true);

        Rect strip = bounds(waitFor("Contact strip", node -> true));
        PointF stripLeft = pointIn(strip, 0.25f, 0.5f);
        PointF stripRight = pointIn(strip, 0.75f, 0.5f);
        down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 0, stripLeft);
        touch(down, pointerAction(MotionEvent.ACTION_POINTER_DOWN), 0, stripLeft, stripRight);
        waitFor("Contacts: 2/2  Taps: 0", node -> true);
        touch(down, pointerAction(MotionEvent.ACTION_POINTER_UP), MotionEvent.FLAG_CANCELED, stripLeft, stripRight);
        waitFor("Contacts: 2/1  Taps: 0", node -> true);
        touch(down, MotionEvent.ACTION_UP, 0, stripLeft);
        waitFor("Contacts: 2/0  Taps: 0", node -> true);

        Rect button = bounds(waitFor("Tap probe", AccessibilityNodeInfo::isClickable));
        PointF center = pointIn(button, 0.5f, 0.5f);
        down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 0, center);
        touch(down, MotionEvent.ACTION_UP, 0, center);
        waitFor("Contacts: 2/0  Taps: 1", node -> true);
    }

    private void verifyEmbeddedEditMenu() {
        holdEditor("Menu source");
        click(waitFor("Cut", AccessibilityNodeInfo::isClickable));
        waitFor("Source: [ beta]", node -> true);

        holdEditor("Paste destination");
        click(waitFor("Paste", AccessibilityNodeInfo::isClickable));
        waitFor("Pasted: [alpha]", node -> true);

        click(waitFor("Prepare formatted clipboard", AccessibilityNodeInfo::isClickable));
        waitFor("Check pasted formatting", AccessibilityNodeInfo::isClickable);
        holdEditor("Rich paste destination");
        click(waitFor("Paste", AccessibilityNodeInfo::isClickable));
        waitFor("Rich paste destination", node -> "North East".equals(String.valueOf(node.getText())));
        click(waitFor("Check pasted formatting", AccessibilityNodeInfo::isClickable));
        waitFor("Bold and link preserved", node -> true);

        holdEditor("Protected editor");
        waitFor("Paste", AccessibilityNodeInfo::isClickable);
        require(find("Copy", AccessibilityNodeInfo::isClickable) == null, "password exposed Copy");
        require(find("Cut", AccessibilityNodeInfo::isClickable) == null, "password exposed Cut");
    }

    private void verifyEmbeddedHardwareKeyboard() {
        tapWindowNode(waitFor("Keyboard draft", AccessibilityNodeInfo::isEditable));
        waitFor("Keyboard draft", AccessibilityNodeInfo::isFocused);
        pressHardwareKey(KeyEvent.KEYCODE_A, 0);
        pressHardwareKey(KeyEvent.KEYCODE_B, 0);
        pressHardwareKey(KeyEvent.KEYCODE_DPAD_LEFT, 0);
        pressHardwareKey(KeyEvent.KEYCODE_X, 0);
        waitFor("Draft: [axb]", node -> true);
        pressHardwareKey(KeyEvent.KEYCODE_A, KeyEvent.META_CTRL_ON);
        pressHardwareKey(KeyEvent.KEYCODE_Z, 0);
        waitFor("Draft: [z]", node -> true);

        pressHardwareKey(KeyEvent.KEYCODE_TAB, 0);
        waitFor("Confirm draft", AccessibilityNodeInfo::isFocused);
        pressHardwareKey(KeyEvent.KEYCODE_SPACE, 0);
        waitFor("Confirmed: 1", node -> true);
        pressHardwareKey(KeyEvent.KEYCODE_K, KeyEvent.META_CTRL_ON | KeyEvent.META_SHIFT_ON);
        waitFor("Shortcut: 1", node -> true);
        pressHardwareKey(KeyEvent.KEYCODE_TAB, KeyEvent.META_SHIFT_ON);
        waitFor("Keyboard draft", AccessibilityNodeInfo::isFocused);
    }

    private void pressHardwareKey(int code, int modifiers) {
        long down = SystemClock.uptimeMillis();
        for (int action : new int[] { KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP }) {
            KeyEvent event = new KeyEvent(down, SystemClock.uptimeMillis(), action, code, 0,
                    modifiers, KeyCharacterMap.VIRTUAL_KEYBOARD, 0, 0, InputDevice.SOURCE_KEYBOARD);
            require(automation.injectInputEvent(event, true), "could not inject key " + code);
        }
    }

    private void verifyEmbeddedWindows() {
        waitFor("Workspace A", AccessibilityNodeInfo::isVisibleToUser);
        click(waitFor("Open window B", AccessibilityNodeInfo::isClickable));
        int windowB = waitFor("Workspace B", AccessibilityNodeInfo::isVisibleToUser).getWindowId();
        int windowA = waitFor("Workspace A", AccessibilityNodeInfo::isVisibleToUser).getWindowId();
        require(windowA != windowB, "Both workspace roots must be visible in separate Android windows");

        // Capture the connection after split-screen setup can no longer recreate the activity.
        tapWindowNode(waitFor("A input", AccessibilityNodeInfo::isEditable));
        waitFor("A input", AccessibilityNodeInfo::isFocused);
        click(waitFor("Commit A draft", AccessibilityNodeInfo::isClickable));
        hideWorkspaceKeyboard();
        waitFor("A draft: [alpha]", node -> true);
        click(waitFor("Increment A", AccessibilityNodeInfo::isClickable));
        waitFor("A count: 1", node -> true);
        waitFor("B count: 0", node -> true);
        waitFor("B draft: []", node -> true);

        hideWorkspaceKeyboard();
        tapWindowNode(waitFor("B input", AccessibilityNodeInfo::isEditable));
        waitFor("B input", AccessibilityNodeInfo::isFocused);
        click(waitFor("Commit B draft", AccessibilityNodeInfo::isClickable));
        hideWorkspaceKeyboard();
        waitFor("B draft: [beta]", node -> true);
        click(waitFor("Increment B", AccessibilityNodeInfo::isClickable));
        click(waitFor("Increment B", AccessibilityNodeInfo::isClickable));
        waitFor("B count: 2", node -> true);

        hideWorkspaceKeyboard();
        tapWindowNode(waitFor("A input", AccessibilityNodeInfo::isEditable));
        waitFor("A input", AccessibilityNodeInfo::isFocused);
        waitFor("A draft: [alpha]", node -> true);
        waitFor("A count: 1", node -> true);
        click(waitFor("Commit A draft", AccessibilityNodeInfo::isClickable));
        waitFor("A previous editor retired", node -> true);
        click(waitFor("Increment A", AccessibilityNodeInfo::isClickable));
        waitFor("A count: 2", node -> true);

        hideWorkspaceKeyboard();
        tapWindowNode(waitFor("B input", AccessibilityNodeInfo::isEditable));
        waitFor("B input", AccessibilityNodeInfo::isFocused);
        waitFor("B count: 2", node -> true);
        waitFor("B draft: [beta]", node -> true);
    }

    private boolean hasInputMethodWindow() {
        return automation.getWindows().stream().anyMatch(
                window -> window.getType() == AccessibilityWindowInfo.TYPE_INPUT_METHOD);
    }

    private void verifyNativeFileDrop() {
        String target = "dev.xrack.file_drop";
        String source = "dev.xrack.sdk.consumer";
        String[] starts = {"Drag two documents", "Drag mixed batch", "Drag two documents"};
        String[] ends = {"Batches: 0", "Drop text files", "Drop text files"};
        for (int trial = 0; trial < starts.length; trial++) {
            dragFiles(source, starts[trial], ends[trial], 120);
            if (trial < 2) SystemClock.sleep(300);
            waitForWindowNode(target, trial == 2 ? "Batches: 1" : "Batches: 0");
        }
        waitForWindowNode(target, "巡检.TXT: first | next.md: second");
    }

    private void dragFiles(String source, String start, String end, long holdMillis) {
        Rect origin = bounds(waitForWindowNode(source, start));
        Rect destination = bounds(waitForWindowNode("dev.xrack.file_drop", end));
        require(!Rect.intersects(origin, destination), "source and receiver overlap");
        PointF from = pointIn(origin, 0.5f, 0.5f);
        PointF to = pointIn(destination, 0.5f, 0.5f);
        long down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 0, from);
        SystemClock.sleep(holdMillis);
        for (int step = 1; step <= 32; step++) {
            float progress = step / 32f;
            touch(down, MotionEvent.ACTION_MOVE, 0, new PointF(
                    from.x + (to.x - from.x) * progress,
                    from.y + (to.y - from.y) * progress));
        }
        touch(down, MotionEvent.ACTION_UP, 0, to);
    }

    private AccessibilityNodeInfo waitForWindowNode(String owner, String label) {
        long deadline = SystemClock.uptimeMillis() + 15_000;
        do {
            for (AccessibilityWindowInfo window : automation.getWindows()) {
                AccessibilityNodeInfo node = findInWindow(window.getRoot(), owner, label, candidate -> true);
                if (node != null && !screenBounds(node).isEmpty()) return node;
            }
            SystemClock.sleep(120);
        } while (SystemClock.uptimeMillis() < deadline);
        throw new AssertionError("Could not locate " + owner + " view with label " + label);
    }

    private void hideWorkspaceKeyboard() {
        if (!hasInputMethodWindow()) return;
        require(automation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK), "could not hide the split keyboard");
        long deadline = SystemClock.uptimeMillis() + 8_000;
        while (hasInputMethodWindow() && SystemClock.uptimeMillis() < deadline) SystemClock.sleep(50);
        require(!hasInputMethodWindow(), "keyboard still covers the next workspace");
    }

    private void tapWindowNode(AccessibilityNodeInfo node) {
        PointF point = pointIn(bounds(node), 0.5f, 0.5f);
        long down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 0, point);
        touch(down, MotionEvent.ACTION_UP, 0, point);
    }

    private void verifyEmbeddedRestoration() {
        waitFor("Fresh Android activity", node -> true);
        click(waitFor("Prepare draft", AccessibilityNodeInfo::isClickable));
        waitFor("Restoration details", node -> true);
        waitFor("Transient: 1", node -> true);
        click(waitFor("Recreate Android activity", AccessibilityNodeInfo::isClickable));
        waitFor("Android activity restored", node -> true);
        waitFor("Draft: [草稿🚀]", node -> true);
        waitFor("Saved count: 17", node -> true);
        waitFor("Transient: 0", node -> true);
        waitFor("Orders: 1", node -> true);
        waitFor("Restoration details", node -> true);
        require(automation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK), "could not pop the restored route");
        waitFor("Restoration home", node -> true);
    }

    private void verifyEmbeddedBack() {
        click(waitFor("Open details", AccessibilityNodeInfo::isClickable));
        waitFor("Navigation details", node -> true);
        click(waitFor("Open notice", AccessibilityNodeInfo::isClickable));
        waitFor("Close notice", AccessibilityNodeInfo::isClickable);
        require(automation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK), "could not dispatch modal Back");
        waitFor("Navigation details", node -> true);
        waitFor("Leave attempts: 0", node -> true);
        require(automation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK), "could not dispatch guarded Back");
        waitFor("Leave attempts: 1", node -> true);
        click(waitFor("Allow leaving", AccessibilityNodeInfo::isClickable));
        waitFor("Ready to leave", AccessibilityNodeInfo::isClickable);
        require(automation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK), "could not pop the XRack page");
        waitFor("Navigation home", node -> true);
        waitFor("Leave attempts: 2", node -> true);
        require(automation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK), "could not dispatch root Back");
        long deadline = SystemClock.uptimeMillis() + 5_000;
        do {
            AccessibilityNodeInfo root = automation.getRootInActiveWindow();
            if (root != null && root.getPackageName() != null && !packageName.contentEquals(root.getPackageName())) {
                return;
            }
            SystemClock.sleep(50);
        } while (SystemClock.uptimeMillis() < deadline);
        throw new AssertionError("Back at the XRack root did not return control to Android");
    }

    private Bitmap screenPixels() {
        Bitmap capture = automation.takeScreenshot();
        require(capture != null, "Could not inspect the text surface");
        if (capture.getConfig() != Bitmap.Config.HARDWARE) return capture;
        try {
            return capture.copy(Bitmap.Config.ARGB_8888, false);
        } finally {
            capture.recycle();
        }
    }

    private void verifyRocket(String field, int start, int end, boolean marked) {
        // The rocket is in the middle of the mark and at the end of the commit.
        // The underline, insertion handle and focus ring all use the same blue.
        Rect area = bounds(waitFor(field, AccessibilityNodeInfo::isFocused));
        area.inset(0, area.height() / 8);
        area.left = start + (marked ? 1 : 2) * (end - start) / 3;
        area.right = marked ? end - (end - start) / 3 : end;
        require(!area.isEmpty(), "Missing emoji advance");
        long deadline = SystemClock.uptimeMillis() + 3_000;
        do {
            Bitmap image = screenPixels();
            try {
                int[] row = new int[area.width()];
                int ink = 0;
                for (int y = area.top; y < area.bottom; y++) {
                    image.getPixels(row, 0, row.length, area.left, y, row.length, 1);
                    for (int color : row) {
                        int r = Color.red(color), g = Color.green(color), b = Color.blue(color);
                        // Look for the warm flame pixels of the AOSP emoji glyph.
                        if (r > 145 && r - b > 35 && r - g > 20 && ++ink >= 8) return;
                    }
                }
            } finally {
                image.recycle();
            }
            SystemClock.sleep(120);
        } while (SystemClock.uptimeMillis() < deadline);
        throw new AssertionError("Missing rocket pixels in " + (marked ? "preedit " : "commit ") + area);
    }

    // Read the actual handle in the lower half of the source editor. Guessing
    // its x position from the window width breaks with larger fallback fonts.
    private PointF trailingHandle(Rect source) {
        Bitmap image = screenPixels();
        try {
            require(source.intersect(0, 0, image.getWidth(), image.getHeight()), "Editor is off screen");
            int longest = 0;
            PointF center = new PointF();
            int[] row = new int[source.width()];
            for (int y = source.centerY(); y < source.bottom; y++) {
                image.getPixels(row, 0, row.length, source.left, y, row.length, 1);
                int run = 0;
                for (int i = 0; i < row.length; i++) {
                    int pixel = row[i];
                    if (Math.abs(Color.red(pixel) - 0x12) <= 5
                            && Math.abs(Color.green(pixel) - 0x6d) <= 5
                            && Math.abs(Color.blue(pixel) - 0x98) <= 5) {
                        if (++run > longest) {
                            longest = run;
                            center.set(source.left + i - run / 2, y);
                        }
                    } else {
                        run = 0;
                    }
                }
            }
            require(longest >= Math.max(3, source.height() / 8), "No trailing selection handle");
            return center;
        } finally {
            image.recycle();
        }
    }

    private void verifyEmbeddedSelectionDrag() {
        holdEditor("Menu source");
        waitFor("Cut", AccessibilityNodeInfo::isClickable);
        Rect source = bounds(waitFor("Menu source", AccessibilityNodeInfo::isFocused));
        PointF knob = trailingHandle(source);
        PointF expanded = new PointF(source.centerX(), knob.y);
        long down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 0, knob);
        for (int step = 1; step <= 12; step++) {
            float x = knob.x + (expanded.x - knob.x) * step / 12.0f;
            touch(down, MotionEvent.ACTION_MOVE, 0, new PointF(x, knob.y));
        }
        touch(down, MotionEvent.ACTION_UP, 0, expanded);
        click(waitFor("Cut", AccessibilityNodeInfo::isClickable));
        waitFor("Source: []", node -> true);

        holdEditor("Paste destination");
        click(waitFor("Paste", AccessibilityNodeInfo::isClickable));
        waitFor("Pasted: [alpha beta]", node -> true);
        holdEditor("Rich paste destination");
        click(waitFor("Paste", AccessibilityNodeInfo::isClickable));
        waitFor("Rich paste destination", node -> "alpha beta".equals(String.valueOf(node.getText())));
    }

    private void holdEditor(String label) {
        AccessibilityNodeInfo node = waitFor(label, AccessibilityNodeInfo::isEditable);
        node.performAction(AccessibilityNodeInfo.ACTION_FOCUS);
        waitFor(label, AccessibilityNodeInfo::isFocused);
        // A dismissing ActionMode still owns its touch region during the exit
        // animation, even after the next field has reported accessibility focus.
        try {
            automation.waitForIdle(350, 5_000);
        } catch (TimeoutException error) {
            throw new AssertionError("Editor did not settle before holding " + label, error);
        }
        Rect bounds = bounds(waitFor(label, candidate -> candidate.isFocused() && !screenBounds(candidate).isEmpty()));
        PointF point = new PointF(bounds.left + bounds.height() * 0.5f, bounds.centerY());
        long down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 0, point);
        SystemClock.sleep(700);
        touch(down, MotionEvent.ACTION_UP, 0, point);
    }

    @SuppressWarnings("deprecation")
    private String verifyEmbeddedGeometry() {
        Rect top = bounds(waitFor("Safe top", node -> true));
        Rect bottom = bounds(waitFor("Safe bottom", node -> true));
        require(top.top > 25, "top anchor still overlaps Android's status bar: " + top);
        AccessibilityNodeInfo editor = waitFor("Geometry input", AccessibilityNodeInfo::isEditable);
        require(editor.performAction(AccessibilityNodeInfo.ACTION_FOCUS), "could not focus the geometry editor");
        waitFor("Safe bottom", node -> bounds(node).bottom < bottom.bottom - 120);
        waitFor("Geometry input", AccessibilityNodeInfo::isFocused);
        require(automation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK), "could not hide the keyboard");
        waitFor("Safe bottom", node -> Math.abs(bounds(node).bottom - bottom.bottom) <= 2);

        WindowManager windowManager = getContext().getSystemService(WindowManager.class);
        int original = windowManager.getDefaultDisplay().getRotation();
        boolean auto = Settings.System.getInt(getContext().getContentResolver(),
                Settings.System.ACCELEROMETER_ROTATION, 1) != 0;
        try {
            require(automation.setRotation(UiAutomation.ROTATION_FREEZE_90), "could not rotate Android");
            waitFor("Safe bottom", node -> bounds(node).right > bottom.right + 100);
            waitFor("Safe top", node -> bounds(node).top < bounds(node).bottom);
        } finally {
            automation.setRotation(original);
            if (auto) automation.setRotation(UiAutomation.ROTATION_UNFREEZE);
        }
        return "embedded geometry top=" + top.top + " bottom=" + bottom.bottom + " with keyboard and rotation";
    }

    private void touch(long down, int action, int flags, PointF... points) {
        MotionEvent.PointerProperties[] properties = new MotionEvent.PointerProperties[points.length];
        MotionEvent.PointerCoords[] coords = new MotionEvent.PointerCoords[points.length];
        for (int index = 0; index < points.length; index++) {
            properties[index] = new MotionEvent.PointerProperties();
            properties[index].id = index;
            properties[index].toolType = MotionEvent.TOOL_TYPE_FINGER;
            coords[index] = new MotionEvent.PointerCoords();
            coords[index].x = points[index].x;
            coords[index].y = points[index].y;
            coords[index].pressure = 1.0f;
            coords[index].size = 0.1f;
        }
        MotionEvent event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, points.length,
                properties, coords, 0, 0, 1.0f, 1.0f, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, flags);
        try {
            require(automation.injectInputEvent(event, true), "could not inject " + MotionEvent.actionToString(action));
        } finally {
            event.recycle();
        }
        SystemClock.sleep(16);
    }

    private static int pointerAction(int action) {
        return action | (1 << MotionEvent.ACTION_POINTER_INDEX_SHIFT);
    }

    private static Rect screenBounds(AccessibilityNodeInfo node) {
        Rect bounds = new Rect();
        node.getBoundsInScreen(bounds);
        return bounds;
    }

    private static Rect bounds(AccessibilityNodeInfo node) {
        Rect bounds = screenBounds(node);
        require(!bounds.isEmpty(), "missing bounds for gesture target");
        return bounds;
    }

    private static PointF pointIn(Rect bounds, float x, float y) {
        return new PointF(bounds.left + x * bounds.width(), bounds.top + y * bounds.height());
    }

    private void verifyTextTraversal() throws TimeoutException {
        click(waitFor("Open field notes", AccessibilityNodeInfo::isClickable));
        AccessibilityNodeInfo editor = waitFor("Inspection notes", AccessibilityNodeInfo::isEditable);
        String content = "e\u0301👩‍💻\nAlpha beta";
        Bundle text = new Bundle();
        text.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, content);
        require(editor.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, text), "The notes editor rejected Set text");
        editor = waitFor("Inspection notes", node -> content.contentEquals(node.getText()));
        int character = AccessibilityNodeInfo.MOVEMENT_GRANULARITY_CHARACTER;
        int word = AccessibilityNodeInfo.MOVEMENT_GRANULARITY_WORD;
        require(editor.getMovementGranularities() == (character | word), "The editor did not expose both text granularities");
        setSelection(editor, selection(0, 0), 0, 0, content.length());
        editor = waitFor("Inspection notes", node -> selectionIs(node, 0, 0));
        require(!editor.performAction(AccessibilityNodeInfo.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY, movement(character, false)),
                "Character traversal moved before the beginning of the document");
        traverse(editor, character, true, false, 0, 2, 2, 2);
        traverse(waitFor("Inspection notes", node -> selectionIs(node, 2, 2)), character, true, true, 2, 7, 2, 7);
        traverse(waitFor("Inspection notes", node -> selectionIs(node, 2, 7)), character, true, true, 7, 8, 2, 8);
        traverse(waitFor("Inspection notes", node -> selectionIs(node, 2, 8)), character, false, true, 7, 8, 2, 7);
        setSelection(waitFor("Inspection notes", node -> selectionIs(node, 2, 7)), selection(8, 8), 8, 8, content.length());
        traverse(waitFor("Inspection notes", node -> selectionIs(node, 8, 8)), word, true, false, 8, 13, 13, 13);
        traverse(waitFor("Inspection notes", node -> selectionIs(node, 13, 13)), word, true, true, 14, 18, 13, 18);
        editor = waitFor("Inspection notes", node -> selectionIs(node, 13, 18));
        require(!editor.performAction(AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY, movement(word, false)),
                "Word traversal moved past the end of the document");
        traverse(editor, word, false, true, 14, 18, 13, 14);

        click(waitFor("Read-only", node -> !node.isChecked() && node.isClickable()));
        AccessibilityNodeInfo readOnly = waitFor("Inspection notes", node -> !node.isEditable());
        setSelection(readOnly, selection(8, 8), 8, 8, content.length());
        traverse(waitFor("Inspection notes", node -> selectionIs(node, 8, 8)), word, true, false, 8, 13, 13, 13);
        waitFor("Inspection notes", node -> !node.isEditable() && content.contentEquals(node.getText()) && selectionIs(node, 13, 13));
    }

    private static Bundle movement(int granularity, boolean extend) {
        Bundle arguments = new Bundle();
        arguments.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_MOVEMENT_GRANULARITY_INT, granularity);
        arguments.putBoolean(AccessibilityNodeInfo.ACTION_ARGUMENT_EXTEND_SELECTION_BOOLEAN, extend);
        return arguments;
    }

    private void traverse(AccessibilityNodeInfo editor, int granularity, boolean forward,
            boolean extend, int start, int end, int anchor, int focus) throws TimeoutException {
        int action = forward ? AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY
                : AccessibilityNodeInfo.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY;
        AccessibilityEvent event = automation.executeAndWaitForEvent(
                () -> require(editor.performAction(action, movement(granularity, extend)), "Text traversal was rejected"),
                candidate -> candidate.getEventType() == AccessibilityEvent.TYPE_VIEW_TEXT_TRAVERSED_AT_MOVEMENT_GRANULARITY
                        && packageName.contentEquals(candidate.getPackageName())
                        && candidate.getAction() == action && candidate.getMovementGranularity() == granularity
                        && candidate.getFromIndex() == start && candidate.getToIndex() == end,
                35_000);
        require(event.getItemCount() == editor.getText().length(), "The traversal event reported the wrong UTF-16 length");
        waitFor("Inspection notes", node -> selectionIs(node, anchor, focus));
    }

    private void verifyTextSelection() throws TimeoutException {
        click(waitFor("Open field notes", AccessibilityNodeInfo::isClickable));
        AccessibilityNodeInfo editor = waitFor("Inspection notes", AccessibilityNodeInfo::isEditable);
        require(editor.isMultiLine(), "Inspection notes must expose a multiline editor");
        String content = "A你好🚰\nBZ";
        Bundle text = new Bundle();
        text.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, content);
        require(editor.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, text), "The notes editor rejected Set text");
        editor = waitFor("Inspection notes", node -> content.contentEquals(node.getText()));
        require(!editor.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, selection(4, 5)),
                "An offset splitting the emoji's surrogate pair was accepted");
        require(!editor.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, selection(0, 9)),
                "A selection outside the current text was accepted");
        setSelection(editor, selection(7, 1), 7, 1, content.length());
        setSelection(waitFor("Inspection notes", node -> selectionIs(node, 7, 1)), null, 1, 1, content.length());
        setSelection(waitFor("Inspection notes", node -> selectionIs(node, 1, 1)), selection(1, 7), 1, 7, content.length());
        perform(waitFor("Inspection notes", node -> hasAction(node, AccessibilityAction.ACTION_CUT)), AccessibilityAction.ACTION_CUT);
        waitFor("Inspection notes", node -> "AZ".contentEquals(node.getText()) && selectionIs(node, 1, 1));
        perform(waitFor("Inspection notes", node -> hasAction(node, AccessibilityAction.ACTION_PASTE)), AccessibilityAction.ACTION_PASTE);
        setSelection(waitFor("Inspection notes", node -> content.contentEquals(node.getText())),
                selection(1, 7), 1, 7, content.length());
        waitFor("Inspection notes", node -> selectionIs(node, 1, 7));

        long down = SystemClock.uptimeMillis();
        for (int action : new int[] {KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP}) {
            KeyEvent event = new KeyEvent(down, SystemClock.uptimeMillis(), action, KeyEvent.KEYCODE_DEL,
                    0, 0, KeyCharacterMap.VIRTUAL_KEYBOARD, 0, 0, InputDevice.SOURCE_KEYBOARD);
            require(automation.injectInputEvent(event, true), "Android rejected the Backspace event");
        }
        AccessibilityNodeInfo editable = waitFor("Inspection notes",
                node -> node.isEditable() && "AZ".contentEquals(node.getText()) && selectionIs(node, 1, 1));
        click(waitFor("Read-only", node -> !node.isChecked() && node.isClickable()));
        AccessibilityNodeInfo readOnly = waitFor("Inspection notes", node -> !node.isEditable());
        require(!readOnly.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, text), "Read-only notes accepted Set text");
        require(!editable.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, text),
                "The old editable node could still modify read-only notes");
        setSelection(readOnly, selection(0, 2), 0, 2, 2);
        readOnly = waitFor("Inspection notes", node -> "AZ".contentEquals(node.getText()) && selectionIs(node, 0, 2));
        reject(readOnly, AccessibilityAction.ACTION_CUT);
        reject(readOnly, AccessibilityAction.ACTION_PASTE);
        perform(readOnly, AccessibilityAction.ACTION_COPY);
        click(waitFor("Back to tasks", AccessibilityNodeInfo::isClickable));
        perform(waitFor("New task", AccessibilityNodeInfo::isEditable), AccessibilityAction.ACTION_FOCUS);
        waitFor("New task", AccessibilityNodeInfo::isFocused);
        require(!editable.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, text),
                "The hidden editable node could still receive Set text");
        require(!readOnly.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, selection(0, 0)),
                "The hidden notes node could still set the selection");
        require(!readOnly.performAction(AccessibilityNodeInfo.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY,
                        movement(AccessibilityNodeInfo.MOVEMENT_GRANULARITY_CHARACTER, false)),
                "The hidden notes node could still move the selection");
        perform(waitFor("New task", node -> hasAction(node, AccessibilityAction.ACTION_PASTE)), AccessibilityAction.ACTION_PASTE);
        waitFor("New task", node -> "AZ".contentEquals(node.getText()));
    }

    private void verifyPasswordClipboard() throws TimeoutException {
        click(waitFor("Open holds", AccessibilityNodeInfo::isClickable));
        click(waitFor("Open privacy", AccessibilityNodeInfo::isClickable));
        copyFromProbe("moss7");
        perform(waitFor("Test passphrase", AccessibilityNodeInfo::isPassword), AccessibilityAction.ACTION_FOCUS);
        perform(waitFor("Test passphrase", node -> hasAction(node, AccessibilityAction.ACTION_PASTE)), AccessibilityAction.ACTION_PASTE);
        waitFor("Bound match", node -> true);

        copyFromProbe("checkpad");
        perform(waitFor("Test passphrase", AccessibilityNodeInfo::isPassword), AccessibilityAction.ACTION_FOCUS);
        AccessibilityNodeInfo password = waitFor("Test passphrase", node -> node.isPassword() && node.isFocused());
        rejectTraversal(password);
        reject(password, AccessibilityAction.ACTION_COPY);
        reject(password, AccessibilityAction.ACTION_CUT);
        click(waitFor("Reveal value", AccessibilityNodeInfo::isClickable));
        waitFor("Mask value", AccessibilityNodeInfo::isClickable);
        perform(waitFor("Test passphrase", AccessibilityNodeInfo::isPassword), AccessibilityAction.ACTION_FOCUS);
        password = waitFor("Test passphrase", node -> node.isPassword() && node.isFocused());
        rejectTraversal(password);
        require(!"moss7".contentEquals(password.getText()), "The revealed password leaked through the accessibility node");
        reject(password, AccessibilityAction.ACTION_COPY);
        reject(password, AccessibilityAction.ACTION_CUT);
        waitFor("Bound match", node -> true);

        click(waitFor("Clear probe", AccessibilityNodeInfo::isClickable));
        waitFor("Probe empty", node -> true);
        perform(waitFor("Paste proof", AccessibilityNodeInfo::isEditable), AccessibilityAction.ACTION_FOCUS);
        perform(waitFor("Paste proof", node -> hasAction(node, AccessibilityAction.ACTION_PASTE)), AccessibilityAction.ACTION_PASTE);
        waitFor("Probe sentinel", node -> true);
    }

    private void copyFromProbe(String value) throws TimeoutException {
        AccessibilityNodeInfo probe = waitFor("Paste proof", AccessibilityNodeInfo::isEditable);
        if (!value.contentEquals(probe.getText())) {
            Bundle text = new Bundle();
            text.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, value);
            require(probe.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, text), "Clipboard probe rejected text");
        } else {
            perform(probe, AccessibilityAction.ACTION_FOCUS);
        }
        probe = waitFor("Paste proof", node -> node.isFocused() && value.contentEquals(node.getText()));
        setSelection(probe, selection(0, value.length()), 0, value.length(), value.length());
        perform(waitFor("Paste proof", node -> hasAction(node, AccessibilityAction.ACTION_COPY)), AccessibilityAction.ACTION_COPY);
    }

    private static boolean hasAction(AccessibilityNodeInfo node, AccessibilityAction action) {
        return node.getActionList().contains(action);
    }

    private static void rejectTraversal(AccessibilityNodeInfo password) {
        require(password.getMovementGranularities() == 0
                        && !password.performAction(AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY,
                                movement(AccessibilityNodeInfo.MOVEMENT_GRANULARITY_CHARACTER, false)),
                "The password exposed text traversal");
    }

    private static void perform(AccessibilityNodeInfo node, AccessibilityAction action) {
        require(node.performAction(action.getId()), "Action " + action.getId() + " was rejected for " + node);
    }

    private static void reject(AccessibilityNodeInfo node, AccessibilityAction action) {
        require(!hasAction(node, action) && !node.performAction(action.getId()),
                "Restricted action " + action.getId() + " was offered or accepted");
    }

    private void setSelection(AccessibilityNodeInfo editor, Bundle selection, int anchor, int focus, int length) throws TimeoutException {
        AccessibilityEvent event = automation.executeAndWaitForEvent(
                () -> require(editor.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, selection), "Set selection was rejected"),
                candidate -> candidate.getEventType() == AccessibilityEvent.TYPE_VIEW_TEXT_SELECTION_CHANGED
                        && packageName.contentEquals(candidate.getPackageName())
                        && candidate.getFromIndex() == anchor && candidate.getToIndex() == focus,
                35_000);
        require(event.getItemCount() == length, "The selection event did not report the UTF-16 length");
    }

    private static Bundle selection(int anchor, int focus) {
        Bundle arguments = new Bundle();
        arguments.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, anchor);
        arguments.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, focus);
        return arguments;
    }

    private static boolean selectionIs(AccessibilityNodeInfo node, int anchor, int focus) {
        return node.getTextSelectionStart() == anchor && node.getTextSelectionEnd() == focus;
    }

    private void verifyInventory() throws TimeoutException {
        AccessibilityNodeInfo table = waitFor("Inventory table", node -> collectionIs(node, 9, 4));
        require(table.getCollectionInfo().getSelectionMode() == AccessibilityNodeInfo.CollectionInfo.SELECTION_MODE_MULTIPLE,
                "The inventory table must expose multiple selection");
        AccessibilityNodeInfo pump = waitFor("Pump", node -> itemIs(node, 0, 0));
        require(pump.performAction(AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS), "Pump rejected accessibility focus");
        waitFor("Pump", AccessibilityNodeInfo::isAccessibilityFocused);
        scroll(table, AccessibilityAction.ACTION_SCROLL_DOWN, true);
        waitFor("Filter", node -> itemIs(node, 4, 0));
        require(find("Pump", node -> itemIs(node, 0, 0)) == null, "The first cell is still exposed after scrolling out of view");
        require(!pump.performAction(AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS), "An offscreen cell accepted a stale focus action");

        scroll(waitFor("Inventory table", node -> collectionIs(node, 9, 4)), AccessibilityAction.ACTION_SCROLL_UP, true);
        waitFor("Pump", node -> itemIs(node, 0, 0) && !node.isAccessibilityFocused());
        scroll(waitFor("Inventory table", node -> collectionIs(node, 9, 4)), AccessibilityAction.ACTION_SCROLL_RIGHT, false);
        waitFor("Ready", node -> itemIs(node, 0, 3));
        waitFor("Pump", node -> itemIs(node, 0, 0));

        click(waitFor("Open log", AccessibilityNodeInfo::isClickable));
        waitFor("Inspection entries", node -> collectionIs(node, 12, 1));
        waitFor("Intake 4", AccessibilityNodeInfo::isHeading);
        click(waitFor("Insert intake", AccessibilityNodeInfo::isClickable));
        AccessibilityNodeInfo log = waitFor("Inspection entries", node -> collectionIs(node, 13, 1));
        waitFor("Bracket intake", node -> inItem(node, 1, 0));
        waitFor("Scrolls 0", node -> true);
        require(find("Rush intake", node -> true) == null, "Inserting a record moved the current scroll anchor");
        scroll(log, AccessibilityAction.ACTION_SCROLL_UP, true);
        waitFor("Rush intake", node -> inItem(node, 0, 0));
        require(automation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK), "Android rejected the Back action");

        click(waitFor("Open catalog", AccessibilityNodeInfo::isClickable));
        AccessibilityNodeInfo grid = waitFor("Inventory parts", node -> collectionIs(node, 7, 2));
        require("android.widget.GridView".contentEquals(grid.getClassName()), "The parts catalog must expose a GridView role");
        waitFor("Valve", node -> itemIs(node, 0, 1));
        AccessibilityNodeInfo pin = waitFor("Pin Valve", AccessibilityNodeInfo::isClickable);
        scroll(grid, AccessibilityAction.ACTION_SCROLL_DOWN, true);
        require(find("Pin Valve", node -> true) == null, "The grid still exposes an offscreen delegate");
        require(!pin.performAction(AccessibilityNodeInfo.ACTION_CLICK), "A recycled delegate accepted a stale click");

        require(automation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK), "Android rejected Back from the catalog");
        verifyDirectory();
    }

    private void verifyDirectory() throws TimeoutException {
        click(waitFor("Open directory", AccessibilityNodeInfo::isClickable));
        AccessibilityNodeInfo tree = waitFor("Inspection folders", node -> collectionIs(node, 2, 1));
        require(tree.getCollectionInfo().isHierarchical(), "The directory did not expose a hierarchical collection");
        require(tree.getCollectionInfo().getSelectionMode() == AccessibilityNodeInfo.CollectionInfo.SELECTION_MODE_MULTIPLE,
                "The directory did not expose multiple selection");

        AccessibilityNodeInfo workshop = waitFor("Workshop", node -> itemIs(node, 0, 0)
                && hasAction(node, AccessibilityAction.ACTION_EXPAND));
        CharSequence collapsed = workshop.getStateDescription();
        require(collapsed != null && collapsed.length() > 0, "The collapsed folder did not describe its state");
        require(find("Pump check", node -> true) == null, "A collapsed folder exposed its grandchild");
        changeExpansion(workshop, "Workshop", true);
        AccessibilityNodeInfo expanded = waitFor("Workshop", node -> hasAction(node, AccessibilityAction.ACTION_COLLAPSE));
        require(expanded.getStateDescription() != null && !collapsed.toString().contentEquals(expanded.getStateDescription()),
                "Expanding the folder did not update its state description");
        reject(expanded, AccessibilityAction.ACTION_EXPAND);
        require(!workshop.performAction(AccessibilityNodeInfo.ACTION_EXPAND), "An outdated folder node accepted Expand again");
        waitFor("Inspection folders", node -> collectionIs(node, 3, 1));
        changeExpansion(waitFor("Reports", node -> hasAction(node, AccessibilityAction.ACTION_EXPAND)), "Reports", true);
        waitFor("Inspection folders", node -> collectionIs(node, 5, 1));
        AccessibilityNodeInfo pump = waitFor("Pump check", node -> itemIs(node, 2, 0) && node.isClickable());
        click(pump);
        waitFor("Selected 21", node -> true);
        waitFor("Pump check", node -> itemIs(node, 2, 0) && node.isSelected());

        changeExpansion(waitFor("Workshop", node -> hasAction(node, AccessibilityAction.ACTION_COLLAPSE)), "Workshop", false);
        waitFor("Inspection folders", node -> collectionIs(node, 2, 1));
        waitFor("Cursor 10", node -> true);
        waitFor("Selected 21", node -> true);
        require(find("Pump check", node -> true) == null, "The collapsed folder still exposed its grandchild");
        require(!pump.performAction(AccessibilityNodeInfo.ACTION_CLICK), "The hidden child accepted a stale click");

        changeExpansion(waitFor("Workshop", node -> hasAction(node, AccessibilityAction.ACTION_EXPAND)), "Workshop", true);
        waitFor("Pump check", node -> itemIs(node, 2, 0) && node.isSelected());
        waitFor("Expanded 3", node -> true);
        waitFor("Collapsed 1", node -> true);

        AccessibilityNodeInfo archive = waitFor("Archive", node -> hasAction(node, AccessibilityAction.ACTION_EXPAND));
        click(waitFor("Find old notes", AccessibilityNodeInfo::isClickable));
        waitFor("Old notes", node -> itemIs(node, 1, 0));
        AccessibilityNodeInfo matched = waitFor("Archive", node -> itemIs(node, 0, 0));
        reject(matched, AccessibilityAction.ACTION_EXPAND);
        reject(matched, AccessibilityAction.ACTION_COLLAPSE);
        require(!archive.performAction(AccessibilityNodeInfo.ACTION_EXPAND), "A pre-filter node expanded a search result");
        waitFor("Selected 21", node -> true);
        click(waitFor("Show all", AccessibilityNodeInfo::isClickable));
        waitFor("Archive", node -> hasAction(node, AccessibilityAction.ACTION_EXPAND));
        waitFor("Expanded 3", node -> true);
    }

    private void changeExpansion(AccessibilityNodeInfo node, String label, boolean expand) throws TimeoutException {
        AccessibilityAction action = expand ? AccessibilityAction.ACTION_EXPAND : AccessibilityAction.ACTION_COLLAPSE;
        automation.executeAndWaitForEvent(
                () -> perform(node, action),
                event -> event.getEventType() == AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED
                        && packageName.contentEquals(event.getPackageName())
                        && (event.getContentChangeTypes() & AccessibilityEvent.CONTENT_CHANGE_TYPE_STATE_DESCRIPTION) != 0
                        && label.equals(String.valueOf(event.getContentDescription())),
                35_000);
    }

    private static boolean collectionIs(AccessibilityNodeInfo node, int rows, int columns) {
        AccessibilityNodeInfo.CollectionInfo info = node.getCollectionInfo();
        return info != null && info.getRowCount() == rows && info.getColumnCount() == columns;
    }

    private static boolean itemIs(AccessibilityNodeInfo node, int row, int column) {
        AccessibilityNodeInfo.CollectionItemInfo info = node.getCollectionItemInfo();
        return info != null && info.getRowIndex() == row && info.getColumnIndex() == column;
    }

    private static boolean inItem(AccessibilityNodeInfo node, int row, int column) {
        for (AccessibilityNodeInfo item = node; item != null; item = item.getParent()) {
            if (itemIs(item, row, column)) { return true; }
        }
        return false;
    }

    private void scroll(AccessibilityNodeInfo node, AccessibilityAction action, boolean vertical) throws TimeoutException {
        AccessibilityEvent event = automation.executeAndWaitForEvent(
                () -> require(node.performAction(action.getId()), "Scroll action was rejected for " + node.getText()),
                candidate -> candidate.getEventType() == AccessibilityEvent.TYPE_VIEW_SCROLLED
                        && packageName.contentEquals(candidate.getPackageName())
                        && (vertical ? candidate.getScrollDeltaY() != 0 : candidate.getScrollDeltaX() != 0),
                35_000);
        int offset = vertical ? event.getScrollY() : event.getScrollX();
        int maximum = vertical ? event.getMaxScrollY() : event.getMaxScrollX();
        require(maximum > 0 && offset >= 0 && offset <= maximum, "Scroll event did not publish valid bounds");
    }

    private void verify() throws TimeoutException {
        AccessibilityNodeInfo mute = waitFor("Mute", node -> node.isCheckable() && !node.isChecked());
        require("android.widget.Switch".contentEquals(mute.getClassName()), "Mute must expose a Switch role");
        require(mute.performAction(AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS), "Mute rejected accessibility focus");
        waitFor("Mute", AccessibilityNodeInfo::isAccessibilityFocused);

        AccessibilityNodeInfo slider = waitFor("Volume control", node -> rangeIs(node, 25));
        require("android.widget.SeekBar".contentEquals(slider.getClassName()), "Volume must expose a SeekBar role");
        Bundle progress = new Bundle();
        progress.putFloat(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE, 65);
        int setProgress = AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS.getId();
        require(slider.performAction(setProgress, progress), "The enabled slider rejected Set progress");
        waitFor("Volume 65", node -> true);
        waitFor("Volume control", node -> rangeIs(node, 65));

        click(waitFor("Mute", node -> !node.isChecked()));
        waitFor("Mute", AccessibilityNodeInfo::isChecked);
        AccessibilityNodeInfo disabled = waitFor("Volume control", node -> !node.isEnabled());
        progress.putFloat(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE, 10);
        require(!disabled.performAction(setProgress, progress), "The disabled slider accepted Set progress");
        waitFor("Volume 65", node -> true);
        click(waitFor("Mute", AccessibilityNodeInfo::isChecked));
        waitFor("Volume control", AccessibilityNodeInfo::isEnabled);

        AccessibilityNodeInfo background = waitFor("Background 0", AccessibilityNodeInfo::isClickable);
        click(waitFor("Open dialog", AccessibilityNodeInfo::isClickable));
        AccessibilityNodeInfo apply = waitFor("Apply", AccessibilityNodeInfo::isClickable);
        require(find("Background 0", node -> true) == null, "The modal tree exposes the background button");
        require(!background.performAction(AccessibilityNodeInfo.ACTION_CLICK), "A stale background node accepted a click");
        require(apply.performAction(AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS), "Apply rejected accessibility focus");
        click(waitFor("Apply", AccessibilityNodeInfo::isAccessibilityFocused));
        waitFor("Accepted 1", node -> true);
        waitFor("Background 0", AccessibilityNodeInfo::isClickable);
        require(find("Apply", node -> true) == null, "The dismissed dialog is still present");

        click(waitFor("Open profile", AccessibilityNodeInfo::isClickable));
        changeExpansion(waitFor("Advanced target", node -> hasAction(node, AccessibilityAction.ACTION_EXPAND)),
                "Advanced target", true);
        AccessibilityNodeInfo editor = waitFor("Server target", AccessibilityNodeInfo::isEditable);
        Bundle text = new Bundle();
        text.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, "inspection.local");
        require(editor.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, text), "The editor rejected Set text");
        waitFor("Draft inspection.local", node -> true);
        require(waitFor("Server target", AccessibilityNodeInfo::isEditable).performAction(AccessibilityNodeInfo.ACTION_FOCUS),
                "The editor rejected input focus");
        waitFor("Server target", AccessibilityNodeInfo::isFocused);
        changeExpansion(waitFor("Advanced target", node -> hasAction(node, AccessibilityAction.ACTION_COLLAPSE)),
                "Advanced target", false);
        waitFor("Advanced target", node -> hasAction(node, AccessibilityAction.ACTION_EXPAND));
        require(find("Server target", node -> true) == null, "The collapsed expander still exposed its editor");
        waitFor("Draft inspection.local", node -> true);
        changeExpansion(waitFor("Advanced target", node -> hasAction(node, AccessibilityAction.ACTION_EXPAND)),
                "Advanced target", true);
        waitFor("Server target", node -> "inspection.local".contentEquals(node.getText()));
        AccessibilityNodeInfo openHeader = waitFor("Advanced target", node -> hasAction(node, AccessibilityAction.ACTION_COLLAPSE));
        click(waitFor("Disable delivery", AccessibilityNodeInfo::isClickable));
        AccessibilityNodeInfo disabledHeader = waitFor("Advanced target", node -> !node.isEnabled()
                && "android.widget.Button".contentEquals(node.getClassName()));
        require(openHeader.getStateDescription() != null
                        && openHeader.getStateDescription().toString().contentEquals(disabledHeader.getStateDescription()),
                "Disabling the group lost the expander's state description");
        reject(disabledHeader, AccessibilityAction.ACTION_COLLAPSE);
        require(!openHeader.performAction(AccessibilityNodeInfo.ACTION_COLLAPSE), "A disabled expander accepted a stale collapse");
    }

    private static boolean rangeIs(AccessibilityNodeInfo node, int value) {
        AccessibilityNodeInfo.RangeInfo range = node.getRangeInfo();
        return range != null && range.getMin() == 0 && range.getMax() == 100 && range.getCurrent() == value;
    }

    private static void click(AccessibilityNodeInfo node) {
        require(node.performAction(AccessibilityNodeInfo.ACTION_CLICK), "Accessibility click was rejected for " + node.getText());
    }

    private AccessibilityNodeInfo waitFor(String label, Predicate<AccessibilityNodeInfo> state) {
        long deadline = SystemClock.uptimeMillis() + 35_000;
        do {
            AccessibilityNodeInfo node = find(label, state);
            if (node != null) { return node; }
            SystemClock.sleep(120);
        } while (SystemClock.uptimeMillis() < deadline);
        throw new AssertionError("Timed out waiting for " + label + " and its expected state. Last node: "
                + find(label, node -> true));
    }

    private AccessibilityNodeInfo find(String label, Predicate<AccessibilityNodeInfo> state) {
        AccessibilityNodeInfo match = findInWindow(automation.getRootInActiveWindow(), label, state);
        if (match != null || !("embedded-edit-menu".equals(scenario) || "embedded-selection".equals(scenario)
                || "embedded-windows".equals(scenario) || "standalone-accessibility-ime".equals(scenario)
                || "embedded-prediction".equals(scenario) || "standalone-prediction".equals(scenario))) return match;
        // Android's floating ActionMode has a separate window from the focused editor.
        for (AccessibilityWindowInfo window : automation.getWindows()) {
            match = findInWindow(window.getRoot(), label, state);
            if (match != null) return match;
        }
        return null;
    }

    private AccessibilityNodeInfo findInWindow(AccessibilityNodeInfo root, String label,
                                               Predicate<AccessibilityNodeInfo> state) {
        return findInWindow(root, packageName, label, state);
    }

    private AccessibilityNodeInfo findInWindow(AccessibilityNodeInfo root, String owner, String label,
                                               Predicate<AccessibilityNodeInfo> state) {
        if (root == null || !owner.equals(String.valueOf(root.getPackageName()))) { return null; }
        ArrayDeque<AccessibilityNodeInfo> pending = new ArrayDeque<>();
        pending.add(root);
        while (!pending.isEmpty()) {
            AccessibilityNodeInfo node = pending.remove();
            if ((label.equals(String.valueOf(node.getText())) || label.equals(String.valueOf(node.getContentDescription())))
                    && state.test(node)) {
                return node;
            }
            for (int slot = 0; slot < node.getChildCount(); slot++) {
                AccessibilityNodeInfo child = node.getChild(slot);
                if (child != null) { pending.add(child); }
            }
        }
        return null;
    }

    private static void require(boolean condition, String message) {
        if (!condition) { throw new AssertionError(message); }
    }
}
