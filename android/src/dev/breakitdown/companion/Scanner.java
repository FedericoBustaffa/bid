package dev.breakitdown.companion;

import android.app.Activity;
import android.hardware.Camera;
import android.view.Gravity;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.widget.FrameLayout;
import com.google.zxing.BinaryBitmap;
import com.google.zxing.PlanarYUVLuminanceSource;
import com.google.zxing.ReaderException;
import com.google.zxing.Result;
import com.google.zxing.ResultPoint;
import com.google.zxing.common.HybridBinarizer;
import com.google.zxing.qrcode.QRCodeReader;
import com.google.zxing.qrcode.detector.FinderPattern;
import java.io.IOException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.function.BiConsumer;

/**
 * The camera's picture, filling the view, and the QR codes seen in it. It uses the first camera interface of
 * Android, which is deprecated but still there and takes a tenth of the code.
 */
@SuppressWarnings("deprecation")
final class Scanner extends FrameLayout implements SurfaceHolder.Callback, Camera.PreviewCallback {
    private final Activity activity;
    /** Hears what a code says and where its corners are, in this view. */
    private final BiConsumer<String, float[]> found;
    /** Reading takes longer than a frame of the screen, which has to keep moving. */
    private final ExecutorService work = Executors.newSingleThreadExecutor();
    private final Runnable failed;
    private final SurfaceView surface;
    private final QRCodeReader reader = new QRCodeReader();
    private Camera camera;
    private int wide = 16, high = 9;

    Scanner(Activity activity, BiConsumer<String, float[]> found, Runnable failed) {
        super(activity);
        this.activity = activity;
        this.found = found;
        this.failed = failed;
        surface = new SurfaceView(activity);
        surface.getHolder().addCallback(this);
        addView(surface, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT, Gravity.CENTER));
    }

    @Override
    protected void onMeasure(int w, int h) {
        super.onMeasure(w, h);
        // Fills the view without stretching the picture, whose edges stay outside.
        int width = getMeasuredWidth(), height = getMeasuredHeight();
        boolean tall = turn() % 180 != 0;
        float ratio = tall ? (float) high / wide : (float) wide / high;
        int fit = Math.max(width, Math.round(height * ratio));
        surface.measure(MeasureSpec.makeMeasureSpec(fit, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(Math.round(fit / ratio), MeasureSpec.EXACTLY));
    }

    private static int back() {
        Camera.CameraInfo info = new Camera.CameraInfo();
        for (int i = 0; i < Camera.getNumberOfCameras(); i++) {
            Camera.getCameraInfo(i, info);
            if (info.facing == Camera.CameraInfo.CAMERA_FACING_BACK) return i;
        }
        return 0;
    }

    /** How far the camera's picture has to be turned to stand upright. */
    private int turn() {
        if (Camera.getNumberOfCameras() == 0) return 0;
        Camera.CameraInfo info = new Camera.CameraInfo();
        Camera.getCameraInfo(back(), info);
        int rotation = activity.getWindowManager().getDefaultDisplay().getRotation();
        int degrees = rotation == Surface.ROTATION_90 ? 90 : rotation == Surface.ROTATION_180 ? 180 : rotation == Surface.ROTATION_270 ? 270 : 0;
        if (info.facing == Camera.CameraInfo.CAMERA_FACING_FRONT) return (720 - info.orientation - degrees) % 360;
        return (info.orientation - degrees + 360) % 360;
    }

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        try {
            camera = Camera.open(back());
            Camera.Parameters settings = camera.getParameters();
            Camera.Size best = null;
            for (Camera.Size size : settings.getSupportedPreviewSizes()) {
                // Enough for a code on a screen, and quick to read.
                if (size.width <= 1280 && (best == null || size.width * size.height > best.width * best.height)) best = size;
            }
            if (best != null) settings.setPreviewSize(best.width, best.height);
            if (settings.getSupportedFocusModes().contains(Camera.Parameters.FOCUS_MODE_CONTINUOUS_PICTURE)) settings.setFocusMode(Camera.Parameters.FOCUS_MODE_CONTINUOUS_PICTURE);
            camera.setParameters(settings);
            Camera.Size size = camera.getParameters().getPreviewSize();
            wide = size.width;
            high = size.height;
            camera.setDisplayOrientation(turn());
            camera.setPreviewDisplay(holder);
            camera.setOneShotPreviewCallback(this);
            camera.startPreview();
            post(this::requestLayout);
        } catch (IOException | RuntimeException e) {
            stop();
            post(failed);
        }
    }

    @Override
    public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        // Also when the device is turned.
        if (camera != null) camera.setDisplayOrientation(turn());
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        stop();
    }

    @Override
    protected void onDetachedFromWindow() {
        super.onDetachedFromWindow();
        work.shutdown();
    }

    void stop() {
        if (camera == null) return;
        camera.setOneShotPreviewCallback(null);
        camera.stopPreview();
        camera.release();
        camera = null;
    }

    @Override
    public void onPreviewFrame(byte[] picture, Camera from) {
        if (camera == null || work.isShutdown()) return;
        int w = wide, h = high;
        work.execute(() -> {
            // Its first part is the brightness of each pixel, which is all a code needs. Codes read the same however turned.
            PlanarYUVLuminanceSource light = new PlanarYUVLuminanceSource(picture, w, h, 0, 0, w, h, false);
            Result result = null;
            try {
                result = reader.decode(new BinaryBitmap(new HybridBinarizer(light)));
            } catch (ReaderException e) {
                // None in this picture.
            }
            Result read = result;
            post(() -> {
                if (camera == null) return;
                if (read != null) {
                    float[] corners = corners(read.getResultPoints());
                    if (corners != null) found.accept(read.getText(), corners);
                }
                if (camera != null) camera.setOneShotPreviewCallback(this);
            });
        });
    }

    /** The corners of a code, from the middles of the three squares that every code has. */
    private float[] corners(ResultPoint[] points) {
        if (points.length < 3 || !(points[1] instanceof FinderPattern)) return null;
        float[] low = place(points[0]), top = place(points[1]), right = place(points[2]);
        float scale = scale();
        // The middles are three and a half modules inside, and it needs some air around.
        float out = ((FinderPattern) points[1]).getEstimatedModuleSize() * scale * 5;
        float ax = right[0] - top[0], ay = right[1] - top[1], bx = low[0] - top[0], by = low[1] - top[1];
        float a = Math.max(1, (float) Math.hypot(ax, ay)), b = Math.max(1, (float) Math.hypot(bx, by));
        float ux = ax / a * out, uy = ay / a * out, vx = bx / b * out, vy = by / b * out;
        return new float[] {
            top[0] - ux - vx, top[1] - uy - vy,
            right[0] + ux - vx, right[1] + uy - vy,
            right[0] + bx + ux + vx, right[1] + by + uy + vy,
            low[0] - ux + vx, low[1] - uy + vy,
        };
    }

    private float scale() {
        return (float) surface.getWidth() / (turn() % 180 != 0 ? high : wide);
    }

    /** From the camera's picture, which may lie on its side, to this view. */
    private float[] place(ResultPoint point) {
        float x = point.getX(), y = point.getY(), scale = scale();
        switch (turn()) {
            case 90: { float t = x; x = high - y; y = t; break; }
            case 180: x = wide - x; y = high - y; break;
            case 270: { float t = x; x = y; y = wide - t; break; }
            default:
        }
        return new float[] {surface.getLeft() + x * scale, surface.getTop() + y * scale};
    }
}
