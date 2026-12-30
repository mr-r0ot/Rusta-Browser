package com.rusta.browser;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.view.MotionEvent;
import android.view.View;

/** Thumb-friendly bottom navigation bar: Back, Forward, Home, VPN, Downloads. */
class BottomBarView extends View {
    interface Owner {
        boolean canBack();
        boolean canForward();
        boolean vpnConnected();
        void onBottom(int which); // 0 back, 1 forward, 2 home, 3 VPN, 4 downloads
    }

    private final Owner owner;
    private final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint s = new Paint(Paint.ANTI_ALIAS_FLAG);
    private int pressed = -1;

    BottomBarView(Context c, Owner owner) {
        super(c);
        this.owner = owner;
        s.setStyle(Paint.Style.STROKE);
        s.setStrokeCap(Paint.Cap.ROUND);
        s.setStrokeJoin(Paint.Join.ROUND);
    }

    int preferredHeight() { return Ui.dp(getContext(), 58); }

    @Override
    protected void onDraw(Canvas c) {
        super.onDraw(c);
        int w = getWidth();
        int h = getHeight();
        float d = getResources().getDisplayMetrics().density;
        c.drawColor(Ui.BAR);
        p.setColor(Ui.BORDER);
        c.drawRect(0, 0, w, Math.max(1, (int) (0.7f * d)), p);
        float step = w / 5f;
        float cy = h / 2f + 2 * d;
        for (int i = 0; i < 5; i++) {
            float cx = step * (i + 0.5f);
            boolean enabled = true;
            int color = Ui.MUTED;
            if (i == 0) { enabled = owner.canBack(); drawBack(c, cx, cy, 8.5f * d, enabled ? Ui.TEXT : Ui.FAINT, 2.1f * d); }
            else if (i == 1) { enabled = owner.canForward(); drawForward(c, cx, cy, 8.5f * d, enabled ? Ui.TEXT : Ui.FAINT, 2.1f * d); }
            else if (i == 2) drawHome(c, cx, cy, 9 * d, Ui.TEXT, 2.1f * d);
            else if (i == 3) {
                boolean on = owner.vpnConnected();
                drawGlobe(c, cx, cy, 9.5f * d, on ? Ui.ACCENT : Ui.TEXT, 2.1f * d, on);
                if (on) { p.setColor(Ui.ACCENT); c.drawCircle(cx + 11 * d, cy - 9 * d, 2.6f * d, p); }
            } else drawDownload(c, cx, cy, 9.5f * d, Ui.TEXT, 2.1f * d);
            if (i == pressed) {
                p.setColor(Ui.ELEV);
                c.drawRoundRect(new RectF(cx - 24 * d, cy - 22 * d, cx + 24 * d, cy + 22 * d), 14 * d, 14 * d, p);
                // redraw icon above highlight
                if (i == 0) drawBack(c, cx, cy, 8.5f * d, enabled ? Ui.TEXT : Ui.FAINT, 2.1f * d);
                else if (i == 1) drawForward(c, cx, cy, 8.5f * d, enabled ? Ui.TEXT : Ui.FAINT, 2.1f * d);
                else if (i == 2) drawHome(c, cx, cy, 9 * d, Ui.TEXT, 2.1f * d);
                else if (i == 3) drawGlobe(c, cx, cy, 9.5f * d, owner.vpnConnected() ? Ui.ACCENT : Ui.TEXT, 2.1f * d, owner.vpnConnected());
                else drawDownload(c, cx, cy, 9.5f * d, Ui.TEXT, 2.1f * d);
                if (i == 3 && owner.vpnConnected()) { p.setColor(Ui.ACCENT); c.drawCircle(cx + 11 * d, cy - 9 * d, 2.6f * d, p); }
            }
            // tiny label for clarity
            String[] labels = {"Back", "Forward", "Home", "VPN", "Downloads"};
            Paint t = new Paint(Paint.ANTI_ALIAS_FLAG);
            t.setColor(i == 3 && owner.vpnConnected() ? Ui.ACCENT : Ui.FAINT);
            t.setTextSize(8.8f * d);
            t.setTextAlign(Paint.Align.CENTER);
            c.drawText(labels[i], cx, h - 7 * d, t);
        }
    }

    private void drawBack(Canvas c, float x, float y, float r, int col, float sw) {
        s.setColor(col); s.setStrokeWidth(sw);
        Path path = new Path();
        path.moveTo(x + r * 0.35f, y - r); path.lineTo(x - r * 0.55f, y); path.lineTo(x + r * 0.35f, y + r);
        c.drawPath(path, s);
    }

    private void drawForward(Canvas c, float x, float y, float r, int col, float sw) {
        s.setColor(col); s.setStrokeWidth(sw);
        Path path = new Path();
        path.moveTo(x - r * 0.35f, y - r); path.lineTo(x + r * 0.55f, y); path.lineTo(x - r * 0.35f, y + r);
        c.drawPath(path, s);
    }

    private void drawHome(Canvas c, float x, float y, float r, int col, float sw) {
        s.setColor(col); s.setStrokeWidth(sw);
        Path path = new Path();
        path.moveTo(x - r, y - r * 0.1f); path.lineTo(x, y - r); path.lineTo(x + r, y - r * 0.1f);
        path.moveTo(x - r * 0.72f, y - r * 0.25f); path.lineTo(x - r * 0.72f, y + r * 0.85f);
        path.lineTo(x + r * 0.72f, y + r * 0.85f); path.lineTo(x + r * 0.72f, y - r * 0.25f);
        c.drawPath(path, s);
    }

    private void drawGlobe(Canvas c, float x, float y, float r, int col, float sw, boolean filled) {
        s.setColor(col); s.setStrokeWidth(sw);
        c.drawCircle(x, y, r, s);
        RectF oval = new RectF(x - r * 0.48f, y - r, x + r * 0.48f, y + r);
        c.drawOval(oval, s);
        c.drawLine(x - r, y, x + r, y, s);
        if (filled) {
            p.setColor(Ui.ACCENT_SOFT);
        }
    }

    private void drawDownload(Canvas c, float x, float y, float r, int col, float sw) {
        s.setColor(col); s.setStrokeWidth(sw);
        c.drawLine(x, y - r, x, y + r * 0.55f, s);
        Path path = new Path();
        path.moveTo(x - r * 0.55f, y + r * 0.05f); path.lineTo(x, y + r * 0.62f); path.lineTo(x + r * 0.55f, y + r * 0.05f);
        c.drawPath(path, s);
        c.drawLine(x - r * 0.8f, y + r, x + r * 0.8f, y + r, s);
    }

    @Override
    public boolean onTouchEvent(MotionEvent e) {
        int w = getWidth();
        if (w <= 0) return super.onTouchEvent(e);
        int idx = (int) Math.max(0, Math.min(4, e.getX() / (w / 5f)));
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                pressed = idx; invalidate(); return true;
            case MotionEvent.ACTION_UP:
                int was = pressed; pressed = -1; invalidate();
                if (was == idx) owner.onBottom(idx);
                return true;
            case MotionEvent.ACTION_CANCEL:
                pressed = -1; invalidate(); return true;
        }
        return true;
    }
}
