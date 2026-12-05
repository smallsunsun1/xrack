package dev.xrack.platform;

import android.graphics.Bitmap;
import android.net.Uri;
import android.view.Gravity;
import android.view.ViewGroup;
import android.webkit.WebMessage;
import android.webkit.WebMessagePort;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import java.util.UUID;

final class XRackWebView extends WebView {
    private static final String INSTALL_BRIDGE = """
            window.addEventListener('message', function xrackMessagePort(event) {
                if (event.data !== '__XRACK_HANDSHAKE__' || event.ports.length !== 1) return;
                window.removeEventListener('message', xrackMessagePort);
                const port = event.ports[0];
                window.xrackPostMessage = text => {
                    if (typeof text === 'string') port.postMessage(text);
                };
                window.dispatchEvent(new Event('xrack-ready'));
            });
            """;

    private WebMessagePort port;
    private int navigation;
    private boolean disposed;

    XRackWebView(XRackActivity activity, long token, String origin) {
        super(activity);
        setVisibility(GONE);
        getSettings().setJavaScriptEnabled(true);
        getSettings().setDomStorageEnabled(true);
        getSettings().setAllowFileAccess(false);
        getSettings().setAllowContentAccess(false);
        setWebViewClient(new WebViewClient() {
            @Override
            public void onPageStarted(WebView view, String url, Bitmap icon) {
                navigation++;
                closePort();
            }

            @Override
            public void onPageFinished(WebView view, String url) {
                if (origin.isEmpty() || disposed || port != null) { return; }
                int generation = navigation;
                // A frame can also post JS messages to its parent. Use a
                // per-document token so it cannot supply the bridge's port.
                String handshake = "xrack:message-port:" + UUID.randomUUID();
                view.evaluateJavascript(INSTALL_BRIDGE.replace("__XRACK_HANDSHAKE__", handshake), ignored -> {
                    if (disposed || navigation != generation || port != null) { return; }
                    WebMessagePort[] channel = view.createWebMessageChannel();
                    port = channel[0];
                    port.setWebMessageCallback(new WebMessagePort.WebMessageCallback() {
                        @Override
                        public void onMessage(WebMessagePort source, WebMessage message) {
                            String text = message.getData();
                            if (port == channel[0] && !disposed
                                    && text != null && text.length() <= 64 * 1024) {
                                activity.webViewEvent(token, 2, text);
                            }
                        }
                    });
                    // Android transfers the port to the main document only if
                    // the document still matches the original target origin.
                    view.postWebMessage(new WebMessage(handshake,
                            new WebMessagePort[] {channel[1]}), Uri.parse(origin));
                });
            }
        });
    }

    void place(int x, int y, int width, int height, boolean visible) {
        if (visible) {
            FrameLayout.LayoutParams frame = new FrameLayout.LayoutParams(
                    Math.max(1, width), Math.max(1, height), Gravity.TOP | Gravity.LEFT);
            frame.leftMargin = x;
            frame.topMargin = y;
            setLayoutParams(frame);
            setVisibility(VISIBLE);
        } else {
            setVisibility(GONE);
        }
    }

    private void closePort() {
        if (port != null) {
            port.close();
            port = null;
        }
    }

    void dispose() {
        disposed = true;
        closePort();
        stopLoading();
        if (getParent() instanceof ViewGroup parent) { parent.removeView(this); }
        destroy();
    }
}
