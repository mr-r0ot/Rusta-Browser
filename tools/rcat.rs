use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

fn main() {
    // Minimal preprocessor for windres: the manifest .rc has no preprocessor directives, so
    // echoing the input file is enough and avoids needing a C compiler on build machines.
    let args: Vec<String> = env::args().skip(1).collect();
    let mut chosen: Option<String> = None;
    for a in &args {
        if a.starts_with('-') {
            continue;
        }
        if a.ends_with(".rc") && Path::new(a).is_file() {
            chosen = Some(a.clone());
            break;
        }
    }
    if chosen.is_none() {
        for a in args.iter().rev() {
            if !a.starts_with('-') && Path::new(a).is_file() {
                chosen = Some(a.clone());
                break;
            }
        }
    }
    if let Some(path) = chosen {
        if let Ok(bytes) = fs::read(path) {
            let _ = io::stdout().write_all(&bytes);
        }
    }
}
