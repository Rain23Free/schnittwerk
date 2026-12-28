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
