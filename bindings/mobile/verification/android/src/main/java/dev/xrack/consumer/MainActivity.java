package dev.xrack.consumer;

import android.app.Activity;
import android.os.Bundle;
import dev.xrack.platform.XRackSdk;
import java.io.File;
import java.io.IOException;

public final class MainActivity extends Activity {
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        File module;
        try {
            module = XRackSdk.prepareBundledUi(this);
        } catch (IOException error) {
            throw new IllegalStateException("Could not open the XRack UI resource", error);
        }
        startActivity(XRackSdk.createIntent(this, module, "Consumer"));
        finish();
    }
}
