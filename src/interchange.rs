//! Exchange of timelines with other editing programs: OpenTimelineIO (.otio) and Final Cut Pro 7 XML (.xml).
use crate::model::*;
use serde_json::{json, Value};

/// neutral description of a timeline, read from a file
#[derive(Clone, Debug, Default)]
pub struct Import {
    pub name: String,
    pub fps: f64,
    pub clips: Vec<ImpClip>,
    pub markers: Vec<(i64, String)>,
}
#[derive(Clone, Debug, Default)]
pub struct ImpClip {
    pub video: bool,
    pub track: usize,
    /// frames of the file's own rate
    pub start: i64,
    pub dur: i64,
    /// seconds in the source
    pub src_in: f64,
    pub speed: f64,
    pub name: String,
    pub path: String,
    pub enabled: bool,
    /// cross dissolve at the start, in frames
    pub fade: i64,
}

fn file_url(p: &str) -> String {
    // network share: file://server/share
    let mut o = String::from(if p.starts_with("\\\\") { "file://" } else { "file://localhost/" });
    for b in p.replace('\\', "/").trim_start_matches('/').bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => o.push(b as char),
            _ => o += &format!("%{b:02X}"),
        }
    }
    o
}
pub fn url_path(u: &str) -> String {
    let Some(s) = u.strip_prefix("file://") else { return u.to_string() };
    let s = s.strip_prefix("localhost").unwrap_or(s);
    let b = s.as_bytes();
    let (mut o, mut i) = (vec![], 0);
    while i < b.len() {
        match (b[i], s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(v)) => {
                o.push(v);
                i += 3;
            }
            (c, _) => {
                o.push(c);
                i += 1;
            }
        }
    }
    let s = String::from_utf8_lossy(&o).to_string();
    let t = s.trim_start_matches('/');
    if t.as_bytes().get(1) == Some(&b':') {
        return t.replace('/', "\\");
    }
    // network share: file://server/share
    if u.starts_with("file://") && !s.starts_with('/') {
        return format!("\\\\{}", s.replace('/', "\\"));
    }
    s
}

// ------------------------------------------------------------ OpenTimelineIO
pub fn to_otio(p: &Project, tl: &Timeline) -> String {
    let fps = p.fps();
    let rt = |v: f64| json!({"OTIO_SCHEMA": "RationalTime.1", "rate": fps, "value": v});
    let range = |s: f64, d: f64| json!({"OTIO_SCHEMA": "TimeRange.1", "start_time": rt(s), "duration": rt(d)});
    let mut tracks = vec![];
    for (kind, t) in tl.video.iter().map(|t| ("Video", t)).chain(tl.audio.iter().map(|t| ("Audio", t))) {
        let mut ch = vec![];
        let mut at = 0;
        let mut clips: Vec<&Clip> = t.clips.iter().collect();
        clips.sort_by_key(|c| c.start);
        for c in clips {
            if c.start > at {
                ch.push(json!({"OTIO_SCHEMA": "Gap.1", "name": "", "source_range": range(0.0, (c.start - at) as f64), "effects": [], "markers": [], "metadata": {}}));
            } else if let Some(tr) = &c.transition_in {
                if at > 0 {
                    ch.push(json!({"OTIO_SCHEMA": "Transition.1", "name": tr.kind.name(), "transition_type": "SMPTE_Dissolve", "in_offset": rt(0.0), "out_offset": rt(tr.frames as f64), "metadata": {}}));
                }
            }
            let m = p.media(c.media);
            let mr = match m.filter(|m| !m.path.is_empty()) {
                Some(m) => json!({"OTIO_SCHEMA": "ExternalReference.1", "name": m.name, "target_url": file_url(&m.path), "available_range": range(0.0, (m.duration * fps).round()), "metadata": {}}),
                None => json!({"OTIO_SCHEMA": "MissingReference.1", "name": m.map(|m| m.name.clone()).unwrap_or_default(), "metadata": {}}),
            };
            let mut fx = vec![];
            if c.freeze {
                fx.push(json!({"OTIO_SCHEMA": "FreezeFrame.1", "name": "", "effect_name": "FreezeFrame", "time_scalar": 0.0, "metadata": {}}));
            } else if (c.speed - 1.0).abs() > 1e-6 || c.reverse {
                fx.push(json!({"OTIO_SCHEMA": "LinearTimeWarp.1", "name": "", "effect_name": "LinearTimeWarp", "time_scalar": if c.reverse { -c.speed } else { c.speed }, "metadata": {}}));
            }
            ch.push(json!({"OTIO_SCHEMA": "Clip.1", "name": c.name, "source_range": range(c.source_in * fps, c.duration as f64), "media_reference": mr, "effects": fx, "markers": [], "enabled": c.enabled, "metadata": {}}));
            at = c.end();
        }
        tracks.push(json!({"OTIO_SCHEMA": "Track.1", "name": t.name, "kind": kind, "children": ch, "source_range": null, "effects": [], "markers": [], "metadata": {}}));
    }
    let marks: Vec<Value> = tl.markers.iter().map(|m| json!({"OTIO_SCHEMA": "Marker.2", "name": m.name, "comment": m.note, "color": "BLUE", "marked_range": range(m.frame as f64, m.duration as f64), "metadata": {}})).collect();
    let v = json!({"OTIO_SCHEMA": "Timeline.1", "name": tl.name, "global_start_time": rt(tl.start_tc as f64), "metadata": {},
        "tracks": {"OTIO_SCHEMA": "Stack.1", "name": "tracks", "children": tracks, "source_range": null, "effects": [], "markers": marks, "metadata": {}}});
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

pub fn from_otio(text: &str) -> Result<Import, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("keine gültige OTIO-Datei ({e})"))?;
    // some programs write a collection with the timeline inside
    let tl = if v["OTIO_SCHEMA"].as_str().is_some_and(|s| s.starts_with("Timeline")) { &v } else { v["children"].as_array().and_then(|c| c.iter().find(|x| x["OTIO_SCHEMA"].as_str().is_some_and(|s| s.starts_with("Timeline")))).ok_or("In der Datei ist keine Timeline")? };
    let secs = |t: &Value| t["value"].as_f64().unwrap_or(0.0) / t["rate"].as_f64().filter(|r| *r > 0.0).unwrap_or(25.0);
    fn rate(v: &Value) -> Option<f64> {
        // rate of the first source range found in a track
        v["children"].as_array()?.iter().find_map(|c| c["source_range"]["duration"]["rate"].as_f64().or_else(|| rate(c)))
    }
    let fps = tl["global_start_time"]["rate"].as_f64().or_else(|| rate(&tl["tracks"])).filter(|r| *r > 0.0).unwrap_or(25.0);
    let mut o = Import { name: tl["name"].as_str().unwrap_or("").into(), fps, ..Default::default() };
    let (mut nv, mut na) = (0, 0);
    for t in tl["tracks"]["children"].as_array().unwrap_or(&vec![]) {
        let video = t["kind"].as_str() != Some("Audio");
        let n = if video { &mut nv } else { &mut na };
        let track = *n;
        *n += 1;
        let mut at = 0f64; // seconds
        let mut fade = 0f64;
        for c in t["children"].as_array().unwrap_or(&vec![]) {
            let sch = c["OTIO_SCHEMA"].as_str().unwrap_or("");
            if sch.starts_with("Transition") {
                fade = secs(&c["in_offset"]) + secs(&c["out_offset"]);
                continue;
            }
            let mr = if c["media_reference"].is_object() { &c["media_reference"] } else { &c["media_references"][c["active_media_reference_key"].as_str().unwrap_or("DEFAULT_MEDIA")] };
            let r = if c["source_range"].is_object() { &c["source_range"] } else { &mr["available_range"] };
            let d = secs(&r["duration"]);
            if sch.starts_with("Clip") && d > 0.0 {
                let sp = c["effects"].as_array().and_then(|e| e.iter().find_map(|e| e["time_scalar"].as_f64())).unwrap_or(1.0);
                // source times may count from the camera's time code
                let base = secs(&mr["available_range"]["start_time"]);
                let start = (at * fps).round() as i64;
                o.clips.push(ImpClip {
                    video,
                    track,
                    start,
                    dur: ((at + d) * fps).round() as i64 - start,
                    src_in: (secs(&r["start_time"]) - base).max(0.0),
                    speed: sp,
                    name: mr["name"].as_str().filter(|s| !s.is_empty()).or(c["name"].as_str()).unwrap_or("").into(),
                    path: url_path(mr["target_url"].as_str().unwrap_or("")),
                    enabled: c["enabled"].as_bool().unwrap_or(true),
                    fade: (fade * fps).round() as i64,
                });
            }
            fade = 0.0;
            at += d;
        }
    }
    for m in tl["tracks"]["markers"].as_array().unwrap_or(&vec![]) {
        o.markers.push(((secs(&m["marked_range"]["start_time"]) * fps).round() as i64, m["name"].as_str().unwrap_or("Marker").into()));
    }
    Ok(o)
}

// ------------------------------------------------------------ Final Cut Pro 7 XML
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
fn xml_rate(fps: f64) -> String {
    let tb = fps.round() as i64;
    let ntsc = (fps - fps.round()).abs() > 0.005;
    format!("<rate><timebase>{tb}</timebase><ntsc>{}</ntsc></rate>", if ntsc { "TRUE" } else { "FALSE" })
}
pub fn to_fcp7(p: &Project, tl: &Timeline) -> String {
    let fps = p.fps();
    let rate = xml_rate(fps);
    let mut seen = std::collections::HashSet::new();
    let mut body = String::new();
    let mut n = 0;
    for (kind, tracks) in [("video", &tl.video), ("audio", &tl.audio)] {
        body += &format!("<{kind}>");
        if kind == "video" {
            body += &format!("<format><samplecharacteristics>{rate}<width>{}</width><height>{}</height><pixelaspectratio>square</pixelaspectratio></samplecharacteristics></format>", p.settings.width, p.settings.height);
        }
        for t in tracks {
            body += "<track>\n";
            let mut clips: Vec<&Clip> = t.clips.iter().collect();
            clips.sort_by_key(|c| c.start);
            for c in clips {
                n += 1;
                if let Some(tr) = &c.transition_in {
                    let (id, name, mt) = if kind == "video" { ("Cross Dissolve", "Cross Dissolve", "video") } else { ("KGAudioTransCrossFade3dB", "Cross Fade (+3dB)", "audio") };
                    body += &format!("<transitionitem>{rate}<start>{}</start><end>{}</end><alignment>start-black</alignment><effect><name>{name}</name><effectid>{id}</effectid><effecttype>transition</effecttype><mediatype>{mt}</mediatype></effect></transitionitem>\n", c.start, c.start + tr.frames);
                }
                let sp = c.speed.max(0.0001);
                let si = (c.source_in / sp * fps).round() as i64;
                body += &format!("<clipitem id=\"clip-{n}\"><name>{}</name><enabled>{}</enabled><duration>{}</duration>{rate}<start>{}</start><end>{}</end><in>{si}</in><out>{}</out>", esc(&c.name), if c.enabled { "TRUE" } else { "FALSE" }, p.media(c.media).map(|m| (m.duration * fps).round() as i64).unwrap_or(c.duration), c.start, c.end(), si + c.duration);
                if let Some(m) = p.media(c.media) {
                    if seen.insert(m.id) {
                        body += &format!("<file id=\"file-{}\"><name>{}</name>", m.id, esc(&m.name));
                        if !m.path.is_empty() {
                            body += &format!("<pathurl>{}</pathurl>", file_url(&m.path));
                        }
                        body += &format!("{}<duration>{}</duration><media>", xml_rate(if m.fps > 0.0 { m.fps } else { fps }), (m.duration * if m.fps > 0.0 { m.fps } else { fps }).round() as i64);
                        if m.has_video {
                            body += &format!("<video><samplecharacteristics><width>{}</width><height>{}</height></samplecharacteristics></video>", m.width, m.height);
                        }
                        if m.has_audio {
                            body += &format!("<audio><samplecharacteristics><depth>16</depth><samplerate>{}</samplerate></samplecharacteristics><channelcount>{}</channelcount></audio>", m.sample_rate, m.audio_channels.max(1));
                        }
                        body += "</media></file>";
                    } else {
                        body += &format!("<file id=\"file-{}\"/>", m.id);
                    }
                }
                body += &format!("<sourcetrack><mediatype>{kind}</mediatype><trackindex>1</trackindex></sourcetrack>");
                if (c.speed - 1.0).abs() > 1e-6 || c.reverse {
                    body += &format!("<filter><effect><name>Time Remap</name><effectid>timeremap</effectid><effectcategory>motion</effectcategory><effecttype>motion</effecttype><mediatype>video</mediatype><parameter><parameterid>variablespeed</parameterid><name>variablespeed</name><value>0</value></parameter><parameter><parameterid>speed</parameterid><name>speed</name><value>{}</value></parameter><parameter><parameterid>reverse</parameterid><name>reverse</name><value>{}</value></parameter></effect></filter>", c.speed * 100.0, if c.reverse { "TRUE" } else { "FALSE" });
                }
                body += "</clipitem>\n";
            }
            body += "</track>";
        }
        body += &format!("</{kind}>");
    }
    let mut marks = String::new();
    for m in &tl.markers {
        marks += &format!("<marker><name>{}</name><comment>{}</comment><in>{}</in><out>-1</out></marker>\n", esc(&m.name), esc(&m.note), m.frame);
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE xmeml>\n<xmeml version=\"5\"><sequence id=\"sequence-1\"><name>{}</name><duration>{}</duration>{rate}<timecode>{rate}<string>{}</string><frame>{}</frame><displayformat>NDF</displayformat></timecode><media>{body}</media>{marks}</sequence></xmeml>\n",
        esc(&tl.name),
        tl.end(),
        fmt_tc(tl.start_tc, fps),
        tl.start_tc
    )
}

/// small XML tree – enough for exchange files
#[derive(Debug, Default)]
struct Node {
    tag: String,
    id: String,
    text: String,
    kids: Vec<Node>,
}
impl Node {
    fn get(&self, path: &str) -> Option<&Node> {
        path.split('/').try_fold(self, |n, t| n.kids.iter().find(|k| k.tag == t))
    }
    fn txt(&self, path: &str) -> &str {
        self.get(path).map(|n| n.text.trim()).unwrap_or("")
    }
    fn num(&self, path: &str) -> Option<f64> {
        self.txt(path).parse().ok()
    }
    fn find(&self, tag: &str) -> Option<&Node> {
        if self.tag == tag {
            return Some(self);
        }
        self.kids.iter().find_map(|k| k.find(tag))
    }
}
fn unesc(s: &str) -> String {
    let mut o = String::new();
    let mut r = s;
    while let Some(i) = r.find('&') {
        o += &r[..i];
        r = &r[i..];
        let Some(e) = r.find(';').filter(|e| *e < 12) else {
            o.push('&');
            r = &r[1..];
            continue;
        };
        let ent = &r[1..e];
        match ent {
            "amp" => o.push('&'),
            "lt" => o.push('<'),
            "gt" => o.push('>'),
            "quot" => o.push('"'),
            "apos" => o.push('\''),
            _ => {
                let c = ent.strip_prefix("#x").and_then(|h| u32::from_str_radix(h, 16).ok()).or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok())).and_then(char::from_u32);
                match c {
                    Some(c) => o.push(c),
                    None => o += &r[..=e],
                }
            }
        }
        r = &r[e + 1..];
    }
    o + r
}
fn parse_xml(s: &str) -> Result<Node, String> {
    let mut stack = vec![Node::default()];
    let mut r = s;
    while let Some(i) = r.find('<') {
        stack.last_mut().unwrap().text += &unesc(&r[..i]);
        r = &r[i..];
        let skip = |open: &str, close: &str| r.starts_with(open).then(|| r.find(close).map(|e| e + close.len()).unwrap_or(r.len()));
        if let Some(t) = r.strip_prefix("<![CDATA[") {
            let e = t.find("]]>").ok_or("XML bricht mitten im Text ab")?;
            stack.last_mut().unwrap().text += &t[..e];
            r = &t[e + 3..];
            continue;
        }
        if let Some(n) = skip("<!--", "-->").or_else(|| skip("<?", "?>")).or_else(|| skip("<!", ">")) {
            r = &r[n..];
            continue;
        }
        let e = r.find('>').ok_or("XML bricht mitten in einer Angabe ab")?;
        let t = &r[1..e];
        r = &r[e + 1..];
        if let Some(name) = t.strip_prefix('/') {
            let n = stack.pop().unwrap();
            if n.tag != name.trim() || stack.is_empty() {
                return Err(format!("XML ist beschädigt (bei „{}“)", name.trim()));
            }
            stack.last_mut().unwrap().kids.push(n);
            continue;
        }
        let empty = t.ends_with('/');
        let t = t.trim_end_matches('/');
        let tag = t.split_whitespace().next().unwrap_or("").to_string();
        let id = t.split("id=").nth(1).and_then(|x| x.get(1..)).and_then(|x| x.split(['"', '\'']).next()).unwrap_or("").to_string();
        let n = Node { tag, id: unesc(&id), ..Default::default() };
        if empty {
            stack.last_mut().unwrap().kids.push(n);
        } else {
            stack.push(n);
        }
        if stack.len() > 200 {
            return Err("XML ist zu tief verschachtelt".into());
        }
    }
    if stack.len() != 1 {
        return Err("XML ist unvollständig".into());
    }
    Ok(stack.pop().unwrap())
}

pub fn from_fcp7(text: &str) -> Result<Import, String> {
    let root = parse_xml(text)?;
    if root.find("fcpxml").is_some() {
        return Err("Das ist eine FCPXML-Datei (neueres Final Cut). Bitte dort als „Final Cut Pro 7 XML“ oder OTIO exportieren".into());
    }
    let seq = root.find("sequence").ok_or("In der Datei ist keine Sequenz")?;
    let rate = |n: &Node| n.num("rate/timebase").map(|t| if n.txt("rate/ntsc").eq_ignore_ascii_case("true") { t * 1000.0 / 1001.0 } else { t });
    let fps = rate(seq).filter(|r| *r > 0.0).unwrap_or(25.0);
    let mut o = Import { name: seq.txt("name").into(), fps, ..Default::default() };
    // a file is described once and only referred to later
    fn files<'a>(n: &'a Node, m: &mut std::collections::HashMap<String, (&'a str, &'a str)>) {
        if n.tag == "file" && n.get("name").or(n.get("pathurl")).is_some() {
            m.insert(n.id.clone(), (n.txt("name"), n.txt("pathurl")));
        }
        n.kids.iter().for_each(|k| files(k, m));
    }
    let mut fm = Default::default();
    files(&root, &mut fm);
    for (video, kind) in [(true, "media/video"), (false, "media/audio")] {
        let Some(k) = seq.get(kind) else { continue };
        for (track, t) in k.kids.iter().filter(|n| n.tag == "track").enumerate() {
            let its: Vec<&Node> = t.kids.iter().filter(|n| n.tag == "clipitem" || n.tag == "transitionitem").collect();
            // cut position inside a transition
            let cut = |n: &Node| {
                let (a, b) = (n.num("start").unwrap_or(0.0), n.num("end").unwrap_or(0.0));
                match n.txt("alignment") {
                    x if x.starts_with("start") => a,
                    x if x.starts_with("end") => b,
                    _ => ((a + b) / 2.0).round(),
                }
            };
            for (i, c) in its.iter().enumerate().filter(|(_, c)| c.tag == "clipitem") {
                let before = i.checked_sub(1).map(|j| its[j]).filter(|n| n.tag == "transitionitem");
                let after = its.get(i + 1).filter(|n| n.tag == "transitionitem");
                let (a, b) = (c.num("start").unwrap_or(-1.0), c.num("end").unwrap_or(-1.0));
                let mut sin = c.num("in").unwrap_or(0.0);
                let start = match before {
                    Some(t) if a < 0.0 => {
                        // the clip already runs from the start of the transition
                        sin += cut(t) - t.num("start").unwrap_or(0.0);
                        cut(t)
                    }
                    _ => a.max(0.0),
                };
                let end = match after {
                    Some(t) if b < 0.0 => cut(t),
                    _ if b < 0.0 => start + c.num("out").unwrap_or(0.0) - sin,
                    _ => b,
                };
                if end <= start {
                    continue;
                }
                let mut speed = 1.0;
                for f in c.kids.iter().filter(|n| n.tag == "filter").filter_map(|f| f.get("effect")).filter(|e| e.txt("effectid") == "timeremap") {
                    for p in f.kids.iter().filter(|p| p.tag == "parameter") {
                        match p.txt("parameterid") {
                            "speed" => speed *= p.num("value").unwrap_or(100.0) / 100.0,
                            "reverse" if p.txt("value").eq_ignore_ascii_case("true") => speed = -speed,
                            _ => {}
                        }
                    }
                }
                let crate_ = rate(c).unwrap_or(fps);
                let f = c.get("file").and_then(|f| fm.get(&f.id));
                o.clips.push(ImpClip {
                    video,
                    track,
                    start: start as i64,
                    dur: (end - start) as i64,
                    src_in: sin / crate_ * f64::abs(speed),
                    speed,
                    name: f.map(|f| f.0).filter(|s| !s.is_empty()).unwrap_or(c.txt("name")).into(),
                    path: f.map(|f| url_path(f.1)).unwrap_or_default(),
                    enabled: !c.txt("enabled").eq_ignore_ascii_case("false"),
                    fade: before.map(|t| (t.num("end").unwrap_or(0.0) - t.num("start").unwrap_or(0.0)) as i64).unwrap_or(0),
                });
            }
        }
    }
    for m in seq.kids.iter().filter(|n| n.tag == "marker") {
        o.markers.push((m.num("in").unwrap_or(0.0) as i64, m.txt("name").into()));
    }
    Ok(o)
}

/// Builds a timeline; returns (id, clips used, names of missing files). `extra` = files probed for this import.
pub fn build(p: &mut Project, imp: &Import, extra: Vec<MediaItem>) -> (Id, usize, Vec<String>) {
    for mut m in extra {
        if !p.media.iter().any(|x| !x.path.is_empty() && x.path.eq_ignore_ascii_case(&m.path)) {
            m.id = p.id();
            m.bin = 1;
            p.media.push(m);
        }
    }
    let fps = p.fps();
    let k = fps / if imp.fps > 0.0 { imp.fps } else { fps };
    let k = if (k - 1.0).abs() < 1e-4 { 1.0 } else { k };
    let to = |f: i64| (f as f64 * k).round() as i64;
    let id = p.new_timeline(if imp.name.is_empty() { "Import" } else { &imp.name });
    let mut missing: Vec<String> = vec![];
    let mut used = 0;
    let mut links: std::collections::HashMap<(Id, i64, i64), Id> = Default::default();
    for c in &imp.clips {
        let Some(m) = find_media(p, c).cloned() else {
            let n = if c.name.is_empty() { c.path.clone() } else { c.name.clone() };
            if !missing.contains(&n) {
                missing.push(n);
            }
            continue;
        };
        let start = to(c.start);
        let mut x = crate::edit_ops::new_clip(p, &m, start, to(c.start + c.dur) - start, c.src_in);
        x.enabled = c.enabled;
        x.reverse = c.speed < 0.0;
        if c.speed == 0.0 {
            x.freeze = true;
        } else {
            x.speed = c.speed.abs();
        }
        if c.fade > 0 {
            x.transition_in = Some(Transition { kind: if c.video { TransitionKind::CrossDissolve } else { TransitionKind::AudioCrossfade }, frames: to(c.fade).max(1) });
        }
        let link = *links.entry((m.id, x.start, x.duration)).or_insert(x.id);
        x.link = Some(link);
        let nid = p.id();
        let t = p.timelines.iter_mut().find(|t| t.id == id).unwrap();
        let (list, kind) = if c.video { (&mut t.video, TrackKind::Video) } else { (&mut t.audio, TrackKind::Audio) };
        let mut nid = nid;
        while list.len() <= c.track {
            list.push(Track::new(nid, kind, list.len()));
            nid += 1_000_000_007; // unique without borrowing the project again
        }
        list[c.track].clips.push(x);
        used += 1;
    }
    // links to nobody are no links
    let t = p.timelines.iter_mut().find(|t| t.id == id).unwrap();
    let mut n: std::collections::HashMap<Id, usize> = Default::default();
    t.all_clips().filter_map(|c| c.link).for_each(|l| *n.entry(l).or_default() += 1);
    for c in t.video.iter_mut().chain(t.audio.iter_mut()).flat_map(|t| t.clips.iter_mut()) {
        if c.link.is_some_and(|l| n[&l] < 2) {
            c.link = None;
        }
    }
    for (f, name) in &imp.markers {
        t.markers.push(Marker { frame: to(*f), name: name.clone(), note: String::new(), color: ClipColor::Blue, duration: 0 });
    }
    t.sort_clips();
    (id, used, missing)
}
pub fn find_media<'a>(p: &'a Project, c: &ImpClip) -> Option<&'a MediaItem> {
    let stem = |s: &str| std::path::Path::new(s).file_stem().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    p.media
        .iter()
        .find(|m| !c.path.is_empty() && m.path.eq_ignore_ascii_case(&c.path))
        .or_else(|| p.media.iter().find(|m| !c.name.is_empty() && m.name.eq_ignore_ascii_case(&c.name)))
        .or_else(|| p.media.iter().find(|m| !c.name.is_empty() && !m.path.is_empty() && stem(&m.path) == stem(&c.name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> Project {
        let mut p = Project::new("P");
        for (n, path) in [("Größe & Maß.mov", "C:\\Dreh 1\\Größe & Maß.mov"), ("b.wav", "\\\\nas\\ton\\b.wav")] {
            let mut m = MediaItem::blank(n, MediaKind::Video);
            m.id = p.id();
            m.path = path.into();
            m.duration = 100.0;
            m.has_audio = true;
            m.has_video = n.ends_with("mov");
            p.media.push(m);
        }
        let (a, b) = (p.media[0].clone(), p.media[1].clone());
        let mut c1 = crate::edit_ops::new_clip(&mut p, &a, 10, 50, 4.0);
        c1.speed = 2.0;
        let mut c2 = crate::edit_ops::new_clip(&mut p, &a, 60, 40, 20.0);
        c2.transition_in = Some(Transition { kind: TransitionKind::CrossDissolve, frames: 12 });
        c2.enabled = false;
        let c3 = crate::edit_ops::new_clip(&mut p, &b, 0, 100, 1.0);
        let t = p.timeline_mut().unwrap();
        t.video[0].clips = vec![c1, c2];
        t.audio[1].clips = vec![c3];
        t.markers.push(Marker { frame: 33, name: "Hier <1>".into(), note: String::new(), color: ClipColor::Blue, duration: 0 });
        p
    }
    fn same(p: &Project, id: Id) {
        let (a, b) = (p.timeline().unwrap(), p.timelines.iter().find(|t| t.id == id).unwrap());
        let sig = |t: &Timeline| {
            t.video
                .iter()
                .chain(&t.audio)
                .map(|t| t.clips.iter().map(|c| (c.media, c.start, c.duration, (c.source_in * 100.0).round() as i64, (c.speed * 100.0).round() as i64, c.enabled, c.transition_in.as_ref().map(|t| t.frames))).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        assert_eq!(sig(a), sig(b));
        assert_eq!(b.markers.len(), 1);
        assert_eq!((b.markers[0].frame, b.markers[0].name.as_str()), (33, "Hier <1>"));
    }
    #[test]
    fn otio_round_trip() {
        let mut p = project();
        let s = to_otio(&p, p.timeline().unwrap());
        let i = from_otio(&s).unwrap();
        assert_eq!(i.clips[0].path, "C:\\Dreh 1\\Größe & Maß.mov");
        assert_eq!(i.clips[2].path.to_lowercase(), "\\\\nas\\ton\\b.wav");
        let (id, n, miss) = build(&mut p, &i, vec![]);
        assert_eq!((n, miss.len()), (3, 0));
        same(&p, id);
    }
    #[test]
    fn fcp7_round_trip() {
        let mut p = project();
        let s = to_fcp7(&p, p.timeline().unwrap());
        let i = from_fcp7(&s).unwrap();
        let (id, n, miss) = build(&mut p, &i, vec![]);
        assert_eq!((n, miss.len()), (3, 0));
        same(&p, id);
    }
    #[test]
    fn premiere_style_transitions() {
        // clips next to a transition have -1 as start/end
        let clip = |s: i64, e: i64, i: i64, o: i64| format!("<clipitem id='c'><name>x</name><rate><timebase>25</timebase><ntsc>FALSE</ntsc></rate><start>{s}</start><end>{e}</end><in>{i}</in><out>{o}</out></clipitem>");
        let x = format!(
            "<xmeml><sequence><name>S</name><rate><timebase>25</timebase><ntsc>FALSE</ntsc></rate><media><video><track>{}<transitionitem><start>90</start><end>110</end><alignment>center</alignment></transitionitem>{}</track></video></media></sequence></xmeml>",
            clip(0, -1, 0, 110),
            clip(-1, 200, 40, 150)
        );
        let i = from_fcp7(&x).unwrap();
        assert_eq!((i.clips[0].start, i.clips[0].dur), (0, 100));
        assert_eq!((i.clips[1].start, i.clips[1].dur, i.clips[1].fade), (100, 100, 20));
        assert!((i.clips[1].src_in - 2.0).abs() < 1e-6);
    }
    #[test]
    fn broken_files_give_a_message() {
        for t in ["", "<a>", "<a></b>", "<xmeml><sequence", "{}", "[1,2]", "<fcpxml version=\"1.9\"></fcpxml>"] {
            assert!(from_fcp7(t).is_err(), "{t}");
            assert!(from_otio(t).is_err(), "{t}");
        }
    }
}
