package dev.xrack.document_sender;

import android.app.Activity;
import android.content.ClipData;
import android.content.ComponentName;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import java.util.ArrayList;

public final class SenderActivity extends Activity {
    @Override
    protected void onCreate(Bundle savedState) {
        super.onCreate(savedState);
        boolean embedded = getIntent().getBooleanExtra("embedded", false);
        boolean inbox = getIntent().getBooleanExtra("inbox", false);
        String scenario = getIntent().getStringExtra("scenario");
        String packageName = embedded ? "dev.xrack.sdk.consumer"
                : inbox ? "dev.xrack.mobile_share_inbox" : "dev.xrack.mobile_documents";
        String activity = embedded
                ? inbox ? "dev.xrack.sdk.consumer.ShareInboxActivity" : "dev.xrack.sdk.consumer.EmbeddedActivity"
                : "dev.xrack.platform.XRackActivity";
        Uri first = note("first");
        Intent outgoing;
        if ("text".equals(scenario)) {
            outgoing = new Intent(Intent.ACTION_SEND).setType("text/plain")
                    .putExtra(Intent.EXTRA_TEXT, "共享的链接 https://example.org");
        } else if ("mixed".equals(scenario) || "mixed-overflow".equals(scenario)) {
            String message = "mixed".equals(scenario) ? "共享说明" : "x".repeat(4096);
            ClipData clip = ClipData.newUri(getContentResolver(), "XRack note", first);
            clip.addItem(new ClipData.Item(message));
            outgoing = new Intent(Intent.ACTION_SEND).setType(NoteProvider.MIME_TYPE)
                    .putExtra(Intent.EXTRA_STREAM, first).putExtra(Intent.EXTRA_TEXT, message);
            outgoing.setClipData(clip);
        } else if ("multiple".equals(scenario) || "overflow".equals(scenario)) {
            Uri second = note("overflow".equals(scenario) ? "large" : "second");
            ClipData clip = ClipData.newUri(getContentResolver(), "XRack notes", first);
            clip.addItem(new ClipData.Item(second));
            ArrayList<Uri> streams = new ArrayList<>();
            streams.add(first);
            streams.add(second);
            outgoing = new Intent(Intent.ACTION_SEND_MULTIPLE).setType(NoteProvider.MIME_TYPE);
            outgoing.putParcelableArrayListExtra(Intent.EXTRA_STREAM, streams);
            outgoing.setClipData(clip);
        } else {
            outgoing = new Intent(Intent.ACTION_VIEW).setDataAndType(first, NoteProvider.MIME_TYPE);
        }
        outgoing.setComponent(new ComponentName(packageName, activity));
        outgoing.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK
                | Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        if (embedded && !inbox) outgoing.putExtra("xrack-documents", true);
        startActivity(outgoing);
        finish();
    }

    private static Uri note(String token) {
        return Uri.parse("content://dev.xrack.document_sender.notes/" + token);
    }
}
