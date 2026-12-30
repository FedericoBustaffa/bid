package dev.breakitdown.companion;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.CornerPathEffect;
import android.graphics.Paint;
import android.graphics.Path;
import android.os.SystemClock;
import android.view.View;

/** Four corners over the camera's picture. They wait in the middle, and close in on a code when there is one. */
final class Aim extends View {
    private static final int GREEN = Color.rgb(0x7f, 0xc8, 0x94);
    /** How long a code may be missed, between two pictures, before the corners let go. */
    private static final long HOLD = 500;

    private final Paint line = new Paint(Paint.ANTI_ALIAS_FLAG), shade = new Paint(), glow = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path path = new Path();
    /** The corners, one after the other around the code: x, y, x, y… */
    private final float[] now = new float[8], rest = new float[8];
    private float[] code;
    private long seen, last;
    private boolean started, locked;
    /** From 0, waiting, to 1, locked. */
    private float green;

    Aim(Context context) {
        super(context);
        float dp = getResources().getDisplayMetrics().density;
        line.setStyle(Paint.Style.STROKE);
        line.setStrokeWidth(5 * dp);
        line.setStrokeCap(Paint.Cap.ROUND);
        line.setStrokeJoin(Paint.Join.ROUND);
        line.setPathEffect(new CornerPathEffect(14 * dp));
        glow.setPathEffect(new CornerPathEffect(14 * dp));
        shade.setColor(Color.argb(0x80, 0, 0, 0));
    }

    /** Where a code is, in this view. */
    void follow(float[] corners) {
        // It may be turned: each corner goes to the nearest one, so that they don't cross.
        int best = 0;
        float least = Float.MAX_VALUE;
        for (int turn = 0; turn < 8; turn += 2) {
            float far = 0;
            for (int i = 0; i < 8; i++) far += Math.abs(corners[(i + turn) % 8] - now[i]);
            if (far < least) {
                least = far;
                best = turn;
            }
        }
        float[] turned = new float[8];
        for (int i = 0; i < 8; i++) turned[i] = corners[(i + best) % 8];
        code = turned;
        seen = SystemClock.uptimeMillis();
    }

    /** It is the right one. */
    void lock() {
        locked = true;
    }

    @Override
    protected void onDraw(Canvas canvas) {
        long time = SystemClock.uptimeMillis();
        float wide = getWidth(), high = getHeight();
        // Waiting, it breathes a little.
        float half = Math.min(wide, high) * 0.32f * (1 + 0.025f * (float) Math.sin(time / 450.0));
        float x = wide / 2, y = high * 0.46f;
        float[] square = {x - half, y - half, x + half, y - half, x + half, y + half, x - half, y + half};
        System.arraycopy(square, 0, rest, 0, 8);
        if (code != null && !locked && time - seen > HOLD) code = null;
        float[] goal = code != null ? code : rest;
        if (!started) System.arraycopy(rest, 0, now, 0, 8);
        // The same speed whatever the screen's rate.
        float step = started ? 1 - (float) Math.exp(-(time - last) / (code != null ? 70f : 140f)) : 1;
        for (int i = 0; i < 8; i++) now[i] += (goal[i] - now[i]) * step;
        green += ((locked ? 1 : 0) - green) * step;
        started = true;
        last = time;

        path.reset();
        path.moveTo(now[0], now[1]);
        for (int i = 2; i < 8; i += 2) path.lineTo(now[i], now[i + 1]);
        path.close();
        canvas.save();
        canvas.clipOutPath(path);
        canvas.drawPaint(shade);
        canvas.restore();
        glow.setColor(Color.argb(Math.round(0x50 * green), Color.red(GREEN), Color.green(GREEN), Color.blue(GREEN)));
        canvas.drawPath(path, glow);

        line.setColor(Color.rgb(mix(255, Color.red(GREEN)), mix(255, Color.green(GREEN)), mix(255, Color.blue(GREEN))));
        // Locked, the corners meet and make a whole frame.
        float part = 0.22f + 0.28f * green;
        for (int i = 0; i < 8; i += 2) {
            int before = (i + 6) % 8, after = (i + 2) % 8;
            path.reset();
            path.moveTo(now[i] + (now[before] - now[i]) * part, now[i + 1] + (now[before + 1] - now[i + 1]) * part);
            path.lineTo(now[i], now[i + 1]);
            path.lineTo(now[i] + (now[after] - now[i]) * part, now[i + 1] + (now[after + 1] - now[i + 1]) * part);
            canvas.drawPath(path, line);
        }
        postInvalidateOnAnimation();
    }

    private int mix(int from, int to) {
        return Math.round(from + (to - from) * green);
    }
}
