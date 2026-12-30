package com.rusta.browser;

import android.app.Activity;
import android.content.Context;
import android.content.SharedPreferences;
import android.os.Handler;
import android.os.Looper;
import androidx.webkit.ProxyConfig;
import androidx.webkit.ProxyController;
import org.json.JSONArray;
import org.json.JSONObject;
import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.net.HttpURLConnection;
import java.net.InetSocketAddress;
import java.net.Proxy;
import java.net.Socket;
import java.net.URI;
import java.net.URL;
import java.net.URLDecoder;
import java.net.URLEncoder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

class VpnManager {
    static final int HTTP_PORT = 10808;
    static final int SOCKS_PORT = 10809;

    static class Server {
        String key = "", uri = "", protocol = "", host = "", remark = "", flag = "NET", ip = "";
        int port = 0, tcpMs = 0, score = 0, success = 0, fail = 0;
        int ping() { return tcpMs; }
    }

    interface Listener {
        void onProgress(String text);
        void onServers(List<Server> servers, String stats);
        void onError(String message);
    }

    private final Context app;
    private final boolean privateMode;
    private final SharedPreferences prefs;
    private final Handler main = new Handler(Looper.getMainLooper());
    final List<Server> servers = new ArrayList<>();
    List<String> channels = new ArrayList<>();
    volatile boolean connected = false;
    volatile Server selected = null;
    private Process proc;
    private final StringBuffer coreLog = new StringBuffer();
    volatile boolean fetching = false;

    VpnManager(Context app, boolean privateMode) {
        this.app = app.getApplicationContext();
        this.privateMode = privateMode;
        this.prefs = app.getSharedPreferences("rusta_vpn", Context.MODE_PRIVATE);
        loadServers();
        loadChannels();
    }

    void loadServers() {
        servers.clear();
        try {
            JSONArray a = new JSONArray(prefs.getString("servers", "[]"));
            for (int i = 0; i < a.length(); i++) {
                JSONObject o = a.getJSONObject(i);
                Server s = new Server();
                s.key = o.optString("key"); s.uri = o.optString("uri"); s.protocol = o.optString("protocol");
                s.host = o.optString("host"); s.port = o.optInt("port"); s.remark = o.optString("remark");
                s.flag = o.optString("flag", "NET"); s.ip = o.optString("ip");
                s.tcpMs = o.optInt("tcpMs"); s.score = o.optInt("score");
                s.success = o.optInt("success"); s.fail = o.optInt("fail");
                if (!s.host.isEmpty() && s.port > 0) servers.add(s);
            }
        } catch (Exception ignored) {}
        if (servers.isEmpty()) {
            // Bootstrap cache carried over from the desktop build so first-run users in blocked
            // networks have something to connect to before Telegram is reachable.
            try (InputStream in = app.getAssets().open("bootstrap_servers.json")) {
                ByteArrayOutputStream bo = new ByteArrayOutputStream();
                byte[] buf = new byte[8192]; int n;
                while ((n = in.read(buf)) > 0) bo.write(buf, 0, n);
                JSONObject root = new JSONObject(new String(bo.toByteArray(), StandardCharsets.UTF_8));
                JSONArray a = root.optJSONArray("servers");
                if (a != null) {
                    for (int i = 0; i < a.length(); i++) {
                        JSONObject o = a.getJSONObject(i);
                        Server s = new Server();
                        s.key = o.optString("key"); s.uri = o.optString("uri"); s.protocol = o.optString("protocol");
                        s.host = o.optString("host"); s.port = o.optInt("port"); s.remark = o.optString("remark");
                        s.flag = o.optString("flag", "NET"); s.ip = o.optString("ip");
                        s.tcpMs = o.optInt("tcpMs", o.optInt("real_ms", o.optInt("tcp_ms")));
                        s.score = o.optInt("score", 60); s.success = o.optInt("success"); s.fail = o.optInt("fail");
                        if (!s.host.isEmpty() && s.port > 0) servers.add(s);
                    }
                }
                Collections.sort(servers, (x, y) -> Integer.compare(y.score, x.score));
                if (!servers.isEmpty() && !privateMode) saveServers();
            } catch (Exception ignored) {}
        }
    }

    void saveServers() {
        if (privateMode) return;
        try {
            JSONArray a = new JSONArray();
            for (Server s : servers) {
                JSONObject o = new JSONObject();
                o.put("key", s.key); o.put("uri", s.uri); o.put("protocol", s.protocol);
                o.put("host", s.host); o.put("port", s.port); o.put("remark", s.remark);
                o.put("flag", s.flag); o.put("ip", s.ip); o.put("tcpMs", s.tcpMs);
                o.put("score", s.score); o.put("success", s.success); o.put("fail", s.fail);
                a.put(o);
            }
            prefs.edit().putString("servers", a.toString()).apply();
        } catch (Exception ignored) {}
    }

    void loadChannels() {
        channels = new ArrayList<>();
        String saved = prefs.getString("channels", null);
        if (saved == null) {
            try (BufferedReader r = new BufferedReader(new InputStreamReader(app.getAssets().open("channels_default.txt"), StandardCharsets.UTF_8))) {
                String line;
                while ((line = r.readLine()) != null) {
                    line = line.trim();
                    if (!line.isEmpty() && !channels.contains(line)) channels.add(line);
                }
            } catch (Exception ignored) {}
        } else {
            for (String s : saved.split("\\r?\\n")) {
                s = cleanChannel(s);
                if (!s.isEmpty() && !channels.contains(s)) channels.add(s);
            }
        }
    }

    static String cleanChannel(String raw) {
        if (raw == null) return "";
        String s = raw.trim();
        if (s.startsWith("#")) return "";
        if (s.startsWith("@")) s = s.substring(1);
        if (s.startsWith("https://t.me/")) s = s.substring("https://t.me/".length());
        else if (s.startsWith("t.me/")) s = s.substring("t.me/".length());
        int q = s.indexOf('?');
        if (q >= 0) s = s.substring(0, q);
        while (s.endsWith("/")) s = s.substring(0, s.length() - 1);
        if (!s.matches("[A-Za-z0-9_]+")) return "";
        return s;
    }

    void saveChannels(List<String> list) {
        List<String> clean = new ArrayList<>();
        for (String c : list) {
            String x = cleanChannel(c);
            if (!x.isEmpty() && !clean.contains(x)) clean.add(x);
        }
        channels = clean;
        StringBuilder sb = new StringBuilder();
        for (String c : channels) sb.append(c).append('\n');
        prefs.edit().putString("channels", sb.toString()).apply();
    }

    static String decode(String s) {
        try { return URLDecoder.decode(s.replace("+", "%2B"), "UTF-8"); } catch (Exception e) { return s; }
    }

    static String flagFromRemark(String r) {
        if (r == null) return "NET";
        String l = r.toLowerCase(Locale.ROOT);
        String[][] map = {
                {"germany", "DE"}, {"deutsch", "DE"}, {"آلمان", "DE"}, {"netherland", "NL"}, {"holland", "NL"}, {"هلند", "NL"},
                {"france", "FR"}, {"فرانسه", "FR"}, {"united states", "US"}, {"america", "US"}, {"آمریکا", "US"},
                {"united kingdom", "GB"}, {"england", "GB"}, {"london", "GB"}, {"انگلیس", "GB"}, {"turkey", "TR"}, {"turkiye", "TR"}, {"ترکیه", "TR"},
                {"russia", "RU"}, {"روسیه", "RU"}, {"iran", "IR"}, {"ایران", "IR"}, {"sweden", "SE"}, {"finland", "FI"},
                {"poland", "PL"}, {"singapore", "SG"}, {"japan", "JP"}, {"canada", "CA"}, {"romania", "RO"},
                {"austria", "AT"}, {"switzerland", "CH"}, {"spain", "ES"}, {"italy", "IT"}, {"india", "IN"},
                {"china", "CN"}, {"hong kong", "HK"}, {"korea", "KR"}, {"australia", "AU"}, {"brazil", "BR"},
                {"ukraine", "UA"}, {"czech", "CZ"}, {"latvia", "LV"}, {"lithuania", "LT"}, {"estonia", "EE"},
                {"moldova", "MD"}, {"bulgaria", "BG"}, {"hungary", "HU"}, {"norway", "NO"}, {"denmark", "DK"},
                {"belgium", "BE"}, {"ireland", "IE"}, {"portugal", "PT"}, {"greece", "GR"}, {"israel", "IL"},
                {"georgia", "GE"}, {"armenia", "AM"}, {"azerbaijan", "AZ"}, {"kazakhstan", "KZ"}, {"emirates", "AE"}, {"uae", "AE"}
        };
        for (String[] e : map) if (l.contains(e[0])) return e[1];
        return "NET";
    }

    static String qs(Map<String, String> m, String... keys) {
        for (String k : keys) {
            String v = m.get(k);
            if (v != null && !v.isEmpty()) return v;
        }
        return "";
    }

    static Map<String, String> queryMap(URI u) {
        Map<String, String> m = new HashMap<>();
        String q = u.getRawQuery();
        if (q == null) return m;
        for (String pair : q.split("&")) {
            int i = pair.indexOf('=');
            if (i > 0) {
                m.put(decode(pair.substring(0, i)).toLowerCase(Locale.ROOT), decode(pair.substring(i + 1)));
            }
        }
        return m;
    }

    static Server parseUri(String raw) {
        try {
            String uri = raw.trim();
            int hash = uri.indexOf('#');
            String remark = hash >= 0 ? decode(uri.substring(hash + 1)) : "";
            String base = hash >= 0 ? uri.substring(0, hash) : uri;
            if (base.startsWith("vless://")) {
                URI u = new URI(base);
                if (u.getHost() == null || u.getPort() <= 0 || u.getRawUserInfo() == null) return null;
                Map<String, String> m = queryMap(u);
                String type = qs(m, "type", "net");
                if (!(type.isEmpty() || type.equals("tcp") || type.equals("raw") || type.equals("ws"))) return null;
                String sec = qs(m, "security");
                boolean reality = sec.equals("reality"), tls = sec.equals("tls") || reality, ws = type.equals("ws");
                if (reality && ws) return null;
                Server s = new Server();
                s.uri = uri; s.protocol = "VLESS"; s.host = u.getHost(); s.port = u.getPort();
                s.remark = remark.isEmpty() ? "VLESS" : remark; s.flag = flagFromRemark(remark);
                s.key = "vless|" + s.host + "|" + s.port + "|" + u.getRawUserInfo() + "|" + type + "|" + sec + "|" + qs(m, "pbk", "path");
                return s;
            } else if (base.startsWith("trojan://")) {
                URI u = new URI(base);
                if (u.getHost() == null || u.getPort() <= 0 || u.getRawUserInfo() == null) return null;
                Map<String, String> m = queryMap(u);
                String type = qs(m, "type", "net");
                if (!(type.isEmpty() || type.equals("tcp") || type.equals("raw") || type.equals("ws"))) return null;
                Server s = new Server();
                s.uri = uri; s.protocol = "Trojan"; s.host = u.getHost(); s.port = u.getPort();
                s.remark = remark.isEmpty() ? "Trojan" : remark; s.flag = flagFromRemark(remark);
                s.key = "trojan|" + s.host + "|" + s.port + "|" + u.getRawUserInfo() + "|" + type + "|" + qs(m, "path");
                return s;
            } else if (base.startsWith("ss://")) {
                String body = base.substring(5);
                int qm = body.indexOf('?');
                String query = qm >= 0 ? body.substring(qm + 1) : "";
                if (query.toLowerCase(Locale.ROOT).contains("plugin=")) return null;
                String main = qm >= 0 ? body.substring(0, qm) : body;
                String userinfo, hostport;
                int at = main.lastIndexOf('@');
                if (at > 0) {
                    String u = main.substring(0, at);
                    hostport = decode(main.substring(at + 1));
                    if (u.contains(":")) userinfo = decode(u);
                    else {
                        try { userinfo = new String(android.util.Base64.decode(u, android.util.Base64.URL_SAFE | android.util.Base64.NO_PADDING), StandardCharsets.UTF_8); }
                        catch (Exception e) { try { userinfo = new String(android.util.Base64.decode(u, android.util.Base64.DEFAULT), StandardCharsets.UTF_8); } catch (Exception e2) { userinfo = decode(u); } }
                    }
                } else {
                    byte[] b;
                    try { b = android.util.Base64.decode(main, android.util.Base64.URL_SAFE | android.util.Base64.NO_PADDING); }
                    catch (Exception e) { b = android.util.Base64.decode(main, android.util.Base64.DEFAULT); }
                    String dec = new String(b, StandardCharsets.UTF_8);
                    int a2 = dec.lastIndexOf('@');
                    if (a2 < 0) return null;
                    userinfo = dec.substring(0, a2); hostport = dec.substring(a2 + 1);
                }
                int c = userinfo.indexOf(':');
                if (c <= 0) return null;
                String method = userinfo.substring(0, c), pass = userinfo.substring(c + 1);
                String host; int port;
                if (hostport.startsWith("[")) {
                    int rb = hostport.indexOf(']');
                    if (rb < 0) return null;
                    host = hostport.substring(1, rb);
                    port = Integer.parseInt(hostport.substring(rb + 2));
                } else {
                    int lc = hostport.lastIndexOf(':');
                    if (lc <= 0) return null;
                    host = hostport.substring(0, lc);
                    port = Integer.parseInt(hostport.substring(lc + 1));
                }
                if (host.isEmpty() || port <= 0) return null;
                Server s = new Server();
                s.uri = uri; s.protocol = "Shadowsocks"; s.host = host; s.port = port;
                s.remark = remark.isEmpty() ? "Shadowsocks" : remark; s.flag = flagFromRemark(remark);
                s.key = "ss|" + host + "|" + port + "|" + method + "|" + pass;
                return s;
            }
        } catch (Exception ignored) {}
        return null;
    }

    static JSONObject buildOutbound(Server s) throws Exception {
        URI u = new URI(s.uri);
        Map<String, String> m = queryMap(u);
        JSONObject out = new JSONObject();
        out.put("tag", "proxy");
        JSONObject settings = new JSONObject();
        JSONObject stream = new JSONObject();
        String type = qs(m, "type", "net");
        String net = type.equals("ws") ? "ws" : "tcp";
        String sec = qs(m, "security");
        boolean trojan = s.protocol.equals("Trojan");
        boolean tls = trojan || sec.equals("tls") || sec.equals("reality");
        String security = sec.equals("reality") ? "reality" : (tls ? "tls" : "none");
        if (s.protocol.equals("VLESS")) {
            out.put("protocol", "vless");
            settings.put("address", s.host); settings.put("port", s.port);
            settings.put("id", decode(u.getRawUserInfo())); settings.put("encryption", "none");
            String flow = qs(m, "flow");
            if (!flow.isEmpty()) settings.put("flow", flow);
        } else if (trojan) {
            out.put("protocol", "trojan");
            settings.put("address", s.host); settings.put("port", s.port);
            settings.put("password", decode(u.getRawUserInfo()));
            tls = true; security = "tls";
        } else if (s.protocol.equals("Shadowsocks")) {
            out.put("protocol", "shadowsocks");
            settings.put("address", s.host); settings.put("port", s.port);
            String[] parts = s.key.split("\\|", -1);
            String method = parts.length > 3 ? parts[3] : "aes-256-gcm";
            String pass = parts.length > 4 ? parts[4] : "";
            if (method.equals("chacha20-ietf-poly1305")) method = "chacha20-poly1305";
            settings.put("method", method); settings.put("password", pass);
            out.put("settings", settings);
            stream.put("network", "tcp");
            out.put("streamSettings", stream);
            return out;
        } else {
            return null;
        }
        stream.put("network", net);
        if (tls) {
            stream.put("security", security);
            String sni = qs(m, "sni", "peer");
            if (security.equals("reality")) {
                if (qs(m, "pbk", "publickey").isEmpty()) return null;
                JSONObject r = new JSONObject();
                r.put("serverName", sni); r.put("publicKey", qs(m, "pbk", "publickey"));
                r.put("shortId", qs(m, "sid", "shortid")); r.put("fingerprint", "chrome"); r.put("spiderX", "/");
                stream.put("realitySettings", r);
            } else {
                JSONObject t = new JSONObject();
                if (!sni.isEmpty()) t.put("serverName", sni);
                if (qs(m, "allowinsecure", "insecure").matches("1|true")) t.put("allowInsecure", true);
                if (t.length() > 0) stream.put("tlsSettings", t);
            }
        }
        if (net.equals("ws")) {
            JSONObject ws = new JSONObject();
            String path = qs(m, "path");
            ws.put("path", path.isEmpty() ? "/" : path);
            String host = qs(m, "host");
            if (!host.isEmpty()) ws.put("headers", new JSONObject().put("Host", host));
            stream.put("wsSettings", ws);
        }
        out.put("settings", settings);
        out.put("streamSettings", stream);
        return out;
    }

    String makeConfig(Server s) throws Exception {
        JSONObject root = new JSONObject();
        root.put("log", new JSONObject().put("loglevel", "warning"));
        JSONArray in = new JSONArray();
        in.put(new JSONObject().put("tag", "http").put("listen", "127.0.0.1").put("port", HTTP_PORT).put("protocol", "http").put("settings", new JSONObject()));
        in.put(new JSONObject().put("tag", "socks").put("listen", "127.0.0.1").put("port", SOCKS_PORT).put("protocol", "socks").put("settings", new JSONObject().put("auth", "noauth").put("udp", true)));
        root.put("inbounds", in);
        JSONObject out = buildOutbound(s);
        if (out == null) return null;
        root.put("outbounds", new JSONArray().put(out));
        root.put("routing", new JSONObject().put("rules", new JSONArray().put(new JSONObject()
                .put("type", "field").put("inboundTag", new JSONArray().put("http").put("socks")).put("outboundTag", "proxy"))));
        return root.toString();
    }

    File coreFile() {
        return new File(app.getApplicationInfo().nativeLibraryDir, "libxray.so");
    }

    /** Blocking: start Xray for this server and wait until the local HTTP inbound accepts connections. */
    boolean startCore(Server s) {
        stopCore();
        try {
            String cfg = makeConfig(s);
            if (cfg == null) return false;
            File dir = new File(app.getFilesDir(), "vpn");
            if (!dir.exists()) dir.mkdirs();
            File cf = new File(dir, "active.json");
            try (FileOutputStream fo = new FileOutputStream(cf)) { fo.write(cfg.getBytes(StandardCharsets.UTF_8)); }
            File core = coreFile();
            if (!core.exists()) { coreLog.setLength(0); coreLog.append("Xray core missing for this ABI"); return false; }
            core.setExecutable(true);
            ProcessBuilder pb = new ProcessBuilder(core.getAbsolutePath(), "run", "-c", cf.getAbsolutePath());
            pb.directory(app.getFilesDir());
            pb.redirectErrorStream(true);
            proc = pb.start();
            coreLog.setLength(0);
            Thread drain = new Thread(() -> {
                try (BufferedReader r = new BufferedReader(new InputStreamReader(proc.getInputStream(), StandardCharsets.UTF_8))) {
                    String line;
                    while ((line = r.readLine()) != null) {
                        if (coreLog.length() < 8000) coreLog.append(line).append('\n');
                    }
                } catch (Exception ignored) {}
            }, "xray-log");
            drain.setDaemon(true);
            drain.start();
            long deadline = System.currentTimeMillis() + 4500;
            while (System.currentTimeMillis() < deadline) {
                if (!proc.isAlive()) return false;
                try (Socket sock = new Socket()) {
                    sock.connect(new InetSocketAddress("127.0.0.1", HTTP_PORT), 120);
                    return true;
                } catch (Exception e) {
                    Thread.sleep(80);
                }
            }
            return false;
        } catch (Exception e) {
            coreLog.setLength(0); coreLog.append(e.toString());
            return false;
        }
    }

    void stopCore() {
        if (proc != null) {
            try { proc.destroy(); proc.waitFor(700, TimeUnit.MILLISECONDS); if (proc.isAlive()) proc.destroyForcibly(); } catch (Exception ignored) {}
            proc = null;
        }
        connected = false;
    }

    String coreLog() { return coreLog.toString(); }

    /** Apply/remove WebView's per-app proxy. Must be called on the UI thread. */
    void applyProxy(Activity a, boolean enable, Runnable done) {
        ProxyController pc = ProxyController.getInstance();
        if (enable) {
            a.runOnUiThread(() -> {
                try {
                    ProxyConfig cfg = new ProxyConfig.Builder()
                            .addProxyRule("http://127.0.0.1:" + HTTP_PORT)
                            .build();
                    boolean supported = androidx.webkit.WebViewFeature.isFeatureSupported(androidx.webkit.WebViewFeature.PROXY_OVERRIDE);
                    android.util.Log.i("RustaProxy", "proxy override supported=" + supported);
                    if (!supported) { if (done != null) done.run(); return; }
                    pc.setProxyOverride(cfg, Runnable::run, () -> {
                        android.util.Log.i("RustaProxy", "proxy override applied");
                        if (done != null) done.run();
                    });
                } catch (Throwable t) { android.util.Log.e("RustaProxy", "proxy override failed", t); if (done != null) done.run(); }
            });
        } else if (a != null) {
            a.runOnUiThread(() -> {
                try { pc.clearProxyOverride(Runnable::run, done == null ? () -> {} : done); }
                catch (Throwable t) { if (done != null) done.run(); }
            });
        }
    }

    boolean httpReachableViaProxy() {
        HttpURLConnection c = null;
        try {
            Proxy p = new Proxy(Proxy.Type.HTTP, new InetSocketAddress("127.0.0.1", HTTP_PORT));
            URL url = new URL("https://github.com/");
            c = (HttpURLConnection) url.openConnection(p);
            c.setConnectTimeout(3500); c.setReadTimeout(3500); c.setInstanceFollowRedirects(false);
            int code = c.getResponseCode();
            return code >= 200 && code < 400;
        } catch (Exception e) {
            return false;
        } finally { if (c != null) c.disconnect(); }
    }

    private HttpURLConnection open(String urlStr, boolean viaProxy, int timeoutMs) throws Exception {
        URL url = new URL(urlStr);
        Proxy proxy = viaProxy ? new Proxy(Proxy.Type.HTTP, new InetSocketAddress("127.0.0.1", HTTP_PORT)) : Proxy.NO_PROXY;
        HttpURLConnection c = (HttpURLConnection) url.openConnection(proxy);
        c.setConnectTimeout(timeoutMs); c.setReadTimeout(timeoutMs);
        c.setRequestProperty("User-Agent", "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/131 Mobile Safari/537.36");
        c.setRequestProperty("Accept-Language", "en-US,en;q=0.9");
        c.setInstanceFollowRedirects(true);
        return c;
    }

    private String readBody(InputStream in, int max) throws Exception {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        byte[] b = new byte[16384];
        int n;
        while ((n = in.read(b)) > 0) {
            out.write(b, 0, n);
            if (out.size() > max) break;
        }
        return new String(out.toByteArray(), StandardCharsets.UTF_8);
    }

    private static final Pattern URI_RE = Pattern.compile("(?:vless|vmess|trojan|ss|hysteria2|hy2|tuic)://[^\\s<>\"']+");

    static List<String> extractUris(String html) {
        List<String> out = new ArrayList<>();
        String text = html.replace("&amp;", "&").replace("&#33;", "!").replace("&#61;", "=").replace("<br>", "\n").replace("<br/>", "\n");
        Matcher m = URI_RE.matcher(text);
        while (m.find()) {
            String u = m.group();
            int cut = u.indexOf(')'); // trim common trailing punctuation
            while (u.length() > 12 && (u.endsWith(")") || u.endsWith("(") || u.endsWith(",") || u.endsWith(";") || u.endsWith("]") || u.endsWith("["))) {
                u = u.substring(0, u.length() - 1);
            }
            if (u.contains("&lt;") || u.contains("&gt;")) {
                int a = u.indexOf('&'); if (a > 0) u = u.substring(0, a);
            }
            if (u.length() > 12 && u.length() < 12000) out.add(u);
        }
        return out;
    }

    void fetch(boolean viaProxy, Listener listener) {
        if (fetching) return;
        fetching = true;
        List<String> chans = new ArrayList<>(channels);
        Thread t = new Thread(() -> {
            try {
                if (chans.isEmpty()) {
                    main.post(() -> { fetching = false; listener.onError("No public channels configured. Add channels in Telegram channels."); });
                    return;
                }
                post(listener, "Fetching " + chans.size() + " public Telegram channels…");
                ConcurrentLinkedQueue<String> allUris = new ConcurrentLinkedQueue<>();
                AtomicInteger done = new AtomicInteger(0);
                AtomicInteger failed = new AtomicInteger(0);
                ExecutorService pool = Executors.newFixedThreadPool(Math.min(12, chans.size()));
                CountDownLatch latch = new CountDownLatch(chans.size());
                for (String ch : chans) {
                    pool.execute(() -> {
                        HttpURLConnection c = null;
                        try {
                            c = open("https://t.me/s/" + ch, viaProxy, 9000);
                            int code = c.getResponseCode();
                            if (code == 200) {
                                String html = readBody(c.getInputStream(), 8 * 1024 * 1024);
                                List<String> found = extractUris(html);
                                if (found.isEmpty()) failed.incrementAndGet();
                                allUris.addAll(found);
                            } else failed.incrementAndGet();
                        } catch (Exception e) {
                            failed.incrementAndGet();
                        } finally {
                            if (c != null) c.disconnect();
                            int n = done.incrementAndGet();
                            if (n % 5 == 0 || n == chans.size()) post(listener, "Channels " + n + "/" + chans.size() + " · configs " + allUris.size());
                            latch.countDown();
                        }
                    });
                }
                latch.await(90, TimeUnit.SECONDS);
                pool.shutdownNow();
                if (allUris.isEmpty()) {
                    main.post(() -> { fetching = false; listener.onError(viaProxy
                            ? "Configs were not found in the public channels. Try more channels or another network."
                            : "Telegram is unreachable directly. Connect a free VPN / saved server first, then try again."); });
                    return;
                }
                HashSet<String> seen = new HashSet<>();
                final List<Server> parsed = new ArrayList<>();
                for (String u : allUris) {
                    if (!seen.add(u)) continue;
                    Server s = parseUri(u);
                    if (s == null) continue;
                    boolean dup = false;
                    for (Server x : parsed) if (x.key.equals(s.key)) { dup = true; break; }
                    if (!dup) {
                        for (Server old : servers) if (old.key.equals(s.key)) {
                            s.success = old.success; s.fail = old.fail; s.score = old.score;
                        }
                        parsed.add(s);
                    }
                }
                if (parsed.isEmpty()) {
                    main.post(() -> { fetching = false; listener.onError("Configs were found but none use a supported protocol (VLESS/Trojan/Shadowsocks with TCP or WebSocket)."); });
                    return;
                }
                post(listener, "TCP-testing " + parsed.size() + " configs in parallel…");
                final int[] donePing = {0};
                final ConcurrentLinkedQueue<Server> live = new ConcurrentLinkedQueue<>();
                ExecutorService pp = Executors.newFixedThreadPool(Math.min(48, parsed.size()));
                CountDownLatch pl = new CountDownLatch(parsed.size());
                for (Server s : parsed) {
                    pp.execute(() -> {
                        try {
                            long start = System.nanoTime();
                            java.net.InetAddress addr = java.net.InetAddress.getByName(s.host);
                            s.ip = addr.getHostAddress();
                            try (Socket sock = new Socket()) {
                                sock.connect(new InetSocketAddress(addr, s.port), 900);
                                s.tcpMs = (int) Math.max(1, (System.nanoTime() - start) / 1_000_000L);
                                s.score = score(s.tcpMs, s.success, s.fail);
                                live.add(s);
                            }
                        } catch (Exception ignored) {
                        } finally {
                            int n = ++donePing[0];
                            if (n % 10 == 0 || n == parsed.size()) post(listener, "TCP ping " + n + "/" + parsed.size() + " · live " + live.size());
                            pl.countDown();
                        }
                    });
                }
                pl.await(90, TimeUnit.SECONDS);
                pp.shutdownNow();
                if (live.isEmpty()) {
                    main.post(() -> { fetching = false; listener.onError("Configs were found but none passed the live TCP test. Check your internet/VPN and try again."); });
                    return;
                }
                List<Server> out = new ArrayList<>(live);
                Collections.sort(out, (a, b) -> b.score != a.score ? Integer.compare(b.score, a.score) : Integer.compare(a.tcpMs, b.tcpMs));
                servers.clear();
                servers.addAll(out);
                if (!privateMode) saveServers();
                final String stats = parsed.size() + " parsed, " + out.size() + " TCP-live";
                fetching = false;
                main.post(() -> listener.onServers(new ArrayList<>(out), stats));
            } catch (Exception e) {
                fetching = false;
                main.post(() -> listener.onError("Fetch failed: " + e.getMessage()));
            }
        }, "rusta-vpn-fetch");
        t.start();
    }

    private void post(Listener l, String s) { main.post(() -> l.onProgress(s)); }

    static int score(int ping, int success, int fail) {
        int base = 100 - Math.min(60, Math.min(1200, ping) / 16);
        return Math.max(0, Math.min(150, base + Math.min(20, success) * 3 - Math.min(10, fail) * 10));
    }

    static String proxyHostForFetch() {
        return "127.0.0.1:" + HTTP_PORT;
    }
}
