package dev.xrack.share_test;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.BitmapFactory;
import android.net.Uri;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import android.view.Gravity;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.io.ByteArrayOutputStream;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;

public final class ShareReceiverActivity extends Activity {
    @Override
    public void onCreate(Bundle state) {
        super.onCreate(state);
        LinearLayout content = new LinearLayout(this);
        content.setOrientation(LinearLayout.VERTICAL);
        content.setPadding(24, 72, 24, 24);
        if (getIntent().getBooleanExtra("xrack-test-image-clipboard", false)) {
            content.setGravity(Gravity.CENTER_VERTICAL);
            Button paste = new Button(this);
            paste.setText("Read clipboard image");
            paste.setOnClickListener(view -> readClipboardImage(content));
            content.addView(paste);
            setContentView(content);
            return;
        }
        boolean files = Intent.ACTION_SEND_MULTIPLE.equals(getIntent().getAction());
        TextView heading = new TextView(this);
        heading.setText(files ? "Received files" : "Received note");
        heading.setTextSize(24);
        content.addView(heading);
        TextView type = new TextView(this);
        type.setText(getIntent().getType());
        content.addView(type);
        if (files) {
            Button read = new Button(this);
            read.setText("Read shared files");
            read.setOnClickListener(view -> {
                read.setEnabled(false);
                readSharedFiles(content);
            });
            content.addView(read);
        } else {
            addText(content, getIntent().getCharSequenceExtra(Intent.EXTRA_TEXT));
        }
        Button close = new Button(this);
        close.setText("Return to Pocket Tasks");
        close.setOnClickListener(view -> finish());
        content.addView(close);
        setContentView(content);
    }

    private void readClipboardImage(LinearLayout content) {
        ClipboardManager manager = getSystemService(ClipboardManager.class);
        ClipData clip = manager == null ? null : manager.getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0 || !clip.getDescription().hasMimeType("image/png")) {
            addText(content, "Expected a PNG clipboard item");
            return;
        }
        Uri image = clip.getItemAt(0).getUri();
        if (image == null || !"content".equals(image.getScheme())) {
            addText(content, "Expected a clipboard content URI");
            return;
        }
        try (InputStream input = getContentResolver().openInputStream(image)) {
            if (input == null) throw new IOException("Missing clipboard content stream");
            BitmapFactory.Options options = new BitmapFactory.Options();
            options.inJustDecodeBounds = true;
            BitmapFactory.decodeStream(input, null, options);
            addText(content, "Clipboard image received: " + options.outWidth + " x " + options.outHeight);
        } catch (IOException | SecurityException error) {
            addText(content, error.toString());
        }
    }

    @SuppressWarnings("deprecation")
    private void readSharedFiles(LinearLayout content) {
        ArrayList<Uri> uris = getIntent().getParcelableArrayListExtra(Intent.EXTRA_STREAM);
        if (uris == null || uris.size() != 2) {
            addText(content, "Expected two granted file URIs");
            return;
        }
        try {
            for (Uri uri : uris) {
                if (!"content".equals(uri.getScheme())) {
                    throw new IOException("Expected a content URI");
                }
                try (Cursor metadata = getContentResolver().query(uri,
                        new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE}, null, null, null);
                        InputStream input = getContentResolver().openInputStream(uri)) {
                    if (metadata == null || !metadata.moveToFirst() || input == null) {
                        throw new IOException("Missing file or metadata");
                    }
                    ByteArrayOutputStream bytes = new ByteArrayOutputStream();
                    byte[] buffer = new byte[4096];
                    int count;
                    while ((count = input.read(buffer)) != -1) { bytes.write(buffer, 0, count); }
                    if (bytes.size() != metadata.getLong(1)) { throw new IOException("Incorrect file size"); }
                    try (Cursor names = getContentResolver().query(uri,
                            new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
                        if (names == null || !names.moveToFirst() || names.getColumnCount() != 1
                                || !metadata.getString(0).equals(names.getString(0))) {
                            throw new IOException("Incorrect projection for the shared file name");
                        }
                    }
                    addText(content, metadata.getString(0));
                    addText(content, new String(bytes.toByteArray(), StandardCharsets.UTF_8));
                }
                try (ParcelFileDescriptor opened = getContentResolver().openFileDescriptor(uri, "rw")) {
                    if (opened != null) { throw new IOException("Received write access"); }
                } catch (SecurityException | FileNotFoundException expected) {
                    // Only the supplied URI may be read.
                }
                Uri sibling = uri.buildUpon().appendPath("ungranted").build();
                try (Cursor ignored = getContentResolver().query(sibling, null, null, null, null)) {
                    throw new IOException("An ungranted URI was accessible");
                } catch (SecurityException expected) {
                    // The grant must not cover a subtree.
                }
            }
            addText(content, "Two read-only files verified");
        } catch (IOException | SecurityException error) {
            addText(content, error.toString());
        }
    }

    private void addText(LinearLayout content, CharSequence value) {
        TextView text = new TextView(this);
        text.setText(value);
        text.setTextSize(20);
        content.addView(text);
    }
}
