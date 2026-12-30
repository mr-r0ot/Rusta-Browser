package com.rusta.browser;

import android.app.Dialog;
import android.content.Intent;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;
import java.util.ArrayList;
import java.util.List;

class VpnPanel {
    private final MainActivity activity;
    private final VpnManager vpn;
    private final Handler main = new Handler(Looper.getMainLooper());
    private Dialog dialog;
    private TextView statusView, detailView, progressView, connectBtn, channelsBtn;
    private LinearLayout serverBox;
    private boolean healthRunning = false;
    private boolean checkingHealth = false;

    VpnPanel(MainActivity activity, VpnManager vpn) {
        this.activity = activity;
        this.vpn = vpn;
    }

    boolean isShowing() { return dialog != null && dialog.isShowing(); }
    void dismiss() { if (dialog != null) { try { dialog.dismiss(); } catch (Throwable ignored) {} } }

    void show() {
        if (isShowing()) { refresh(); return; }
        dialog = Ui.dialog(activity, "Rusta VPN", true, 0.94f);
        LinearLayout body = Ui.dialogRoot(dialog);
        if (body == null) return;
        statusView = Ui.text(activity, "Disconnected", 12, Ui.ACCENT, true);
        body.addView(statusView, Ui.lpMatch());
        detailView = Ui.text(activity, "Free unlimited VPN from public Telegram configs", 12, Ui.MUTED, false);
        detailView.setPadding(0, Ui.dp(activity, 3), 0, Ui.dp(activity, 10));
        body.addView(detailView, Ui.lpMatch());

        connectBtn = Ui.button(activity, "Connect", true);
        connectBtn.setTextSize(15);
        connectBtn.setOnClickListener(v -> {
            if (vpn.fetching) return;
            if (vpn.connected) disconnect();
            else connectServer(0);
        });
        body.addView(connectBtn, Ui.lpMatch());

        TextView socks = Ui.text(activity, "SOCKS 127.0.0.1:10809  ·  WebView HTTP proxy 127.0.0.1:10808", 10.5f, Ui.FAINT, false);
        socks.setPadding(0, Ui.dp(activity, 8), 0, Ui.dp(activity, 8));
        body.addView(socks, Ui.lpMatch());

        LinearLayout row = new LinearLayout(activity);
        row.setOrientation(LinearLayout.HORIZONTAL);
        TextView fetch = Ui.button(activity, "Get Servers", false);
        fetch.setTextSize(12f);
        fetch.setOnClickListener(v -> fetchServers());
        channelsBtn = Ui.button(activity, "Channels (" + vpn.channels.size() + ")", false);
        channelsBtn.setTextSize(12f);
        channelsBtn.setOnClickListener(v -> openChannelsEditor());
        TextView imp = Ui.button(activity, "Import", false);
        imp.setTextSize(12f);
        imp.setOnClickListener(v -> openImportDialog());
        LinearLayout.LayoutParams p1 = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1.15f);
        p1.rightMargin = Ui.dp(activity, 3);
        LinearLayout.LayoutParams p2 = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1.15f);
        p2.leftMargin = Ui.dp(activity, 3); p2.rightMargin = Ui.dp(activity, 3);
        LinearLayout.LayoutParams p3 = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 0.8f);
        p3.leftMargin = Ui.dp(activity, 3);
        row.addView(fetch, p1);
        row.addView(channelsBtn, p2);
        row.addView(imp, p3);
        body.addView(row, Ui.lpMatch());

        progressView = Ui.text(activity, "", 11, Ui.ACCENT, false);
        progressView.setPadding(0, Ui.dp(activity, 8), 0, Ui.dp(activity, 4));
        body.addView(progressView, Ui.lpMatch());

        serverBox = new LinearLayout(activity);
        serverBox.setOrientation(LinearLayout.VERTICAL);
        body.addView(serverBox, Ui.lpMatch());
        dialog.setOnDismissListener(d -> dialog = null);
        refresh();
    }

    String flag(short ignored) { return ""; }

    void refresh() {
        if (activity.topBar != null) activity.topBar.invalidate();
        if (activity.bottomBar != null) activity.bottomBar.invalidate();
        if (dialog == null || !dialog.isShowing()) return;
        statusView.setText(vpn.connected ? "Connected" : (vpn.fetching ? "Fetching / testing…" : "Disconnected"));
        statusView.setTextColor(vpn.connected ? Ui.ACCENT : Ui.MUTED);
        if (vpn.connected && vpn.selected != null) {
            VpnManager.Server s = vpn.selected;
            int idx = vpn.servers.indexOf(s) + 1;
            detailView.setText("Server " + idx + "  " + s.flag + "  ·  " + s.tcpMs + " ms  ·  score " + s.score);
            connectBtn.setText("Disconnect");
            connectBtn.setBackground(Ui.round(Ui.ACCENT_SOFT, 12, Ui.ACCENT, 1, activity));
            connectBtn.setTextColor(Ui.ACCENT);
        } else {
            detailView.setText(vpn.servers.isEmpty() ? "No servers yet. Tap Get New Servers." : "Pick a server below or connect to the fastest one.");
            connectBtn.setText("Connect");
            connectBtn.setBackground(Ui.round(Ui.ACCENT, 12, 0, 0, activity));
            connectBtn.setTextColor(0xFFFFFFFF);
        }
        channelsBtn.setText("Channels (" + vpn.channels.size() + ")");
        serverBox.removeAllViews();
        int limit = Math.min(vpn.servers.size(), 80);
        for (int i = 0; i < limit; i++) {
            final int idx = i;
            VpnManager.Server s = vpn.servers.get(i);
            boolean sel = vpn.connected && vpn.selected == s;
            TextView row = Ui.text(activity, "Server " + (i + 1) + "  " + s.flag + "  —  " + (s.tcpMs > 0 ? s.tcpMs + " ms" : "not pinged") + "   ·   score " + s.score, 12.5f, sel ? Ui.ACCENT : Ui.TEXT, sel);
            row.setBackground(Ui.round(sel ? Ui.ACCENT_SOFT : Ui.CARD, 11, sel ? Ui.ACCENT : Ui.BORDER, 1, activity));
            row.setPadding(Ui.dp(activity, 12), Ui.dp(activity, 10), Ui.dp(activity, 12), Ui.dp(activity, 10));
            row.setOnClickListener(v -> {
                if (vpn.fetching) return;
                if (vpn.connected) { disconnect(); }
                connectServer(idx);
            });
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            lp.bottomMargin = Ui.dp(activity, 6);
            serverBox.addView(row, lp);
        }
        if (vpn.servers.isEmpty()) {
            TextView empty = Ui.text(activity, "Use public Telegram channels to discover free configs. Rusta tests them in parallel and keeps the best ones.", 12, Ui.MUTED, false);
            empty.setPadding(0, Ui.dp(activity, 8), 0, Ui.dp(activity, 8));
            serverBox.addView(empty, Ui.lpMatch());
        }
    }

    void startService() {
        try {
            Intent i = new Intent(activity, VpnKeepAliveService.class);
            if (Build.VERSION.SDK_INT >= 26) activity.startForegroundService(i); else activity.startService(i);
        } catch (Throwable ignored) {}
    }

    void stopService() {
        try { activity.stopService(new Intent(activity, VpnKeepAliveService.class)); } catch (Throwable ignored) {}
    }

    void connectServer(int start) {
        if (vpn.servers.isEmpty()) {
            Toast.makeText(activity, "No servers yet — tap Get New Servers", Toast.LENGTH_SHORT).show();
            return;
        }
        if (vpn.connected) disconnect();
        final int st = Math.max(0, start);
        statusView.setText("Connecting…");
        detailView.setText("Testing server with the embedded Xray core…");
        connectBtn.setEnabled(false);
        new Thread(() -> {
            int tried = 0;
            for (int i = st; i < vpn.servers.size() && tried < 6; i++, tried++) {
                VpnManager.Server s = vpn.servers.get(i);
                String label = "Server " + (i + 1) + " " + s.flag + " — checking HTTPS…";
                main.post(() -> detailView.setText(label));
                if (vpn.startCore(s) && vpn.httpReachableViaProxy()) {
                    s.success++;
                    s.score = VpnManager.score(s.tcpMs, s.success, s.fail);
                    if (!activity.privateMode) vpn.saveServers();
                    main.post(() -> {
                        vpn.applyProxy(activity, true, null);
                        vpn.connected = true;
                        vpn.selected = s;
                        startService();
                        connectBtn.setEnabled(true);
                        boolean proxySupported = androidx.webkit.WebViewFeature.isFeatureSupported(androidx.webkit.WebViewFeature.PROXY_OVERRIDE);
                        progressView.setText(proxySupported ? "Connected — GitHub HTTPS probe passed" : "Connected — WebView proxy NOT supported");
                        startHealth();
                        refresh();
                    });
                    return;
                } else {
                    vpn.stopCore();
                    s.fail++;
                    s.score = VpnManager.score(s.tcpMs, s.success, s.fail);
                }
            }
            if (!activity.privateMode) vpn.saveServers();
            main.post(() -> {
                connectBtn.setEnabled(true);
                vpn.connected = false;
                vpn.selected = null;
                refresh();
                progressView.setText("Could not connect through the selected servers. " + (vpn.coreLog().isEmpty() ? "" : "Details are in the VPN log."));
                Toast.makeText(activity, "VPN connection failed", Toast.LENGTH_SHORT).show();
            });
        }, "rusta-vpn-connect").start();
    }

    void disconnect() {
        stopHealth();
        vpn.stopCore();
        vpn.connected = false;
        vpn.selected = null;
        vpn.applyProxy(activity, false, null);
        stopService();
        refresh();
    }

    void fetchServers() {
        if (vpn.fetching) return;
        progressView.setText("Fetching public Telegram channels…");
        VpnManager.Listener listener = new VpnManager.Listener() {
            @Override public void onProgress(String text) { progressView.setText(text); }
            @Override public void onServers(List<VpnManager.Server> list, String stats) {
                progressView.setText("Ready: " + stats);
                if (!vpn.connected && !list.isEmpty()) {
                    vpn.servers.clear(); vpn.servers.addAll(list);
                    refresh();
                    connectServer(0);
                } else refresh();
            }
            @Override public void onError(String message) {
                progressView.setText(message);
                Toast.makeText(activity, message, Toast.LENGTH_LONG).show();
            }
        };
        if (vpn.connected) {
            vpn.fetch(true, listener);
            return;
        }
        if (!vpn.servers.isEmpty()) {
            progressView.setText("Connecting through a saved server, then fetching…");
            new Thread(() -> {
                int tried = 0;
                for (int i = 0; i < vpn.servers.size() && tried < 3; i++, tried++) {
                    VpnManager.Server s = vpn.servers.get(i);
                    if (vpn.startCore(s)) {
                        vpn.connected = true;
                        vpn.selected = s;
                        main.post(() -> {
                            vpn.applyProxy(activity, true, null);
                            vpn.connected = true;
                            vpn.selected = s;
                            startService();
                            startHealth();
                            refresh();
                            vpn.fetch(true, listener);
                        });
                        return;
                    }
                }
                main.post(() -> {
                    vpn.connected = false;
                    progressView.setText("Saved servers did not answer; trying direct Telegram…");
                    vpn.fetch(false, listener);
                });
            }, "rusta-vpn-bootstrap").start();
        } else {
            vpn.fetch(false, listener);
        }
    }

    void openImportDialog() {
        Dialog d = Ui.dialog(activity, "Import config", true, 0.94f);
        LinearLayout body = Ui.dialogRoot(d);
        if (body == null) return;
        TextView hint = Ui.text(activity, "Paste one or more vless:// trojan:// or ss:// links (one per line). Great for first-run bootstrap when Telegram is blocked.", 12, Ui.MUTED, false);
        body.addView(hint, Ui.lpMatch());
        EditText edit = new EditText(activity);
        edit.setTextSize(12.5f);
        edit.setTextColor(Ui.TEXT);
        edit.setHintTextColor(Ui.FAINT);
        edit.setHint("vless://…  or  trojan://…  or  ss://…");
        edit.setBackground(Ui.round(Ui.CARD, 12, Ui.BORDER, 1, activity));
        edit.setPadding(Ui.dp(activity, 10), Ui.dp(activity, 10), Ui.dp(activity, 10), Ui.dp(activity, 10));
        edit.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE | InputType.TYPE_TEXT_VARIATION_URI);
        edit.setMinLines(4);
        edit.setMaxLines(8);
        edit.setGravity(Gravity.TOP | Gravity.START);
        LinearLayout.LayoutParams elp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 140));
        elp.topMargin = Ui.dp(activity, 8);
        body.addView(edit, elp);
        TextView save = Ui.button(activity, "Import & add to servers", true);
        LinearLayout.LayoutParams slp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        slp.topMargin = Ui.dp(activity, 12);
        save.setOnClickListener(v -> {
            int added = 0;
            for (String line : edit.getText().toString().split("\\r?\\n")) {
                line = line.trim();
                if (line.isEmpty()) continue;
                VpnManager.Server s = VpnManager.parseUri(line);
                if (s == null) continue;
                boolean dup = false;
                for (VpnManager.Server x : vpn.servers) if (x.key.equals(s.key)) { dup = true; break; }
                if (!dup) { s.tcpMs = 1; s.score = 60; vpn.servers.add(0, s); added++; }
            }
            if (added > 0) {
                if (!activity.privateMode) vpn.saveServers();
                Toast.makeText(activity, added + " config(s) imported", Toast.LENGTH_SHORT).show();
                d.dismiss();
                refresh();
            } else {
                Toast.makeText(activity, "No valid supported config found", Toast.LENGTH_LONG).show();
            }
        });
        body.addView(save, slp);
        d.show();
    }

    void openChannelsEditor() {
        Dialog d = Ui.dialog(activity, "Telegram channels", true, 0.94f);
        LinearLayout body = Ui.dialogRoot(d);
        if (body == null) return;
        TextView warn = Ui.text(activity, "Public channels only — no Telegram login is used. One @channel per line; lines starting with # are ignored.", 12, Ui.MUTED, false);
        body.addView(warn, Ui.lpMatch());
        EditText edit = new EditText(activity);
        edit.setTextSize(13);
        edit.setTextColor(Ui.TEXT);
        edit.setHintTextColor(Ui.FAINT);
        edit.setBackground(Ui.round(Ui.CARD, 12, Ui.BORDER, 1, activity));
        edit.setPadding(Ui.dp(activity, 10), Ui.dp(activity, 10), Ui.dp(activity, 10), Ui.dp(activity, 10));
        edit.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE);
        edit.setMinLines(8);
        edit.setMaxLines(14);
        edit.setGravity(Gravity.TOP | Gravity.START);
        StringBuilder sb = new StringBuilder();
        for (String c : vpn.channels) sb.append('@').append(c).append('\n');
        edit.setText(sb.toString());
        LinearLayout.LayoutParams elp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 240));
        elp.topMargin = Ui.dp(activity, 8);
        body.addView(edit, elp);
        LinearLayout row = new LinearLayout(activity);
        row.setOrientation(LinearLayout.HORIZONTAL);
        TextView cancel = Ui.button(activity, "Cancel", false);
        cancel.setOnClickListener(v -> d.dismiss());
        TextView save = Ui.button(activity, "Save channels", true);
        save.setOnClickListener(v -> {
            List<String> list = new ArrayList<>();
            for (String line : edit.getText().toString().split("\\r?\\n")) list.add(line);
            vpn.saveChannels(list);
            d.dismiss();
            Toast.makeText(activity, vpn.channels.size() + " channels saved", Toast.LENGTH_SHORT).show();
            refresh();
        });
        LinearLayout.LayoutParams lp1 = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        lp1.rightMargin = Ui.dp(activity, 4); lp1.topMargin = Ui.dp(activity, 12);
        LinearLayout.LayoutParams lp2 = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        lp2.leftMargin = Ui.dp(activity, 4); lp2.topMargin = Ui.dp(activity, 12);
        row.addView(cancel, lp1); row.addView(save, lp2);
        body.addView(row, Ui.lpMatch());
        d.show();
    }

    void startHealth() {
        healthRunning = true;
        main.removeCallbacks(healthCheck);
        main.postDelayed(healthCheck, 4000);
    }

    void stopHealth() {
        healthRunning = false;
        main.removeCallbacks(healthCheck);
    }

    private final Runnable healthCheck = new Runnable() {
        @Override public void run() {
            if (!healthRunning || !vpn.connected || vpn.selected == null) return;
            if (checkingHealth) { main.postDelayed(this, 4000); return; }
            checkingHealth = true;
            new Thread(() -> {
                boolean ok = vpn.httpReachableViaProxy();
                checkingHealth = false;
                if (ok) { main.postDelayed(healthCheck, 12000); return; }
                main.post(() -> {
                    if (!vpn.connected) return;
                    VpnManager.Server failed = vpn.selected;
                    if (failed != null) {
                        failed.fail++;
                        failed.score = VpnManager.score(failed.tcpMs, failed.success, failed.fail);
                        if (failed.fail >= 2) vpn.servers.remove(failed);
                        if (!activity.privateMode) vpn.saveServers();
                    }
                    progressView.setText("Server failed — switching to the next best…");
                    vpn.stopCore();
                    vpn.connected = false;
                    VpnManager.Server next = null;
                    for (VpnManager.Server s : vpn.servers) {
                        if (s != failed && (next == null || s.score > next.score)) next = s;
                    }
                    if (next == null) {
                        vpn.applyProxy(activity, false, null);
                        stopService();
                        vpn.connected = false;
                        vpn.selected = null;
                        progressView.setText("VPN disconnected: no working server left. Try Get Servers / Import again.");
                        Toast.makeText(activity, "VPN disconnected: no working server", Toast.LENGTH_LONG).show();
                        refresh();
                        return;
                    }
                    final VpnManager.Server chosen = next;
                    new Thread(() -> {
                        if (vpn.startCore(chosen)) {
                            vpn.connected = true;
                            vpn.selected = chosen;
                            chosen.success++;
                            chosen.score = VpnManager.score(chosen.tcpMs, chosen.success, chosen.fail);
                            if (!activity.privateMode) vpn.saveServers();
                            main.post(() -> { vpn.connected = true; vpn.selected = chosen; refresh(); startHealth(); });
                        } else {
                            main.post(() -> {
                                vpn.connected = false;
                                vpn.selected = null;
                                vpn.applyProxy(activity, false, null);
                                stopService();
                                progressView.setText("VPN disconnected: could not connect to another server.");
                                refresh();
                            });
                        }
                    }, "rusta-vpn-failover").start();
                });
            }, "rusta-vpn-health").start();
        }
    };

    void destroy() {
        stopHealth();
        vpn.stopCore();
        vpn.applyProxy(activity, false, null);
        stopService();
    }
}
