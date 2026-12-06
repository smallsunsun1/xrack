package dev.xrack.consumer;

import android.app.Activity;
import android.os.Bundle;
import dev.xrack.platform.XRackSdk;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;

public final class MainActivity extends Activity {
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        File module = new File(getCacheDir(), "ui.mlir");
        try (InputStream source = getAssets().open("xrack/ui.mlir")) {
            Files.copy(source, module.toPath(), StandardCopyOption.REPLACE_EXISTING);
        } catch (IOException error) {
            throw new IllegalStateException("Could not open the XRack UI resource", error);
        }
        startActivity(XRackSdk.createIntent(this, module, "Consumer"));
        finish();
    }
}
