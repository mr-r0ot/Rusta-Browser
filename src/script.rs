/// Page-side helper: page context menu capture + password manager capture/autofill prompt UI.
/// Installed into every normal web page and authenticated with the tab's per-generation nonce.
pub fn helper_script(nonce: &str, passwords_enabled: bool) -> String {
    let cfg = serde_json::json!({
        "nonce": nonce,
        "pw": passwords_enabled,
    });
    HELPER.replace("__RUSTA_CFG__", &cfg.to_string())
}

const HELPER: &str = r#"(function(){
  var cfg = __RUSTA_CFG__;
  try {
    if (window.__rustaHelper && window.__rustaHelper.nonce === cfg.nonce) {
      window.__rustaHelper.pw = cfg.pw;
      return;
    }
    var H = { nonce: cfg.nonce, pw: cfg.pw, hls: '' };
    window.__rustaHelper = H;
    function post(obj) {
      try {
        obj.rusta = cfg.nonce;
        window.chrome.webview.postMessage(JSON.stringify(obj));
      } catch (_) {}
    }

    // Remember HLS/DASH manifests to offer stream downloads for blob/MSE players.
    try {
      var origFetch = window.fetch;
      if (origFetch && !origFetch.__rusta) {
        var wrapped = function(input, init) {
          try {
            var u = typeof input === 'string' ? input : (input && input.url) || '';
            if (/\.(m3u8|mpd)(\?|$)/i.test(u)) H.hls = u;
          } catch (_) {}
          return origFetch.apply(this, arguments);
        };
        wrapped.__rusta = true;
        window.fetch = wrapped;
      }
      var origOpen = XMLHttpRequest.prototype.open;
      if (origOpen && !origOpen.__rusta) {
        XMLHttpRequest.prototype.open = function(method, url) {
          try { if (/\.(m3u8|mpd)(\?|$)/i.test(String(url))) H.hls = String(url); } catch (_) {}
          return origOpen.apply(this, arguments);
        };
        XMLHttpRequest.prototype.open.__rusta = true;
      }
      setInterval(function(){
        try {
          var es = performance.getEntriesByType('resource');
          for (var i = es.length - 1; i >= 0 && i >= es.length - 20; i--) {
            if (/\.(m3u8|mpd)(\?|$)/i.test(es[i].name)) { H.hls = es[i].name; break; }
          }
        } catch (_) {}
      }, 2000);
    } catch (_) {}

    function abs(u) { try { return new URL(u, location.href).href; } catch (_) { return u || ''; } }
    function bgUrl(el) {
      try {
        var b = getComputedStyle(el).backgroundImage || '';
        var m = b.match(/url\(["']?(.*?)["']?\)/);
        return m && m[1] ? abs(m[1]) : '';
      } catch (_) { return ''; }
    }
    var MEDIA_EXT = /\.(?:png|jpe?g|gif|webp|svg|bmp|ico|avif|mp4|webm|ogg|ogv|mp3|wav|flac|m4a|m4v|mov|mkv|m3u8|mpd)(?:$|\?)/i;
    document.addEventListener('contextmenu', function(e) {
      try {
        var t = e.target;
        var editable = t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/i.test(t.tagName) || (t.closest && t.closest('input,textarea,[contenteditable="true"]')));
        var sel = '';
        try { sel = String(window.getSelection() || ''); } catch (_) {}
        if (editable || (sel && sel.trim().length > 0)) return; // keep the native menu for text editing
        var ctx = { x: e.clientX, y: e.clientY, pageUrl: location.href, pageTitle: document.title || '' };
        var link = t && t.closest ? t.closest('a[href]') : null;
        if (link) ctx.link = abs(link.getAttribute('href'));
        var media = t && t.closest ? t.closest('video,audio,img') : null;
        if (!media && t && t.closest) {
          var el = t;
          for (var i = 0; i < 4 && el; i++, el = el.parentElement) {
            var b = bgUrl(el);
            if (b && MEDIA_EXT.test(b)) { ctx.media = { kind: 'image', url: b, background: true }; break; }
          }
        }
        if (media) {
          if (media.tagName === 'IMG') {
            ctx.media = { kind: 'image', url: abs(media.currentSrc || media.src || ''), width: media.naturalWidth || 0, height: media.naturalHeight || 0 };
          } else {
            var src = media.currentSrc || media.src || '';
            var source = media.querySelector ? media.querySelector('source[src]') : null;
            if (!src && source) src = source.src;
            ctx.media = { kind: media.tagName.toLowerCase(), url: abs(src || ''), blob: String(src || '').startsWith('blob:'), poster: media.poster ? abs(media.poster) : '', hls: H.hls || '' };
          }
        }
        if ((!ctx.media || !ctx.media.url) && t && t.tagName === 'SOURCE' && t.src) {
          ctx.media = { kind: 'video', url: abs(t.src) };
        }
        e.preventDefault();
        post({ ctx: ctx });
      } catch (_) {}
    }, true);

    // ---------------- Password manager ----------------
    function shadow(hostId) {
      var host = document.getElementById(hostId);
      if (host) host.remove();
      var h = document.createElement('div');
      h.id = hostId;
      h.style.cssText = 'position:fixed;z-index:2147483647;left:0;right:0;top:14px;display:flex;justify-content:center;pointer-events:none;font-family:Segoe UI,system-ui,sans-serif;';
      document.documentElement.appendChild(h);
      var sh = h.attachShadow({ mode: 'open' });
      return { host: h, sh: sh };
    }
    function styleBar(sh) {
      var st = document.createElement('style');
      st.textContent = '.card{pointer-events:auto;background:#fffaf5;color:#2b2320;border:1px solid #eadbd0;border-radius:14px;box-shadow:0 10px 34px rgba(60,25,10,.22);padding:10px 12px;display:flex;gap:10px;align-items:center;font-size:13px;max-width:min(560px,92vw)}.mark{width:26px;height:26px;border-radius:8px;background:linear-gradient(135deg,#f6a37c,#b84a2b);color:#fff7ee;font-weight:800;display:flex;align-items:center;justify-content:center;flex:none}.txt{display:flex;flex-direction:column;gap:2px;min-width:0}.t{font-weight:650;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}.s{font-size:11.5px;opacity:.62;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}button{font:inherit;border:0;border-radius:9px;padding:6px 11px;cursor:pointer;font-weight:600}button.p{background:#c2542f;color:white}button.g{background:transparent;color:#6b5b52}button.x{background:transparent;color:#6b5b52;padding:6px 8px}';
      sh.appendChild(st);
    }
    window.__rustaPwPrompt = function(kind, data) {
      if (!H.pw) return;
      try {
        if (kind === 'fill') {
          if (!data || !data.entries || !data.entries.length) return;
          var pwd = document.querySelector('input[type="password"]:not([disabled])');
          if (!pwd || pwd.offsetParent === null) return;
          var box = shadow('__rusta_pw_offer');
          styleBar(box.sh);
          var card = document.createElement('div'); card.className = 'card';
          var mark = document.createElement('div'); mark.className = 'mark'; mark.textContent = 'R';
          var txt = document.createElement('div'); txt.className = 'txt';
          var t = document.createElement('div'); t.className = 't'; t.textContent = data.title || 'Saved login';
          var s = document.createElement('div'); s.className = 's'; s.textContent = 'Rusta saved ' + data.entries.length + ' login' + (data.entries.length > 1 ? 's' : '') + ' for this site';
          txt.appendChild(t); txt.appendChild(s);
          card.appendChild(mark); card.appendChild(txt);
          data.entries.slice(0, 3).forEach(function(ent) {
            var b = document.createElement('button'); b.className = 'p';
            b.textContent = ent.username ? ent.username : 'Fill';
            b.addEventListener('click', function() { box.host.remove(); post({ pw: { action: 'fill', origin: location.origin, username: ent.username || '' } }); });
            card.appendChild(b);
          });
          var x = document.createElement('button'); x.className = 'x'; x.textContent = '✕';
          x.addEventListener('click', function(){ box.host.remove(); });
          card.appendChild(x);
          box.sh.appendChild(card);
        } else if (kind === 'save') {
          var b2 = shadow('__rusta_pw_save');
          styleBar(b2.sh);
          var c = document.createElement('div'); c.className = 'card';
          var m = document.createElement('div'); m.className = 'mark'; m.textContent = 'R';
          var tx = document.createElement('div'); tx.className = 'txt';
          var tt = document.createElement('div'); tt.className = 't'; tt.textContent = 'Save password for ' + (data.site || 'this site') + '?';
          var ss = document.createElement('div'); ss.className = 's'; ss.textContent = data.username ? ('Username: ' + data.username) : 'Stored encrypted on this PC';
          tx.appendChild(tt); tx.appendChild(ss);
          var save = document.createElement('button'); save.className = 'p'; save.textContent = 'Save';
          save.addEventListener('click', function(){ b2.host.remove(); post({ pw: { action: 'save_confirm', id: data.id } }); });
          var no = document.createElement('button'); no.className = 'g'; no.textContent = 'Not now';
          no.addEventListener('click', function(){ b2.host.remove(); post({ pw: { action: 'save_dismiss', id: data.id } }); });
          var x2 = document.createElement('button'); x2.className = 'x'; x2.textContent = '✕';
          x2.addEventListener('click', function(){ b2.host.remove(); });
          c.appendChild(m); c.appendChild(tx); c.appendChild(save); c.appendChild(no); c.appendChild(x2);
          b2.sh.appendChild(c);
        }
      } catch (_) {}
    };

    function captureLogin() {
      if (!H.pw) return;
      try {
        var pwds = Array.prototype.slice.call(document.querySelectorAll('input[type="password"]')).filter(function(p){
          return p.value && !p.disabled && !p.readOnly && p.offsetParent !== null;
        });
        if (pwds.length !== 1) return; // login forms have one password; signup/change have several
        var pw = pwds[0];
        var ac = (pw.getAttribute('autocomplete') || '').toLowerCase();
        if (ac === 'new-password' || ac === 'one-time-code') return;
        var form = pw.form || pw.closest('form') || document;
        if (form.querySelectorAll('input[type="password"]').length > 1) return;
        if (form.querySelector('input[autocomplete="one-time-code"]')) return;
        var userSel = 'input[type="email"], input[type="text"], input[type="tel"], input[autocomplete="username"], input[name*="user" i], input[id*="user" i], input[name*="email" i], input[id*="email" i], input[name*="login" i], input[id*="login" i]';
        var u = form.querySelector(userSel);
        post({ pw: { action: 'capture', origin: location.origin, username: u ? String(u.value || '').slice(0, 200) : '', password: String(pw.value || '').slice(0, 1000), pageHost: location.hostname } });
      } catch (_) {}
    }
    document.addEventListener('submit', function(e) { if (H.pw) setTimeout(captureLogin, 30); }, true);
    document.addEventListener('click', function(e) {
      if (!H.pw) return;
      var b = e.target && e.target.closest ? e.target.closest('button,input[type="submit"],input[type="image"]') : null;
      if (b) setTimeout(captureLogin, 120);
    }, true);
    document.addEventListener('keydown', function(e) {
      if (H.pw && e.key === 'Enter') setTimeout(captureLogin, 120);
    }, true);

    window.__rustaPwFill = function(username, password) {
      try {
        var pwds = Array.prototype.slice.call(document.querySelectorAll('input[type="password"]')).filter(function(p){ return !p.disabled && p.offsetParent !== null; });
        if (!pwds.length) return;
        var pw = pwds[0];
        var form = pw.form || pw.closest('form') || document;
        var u = form.querySelector('input[type="email"], input[type="text"], input[type="tel"], input[autocomplete="username"], input[name*="user" i], input[id*="user" i], input[name*="email" i], input[id*="email" i], input[name*="login" i], input[id*="login" i]');
        function setVal(el, v) {
          if (!el) return;
          try {
            var setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
            setter.call(el, v);
          } catch (_) { el.value = v; }
          el.dispatchEvent(new Event('input', { bubbles: true }));
          el.dispatchEvent(new Event('change', { bubbles: true }));
        }
        if (u) setVal(u, username || '');
        setVal(pw, password || '');
        pw.focus();
      } catch (_) {}
    };
  } catch (_) {}
})();"#;
