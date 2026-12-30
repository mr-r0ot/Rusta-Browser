package com.rusta.browser;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.os.Handler;
import android.os.Looper;
import android.view.MotionEvent;
import android.view.VelocityTracker;
import android.view.View;
import android.view.ViewConfiguration;
import android.widget.OverScroller;
import java.util.ArrayList;
import java.util.List;

class TopBarView extends View {
    interface Owner {
        List<MainActivity.TabItem> tabs();
        int activeIndex();
        boolean adblockOn();
        boolean vpnConnected();
        boolean isPrivate();
        void onClosePrivate();
        void onTabSelected(int i);
        void onTabLongPress(int i);
        void onTabClose(int i);
        void onNewTab();
        void onNav(int which); // 0 back, 1 forward, 2 reload
        void onTool(int which); // 0 downloads, 1 adblock, 2 vpn, 3 menu
    }

    static class RectHit {
        int kind; // 0 tab, 1 close, 2 plus, 3 nav, 4 tool
        int index;
        RectF rect;
    }

    private final Owner owner;
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint stroke = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint text = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final List<RectHit> hits = new ArrayList<>();
    private final Handler handler = new Handler(Looper.getMainLooper());
    private float downX, downY;
    private long downTime;
    private boolean longFired;
    private boolean movedFar;
    private boolean dragScroll;
    private int downTab = -1;
    private RectHit downHit;
    private Runnable longRunnable;
    private final RectF addrPill = new RectF();
    private float tabScrollX = 0f;
    private float maxTabScroll = 0f;
    private float downScrollX = 0f;
    private float lastMoveX = 0f;
    private int lastActive = -1;
    private int lastTabCount = -1;
    private final OverScroller scroller;
    private VelocityTracker velocityTracker;
    private final int touchSlop;

    TopBarView(Context c, Owner owner) {
        super(c);
        this.owner = owner;
        setLayerType(View.LAYER_TYPE_HARDWARE, null);
        stroke.setStyle(Paint.Style.STROKE);
        stroke.setStrokeCap(Paint.Cap.ROUND);
        stroke.setStrokeJoin(Paint.Join.ROUND);
        text.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        scroller = new OverScroller(c);
        touchSlop = ViewConfiguration.get(c).getScaledTouchSlop();
    }

    int preferredHeight() {
        return Ui.dp(getContext(), 98);
    }

    RectF addressPillRect(int width) {
        float y = Ui.dp(getContext(), 42 + 7);
        float h = Ui.dp(getContext(), 42);
        float left = Ui.dp(getContext(), 14);
        float right = width - Ui.dp(getContext(), 96);
        return new RectF(left, y, right, y + h);
    }

    @Override
    protected void onDraw(Canvas c) {
        super.onDraw(c);
        int w = getWidth();
        if (w <= 0) return;
        float d = getResources().getDisplayMetrics().density;
        c.drawColor(Ui.BG);
        hits.clear();
        float tabRowH = 42 * d;
        float toolbarY = tabRowH;
        float toolbarH = 54 * d;
        // subtle separator under tabs
        paint.setColor(Ui.BORDER); paint.setStrokeWidth(1);
        c.drawLine(0, tabRowH - 1, w, tabRowH - 1, paint);

        drawTabs(c, w, d, tabRowH);
        drawToolbar(c, w, d, toolbarY, toolbarH);
        List<MainActivity.TabItem> allTabs = owner.tabs();
        if (allTabs != null) {
            StringBuilder cd = new StringBuilder();
            cd.append(allTabs.size()).append(" open tabs");
            for (int i = 0; i < allTabs.size(); i++) {
                MainActivity.TabItem t = allTabs.get(i);
                cd.append(i == 0 ? ": " : ", ");
                cd.append(t.title == null || t.title.isEmpty() ? "New Tab" : t.title);
            }
            cd.append(". Active tab ").append(owner.activeIndex() + 1);
            cd.append(". Tab strip offset ").append(Math.round(tabScrollX)).append(" of ").append(Math.round(maxTabScroll));
            String desc = cd.toString();
            CharSequence oldDesc = getContentDescription();
            if (oldDesc == null || !desc.contentEquals(oldDesc)) setContentDescription(desc);
        }
    }

    private void drawTabs(Canvas c, int w, float d, float rowH) {
        List<MainActivity.TabItem> tabs = owner.tabs();
        int active = owner.activeIndex();
        if (tabs == null) return;
        float leftPad = 8 * d;
        float gap = 4 * d;
        float plusW = 36 * d;
        boolean priv = owner.isPrivate();
        float privW = priv ? 80 * d : 0f;
        float plusX = w - leftPad - plusW;
        float privateX = priv ? plusX - gap - privW : plusX;
        float viewportLeft = leftPad;
        float viewportRight = priv ? privateX - gap : plusX - gap;
        if (viewportRight < viewportLeft + 24 * d) viewportRight = viewportLeft + 24 * d;
        float viewportW = Math.max(1f, viewportRight - viewportLeft);

        int pinned = 0;
        for (MainActivity.TabItem t : tabs) if (t.pinned) pinned++;
        int regular = tabs.size() - pinned;
        float pinnedW = 42 * d;
        float regW = 168 * d;
        if (regular > 0) {
            float maxW = (tabs.size() <= 2) ? 236 * d : 168 * d;
            float fit = (viewportW - pinned * (pinnedW + gap)) / regular - gap;
            regW = Math.min(maxW, Math.max(110 * d, fit));
        }
        float contentW = 0f;
        for (MainActivity.TabItem t : tabs) contentW += (t.pinned ? pinnedW : regW) + gap;
        contentW = Math.max(0f, contentW - gap);
        maxTabScroll = Math.max(0f, contentW - viewportW);
        if (tabScrollX > maxTabScroll) tabScrollX = maxTabScroll;
        if (tabScrollX < 0f) tabScrollX = 0f;

        // Keep the active tab fully visible when switching/opening/closing tabs, but never
        // fight the user's own horizontal swipe.
        if (active != lastActive || tabs.size() != lastTabCount) {
            if (active >= 0 && active < tabs.size()) {
                float ax = 0f;
                for (int i = 0; i < active; i++) ax += (tabs.get(i).pinned ? pinnedW : regW) + gap;
                float aw = tabs.get(active).pinned ? pinnedW : regW;
                if (ax < tabScrollX) tabScrollX = Math.max(0f, ax - 8 * d);
                else if (ax + aw > tabScrollX + viewportW) tabScrollX = Math.min(maxTabScroll, ax + aw - viewportW + 8 * d);
            }
            lastActive = active;
            lastTabCount = tabs.size();
        }

        float top = 5 * d;
        float tabH = rowH - 10 * d;
        c.save();
        c.clipRect(viewportLeft, 0f, viewportRight, rowH);
        float x = leftPad - tabScrollX;
        for (int i = 0; i < tabs.size(); i++) {
            MainActivity.TabItem t = tabs.get(i);
            float tw = t.pinned ? pinnedW : regW;
            tw = Math.max(44 * d, tw);
            RectF r = new RectF(x, top, x + tw, top + tabH);
            if (r.right > viewportLeft - 2 * d && r.left < viewportRight + 2 * d) {
                boolean isActive = i == active;
                paint.setColor(isActive ? Ui.ELEV : (t.pinned ? Ui.SURFACE : Color.TRANSPARENT));
                c.drawRoundRect(r, 10 * d, 10 * d, paint);
                if (isActive) {
                    paint.setColor(Ui.BORDER); paint.setStyle(Paint.Style.STROKE); paint.setStrokeWidth(1 * d);
                    c.drawRoundRect(r, 10 * d, 10 * d, paint); paint.setStyle(Paint.Style.FILL);
                }
                // favicon / monogram
                float iconSize = 22 * d;
                float iconX = t.pinned ? x + (tw - iconSize) / 2 : x + 10 * d;
                float iconY = top + (tabH - iconSize) / 2;
                drawTabIcon(c, t, iconX, iconY, iconSize, d);
                if (t.pinned) {
                    paint.setColor(Ui.ACCENT);
                    c.drawCircle(x + tw - 8 * d, top + 8 * d, 2.4f * d, paint);
                    hits.add(hit(0, i, r));
                } else {
                    boolean narrow = tw < 86 * d;
                    if (!narrow) {
                        text.setColor(isActive ? Ui.TEXT : Ui.MUTED);
                        text.setTextSize(14.2f * d);
                        text.setTypeface(Typeface.create("sans-serif-medium", isActive ? Typeface.BOLD : Typeface.NORMAL));
                        String title = Ui.ellipsize(t.title == null || t.title.isEmpty() ? Ui.hostOf(t.url) : t.title, 28);
                        float tx = iconX + iconSize + 7 * d;
                        RectF tr = new RectF(tx, top, r.right - (isActive ? 26 * d : 8 * d), r.bottom);
                        c.save();
                        c.clipRect(tr);
                        Paint.FontMetrics fm = text.getFontMetrics();
                        float ty = tr.centerY() - (fm.ascent + fm.descent) / 2;
                        c.drawText(title, tx, ty, text);
                        c.restore();
                    }
                    hits.add(hit(0, i, r));
                    if (isActive) {
                        RectF cr = new RectF(r.right - 26 * d, top + 6 * d, r.right - 4 * d, top + tabH - 6 * d);
                        drawClose(c, cr.centerX(), cr.centerY(), 4.8f * d, Ui.MUTED);
                        hits.add(hit(1, i, cr));
                    }
                }
            }
            x += tw + gap;
        }
        c.restore();

        // Fixed "+" on the far right.
        RectF plus = new RectF(plusX, top, plusX + plusW, top + tabH);
        paint.setColor(Ui.ELEV);
        c.drawRoundRect(plus, 10 * d, 10 * d, paint);
        drawPlus(c, plus.centerX(), plus.centerY(), 6 * d, Ui.MUTED);
        hits.add(hit(2, -1, plus));

        if (priv) {
            float px = privateX;
            RectF pr = new RectF(px, top, Math.min(w - leftPad, px + privW), top + tabH);
            paint.setColor(Ui.ACCENT_SOFT);
            c.drawRoundRect(pr, 12 * d, 12 * d, paint);
            paint.setColor(Ui.ACCENT); paint.setStyle(Paint.Style.STROKE); paint.setStrokeWidth(1.1f * d);
            c.drawRoundRect(pr, 12 * d, 12 * d, paint); paint.setStyle(Paint.Style.FILL);
            text.setColor(Ui.ACCENT); text.setTextSize(11.8f * d); text.setTypeface(Typeface.create("sans-serif-medium", Typeface.BOLD));
            float tx = pr.left + 12 * d;
            Paint.FontMetrics fm = text.getFontMetrics();
            c.drawText("Private", tx, pr.centerY() - (fm.ascent + fm.descent) / 2, text);
            drawClose(c, pr.right - 13 * d, pr.centerY(), 3.8f * d, Ui.ACCENT);
            hits.add(hit(5, -1, pr));
        }
    }

    private void drawTabIcon(Canvas c, MainActivity.TabItem t, float x, float y, float size, float d) {
        float cx = x + size / 2, cy = y + size / 2;
        if (t.favicon != null) {
            paint.setColor(Ui.ACCENT_SOFT);
            c.drawCircle(cx, cy, size / 2 + 1.5f * d, paint);
            Path clip = new Path();
            clip.addCircle(cx, cy, size / 2, Path.Direction.CW);
            c.save();
            c.clipPath(clip);
            float scale = Math.max(size / (float) t.favicon.getWidth(), size / (float) t.favicon.getHeight());
            float bw = t.favicon.getWidth() * scale;
            float bh = t.favicon.getHeight() * scale;
            RectF dst = new RectF(cx - bw / 2, cy - bh / 2, cx + bw / 2, cy + bh / 2);
            paint.setFilterBitmap(true);
            c.drawBitmap(t.favicon, null, dst, paint);
            c.restore();
            return;
        }
        paint.setColor(Ui.ACCENT_SOFT);
        c.drawCircle(cx, cy, size / 2 + 1.5f * d, paint);
        String mono = monogram(t);
        text.setColor(Ui.ACCENT);
        text.setTextSize(12.5f * d);
        text.setTypeface(Typeface.create("sans-serif", Typeface.BOLD));
        text.setTextAlign(Paint.Align.CENTER);
        Paint.FontMetrics fm = text.getFontMetrics();
        c.drawText(mono, cx, cy - (fm.ascent + fm.descent) / 2, text);
        text.setTextAlign(Paint.Align.LEFT);
    }

    private String monogram(MainActivity.TabItem t) {
        if (t.isStart || t.url == null || t.url.isEmpty()) return "R";
        String u = Ui.hostOf(t.url);
        if (!u.isEmpty()) return u.substring(0, 1).toUpperCase();
        String title = t.title == null || t.title.isEmpty() ? "R" : t.title.trim();
        return title.substring(0, 1).toUpperCase();
    }

    private void drawToolbar(Canvas c, int w, float d, float y, float h) {
        float cy = y + h / 2;
        float strokeW = 2 * d;
        RectF pill = addressPillRect(w);
        addrPill.set(pill);
        paint.setColor(Ui.ELEV);
        c.drawRoundRect(pill, pill.height() / 2, pill.height() / 2, paint);
        paint.setColor(Ui.BORDER); paint.setStyle(Paint.Style.STROKE); paint.setStrokeWidth(1 * d);
        c.drawRoundRect(pill, pill.height() / 2, pill.height() / 2, paint); paint.setStyle(Paint.Style.FILL);
        // small globe/lock mark inside address pill
        drawMiniGlobe(c, pill.left + 18 * d, pill.centerY(), 5.5f * d, Ui.FAINT, 1.5f * d);
        // adblock shield + menu on the right
        float shieldX = w - 62 * d;
        float menuX = w - 24 * d;
        boolean ad = owner.adblockOn();
        drawShield(c, shieldX, cy, 9.2f * d, ad ? Ui.ACCENT : Ui.MUTED, strokeW, ad);
        hits.add(hit(4, 1, new RectF(shieldX - 20 * d, y, shieldX + 20 * d, y + h)));
        drawMenu(c, menuX, cy, 8.2f * d, Ui.TEXT, strokeW);
        hits.add(hit(4, 3, new RectF(menuX - 20 * d, y, menuX + 20 * d, y + h)));
    }

    private void drawMiniGlobe(Canvas c, float x, float cy, float r, int color, float sw) {
        stroke.setColor(color); stroke.setStrokeWidth(sw);
        c.drawCircle(x, cy, r, stroke);
        c.drawOval(new RectF(x - r * 0.46f, cy - r, x + r * 0.46f, cy + r), stroke);
        c.drawLine(x - r, cy, x + r, cy, stroke);
    }

    private RectHit hit(int kind, int index, RectF r) {
        RectHit h = new RectHit(); h.kind = kind; h.index = index; h.rect = r; return h;
    }

    private void drawChevron(Canvas c, float x, float cy, float r, boolean right, int color, float sw) {
        stroke.setColor(color); stroke.setStrokeWidth(sw);
        Path p = new Path();
        if (!right) { p.moveTo(x + r * 0.35f, cy - r); p.lineTo(x - r * 0.45f, cy); p.lineTo(x + r * 0.35f, cy + r); }
        else { p.moveTo(x - r * 0.35f, cy - r); p.lineTo(x + r * 0.45f, cy); p.lineTo(x - r * 0.35f, cy + r); }
        c.drawPath(p, stroke);
    }

    private void drawReload(Canvas c, float x, float cy, float r, int color, float sw) {
        stroke.setColor(color); stroke.setStrokeWidth(sw);
        RectF oval = new RectF(x - r, cy - r, x + r, cy + r);
        c.drawArc(oval, -50, 300, false, stroke);
        paint.setColor(color);
        Path p = new Path();
        p.moveTo(x + r * 0.78f, cy - r * 0.72f);
        p.lineTo(x + r * 1.18f, cy - r * 0.15f);
        p.lineTo(x + r * 0.48f, cy - r * 0.2f);
        p.close();
        c.drawPath(p, paint);
    }

    private void drawDownload(Canvas c, float x, float cy, float r, int color, float sw) {
        stroke.setColor(color); stroke.setStrokeWidth(sw);
        c.drawLine(x, cy - r, x, cy + r * 0.45f, stroke);
        Path p = new Path(); p.moveTo(x - r * 0.55f, cy - r * 0.05f); p.lineTo(x, cy + r * 0.5f); p.lineTo(x + r * 0.55f, cy - r * 0.05f); c.drawPath(p, stroke);
        c.drawLine(x - r * 0.85f, cy + r * 0.95f, x + r * 0.85f, cy + r * 0.95f, stroke);
    }

    private void drawShield(Canvas c, float x, float cy, float r, int color, float sw, boolean filled) {
        Path p = new Path();
        p.moveTo(x, cy - r);
        p.lineTo(x + r * 0.82f, cy - r * 0.62f);
        p.lineTo(x + r * 0.72f, cy + r * 0.25f);
        p.quadTo(x + r * 0.55f, cy + r * 0.85f, x, cy + r);
        p.quadTo(x - r * 0.55f, cy + r * 0.85f, x - r * 0.72f, cy + r * 0.25f);
        p.lineTo(x - r * 0.82f, cy - r * 0.62f);
        p.close();
        if (filled) { paint.setColor(color); c.drawPath(p, paint); }
        else { stroke.setColor(color); stroke.setStrokeWidth(sw); c.drawPath(p, stroke); }
    }

    private void drawGlobe(Canvas c, float x, float cy, float r, int color, float sw) {
        stroke.setColor(color); stroke.setStrokeWidth(sw);
        c.drawCircle(x, cy, r, stroke);
        RectF oval = new RectF(x - r * 0.48f, cy - r, x + r * 0.48f, cy + r);
        c.drawOval(oval, stroke);
        c.drawLine(x - r, cy, x + r, cy, stroke);
    }

    private void drawMenu(Canvas c, float x, float cy, float r, int color, float sw) {
        stroke.setColor(color); stroke.setStrokeWidth(sw);
        for (int i = -1; i <= 1; i++) c.drawLine(x - r, cy + i * r * 0.72f, x + r, cy + i * r * 0.72f, stroke);
    }

    private void drawPlus(Canvas c, float x, float y, float r, int color) {
        stroke.setColor(color); stroke.setStrokeWidth(1.9f * getResources().getDisplayMetrics().density);
        c.drawLine(x - r, y, x + r, y, stroke);
        c.drawLine(x, y - r, x, y + r, stroke);
    }

    private void drawClose(Canvas c, float x, float y, float r, int color) {
        stroke.setColor(color); stroke.setStrokeWidth(1.7f * getResources().getDisplayMetrics().density);
        c.drawLine(x - r, y - r, x + r, y + r, stroke);
        c.drawLine(x + r, y - r, x - r, y + r, stroke);
    }

    private RectHit topHitAt(float x, float y) {
        for (int i = hits.size() - 1; i >= 0; i--) {
            RectHit h = hits.get(i);
            if (h.rect != null && h.rect.contains(x, y)) return h;
        }
        return null;
    }

    private float clampScroll(float v) {
        return Math.max(0f, Math.min(maxTabScroll, v));
    }

    @Override
    public void computeScroll() {
        if (scroller != null && scroller.computeScrollOffset()) {
            tabScrollX = clampScroll(scroller.getCurrX());
            postInvalidateOnAnimation();
        }
    }

    @Override
    public boolean onTouchEvent(MotionEvent e) {
        float d = getResources().getDisplayMetrics().density;
        float tabRowH = 42 * d;
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                if (scroller != null) scroller.abortAnimation();
                if (velocityTracker != null) velocityTracker.recycle();
                velocityTracker = VelocityTracker.obtain();
                downX = e.getX(); downY = e.getY(); downTime = System.currentTimeMillis();
                longFired = false; movedFar = false; dragScroll = false; downTab = -1;
                downScrollX = tabScrollX;
                lastMoveX = downX;
                downHit = topHitAt(downX, downY);
                if (downHit != null && downHit.kind == 0) downTab = downHit.index;
                if (downTab >= 0) {
                    final int tab = downTab;
                    longRunnable = () -> {
                        if (!dragScroll && Math.abs(downX - e.getX()) < 12 * d && Math.abs(downY - e.getY()) < 12 * d) {
                            longFired = true;
                            owner.onTabLongPress(tab);
                        }
                    };
                    handler.postDelayed(longRunnable, 480);
                }
                return true;
            case MotionEvent.ACTION_MOVE:
                if (velocityTracker != null) velocityTracker.addMovement(e);
                float mdx = e.getX() - downX;
                float mdy = e.getY() - downY;
                if (!dragScroll) {
                    boolean inTabRow = downY < tabRowH;
                    if (inTabRow && maxTabScroll > 0f
                            && Math.abs(mdx) > touchSlop && Math.abs(mdx) > Math.abs(mdy) * 0.75f) {
                        dragScroll = true;
                        movedFar = true;
                        if (longRunnable != null) handler.removeCallbacks(longRunnable);
                    } else if (Math.abs(mdx) > touchSlop || Math.abs(mdy) > touchSlop) {
                        movedFar = true;
                        if (longRunnable != null) handler.removeCallbacks(longRunnable);
                    }
                }
                if (dragScroll) {
                    float delta = e.getX() - lastMoveX;
                    lastMoveX = e.getX();
                    tabScrollX = clampScroll(tabScrollX - delta);
                    invalidate();
                }
                return true;
            case MotionEvent.ACTION_CANCEL:
                if (longRunnable != null) handler.removeCallbacks(longRunnable);
                if (velocityTracker != null) { velocityTracker.recycle(); velocityTracker = null; }
                dragScroll = false;
                return true;
            case MotionEvent.ACTION_UP:
                if (velocityTracker != null) {
                    velocityTracker.addMovement(e);
                }
                if (longRunnable != null) handler.removeCallbacks(longRunnable);
                if (dragScroll) {
                    if (velocityTracker != null) {
                        velocityTracker.computeCurrentVelocity(1000);
                        float vx = velocityTracker.getXVelocity();
                        if (maxTabScroll > 0f) {
                            scroller.fling(Math.round(tabScrollX), 0, Math.round(-vx), 0,
                                    0, Math.round(maxTabScroll), 0, 0);
                            postInvalidateOnAnimation();
                        }
                    }
                    if (velocityTracker != null) { velocityTracker.recycle(); velocityTracker = null; }
                    dragScroll = false;
                    return true;
                }
                if (longFired) {
                    if (velocityTracker != null) { velocityTracker.recycle(); velocityTracker = null; }
                    return true;
                }
                if (downTab >= 0 && !movedFar && System.currentTimeMillis() - downTime >= 430) {
                    owner.onTabLongPress(downTab);
                    if (velocityTracker != null) { velocityTracker.recycle(); velocityTracker = null; }
                    return true;
                }
                if (velocityTracker != null) { velocityTracker.recycle(); velocityTracker = null; }
                if (movedFar) return true;
                RectHit h = downHit != null ? downHit : topHitAt(e.getX(), e.getY());
                if (h != null) {
                    if (h.kind == 0) owner.onTabSelected(h.index);
                    else if (h.kind == 1) owner.onTabClose(h.index);
                    else if (h.kind == 2) owner.onNewTab();
                    else if (h.kind == 3) owner.onNav(h.index);
                    else if (h.kind == 4) owner.onTool(h.index);
                    else if (h.kind == 5) owner.onClosePrivate();
                    return true;
                }
                return true;
        }
        return super.onTouchEvent(e);
    }
}
