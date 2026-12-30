package dev.breakitdown.companion;

import android.Manifest;
import android.app.Activity;
import android.content.pm.PackageManager;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.net.http.SslCertificate;
import android.net.http.SslError;
import android.os.Build;
import android.os.Bundle;
import android.view.Gravity;
import android.view.HapticFeedbackConstants;
import android.view.View;
import android.view.WindowManager;
import android.view.animation.DecelerateInterpolator;
import android.webkit.PermissionRequest;
import android.webkit.SslErrorHandler;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.TextView;
import java.io.IOException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.security.cert.CertificateEncodingException;

/**
 * Scans the code on the computer, then shows the page the computer serves: the same as in a
 * browser, without its warning, because the code says which certificate to expect.
 */
public final class MainActivity extends Activity {
    private static final int GREEN = Color.rgb(0x7f, 0xc8, 0x94);
    private static final String POINT = "Point it at the code on the computer";
    private static final String GONE = "The computer didn't answer. Check that both are on the same network, press Handwriting there again, and scan the new code.";

    private FrameLayout all;
    private WebView web;
    private Scanner scanner;
    private Aim aim;
    private TextView hint;
    private boolean found;
    /** Over the page until it has arrived. */
    private View veil;
    private Code code;
    private Tunnel tunnel;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        all = new FrameLayout(this);
        setContentView(all);
        home("On the computer, press Handwriting in a chat, then scan the code it shows.");
    }

    /** Comes in from a little below. */
    private void enter(View view, int wait) {
        view.setAlpha(0);
        view.setTranslationY(dp(18));
        view.animate().alpha(1).translationY(0).setStartDelay(wait).setDuration(320).setInterpolator(new DecelerateInterpolator(2)).start();
    }

    private void show(View view) {
        if (scanner != null) scanner.stop();
        scanner = null;
        if (web != null) {
            all.removeView(web);
            web.destroy();
            web = null;
        }
        if (tunnel != null) tunnel.close();
        tunnel = null;
        veil = null;
        all.removeAllViews();
        all.addView(view);
    }

    private int dp(int size) {
        return Math.round(size * getResources().getDisplayMetrics().density);
    }

    private TextView words(String text, int size, int color) {
        TextView view = new TextView(this);
        view.setText(text);
        view.setTextSize(size);
        view.setTextColor(color);
        view.setGravity(Gravity.CENTER);
        return view;
    }

    private void home(String message) {
        LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setGravity(Gravity.CENTER);
        column.setPadding(dp(32), dp(32), dp(32), dp(32));
        ImageView mark = new ImageView(this);
        mark.setImageResource(R.mipmap.icon);
        column.addView(mark, new LinearLayout.LayoutParams(dp(88), dp(88)));
        TextView title = words("Break It Down", 24, Color.WHITE);
        title.setTypeface(Typeface.DEFAULT_BOLD);
        title.setPadding(0, dp(16), 0, dp(8));
        column.addView(title);
        TextView hint = words(message, 16, Color.rgb(0xa0, 0xa0, 0xa0));
        hint.setMaxWidth(dp(420));
        hint.setPadding(0, 0, 0, dp(24));
        column.addView(hint);
        Button scan = new Button(this);
        scan.setText("Scan the code");
        scan.setAllCaps(false);
        scan.setTextSize(16);
        scan.setTextColor(Color.rgb(0x0b, 0x22, 0x12));
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(GREEN);
        shape.setCornerRadius(dp(8));
        scan.setBackground(new RippleDrawable(ColorStateList.valueOf(Color.argb(0x40, 0, 0, 0)), shape, null));
        scan.setStateListAnimator(null);
        scan.setPadding(dp(28), dp(12), dp(28), dp(12));
        scan.setOnClickListener(v -> scan());
        column.addView(scan, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT));
        show(column);
        for (int i = 0; i < column.getChildCount(); i++) enter(column.getChildAt(i), 60 * i);
    }

    private void scan() {
        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[] {Manifest.permission.CAMERA}, 1);
            return;
        }
        Scanner next = new Scanner(this, this::scanned, () -> home("The camera can't be used now. Close other apps that use it, then try again."));
        show(next);
        scanner = next;
        found = false;
        aim = new Aim(this);
        all.addView(aim);
        hint = words(POINT, 16, Color.WHITE);
        hint.setPadding(dp(20), dp(12), dp(20), dp(12));
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(Color.argb(0xc0, 0x1c, 0x1c, 0x1c));
        shape.setCornerRadius(dp(24));
        hint.setBackground(shape);
        FrameLayout.LayoutParams low = new FrameLayout.LayoutParams(FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL);
        low.setMargins(dp(24), 0, dp(24), dp(56));
        all.addView(hint, low);
        enter(hint, 200);
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] names, int[] results) {
        if (results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED) scan();
        else home("Without the camera the code can't be scanned. Allow it in the device's settings, under Apps.");
    }

    private void scanned(String text, float[] corners) {
        aim.follow(corners);
        if (found) return;
        Code read = Code.read(text);
        // Another code may be in view, on a book for instance: it goes on looking.
        if (read == null) {
            hint.setText("This isn't the code of Break It Down");
            return;
        }
        found = true;
        aim.lock();
        aim.performHapticFeedback(Build.VERSION.SDK_INT >= 30 ? HapticFeedbackConstants.CONFIRM : HapticFeedbackConstants.VIRTUAL_KEY);
        hint.setText("Found it");
        // Long enough to see it caught.
        Scanner mine = scanner;
        all.postDelayed(() -> { if (scanner == mine) open(read); }, 650);
    }

    private void open(Code next) {
        code = next;
        WebView view = new WebView(this);
        view.clearSslPreferences();
        view.setBackgroundColor(Color.BLACK);
        WebSettings settings = view.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true); // where the page keeps what is written
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setMediaPlaybackRequiresUserGesture(false);
        settings.setUserAgentString(settings.getUserAgentString() + " BreakItDown/0.2.0");
        view.setWebViewClient(new Guard());
        view.setWebChromeClient(new Camera());
        show(view);
        web = view;
        try {
            tunnel = new Tunnel(new InetSocketAddress(InetAddress.getByName(next.host), next.port), InetAddress.getByName("0.0.0.0"));
        } catch (IOException | IllegalArgumentException e) {
            home("The connection can't be prepared: " + e.getMessage());
            return;
        }
        veil = connecting();
        all.addView(veil);
        view.loadUrl(next.link);
    }

    private View connecting() {
        LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setGravity(Gravity.CENTER);
        column.setBackgroundColor(Color.BLACK);
        column.setClickable(true); // nothing under it can be touched
        ProgressBar wheel = new ProgressBar(this);
        wheel.setIndeterminateTintList(ColorStateList.valueOf(GREEN));
        column.addView(wheel, new LinearLayout.LayoutParams(dp(48), dp(48)));
        TextView text = words("Connecting to the computer…", 16, Color.rgb(0xa0, 0xa0, 0xa0));
        text.setPadding(0, dp(20), 0, 0);
        column.addView(text);
        return column;
    }

    /** Lets the page, and only it, use the camera. */
    private final class Camera extends WebChromeClient {
        @Override
        public void onPermissionRequest(PermissionRequest request) {
            boolean allowed = code.covers(request.getOrigin().toString().replaceAll("/*$", "/"))
                    && checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED;
            for (String what : request.getResources()) {
                if (allowed && what.equals(PermissionRequest.RESOURCE_VIDEO_CAPTURE)) {
                    request.grant(new String[] {what});
                    return;
                }
            }
            request.deny();
        }
    }

    /** Lets the page be the computer's and nothing else. */
    private final class Guard extends WebViewClient {
        @Override
        public void onReceivedSslError(WebView view, SslErrorHandler handler, SslError error) {
            SslCertificate shown = error.getCertificate();
            try {
                if (code.covers(error.getUrl()) && shown.getX509Certificate() != null && code.trusts(shown.getX509Certificate().getEncoded())) {
                    handler.proceed();
                    return;
                }
            } catch (CertificateEncodingException e) {
                // Not one that can be trusted.
            }
            handler.cancel();
            leave(view, "This isn't the computer that showed the code, so nothing was sent.");
        }

        @Override
        public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
            if (request.getUrl().toString().equals("breakitdown:scan")) view.post(MainActivity.this::scan);
            return true;
        }

        @Override
        public void onPageCommitVisible(WebView view, String url) {
            View over = veil;
            veil = null;
            if (over != null && view == web) over.animate().alpha(0).setDuration(250).withEndAction(() -> all.removeView(over)).start();
        }

        @Override
        public void onReceivedError(WebView view, WebResourceRequest request, WebResourceError error) {
            if (request.isForMainFrame()) leave(view, GONE);
        }

        @Override
        public void onReceivedHttpError(WebView view, WebResourceRequest request, WebResourceResponse answer) {
            if (request.isForMainFrame()) leave(view, GONE);
        }

        private void leave(WebView view, String why) {
            // Not from inside its own call, which would destroy it while it runs.
            view.post(() -> { if (view == web) home(why); });
        }
    }

    @Override
    protected void onDestroy() {
        show(new View(this));
        super.onDestroy();
    }

    @Override
    protected void onPause() {
        super.onPause();
        if (web != null) web.onPause();
        // The surface goes with the app, and the camera with it.
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (web != null) web.onResume();
    }

    @Override
    public void onBackPressed() {
        if (scanner != null || veil != null) home("On the computer, press Handwriting in a chat, then scan the code it shows.");
        else if (web == null) moveTaskToBack(true);
        // The page may have something to go back from. Leaving keeps it: it may be half written.
        else web.evaluateJavascript("window.stepBack?.() ?? false", went -> { if (!"true".equals(went)) moveTaskToBack(true); });
    }
}
