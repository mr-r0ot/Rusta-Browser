package com.rusta.browser;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.view.View;

/** Colorful 64dp tile used by the modern Rusta bottom-sheet menu. */
class MenuTileView extends View {
    private int type;
    private String label = "";
    private int color = Ui.ACCENT;
    private final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint s = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint t = new Paint(Paint.ANTI_ALIAS_FLAG);
    private boolean pressed;

    MenuTileView(Context c, int type, String label, int color) {
        super(c);
        this.type = type; this.label = label; this.color = color;
        s.setStyle(Paint.Style.STROKE);
        s.setStrokeCap(Paint.Cap.ROUND);
        s.setStrokeJoin(Paint.Join.ROUND);
        t.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        setClickable(true);
        setOnTouchListener((v, e) -> {
            if (e.getAction() == android.view.MotionEvent.ACTION_DOWN) { pressed = true; animate().scaleX(0.94f).scaleY(0.94f).setDuration(90).start(); }
            else if (e.getAction() == android.view.MotionEvent.ACTION_UP || e.getAction() == android.view.MotionEvent.ACTION_CANCEL) { pressed = false; animate().scaleX(1f).scaleY(1f).setDuration(130).start(); }
            return false;
        });
    }

    @Override protected void onDraw(Canvas c) {
        super.onDraw(c);
        float w = getWidth(), h = getHeight();
        float d = getResources().getDisplayMetrics().density;
        float tile = 60 * d;
        float left = (w - tile) / 2f, top = 4 * d;
        p.setColor(color);
        c.drawRoundRect(new RectF(left, top, left + tile, top + tile), 19 * d, 19 * d, p);
        if (pressed) { p.setColor(0x33000000); c.drawRoundRect(new RectF(left, top, left + tile, top + tile), 19 * d, 19 * d, p); }
        float cx = w / 2f, cy = top + tile / 2f;
        float sw = 2.2f * d;
        s.setColor(0xFFFFFFFF); s.setStrokeWidth(sw);
        Path path = new Path();
        switch (type) {
            case 0: // new tab
                c.drawLine(cx - 9 * d, cy, cx + 9 * d, cy, s);
                c.drawLine(cx, cy - 9 * d, cx, cy + 9 * d, s);
                break;
            case 1: // private mask
                c.drawCircle(cx, cy - 2 * d, 5 * d, s);
                c.drawLine(cx - 10 * d, cy + 8 * d, cx + 10 * d, cy + 8 * d, s);
                c.drawLine(cx - 12 * d, cy + 2 * d, cx - 6 * d, cy + 2 * d, s);
                c.drawLine(cx + 6 * d, cy + 2 * d, cx + 12 * d, cy + 2 * d, s);
                break;
            case 2: // globe
                c.drawCircle(cx, cy, 10 * d, s);
                c.drawOval(new RectF(cx - 4.8f * d, cy - 10 * d, cx + 4.8f * d, cy + 10 * d), s);
                c.drawLine(cx - 10 * d, cy, cx + 10 * d, cy, s);
                break;
            case 3: // download
                c.drawLine(cx, cy - 10 * d, cx, cy + 5 * d, s);
                path.moveTo(cx - 6 * d, cy); path.lineTo(cx, cy + 6 * d); path.lineTo(cx + 6 * d, cy);
                c.drawPath(path, s);
                c.drawLine(cx - 9 * d, cy + 10 * d, cx + 9 * d, cy + 10 * d, s);
                break;
            case 4: // camera/screenshot
                c.drawRoundRect(new RectF(cx - 11 * d, cy - 6 * d, cx + 11 * d, cy + 8 * d), 3 * d, 3 * d, s);
                c.drawCircle(cx, cy + 1 * d, 4.2f * d, s);
                c.drawLine(cx - 5 * d, cy - 6 * d, cx - 3 * d, cy - 9 * d, s);
                c.drawLine(cx - 3 * d, cy - 9 * d, cx + 3 * d, cy - 9 * d, s);
                c.drawLine(cx + 3 * d, cy - 9 * d, cx + 5 * d, cy - 6 * d, s);
                break;
            case 5: // pin
                path.moveTo(cx, cy + 11 * d); path.lineTo(cx - 2 * d, cy + 2 * d);
                path.lineTo(cx - 7 * d, cy - 1 * d); path.lineTo(cx - 7 * d, cy - 5 * d);
                path.lineTo(cx + 7 * d, cy - 5 * d); path.lineTo(cx + 7 * d, cy - 1 * d);
                path.lineTo(cx + 2 * d, cy + 2 * d); path.lineTo(cx, cy + 11 * d);
                c.drawPath(path, s);
                c.drawLine(cx - 8 * d, cy - 9 * d, cx + 8 * d, cy - 9 * d, s);
                break;
            case 6: // settings gear
                c.drawCircle(cx, cy, 5 * d, s);
                for (int i = 0; i < 8; i++) {
                    double a = i * Math.PI / 4;
                    c.drawLine(cx + (float) Math.cos(a) * 7.5f * d, cy + (float) Math.sin(a) * 7.5f * d,
                            cx + (float) Math.cos(a) * 11 * d, cy + (float) Math.sin(a) * 11 * d, s);
                }
                break;
            case 7: // power
                c.drawArc(new RectF(cx - 9 * d, cy - 8 * d, cx + 9 * d, cy + 10 * d), -60, 300, false, s);
                c.drawLine(cx, cy - 11 * d, cx, cy - 1 * d, s);
                break;
            case 8: // windows (overlapping cards)
                c.drawRoundRect(new RectF(cx - 11 * d, cy - 7 * d, cx + 5 * d, cy + 8 * d), 3 * d, 3 * d, s);
                Path wp = new Path();
                wp.moveTo(cx - 4 * d, cy - 10 * d); wp.lineTo(cx + 10 * d, cy - 10 * d);
                wp.lineTo(cx + 10 * d, cy + 4 * d);
                c.drawPath(wp, s);
                break;
            default:
                c.drawCircle(cx, cy, 10 * d, s);
                break;
        }
        t.setColor(Ui.TEXT);
        t.setTextSize(11.5f * d);
        t.setTextAlign(Paint.Align.CENTER);
        c.drawText(label, cx, h - 5 * d, t);
    }
}
