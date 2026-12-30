package com.rusta.browser;

import android.Manifest;
import android.app.Activity;
import android.app.ActivityManager;
import android.app.AlertDialog;
import android.app.DownloadManager;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.provider.MediaStore;
import android.text.Editable;
import android.text.InputType;
import android.text.TextUtils;
import android.text.TextWatcher;
import android.util.Base64;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.webkit.CookieManager;
import android.webkit.DownloadListener;
import android.webkit.JavascriptInterface;
import android.webkit.URLUtil;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.webkit.WebStorage;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.PopupWindow;
import android.widget.ProgressBar;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;
import org.json.JSONArray;
import org.json.JSONObject;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URI;
import java.net.URL;
import java.net.URLEncoder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.UUID;

public class MainActivity extends Activity implements TopBarView.Owner, BottomBarView.Owner {
    static class TabItem {
        int id;
        String url = "";
        String title = "New Tab";
        String lastTitle = "";
        Bitmap favicon;
        boolean pinned = false;
        boolean isStart = true;
    }

    SharedPreferences prefs;
    SharedPreferences sessionPrefs;
    SharedPreferences dlPrefs;
    HistoryStore history;
    PasswordVault vault;
    Adblock adblock;
    VpnManager vpn;
    VpnPanel vpnPanel;
    Handler main = new Handler(Looper.getMainLooper());
    float d;

    FrameLayout root;
    FrameLayout topWrap;
    TopBarView topBar;
    BottomBarView bottomBar;
    EditText addrEdit;
    FrameLayout content;
    WebView webView;
    LinearLayout startView;
    EditText startSearch;

    final List<TabItem> tabs = new ArrayList<>();
    int active = 0;
    int nextTabId = 1;
    boolean privateMode = false;
    boolean errorMode = false;
    boolean internalErrorLoad = false;
    boolean updatingAddr = false;
    boolean bottomBarVisible = true;
    int bottomBarHeight = 0;
    int bottomScrollAccum = 0;
    long insetGuardUntil = 0L;
    String helperToken = "";
    long nextToken = 1;
    PendingPw pendingPw;
    String pendingErrorUrl = "";

    PopupWindow suggestPopup;
    List<HistoryStore.Entry> currentSuggestions = new ArrayList<>();

    android.app.Dialog downloadsDialog;
    LinearLayout downloadsBox;
    Runnable downloadsRefresh;
    final List<DownloadRowRef> downloadRows = new ArrayList<>();
    final Map<String, NativeDownload> nativeDownloads = new HashMap<>();

    android.app.Dialog settingsDialog;
    android.app.Dialog channelsDialog;

    static class PendingPw {
        long id;
        String origin, username, password, site;
    }

    static class DownloadRowRef {
        JSONObject entry;
        long id;
        String name, uri, mime;
        boolean done;
        String key;
        boolean nativeDl;
        LinearLayout row;
        TextView status, primary, secondary;
        ProgressBar progress;
        boolean success, running, missing;
        int pct;
    }

    static class NativeDownload {
        String key, url, name, mime, userAgent, cookie;
        volatile String state = "running";
        volatile String error = "";
        volatile String uri = "";
        volatile int pct = 0;
        volatile long got = 0, total = -1;
        volatile boolean canceled = false;
        volatile boolean done = false;
        volatile HttpURLConnection conn;
        volatile Uri mediaUri;
        volatile OutputStream out;
        Thread thread;
    }

    protected boolean isPrivateMode() { return false; }
    protected String sessionKey() { return "rusta_session"; }
    protected boolean isMainWindow() { return true; }
    protected boolean closeWindowOnLastTab() { return false; }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        privateMode = isPrivateMode();
        if (privateMode) Ui.applyPrivateTheme(); else Ui.applyNormalTheme();
        if (privateMode && Build.VERSION.SDK_INT >= 28) {
            try { WebView.setDataDirectorySuffix("rusta_private"); } catch (Throwable ignored) {}
        }
        super.onCreate(savedInstanceState);
        d = getResources().getDisplayMetrics().density;
        prefs = getSharedPreferences("rusta_prefs", MODE_PRIVATE);
        sessionPrefs = getSharedPreferences(sessionKey(), MODE_PRIVATE);
        dlPrefs = getSharedPreferences("rusta_downloads", MODE_PRIVATE);
        history = privateMode ? null : new HistoryStore(this);
        vault = new PasswordVault(this);
        adblock = new Adblock(this);
        vpn = new VpnManager(this, privateMode);
        Window w = getWindow();
        w.setStatusBarColor(Ui.BG);
        w.setNavigationBarColor(Ui.BG);
        buildUi();
        setupWebView();
        vpnPanel = new VpnPanel(this, vpn);
        // Clear any proxy override left behind by a previous VPN session before loading pages.
        try { vpn.applyProxy(this, false, null); } catch (Throwable ignored) {}
        if (!loadSession()) {
            TabItem t = new TabItem(); t.id = nextTabId++; t.isStart = true; t.title = "New Tab";
            tabs.add(t); active = 0;
        }
        showActiveTab();
        handleIntent(getIntent());
        if (!privateMode && isMainWindow() && !prefs.getBoolean("default_asked", false)) {
            main.postDelayed(this::showDefaultBrowserPrompt, 700);
        }
    }

    boolean isDefaultBrowser() {
        try {
            Intent probe = new Intent(Intent.ACTION_VIEW, Uri.parse("https://example.com/"));
            probe.addCategory(Intent.CATEGORY_BROWSABLE);
            android.content.pm.ResolveInfo ri = getPackageManager().resolveActivity(probe, PackageManager.MATCH_DEFAULT_ONLY);
            return ri != null && ri.activityInfo != null && getPackageName().equals(ri.activityInfo.packageName);
        } catch (Throwable t) { return false; }
    }

    void requestDefaultBrowser() {
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                android.app.role.RoleManager rm = (android.app.role.RoleManager) getSystemService(ROLE_SERVICE);
                if (rm != null && rm.isRoleAvailable(android.app.role.RoleManager.ROLE_BROWSER)) {
                    startActivityForResult(rm.createRequestRoleIntent(android.app.role.RoleManager.ROLE_BROWSER), 55);
                    return;
                }
            }
            Intent i = new Intent(android.provider.Settings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS);
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            startActivity(i);
        } catch (Throwable t) {
            try { startActivity(new Intent(android.provider.Settings.ACTION_SETTINGS)); } catch (Throwable ignored) {}
        }
    }

    void showDefaultBrowserPrompt() {
        if (privateMode || isDefaultBrowser() || isFinishing()) return;
        prefs.edit().putBoolean("default_asked", true).apply();
        android.app.Dialog dlg = Ui.dialog(this, "Make Rusta your browser?", false, 0.9f);
        LinearLayout body = Ui.dialogRoot(dlg);
        if (body == null) return;
        TextView desc = Ui.text(this, "Set Rusta as your default browser so links from other apps open here — with free VPN, ad blocking and low RAM.", 13.5f, Ui.MUTED, false);
        desc.setLineSpacing(0, 1.25f);
        body.addView(desc, Ui.lpMatch());
        TextView yes = Ui.button(this, "Yes, set as default", true);
        LinearLayout.LayoutParams ylp = Ui.lpMatch(); ylp.topMargin = Ui.dp(this, 16);
        yes.setOnClickListener(v -> { dlg.dismiss(); requestDefaultBrowser(); });
        body.addView(yes, ylp);
        TextView no = Ui.button(this, "Not now", false);
        LinearLayout.LayoutParams nlp = Ui.lpMatch(); nlp.topMargin = Ui.dp(this, 8);
        no.setOnClickListener(v -> dlg.dismiss());
        body.addView(no, nlp);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        handleIntent(intent);
    }

    void handleIntent(Intent intent) {
        if (intent == null) return;
        String action = intent.getAction();
        if (Intent.ACTION_VIEW.equals(action) && intent.getData() != null) {
            String u = intent.getData().toString();
            if (Ui.isHttp(u)) newWebTab(u);
        } else if (intent.hasExtra("url")) {
            String u = intent.getStringExtra("url");
            if (Ui.isHttp(u)) newWebTab(u);
        } else if (intent.hasExtra("importConfig")) {
            importConfigText(intent.getStringExtra("importConfig"));
        } else if (Intent.ACTION_SEND.equals(action) && intent.getStringExtra(Intent.EXTRA_TEXT) != null) {
            String txt = intent.getStringExtra(Intent.EXTRA_TEXT);
            if (txt != null && (txt.contains("vless://") || txt.contains("trojan://") || txt.contains("ss://"))) importConfigText(txt);
        }
    }

    void importConfigText(String text) {
        if (text == null) return;
        int added = 0;
        for (String line : text.split("\\r?\\n")) {
            line = line.trim();
            if (line.isEmpty()) continue;
            VpnManager.Server s = VpnManager.parseUri(line);
            if (s == null) continue;
            boolean dup = false;
            for (VpnManager.Server x : vpn.servers) if (x.key.equals(s.key)) { dup = true; break; }
            if (!dup) { s.tcpMs = 1; s.score = 60; vpn.servers.add(0, s); added++; }
        }
        if (added > 0) {
            if (!privateMode) vpn.saveServers();
            Toast.makeText(this, added + " config(s) imported", Toast.LENGTH_SHORT).show();
            if (vpnPanel != null) main.postDelayed(() -> vpnPanel.show(), 350);
        } else {
            Toast.makeText(this, "No valid supported config found", Toast.LENGTH_LONG).show();
        }
    }

    // ---------------------------------------------------------------- UI build

    void buildUi() {
        root = new FrameLayout(this);
        root.setBackgroundColor(Ui.BG);
        LinearLayout col = new LinearLayout(this);
        col.setOrientation(LinearLayout.VERTICAL);
        col.setBackgroundColor(Ui.BG);

        topWrap = new FrameLayout(this);
        topBar = new TopBarView(this, this);
        topWrap.addView(topBar, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, topBar.preferredHeight()));

        addrEdit = new EditText(this);
        addrEdit.setSingleLine(true);
        addrEdit.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14);
        addrEdit.setTextColor(Ui.TEXT);
        addrEdit.setHintTextColor(Ui.FAINT);
        addrEdit.setHint("Search or URL");
        addrEdit.setBackgroundColor(Color.TRANSPARENT);
        addrEdit.setPadding(0, 0, 0, 0);
        addrEdit.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        addrEdit.setImeOptions(EditorInfo.IME_ACTION_GO);
        addrEdit.setSelectAllOnFocus(false);
        addrEdit.setShowSoftInputOnFocus(true);
        topWrap.addView(addrEdit, new FrameLayout.LayoutParams(Ui.dp(this, 200), Ui.dp(this, 30)));
        topWrap.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> positionAddress());

        content = new FrameLayout(this);
        content.setBackgroundColor(Ui.BG);
        startView = buildStartView();

        bottomBar = new BottomBarView(this, this);
        bottomBarHeight = bottomBar.preferredHeight();
        bottomBar.setElevation(Ui.dp(this, 8));
        col.addView(topWrap, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, topBar.preferredHeight()));
        col.addView(content, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));
        root.addView(col, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        FrameLayout.LayoutParams barLp = new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, bottomBarHeight);
        barLp.gravity = Gravity.BOTTOM;
        root.addView(bottomBar, barLp);
        bottomBar.bringToFront();
        // The page extends behind the floating bottom bar; padding keeps content tappable above it.
        View scInit = startView == null ? null : startView.getParent() instanceof View ? (View) startView.getParent() : null;
        if (scInit != null) scInit.setPadding(0, 0, 0, bottomBarHeight);
        setContentView(root);

        addrEdit.addTextChangedListener(new TextWatcher() {
            @Override public void beforeTextChanged(CharSequence s, int a, int b, int c) {}
            @Override public void onTextChanged(CharSequence s, int a, int b, int c) {}
            @Override public void afterTextChanged(Editable s) {
                if (updatingAddr) return;
                if (addrEdit == null || !addrEdit.hasFocus()) { hideSuggestions(); return; }
                String query = s == null ? "" : s.toString().trim();
                if (query.isEmpty()) { hideSuggestions(); return; }
                TabItem at = activeTab();
                String current = at == null || at.isStart || at.url == null ? "" : at.url;
                if (!current.isEmpty() && (query.equalsIgnoreCase(current) || query.equalsIgnoreCase(compactUrl(current)))) {
                    hideSuggestions();
                    return;
                }
                updateSuggestions(query);
            }
        });
        addrEdit.setOnEditorActionListener((v, actionId, event) -> {
            boolean enter = actionId == EditorInfo.IME_ACTION_GO || actionId == EditorInfo.IME_ACTION_DONE
                    || (event != null && event.getKeyCode() == KeyEvent.KEYCODE_ENTER && event.getAction() == KeyEvent.ACTION_DOWN);
            if (enter) {
                hideSuggestions();
                String text = addrEdit.getText().toString();
                if (!text.trim().isEmpty()) navigateFromAddress(text);
                return true;
            }
            return false;
        });
        addrEdit.setOnKeyListener((v, keyCode, event) -> {
            if (keyCode == KeyEvent.KEYCODE_ENTER && event.getAction() == KeyEvent.ACTION_DOWN) {
                hideSuggestions();
                String text = addrEdit.getText().toString();
                if (!text.trim().isEmpty()) navigateFromAddress(text);
                return true;
            }
            return false;
        });
        addrEdit.setOnFocusChangeListener((v, hasFocus) -> {
            TabItem at = activeTab();
            if (hasFocus) {
                if (at != null && !at.isStart && Ui.isHttp(at.url)) {
                    updatingAddr = true;
                    addrEdit.setText(at.url);
                    addrEdit.selectAll();
                    updatingAddr = false;
                }
                // Suggestions appear only after the user actually types, never just because the
                // address bar received focus or a new page finished loading.
                hideSuggestions();
            } else {
                hideSuggestions();
                if (at != null && !at.isStart) setAddressText(at.url);
            }
        });
    }

    void positionAddress() {
        if (topWrap == null || addrEdit == null) return;
        int w = topWrap.getWidth();
        if (w <= 0) return;
        android.graphics.RectF pill = topBar.addressPillRect(w);
        FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) addrEdit.getLayoutParams();
        lp.leftMargin = (int) pill.left + Ui.dp(this, 40);
        lp.rightMargin = (int) (w - pill.right) + Ui.dp(this, 12);
        lp.topMargin = (int) pill.top + Ui.dp(this, 4);
        lp.height = (int) (pill.height() - Ui.dp(this, 6));
        lp.width = ViewGroup.LayoutParams.MATCH_PARENT;
        lp.gravity = Gravity.TOP | Gravity.START;
        addrEdit.setLayoutParams(lp);
    }

    LinearLayout buildStartView() {
        ScrollView sv = new ScrollView(this);
        sv.setFillViewport(true);
        sv.setBackgroundColor(Ui.BG);
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setGravity(Gravity.CENTER_HORIZONTAL);
        box.setPadding(Ui.dp(this, 24), Ui.dp(this, 46), Ui.dp(this, 24), Ui.dp(this, 26));
        box.setBackgroundColor(Ui.BG);

        ImageView logo = new ImageView(this);
        logo.setImageResource(R.mipmap.ic_launcher);
        int sz = Ui.dp(this, 92);
        LinearLayout.LayoutParams llp = new LinearLayout.LayoutParams(sz, sz);
        box.addView(logo, llp);

        TextView title = Ui.text(this, privateMode ? "Rusta Private" : "Rusta", 32, Ui.TEXT, true);
        title.setGravity(Gravity.CENTER);
        title.setPadding(0, Ui.dp(this, 10), 0, 0);
        box.addView(title);

        TextView tag = Ui.text(this, privateMode ? "Private window · VPN ready · nothing saved" : "A calmer way to browse.", 14, Ui.MUTED, false);
        tag.setGravity(Gravity.CENTER);
        tag.setPadding(0, Ui.dp(this, 4), 0, Ui.dp(this, 24));
        box.addView(tag);

        startSearch = new EditText(this);
        startSearch.setSingleLine(true);
        startSearch.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        startSearch.setTextColor(Ui.TEXT);
        startSearch.setHintTextColor(Ui.FAINT);
        startSearch.setHint(privateMode ? "Search privately or type a URL" : "Search " + engineLabel() + " or type a URL");
        startSearch.setBackground(Ui.round(Ui.SURFACE, 15, Ui.BORDER, 1, this));
        startSearch.setPadding(Ui.dp(this, 16), Ui.dp(this, 13), Ui.dp(this, 16), Ui.dp(this, 13));
        startSearch.setImeOptions(EditorInfo.IME_ACTION_GO);
        startSearch.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        LinearLayout.LayoutParams slp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        slp.topMargin = Ui.dp(this, 4);
        box.addView(startSearch, slp);
        startSearch.setOnEditorActionListener((v, actionId, event) -> {
            String q = startSearch.getText().toString().trim();
            if (!q.isEmpty()) {
                navigateFromAddress(q);
                startSearch.setText("");
                hideKeyboard(startSearch);
            }
            return true;
        });

        LinearLayout quick = new LinearLayout(this);
        quick.setOrientation(LinearLayout.HORIZONTAL);
        quick.setGravity(Gravity.CENTER);
        LinearLayout.LayoutParams qlp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        qlp.topMargin = Ui.dp(this, 18);
        String[][] links = {{"YouTube", "https://www.youtube.com/"}, {"Google", "https://www.google.com/"}, {"GitHub", "https://github.com/mr-r0ot/Rusta-Browser"}};
        for (String[] l : links) {
            TextView chip = Ui.button(this, l[0], false);
            chip.setTextSize(13);
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
            lp.setMargins(Ui.dp(this, 4), 0, Ui.dp(this, 4), 0);
            final String url = l[1];
            chip.setOnClickListener(v -> newWebTab(url));
            quick.addView(chip, lp);
        }
        box.addView(quick, qlp);

        TextView star = Ui.text(this, "★  Star Rusta on GitHub  ·  github.com/mr-r0ot/Rusta-Browser", 12, Ui.ACCENT, true);
        star.setGravity(Gravity.CENTER);
        star.setPadding(0, Ui.dp(this, 26), 0, 0);
        star.setOnClickListener(v -> newWebTab("https://github.com/mr-r0ot/Rusta-Browser"));
        box.addView(star);

        TextView foot = Ui.text(this, privateMode ? "No history, passwords or VPN scores are saved from this window." : "Native Rust browser · Free unlimited VPN · Fast, low-RAM tabs", 11, Ui.FAINT, false);
        foot.setGravity(Gravity.CENTER);
        foot.setPadding(0, Ui.dp(this, 10), 0, 0);
        box.addView(foot);

        sv.addView(box, new ScrollView.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return (LinearLayout) sv.getChildAt(0);
    }

    View startContainer() { return (View) startView.getParent(); }

    // ---------------------------------------------------------------- WebView

    void setupWebView() {
        webView = new WebView(this);
        webView.setBackgroundColor(Ui.BG);
        WebSettings s = webView.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setDatabaseEnabled(true);
        s.setMediaPlaybackRequiresUserGesture(false);
        s.setSupportZoom(true);
        s.setBuiltInZoomControls(true);
        s.setDisplayZoomControls(false);
        s.setMixedContentMode(WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE);
        s.setLoadWithOverviewMode(false);
        s.setUseWideViewPort(true);
        s.setAllowFileAccess(true);
        s.setJavaScriptCanOpenWindowsAutomatically(true);
        if (Build.VERSION.SDK_INT >= 26) s.setSafeBrowsingEnabled(false);
        String ua = s.getUserAgentString();
        if (ua != null && !ua.contains("RustaAndroid")) s.setUserAgentString(ua + " RustaAndroid/0.2");
        webView.setWebViewClient(new RustaClient());
        webView.setWebChromeClient(new WebChromeClient() {
            @Override public void onProgressChanged(WebView view, int newProgress) {
                TabItem t = activeTab();
                if (t != null) t.lastTitle = String.valueOf(newProgress);
            }
            @Override public void onReceivedIcon(WebView view, Bitmap icon) {
                TabItem t = activeTab();
                if (t != null && icon != null) {
                    t.favicon = icon;
                    topBar.invalidate();
                }
            }
        });
        webView.setDownloadListener(new DownloadListener() {
            @Override public void onDownloadStart(String url, String userAgent, String contentDisposition, String mimetype, long contentLength) {
                downloadRequested(url, userAgent, contentDisposition, mimetype, contentLength);
            }
        });
        webView.addJavascriptInterface(new Bridge(), "RustaBridge");
        webView.setPadding(0, 0, 0, bottomBarHeight);
        webView.setOnScrollChangeListener((v, scrollX, scrollY, oldScrollX, oldScrollY) -> {
            if (addrEdit != null && addrEdit.hasFocus()) return;
            if (System.currentTimeMillis() < insetGuardUntil) { bottomScrollAccum = 0; return; }
            int dy = scrollY - oldScrollY;
            if (dy == 0) {
                if (scrollY <= 0 && !bottomBarVisible) showBottomBar(true);
                return;
            }
            bottomScrollAccum += dy;
            int threshold = Ui.dp(this, 12);
            if (bottomScrollAccum > threshold) {
                if (scrollY > Ui.dp(this, 20) && bottomBarVisible) hideBottomBar(true);
                bottomScrollAccum = 0;
            } else if (bottomScrollAccum < -threshold || scrollY <= 0) {
                if (!bottomBarVisible) showBottomBar(true);
                bottomScrollAccum = 0;
            }
        });
        content.addView(webView, 0, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        webView.setVisibility(View.GONE);
    }

    void applyBottomInset(int inset) {
        insetGuardUntil = System.currentTimeMillis() + 380;
        if (webView != null) {
            webView.setPadding(webView.getPaddingLeft(), webView.getPaddingTop(), webView.getPaddingRight(), inset);
        }
        if (startView != null && startView.getParent() instanceof View) {
            View sc = (View) startView.getParent();
            sc.setPadding(sc.getPaddingLeft(), sc.getPaddingTop(), sc.getPaddingRight(), inset);
        }
    }

    void hideBottomBar(boolean animate) {
        if (bottomBar == null || !bottomBarVisible) return;
        bottomBarVisible = false;
        bottomBar.animate().cancel();
        float target = bottomBarHeight > 0 ? bottomBarHeight : bottomBar.getHeight();
        if (animate) {
            bottomBar.animate().translationY(target).setDuration(170)
                    .setInterpolator(new android.view.animation.DecelerateInterpolator())
                    .withEndAction(() -> { if (!bottomBarVisible) applyBottomInset(0); })
                    .start();
        } else {
            bottomBar.setTranslationY(target);
            applyBottomInset(0);
        }
    }

    void showBottomBar(boolean animate) {
        if (bottomBar == null || bottomBarVisible) return;
        bottomBarVisible = true;
        bottomBar.animate().cancel();
        float hidden = bottomBarHeight > 0 ? bottomBarHeight : bottomBar.getHeight();
        if (animate) {
            applyBottomInset(bottomBarHeight);
            bottomBar.animate().translationY(0f).setDuration(190)
                    .setInterpolator(new android.view.animation.DecelerateInterpolator()).start();
        } else {
            bottomBar.setTranslationY(0f);
            applyBottomInset(bottomBarHeight);
        }
    }

    void resetBottomBar() {
        bottomScrollAccum = 0;
        if (bottomBar == null) return;
        bottomBarVisible = false;
        bottomBar.animate().cancel();
        showBottomBar(false);
    }

    class RustaClient extends WebViewClient {
        @Override
        public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
            String u = request.getUrl() == null ? "" : request.getUrl().toString();
            if (u.startsWith("https://rusta.local")) return false;
            if (Ui.isHttp(u) || u.startsWith("file:") || u.startsWith("about:")) return false;
            return true;
        }

        @Override
        public void onPageStarted(WebView view, String url, Bitmap favicon) {
            if (internalErrorLoad) return;
            if (url != null && url.startsWith("https://rusta.local")) return;
            errorMode = false;
            TabItem t = activeTab();
            if (t == null) return;
            if (Ui.isHttp(url)) {
                t.isStart = false;
                t.url = url;
                if (t.title == null || t.title.isEmpty() || t.title.equals("New Tab")) t.title = Ui.hostOf(url);
            }
            helperToken = Long.toHexString(System.nanoTime()) + Integer.toHexString((int) (nextToken++ * 7919));
            pendingPw = null;
            hideSuggestions();
            if (!updatingAddr && addrEdit != null && !addrEdit.hasFocus()) setAddressText(url);
            topBar.invalidate();
            if (bottomBar != null) bottomBar.invalidate();
        }

        @Override
        public void onPageFinished(WebView view, String url) {
            TabItem t = activeTab();
            if (t == null) return;
            if (internalErrorLoad || (url != null && url.startsWith("https://rusta.local"))) {
                webView.setVisibility(View.VISIBLE);
                startContainer().setVisibility(View.GONE);
                topBar.invalidate();
                return;
            }
            String title = view.getTitle();
            if (title != null && !title.trim().isEmpty()) t.title = title.trim();
            String cur = view.getUrl();
            if (Ui.isHttp(cur)) t.url = cur;
            if (!addrEdit.hasFocus()) setAddressText(t.url);
            if (prefs.getBoolean("adblock", true)) view.evaluateJavascript(Adblock.COSMETIC_JS, null);
            if (!privateMode) {
                if (prefs.getBoolean("history", true) && history != null && !errorMode && Ui.isHttp(t.url)) {
                    history.record(t.url, t.title, true);
                }
                if (prefs.getBoolean("passwords", true)) {
                    injectPasswordHelper();
                    offerPasswordFill();
                }
            }
            saveSession();
            topBar.invalidate();
        }

        @Override
        public void onReceivedError(WebView view, WebResourceRequest request, WebResourceError error) {
            if (request != null && request.isForMainFrame()) {
                String errUrl = request.getUrl() == null ? "" : request.getUrl().toString();
                TabItem t = activeTab();
                String current = t == null ? "" : (t.url == null ? "" : t.url);
                String viewUrl = view.getUrl() == null ? "" : view.getUrl();
                // A late error from the tab we just left must not overwrite the newly selected tab.
                if (!errUrl.isEmpty() && !errUrl.equals(current) && !errUrl.equals(viewUrl)) return;
                showErrorPage(errUrl, error == null ? "" : String.valueOf(error.getDescription()));
            }
        }

        @Override
        public void onReceivedHttpError(WebView view, WebResourceRequest request, WebResourceResponse errorResponse) {
            if (request != null && request.getUrl() != null && request.getUrl().toString().startsWith("https://rusta.local")) return;
            if (request != null && request.isForMainFrame() && !errorMode) {
                String errUrl = request.getUrl() == null ? "" : request.getUrl().toString();
                TabItem t = activeTab();
                String current = t == null ? "" : (t.url == null ? "" : t.url);
                String viewUrl = view.getUrl() == null ? "" : view.getUrl();
                if (!errUrl.isEmpty() && !errUrl.equals(current) && !errUrl.equals(viewUrl)) return;
                int code = errorResponse == null ? 0 : errorResponse.getStatusCode();
                showErrorPage(errUrl, "HTTP " + code);
            }
        }

        @Override
        public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) {
            try {
                if (prefs.getBoolean("adblock", true)) {
                    String u = request.getUrl() == null ? "" : request.getUrl().toString();
                    if (adblock.shouldBlock(u)) {
                        return new WebResourceResponse("text/plain", "utf-8", 403, "Blocked", null, new ByteArrayInputStream(new byte[0]));
                    }
                }
            } catch (Throwable ignored) {}
            return null;
        }
    }

    void showErrorPage(String url, String desc) {
        errorMode = true;
        internalErrorLoad = true;
        pendingErrorUrl = url;
        TabItem t = activeTab();
        String host = Ui.hostOf(url);
        if (host.isEmpty()) host = Ui.ellipsize(url, 48);
        if (t != null) {
            t.url = url;
            t.title = host;
            t.favicon = null;
            if (!addrEdit.hasFocus()) setAddressText(url);
        }
        String html = "<!doctype html><html><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'>"
                + "<style>html,body{margin:0;height:100%;background:#171514;color:#f6efe8;font-family:-apple-system,Segoe UI,Roboto,sans-serif}"
                + ".wrap{height:100%;display:flex;flex-direction:column;align-items:center;justify-content:center;padding:28px;box-sizing:border-box;text-align:center}"
                + ".badge{width:64px;height:64px;border-radius:20px;background:#3a2a22;display:flex;align-items:center;justify-content:center;font-size:32px;font-weight:800;color:#db6b43;margin-bottom:20px}"
                + "h1{font-size:23px;margin:0 0 8px}p{color:#a79c92;font-size:14px;line-height:1.6;margin:0 0 22px;max-width:340px}"
                + "button{background:#db6b43;color:white;border:0;border-radius:13px;padding:14px 30px;font-size:15px;font-weight:700}"
                + ".hint{color:#776e65;font-size:12px;margin-top:16px;max-width:300px}</style></head><body><div class='wrap'>"
                + "<div class='badge'>R</div><h1>Rusta could not open this page</h1><p>" + escapeHtml(host)
                + " did not answer.<br>Check your connection or turn on Rusta VPN, then try again.</p>"
                + "<button onclick='RustaBridge.retry()'>Try again</button>"
                + "<button onclick='RustaBridge.openVpn()' style='background:transparent;color:#db6b43;border:1px solid #4a3a32;margin-left:8px'>Open Rusta VPN</button>"
                + "<div class='hint'>This site may be blocked on your network. Turn on Rusta VPN or import a config, then try again.</div></div></body></html>";
        webView.loadDataWithBaseURL("https://rusta.local/", html, "text/html", "utf-8", null);
        webView.setVisibility(View.VISIBLE);
        startContainer().setVisibility(View.GONE);
        if (addrEdit != null) {
            setAddressText(url);
            if (addrEdit.hasFocus()) addrEdit.selectAll();
        }
        topBar.invalidate();
    }

    static String escapeHtml(String s) {
        if (s == null) return "";
        return s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;");
    }

    // ---------------------------------------------------------------- Navigation / tabs

    TabItem activeTab() {
        if (active < 0 || active >= tabs.size()) return null;
        return tabs.get(active);
    }

    String searchUrl(String q) {
        String eng = prefs.getString("engine", "google");
        try {
            String enc = URLEncoder.encode(q, "UTF-8");
            if (eng.equals("bing")) return "https://www.bing.com/search?q=" + enc;
            if (eng.equals("ddg")) return "https://duckduckgo.com/?q=" + enc;
            return "https://www.google.com/search?q=" + enc;
        } catch (Exception e) { return "https://www.google.com/search?q=" + q; }
    }

    String resolveInput(String raw) {
        String s = raw == null ? "" : raw.trim();
        if (s.isEmpty()) return "";
        if (Ui.isHttp(s)) return s;
        if (s.startsWith("file:") || s.startsWith("about:")) return s;
        if (!s.contains(" ") && s.contains(".") && !s.contains("://")) return "https://" + s;
        return searchUrl(s);
    }

    void navigateFromAddress(String raw) {
        String url = resolveInput(raw);
        if (url.isEmpty()) return;
        hideKeyboard(addrEdit);
        addrEdit.clearFocus();
        navigateTo(url);
    }

    void focusPage() {
        try {
            if (webView != null) webView.requestFocus();
            if (addrEdit != null) { addrEdit.clearFocus(); hideKeyboard(addrEdit); }
            if (startSearch != null) hideKeyboard(startSearch);
        } catch (Throwable ignored) {}
    }

    void navigateTo(String url) {
        TabItem t = activeTab();
        if (t == null) return;
        dismissTransientDialogs();
        errorMode = false;
        internalErrorLoad = false;
        hideSuggestions();
        t.isStart = false;
        t.url = url;
        t.title = Ui.hostOf(url);
        t.favicon = null;
        showWebForTab(t);
        setAddressText(url);
        webView.loadUrl(url);
        focusPage();
        topBar.invalidate();
        saveSession();
    }

    void newWebTab(String url) { newWebTab(url, false); }

    void newWebTab(String url, boolean reuseCurrentStart) {
        if (reuseCurrentStart) {
            TabItem t = activeTab();
            if (t != null) {
                t.isStart = false; t.url = url; t.title = Ui.hostOf(url); t.favicon = null;
                errorMode = false;
                showWebForTab(t);
                webView.loadUrl(url);
                return;
            }
        }
        TabItem cur = activeTab();
        TabItem t = new TabItem();
        t.id = nextTabId++;
        t.isStart = false;
        t.url = url;
        t.title = Ui.hostOf(url);
        if (cur != null && cur.isStart && cur.url.isEmpty()) {
            tabs.set(active, t);
        } else {
            tabs.add(t);
            active = tabs.size() - 1;
        }
        errorMode = false;
        internalErrorLoad = false;
        hideSuggestions();
        showWebForTab(t);
        setAddressText(url);
        topBar.invalidate();
        if (Ui.isHttp(url)) webView.loadUrl(url);
        focusPage();
        saveSession();
    }

    void showWebForTab(TabItem t) {
        resetBottomBar();
        View sc = startContainer();
        if (sc.getParent() instanceof ViewGroup) ((ViewGroup) sc.getParent()).removeView(sc);
        if (webView.getParent() instanceof ViewGroup) ((ViewGroup) webView.getParent()).removeView(webView);
        content.addView(webView, 0, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        webView.setVisibility(View.VISIBLE);
        webView.bringToFront();
        webView.setAlpha(0f);
        webView.animate().alpha(1f).setDuration(190).setInterpolator(new android.view.animation.DecelerateInterpolator()).start();
    }

    void newStartTab() {
        if (activeTab() != null && activeTab().isStart && activeTab().url.isEmpty()) {
            showActiveTab();
            return;
        }
        dismissTransientDialogs();
        TabItem t = new TabItem();
        t.id = nextTabId++;
        t.isStart = true;
        t.title = "New Tab";
        tabs.add(t);
        active = tabs.size() - 1;
        errorMode = false;
        showActiveTab();
        topBar.invalidate();
        saveSession();
    }

    void selectTab(int i) {
        if (i < 0 || i >= tabs.size() || i == active) return;
        dismissTransientDialogs();
        active = i;
        errorMode = false;
        hideSuggestions();
        showActiveTab();
        topBar.invalidate();
        if (bottomBar != null) bottomBar.invalidate();
    }

    void showActiveTab() {
        TabItem t = activeTab();
        if (t == null) return;
        hideSuggestions();
        resetBottomBar();
        if (t.isStart) {
            webView.stopLoading();
            if (webView.getParent() instanceof ViewGroup) ((ViewGroup) webView.getParent()).removeView(webView);
            webView.setVisibility(View.GONE);
            View sc = startContainer();
            if (sc.getParent() instanceof ViewGroup) ((ViewGroup) sc.getParent()).removeView(sc);
            content.addView(sc, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            sc.setVisibility(View.VISIBLE);
            sc.bringToFront();
            sc.setAlpha(0f);
            sc.animate().alpha(1f).setDuration(190).setInterpolator(new android.view.animation.DecelerateInterpolator()).start();
            setAddressText("");
            if (startSearch != null) startSearch.setHint(privateMode ? "Search privately or type a URL" : "Search " + engineLabel() + " or type a URL");
            topBar.invalidate();
        } else {
            String url = t.url;
            errorMode = false;
            internalErrorLoad = false;
            showWebForTab(t);
            setAddressText(url);
            if (Ui.isHttp(url)) webView.loadUrl(url);
            else if (url.startsWith("file:") || url.startsWith("about:")) webView.loadUrl(url);
            focusPage();
            topBar.invalidate();
        }
        updateAddressHint();
    }

    String engineLabel() {
        String eng = prefs.getString("engine", "google");
        if (eng.equals("bing")) return "Bing";
        if (eng.equals("ddg")) return "DuckDuckGo";
        return "Google";
    }

    static String compactUrl(String s) {
        if (s == null) return "";
        if (!Ui.isHttp(s)) return s;
        String host = Ui.hostOf(s);
        return host.isEmpty() ? s : host;
    }

    void setAddressText(String s) {
        if (addrEdit == null) return;
        String shown = s == null ? "" : s;
        if (!addrEdit.hasFocus() && Ui.isHttp(shown)) shown = compactUrl(shown);
        updatingAddr = true;
        addrEdit.setText(shown);
        addrEdit.setSelection(addrEdit.getText().length());
        updatingAddr = false;
    }

    void updateAddressHint() {
        if (addrEdit != null) addrEdit.setHint("Search or URL");
    }

    void saveSession() {
        if (privateMode) return;
        try {
            JSONArray a = new JSONArray();
            for (TabItem t : tabs) {
                JSONObject o = new JSONObject();
                o.put("id", t.id);
                o.put("url", t.url == null ? "" : t.url);
                o.put("title", t.title == null ? "" : t.title);
                o.put("pinned", t.pinned);
                o.put("start", t.isStart);
                a.put(o);
            }
            int activeId = activeTab() == null ? 0 : activeTab().id;
            sessionPrefs.edit().putString("tabs", a.toString()).putInt("active", activeId).apply();
            if (nextTabId > 0) sessionPrefs.edit().putInt("nextId", nextTabId).apply();
        } catch (Exception ignored) {}
    }

    boolean loadSession() {
        if (privateMode) return false;
        try {
            String s = sessionPrefs.getString("tabs", null);
            if (s == null) return false;
            JSONArray a = new JSONArray(s);
            tabs.clear();
            int activeId = sessionPrefs.getInt("active", 0);
            for (int i = 0; i < a.length(); i++) {
                JSONObject o = a.getJSONObject(i);
                TabItem t = new TabItem();
                t.id = o.optInt("id", i + 1);
                t.url = o.optString("url", "");
                t.title = o.optString("title", "New Tab");
                t.pinned = o.optBoolean("pinned", false);
                t.isStart = o.optBoolean("start", t.url.isEmpty());
                if (t.isStart || !Ui.isHttp(t.url)) t.isStart = t.url.isEmpty();
                tabs.add(t);
                if (t.id == activeId) active = tabs.size() - 1;
                nextTabId = Math.max(nextTabId, t.id + 1);
            }
            // pinned tabs first
            List<TabItem> pinned = new ArrayList<>(), rest = new ArrayList<>();
            for (TabItem t : tabs) (t.pinned ? pinned : rest).add(t);
            tabs.clear(); tabs.addAll(pinned); tabs.addAll(rest);
            int aid = activeId; active = 0;
            for (int i = 0; i < tabs.size(); i++) if (tabs.get(i).id == aid) active = i;
            nextTabId = Math.max(nextTabId, sessionPrefs.getInt("nextId", 1));
            return !tabs.isEmpty();
        } catch (Exception e) {
            return false;
        }
    }

    void updateAddressForActive() {
        TabItem t = activeTab();
        if (t != null && addrEdit != null && !addrEdit.hasFocus()) setAddressText(t.isStart ? "" : t.url);
    }

    // ---------------------------------------------------------------- TopBar callbacks

    @Override public List<TabItem> tabs() { return tabs; }
    @Override public int activeIndex() { return active; }
    @Override public boolean adblockOn() { return prefs.getBoolean("adblock", true); }
    @Override public boolean vpnConnected() { return vpn != null && vpn.connected; }
    @Override public boolean isPrivate() { return privateMode; }
    @Override public void onClosePrivate() { finish(); }
    @Override public void onTabSelected(int i) { selectTab(i); }

    @Override public void onTabLongPress(int i) {
        if (i < 0 || i >= tabs.size()) return;
        final TabItem t = tabs.get(i);
        final boolean hasOthers = tabs.size() > 1;
        final android.app.Dialog dlg = Ui.dialog(this, Ui.ellipsize(t.title == null || t.title.isEmpty() ? "Tab" : t.title, 28), false, 0.9f);
        LinearLayout body = Ui.dialogRoot(dlg);
        if (body == null) return;
        TextView pin = Ui.button(this, t.pinned ? "Unpin tab" : "Pin tab", false);
        pin.setGravity(Gravity.CENTER);
        pin.setOnClickListener(v -> { dlg.dismiss(); t.pinned = !t.pinned; reorderPins(); topBar.invalidate(); saveSession(); });
        body.addView(pin, Ui.lpMatch());
        if (!privateMode) {
            TextView move = Ui.button(this, "Move to window", false);
            move.setGravity(Gravity.CENTER);
            move.setOnClickListener(v -> {
                dlg.dismiss();
                moveTabToWindow(i);
            });
            LinearLayout.LayoutParams mlp = Ui.lpMatch(); mlp.topMargin = Ui.dp(this, 8);
            body.addView(move, mlp);
        }
        if (hasOthers) {
            TextView close = Ui.button(this, "Close tab", false);
            close.setOnClickListener(v -> { dlg.dismiss(); closeTab(i); });
            LinearLayout.LayoutParams lp = Ui.lpMatch(); lp.topMargin = Ui.dp(this, 8);
            body.addView(close, lp);
            TextView others = Ui.button(this, "Close other tabs", false);
            others.setOnClickListener(v -> {
                dlg.dismiss();
                for (int k = tabs.size() - 1; k >= 0; k--) if (k != i && tabs.size() > 1) { tabs.remove(k); if (active >= tabs.size()) active = tabs.size() - 1; }
                active = Math.min(i, tabs.size() - 1);
                showActiveTab(); topBar.invalidate(); saveSession();
            });
            LinearLayout.LayoutParams lp2 = Ui.lpMatch(); lp2.topMargin = Ui.dp(this, 8);
            body.addView(others, lp2);
        }
        TextView cancel = Ui.button(this, "Cancel", true);
        cancel.setOnClickListener(v -> dlg.dismiss());
        LinearLayout.LayoutParams clp = Ui.lpMatch(); clp.topMargin = Ui.dp(this, 14);
        body.addView(cancel, clp);
    }

    // ---------------------------------------------------------------- Persistent windows (Safari-style)

    List<JSONObject> windowList() {
        List<JSONObject> out = new ArrayList<>();
        try {
            JSONArray a = new JSONArray(prefs.getString("windows", "[]"));
            for (int i = 0; i < a.length(); i++) out.add(a.getJSONObject(i));
        } catch (Exception ignored) {}
        return out;
    }

    void saveWindowList(List<JSONObject> list) {
        try { prefs.edit().putString("windows", new JSONArray(list).toString()).apply(); } catch (Exception ignored) {}
    }

    void registerWindow(String id, String title) {
        try {
            List<JSONObject> list = windowList();
            for (int i = 0; i < list.size(); i++) {
                JSONObject old = list.get(i);
                if (id.equals(old.optString("id"))) {
                    old.put("time", System.currentTimeMillis());
                    if (title != null && !title.isEmpty()) old.put("title", title);
                    saveWindowList(list);
                    return;
                }
            }
            JSONObject o = new JSONObject();
            o.put("id", id);
            o.put("title", title == null || title.isEmpty() ? "Rusta Window" : title);
            o.put("time", System.currentTimeMillis());
            list.add(0, o);
            while (list.size() > 12) list.remove(list.size() - 1);
            saveWindowList(list);
        } catch (Exception ignored) {}
    }

    void updateWindowTitle(String id, String title) {
        try {
            List<JSONObject> list = windowList();
            for (JSONObject o : list) {
                if (id.equals(o.optString("id"))) {
                    o.put("title", title == null || title.isEmpty() ? "Rusta Window" : title);
                    o.put("time", System.currentTimeMillis());
                    break;
                }
            }
            saveWindowList(list);
        } catch (Exception ignored) {}
    }

    String newWindowId() { return "w" + System.currentTimeMillis(); }

    void dismissTransientDialogs() {
        hideSuggestions();
        if (settingsDialog != null) {
            try { settingsDialog.dismiss(); } catch (Throwable ignored) {}
            settingsDialog = null;
        }
        if (downloadsDialog != null) {
            try { downloadsDialog.dismiss(); } catch (Throwable ignored) {}
            downloadsDialog = null;
        }
    }

    /** Bring an already-open Rusta window task back to the front instead of creating a duplicate. */
    boolean focusWindowTask(String id) {
        if (id == null || id.isEmpty()) return false;
        try {
            ActivityManager am = (ActivityManager) getSystemService(ACTIVITY_SERVICE);
            if (am == null) return false;
            String cls = WindowActivity.class.getName();
            for (ActivityManager.AppTask task : am.getAppTasks()) {
                ActivityManager.RecentTaskInfo info = task.getTaskInfo();
                if (info == null || info.baseIntent == null) continue;
                Intent base = info.baseIntent;
                ComponentName cn = base.getComponent();
                if (cn == null || !cls.equals(cn.getClassName())) continue;
                String baseId = base.getStringExtra("windowId");
                String data = base.getDataString();
                if (id.equals(baseId) || (data != null && data.endsWith("/" + id))) {
                    try { task.moveToFront(); }
                    catch (Throwable ignored) { return false; }
                    return true;
                }
            }
        } catch (Throwable ignored) {}
        return false;
    }

    void closeWindowTask(String id) {
        if (id == null || id.isEmpty()) return;
        try {
            ActivityManager am = (ActivityManager) getSystemService(ACTIVITY_SERVICE);
            if (am == null) return;
            String cls = WindowActivity.class.getName();
            for (ActivityManager.AppTask task : am.getAppTasks()) {
                ActivityManager.RecentTaskInfo info = task.getTaskInfo();
                if (info == null || info.baseIntent == null) continue;
                Intent base = info.baseIntent;
                ComponentName cn = base.getComponent();
                if (cn == null || !cls.equals(cn.getClassName())) continue;
                String baseId = base.getStringExtra("windowId");
                String data = base.getDataString();
                if (id.equals(baseId) || (data != null && data.endsWith("/" + id))) {
                    try { task.finishAndRemoveTask(); } catch (Throwable ignored) {}
                }
            }
        } catch (Throwable ignored) {}
    }

    void removeWindowRecord(String id) {
        if (id == null || id.isEmpty()) return;
        try {
            List<JSONObject> keep = new ArrayList<>();
            for (JSONObject x : windowList()) if (!id.equals(x.optString("id"))) keep.add(x);
            saveWindowList(keep);
            getSharedPreferences("rusta_window_" + id, MODE_PRIVATE).edit().clear().apply();
        } catch (Throwable ignored) {}
    }

    void openWindow(String id, String url) {
        dismissTransientDialogs();
        boolean existing = id != null && !id.isEmpty();
        if (!existing) id = newWindowId();
        if (existing && focusWindowTask(id)) return;
        if (!existing) {
            registerWindow(id, "Rusta Window");
        } else {
            // Focus failed (task may have been reclaimed): keep the record and recreate it from its saved session.
            registerWindow(id, null);
        }
        Intent i = new Intent(this, WindowActivity.class);
        i.setData(Uri.parse("rusta-window://" + id));
        i.putExtra("windowId", id);
        if (Ui.isHttp(url)) i.putExtra("url", url);
        i.addFlags(Intent.FLAG_ACTIVITY_NEW_DOCUMENT | Intent.FLAG_ACTIVITY_MULTIPLE_TASK);
        startActivity(i);
        overridePendingTransition(android.R.anim.fade_in, android.R.anim.fade_out);
    }

    void openMainWindow() {
        dismissTransientDialogs();
        if (isMainWindow()) return;
        try {
            Intent i = new Intent(this, MainActivity.class);
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            startActivity(i);
            overridePendingTransition(android.R.anim.fade_in, android.R.anim.fade_out);
        } catch (Throwable ignored) {}
    }

    void moveTabToWindow(int i) {
        if (i < 0 || i >= tabs.size() || privateMode) return;
        dismissTransientDialogs();
        TabItem t = tabs.get(i);
        String url = t.isStart ? null : t.url;
        String id = newWindowId();
        registerWindow(id, t.title == null ? "Rusta Window" : t.title);
        Intent in = new Intent(this, WindowActivity.class);
        in.setData(Uri.parse("rusta-window://" + id));
        in.putExtra("windowId", id);
        if (url != null) in.putExtra("url", url);
        in.addFlags(Intent.FLAG_ACTIVITY_NEW_DOCUMENT | Intent.FLAG_ACTIVITY_MULTIPLE_TASK);
        startActivity(in);
        overridePendingTransition(android.R.anim.fade_in, android.R.anim.fade_out);
        closeTab(i);
    }

    void showWindowsDialog() {
        android.app.Dialog dlg = Ui.dialog(this, "Windows", true, 0.92f);
        LinearLayout body = Ui.dialogRoot(dlg);
        if (body == null) return;
        TextView desc = Ui.text(this, "Each window keeps its own tabs and page history. Switch any time — Rusta reuses the open window instead of replacing it.", 12.5f, Ui.MUTED, false);
        desc.setLineSpacing(0, 1.2f);
        body.addView(desc, Ui.lpMatch());
        TextView newWin = Ui.button(this, "＋  New window", true);
        LinearLayout.LayoutParams nlp = Ui.lpMatch(); nlp.topMargin = Ui.dp(this, 12);
        newWin.setOnClickListener(v -> { dlg.dismiss(); openWindow(null, null); });
        body.addView(newWin, nlp);

        TextView mainRow = Ui.button(this, "Main window" + (isMainWindow() ? "  ·  current" : ""), false);
        mainRow.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
        mainRow.setPadding(Ui.dp(this, 14), Ui.dp(this, 12), Ui.dp(this, 14), Ui.dp(this, 12));
        mainRow.setOnClickListener(v -> { dlg.dismiss(); openMainWindow(); });
        LinearLayout.LayoutParams mlp2 = Ui.lpMatch(); mlp2.topMargin = Ui.dp(this, 12);
        body.addView(mainRow, mlp2);

        List<JSONObject> list = windowList();
        if (list.isEmpty()) {
            TextView empty = Ui.text(this, "No extra windows yet. Tap “New window”, or long-press any tab and choose “Move to window”.", 12, Ui.MUTED, false);
            empty.setPadding(0, Ui.dp(this, 14), 0, Ui.dp(this, 6));
            body.addView(empty, Ui.lpMatch());
        }
        String current = currentWindowKey();
        for (JSONObject o : list) {
            final String id = o.optString("id");
            final String title = o.optString("title", "Rusta Window");
            TextView row = Ui.button(this, Ui.ellipsize(title, 34) + (id.equals(current) ? "  ·  current" : ""), id.equals(current));
            row.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
            row.setPadding(Ui.dp(this, 14), Ui.dp(this, 12), Ui.dp(this, 14), Ui.dp(this, 12));
            row.setOnClickListener(v -> { dlg.dismiss(); openWindow(id, null); });
            row.setOnLongClickListener(v -> {
                removeWindowRecord(id);
                closeWindowTask(id);
                Toast.makeText(this, "Window removed", Toast.LENGTH_SHORT).show();
                dlg.dismiss();
                if (!id.equals(current)) showWindowsDialog();
                return true;
            });
            LinearLayout.LayoutParams lp = Ui.lpMatch(); lp.topMargin = Ui.dp(this, 8);
            body.addView(row, lp);
        }
        if (!list.isEmpty()) {
            TextView hint = Ui.text(this, "Long-press a window to delete it.", 11, Ui.FAINT, false);
            hint.setPadding(0, Ui.dp(this, 10), 0, 0);
            body.addView(hint, Ui.lpMatch());
        }
        TextView cancel = Ui.button(this, "Close", false);
        LinearLayout.LayoutParams clp = Ui.lpMatch(); clp.topMargin = Ui.dp(this, 14);
        cancel.setOnClickListener(v -> dlg.dismiss());
        body.addView(cancel, clp);
    }

    String currentWindowKey() { return "main"; }

    void reorderPins() {
        TabItem cur = activeTab();
        List<TabItem> pinned = new ArrayList<>(), rest = new ArrayList<>();
        for (TabItem t : tabs) (t.pinned ? pinned : rest).add(t);
        tabs.clear(); tabs.addAll(pinned); tabs.addAll(rest);
        if (cur != null) for (int i = 0; i < tabs.size(); i++) if (tabs.get(i) == cur) active = i;
    }

    @Override public void onTabClose(int i) { closeTab(i); }

    void closeTab(int i) {
        if (i < 0 || i >= tabs.size()) return;
        boolean wasActive = i == active;
        tabs.remove(i);
        if (tabs.isEmpty()) {
            if (privateMode || closeWindowOnLastTab()) { saveSession(); finish(); return; }
            TabItem t = new TabItem(); t.id = nextTabId++; t.isStart = true; tabs.add(t); active = 0; showActiveTab();
        } else if (wasActive) {
            active = Math.min(i, tabs.size() - 1);
            showActiveTab();
        } else if (active > i) active--;
        topBar.invalidate();
        saveSession();
    }

    @Override public void onNewTab() { newStartTab(); }

    @Override public void onNav(int which) {
        TabItem t = activeTab();
        if (t == null || t.isStart) return;
        if (which == 0) { if (webView.canGoBack()) webView.goBack(); }
        else if (which == 1) { if (webView.canGoForward()) webView.goForward(); }
        else {
            if (errorMode) {
                errorMode = false;
                String u = t.url;
                if (Ui.isHttp(u)) webView.loadUrl(u);
            } else webView.reload();
        }
    }

    @Override public void onTool(int which) {
        if (which == 1) toggleAdblock();
        else if (which == 3) openMenu();
        else if (which == 0) openDownloadsPanel();
        else if (which == 2) vpnPanel.show();
    }

    @Override public boolean canBack() { return activeTab() != null && !activeTab().isStart && webView != null && webView.canGoBack(); }
    @Override public boolean canForward() { return activeTab() != null && !activeTab().isStart && webView != null && webView.canGoForward(); }
    @Override public void onBottom(int which) {
        switch (which) {
            case 0: if (canBack()) webView.goBack(); break;
            case 1: if (canForward()) webView.goForward(); break;
            case 2: newStartTab(); break;
            case 3: vpnPanel.show(); break;
            case 4: openDownloadsPanel(); break;
        }
    }

    void openMenu() {
        TabItem t = activeTab();
        boolean pinned = t != null && t.pinned;
        android.app.Dialog dlg = new android.app.Dialog(this);
        dlg.requestWindowFeature(Window.FEATURE_NO_TITLE);
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        android.graphics.drawable.GradientDrawable bg = new android.graphics.drawable.GradientDrawable();
        bg.setColor(Ui.SURFACE);
        bg.setCornerRadii(new float[]{Ui.dp(this, 26), Ui.dp(this, 26), Ui.dp(this, 26), Ui.dp(this, 26), 0, 0, 0, 0});
        bg.setStroke(Ui.dp(this, 1), Ui.BORDER);
        root.setBackground(bg);
        root.setPadding(Ui.dp(this, 16), Ui.dp(this, 10), Ui.dp(this, 16), Ui.dp(this, 24));

        View handle = new View(this);
        handle.setBackground(Ui.round(Ui.BORDER, 2, 0, 0, this));
        LinearLayout.LayoutParams hlp = new LinearLayout.LayoutParams(Ui.dp(this, 38), Ui.dp(this, 4));
        hlp.gravity = Gravity.CENTER_HORIZONTAL;
        root.addView(handle, hlp);

        LinearLayout header = new LinearLayout(this);
        header.setOrientation(LinearLayout.HORIZONTAL);
        header.setGravity(Gravity.CENTER_VERTICAL);
        header.setPadding(Ui.dp(this, 4), Ui.dp(this, 12), Ui.dp(this, 4), Ui.dp(this, 12));
        ImageView logo = new ImageView(this);
        logo.setImageResource(R.mipmap.ic_launcher);
        header.addView(logo, new LinearLayout.LayoutParams(Ui.dp(this, 40), Ui.dp(this, 40)));
        LinearLayout ht = new LinearLayout(this);
        ht.setOrientation(LinearLayout.VERTICAL);
        ht.setPadding(Ui.dp(this, 12), 0, 0, 0);
        TextView title = Ui.text(this, privateMode ? "Rusta Private" : "Rusta", 19, Ui.TEXT, true);
        TextView sub = Ui.text(this, privateMode ? "Nothing is saved from this window · VPN ready" : (tabs.size() + (tabs.size() == 1 ? " tab" : " tabs") + " · Free VPN · Adblock"), 11.5f, Ui.MUTED, false);
        ht.addView(title); ht.addView(sub);
        header.addView(ht, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        root.addView(header, Ui.lpMatch());

        String[] labels2 = {"New tab", "Private", "VPN", "Downloads", "Screenshot", pinned ? "Unpin" : "Pin", "Settings", "Windows", "Exit"};
        int[] types2 = {0, 1, 2, 3, 4, 5, 6, 8, 7};
        int[] cols2 = {0xFFE2764D, 0xFF7C5CFF, 0xFF2F9BFF, 0xFF21B573, 0xFFF2B33D, 0xFFE55C8A, 0xFF6C7A9C, 0xFF1FB5A8, 0xFFE0574F};
        int[] actions2 = {0, 1, 2, 5, 4, 3, 6, 8, 7};
        int idx = 0;
        for (int row = 0; row < 3; row++) {
            LinearLayout line = new LinearLayout(this);
            line.setOrientation(LinearLayout.HORIZONTAL);
            for (int col = 0; col < 3; col++, idx++) {
                MenuTileView tile = new MenuTileView(this, types2[idx], labels2[idx], cols2[idx]);
                final int act = actions2[idx];
                tile.setOnClickListener(v -> {
                    dlg.dismiss();
                    TabItem cur = activeTab();
                    switch (act) {
                        case 0: newStartTab(); break;
                        case 1:
                            startActivity(new Intent(this, PrivateActivity.class));
                            overridePendingTransition(android.R.anim.fade_in, android.R.anim.fade_out);
                            break;
                        case 2: vpnPanel.show(); break;
                        case 5: openDownloadsPanel(); break;
                        case 4: takeScreenshot(); break;
                        case 3:
                            if (cur != null) { cur.pinned = !cur.pinned; reorderPins(); topBar.invalidate(); saveSession(); }
                            break;
                        case 6: openSettings(); break;
                        case 8: showWindowsDialog(); break;
                        case 7: finish(); break;
                    }
                });
                LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(0, Ui.dp(this, 88), 1f);
                lp.setMargins(Ui.dp(this, 5), Ui.dp(this, 3), Ui.dp(this, 5), Ui.dp(this, 3));
                line.addView(tile, lp);
            }
            root.addView(line, Ui.lpMatch());
        }
        dlg.setContentView(root);
        dlg.show();
        Window w = dlg.getWindow();
        if (w != null) {
            w.setBackgroundDrawableResource(android.R.color.transparent);
            w.addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND);
            WindowManager.LayoutParams wl = w.getAttributes();
            wl.width = WindowManager.LayoutParams.MATCH_PARENT;
            wl.height = WindowManager.LayoutParams.WRAP_CONTENT;
            wl.gravity = Gravity.BOTTOM;
            wl.dimAmount = 0.62f;
            w.setAttributes(wl);
        }
        root.setTranslationY(Ui.dp(this, 120));
        root.setAlpha(0f);
        root.animate().translationY(0f).alpha(1f).setDuration(260)
                .setInterpolator(new android.view.animation.DecelerateInterpolator()).start();
    }

    void toggleAdblock() {
        boolean on = !prefs.getBoolean("adblock", true);
        prefs.edit().putBoolean("adblock", on).apply();
        if (webView != null) webView.evaluateJavascript(on ? Adblock.COSMETIC_JS : Adblock.CLEAN_JS, null);
        topBar.invalidate();
        Toast.makeText(this, on ? "Ad blocking on" : "Ad blocking off", Toast.LENGTH_SHORT).show();
    }

    // ---------------------------------------------------------------- suggestions

    boolean historyEnabled() { return !privateMode && prefs.getBoolean("history", true) && history != null; }

    void updateSuggestions(String text) {
        if (!historyEnabled() || addrEdit == null || !addrEdit.hasFocus() || errorMode) { hideSuggestions(); return; }
        List<HistoryStore.Entry> list = history.suggest(text, 3, true);
        if (!isFinishing() && !isDestroyed() && list.isEmpty()) { hideSuggestions(); return; }
        currentSuggestions = list;
        showSuggestionPopup(list);
    }

    void showSuggestionPopup(List<HistoryStore.Entry> list) {
        if (list.isEmpty() || addrEdit == null) { hideSuggestions(); return; }
        if (suggestPopup != null && suggestPopup.isShowing()) suggestPopup.dismiss();
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setBackground(Ui.round(Ui.ELEV, 16, Ui.BORDER, 1, this));
        box.setPadding(Ui.dp(this, 8), Ui.dp(this, 8), Ui.dp(this, 8), Ui.dp(this, 8));
        for (HistoryStore.Entry e : list) {
            LinearLayout row = new LinearLayout(this);
            row.setOrientation(LinearLayout.HORIZONTAL);
            row.setGravity(Gravity.CENTER_VERTICAL);
            row.setPadding(Ui.dp(this, 8), Ui.dp(this, 8), Ui.dp(this, 8), Ui.dp(this, 8));
            row.setBackground(Ui.round(Ui.CARD, 11, Ui.BORDER, 1, this));
            String host = e.host();
            TextView badge = Ui.text(this, host.isEmpty() ? "•" : host.substring(0, 1).toUpperCase(Locale.ROOT), 14, Ui.ACCENT, true);
            badge.setGravity(Gravity.CENTER);
            badge.setBackground(Ui.circle(Ui.ACCENT_SOFT, 0, this));
            row.addView(badge, new LinearLayout.LayoutParams(Ui.dp(this, 34), Ui.dp(this, 34)));
            LinearLayout texts = new LinearLayout(this);
            texts.setOrientation(LinearLayout.VERTICAL);
            texts.setPadding(Ui.dp(this, 10), 0, 0, 0);
            TextView title = Ui.text(this, Ui.ellipsize(e.title == null || e.title.isEmpty() ? host : e.title, 48), 14, Ui.TEXT, true);
            title.setSingleLine(true);
            title.setEllipsize(TextUtils.TruncateAt.END);
            TextView url = Ui.text(this, Ui.ellipsize(e.url.replaceFirst("^https?://", "").replaceFirst("/$", ""), 64), 11, Ui.MUTED, false);
            url.setSingleLine(true);
            url.setEllipsize(TextUtils.TruncateAt.END);
            texts.addView(title);
            texts.addView(url);
            row.addView(texts, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            row.setOnClickListener(v -> {
                hideSuggestions();
                addrEdit.clearFocus();
                hideKeyboard(addrEdit);
                errorMode = false;
                if (activeTab() != null && activeTab().isStart) {
                    TabItem t = activeTab();
                    t.isStart = false; t.url = e.url; t.title = e.title == null ? Ui.hostOf(e.url) : e.title; t.favicon = null;
                    showWebForTab(t);
                    setAddressText(e.url);
                    webView.loadUrl(e.url);
                    topBar.invalidate();
                    saveSession();
                } else {
                    newWebTab(e.url);
                }
            });
            LinearLayout.LayoutParams rlp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            rlp.bottomMargin = Ui.dp(this, 6);
            box.addView(row, rlp);
        }
        suggestPopup = new PopupWindow(box, Math.max(Ui.dp(this, 220), addrEdit.getWidth()), ViewGroup.LayoutParams.WRAP_CONTENT, false);
        suggestPopup.setBackgroundDrawable(new android.graphics.drawable.ColorDrawable(Color.TRANSPARENT));
        suggestPopup.setOutsideTouchable(false);
        suggestPopup.setFocusable(false);
        suggestPopup.setInputMethodMode(PopupWindow.INPUT_METHOD_NEEDED);
        try { suggestPopup.showAsDropDown(addrEdit, 0, Ui.dp(this, 4)); } catch (Throwable ignored) {}
    }

    void hideSuggestions() {
        currentSuggestions = new ArrayList<>();
        if (suggestPopup != null) {
            try { if (suggestPopup.isShowing()) suggestPopup.dismiss(); } catch (Throwable ignored) {}
            suggestPopup = null;
        }
    }

    void hideKeyboard(View v) {
        try {
            InputMethodManager imm = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
            if (imm != null) imm.hideSoftInputFromWindow(v.getWindowToken(), 0);
        } catch (Throwable ignored) {}
    }

    // ---------------------------------------------------------------- error retry bridge

    void retryCurrent() {
        errorMode = false;
        internalErrorLoad = false;
        TabItem t = activeTab();
        if (t == null) return;
        String u = t.url;
        if (Ui.isHttp(u) || u.startsWith("file:") || u.startsWith("about:")) {
            showWebForTab(t);
            webView.loadUrl(u);
            topBar.invalidate();
        }
    }

    // ---------------------------------------------------------------- Password helper

    void injectPasswordHelper() {
        if (privateMode || !prefs.getBoolean("passwords", true) || webView == null || helperToken.isEmpty()) return;
        String js = passwordHelperJs(helperToken);
        webView.evaluateJavascript(js, null);
    }

    void offerPasswordFill() {
        if (privateMode || !prefs.getBoolean("passwords", true) || vault == null) return;
        String url = webView.getUrl();
        String origin = Ui.originOf(url);
        if (origin.isEmpty()) return;
        List<PasswordVault.Summary> list = vault.summaries(origin);
        if (list.isEmpty()) return;
        try {
            JSONArray arr = new JSONArray();
            for (PasswordVault.Summary s : list) arr.put(new JSONObject().put("username", s.username));
            JSONObject data = new JSONObject();
            data.put("title", "Saved login for " + Ui.hostOf(url));
            data.put("entries", arr);
            String js = "try{window.__rustaPwPrompt&&window.__rustaPwPrompt('fill'," + data + ")}catch(e){}";
            webView.evaluateJavascript(js, null);
        } catch (Exception ignored) {}
    }

    static String passwordHelperJs(String token) {
        String t = JSONObject.quote(token);
        String[] L = {
                "(function(){",
                "var T=" + t + ";if(window.__rustaPwHelper&&window.__rustaPwHelper.t===T)return;window.__rustaPwHelper={t:T};",
                "function post(o){try{o.token=T;RustaBridge.pwMessage(JSON.stringify(o));}catch(e){}}",
                "function shadow(id){var h=document.getElementById(id);if(h)h.remove();h=document.createElement('div');h.id=id;",
                "h.style.cssText='position:fixed;z-index:2147483647;left:0;right:0;top:10px;display:flex;justify-content:center;pointer-events:none;font-family:-apple-system,Segoe UI,Roboto,sans-serif;padding:0 8px;box-sizing:border-box';",
                "document.documentElement.appendChild(h);var sh=h.attachShadow({mode:'open'});",
                "var st=document.createElement('style');st.textContent='.c{pointer-events:auto;background:#fffaf5;color:#2b2320;border:1px solid #eadbd0;border-radius:14px;box-shadow:0 10px 30px rgba(60,25,10,.25);padding:9px 10px;display:flex;gap:8px;align-items:center;font-size:13px;max-width:100%}.m{width:26px;height:26px;border-radius:8px;background:linear-gradient(135deg,#f6a37c,#b84a2b);color:#fff7ee;font-weight:800;display:flex;align-items:center;justify-content:center;flex:none}.x{display:flex;flex-direction:column;min-width:0;flex:1}.a{font-weight:700;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}.b{font-size:11px;opacity:.6;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}button{font:inherit;border:0;border-radius:9px;padding:7px 10px;cursor:pointer;font-weight:650;white-space:nowrap}button.p{background:#c2542f;color:#fff}button.g{background:transparent;color:#6b5b52;padding:7px 6px}';sh.appendChild(st);return {host:h,sh:sh};}",
                "window.__rustaPwPrompt=function(kind,data){try{if(kind==='fill'){if(!data||!data.entries||!data.entries.length)return;var p=document.querySelector('input[type=password]:not([disabled])');if(!p||p.offsetParent===null)return;var b=shadow('__rusta_pw_offer');var c=document.createElement('div');c.className='c';var m=document.createElement('div');m.className='m';m.textContent='R';var tx=document.createElement('div');tx.className='x';var a=document.createElement('div');a.className='a';a.textContent=data.title||'Saved login';var s=document.createElement('div');s.className='b';s.textContent='Rusta saved '+data.entries.length+' login'+(data.entries.length>1?'s':'')+' for this site';tx.appendChild(a);tx.appendChild(s);c.appendChild(m);c.appendChild(tx);data.entries.slice(0,2).forEach(function(e){var bt=document.createElement('button');bt.className='p';bt.textContent=e.username||'Fill';bt.onclick=function(){b.host.remove();post({action:'fill',origin:location.origin,username:e.username||''});};c.appendChild(bt);});var x=document.createElement('button');x.className='g';x.textContent='✕';x.onclick=function(){b.host.remove();};c.appendChild(x);b.sh.appendChild(c);}else if(kind==='save'){var b2=shadow('__rusta_pw_save');var c2=document.createElement('div');c2.className='c';var m2=document.createElement('div');m2.className='m';m2.textContent='R';var t2=document.createElement('div');t2.className='x';var a2=document.createElement('div');a2.className='a';a2.textContent='Save password for '+(data.site||'this site')+'?';var s2=document.createElement('div');s2.className='b';s2.textContent=data.username?('Username: '+data.username):'Encrypted with Android Keystore';t2.appendChild(a2);t2.appendChild(s2);var sv=document.createElement('button');sv.className='p';sv.textContent='Save';sv.onclick=function(){b2.host.remove();post({action:'save_confirm',id:data.id});};var no=document.createElement('button');no.className='g';no.textContent='Not now';no.onclick=function(){b2.host.remove();post({action:'save_dismiss',id:data.id});};c2.appendChild(m2);c2.appendChild(t2);c2.appendChild(sv);c2.appendChild(no);b2.sh.appendChild(c2);}}catch(e){}};",
                "function cap(){try{var ps=Array.prototype.slice.call(document.querySelectorAll('input[type=password]')).filter(function(p){return p.value&&!p.disabled&&!p.readOnly&&p.offsetParent!==null;});if(ps.length!==1)return;var pw=ps[0];var ac=(pw.getAttribute('autocomplete')||'').toLowerCase();if(ac==='new-password'||ac==='one-time-code')return;var f=pw.form||pw.closest('form')||document;if(f.querySelectorAll('input[type=password]').length>1)return;if(f.querySelector('input[autocomplete=\"one-time-code\"]'))return;var us='input[type=email],input[type=text],input[type=tel],input[autocomplete=username],input[name*=user i],input[id*=user i],input[name*=email i],input[id*=email i],input[name*=login i],input[id*=login i]';var u=f.querySelector(us);post({action:'capture',origin:location.origin,username:u?String(u.value||'').slice(0,200):'',password:String(pw.value||'').slice(0,1000)});}catch(e){}}",
                "document.addEventListener('submit',function(){setTimeout(cap,40);},true);document.addEventListener('click',function(e){var b=e.target&&e.target.closest?e.target.closest('button,input[type=submit],input[type=image]'):null;if(b)setTimeout(cap,140);},true);document.addEventListener('keydown',function(e){if(e.key==='Enter')setTimeout(cap,140);},true);",
                "window.__rustaPwFill=function(user,pass){try{var ps=Array.prototype.slice.call(document.querySelectorAll('input[type=password]')).filter(function(p){return !p.disabled&&p.offsetParent!==null;});if(!ps.length)return;var pw=ps[0];var f=pw.form||pw.closest('form')||document;var us='input[type=email],input[type=text],input[type=tel],input[autocomplete=username],input[name*=user i],input[id*=user i],input[name*=email i],input[id*=email i],input[name*=login i],input[id*=login i]';var u=f.querySelector(us);function sv(el,v){if(!el)return;try{var set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set;set.call(el,v);}catch(e){el.value=v;}el.dispatchEvent(new Event('input',{bubbles:true}));el.dispatchEvent(new Event('change',{bubbles:true}));}if(u)sv(u,user||'');sv(pw,pass||'');pw.focus();}catch(e){}};",
                "})();"
        };
        return String.join("\n", L);
    }

    class Bridge {
        @JavascriptInterface
        public void retry() { main.post(() -> retryCurrent()); }

        @JavascriptInterface
        public void openVpn() { main.post(() -> { if (vpnPanel != null) vpnPanel.show(); }); }

        @JavascriptInterface
        public void pwMessage(String json) {
            main.post(() -> handlePwBridge(json));
        }

        @JavascriptInterface
        public String downloadBase64(String name, String mime, String base64) {
            main.post(() -> saveBlobDownload(sanitizeFileName(name), mime, base64));
            return "";
        }

        @JavascriptInterface
        public void downloadFailed(String name) {
            main.post(() -> Toast.makeText(MainActivity.this, "Could not prepare " + sanitizeFileName(name), Toast.LENGTH_SHORT).show());
        }
    }

    void handlePwBridge(String json) {
        if (privateMode || !prefs.getBoolean("passwords", true) || vault == null) return;
        try {
            JSONObject o = new JSONObject(json);
            if (!helperToken.equals(o.optString("token"))) return;
            String action = o.optString("action");
            String pageUrl = webView.getUrl();
            String pageOrigin = Ui.originOf(pageUrl);
            String origin = Ui.originOf(o.optString("origin"));
            if (pageOrigin.isEmpty()) return;
            if (action.equals("capture")) {
                if (!pageOrigin.equals(origin)) return;
                String user = o.optString("username"), pass = o.optString("password");
                if (pass.isEmpty()) return;
                PendingPw p = new PendingPw();
                p.id = nextToken++;
                p.origin = origin;
                p.username = user;
                p.password = pass;
                p.site = Ui.hostOf(pageUrl);
                pendingPw = p;
                JSONObject data = new JSONObject();
                data.put("id", p.id);
                data.put("site", p.site);
                data.put("username", user);
                webView.evaluateJavascript("try{window.__rustaPwPrompt&&window.__rustaPwPrompt('save'," + data + ")}catch(e){}", null);
            } else if (action.equals("save_confirm")) {
                long id = o.optLong("id");
                if (pendingPw != null && pendingPw.id == id) {
                    if (vault.save(pendingPw.origin, pendingPw.username, pendingPw.password)) {
                        Toast.makeText(MainActivity.this, "Password saved securely", Toast.LENGTH_SHORT).show();
                    }
                    pendingPw = null;
                }
            } else if (action.equals("save_dismiss")) {
                long id = o.optLong("id");
                if (pendingPw != null && pendingPw.id == id) pendingPw = null;
            } else if (action.equals("fill")) {
                if (!pageOrigin.equals(origin)) return;
                String user = o.optString("username");
                String[] pair = vault.find(pageOrigin, user);
                if (pair != null && webView != null) {
                    webView.evaluateJavascript("try{window.__rustaPwFill&&window.__rustaPwFill(" + JSONObject.quote(pair[0]) + "," + JSONObject.quote(pair[1]) + ")}catch(e){}", null);
                }
            }
        } catch (Exception ignored) {}
    }

    // ---------------------------------------------------------------- Downloads / screenshot

    void downloadRequested(String url, String userAgent, String contentDisposition, String mimetype, long contentLength) {
        if (url == null) return;
        boolean blob = url.startsWith("blob:");
        if (!blob && !Ui.isHttp(url)) return;
        String name = URLUtil.guessFileName(url, contentDisposition, mimetype);
        if (name == null || name.trim().isEmpty() || name.startsWith("blob")) {
            name = "rusta-download-" + System.currentTimeMillis();
        }
        name = sanitizeFileName(name);
        String host = Ui.hostOf(url);
        if (host.isEmpty()) host = blob ? "This page" : "Unknown site";
        String size = contentLength > 0 ? formatBytes(contentLength) : "Size unknown";
        final String finalName = name;
        final String finalMime = mimetype == null ? "" : mimetype;
        final String finalHost = host;
        final String finalUrl = url;
        final String finalUa = userAgent;
        final String finalCd = contentDisposition;

        android.app.Dialog dlg = Ui.dialog(this, blob ? "Save this file?" : "Download file?", false, 0.9f);
        LinearLayout body = Ui.dialogRoot(dlg);
        if (body == null) { try { dlg.dismiss(); } catch (Throwable ignored) {} return; }
        TextView desc = Ui.text(this, (blob ? "This page generated a file locally." : "This link will be downloaded to your Downloads folder.")
                + "\n\n" + finalName + "\n" + finalHost + " · " + size, 13, Ui.MUTED, false);
        desc.setLineSpacing(0, 1.25f);
        body.addView(desc, Ui.lpMatch());
        TextView yes = Ui.button(this, blob ? "Save file" : "Download", true);
        LinearLayout.LayoutParams ylp = Ui.lpMatch(); ylp.topMargin = Ui.dp(this, 16);
        yes.setOnClickListener(v -> {
            dlg.dismiss();
            if (blob) startBlobDownload(finalUrl, finalName, finalMime);
            else startHttpDownload(finalUrl, finalUa, finalCd, finalMime, finalName);
        });
        body.addView(yes, ylp);
        TextView no = Ui.button(this, "Cancel", false);
        LinearLayout.LayoutParams nlp = Ui.lpMatch(); nlp.topMargin = Ui.dp(this, 8);
        no.setOnClickListener(v -> dlg.dismiss());
        body.addView(no, nlp);
    }

    static String sanitizeFileName(String name) {
        String n = name == null ? "" : name;
        n = n.replaceAll("[\\\\/:*?\"<>|\\r\\n\\t]", "_").trim();
        while (n.endsWith(".")) n = n.substring(0, n.length() - 1);
        if (n.isEmpty()) n = "rusta-download-" + System.currentTimeMillis();
        if (n.length() > 120) {
            int dot = n.lastIndexOf('.');
            String ext = dot > 0 && n.length() - dot <= 8 ? n.substring(dot) : "";
            n = n.substring(0, Math.max(1, 120 - ext.length())) + ext;
        }
        return n;
    }

    static String formatBytes(long n) {
        if (n < 1024) return n + " B";
        double kb = n / 1024.0;
        if (kb < 1024) return String.format(Locale.US, "%.0f KB", kb);
        double mb = kb / 1024.0;
        if (mb < 1024) return String.format(Locale.US, "%.1f MB", mb);
        return String.format(Locale.US, "%.2f GB", mb / 1024.0);
    }

    void startBlobDownload(String url, String name, String mimetype) {
        if (webView == null) return;
        String js = "(function(){fetch(" + JSONObject.quote(url) + ").then(r=>r.blob()).then(b=>{var fr=new FileReader();fr.onload=function(){var x=String(fr.result);var i=x.indexOf(',');RustaBridge.downloadBase64(" + JSONObject.quote(name) + "," + JSONObject.quote(mimetype == null ? "" : mimetype) + ",x.substring(i+1));};fr.readAsDataURL(b);}).catch(function(){try{RustaBridge.downloadFailed(" + JSONObject.quote(name) + ")}catch(e){}});})();";
        webView.evaluateJavascript(js, null);
        Toast.makeText(this, "Preparing file…", Toast.LENGTH_SHORT).show();
    }

    void startHttpDownload(String url, String userAgent, String contentDisposition, String mimetype, String name) {
        if (Build.VERSION.SDK_INT < 29) {
            startLegacyHttpDownload(url, userAgent, mimetype, name);
            return;
        }
        try {
            long id = System.currentTimeMillis();
            String ua = userAgent != null ? userAgent : (webView == null ? "Mozilla/5.0" : webView.getSettings().getUserAgentString());
            String cookie = null;
            try { cookie = CookieManager.getInstance().getCookie(url); } catch (Throwable ignored) {}
            JSONObject o = new JSONObject();
            o.put("id", id);
            o.put("name", name);
            o.put("uri", "");
            o.put("done", false);
            o.put("mime", mimetype == null ? "" : mimetype);
            o.put("time", id);
            o.put("native", true);
            o.put("url", url);
            o.put("ua", ua == null ? "" : ua);
            o.put("state", "running");
            insertDownloadEntry(o);
            String key = downloadEntryKey(o);
            NativeDownload task = new NativeDownload();
            task.key = key;
            task.url = url;
            task.name = name;
            task.mime = mimetype == null ? "" : mimetype;
            task.userAgent = ua;
            task.cookie = cookie;
            nativeDownloads.put(key, task);
            Thread th = new Thread(() -> runNativeDownload(task), "RustaDownload");
            task.thread = th;
            th.start();
            Toast.makeText(this, "Download started: " + name, Toast.LENGTH_SHORT).show();
            if (downloadsDialog != null && downloadsDialog.isShowing()) refreshDownloadsRows();
        } catch (Exception e) {
            Toast.makeText(this, "Download failed: " + e.getMessage(), Toast.LENGTH_SHORT).show();
        }
    }

    void insertDownloadEntry(JSONObject o) {
        try {
            JSONArray a = new JSONArray(dlPrefs.getString("items", "[]"));
            JSONArray out = new JSONArray();
            out.put(o);
            for (int i = 0; i < a.length() && i < 40; i++) out.put(a.get(i));
            dlPrefs.edit().putString("items", out.toString()).apply();
        } catch (Exception ignored) {}
    }

    JSONObject findDownloadEntry(String key) {
        for (JSONObject x : downloadEntries()) if (downloadEntryKey(x).equals(key)) return x;
        return null;
    }

    void updateNativeEntry(String key, boolean done, String state, String error, String uri) {
        try {
            List<JSONObject> all = downloadEntries();
            boolean changed = false;
            for (JSONObject x : all) {
                if (!downloadEntryKey(x).equals(key)) continue;
                x.put("done", done);
                x.put("state", state == null ? "" : state);
                x.put("error", error == null ? "" : error);
                if (uri != null && !uri.isEmpty()) x.put("uri", uri);
                changed = true;
                break;
            }
            if (changed) saveDownloadEntries(all);
        } catch (Exception ignored) {}
    }

    void runNativeDownload(NativeDownload t) {
        OutputStream os = null;
        Uri createdUri = null;
        HttpURLConnection c = null;
        try {
            URL u = new URL(t.url);
            c = (HttpURLConnection) u.openConnection();
            t.conn = c;
            c.setInstanceFollowRedirects(true);
            c.setConnectTimeout(20000);
            c.setReadTimeout(30000);
            c.setRequestProperty("User-Agent", t.userAgent == null || t.userAgent.isEmpty() ? "Mozilla/5.0" : t.userAgent);
            if (t.cookie != null && !t.cookie.isEmpty()) c.setRequestProperty("Cookie", t.cookie);
            c.connect();
            if (t.canceled) throw new IOException("cancelled");
            int code = c.getResponseCode();
            if (code < 200 || code >= 300) throw new IOException("HTTP " + code);
            long total = c.getContentLengthLong();
            if (total > 0) t.total = total;

            android.content.ContentValues cv = new android.content.ContentValues();
            cv.put(MediaStore.Downloads.DISPLAY_NAME, t.name);
            cv.put(MediaStore.Downloads.MIME_TYPE, t.mime == null || t.mime.isEmpty() ? "application/octet-stream" : t.mime);
            cv.put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS);
            cv.put(MediaStore.Downloads.IS_PENDING, 1);
            createdUri = getContentResolver().insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, cv);
            if (createdUri == null) throw new IOException("Could not create file");
            t.mediaUri = createdUri;
            os = getContentResolver().openOutputStream(createdUri);
            if (os == null) throw new IOException("Could not open file");
            t.out = os;

            InputStream in = c.getInputStream();
            byte[] buf = new byte[64 * 1024];
            int n;
            while ((n = in.read(buf)) != -1) {
                if (t.canceled) break;
                os.write(buf, 0, n);
                t.got += n;
                if (t.total > 0) t.pct = (int) Math.min(100, t.got * 100 / t.total);
            }
            try { in.close(); } catch (Throwable ignored) {}
            if (t.canceled) throw new IOException("cancelled");
            os.flush();
            os.close();
            os = null;
            t.out = null;
            android.content.ContentValues doneCv = new android.content.ContentValues();
            doneCv.put(MediaStore.Downloads.IS_PENDING, 0);
            getContentResolver().update(createdUri, doneCv, null, null);
            t.uri = createdUri.toString();
            t.pct = 100;
            t.done = true;
            t.state = "done";
            updateNativeEntry(t.key, true, "done", "", t.uri);
        } catch (Exception e) {
            if (os != null) { try { os.close(); } catch (Throwable ignored) {} }
            t.out = null;
            if (t.canceled) {
                t.state = "canceled";
                t.error = "";
                if (createdUri != null) { try { getContentResolver().delete(createdUri, null, null); } catch (Throwable ignored) {} }
                updateNativeEntry(t.key, false, "canceled", "", "");
            } else {
                t.state = "failed";
                String msg = e.getMessage();
                t.error = msg == null || msg.isEmpty() ? "Download failed" : msg;
                if (createdUri != null) { try { getContentResolver().delete(createdUri, null, null); } catch (Throwable ignored) {} }
                updateNativeEntry(t.key, false, "failed", t.error, "");
            }
        } finally {
            if (c != null) { try { c.disconnect(); } catch (Throwable ignored) {} }
            t.conn = null;
            if (downloadsDialog != null && downloadsDialog.isShowing()) main.post(this::refreshDownloadsRows);
        }
    }

    void startLegacyHttpDownload(String url, String userAgent, String mimetype, String name) {
        try {
            DownloadManager dm = (DownloadManager) getSystemService(DOWNLOAD_SERVICE);
            if (dm == null) throw new IllegalStateException("Download manager unavailable");
            DownloadManager.Request req = new DownloadManager.Request(Uri.parse(url));
            if (mimetype != null && !mimetype.isEmpty()) req.setMimeType(mimetype);
            String ua = userAgent != null ? userAgent : webView.getSettings().getUserAgentString();
            if (ua != null) req.addRequestHeader("User-Agent", ua);
            String cookies = CookieManager.getInstance().getCookie(url);
            if (cookies != null) req.addRequestHeader("Cookie", cookies);
            req.setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED);
            req.setTitle(name);
            req.setDescription("Rusta Download");
            req.setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, name);
            long id = dm.enqueue(req);
            addDownloadEntry(id, name, "", false, mimetype == null ? "" : mimetype);
            Toast.makeText(this, "Download started: " + name, Toast.LENGTH_SHORT).show();
            if (downloadsDialog != null && downloadsDialog.isShowing()) refreshDownloadsRows();
        } catch (Exception e) {
            Toast.makeText(this, "Download failed: " + e.getMessage(), Toast.LENGTH_SHORT).show();
        }
    }

    void saveBlobDownload(String name, String mime, String base64) {
        try {
            name = sanitizeFileName(name);
            byte[] data = Base64.decode(base64, Base64.DEFAULT);
            Uri uri = writeToDownloads(name, mime, data);
            addDownloadEntry(0, name, uri == null ? "" : uri.toString(), true, mime);
            Toast.makeText(this, uri != null ? "Saved to Downloads: " + name : "Could not save file", Toast.LENGTH_SHORT).show();
            if (downloadsDialog != null && downloadsDialog.isShowing()) refreshDownloadsRows();
        } catch (Exception e) {
            Toast.makeText(this, "Could not save blob download", Toast.LENGTH_SHORT).show();
        }
    }

    Uri writeToDownloads(String name, String mime, byte[] data) {
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                android.content.ContentValues cv = new android.content.ContentValues();
                cv.put(MediaStore.Downloads.DISPLAY_NAME, name);
                cv.put(MediaStore.Downloads.MIME_TYPE, mime == null || mime.isEmpty() ? "application/octet-stream" : mime);
                cv.put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS);
                cv.put(MediaStore.Downloads.IS_PENDING, 1);
                Uri uri = getContentResolver().insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, cv);
                if (uri == null) return null;
                try (OutputStream os = getContentResolver().openOutputStream(uri)) { if (os != null) os.write(data); }
                cv.clear(); cv.put(MediaStore.Downloads.IS_PENDING, 0);
                getContentResolver().update(uri, cv, null, null);
                return uri;
            } else {
                File dir = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS);
                if (!dir.exists()) dir.mkdirs();
                File f = new File(dir, name);
                try (FileOutputStream fo = new FileOutputStream(f)) { fo.write(data); }
                return Uri.fromFile(f);
            }
        } catch (Exception e) {
            return null;
        }
    }

    void addDownloadEntry(long id, String name, String uri, boolean done, String mime) {
        try {
            JSONArray a = new JSONArray(dlPrefs.getString("items", "[]"));
            JSONObject o = new JSONObject();
            o.put("id", id); o.put("name", name); o.put("uri", uri == null ? "" : uri); o.put("done", done); o.put("mime", mime == null ? "" : mime); o.put("time", System.currentTimeMillis());
            JSONArray out = new JSONArray();
            out.put(o);
            for (int i = 0; i < a.length() && i < 40; i++) out.put(a.get(i));
            dlPrefs.edit().putString("items", out.toString()).apply();
        } catch (Exception ignored) {}
    }

    List<JSONObject> downloadEntries() {
        List<JSONObject> out = new ArrayList<>();
        try {
            JSONArray a = new JSONArray(dlPrefs.getString("items", "[]"));
            for (int i = 0; i < a.length(); i++) out.add(a.getJSONObject(i));
        } catch (Exception ignored) {}
        return out;
    }

    void saveDownloadEntries(List<JSONObject> list) {
        try { dlPrefs.edit().putString("items", new JSONArray(list).toString()).apply(); } catch (Exception ignored) {}
    }

    void takeScreenshot() {
        if (webView == null || webView.getVisibility() != View.VISIBLE) {
            Toast.makeText(this, "Open a web page first", Toast.LENGTH_SHORT).show();
            return;
        }
        try {
            Bitmap bmp = Bitmap.createBitmap(Math.max(1, webView.getWidth()), Math.max(1, webView.getHeight()), Bitmap.Config.ARGB_8888);
            Canvas c = new Canvas(bmp);
            webView.draw(c);
            String name = "Rusta Screenshot " + (System.currentTimeMillis() / 1000) + ".png";
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            bmp.compress(Bitmap.CompressFormat.PNG, 100, bo);
            Uri uri = writeToDownloads(name, "image/png", bo.toByteArray());
            addDownloadEntry(0, name, uri == null ? "" : uri.toString(), true, "image/png");
            Toast.makeText(this, "Screenshot saved to Downloads", Toast.LENGTH_SHORT).show();
        } catch (Throwable t) {
            Toast.makeText(this, "Screenshot failed", Toast.LENGTH_SHORT).show();
        }
    }

    void openDownloadsPanel() {
        if (downloadsDialog != null && downloadsDialog.isShowing()) { downloadsDialog.dismiss(); return; }
        downloadsDialog = Ui.dialog(this, "Downloads", true, 0.92f);
        LinearLayout body = Ui.dialogRoot(downloadsDialog);
        if (body == null) return;
        TextView intro = Ui.text(this, "Finished files open with one tap. Stop cancels a transfer; Delete removes the file and its record.", 11.8f, Ui.FAINT, false);
        intro.setLineSpacing(0, 1.2f);
        intro.setPadding(0, 0, 0, Ui.dp(this, 10));
        body.addView(intro, Ui.lpMatch());
        downloadsBox = new LinearLayout(this);
        downloadsBox.setOrientation(LinearLayout.VERTICAL);
        body.addView(downloadsBox, Ui.lpMatch());
        downloadsRefresh = new Runnable() {
            @Override public void run() {
                if (downloadsDialog == null || !downloadsDialog.isShowing()) return;
                updateDownloadsRows();
                main.postDelayed(this, 900);
            }
        };
        refreshDownloadsRows();
        main.postDelayed(downloadsRefresh, 900);
        downloadsDialog.setOnDismissListener(dlg -> {
            if (downloadsRefresh != null) main.removeCallbacks(downloadsRefresh);
            downloadsDialog = null;
            downloadsBox = null;
            downloadRows.clear();
        });
    }

    String downloadEntryKey(JSONObject e) {
        return e.optLong("id", 0) + "|" + e.optString("time", "");
    }

    void refreshDownloadsRows() {
        if (downloadsBox == null) return;
        downloadsBox.removeAllViews();
        downloadRows.clear();
        List<JSONObject> entries = downloadEntries();
        if (entries.isEmpty()) {
            TextView t = Ui.text(this, "No downloads yet.\nFiles you download and screenshots appear here.", 13, Ui.MUTED, false);
            t.setGravity(Gravity.CENTER);
            t.setPadding(0, Ui.dp(this, 26), 0, Ui.dp(this, 26));
            downloadsBox.addView(t, Ui.lpMatch());
            return;
        }
        for (JSONObject e : entries) downloadsBox.addView(buildDownloadRow(e),
                new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    LinearLayout buildDownloadRow(JSONObject e) {
        DownloadRowRef ref = new DownloadRowRef();
        ref.entry = e;
        ref.id = e.optLong("id", 0);
        ref.name = e.optString("name", "file");
        ref.uri = e.optString("uri", "");
        ref.mime = e.optString("mime", "*/*");
        ref.done = e.optBoolean("done", false);
        ref.key = downloadEntryKey(e);
        ref.nativeDl = e.optBoolean("native", false);

        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.VERTICAL);
        row.setBackground(Ui.round(Ui.CARD, 12, Ui.BORDER, 1, this));
        row.setPadding(Ui.dp(this, 12), Ui.dp(this, 10), Ui.dp(this, 12), Ui.dp(this, 10));

        TextView title = Ui.text(this, Ui.ellipsize(ref.name, 46), 13, Ui.TEXT, true);
        title.setSingleLine(true);
        title.setEllipsize(TextUtils.TruncateAt.MIDDLE);
        row.addView(title, Ui.lpMatch());
        ref.status = Ui.text(this, "Checking…", 11.5f, Ui.MUTED, false);
        ref.status.setPadding(0, Ui.dp(this, 2), 0, 0);
        row.addView(ref.status, Ui.lpMatch());
        ref.progress = new ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal);
        ref.progress.setMax(100);
        LinearLayout.LayoutParams plp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(this, 8));
        plp.topMargin = Ui.dp(this, 5);
        ref.progress.setVisibility(View.GONE);
        row.addView(ref.progress, plp);

        LinearLayout actions = new LinearLayout(this);
        actions.setOrientation(LinearLayout.HORIZONTAL);
        actions.setPadding(0, Ui.dp(this, 8), 0, 0);
        ref.primary = Ui.button(this, "Open", true);
        ref.primary.setTextSize(12.5f);
        ref.secondary = Ui.button(this, "Delete", false);
        ref.secondary.setTextSize(12.5f);
        LinearLayout.LayoutParams alp = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        alp.rightMargin = Ui.dp(this, 5);
        actions.addView(ref.primary, alp);
        LinearLayout.LayoutParams blp = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        blp.leftMargin = Ui.dp(this, 5);
        actions.addView(ref.secondary, blp);
        row.addView(actions, Ui.lpMatch());

        ref.row = row;
        ref.primary.setOnClickListener(v -> {
            if (ref.running) { stopDownload(ref); return; }
            if (ref.success) { openDownloadedFile(ref); return; }
            removeDownloadEntryOnly(ref);
        });
        ref.secondary.setOnClickListener(v -> {
            if (ref.running) { stopDownload(ref); return; }
            confirmDeleteDownload(ref);
        });
        row.setOnClickListener(v -> { if (ref.success) openDownloadedFile(ref); });

        downloadRows.add(ref);
        updateDownloadRow(ref);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.bottomMargin = Ui.dp(this, 8);
        row.setLayoutParams(lp);
        return row;
    }

    void updateDownloadsRows() {
        for (DownloadRowRef ref : new ArrayList<>(downloadRows)) {
            if (ref.row != null && ref.row.getParent() != null) updateDownloadRow(ref);
        }
    }

    void updateDownloadRow(DownloadRowRef ref) {
        String status;
        int pct = ref.done ? 100 : 0;
        boolean success = false;
        boolean running = false;
        boolean missing = false;
        boolean failed = false;
        if (ref.nativeDl) {
            JSONObject latest = findDownloadEntry(ref.key);
            if (latest != null) {
                ref.entry = latest;
                ref.done = latest.optBoolean("done", false);
                ref.uri = latest.optString("uri", ref.uri);
            }
            NativeDownload t = nativeDownloads.get(ref.key);
            String state = t != null ? t.state : ref.entry.optString("state", ref.done ? "done" : "");
            if (t != null) pct = t.pct;
            if ((t != null && t.done) || ref.done || "done".equals(state)) {
                success = true;
                pct = 100;
            } else if ("running".equals(state)) {
                if (t == null) {
                    missing = true; // app process was restarted while the transfer was active
                } else {
                    running = true;
                }
            } else if ("failed".equals(state)) {
                failed = true;
            } else {
                missing = true;
            }
            if (success) {
                status = "Saved";
            } else if (running) {
                if (pct > 0) status = "Downloading " + pct + "%";
                else if (t != null && t.got > 0) status = "Downloading " + formatBytes(t.got);
                else status = "Starting…";
            } else if (failed) {
                String err = t != null ? t.error : ref.entry.optString("error", "");
                status = "Failed" + (err == null || err.isEmpty() ? "" : ": " + err);
            } else if ("running".equals(state) || "interrupted".equals(state)) {
                status = "Interrupted";
            } else if ("canceled".equals(state)) {
                status = "Canceled";
            } else {
                status = "Removed";
            }
        } else {
            success = ref.done;
            int reason = -1;
            if (!ref.done) {
                if (ref.id > 0) {
                    DownloadManager dm = (DownloadManager) getSystemService(DOWNLOAD_SERVICE);
                    Cursor c = null;
                    try {
                        if (dm == null) throw new IllegalStateException();
                        c = dm.query(new DownloadManager.Query().setFilterById(ref.id));
                        if (c != null && c.moveToFirst()) {
                            int st = c.getInt(c.getColumnIndexOrThrow(DownloadManager.COLUMN_STATUS));
                            long got = c.getLong(c.getColumnIndexOrThrow(DownloadManager.COLUMN_BYTES_DOWNLOADED_SO_FAR));
                            long total = c.getLong(c.getColumnIndexOrThrow(DownloadManager.COLUMN_TOTAL_SIZE_BYTES));
                            reason = c.getInt(c.getColumnIndexOrThrow(DownloadManager.COLUMN_REASON));
                            if (total > 0) pct = (int) Math.min(100, got * 100 / total);
                            if (st == DownloadManager.STATUS_SUCCESSFUL) { success = true; pct = 100; }
                            else if (st == DownloadManager.STATUS_FAILED) { failed = true; }
                            else { running = true; }
                        } else {
                            missing = true;
                        }
                    } catch (Exception ex) {
                        missing = true;
                    } finally {
                        if (c != null) c.close();
                    }
                } else {
                    missing = true;
                }
            }
            if (success) status = ref.done ? "Saved" : "Downloaded";
            else if (running) status = "Downloading " + pct + "%";
            else if (missing) status = "Removed";
            else if (reason > 0) status = "Failed (" + reason + ")";
            else status = "Failed";
        }

        ref.success = success;
        ref.running = running;
        ref.missing = missing;
        ref.pct = pct;
        ref.status.setText(status);
        ref.status.setTextColor(success ? Ui.MUTED : (running || failed ? Ui.ACCENT : Ui.FAINT));
        ref.progress.setVisibility(running ? View.VISIBLE : View.GONE);
        ref.progress.setProgress(pct);
        if (running) {
            ref.primary.setText("Stop");
            ref.primary.setVisibility(View.VISIBLE);
            ref.secondary.setText("Remove");
            ref.secondary.setVisibility(View.VISIBLE);
        } else if (success) {
            ref.primary.setText("Open");
            ref.primary.setVisibility(View.VISIBLE);
            ref.secondary.setText("Delete");
            ref.secondary.setVisibility(View.VISIBLE);
        } else {
            ref.primary.setText("Remove");
            ref.primary.setVisibility(View.VISIBLE);
            ref.secondary.setVisibility(View.GONE);
        }
    }

    void cancelNativeTask(NativeDownload t) {
        if (t == null) return;
        t.canceled = true;
        try { OutputStream o = t.out; if (o != null) o.close(); } catch (Throwable ignored) {}
        try { HttpURLConnection c = t.conn; if (c != null) c.disconnect(); } catch (Throwable ignored) {}
    }

    void openDownloadedFile(DownloadRowRef ref) {
        try {
            Uri uri;
            if (ref.nativeDl) {
                if (ref.uri == null || ref.uri.isEmpty()) {
                    Toast.makeText(this, "This file is no longer available", Toast.LENGTH_SHORT).show();
                    return;
                }
                uri = Uri.parse(ref.uri);
            } else {
                DownloadManager dm = (DownloadManager) getSystemService(DOWNLOAD_SERVICE);
                if (ref.id > 0 && dm != null) uri = dm.getUriForDownloadedFile(ref.id);
                else uri = Uri.parse(ref.uri);
            }
            if (uri == null) {
                Toast.makeText(this, "This file is no longer available", Toast.LENGTH_SHORT).show();
                return;
            }
            Intent in = new Intent(Intent.ACTION_VIEW);
            in.setDataAndType(uri, ref.mime == null || ref.mime.isEmpty() ? "*/*" : ref.mime);
            in.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK);
            startActivity(in);
        } catch (Throwable t) {
            Toast.makeText(this, "No app can open this file", Toast.LENGTH_SHORT).show();
        }
    }

    void stopDownload(DownloadRowRef ref) {
        if (ref.nativeDl) {
            NativeDownload task = nativeDownloads.get(ref.key);
            cancelNativeTask(task);
            removeDownloadEntryOnly(ref);
            Toast.makeText(this, "Download stopped", Toast.LENGTH_SHORT).show();
            return;
        }
        DownloadManager dm = (DownloadManager) getSystemService(DOWNLOAD_SERVICE);
        if (ref.id > 0 && dm != null) {
            try { dm.remove(ref.id); } catch (Throwable ignored) {}
        }
        removeDownloadEntryOnly(ref);
        Toast.makeText(this, "Download stopped", Toast.LENGTH_SHORT).show();
    }

    void removeDownloadEntryOnly(DownloadRowRef ref) {
        List<JSONObject> all = downloadEntries();
        String key = ref.key == null ? downloadEntryKey(ref.entry) : ref.key;
        List<JSONObject> keep = new ArrayList<>();
        boolean removed = false;
        for (JSONObject x : all) {
            if (!removed && downloadEntryKey(x).equals(key)) { removed = true; continue; }
            keep.add(x);
        }
        saveDownloadEntries(keep);
        NativeDownload task = nativeDownloads.remove(key);
        if (task != null && !task.done) cancelNativeTask(task);
        if (downloadsDialog != null && downloadsDialog.isShowing()) refreshDownloadsRows();
    }

    void confirmDeleteDownload(DownloadRowRef ref) {
        if (ref.running) { stopDownload(ref); return; }
        android.app.Dialog dlg = Ui.dialog(this, "Delete file?", false, 0.9f);
        LinearLayout body = Ui.dialogRoot(dlg);
        if (body == null) return;
        TextView desc = Ui.text(this, ref.name + "\n\nThis removes the downloaded file from your phone.", 13, Ui.MUTED, false);
        desc.setLineSpacing(0, 1.25f);
        body.addView(desc, Ui.lpMatch());
        TextView del = Ui.button(this, "Delete", true);
        del.setBackground(Ui.round(Ui.DANGER, 12, 0, 0, this));
        LinearLayout.LayoutParams dlp = Ui.lpMatch(); dlp.topMargin = Ui.dp(this, 16);
        del.setOnClickListener(v -> { dlg.dismiss(); deleteDownloadFile(ref); });
        body.addView(del, dlp);
        TextView cancel = Ui.button(this, "Cancel", false);
        LinearLayout.LayoutParams clp = Ui.lpMatch(); clp.topMargin = Ui.dp(this, 8);
        cancel.setOnClickListener(v -> dlg.dismiss());
        body.addView(cancel, clp);
    }

    void deleteDownloadFile(DownloadRowRef ref) {
        try {
            if (ref.nativeDl) {
                NativeDownload task = nativeDownloads.get(ref.key);
                if (task != null && !task.done) cancelNativeTask(task);
                if (ref.uri != null && !ref.uri.isEmpty()) {
                    Uri uri = Uri.parse(ref.uri);
                    try {
                        if ("file".equals(uri.getScheme())) {
                            File f = new File(uri.getPath());
                            if (f.exists()) f.delete();
                        } else {
                            getContentResolver().delete(uri, null, null);
                        }
                    } catch (Throwable ignored) {}
                }
                removeDownloadEntryOnly(ref);
                Toast.makeText(this, "File deleted", Toast.LENGTH_SHORT).show();
                return;
            }
            DownloadManager dm = (DownloadManager) getSystemService(DOWNLOAD_SERVICE);
            if (ref.id > 0 && dm != null) {
                try { dm.remove(ref.id); } catch (Throwable ignored) {}
            } else if (!ref.uri.isEmpty()) {
                Uri uri = Uri.parse(ref.uri);
                try {
                    if ("file".equals(uri.getScheme())) {
                        File f = new File(uri.getPath());
                        if (f.exists()) f.delete();
                    } else {
                        getContentResolver().delete(uri, null, null);
                    }
                } catch (Throwable ignored) {}
            }
            removeDownloadEntryOnly(ref);
            Toast.makeText(this, "File deleted", Toast.LENGTH_SHORT).show();
        } catch (Throwable t) {
            Toast.makeText(this, "Could not delete file", Toast.LENGTH_SHORT).show();
        }
    }

    // ---------------------------------------------------------------- Settings

    void openSettings() {
        DialogBuilder:
        {
            settingsDialog = Ui.dialog(this, "Settings", true, 0.92f);
            LinearLayout body = Ui.dialogRoot(settingsDialog);
            if (body == null) break DialogBuilder;

            TextView sec1 = Ui.text(this, "SEARCH", 10, Ui.FAINT, true);
            sec1.setPadding(0, Ui.dp(this, 4), 0, Ui.dp(this, 6));
            body.addView(sec1, Ui.lpMatch());
            TextView engine = Ui.button(this, "Search engine: " + engineLabel(), false);
            engine.setOnClickListener(v -> {
                String cur = prefs.getString("engine", "google");
                String next = cur.equals("google") ? "bing" : cur.equals("bing") ? "ddg" : "google";
                prefs.edit().putString("engine", next).apply();
                ((TextView) v).setText("Search engine: " + engineLabel());
                updateAddressHint();
                if (startSearch != null) updateStartHint();
            });
            body.addView(engine, Ui.lpMatch());
            final TextView defBrowser = Ui.button(this, "Default browser: " + (isDefaultBrowser() ? "Rusta" : "Not set"), false);
            defBrowser.setOnClickListener(v -> requestDefaultBrowser());
            LinearLayout.LayoutParams dlp0 = Ui.lpMatch(); dlp0.topMargin = Ui.dp(this, 8);
            body.addView(defBrowser, dlp0);

            TextView sec2 = Ui.text(this, "PRIVACY & TOOLS", 10, Ui.FAINT, true);
            sec2.setPadding(0, Ui.dp(this, 16), 0, Ui.dp(this, 6));
            body.addView(sec2, Ui.lpMatch());

            final TextView ad = Ui.toggleChip(this, "Ad blocking", prefs.getBoolean("adblock", true));
            ad.setOnClickListener(v -> {
                boolean on = !prefs.getBoolean("adblock", true);
                prefs.edit().putBoolean("adblock", on).apply();
                ad.setText("Ad blocking: " + (on ? "On" : "Off"));
                ad.setBackground(Ui.round(on ? Ui.ACCENT : Ui.ELEV, 12, on ? 0 : Ui.BORDER, on ? 0 : 1, this));
                topBar.invalidate();
                if (webView != null) webView.evaluateJavascript(on ? Adblock.COSMETIC_JS : Adblock.CLEAN_JS, null);
            });
            body.addView(ad, Ui.lpMatch());

            final TextView pw = Ui.toggleChip(this, "Save passwords", prefs.getBoolean("passwords", true));
            pw.setOnClickListener(v -> {
                boolean on = !prefs.getBoolean("passwords", true);
                prefs.edit().putBoolean("passwords", on).apply();
                pw.setText("Save passwords: " + (on ? "On" : "Off"));
                pw.setBackground(Ui.round(on ? Ui.ACCENT : Ui.ELEV, 12, on ? 0 : Ui.BORDER, on ? 0 : 1, this));
            });
            body.addView(pw, Ui.lpMatch());

            final TextView hist = Ui.toggleChip(this, "History suggestions", historyEnabled());
            hist.setOnClickListener(v -> {
                boolean on = !prefs.getBoolean("history", true);
                prefs.edit().putBoolean("history", on).apply();
                hist.setText("History suggestions: " + (on ? "On" : "Off"));
                hist.setBackground(Ui.round(on ? Ui.ACCENT : Ui.ELEV, 12, on ? 0 : Ui.BORDER, on ? 0 : 1, this));
                if (!on) hideSuggestions();
            });
            body.addView(hist, Ui.lpMatch());

            LinearLayout row = new LinearLayout(this);
            row.setOrientation(LinearLayout.HORIZONTAL);
            LinearLayout.LayoutParams rlp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            rlp.topMargin = Ui.dp(this, 12);
            TextView clearHist = Ui.button(this, "Clear history", false);
            clearHist.setTextSize(12.5f);
            clearHist.setOnClickListener(v -> {
                if (history != null) history.clear();
                hideSuggestions();
                Toast.makeText(this, "History cleared", Toast.LENGTH_SHORT).show();
            });
            TextView clearPw = Ui.button(this, "Clear passwords", false);
            clearPw.setTextSize(12.5f);
            clearPw.setOnClickListener(v -> {
                if (vault != null) vault.deleteAll();
                pendingPw = null;
                Toast.makeText(this, "All saved passwords deleted", Toast.LENGTH_SHORT).show();
            });
            LinearLayout.LayoutParams half = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
            half.rightMargin = Ui.dp(this, 6);
            row.addView(clearHist, half);
            LinearLayout.LayoutParams half2 = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
            half2.leftMargin = Ui.dp(this, 6);
            row.addView(clearPw, half2);
            body.addView(row, rlp);

            TextView channels = Ui.button(this, "Telegram channels (" + vpn.channels.size() + ")", false);
            LinearLayout.LayoutParams clp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            clp.topMargin = Ui.dp(this, 12);
            channels.setOnClickListener(v -> { if (settingsDialog != null) settingsDialog.dismiss(); vpnPanel.openChannelsEditor(); });
            body.addView(channels, clp);

            TextView star = Ui.button(this, "★ Star on GitHub", false);
            LinearLayout.LayoutParams slp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            slp.topMargin = Ui.dp(this, 8);
            star.setOnClickListener(v -> {
                if (settingsDialog != null) settingsDialog.dismiss();
                newWebTab("https://github.com/mr-r0ot/Rusta-Browser");
            });
            body.addView(star, slp);

            TextView done = Ui.button(this, "Done", true);
            LinearLayout.LayoutParams dlp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            dlp.topMargin = Ui.dp(this, 16);
            done.setOnClickListener(v -> { if (settingsDialog != null) settingsDialog.dismiss(); });
            body.addView(done, dlp);
            settingsDialog.setOnDismissListener(dlg -> settingsDialog = null);
        }
    }

    void updateStartHint() {
        if (startSearch != null) startSearch.setHint(privateMode ? "Search privately or type a URL" : "Search " + engineLabel() + " or type a URL");
    }

    // ---------------------------------------------------------------- lifecycle / back

    @Override
    protected void onResume() {
        super.onResume();
        if (topBar != null) topBar.invalidate();
        if (bottomBar != null) bottomBar.invalidate();
    }

    @Override
    protected void onPause() {
        super.onPause();
        saveSession();
    }

    @Override
    protected void onStop() {
        super.onStop();
        saveSession();
        dismissTransientDialogs();
    }

    @Override
    protected void onDestroy() {
        hideSuggestions();
        if (downloadsRefresh != null) main.removeCallbacks(downloadsRefresh);
        if (vpnPanel != null) vpnPanel.destroy();
        if (vpn != null) vpn.stopCore();
        if (isPrivateMode() && Build.VERSION.SDK_INT >= 28) {
            try {
                CookieManager.getInstance().removeAllCookies(null);
                CookieManager.getInstance().flush();
                WebStorage.getInstance().deleteAllData();
                if (webView != null) webView.clearCache(true);
            } catch (Throwable ignored) {}
        }
        super.onDestroy();
    }

    @Override
    public void onBackPressed() {
        if (suggestPopup != null && suggestPopup.isShowing()) { hideSuggestions(); return; }
        if (vpnPanel != null && vpnPanel.isShowing()) { vpnPanel.dismiss(); return; }
        if (downloadsDialog != null && downloadsDialog.isShowing()) { downloadsDialog.dismiss(); return; }
        if (settingsDialog != null && settingsDialog.isShowing()) { settingsDialog.dismiss(); return; }
        TabItem t = activeTab();
        if (t != null && !t.isStart && webView != null && webView.canGoBack()) { webView.goBack(); return; }
        if (addrEdit != null && addrEdit.hasFocus()) { addrEdit.clearFocus(); hideKeyboard(addrEdit); hideSuggestions(); return; }
        if (tabs.size() > 1) { closeTab(active); return; }
        super.onBackPressed();
    }
}
