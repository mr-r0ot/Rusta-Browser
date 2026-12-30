package com.rusta.browser;

import android.content.Intent;
import android.os.Bundle;

/** A persistent Rusta window with its own tab set, search and saved session. */
public class WindowActivity extends MainActivity {
    private String windowId;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        Intent it = getIntent();
        windowId = it == null ? null : it.getStringExtra("windowId");
        if (windowId == null || windowId.isEmpty()) windowId = newWindowId();
        registerWindow(windowId, null);
        super.onCreate(savedInstanceState);
    }

    @Override protected String sessionKey() { return "rusta_window_" + windowId; }
    @Override protected boolean isMainWindow() { return false; }
    @Override protected boolean closeWindowOnLastTab() { return true; }
    @Override String currentWindowKey() { return windowId; }

    @Override
    public void finish() {
        boolean changing = false;
        if (android.os.Build.VERSION.SDK_INT >= 26) changing = isChangingConfigurations();
        if (!changing) removeWindowRecord(windowId);
        super.finish();
    }

    @Override
    protected void onPause() {
        super.onPause();
        TabItem t = activeTab();
        if (t != null) updateWindowTitle(windowId, t.isStart ? "Rusta Window" : (t.title == null || t.title.isEmpty() ? "Rusta Window" : t.title));
    }
}
