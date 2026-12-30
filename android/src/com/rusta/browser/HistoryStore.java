package com.rusta.browser;

import android.content.Context;
import android.content.SharedPreferences;
import org.json.JSONArray;
import org.json.JSONObject;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;

class HistoryStore {
    static class Entry {
        String url, title;
        int visits;
        long lastUsed;
        String host() { return Ui.hostOf(url).toLowerCase(); }
    }

    private final SharedPreferences prefs;
    private final List<Entry> entries = new ArrayList<>();

    HistoryStore(Context c) {
        prefs = c.getSharedPreferences("rusta_history", Context.MODE_PRIVATE);
        load();
    }

    private void load() {
        entries.clear();
        try {
            JSONArray a = new JSONArray(prefs.getString("entries", "[]"));
            for (int i = 0; i < a.length(); i++) {
                JSONObject o = a.getJSONObject(i);
                Entry e = new Entry();
                e.url = o.optString("url");
                e.title = o.optString("title");
                e.visits = o.optInt("visits", 1);
                e.lastUsed = o.optLong("last", 0);
                if (Ui.isHttp(e.url)) entries.add(e);
            }
        } catch (Exception ignored) {}
    }

    private void save() {
        try {
            JSONArray a = new JSONArray();
            for (Entry e : entries) {
                JSONObject o = new JSONObject();
                o.put("url", e.url);
                o.put("title", e.title);
                o.put("visits", e.visits);
                o.put("last", e.lastUsed);
                a.put(o);
            }
            prefs.edit().putString("entries", a.toString()).apply();
        } catch (Exception ignored) {}
    }

    synchronized void record(String url, String title, boolean enabled) {
        if (!enabled || !Ui.isHttp(url)) return;
        title = title == null ? "" : title.trim();
        if (title.length() > 200) title = title.substring(0, 200);
        long now = System.currentTimeMillis();
        Entry found = null;
        for (Entry e : entries) {
            if (e.url.equals(url)) { found = e; break; }
        }
        if (found != null) {
            found.visits++;
            found.lastUsed = now;
            if (!title.isEmpty()) found.title = title;
        } else {
            Entry e = new Entry();
            e.url = url; e.title = title; e.visits = 1; e.lastUsed = now;
            entries.add(e);
        }
        Collections.sort(entries, (a, b) -> Long.compare(b.lastUsed, a.lastUsed));
        if (entries.size() > 500) entries.subList(500, entries.size()).clear();
        save();
    }

    synchronized void clear() {
        entries.clear();
        prefs.edit().remove("entries").apply();
    }

    synchronized List<Entry> suggest(String query, int limit, boolean enabled) {
        List<Entry> out = new ArrayList<>();
        if (!enabled) return out;
        String q = query == null ? "" : query.trim().toLowerCase();
        if (q.isEmpty()) return out;
        final List<Entry> scored = new ArrayList<>();
        for (Entry e : entries) {
            String host = e.host();
            String title = e.title == null ? "" : e.title.toLowerCase();
            String url = e.url.toLowerCase();
            long score = 0;
            if (!host.isEmpty() && host.startsWith(q)) score += 1000;
            if (title.startsWith(q)) score += 800;
            if (title.contains(q)) score += 400;
            if (host.contains(q)) score += 300;
            if (url.contains(q)) score += 100;
            if (score == 0) continue;
            score += Math.min(e.visits, 50) * 5;
            long ageHours = Math.max(0, System.currentTimeMillis() - e.lastUsed) / 3600000L;
            score -= Math.min(ageHours, 2000) / 20;
            scored.add(e);
        }
        Collections.sort(scored, (a, b) -> {
            String ha = a.host(), hb = b.host();
            boolean pa = ha.startsWith(q), pb = hb.startsWith(q);
            if (pa != pb) return pa ? -1 : 1;
            boolean ta = a.title != null && a.title.toLowerCase().startsWith(q);
            boolean tb = b.title != null && b.title.toLowerCase().startsWith(q);
            if (ta != tb) return ta ? -1 : 1;
            int c = Integer.compare(b.visits, a.visits);
            return c != 0 ? c : Long.compare(b.lastUsed, a.lastUsed);
        });
        for (int i = 0; i < scored.size() && i < limit; i++) out.add(scored.get(i));
        return out;
    }
}
