package dev.xrack.contact_seed;

import android.app.Activity;
import android.content.ContentProviderOperation;
import android.database.Cursor;
import android.os.Bundle;
import android.provider.ContactsContract;
import android.provider.ContactsContract.CommonDataKinds.Email;
import android.provider.ContactsContract.CommonDataKinds.Phone;
import android.provider.ContactsContract.CommonDataKinds.StructuredName;
import android.provider.ContactsContract.Data;
import android.provider.ContactsContract.RawContacts;
import android.util.Log;
import android.widget.TextView;
import java.util.ArrayList;

public final class SeedActivity extends Activity {
    private static final String EMAIL = "xrack.picker@example.org";
    private static final String PHONE = "+14155550142";

    @Override
    protected void onCreate(Bundle savedState) {
        super.onCreate(savedState);
        TextView result = new TextView(this);
        setContentView(result);
        try {
            seed();
            result.setText("Contact fixture saved");
        } catch (Exception error) {
            Log.e("XRackContactSeed", "Contact fixture could not be saved", error);
            result.setText("Contact fixture failed");
        }
    }

    private void seed() throws Exception {
        try (Cursor existing = getContentResolver().query(
                Email.CONTENT_URI, new String[] {Email._ID},
                Email.ADDRESS + " = ?", new String[] {EMAIL}, null)) {
            if (existing != null && existing.moveToFirst()) return;
        }
        ArrayList<ContentProviderOperation> operations = new ArrayList<>();
        operations.add(ContentProviderOperation.newInsert(RawContacts.CONTENT_URI)
                .withValue(RawContacts.ACCOUNT_TYPE, null)
                .withValue(RawContacts.ACCOUNT_NAME, null)
                .build());
        operations.add(ContentProviderOperation.newInsert(Data.CONTENT_URI)
                .withValueBackReference(Data.RAW_CONTACT_ID, 0)
                .withValue(Data.MIMETYPE, StructuredName.CONTENT_ITEM_TYPE)
                .withValue(StructuredName.GIVEN_NAME, "XRack")
                .withValue(StructuredName.FAMILY_NAME, "Picker Fixture").build());
        operations.add(ContentProviderOperation.newInsert(Data.CONTENT_URI)
                .withValueBackReference(Data.RAW_CONTACT_ID, 0)
                .withValue(Data.MIMETYPE, Phone.CONTENT_ITEM_TYPE)
                .withValue(Phone.TYPE, Phone.TYPE_MOBILE)
                .withValue(Phone.NUMBER, PHONE).build());
        operations.add(ContentProviderOperation.newInsert(Data.CONTENT_URI)
                .withValueBackReference(Data.RAW_CONTACT_ID, 0)
                .withValue(Data.MIMETYPE, Email.CONTENT_ITEM_TYPE)
                .withValue(Email.TYPE, Email.TYPE_HOME)
                .withValue(Email.ADDRESS, EMAIL).build());
        getContentResolver().applyBatch(ContactsContract.AUTHORITY, operations);
    }
}
