package com.rusta.browser;

import android.content.Context;
import android.content.res.AssetManager;
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.Collections;
import java.util.HashSet;
import java.util.Set;

class Adblock {
    private volatile Set<String> hosts = new HashSet<>();
    private volatile boolean ready = false;
    private final Set<String> base = new HashSet<>();

    Adblock(Context c) {
        Collections.addAll(base,
                "doubleclick.net", "googlesyndication.com", "googleadservices.com",
                "googletagservices.com", "google-analytics.com", "googletagmanager.com",
                "adservice.google.com", "yektanet.com", "tapsell.ir", "adivery.com",
                "sibche.com", "mediaad.org", "anetwork.ir", "adro.co", "popads.net",
                "adnxs.com", "taboola.com", "outbrain.com", "criteo.com", "criteo.net",
                "quantserve.com", "scorecardresearch.com", "adroll.com", "amazon-adsystem.com",
                "hotjar.com", "clarity.ms", "onesignal.com", "pushwoosh.com", "irancdn.net");
        hosts.addAll(base);
        Thread t = new Thread(() -> {
            Set<String> loaded = new HashSet<>(base);
            try {
                AssetManager am = c.getAssets();
                try (BufferedReader r = new BufferedReader(new InputStreamReader(am.open("adblock_hosts.txt"), StandardCharsets.UTF_8))) {
                    String line;
                    while ((line = r.readLine()) != null) {
                        line = line.trim();
                        if (!line.isEmpty() && line.length() < 120) loaded.add(line);
                    }
                }
            } catch (Exception ignored) {}
            hosts = loaded;
            ready = true;
        }, "rusta-adblock-load");
        t.setDaemon(true);
        t.start();
    }

    boolean ready() { return ready; }

    boolean shouldBlock(String url) {
        if (url == null) return false;
        String host = Ui.hostOf(url).toLowerCase();
        if (host.isEmpty()) return false;
        String h = host;
        while (true) {
            if (hosts.contains(h)) return true;
            int dot = h.indexOf('.');
            if (dot < 0 || dot == h.length() - 1) break;
            h = h.substring(dot + 1);
            if (h.indexOf('.') < 0) break;
        }
        String low = url.toLowerCase();
        return low.contains("/adsbygoogle") || low.contains("/pagead/") || low.contains("adserver");
    }

    static final String COSMETIC_JS = "(function(){try{"
            + "var id='__rusta_ab_style';"
            + "var css='.abdd,.adsbygoogle,.ad-banner,.ad-box,.ad-container,.ad-slot,.advertisement,.advert,[id^=\"google_ads_\"],[id^=\"div-gpt-ad\"],ins.adsbygoogle,iframe[src*=\"doubleclick.net\"],iframe[src*=\"googlesyndication.com\"]{display:none!important}';"
            + "var s=document.getElementById(id);if(!s){s=document.createElement('style');s.id=id;(document.head||document.documentElement).appendChild(s)}s.textContent=css;"
            + "}catch(e){}})();";

    static final String CLEAN_JS = "(function(){try{var s=document.getElementById('__rusta_ab_style');if(s)s.remove();}catch(e){}})();";
}
