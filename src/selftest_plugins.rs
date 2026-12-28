//! plugins from start to finish
use crate::model::*;

/// a real OpenFX plugin in its own process: film export, viewer, button, crash
#[test]
fn openfx_plugin_works_from_control_to_export() {
    let (Ok(dir), Ok(_)) = (std::env::var("SW_OFX_DIR"), std::env::var("SW_HOST_EXE")) else {
        println!("uebersprungen: SW_OFX_DIR und SW_HOST_EXE fehlen (tests/plugins/ofx_probe.c)");
        return;
    };
    let _ = dir;
    crate::ofx::scan(true, &|_, _| {}, &|| false).unwrap();
    let l = crate::ofx::list();
    let pl = l.iter().find(|p| p.label == "Probe").expect("Probe-Plugin nicht gefunden");
    let mut p = Project::new("O");
    let mut m = MediaItem::blank("Farbe", MediaKind::Generator);
    m.id = p.id();
    m.generator = Some(GeneratorKind::SolidColor);
    m.has_video = true;
    p.media.push(m.clone());
    let mut c = crate::edit_ops::new_clip(&mut p, &m, 0, 30, 0.0);
    c.generator.get_or_insert_with(Default::default).color_a = [100, 100, 100];
    let mut fx = Fx::plugin(pl);
    fx.ofx.as_mut().unwrap().vals.insert("gain".into(), serde_json::json!([2.0, 1.0, 0.5]));
    c.fx.push(fx);
    let id = c.id;
    p.timeline_mut().unwrap().video[0].clips.push(c);
    // saving and loading keeps the plugin
    p = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    let mid = |i: &crate::imgops::Img| i.px[i.w * (i.h / 2) + i.w / 2];
    let near = |a: [f32; 4], b: [f32; 3]| (0..3).all(|k| (a[k] * 255.0 - b[k]).abs() < 1.0);
    let render = |p: &Project, live: bool| {
        let r = crate::render::Renderer::new(p, 320, 180, crate::render::RenderOpts { live, ..Default::default() });
        let mut s = crate::render::ExportSources::new(320, 180);
        r.render(p.timeline().unwrap(), 5, &mut s)
    };
    let a = mid(&render(&p, false));
    assert!(near(a, [200.0, 100.0, 50.0]), "Export: {a:?} {:?}", crate::ofx::take_errors());
    // half strength
    p.timeline_mut().unwrap().video[0].clips[0].fx[0].amount = 0.5;
    let a = mid(&render(&p, false));
    assert!(near(a, [150.0, 100.0, 75.0]), "halb: {a:?}");
    p.timeline_mut().unwrap().video[0].clips[0].fx[0].amount = 1.0;
    // viewer: may need several looks, but gets there
    let t = std::time::Instant::now();
    loop {
        let a = mid(&render(&p, true));
        if near(a, [200.0, 100.0, 50.0]) {
            break;
        }
        assert!(t.elapsed().as_secs() < 30, "Vorschau bleibt ohne Effekt: {a:?}");
    }
    // a button of the plugin changes other controls
    let o = p.timeline().unwrap().video[0].clips[0].fx[0].ofx.clone().unwrap();
    let key = crate::ofx::place_key(id, 0, &o);
    crate::ofx::edit(&o, crate::ofx::Shot { key, time: 5, len: 30, fps: 25.0, scale: 1.0 }, (320.0, 180.0), serde_json::json!({}), "half");
    let t = std::time::Instant::now();
    let v = loop {
        if let Some(e) = crate::ofx::take_edits().pop() {
            break e;
        }
        assert!(t.elapsed().as_secs() < 30, "keine Antwort auf die Taste");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!((v.0, &v.1["gain"]), (key, &serde_json::json!([0.25, 0.5, 0.75])));
    assert!(crate::ofx::params(key).unwrap().iter().any(|p| p.name == "half" && p.ty == "PushButton"));
    // a button that looks at the picture sees the one from the viewer
    crate::ofx::edit(&o, crate::ofx::Shot { key, time: 5, len: 30, fps: 25.0, scale: 1.0 }, (320.0, 180.0), serde_json::json!({}), "look");
    let t = std::time::Instant::now();
    let v = loop {
        if let Some(e) = crate::ofx::take_edits().pop() {
            break e;
        }
        assert!(t.elapsed().as_secs() < 30, "keine Antwort auf die Taste");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!((v.1["master"][0].as_f64().unwrap() - 100.0 / 255.0).abs() < 0.002, "{v:?}");
    // a crash of the plugin: the editor lives and says so
    let mode = crate::ofx::params(key).unwrap().iter().find(|p| p.name == "mode").and_then(|p| p.choices.iter().position(|c| c == "Absturz")).unwrap();
    p.timeline_mut().unwrap().video[0].clips[0].fx[0].ofx.as_mut().unwrap().vals.insert("mode".into(), serde_json::json!([mode]));
    let a = mid(&render(&p, false));
    assert!(near(a, [100.0, 100.0, 100.0]), "nach Absturz: {a:?}");
    let e = crate::ofx::take_errors();
    assert!(e.iter().any(|e| e.contains("abgestürzt")), "{e:?}");
    // and works again with other settings
    p.timeline_mut().unwrap().video[0].clips[0].fx[0].ofx.as_mut().unwrap().vals.remove("mode");
    let a = mid(&render(&p, false));
    assert!(near(a, [200.0, 100.0, 50.0]), "nach Neustart: {a:?}");
    // a missing plugin is named
    p.timeline_mut().unwrap().video[0].clips[0].fx[0].ofx.as_mut().unwrap().file = "C:/gibt/es/nicht.ofx.bundle".into();
    render(&p, false);
    assert!(crate::ofx::take_errors().iter().any(|e| e.contains("nicht installiert")));
    crate::ofx::close_all();
}

/// sound effects: heard in the mix, late effects do not shift the sound, a broken one stops the export
#[test]
fn vst_effects_reach_the_exported_sound() {
    use crate::media::{make_audio_buf, AudioCache, SR};
    let mut p = Project::new("V");
    let mut m = MediaItem::blank("ton.wav", MediaKind::Audio);
    m.id = p.id();
    m.path = "vst-test-ton".into();
    m.duration = 2.0;
    m.has_audio = true;
    p.media.push(m.clone());
    // one loud sample per tenth of a second shows shifts
    let n = SR as usize * 2;
    let s: Vec<i16> = (0..n * 2).map(|i| if (i / 2) % 4800 == 100 { 16000 } else { 0 }).collect();
    let cache = AudioCache::new();
    cache.insert(m.id, make_audio_buf(s));
    let c = crate::edit_ops::new_clip(&mut p, &m, 0, 50, 0.0);
    let t = p.timeline_mut().unwrap();
    t.audio[0].clips.push(c);
    let mut c2 = t.audio[0].clips[0].clone();
    c2.id += 1000;
    t.audio[1].clips.push(c2);
    let mix = |p: &Project| crate::audio::mix_offline(p, p.timeline().unwrap(), &cache, 0, 25, &|| false);
    let dry = mix(&p);
    assert_eq!(dry.len(), SR as usize * 2);
    assert!((dry[200] - 32000).abs() < 40, "{}", dry[200]);
    // half as loud on the first track (the test effect says it needs 64 samples, but does not delay)
    p.timeline_mut().unwrap().audio[0].ext.fx.vst.push(crate::vst::VstCfg { uid: 1, file: "Testeffekt".into(), name: "Test".into(), ..Default::default() });
    let wet = mix(&p);
    assert_eq!(wet.len(), dry.len());
    assert!((wet[200] - 16000).abs() < 40, "ohne Verzug: {}", wet[200]);
    assert!((wet[72] - 8000).abs() < 40, "{}", wet[72]);
    assert!(crate::vst::take_errors().is_empty());
    // on the master: both tracks
    let v = std::mem::take(&mut p.timeline_mut().unwrap().audio[0].ext.fx.vst);
    p.timeline_mut().unwrap().ext.master_fx.vst = v;
    let wet = mix(&p);
    assert!((wet[72] - 16000).abs() < 40, "{}", wet[72]);
    // not startable: said, not hidden
    p.timeline_mut().unwrap().ext.master_fx.vst[0].file = "Testeffekt Lizenz".into();
    // the messages are one list for the whole process: a program of another test may have shown it first
    let seen = (0..8).any(|_| {
        mix(&p);
        crate::vst::take_errors().iter().any(|e| e.contains("Lizenz"))
    });
    assert!(seen);
}

/// every installed plugin with a real picture (SW_PICTURE): does it start, does each control do something?
/// Only for a computer on which nothing else uses these plugins at the same time.
#[test]
#[ignore]
fn survey_of_installed_plugins() {
    use serde_json::json;
    let f = crate::media::load_image(&std::env::var("SW_PICTURE").expect("SW_PICTURE"), 1280).unwrap();
    let img = crate::imgops::Img { w: f.w, h: f.h, px: f.rgba.chunks_exact(4).map(|p| [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0, 1.0]).collect() };
    let only = std::env::var("SW_ONLY").unwrap_or_default();
    crate::ofx::scan(true, &|_, t| println!("sucht: {t}"), &|| false).unwrap();
    for p in crate::ofx::list().iter().filter(|p| p.label != "Probe" && (only.is_empty() || p.file.contains(&only))) {
        println!("== {} · CUDA {} · CPU {} · Nachbarbilder {} {}", p.label, p.cuda, p.cpu, p.temporal, p.error);
        if !p.error.is_empty() {
            continue;
        }
        let mut o = crate::ofx::OfxFx { file: p.file.clone(), id: p.id.clone(), label: p.label.clone(), ..Default::default() };
        let mut key = 1000;
        let begin = std::time::Instant::now();
        let mut run = |o: &crate::ofx::OfxFx| {
            key += 1;
            let t = std::time::Instant::now();
            let s = crate::ofx::Shot { key, time: 5, len: 50, fps: 25.0, scale: 1.0 };
            let r = crate::ofx::apply(o, &s, &img, &mut |_| crate::imgops::Img { w: img.w, h: img.h, px: img.px.clone() });
            (r, t.elapsed().as_millis(), key)
        };
        let far = |a: &crate::imgops::Img, b: &crate::imgops::Img| a.px.iter().zip(&b.px).map(|(a, b)| (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f32::max)).fold(0.0, f32::max);
        let (Some(a), ms, k) = run(&o) else {
            println!("   FEHLER {:?}", crate::ofx::take_errors());
            continue;
        };
        println!("   Grundstellung: Änderung {:.3} · {ms} ms", far(&a, &img));
        if let (Some(b), ms, _) = run(&o) {
            println!("   noch einmal: Unterschied {:.4} · {ms} ms", far(&a, &b));
        }
        let list = crate::ofx::params(k).unwrap();
        let (mut good, mut still) = (vec![], vec![]);
        for q in list.iter().filter(|q| !q.secret && q.enabled) {
            if begin.elapsed().as_secs() > 25 {
                println!("   (Zeit um)");
                break;
            }
            let v = match (q.ty.as_str(), &q.value) {
                ("Boolean", v) => json!([1 - v[0].as_i64().unwrap_or(0)]),
                ("Choice", v) if q.choices.len() > 1 => json!([(v[0].as_i64().unwrap_or(0) + 1) % q.choices.len() as i64]),
                ("Double" | "Integer", v) => {
                    let (lo, hi, at) = (q.dmin.first().copied().unwrap_or(0.0), q.dmax.first().copied().unwrap_or(1.0), v[0].as_f64().unwrap_or(0.0));
                    let n = if hi - at > at - lo { at + (hi - at) * 0.7 } else { at - (at - lo) * 0.7 };
                    json!([if q.ty == "Integer" { n.round() } else { n }])
                }
                _ => continue,
            };
            o.vals = [(q.name.clone(), v)].into();
            match run(&o).0 {
                Some(b) if far(&a, &b) > 0.002 => good.push(q.label.clone()),
                Some(_) => still.push(q.label.clone()),
                None => println!("   FEHLER bei „{}“: {:?}", q.label, crate::ofx::take_errors()),
            }
        }
        // measuring at the press of a button
        o.vals.clear();
        for q in list.iter().filter(|q| q.ty == "PushButton" && !q.secret && q.enabled) {
            let l = q.label.to_lowercase();
            if !(l.contains("mess") || l.contains("analys") || l.contains("automat") || l.contains("diese")) || begin.elapsed().as_secs() > 60 {
                println!("   Taste (nicht gedrückt): {}", q.label);
                continue;
            }
            // as in the program: the picture is on show when the button is pressed
            let s = crate::ofx::Shot { key: 5000 + k, time: 5, len: 50, fps: 25.0, scale: 1.0 };
            let t = std::time::Instant::now();
            while !crate::ofx::apply_live(&o, &s, &img, false, &mut |_| crate::imgops::Img { w: img.w, h: img.h, px: img.px.clone() }).1 && t.elapsed().as_secs() < 20 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let k = s.key;
            crate::ofx::edit(&o, crate::ofx::Shot { key: k, time: 5, len: 50, fps: 25.0, scale: 1.0 }, (img.w as f64, img.h as f64), json!({}), &q.name);
            let t = std::time::Instant::now();
            while crate::ofx::editing() && t.elapsed().as_secs() < 20 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let new = crate::ofx::take_edits().pop().map(|e| e.1).unwrap_or_default();
            let x = crate::ofx::OfxFx { vals: new.clone(), ..o.clone() };
            let d = run(&x).0.map(|b| far(&a, &b));
            println!("   Taste „{}“: {} ms, stellt {} Werte, Bild {d:?} {:?} {:?}", q.label, t.elapsed().as_millis(), new.len(), new.iter().take(8).collect::<Vec<_>>(), (crate::ofx::take_errors(), crate::ofx::take_news()));
        }
        println!("   wirken: {}\n   ohne Wirkung bei sonst Grundstellung: {}", good.join(", "), still.join(", "));
        crate::ofx::close_all();
    }
}
#[test]
#[ignore]
fn example_picture() {
    let p = crate::braw::tests::example().unwrap();
    let mut m = crate::media::probe(&p).unwrap();
    let mut pr = Project::new("x");
    m.id = pr.id();
    pr.media.push(m.clone());
    let c = crate::edit_ops::new_clip(&mut pr, &m, 0, 2, 0.0);
    pr.timeline_mut().unwrap().video[0].clips.push(c);
    let b = crate::render::Renderer::new(&pr, 1920, 1080, Default::default()).render_bytes(pr.timeline().unwrap(), 1, &mut crate::render::ExportSources::new(1920, 1080), false);
    image::save_buffer(std::env::var("SW_PICTURE").unwrap(), &b, 1920, 1080, image::ColorType::Rgba8).unwrap();
}

/// person masks on real films (SW_FILMS = folder): pictures to look at and how calm the edge is
#[test]
#[ignore]
fn person_masks_on_films() {
    let dir = std::path::PathBuf::from(std::env::var("SW_FILMS").expect("SW_FILMS"));
    let mut l: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "mp4")).collect();
    l.sort();
    for f in l {
        let mut m = crate::media::probe(&f.to_string_lossy()).unwrap();
        let mut p = Project::new("x");
        (p.settings.width, p.settings.height, p.settings.fps) = (m.width, m.height, m.fps);
        m.id = p.id();
        p.media.push(m.clone());
        let n = (m.duration * m.fps) as i64 - 1;
        let c = crate::edit_ops::new_clip(&mut p, &m, 0, n, 0.0);
        let id = c.id;
        p.timeline_mut().unwrap().video[0].clips.push(c);
        let mut a = AiMask { enabled: true, of: m.id, ..Default::default() };
        let t = std::time::Instant::now();
        a.file = crate::ai_mask::compute(&p, id, &a, &|_, _| {}, &|| false).unwrap();
        let ms = t.elapsed().as_millis() as i64 / n;
        let look = |k: i64| crate::ai_mask::live(&a, m.id, k).0.unwrap();
        let mut dec = crate::media::StreamDecoder::new(crate::media::DecodeSpec::new(&m, m.width as usize, m.height as usize));
        let (mut wobble, mut moved, mut area) = (0.0, 0.0, 0.0);
        let mut old: Option<(std::sync::Arc<MaskPic>, std::sync::Arc<crate::media::Frame>)> = None;
        for k in 0..n {
            let (q, i) = (look(k), dec.frame_at((k as f64 + 0.5) / m.fps).unwrap());
            area += q.v.iter().sum::<f32>() / q.v.len() as f32 / n as f32;
            if let Some((q0, i0)) = &old {
                wobble += q.v.iter().zip(&q0.v).map(|(a, b)| (a - b).abs()).sum::<f32>() / q.v.len() as f32 / n as f32;
                moved += i.rgba.iter().zip(&i0.rgba).step_by(41).map(|(a, b)| (*a as f32 - *b as f32).abs() / 255.0).sum::<f32>() / (i.rgba.len() / 41) as f32 / n as f32;
            }
            if k == 5 || k == n - 5 {
                let mut o = i.rgba.clone();
                for y in 0..i.h {
                    for x in 0..i.w {
                        let v = q.v[(y * q.h / i.h) * q.w + x * q.w / i.w];
                        let z = &mut o[(y * i.w + x) * 4..][..3];
                        // outside the mask: dark blue
                        for (c, z) in z.iter_mut().enumerate() {
                            *z = (*z as f32 * (0.25 + 0.75 * v) + if c == 2 { 70.0 * (1.0 - v) } else { 0.0 }).min(255.0) as u8;
                        }
                    }
                }
                image::save_buffer(dir.join(format!("{}_{}.png", f.file_stem().unwrap().to_string_lossy(), if k == 5 { "a" } else { "b" })), &o, i.w as u32, i.h as u32, image::ColorType::Rgba8).unwrap();
            }
            old = Some((q, i));
        }
        println!("{}: {ms} ms je Bild, Fläche {:.3}, Maske ändert sich je Bild um {:.5}, Bild um {:.5}", f.file_stem().unwrap().to_string_lossy(), area, wobble, moved);
        let _ = std::fs::remove_file(crate::ai_mask::dir().join(&a.file));
    }
}
