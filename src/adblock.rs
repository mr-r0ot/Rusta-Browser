use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::Engine;
use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

const EASY_LIST: &str = include_str!("../assets/filters/easylist.txt");
const EASY_PRIVACY: &str = include_str!("../assets/filters/easyprivacy.txt");
const UBO_FILTERS: &str = include_str!("../assets/filters/ublock-filters.txt");
const UBO_QUICK_FIXES: &str = include_str!("../assets/filters/ublock-quick-fixes.txt");
const PERSIAN_ADS: &str = include_str!("../assets/filters/persianblocker-ads.txt");
const PERSIAN_TRACKERS: &str = include_str!("../assets/filters/persianblocker-trackers.txt");

/// Bump when the bundled list set changes so stale serialized caches are ignored.
const CACHE_TAG: &str = "rusta-adblock-v1-2026-12-29";

/// Tiny synchronous engine used while the full list set compiles on a worker thread.
const FALLBACK_RULES: &str = r#"
||doubleclick.net^
||googlesyndication.com^
||googleadservices.com^
||googletagservices.com^
||googletagmanager.com^$third-party
||google-analytics.com^
||googletagmanager.com^
||adservice.google.com^
||ads.yektanet.com^
||yektanet.com^$third-party
||tapsell.ir^
||adivery.com^
||sibche.com^
||mediaad.org^
||anetwork.ir^
||adro.co^
||popads.net^
||adnxs.com^
||taboola.com^
||outbrain.com^
||criteo.com^
||criteo.net^
||quantserve.com^
||scorecardresearch.com^
||adroll.com^
||amazon-adsystem.com^
||facebook.net^$third-party
||hotjar.com^
||clarity.ms^
||onesignal.com^$third-party
||pushwoosh.com^
##.ad-banner
##.adsbygoogle
##.adsbox
##.advertisement
##.advert
##[id^="google_ads_"]
##[id^="div-gpt-ad"]
##.abdd
"#;

struct State {
    fallback: Engine,
    full: Option<Engine>,
    rx: Option<Receiver<Result<Vec<u8>, String>>>,
    started: bool,
    full_ready: bool,
    last_error: Option<String>,
    last_poll: Instant,
}

thread_local! {
    static AD: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn cache_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("RustaBrowser").join("filters")
}

fn cache_path() -> PathBuf {
    cache_dir().join("engine.bin")
}

fn cache_tag_path() -> PathBuf {
    cache_dir().join("engine.tag")
}

fn build_full_engine() -> Engine {
    let mut set = FilterSet::new(false);
    for list in [EASY_LIST, EASY_PRIVACY, UBO_FILTERS, UBO_QUICK_FIXES, PERSIAN_ADS, PERSIAN_TRACKERS] {
        set.add_filter_list(list.to_string(), ParseOptions::default());
    }
    Engine::new_with_filter_set(set)
}

fn compile_worker(cache: PathBuf, tag: PathBuf) -> Result<Vec<u8>, String> {
    let cached_tag = fs::read_to_string(&tag).unwrap_or_default();
    if cached_tag.trim() == CACHE_TAG {
        if let Ok(bytes) = fs::read(&cache) {
            if !bytes.is_empty() {
                return Ok(bytes);
            }
        }
    }
    let engine = build_full_engine();
    let bytes = engine.serialize();
    let _ = fs::create_dir_all(cache.parent().unwrap_or(std::path::Path::new(".")));
    let tmp = cache.with_extension("bin.tmp");
    if fs::write(&tmp, &bytes).is_ok() {
        let _ = fs::rename(&tmp, &cache);
        let _ = fs::write(&tag, CACHE_TAG);
    }
    Ok(bytes)
}

fn init_state() {
    let fallback = Engine::new_with_filter_set({
        let mut set = FilterSet::new(false);
        set.add_filter_list(FALLBACK_RULES.to_string(), ParseOptions::default());
        set
    });
    let (tx, rx) = mpsc::channel();
    let cache = cache_path();
    let tag = cache_tag_path();
    let spawned = std::thread::Builder::new()
        .name("rusta-adblock".into())
        .spawn(move || {
            let _ = tx.send(compile_worker(cache, tag));
        })
        .is_ok();
    AD.with(|a| {
        *a.borrow_mut() = Some(State {
            fallback,
            full: None,
            rx: if spawned { Some(rx) } else { None },
            started: spawned,
            full_ready: false,
            last_error: None,
            last_poll: Instant::now(),
        });
    });
}

/// Start loading full filter lists (compiling on a background thread; cache makes later launches
/// nearly instant). Safe to call repeatedly.
pub fn init() {
    AD.with(|a| {
        if a.borrow().is_none() {
            init_state();
        }
    });
}

/// Poll the worker; called from the UI timer. Swaps the full engine in atomically.
pub fn poll() {
    let take = AD.with(|a| {
        let mut b = a.borrow_mut();
        let Some(st) = b.as_mut() else { return None };
        if st.full_ready || !st.started {
            return None;
        }
        if st.last_poll.elapsed() < Duration::from_millis(50) {
            return None;
        }
        st.last_poll = Instant::now();
        let Some(rx) = st.rx.as_ref() else { return None };
        match rx.try_recv() {
            Ok(result) => {
                st.rx = None;
                st.started = false;
                Some(result)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                st.rx = None;
                st.started = false;
                Some(Err("adblock compiler stopped unexpectedly".into()))
            }
        }
    });
    if let Some(result) = take {
        AD.with(|a| {
            let mut b = a.borrow_mut();
            let Some(st) = b.as_mut() else { return };
            match result {
                Ok(bytes) => {
                    let mut engine = Engine::new_with_filter_set(FilterSet::new(false));
                    match engine.deserialize(&bytes) {
                        Ok(()) => {
                            st.full = Some(engine);
                            st.full_ready = true;
                            st.last_error = None;
                        }
                        Err(e) => st.last_error = Some(format!("Could not load filter cache: {e}")),
                    }
                }
                Err(e) => st.last_error = Some(e),
            }
        });
    }
}

pub fn ready() -> bool {
    AD.with(|a| a.borrow().as_ref().map(|s| s.full_ready).unwrap_or(false))
}

pub fn last_error() -> Option<String> {
    AD.with(|a| a.borrow().as_ref().and_then(|s| s.last_error.clone()))
}

/// Should a network request be blocked? Uses the full engine once ready, otherwise a compact
/// synchronous fallback so the first page after launch is never unfiltered.
pub fn check(url: &str, source_url: &str, request_type: &str, method: &str) -> bool {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return false;
    }
    init();
    let request = match Request::new(url, source_url, request_type, method) {
        Ok(r) => r,
        Err(_) => return false,
    };
    AD.with(|a| {
        let b = a.borrow();
        let st = b.as_ref().unwrap();
        let engine = st.full.as_ref().unwrap_or(&st.fallback);
        engine.check_network_request(&request).should_block()
    })
}

/// Returns CSS selectors for generic class/id hiding (called from the page bridge).
pub fn generic_css(url: &str, classes: &[String], ids: &[String]) -> String {
    init();
    AD.with(|a| {
        let b = a.borrow();
        let Some(st) = b.as_ref() else { return String::new() };
        let engine = st.full.as_ref().unwrap_or(&st.fallback);
        let res = engine.url_cosmetic_resources(url);
        if res.generichide || (classes.is_empty() && ids.is_empty()) {
            return String::new();
        }
        let sels = engine.hidden_class_id_selectors(
            classes.iter().map(|s| s.as_str()),
            ids.iter().map(|s| s.as_str()),
            &res.exceptions,
        );
        sels.iter()
            .map(|s| format!("{s}{{display:none!important;}}"))
            .collect::<Vec<_>>()
            .join("\n")
    })
}

#[derive(serde::Serialize)]
struct CosmeticConfig {
    hide: Vec<String>,
    procedural: Vec<serde_json::Value>,
    script: String,
    nonce: String,
    url: String,
    bridge: bool,
}

/// Build a self-contained JS payload that installs Rusta's cosmetic/procedural adblock runtime
/// for one URL. The script is idempotent; calling it again updates rules and re-applies them.
pub fn cosmetic_script(url: &str, nonce: &str) -> String {
    init();
    let cfg = AD.with(|a| {
        let b = a.borrow();
        let st = b.as_ref()?;
        let engine = st.full.as_ref().unwrap_or(&st.fallback);
        let res = engine.url_cosmetic_resources(url);
        let procedural: Vec<serde_json::Value> = res
            .procedural_actions
            .iter()
            .filter_map(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
            .collect();
        Some(CosmeticConfig {
            hide: res.hide_selectors.iter().cloned().collect(),
            procedural,
            script: res.injected_script.clone(),
            nonce: nonce.to_string(),
            url: url.to_string(),
            bridge: !res.generichide,
        })
    });
    let Some(cfg) = cfg else { return String::new() };
    let json = serde_json::to_string(&cfg).unwrap_or_else(|_| "{}".into());
    COSMETIC_RUNTIME.replace("__RUSTA_CFG__", &json)
}

/// Script injected on toggle OFF / disable to remove our styles and observation hooks.
pub fn cleanup_script() -> String {
    r#"(() => {
  try {
    document.querySelectorAll('style[data-rusta-ab]').forEach(e => e.remove());
    if (window.__rustaAbObs) { try { window.__rustaAbObs.disconnect(); } catch (_) {} window.__rustaAbObs = null; }
    if (window.__rustaAbTimer) { clearInterval(window.__rustaAbTimer); window.__rustaAbTimer = null; }
    window.__rustaAb = null;
    window.__rustaAbGeneric = "";
    window.__rustaAbReady = false;
  } catch (_) {}
})();"#
        .to_string()
}

const COSMETIC_RUNTIME: &str = r#"(function(){
  var cfg = __RUSTA_CFG__;
  try {
    window.__rustaAb = window.__rustaAb || { hide: '', generic: '', applied: new WeakSet() };
    window.__rustaAbGeneric = window.__rustaAbGeneric || '';
    var state = window.__rustaAb;
    state.cfg = cfg;

    function esc(s) { return String(s).replace(/\\/g, '\\\\').replace(/"/g, '\\"'); }
    function ensureStyle() {
      var el = document.getElementById('__rusta_ab_style');
      if (!el) { el = document.createElement('style'); el.id = '__rusta_ab_style'; el.setAttribute('data-rusta-ab',''); (document.head || document.documentElement).appendChild(el); }
      return el;
    }
    function styleText() {
      var parts = [];
      if (state.hide) parts.push(state.hide);
      if (window.__rustaAbGeneric) parts.push(window.__rustaAbGeneric);
      return parts.join('\n');
    }
    function updateStyle() {
      try { ensureStyle().textContent = styleText(); } catch (_) {}
    }
    window.__rustaAbSetGeneric = function(css) {
      if (!css) return;
      window.__rustaAbGeneric = (window.__rustaAbGeneric || '') + '\n' + css;
      updateStyle();
    };
    window.__rustaAbSetHide = function(css) {
      state.hide = css || '';
      updateStyle();
    };

    function parseUpward(arg) {
      var n = parseInt(String(arg).trim(), 10);
      return isNaN(n) ? 1 : n;
    }
    function descend(el, arg) {
      // upward(selector|number)
      var a = String(arg || '').trim();
      if (/^-?\d+$/.test(a)) {
        var n = Math.abs(parseInt(a, 10));
        var cur = el;
        while (n-- > 0 && cur && cur.parentElement) cur = cur.parentElement;
        return cur;
      }
      try {
        var s = a.replace(/^["']|["']$/g, '');
        var cur2 = el.parentElement;
        while (cur2 && cur2 !== document.documentElement.parentElement) {
          try { if (cur2.matches(s)) return cur2; } catch (_) {}
          cur2 = cur2.parentElement;
        }
      } catch (_) {}
      return null;
    }
    function matchesOp(el, op) {
      if (!op || !op.type) return true;
      var arg = op.arg == null ? '' : String(op.arg);
      switch (op.type) {
        case 'css-selector': try { return el.matches(arg); } catch (_) { return false; }
        case 'has-text': {
          var t = arg.replace(/^["']|["']$/g, '').replace(/^\/(.*)\/[a-z]*$/, '$1');
          try { return new RegExp(t, 'i').test(el.textContent || ''); } catch (_) { return (el.textContent || '').indexOf(t) >= 0; }
        }
        case 'min-text-length': return (el.textContent || '').trim().length >= parseInt(arg, 10);
        case 'matches-path': try { return new RegExp(arg).test(location.pathname + location.search); } catch (_) { return false; }
        case 'matches-attr': {
          try {
            if (arg.indexOf('=') >= 0) { var kv = arg.split('='); return el.hasAttribute(kv[0]) && el.getAttribute(kv[0]).indexOf(kv.slice(1).join('=')) >= 0; }
            return el.hasAttribute(arg);
          } catch (_) { return false; }
        }
        case 'matches-css': {
          try {
            var m = arg.match(/^\s*([\w-]+)\s*:\s*(.+)$/);
            if (!m) return false;
            var val = getComputedStyle(el).getPropertyValue(m[1]);
            return val && val.indexOf(m[2].replace(/^["']|["']$/g,'')) >= 0;
          } catch (_) { return false; }
        }
        default: return true;
      }
    }
    function expandCssOps(arg) {
      // Filter compilers sometimes leave procedural pseudo-classes inline in the CSS selector
      // (e.g. `img[src^="x"]:upward(1)`). Strip and execute them as real operators.
      var tokens = [];
      var s = String(arg || '');
      var rx = /:(upward|has-text|contains|matches-css|matches-attr|matches-path|min-text-length|style|remove|remove-attr|remove-class)\(([^()]*)\)/g;
      var css = s.replace(rx, function(_m, t, a) {
        if (t === 'contains') t = 'has-text';
        if (t === 'remove') { tokens.push({type: '__remove'}); } else { tokens.push({ type: t, arg: a }); }
        return '';
      });
      var out = [{ type: 'css-selector', arg: css }];
      for (var i = 0; i < tokens.length; i++) out.push(tokens[i]);
      return out;
    }
    function selectFor(filter) {
      var rawOps = filter && filter.selector;
      if (!Array.isArray(rawOps) || !rawOps.length) return [];
      var ops = rawOps.slice();
      var action = filter.action || null;
      // Pull inline procedural/action pseudo-classes out of the selector argument.
      var expanded = [];
      for (var ri = 0; ri < ops.length; ri++) {
        var rop = ops[ri];
        if (rop && rop.type === 'css-selector') {
          var parts = expandCssOps(rop.arg);
          for (var pi = 0; pi < parts.length; pi++) {
            if (parts[pi].type === 'style') { action = action || { type: 'style', arg: parts[pi].arg }; }
            else if (parts[pi].type === '__remove' || parts[pi].type === 'remove') { action = action || { type: 'remove' }; }
            else if (parts[pi].type === 'remove-attr' || parts[pi].type === 'remove-class') { action = action || { type: parts[pi].type, arg: parts[pi].arg }; }
            else expanded.push(parts[pi]);
          }
        } else expanded.push(rop);
      }
      ops = expanded;
      filter._action = action;
      var first = ops[0];
      var start = null;
      if (first && first.type === 'css-selector') {
        try { start = Array.prototype.slice.call((document.documentElement || document).querySelectorAll(String(first.arg))); } catch (_) { start = []; }
      } else if (first && first.type === 'xpath') {
        try {
          var r = document.evaluate(String(first.arg), document, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
          start = []; for (var i = 0; i < r.snapshotLength; i++) start.push(r.snapshotItem(i));
        } catch (_) { start = []; }
      }
      if (!start) return [];
      var cur = start;
      for (var oi = 1; oi < ops.length; oi++) {
        var op = ops[oi];
        if (!op) continue;
        if (op.type === 'upward') {
          var next = [];
          for (var ci = 0; ci < cur.length; ci++) {
            var u = descend(cur[ci], op.arg);
            if (u && next.indexOf(u) < 0) next.push(u);
          }
          cur = next;
        } else if (op.type === 'xpath') {
          var nx = [];
          for (var cj = 0; cj < cur.length; cj++) {
            try {
              var rr = document.evaluate(String(op.arg), cur[cj], null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
              for (var ri2 = 0; ri2 < rr.snapshotLength; ri2++) nx.push(rr.snapshotItem(ri2));
            } catch (_) {}
          }
          cur = nx;
        } else {
          cur = cur.filter(function(e) { return matchesOp(e, op); });
        }
      }
      return cur;
    }
    function runProcedural() {
      if (!Array.isArray(cfg.procedural) || !document.documentElement) return;
      for (var fi = 0; fi < cfg.procedural.length; fi++) {
        var f = cfg.procedural[fi];
        if (!f) continue;
        var els = selectFor(f);
        var act = f._action || f.action || { type: 'hide' };
        for (var ei = 0; ei < els.length; ei++) {
          var el = els[ei];
          if (!el || !el.style || el === document.documentElement || el === document.body) {
            if (!(el === document.body && act.type === 'style')) continue;
          }
          try {
            if (act.type === 'style') {
              var st = String(act.arg || '');
              st.split(';').forEach(function(decl){
                var p = decl.indexOf(':'); if (p <= 0) return;
                var prop = decl.slice(0, p).trim(); var val = decl.slice(p + 1).replace(/!important/i, '').trim();
                if (prop && val) el.style.setProperty(prop, val, 'important');
              });
            } else if (act.type === 'remove') {
              if (!state.applied.has(el)) { state.applied.add(el); el.remove(); }
            } else if (act.type === 'remove-attr') {
              el.removeAttribute(String(act.arg || ''));
            } else if (act.type === 'remove-class') {
              el.classList.remove(String(act.arg || ''));
            } else {
              el.style.setProperty('display', 'none', 'important');
            }
          } catch (_) {}
        }
      }
    }
    function collectAndSend() {
      if (!cfg.bridge || !window.chrome || !window.chrome.webview) return;
      try {
        var classes = {}, ids = {};
        var all = document.querySelectorAll('[class],[id]');
        var max = Math.min(all.length, 4000);
        for (var i = 0; i < max; i++) {
          var e = all[i];
          if (e.id) ids[e.id] = 1;
          var cn = e.getAttribute('class');
          if (cn) { var parts = cn.split(/\s+/); for (var j = 0; j < parts.length; j++) if (parts[j] && parts[j].length < 80) classes[parts[j]] = 1; }
        }
        window.chrome.webview.postMessage(JSON.stringify({
          rusta: cfg.nonce,
          ab: { url: location.href, classes: Object.keys(classes).slice(0, 700), ids: Object.keys(ids).slice(0, 300) }
        }));
      } catch (_) {}
    }
    function applyAll() {
      runProcedural();
      collectAndSend();
    }
    state.apply = applyAll;

    function start() {
      updateStyle();
      applyAll();
      if (cfg.script) {
        try {
          var sc = document.createElement('script');
          sc.textContent = cfg.script;
          (document.documentElement || document.head).appendChild(sc);
          sc.remove();
        } catch (_) {}
      }
      if (window.__rustaAbObs) { try { window.__rustaAbObs.disconnect(); } catch (_) {} }
      if (window.MutationObserver) {
        var scheduled = false;
        window.__rustaAbObs = new MutationObserver(function() {
          if (scheduled) return; scheduled = true;
          setTimeout(function(){ scheduled = false; if (cfg.bridge) applyAll(); else runProcedural(); }, 120);
        });
        try { window.__rustaAbObs.observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ['class','id','src'] }); } catch (_) {}
      }
      if (window.__rustaAbTimer) clearInterval(window.__rustaAbTimer);
      var lastHref = location.href;
      window.__rustaAbTimer = setInterval(function(){
        if (location.href !== lastHref) { lastHref = location.href; applyAll(); }
        else if (cfg.bridge) collectAndSend();
        else runProcedural();
      }, 750);
    }
    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', start, { once: true });
      // Run anyway once the document element exists, so ads flashing early are hidden.
      if (document.documentElement) start();
    } else {
      start();
    }
  } catch (e) { /* never break the page */ }
})();"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_engine_blocks_ads_and_allows_first_party() {
        let engine = Engine::new_with_filter_set({
            let mut set = FilterSet::new(false);
            set.add_filter_list(FALLBACK_RULES.to_string(), ParseOptions::default());
            set
        });
        let req = Request::new(
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "https://soft98.ir/",
            "script",
            "GET",
        )
        .unwrap();
        assert!(engine.check_network_request(&req).should_block());
        let req2 = Request::new("https://soft98.ir/wp-content/themes/x/app.js", "https://soft98.ir/", "script", "GET").unwrap();
        assert!(!engine.check_network_request(&req2).should_block());
    }

    #[test]
    fn soft98_rule_produces_cosmetic_or_procedural_action() {
        let engine = Engine::new_with_filter_set({
            let mut set = FilterSet::new(false);
            set.add_filter_list(PERSIAN_ADS.to_string(), ParseOptions::default());
            set
        });
        let res = engine.url_cosmetic_resources("https://soft98.ir/");
        let has = res.hide_selectors.iter().any(|s| s.contains("img.soft98.ir"))
            || res.procedural_actions.iter().any(|s| s.contains("upward"));
        assert!(has, "soft98 cosmetic rule missing; hide={:?} procedural={:?}", res.hide_selectors.len(), res.procedural_actions.len());
        for p in &res.hide_selectors {
            if p.contains("soft98") || p.contains("img") || p.len() < 60 {
                eprintln!("hide: {p}");
            }
        }
        eprintln!("hide_count={} procedural={:?}", res.hide_selectors.len(), res.procedural_actions);
        let full = build_full_engine();
        let classes: Vec<String> = ["cbd","cbdb","cbdd","cbddh","cbddt","cbddi","cbddb","cbddpb","cbddf","abdd","abddl","abddi","abddp","jbdedbdllf","post-hbd","alert","alert-warning","btn","btn-success","img-thumbnail","img-align-left","side-gif"].iter().map(|s| s.to_string()).collect();
        let ids: Vec<String> = ["cbdb","mbd","cbddic728","abddw","cbddic14961"].iter().map(|s| s.to_string()).collect();
        let r2 = full.url_cosmetic_resources("https://soft98.ir/");
        let gc = full.hidden_class_id_selectors(classes.iter().map(|s| s.as_str()), ids.iter().map(|s| s.as_str()), &r2.exceptions);
        eprintln!("generic_matches={:?}", gc);
        eprintln!("exceptions_count={} generichide={}", r2.exceptions.len(), r2.generichide);
        for p in &res.procedural_actions {
            if p.contains("soft98") || p.contains("upward") {
                eprintln!("procedural: {p}");
            }
        }
    }

    #[test]
    fn full_lists_compile_and_block_tracker() {
        let engine = build_full_engine();
        let req = Request::new(
            "https://www.google-analytics.com/analytics.js",
            "https://example.com/",
            "script",
            "GET",
        )
        .unwrap();
        assert!(engine.check_network_request(&req).should_block());
        for (u, t) in [
            ("https://soft98.ir/", "document"),
            ("https://soft98.ir/templates/23-09-12-13/css/style.min.css?v=19", "stylesheet"),
            ("https://soft98.ir/templates/23-09-12-13/js/application.min.packed.js?v=9", "script"),
            ("https://cdn.soft98.ir/XMedia%20Recode.jpg", "image"),
            ("https://img.soft98.ir/1/Faradars_wide2.gif", "image"),
        ] {
            let rq = Request::new(u, "https://soft98.ir/", t, "GET").unwrap();
            let r = engine.check_network_request(&rq);
            eprintln!("block {u}: {} redirect={:?} exception={:?}", r.should_block(), r.redirect, r.exception);
        }
    }
}
