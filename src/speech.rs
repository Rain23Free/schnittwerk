//! Subtitles from speech with the whisper filter of FFmpeg (runs on this computer, needs a model file).
use crate::audio::mix_offline;
use crate::media::{ffmpeg_cmd, AudioCache};
use crate::model::*;
use std::io::{BufRead, BufReader};
use std::process::Stdio;
use std::sync::Arc;

pub const LANGS: [(&str, &str); 9] = [("auto", "Automatisch"), ("de", "Deutsch"), ("en", "Englisch"), ("fr", "Französisch"), ("it", "Italienisch"), ("es", "Spanisch"), ("nl", "Niederländisch"), ("pl", "Polnisch"), ("tr", "Türkisch")];

pub fn available() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *C.get_or_init(|| ffmpeg_cmd("ffmpeg").args(["-hide_banner", "-h", "filter=whisper"]).output().map(|o| String::from_utf8_lossy(&o.stdout).contains("model")).unwrap_or(false))
}
/// a path as value of a filter option
pub fn filter_path(p: &str) -> String {
    let mut o = String::new();
    for c in p.replace('\\', "/").chars() {
        match c {
            ':' => o += "\\\\:",
            '\'' => o += "\\\\\\'",
            ',' | ';' | '[' | ']' => {
                o.push('\\');
                o.push(c);
            }
            _ => o.push(c),
        }
    }
    o
}

/// Transcribes the sound of a timeline; (start, end, text) in seconds.
pub fn run(p: &Project, tl: &Timeline, cache: &Arc<AudioCache>, model: &str, lang: &str, set: &dyn Fn(f32, &str), cancelled: &dyn Fn() -> bool) -> Result<Vec<(f64, f64, String)>, String> {
    if !available() {
        return Err("Das installierte FFmpeg kann keine Sprache erkennen (Filter „whisper“ fehlt). Bitte FFmpeg ab Version 8 in der vollen Ausgabe installieren".into());
    }
    if !std::path::Path::new(model).is_file() {
        return Err("Die Modelldatei wurde nicht gefunden".into());
    }
    let end = tl.audio.iter().flat_map(|t| &t.clips).map(|c| c.end()).max().unwrap_or(0);
    if end == 0 {
        return Err("Die Timeline hat keinen Ton".into());
    }
    set(0.02, "Ton wird zusammengestellt …");
    let snd = mix_offline(p, tl, cache, 0, end, cancelled);
    if cancelled() {
        return Err("abgebrochen".into());
    }
    if snd.iter().all(|v| v.abs() < 30) {
        return Err("Der Ton der Timeline ist stumm".into());
    }
    let dir = std::env::temp_dir().join(format!("schnittwerk-sprache-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    struct Clean(std::path::PathBuf);
    impl Drop for Clean {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _c = Clean(dir.clone());
    crate::media::write_wav(&dir.join("ton.wav").to_string_lossy(), &snd, 48000).map_err(|e| e.to_string())?;
    let total = end as f64 / p.fps();
    set(0.05, "Sprachmodell wird geladen …");
    let mut ch = ffmpeg_cmd("ffmpeg")
        .current_dir(&dir)
        .args(["-hide_banner", "-nostdin", "-y", "-v", "error", "-progress", "pipe:1", "-i", "ton.wav", "-ac", "1", "-ar", "16000", "-af"])
        .arg(format!("aresample=16000,whisper=model={}:language={lang}:queue=20:format=srt:destination=text.srt", filter_path(model)))
        .args(["-f", "null", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(dir.join("fehler.txt")).map_err(|e| e.to_string())?)
        .spawn()
        .map_err(|e| e.to_string())?;
    let out = ch.stdout.take().unwrap();
    let pos = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let p2 = pos.clone();
    let rd = std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if let Some(v) = l.strip_prefix("out_time_us=").and_then(|v| v.parse::<i64>().ok()) {
                p2.store(v.max(0) as u64, std::sync::atomic::Ordering::Relaxed);
            }
        }
    });
    let t0 = std::time::Instant::now();
    let st = loop {
        if cancelled() {
            let _ = ch.kill();
            let _ = ch.wait();
            return Err("abgebrochen".into());
        }
        if let Some(s) = ch.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        let s = pos.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6;
        set((0.05 + 0.95 * s / total.max(0.1)).min(0.99) as f32, &format!("Sprache wird erkannt … {} von {} (läuft seit {} s)", fmt_secs(s), fmt_secs(total), t0.elapsed().as_secs()));
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let _ = rd.join();
    if !st.success() {
        let e = std::fs::read_to_string(dir.join("fehler.txt")).unwrap_or_default();
        return Err(format!("Spracherkennung fehlgeschlagen: {}", e.lines().last().unwrap_or("unbekannter Fehler")));
    }
    let txt = std::fs::read(dir.join("text.srt")).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default();
    Ok(split_long(parse_srt(&txt)))
}

/// long sentences become several subtitles (at most about 2 × 42 characters), the time is shared out by length
pub fn split_long(v: Vec<(f64, f64, String)>) -> Vec<(f64, f64, String)> {
    let mut o = vec![];
    for (a, b, t) in v {
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if t.is_empty() || t.starts_with('[') && t.ends_with(']') {
            continue;
        }
        let total = t.chars().count() as f64;
        let mut parts: Vec<String> = vec![String::new()];
        for w in t.split(' ') {
            let l = parts.last_mut().unwrap();
            if !l.is_empty() && l.chars().count() + w.chars().count() + 1 > 84 {
                parts.push(w.into());
            } else {
                if !l.is_empty() {
                    l.push(' ');
                }
                l.push_str(w);
            }
        }
        let mut s = a;
        for p in parts {
            let e = s + (b - a) * p.chars().count() as f64 / total;
            // two lines of similar length
            let n = p.chars().count();
            let mut q = p.clone();
            if n > 42 {
                if let Some((i, _)) = p.char_indices().enumerate().filter(|(_, (_, c))| *c == ' ').min_by_key(|(k, _)| (*k as i64 - n as i64 / 2).abs()).map(|(_, x)| x) {
                    q.replace_range(i..i + 1, "\n");
                }
            }
            o.push((s, e.min(b), q));
            s = e;
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_text_is_split() {
        let t = "Das ist ein sehr langer Satz, der auf keinen Fall in eine einzige Einblendung passt, weil er viel zu viele Wörter hat und niemand so schnell lesen kann.";
        let v = split_long(vec![(1.0, 9.0, t.into()), (10.0, 11.0, "[Musik]".into()), (12.0, 13.0, " Kurz. ".into())]);
        assert_eq!(v.len(), 3);
        assert!(v.iter().all(|x| x.2.lines().count() <= 2 && x.2.lines().all(|l| l.chars().count() <= 60)));
        assert!((v[0].0 - 1.0).abs() < 1e-6 && (v[1].1 - 9.0).abs() < 0.2 && (v[1].0 - v[0].1).abs() < 1e-6);
        assert_eq!(v[2].2, "Kurz.");
    }
    #[test]
    fn a_wrong_model_is_reported() {
        // goes through the real FFmpeg filter: the path must arrive there although it holds a colon and a comma
        if !available() {
            return;
        }
        let d = std::env::temp_dir().join("schnittwerk test, modell");
        std::fs::create_dir_all(&d).unwrap();
        let m = d.join("kein modell.bin");
        std::fs::write(&m, b"das ist kein Modell").unwrap();
        let mut p = Project::new("T");
        let mut mi = MediaItem::blank("Ton", MediaKind::Audio);
        mi.id = p.id();
        mi.has_audio = true;
        mi.duration = 2.0;
        let cache = AudioCache::new();
        cache.insert(mi.id, crate::media::make_audio_buf((0..96000).flat_map(|i| [((i as f32 * 0.05).sin() * 9000.0) as i16; 2]).collect()));
        p.media.push(mi.clone());
        let c = crate::edit_ops::new_clip(&mut p, &mi, 0, 50, 0.0);
        p.timeline_mut().unwrap().audio[0].clips.push(c);
        let r = run(&p, p.timeline().unwrap(), &cache, &m.to_string_lossy(), "de", &|_, _| {}, &|| false);
        let _ = std::fs::remove_dir_all(&d);
        let e = r.expect_err("ein falsches Modell darf nicht still durchgehen");
        assert!(e.contains("fehlgeschlagen"), "{e}");
        assert!(!e.contains("No option name"), "{e}");
    }
}
