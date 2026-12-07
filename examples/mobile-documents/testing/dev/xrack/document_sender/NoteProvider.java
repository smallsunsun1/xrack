package dev.xrack.document_sender;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileOutputStream;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.nio.charset.StandardCharsets;

public final class NoteProvider extends ContentProvider {
    static final String MIME_TYPE = "application/x-xrack-note";

    @Override public boolean onCreate() { return true; }
    @Override public String getType(Uri uri) { return MIME_TYPE; }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection, String[] args, String sort) {
        MatrixCursor cursor = new MatrixCursor(new String[]{OpenableColumns.DISPLAY_NAME});
        // Distinct documents with the same display name exercise per-file staging.
        cursor.addRow(new Object[]{"shared note.xrnote"});
        return cursor;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) throw new FileNotFoundException("Expected a read-only grant");
        String token = uri.getLastPathSegment();
        byte[] payload = switch (token == null ? "" : token) {
            case "first" -> "Hello once".getBytes(StandardCharsets.UTF_8);
            case "second" -> "收到第二份文档".getBytes(StandardCharsets.UTF_8);
            case "large" -> new byte[8192];
            default -> throw new FileNotFoundException("No note at that URI");
        };
        File file = new File(getContext().getCacheDir(), token + ".xrnote");
        try (FileOutputStream out = new FileOutputStream(file)) {
            out.write(payload);
        } catch (IOException error) {
            throw new FileNotFoundException(error.toString());
        }
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri uri, String selection, String[] args) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri uri, ContentValues values, String selection, String[] args) { throw new UnsupportedOperationException(); }
}
