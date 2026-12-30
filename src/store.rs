use crate::model::PersistedState;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("AppData/Local")))
        .unwrap_or_else(|| std::env::temp_dir());
    base.join("RustaBrowser")
}

pub fn state_path() -> PathBuf {
    data_dir().join("state.json")
}

pub fn state_backup_path() -> PathBuf {
    data_dir().join("state.json.bak")
}

pub fn webview_data_dir() -> PathBuf {
    data_dir().join("WebView2")
}

pub fn bin_dir() -> PathBuf {
    data_dir().join("bin")
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn load_state_from(dir: &Path) -> PersistedState {
    let primary = dir.join("state.json");
    let backup = dir.join("state.json.bak");
    for p in [&primary, &backup] {
        if let Ok(bytes) = fs::read(p) {
            if let Ok(mut st) = serde_json::from_slice::<PersistedState>(&bytes) {
                st.version = crate::model::VERSION;
                sanitize_state(&mut st);
                return st;
            }
        }
    }
    let mut fresh = PersistedState::default();
    sanitize_state(&mut fresh);
    fresh
}

fn sanitize_state(st: &mut PersistedState) {
    st.tabs.retain(|t| t.kind == "start" || t.kind == "web");
    for t in &mut st.tabs {
        if t.kind == "web" && (t.url.trim().is_empty() || t.url.starts_with("javascript:")) {
            t.kind = "start".into();
            t.url.clear();
            t.form_blob = None;
        }
    }
    if st.tabs.is_empty() {
        st.tabs.push(crate::model::StoredTab {
            id: 1,
            kind: "start".into(),
            url: String::new(),
            title: "New Tab".into(),
            sx: 0.0,
            sy: 0.0,
            form_blob: None,
            pinned: false,
        });
    }
    if !st.tabs.iter().any(|t| t.id == st.window.active_tab) {
        st.window.active_tab = st.tabs[0].id;
    }
    if st.window.w < 480 || st.window.h < 360 {
        st.window.w = 1240;
        st.window.h = 820;
    }
}

fn sync_file(path: &Path) {
    if let Ok(f) = fs::OpenOptions::new().read(true).write(true).open(path) {
        let _ = f.sync_all();
    }
}

/// Write `bytes` to `state.json` atomically, keeping the previous file as `state.json.bak`.
pub fn write_state_to(dir: &Path, bytes: &[u8]) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let primary = dir.join("state.json");
    let backup = dir.join("state.json.bak");
    let tmp = dir.join("state.json.tmp");

    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }

    if primary.exists() {
        if fs::copy(&primary, &backup).is_ok() {
            sync_file(&backup);
        }
    }

    let w_tmp = wide(&tmp.to_string_lossy());
    let w_primary = wide(&primary.to_string_lossy());
    let flags = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;
    if let Err(e) = unsafe { MoveFileExW(PCWSTR(w_tmp.as_ptr()), PCWSTR(w_primary.as_ptr()), flags) }
    {
        let _ = fs::remove_file(&tmp);
        return Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("MoveFileExW failed: {e}"),
        ));
    }
    Ok(())
}

struct WriteCmd {
    bytes: Vec<u8>,
    ack: Option<Sender<bool>>,
}

#[derive(Clone)]
pub struct StateStore {
    tx: Sender<WriteCmd>,
}

impl StateStore {
    pub fn start(dir: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel::<WriteCmd>();
        let _ = thread::Builder::new()
            .name("rusta-state-writer".into())
            .spawn(move || {
                // Coalesce bursts of state updates: non-critical snapshots wait up to 120 ms for
                // newer ones, while explicit-ack writes (hibernate/shutdown) go straight through.
                loop {
                    let Ok(first) = rx.recv() else { break };
                    let mut bytes = first.bytes;
                    let mut acks: Vec<Sender<bool>> = Vec::new();
                    if let Some(ack) = first.ack {
                        acks.push(ack);
                    }
                    if acks.is_empty() {
                        let deadline = Instant::now() + Duration::from_millis(120);
                        loop {
                            let now = Instant::now();
                            if now >= deadline {
                                break;
                            }
                            match rx.recv_timeout(deadline - now) {
                                Ok(next) => {
                                    bytes = next.bytes;
                                    if let Some(ack) = next.ack {
                                        acks.push(ack);
                                        break;
                                    }
                                }
                                Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => break,
                            }
                        }
                    } else {
                        while let Ok(next) = rx.try_recv() {
                            bytes = next.bytes;
                            if let Some(ack) = next.ack {
                                acks.push(ack);
                            }
                        }
                    }
                    let ok = write_state_to(&dir, &bytes).is_ok();
                    for ack in acks {
                        let _ = ack.send(ok);
                    }
                }
            });
        Self { tx }
    }

    pub fn save_async(&self, state: &PersistedState) {
        if let Ok(bytes) = serde_json::to_vec(state) {
            let _ = self.tx.send(WriteCmd { bytes, ack: None });
        }
    }

    /// Save and wait up to `timeout` for the fsynced atomic replace to finish.
    pub fn save_wait(&self, state: &PersistedState, timeout: Duration) -> bool {
        let Ok(bytes) = serde_json::to_vec(state) else {
            return false;
        };
        let (ack_tx, ack_rx) = mpsc::channel();
        if self
            .tx
            .send(WriteCmd {
                bytes,
                ack: Some(ack_tx),
            })
            .is_err()
        {
            return false;
        }
        ack_rx.recv_timeout(timeout).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{StoredTab, WindowSnapshot};

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "rusta-test-{tag}-{}-{}",
            std::process::id(),
            crate::model::now_unix()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn atomic_write_and_backup_fallback() {
        let d = temp_dir("store");
        let mut a = PersistedState::default();
        a.tabs = vec![StoredTab {
            id: 7,
            kind: "web".into(),
            url: "https://example.com/".into(),
            title: "Example".into(),
            sx: 0.0,
            sy: 12.0,
            form_blob: None,
            pinned: false,
        }];
        a.window = WindowSnapshot {
            active_tab: 7,
            ..Default::default()
        };
        write_state_to(&d, &serde_json::to_vec(&a).unwrap()).unwrap();

        let mut b = a.clone();
        b.tabs[0].title = "Second".into();
        write_state_to(&d, &serde_json::to_vec(&b).unwrap()).unwrap();
        assert_eq!(load_state_from(&d).tabs[0].title, "Second");

        // Corrupt the primary snapshot: the previous committed snapshot must come back.
        fs::write(d.join("state.json"), b"{not valid json").unwrap();
        let restored = load_state_from(&d);
        assert_eq!(restored.tabs[0].title, "Example");
        assert_eq!(restored.window.active_tab, 7);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn empty_dir_yields_start_tab() {
        let d = temp_dir("empty");
        let st = load_state_from(&d);
        assert_eq!(st.tabs.len(), 1);
        assert_eq!(st.tabs[0].kind, "start");
        let _ = fs::remove_dir_all(&d);
    }
}
