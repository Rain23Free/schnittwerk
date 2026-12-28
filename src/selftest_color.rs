//! RAW and HDR from the file to the export
use crate::media::ffmpeg_cmd;
use crate::model::*;
use crate::render::{ExportSources, RenderOpts, Renderer};

fn dir(n: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("schnittwerk_{n}_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn grey(p: &mut Project, v: u8) {
    let mut m = MediaItem::blank("Farbe", MediaKind::Generator);
    m.id = p.id();
    m.generator = Some(GeneratorKind::SolidColor);
    m.has_video = true;
    p.media.push(m.clone());
    let mut c = crate::edit_ops::new_clip(p, &m, 0, 10, 0.0);
    c.generator.get_or_insert_with(Default::default).color_a = [v; 3];
    p.timeline_mut().unwrap().video[0].clips.push(c);
}

#[test]
fn raw_recording_is_one_clip_with_every_picture() {
    let d = dir("raw");
    for i in 0..6 {
        let b = crate::dng::tests::build(64, 48, 12, i % 2 == 0, false, false, Some(24.0), |_, _| [0.1 + 0.1 * i as f64; 3]);
        std::fs::write(d.join(format!("A001_C002_{:06}.dng", i + 1)), b).unwrap();
    }
    let first = d.join("A001_C002_000001.dng");
    let mut m = crate::media::probe(&first.to_string_lossy()).unwrap();
    assert_eq!((m.kind, m.width, m.height, m.fps, (m.duration * 24.0).round() as i64, m.name.as_str()), (MediaKind::Video, 64, 48, 24.0, 6, "A001_C002"));
    let mut p = Project::new("R");
    p.settings.fps = 24.0;
    m.id = p.id();
    p.media.push(m.clone());
    let c = crate::edit_ops::new_clip(&mut p, &m, 0, 6, 0.0);
    p.timeline_mut().unwrap().video[0].clips.push(c);
    let look = |p: &Project| {
        let r = Renderer::new(p, 64, 48, RenderOpts::default());
        let mut s = ExportSources::new(64, 48);
        [0i64, 1, 5, 3, 4].map(|f| r.render(p.timeline().unwrap(), f, &mut s).px[64 * 24 + 32][1])
    };
    let a = look(&p);
    assert!(a[0] < a[1] && a[1] < a[3] && a[3] < a[4] && a[4] < a[2], "{a:?}");
    // brighter developed: brighter film
    p.media[0].ext.raw.as_mut().unwrap().exposure = 1.0;
    let b = look(&p);
    assert!(b[1] > a[1] + 0.05, "{a:?} {b:?}");
    // of all files only the first is imported
    let all: std::collections::HashSet<_> = crate::dng::sequence(&first.to_string_lossy()).into_iter().collect();
    assert_eq!(all.iter().filter(|f| !crate::dng::is_follower(f, &all)).count(), 1);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn hdr_film_has_the_right_brightness_and_says_what_it_is() {
    crate::gpu::wait_ready();
    let mut p = Project::new("H");
    grey(&mut p, 255);
    (p.settings.width, p.settings.height) = (640, 360);
    p.settings.timeline_colorspace = TL_SPACES[1].into();
    // white of ordinary pictures = 203 nits = 0.581 in PQ; the card and the processor agree
    for (w, h) in [(640, 360), (160, 90)] {
        let i = Renderer::new(&p, w, h, RenderOpts::default()).render(p.timeline().unwrap(), 0, &mut ExportSources::new(w, h));
        let v = i.px[w * h / 2 + w / 2];
        assert!((v[0] - 0.5807).abs() < 0.003 && (v[2] - 0.5807).abs() < 0.003, "{w}: {v:?}");
        let b = Renderer::new(&p, w, h, RenderOpts { sdr: true, ..Default::default() }).render_bytes(p.timeline().unwrap(), 0, &mut ExportSources::new(w, h), false);
        assert!(b[0] >= 238, "SDR-Weiss: {}", b[0]);
    }
    // camera material keeps more than the white of ordinary pictures, and stays below the peak
    let t = crate::colorspace::Transform::to_hdr(1, 1, 1000.0).unwrap();
    let (grey, sun) = (t.apply([crate::colorspace::encode(4, 0.18); 3])[1], t.apply([1.0; 3])[1]);
    let nits = |v| crate::colorspace::decode(11, v) * 100.0;
    assert!((nits(grey) - 28.8).abs() < 1.0 && nits(sun) > 900.0 && nits(sun) <= 1001.0, "{} {}", nits(grey), nits(sun));
    let d = dir("hdr");
    for (fmt, name, space, want_md) in [(RenderFormat::Mp4H265Ten, "a", 1, true), (RenderFormat::MkvAv1, "b", 1, true), (RenderFormat::MovProRes, "c", 1, false), (RenderFormat::Mp4H265Ten, "d", 2, false), (RenderFormat::Mp4H264, "e", 1, false)] {
        p.settings.timeline_colorspace = TL_SPACES[space].into();
        let mut s = p.render.clone();
        (s.format, s.width, s.height, s.export_audio, s.file_name, s.location, s.hardware) = (fmt, 640, 360, false, name.into(), d.to_string_lossy().to_string(), true);
        let job = RenderJob { id: 1, timeline: p.current_timeline, settings: s, status: JobStatus::Queued, progress: 0.0, message: String::new(), output: String::new() };
        let j = crate::export::start_job(p.clone(), job, crate::media::AudioCache::new());
        let out = loop {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let g = j.progress.lock().unwrap();
            if g.done {
                assert!(g.error.is_none(), "{name}: {:?}", g.error);
                break g.output.clone();
            }
        };
        let o = ffmpeg_cmd("ffprobe").args(["-v", "error", "-select_streams", "v:0", "-show_streams", "-show_frames", "-read_intervals", "%+#1", "-of", "json", &out]).output().unwrap();
        let j: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        let st = &j["streams"][0];
        let want = match (fmt, space) {
            (RenderFormat::Mp4H264, _) => ("bt709", "bt709", "bt709"),
            (_, 1) => ("smpte2084", "bt2020", "bt2020nc"),
            _ => ("arib-std-b67", "bt2020", "bt2020nc"),
        };
        assert_eq!((st["color_transfer"].as_str().unwrap_or(""), st["color_primaries"].as_str().unwrap_or(""), st["color_space"].as_str().unwrap_or("")), want, "{name}");
        let all = j.to_string();
        assert_eq!(all.contains("Mastering display metadata") && all.contains("Content light level"), want_md, "{name}: {all}");
        if name == "a" {
            assert!(all.contains("\"max_content\":1000") && all.contains("\"max_luminance\":\"10000000/10000\""), "{all}");
            let r = ffmpeg_cmd("ffmpeg").args(["-v", "error", "-i", &out, "-frames:v", "1", "-pix_fmt", "yuv420p10le", "-f", "rawvideo", "-"]).output().unwrap().stdout;
            let y = u16::from_le_bytes([r[640 * 180 * 2 + 640], r[640 * 180 * 2 + 641]]);
            assert!((y as f32 - (64.0 + 876.0 * 0.5807)).abs() < 4.0, "Helligkeit im Film: {y}");
        }
    }
    let _ = std::fs::remove_dir_all(d);
}

/// a clicked object: computed, only it is graded, the film can only be made with a complete mask
#[test]
fn ai_mask_limits_the_grade_and_the_export_checks_it() {
    let d = dir("ki");
    let f = d.join("ball.mp4");
    // a red square moves to the right over grey
    let o = ffmpeg_cmd("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=0x707070:s=640x360:r=25:d=2", "-f", "lavfi", "-i", "color=0xc02020:s=120x120:r=25:d=2", "-filter_complex", "overlay=x=60+t*150:y=120", "-c:v", "libx264", "-qp", "12"]).arg(&f).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let mut p = Project::new("K");
    (p.settings.width, p.settings.height, p.settings.fps) = (640, 360, 25.0);
    let mut m = crate::media::probe(&f.to_string_lossy()).unwrap();
    m.id = p.id();
    p.media.push(m.clone());
    let mut c = crate::edit_ops::new_clip(&mut p, &m, 0, 40, 0.0);
    let cid = c.id;
    c.source_in = 5.0 / 25.0;
    c.grade.nodes[0].saturation = 0.0;
    // clicked in the middle of the clip: it is followed in both directions
    let k = 25i64;
    c.grade.nodes[0].x.ai = AiMask { enabled: true, kind: 1, points: vec![AiPoint { frame: k, x: (60.0 + 150.0 * k as f32 / 25.0 + 60.0) / 640.0, y: 0.5, add: true }], ..Default::default() };
    p.timeline_mut().unwrap().video[0].clips.push(c);
    let look = |p: &Project, f: i64| {
        let i = Renderer::new(p, 640, 360, RenderOpts::default()).render(p.timeline().unwrap(), f, &mut ExportSources::new(640, 360));
        let x = 60.0 + 150.0 * (f + 5) as f32 / 25.0;
        let q = i.px[180 * 640 + x as usize + 60];
        q[0] - q[1]
    };
    assert!(look(&p, 0) > 0.4, "ohne berechnete Maske bleibt alles, wie es war");
    let render = |p: &Project| {
        let mut s = p.render.clone();
        (s.width, s.height, s.export_audio, s.file_name, s.location) = (640, 360, false, "x".into(), d.to_string_lossy().to_string());
        let j = crate::export::start_job(p.clone(), RenderJob { id: 1, timeline: p.current_timeline, settings: s, status: JobStatus::Queued, progress: 0.0, message: String::new(), output: String::new() }, crate::media::AudioCache::new());
        loop {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let g = j.progress.lock().unwrap();
            if g.done {
                break g.error.clone();
            }
        }
    };
    assert!(render(&p).is_some_and(|e| e.contains("KI-Maske")));
    let a = p.timeline().unwrap().clip(cid).unwrap().grade.nodes[0].x.ai.clone();
    let steps = std::cell::Cell::new(0);
    let file = crate::ai_mask::compute(&p, cid, &a, &|_, _| steps.set(steps.get() + 1), &|| false).unwrap();
    assert_eq!(steps.get(), 40);
    let n = &mut p.timeline_mut().unwrap().clip_mut(cid).unwrap().grade.nodes[0];
    (n.x.ai.file, n.x.ai.of) = (file.clone(), m.id);
    for f in [0, 12, 20, 39] {
        assert!(look(&p, f).abs() < 0.03, "Bild {f}: Ball noch farbig {}", look(&p, f));
    }
    // the other way round: only the rest is grey
    p.timeline_mut().unwrap().clip_mut(cid).unwrap().grade.nodes[0].x.ai.invert = true;
    assert!(look(&p, 12) > 0.4);
    assert_eq!(render(&p), None);
    let stop = crate::ai_mask::compute(&p, cid, &a, &|_, _| {}, &|| true);
    assert_eq!(stop, Err(String::new()));
    // people: runs on any picture, here nobody is found
    let who = crate::ai_mask::compute(&p, cid, &AiMask { enabled: true, ..Default::default() }, &|_, _| {}, &|| false).unwrap();
    let l = crate::ai_mask::live(&AiMask { file: who.clone(), of: 5, enabled: true, ..Default::default() }, 5, 20);
    let v = l.0.unwrap();
    assert!(v.v.iter().sum::<f32>() / (v.v.len() as f32) < 0.5);
    for f in [file, who] {
        let _ = std::fs::remove_file(crate::ai_mask::dir().join(f));
    }
    let _ = std::fs::remove_dir_all(d);
}
