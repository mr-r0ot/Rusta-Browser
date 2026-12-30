package com.rusta.browser;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;
import org.json.JSONArray;
import org.json.JSONObject;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.util.ArrayList;
import java.util.List;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

class PasswordVault {
    static class Summary {
        String origin, username;
    }
    private static final String ALIAS = "rusta_passwords_key_v1";
    private final SharedPreferences prefs;

    PasswordVault(Context c) {
        prefs = c.getSharedPreferences("rusta_vault", Context.MODE_PRIVATE);
    }

    private SecretKey key() throws Exception {
        KeyStore ks = KeyStore.getInstance("AndroidKeyStore");
        ks.load(null);
        if (ks.containsAlias(ALIAS)) {
            return (SecretKey) ks.getKey(ALIAS, null);
        }
        KeyGenerator kg = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        KeyGenParameterSpec spec = new KeyGenParameterSpec.Builder(ALIAS,
                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build();
        kg.init(spec);
        return kg.generateKey();
    }

    private String encrypt(String plain) throws Exception {
        Cipher c = Cipher.getInstance("AES/GCM/NoPadding");
        c.init(Cipher.ENCRYPT_MODE, key());
        byte[] iv = c.getIV();
        byte[] ct = c.doFinal(plain.getBytes(StandardCharsets.UTF_8));
        return Base64.encodeToString(iv, Base64.NO_WRAP) + ":" + Base64.encodeToString(ct, Base64.NO_WRAP);
    }

    private String decrypt(String blob) throws Exception {
        String[] p = blob.split(":", 2);
        byte[] iv = Base64.decode(p[0], Base64.NO_WRAP);
        byte[] ct = Base64.decode(p[1], Base64.NO_WRAP);
        Cipher c = Cipher.getInstance("AES/GCM/NoPadding");
        c.init(Cipher.DECRYPT_MODE, key(), new GCMParameterSpec(128, iv));
        return new String(c.doFinal(ct), StandardCharsets.UTF_8);
    }

    private List<JSONObject> read() {
        List<JSONObject> list = new ArrayList<>();
        try {
            JSONArray a = new JSONArray(prefs.getString("entries", "[]"));
            for (int i = 0; i < a.length(); i++) list.add(a.getJSONObject(i));
        } catch (Exception ignored) {}
        return list;
    }

    private void write(List<JSONObject> list) {
        try {
            JSONArray a = new JSONArray();
            for (JSONObject o : list) a.put(o);
            prefs.edit().putString("entries", a.toString()).apply();
        } catch (Exception ignored) {}
    }

    static String normalizeOrigin(String origin) {
        return Ui.originOf(origin);
    }

    synchronized boolean save(String origin, String username, String password) {
        String o = normalizeOrigin(origin);
        if (o.isEmpty() || password == null || password.isEmpty()) return false;
        username = username == null ? "" : username.trim();
        try {
            List<JSONObject> list = read();
            boolean updated = false;
            for (JSONObject e : list) {
                if (o.equals(e.optString("origin")) && username.equals(e.optString("username"))) {
                    e.put("blob", encrypt(password));
                    updated = true;
                    break;
                }
            }
            if (!updated) {
                JSONObject e = new JSONObject();
                e.put("origin", o);
                e.put("username", username);
                e.put("blob", encrypt(password));
                list.add(e);
            }
            write(list);
            return true;
        } catch (Exception e) {
            return false;
        }
    }

    synchronized List<Summary> summaries(String origin) {
        List<Summary> out = new ArrayList<>();
        String o = normalizeOrigin(origin);
        if (o.isEmpty()) return out;
        for (JSONObject e : read()) {
            if (o.equals(e.optString("origin"))) {
                Summary s = new Summary();
                s.origin = o;
                s.username = e.optString("username");
                out.add(s);
            }
        }
        return out;
    }

    synchronized String[] find(String origin, String username) {
        String o = normalizeOrigin(origin);
        if (o.isEmpty()) return null;
        for (JSONObject e : read()) {
            if (o.equals(e.optString("origin"))) {
                String u = e.optString("username");
                if (username != null && !username.isEmpty() && !username.equals(u)) continue;
                try {
                    String pw = decrypt(e.optString("blob"));
                    return new String[]{u, pw};
                } catch (Exception ex) {
                    return null;
                }
            }
        }
        return null;
    }

    synchronized void deleteAll() {
        prefs.edit().remove("entries").apply();
    }
}
