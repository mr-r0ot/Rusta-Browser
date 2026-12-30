package com.rusta.browser;

import android.app.Activity;
import android.app.Dialog;
import android.content.Context;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

class Ui {
    static int BG = 0xFF151312;
    static int BAR = 0xFF1B1816;
    static int SURFACE = 0xFF211E1B;
    static int ELEV = 0xFF2B2622;
    static int CARD = 0xFF26211D;
    static int BORDER = 0xFF39312B;
    static int TEXT = 0xFFF6EFE8;
    static int MUTED = 0xFFA79C92;
    static int FAINT = 0xFF776E65;
    static int ACCENT = 0xFFE2764D;
    static int ACCENT_SOFT = 0xFF3E2B22;
    static int DANGER = 0xFFE06C5A;

    static void applyNormalTheme() {
        BG = 0xFF151312; BAR = 0xFF1B1816; SURFACE = 0xFF211E1B; ELEV = 0xFF2B2622;
        CARD = 0xFF26211D; BORDER = 0xFF39312B; TEXT = 0xFFF6EFE8; MUTED = 0xFFA79C92;
        FAINT = 0xFF776E65; ACCENT = 0xFFE2764D; ACCENT_SOFT = 0xFF3E2B22; DANGER = 0xFFE06C5A;
    }

    static void applyPrivateTheme() {
        BG = 0xFF120F1B; BAR = 0xFF1C162B; SURFACE = 0xFF201930; ELEV = 0xFF2C2244;
        CARD = 0xFF2A203D; BORDER = 0xFF4A3A6B; TEXT = 0xFFF7F1FF; MUTED = 0xFFB9A8DE;
        FAINT = 0xFF8E7DB8; ACCENT = 0xFF9B7BFF; ACCENT_SOFT = 0xFF35285A; DANGER = 0xFFFF6B81;
    }

    static int dp(Context c, float v) {
        return Math.round(TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v, c.getResources().getDisplayMetrics()));
    }

    static GradientDrawable round(int fill, float radiusDp, int strokeColor, float strokeDp, Context c) {
        GradientDrawable g = new GradientDrawable();
        g.setColor(fill);
        g.setCornerRadius(dp(c, radiusDp));
        if (strokeColor != 0) g.setStroke(Math.max(1, dp(c, strokeDp)), strokeColor);
        return g;
    }

    static GradientDrawable circle(int fill, int strokeColor, Context c) {
        GradientDrawable g = new GradientDrawable();
        g.setShape(GradientDrawable.OVAL);
        g.setColor(fill);
        if (strokeColor != 0) g.setStroke(Math.max(1, dp(c, 1)), strokeColor);
        return g;
    }

    static TextView text(Context c, String s, float sp, int color, boolean bold) {
        TextView t = new TextView(c);
        t.setText(s);
        t.setTextSize(sp);
        t.setTextColor(color);
        if (bold) t.setTypeface(Typeface.create("sans-serif-medium", Typeface.BOLD));
        return t;
    }

    static TextView button(Context c, String label, boolean primary) {
        TextView b = new TextView(c);
        b.setText(label);
        b.setTextSize(14);
        b.setGravity(Gravity.CENTER);
        b.setTypeface(Typeface.create("sans-serif-medium", Typeface.BOLD));
        b.setTextColor(primary ? Color.WHITE : TEXT);
        b.setBackground(round(primary ? ACCENT : ELEV, 12, primary ? 0 : BORDER, primary ? 0 : 1, c));
        b.setPadding(dp(c, 12), dp(c, 11), dp(c, 12), dp(c, 11));
        b.setClickable(true);
        b.setFocusable(true);
        return b;
    }

    static LinearLayout.LayoutParams lp(int w, int h) {
        return new LinearLayout.LayoutParams(w, h);
    }

    static LinearLayout.LayoutParams lpMatch() {
        return new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
    }

    static LinearLayout.LayoutParams lpWeight(float weight) {
        return new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, weight);
    }

    static Dialog dialog(Activity a, String title, boolean scrollable, float widthPct) {
        Dialog d = new Dialog(a);
        d.requestWindowFeature(Window.FEATURE_NO_TITLE);
        LinearLayout root = new LinearLayout(a);
        root.setId(0x7f0f0001);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackground(round(SURFACE, 18, BORDER, 1, a));
        root.setPadding(dp(a, 18), dp(a, 16), dp(a, 18), dp(a, 16));
        if (title != null) {
            TextView t = text(a, title, 21, TEXT, true);
            root.addView(t, lpMatch());
            TextView sub = text(a, "Rusta Browser", 11, MUTED, false);
            sub.setPadding(0, dp(a, 2), 0, dp(a, 10));
            root.addView(sub, lpMatch());
        }
        if (scrollable) {
            ScrollView sv = new ScrollView(a);
            sv.setId(0x7f0f0002);
            sv.setFillViewport(true);
            sv.addView(root, new ScrollView.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            d.setContentView(sv);
        } else {
            d.setContentView(root);
        }
        Window w = d.getWindow();
        if (w != null) {
            w.setBackgroundDrawableResource(android.R.color.transparent);
            w.addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND);
            WindowManager.LayoutParams lp = w.getAttributes();
            lp.width = (int) (a.getResources().getDisplayMetrics().widthPixels * widthPct);
            lp.height = ViewGroup.LayoutParams.WRAP_CONTENT;
            lp.dimAmount = 0.62f;
            w.setAttributes(lp);
            w.setBackgroundDrawableResource(android.R.color.transparent);
        }
        d.show();
        Window win = d.getWindow();
        if (win != null) {
            win.setLayout((int) (a.getResources().getDisplayMetrics().widthPixels * widthPct), ViewGroup.LayoutParams.WRAP_CONTENT);
        }
        View anim = scrollable ? d.findViewById(0x7f0f0002) : root;
        View target = anim != null ? anim : root;
        if (target != null) {
            target.setAlpha(0f);
            target.setTranslationY(dp(a, 18));
            target.animate().alpha(1f).translationY(0f).setDuration(220)
                    .setInterpolator(new android.view.animation.DecelerateInterpolator()).start();
        }
        return d;
    }

    static LinearLayout dialogRoot(Dialog d) {
        View v = d.findViewById(0x7f0f0001);
        return v instanceof LinearLayout ? (LinearLayout) v : null;
    }

    static TextView toggleChip(Context c, String label, boolean on) {
        TextView t = button(c, label + ": " + (on ? "On" : "Off"), on);
        if (on) t.setBackground(round(ACCENT, 12, 0, 0, c));
        return t;
    }

    static String hostOf(String url) {
        try {
            java.net.URI u = java.net.URI.create(url);
            String h = u.getHost();
            if (h == null) return "";
            return h.startsWith("www.") ? h.substring(4) : h;
        } catch (Exception e) {
            return "";
        }
    }

    static String originOf(String url) {
        try {
            java.net.URI u = java.net.URI.create(url);
            String scheme = u.getScheme();
            String host = u.getHost();
            if (scheme == null || host == null) return "";
            int port = u.getPort();
            return scheme + "://" + host + (port > 0 ? ":" + port : "");
        } catch (Exception e) {
            return "";
        }
    }

    static boolean isHttp(String u) {
        return u != null && (u.startsWith("http://") || u.startsWith("https://"));
    }

    static String ellipsize(String s, int max) {
        if (s == null) return "";
        s = s.trim();
        return s.length() <= max ? s : s.substring(0, Math.max(1, max - 1)) + "…";
    }
}
