package dev.xrack.share_test;

import android.graphics.Color;
import android.graphics.drawable.ColorDrawable;
import android.inputmethodservice.InputMethodService;
import android.os.Build;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.CursorAnchorInfo;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;

/** Dedicated emulator fixture. Observe Android's cursor channel across processes.
 * Only accept commands while serving one of the two XRack test applications.
 */
public final class CursorProbeInputMethodService extends InputMethodService {
    private static final String MARK = "拼🚀音";
    private LinearLayout panel;
    private TextView marker;
    private Button toggle;
    private boolean floating;
    private boolean tracking;
    private InputConnection captured;

    private boolean fixture() {
        EditorInfo info = getCurrentInputEditorInfo();
        return info != null && ("dev.xrack.sdk.consumer".equals(info.packageName)
                || "dev.xrack.keyboard_scroll".equals(info.packageName));
    }

    @Override public boolean onEvaluateFullscreenMode() { return false; }

    @Override public View onCreateInputView() {
        FrameLayout root = new FrameLayout(this);
        panel = new LinearLayout(this);
        panel.setOrientation(LinearLayout.VERTICAL);
        panel.setBackgroundColor(0xfff1f7fc);
        marker = new TextView(this);
        marker.setTextColor(Color.BLACK);
        marker.setGravity(Gravity.CENTER);
        marker.setText("Cursor probe");
        marker.setSingleLine(true);
        panel.addView(marker);
        LinearLayout first = new LinearLayout(this);
        panel.addView(first);
        key(first, "Watch", this::watch);
        key(first, "Mark", input -> input.setComposingText(MARK, 1));
        key(first, "Predict", input -> {
            int beforeLast = "dev.xrack.keyboard_scroll".equals(getCurrentInputEditorInfo().packageName) ? 8 : 3;
            input.setSelection(beforeLast, beforeLast);
        });
        LinearLayout second = new LinearLayout(this);
        panel.addView(second);
        key(second, "Commit", input -> input.commitText("你好🚀", 1));
        key(second, "Retired", input -> {
            if (captured != null) {
                InputConnection old = captured;
                captured = null;
                old.commitText("stale", 1);
                marker.setText("Retired attempt sent");
            }
        });
        toggle = key(second, "Float", input -> position(!floating));
        root.addView(panel);
        position(false);
        return root;
    }

    private interface Command { void run(InputConnection input); }

    private Button key(LinearLayout row, String title, Command action) {
        Button key = new Button(this);
        key.setAllCaps(false);
        key.setText(title);
        key.setOnClickListener(view -> {
            InputConnection input = getCurrentInputConnection();
            if (fixture() && input != null) action.run(input);
        });
        row.addView(key, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1));
        return key;
    }

    private void position(boolean detached) {
        floating = detached;
        int width = detached ? Math.round(getMaxWidth() * 0.73f) : ViewGroup.LayoutParams.MATCH_PARENT;
        FrameLayout.LayoutParams params = new FrameLayout.LayoutParams(
                width, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP | Gravity.END);
        params.bottomMargin = Math.round((detached ? 124 : 42) * getResources().getDisplayMetrics().density);
        panel.setLayoutParams(params);
        toggle.setText(detached ? "Dock" : "Float");
        getWindow().getWindow().setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
    }

    @Override public void onComputeInsets(Insets result) {
        super.onComputeInsets(result);
        if (!floating || panel == null) return;
        int[] origin = new int[2];
        panel.getLocationInWindow(origin);
        int bottom = getWindow().getWindow().getDecorView().getHeight();
        result.contentTopInsets = bottom;
        result.visibleTopInsets = bottom;
        result.touchableInsets = Insets.TOUCHABLE_INSETS_REGION;
        result.touchableRegion.set(origin[0], origin[1],
                origin[0] + panel.getWidth(), origin[1] + panel.getHeight());
    }

    @Override public void onStartInput(EditorInfo info, boolean restarting) {
        super.onStartInput(info, restarting);
        tracking = false;
        if (!fixture()) captured = null;
        if (marker != null) {
            marker.setContentDescription(null);
            marker.setText("Cursor probe");
        }
    }

    private void watch(InputConnection input) {
        captured = input;
        int mode = InputConnection.CURSOR_UPDATE_IMMEDIATE | InputConnection.CURSOR_UPDATE_MONITOR;
        tracking = Build.VERSION.SDK_INT >= 33
                ? input.requestCursorUpdates(mode, InputConnection.CURSOR_UPDATE_FILTER_INSERTION_MARKER)
                : input.requestCursorUpdates(mode);
        if (!tracking) marker.setText("Cursor request declined");
    }

    @Override public void onUpdateCursorAnchorInfo(CursorAnchorInfo info) {
        super.onUpdateCursorAnchorInfo(info);
        if (!tracking || !fixture() || info == null || marker == null) return;
        float x = info.getInsertionMarkerHorizontal();
        float[] line = {x, info.getInsertionMarkerTop(), x, info.getInsertionMarkerBottom()};
        info.getMatrix().mapPoints(line);
        if ((info.getInsertionMarkerFlags() & CursorAnchorInfo.FLAG_HAS_VISIBLE_REGION) == 0
                || !Float.isFinite(line[0]) || !Float.isFinite(line[1]) || !(line[3] > line[1])) {
            marker.setContentDescription(null);
            marker.setText("No visible cursor");
            return;
        }
        CharSequence marked = info.getComposingText();
        String kind = marked == null ? "none" : MARK.contentEquals(marked) ? "mixed" : "other";
        // No document or composing text leaves the IME.
        marker.setText(Math.round(line[0]) + " " + Math.round(line[1]) + " " + Math.round(line[3]));
        marker.setContentDescription("Caret " + info.getSelectionStart() + " " + info.getSelectionEnd()
                + " " + info.getComposingTextStart() + " " + kind);
    }
}
