//! Timeline editing operations on the model.
use crate::model::*;
use std::collections::HashSet;

pub fn trim_head(c: &mut Clip, d: i64, fps: f64) {
    let d = d.min(c.duration - 1);
    if !c.reverse && !c.freeze {
        c.source_in += c.src_offset(d as f64, fps);
    }
    c.start += d;
    c.duration -= d;
    c.fade_in = c.fade_in.min(c.duration);
    c.shift_keys(d);
}

pub fn trim_tail(c: &mut Clip, d: i64, fps: f64) {
    let d = d.min(c.duration - 1);
    if c.reverse && !c.freeze {
        c.source_in += c.source_len(fps) - c.src_offset((c.duration - d) as f64, fps);
    }
    c.duration -= d;
    c.fade_out = c.fade_out.min(c.duration);
}

/// Remove material in [a,b) from a track (except listed clip ids)
pub fn clear_range(track: &mut Track, a: i64, b: i64, fps: f64, ids: &mut dyn FnMut() -> Id, except: &HashSet<Id>) {
    if b <= a {
        return;
    }
    let mut out = Vec::with_capacity(track.clips.len() + 1);
    for mut c in track.clips.drain(..) {
        if except.contains(&c.id) || c.end() <= a || c.start >= b {
            out.push(c);
            continue;
        }
        if c.start >= a && c.end() <= b {
            continue; // fully covered
        }
        if c.start < a && c.end() > b {
            let mut right = c.clone();
            right.id = ids();
            let d = b - right.start;
            trim_head(&mut right, d, fps);
            right.transition_in = None;
            let tail = c.end() - a;
            trim_tail(&mut c, tail, fps);
            c.transition_out = None;
            out.push(c);
            out.push(right);
            continue;
        }
        if c.start < a {
            let tail = c.end() - a;
            trim_tail(&mut c, tail, fps);
            c.transition_out = None;
        } else {
            let head = b - c.start;
            trim_head(&mut c, head, fps);
            c.transition_in = None;
        }
        out.push(c);
    }
    out.sort_by_key(|c| c.start);
    track.clips = out;
}

/// Split clip on track at frame f; returns new right clip id
pub fn split_clip(track: &mut Track, clip_id: Id, f: i64, fps: f64, new_id: Id) -> Option<Id> {
    let i = track.clips.iter().position(|c| c.id == clip_id)?;
    let c = &track.clips[i];
    if f <= c.start || f >= c.end() {
        return None;
    }
    let mut right = c.clone();
    right.id = new_id;
    trim_head(&mut right, f - c.start, fps);
    right.transition_in = None;
    right.fade_in = 0;
    let left = &mut track.clips[i];
    let tail = left.end() - f;
    trim_tail(left, tail, fps);
    left.transition_out = None;
    left.fade_out = 0;
    track.clips.insert(i + 1, right);
    Some(new_id)
}

/// Split all clips under frame f on unlocked tracks (or only `only` ids if given)
pub fn split_at(tl: &mut Timeline, f: i64, fps: f64, ids: &mut dyn FnMut() -> Id, only: Option<&HashSet<Id>>) -> usize {
    let mut n = 0;
    let mut link_map: std::collections::HashMap<Id, Id> = Default::default();
    let mut pending_links: Vec<(TrackKind, usize, Id, Option<Id>)> = vec![];
    for kind in [TrackKind::Video, TrackKind::Audio] {
        for ti in 0..tl.tracks(kind).len() {
            if tl.tracks(kind)[ti].locked {
                continue;
            }
            let targets: Vec<(Id, Option<Id>)> = tl.tracks(kind)[ti]
                .clips
                .iter()
                .filter(|c| f > c.start && f < c.end() && only.is_none_or(|o| o.contains(&c.id)))
                .map(|c| (c.id, c.link))
                .collect();
            for (cid, link) in targets {
                let nid = ids();
                if split_clip(&mut tl.tracks_mut(kind)[ti], cid, f, fps, nid).is_some() {
                    n += 1;
                    pending_links.push((kind, ti, nid, link));
                }
            }
        }
    }
    for (kind, ti, nid, link) in pending_links {
        if let Some(l) = link {
            let newl = *link_map.entry(l).or_insert_with(|| ids());
            if let Some(c) = tl.tracks_mut(kind)[ti].clips.iter_mut().find(|c| c.id == nid) {
                c.link = Some(newl);
            }
        }
    }
    n
}

/// Insert a gap of len frames at `at` on all unlocked tracks
pub fn insert_gap(tl: &mut Timeline, at: i64, len: i64, fps: f64, ids: &mut dyn FnMut() -> Id) {
    split_at(tl, at, fps, ids, None);
    for t in tl.video.iter_mut().chain(tl.audio.iter_mut()) {
        if t.locked {
            continue;
        }
        for c in t.clips.iter_mut() {
            if c.start >= at {
                c.start += len;
            }
        }
    }
    for m in tl.markers.iter_mut() {
        if m.frame >= at {
            m.frame += len;
        }
    }
}

/// Remove [a,b) from all unlocked tracks and pull later material left
pub fn ripple_remove(tl: &mut Timeline, a: i64, b: i64, fps: f64, ids: &mut dyn FnMut() -> Id) {
    let none = HashSet::new();
    for t in tl.video.iter_mut().chain(tl.audio.iter_mut()) {
        if t.locked {
            continue;
        }
        clear_range(t, a, b, fps, ids, &none);
        for c in t.clips.iter_mut() {
            if c.start >= b {
                c.start -= b - a;
            }
        }
    }
}

/// Delete clips by id; ripple pulls later clips left on the same tracks
pub fn delete_clips(tl: &mut Timeline, sel: &HashSet<Id>, ripple: bool) {
    for t in tl.video.iter_mut().chain(tl.audio.iter_mut()) {
        if t.locked {
            continue;
        }
        let mut removed: Vec<(i64, i64)> = t.clips.iter().filter(|c| sel.contains(&c.id)).map(|c| (c.start, c.duration)).collect();
        t.clips.retain(|c| !sel.contains(&c.id));
        if ripple {
            removed.sort_by_key(|r| -r.0);
            for (s, d) in removed {
                for c in t.clips.iter_mut() {
                    if c.start >= s + d {
                        c.start -= d;
                    }
                }
            }
        }
    }
}

/// Close all gaps on unlocked tracks
pub fn close_gaps(tl: &mut Timeline) {
    for t in tl.video.iter_mut().chain(tl.audio.iter_mut()) {
        if t.locked {
            continue;
        }
        t.clips.sort_by_key(|c| c.start);
        let mut pos = 0;
        for c in t.clips.iter_mut() {
            c.start = pos;
            pos = c.end();
        }
    }
}

/// Ripple-delete the gap at frame f on a track (if any)
pub fn delete_gap_at(tl: &mut Timeline, kind: TrackKind, ti: usize, f: i64) -> bool {
    let Some(t) = tl.tracks_mut(kind).get_mut(ti) else { return false };
    t.clips.sort_by_key(|c| c.start);
    let mut prev_end = 0;
    for i in 0..t.clips.len() {
        let s = t.clips[i].start;
        if f >= prev_end && f < s {
            let d = s - prev_end;
            for c in t.clips.iter_mut().skip(i) {
                c.start -= d;
            }
            return true;
        }
        prev_end = t.clips[i].end();
    }
    false
}

/// all edit points (clip starts/ends) sorted
pub fn edit_points(tl: &Timeline) -> Vec<i64> {
    let mut v: Vec<i64> = tl.all_clips().flat_map(|c| [c.start, c.end()]).collect();
    v.push(0);
    v.sort();
    v.dedup();
    v
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditMode {
    Insert,
    Overwrite,
    Replace,
    PlaceOnTop,
    Append,
    RippleOverwrite,
    FitToFill,
    SmartInsert,
    SourceOverwrite,
}

impl EditMode {
    pub fn name(self) -> &'static str {
        match self {
            EditMode::Insert => "Einschieben",
            EditMode::Overwrite => "Überschreiben",
            EditMode::Replace => "Austauschen",
            EditMode::PlaceOnTop => "Auf freie Spur darüber legen",
            EditMode::Append => "Hinten anhängen",
            EditMode::RippleOverwrite => "Überschreiben und nachrücken",
            EditMode::FitToFill => "Tempo an Lücke anpassen",
            EditMode::SmartInsert => "Am nächsten Schnitt einschieben",
            EditMode::SourceOverwrite => "Eine Spur höher ablegen",
        }
    }
}

pub fn new_clip(p: &mut Project, media: &MediaItem, start: i64, dur: i64, src_in: f64) -> Clip {
    let id = p.id();
    Clip {
        id,
        media: media.id,
        name: media.name.clone(),
        start,
        duration: dur.max(1),
        source_in: src_in,
        speed: 1.0,
        reverse: false,
        freeze: false,
        enabled: true,
        color: media.color,
        link: None,
        transform: Transform::default(),
        grade: Grade::default(),
        fx: vec![],
        comp: CompGraph::default(),
        transition_in: None,
        transition_out: None,
        volume_db: 0.0,
        pan: 0.0,
        fade_in: 0,
        fade_out: 0,
        title: media.title.map(|k| {
            let mut t = TitleSettings::default();
            match k {
                TitleKind::LowerThird => {
                    t.text = "Vorname Nachname\nFunktion".into();
                    t.size = 0.05;
                    t.bg_color = [20, 20, 30, 200];
                }
                TitleKind::Scroll => t.text = "Regie\nName\n\nKamera\nName\n\nSchnitt\nName".into(),
                TitleKind::Centered => {
                    t.text = "TITEL".into();
                    t.size = 0.12;
                    t.tracking = 0.1;
                }
                TitleKind::Text => {}
            }
            t
        }),
        generator: media.generator.map(|_| GeneratorSettings::default()),
        markers: vec![],
        flagged: false,
        keys: vec![],
        angle: 0,
        audio_channel: 0,
        ext: Default::default(),
    }
}

/// Source range of a media (in seconds), honouring its marks
pub fn source_range(m: &MediaItem, still_secs: f64) -> (f64, f64) {
    if m.is_still() {
        let len = match (m.mark_in, m.mark_out) {
            (Some(a), Some(b)) if b > a => b - a,
            _ => still_secs,
        };
        return (0.0, len);
    }
    let a = m.mark_in.unwrap_or(0.0).clamp(0.0, m.duration);
    let b = m.mark_out.unwrap_or(m.duration).clamp(a, m.duration.max(a));
    (a, if b - a < 0.04 { m.duration } else { b })
}

/// Perform an edit of `media` into the current timeline.
pub fn edit_media(p: &mut Project, media_id: Id, mode: EditMode, vt: usize, at: usize, playhead_override: Option<i64>) -> Result<Vec<Id>, String> {
    let fps = p.fps();
    let m = p.media(media_id).cloned().ok_or("Clip nicht gefunden")?;
    let (sa, sb) = source_range(&m, p.settings.default_still_secs);
    let mut dur = ((sb - sa) * fps).round() as i64;
    if dur < 1 {
        dur = 1;
    }
    let mut src_in = sa;
    let tl_id = p.current_timeline;
    let tl = p.timelines.iter().find(|t| t.id == tl_id).ok_or("Keine Timeline")?.clone();
    let ph = playhead_override.unwrap_or(tl.playhead);
    let mut start = ph;
    let mut speed = 1.0;
    let mut vt = vt.min(tl.video.len().saturating_sub(1));
    let at = at.min(tl.audio.len().saturating_sub(1));
    let has_v = m.has_video || m.is_still() || m.kind == MediaKind::Compound;
    let has_a = m.has_audio;
    match mode {
        EditMode::Append => start = tl.end(),
        EditMode::SmartInsert => {
            let pts = edit_points(&tl);
            start = pts.iter().cloned().min_by_key(|x| (x - ph).abs()).unwrap_or(ph);
        }
        EditMode::Replace | EditMode::RippleOverwrite => {
            let target = tl.video.get(vt).and_then(|t| t.clips.iter().find(|c| ph >= c.start && ph < c.end()).cloned());
            let target = target.or_else(|| tl.audio.get(at).and_then(|t| t.clips.iter().find(|c| ph >= c.start && ph < c.end()).cloned()));
            let Some(tc) = target else { return Err("Unter dem Playhead liegt kein Clip".into()) };
            start = tc.start;
            if mode == EditMode::Replace {
                // align source frame at playhead with source in point
                let off = (ph - tc.start) as f64 / fps;
                src_in = (sa - off).max(0.0);
                dur = tc.duration;
                if !m.is_still() {
                    dur = dur.min(((m.duration - src_in) * fps) as i64).max(1);
                }
            } else {
                let diff = dur - tc.duration;
                let mut idf = || 0;
                let _ = &mut idf;
                let tlm = p.timeline_mut().unwrap();
                // remove the old clip and its links, then ripple by the difference
                let mut sel = HashSet::new();
                sel.insert(tc.id);
                if let Some(l) = tc.link {
                    for c in tlm.all_clips() {
                        if c.link == Some(l) {
                            sel.insert(c.id);
                        }
                    }
                }
                delete_clips(tlm, &sel, false);
                for t in tlm.video.iter_mut().chain(tlm.audio.iter_mut()) {
                    if t.locked {
                        continue;
                    }
                    for c in t.clips.iter_mut() {
                        if c.start >= tc.end() {
                            c.start += diff;
                        }
                    }
                }
            }
        }
        EditMode::FitToFill => {
            let (Some(a), Some(b)) = (tl.mark_in, tl.mark_out) else {
                return Err("Für Einpassen bitte In- und Out-Punkt in der Timeline setzen".into());
            };
            if b <= a {
                return Err("Out-Punkt liegt vor dem In-Punkt".into());
            }
            start = a;
            let srcdur = sb - sa;
            let tdur = b - a;
            speed = srcdur * fps / tdur as f64;
            dur = tdur;
        }
        EditMode::PlaceOnTop | EditMode::SourceOverwrite => {
            // first video track above vt that is free in range, else add one
            let range = (start, start + dur);
            let mut found = None;
            let base = if mode == EditMode::SourceOverwrite { vt + 1 } else { 0 };
            for (i, t) in tl.video.iter().enumerate().skip(base) {
                if i < vt && mode == EditMode::PlaceOnTop {
                    continue;
                }
                let busy = t.clips.iter().any(|c| c.start < range.1 && c.end() > range.0);
                if !busy && !t.locked {
                    found = Some(i);
                    if mode == EditMode::PlaceOnTop && i == vt {
                        // place on top means above existing material
                        let below_busy = tl.video[i].clips.iter().any(|c| c.start < range.1 && c.end() > range.0);
                        if below_busy {
                            found = None;
                            continue;
                        }
                    }
                    break;
                }
            }
            if mode == EditMode::PlaceOnTop {
                // always above the highest busy track in range
                let top_busy = tl.video.iter().rposition(|t| t.clips.iter().any(|c| c.start < range.1 && c.end() > range.0));
                found = match top_busy {
                    Some(tb) if tb + 1 < tl.video.len() => Some(tb + 1),
                    Some(_) => None,
                    None => Some(vt),
                };
            }
            match found {
                Some(i) => vt = i,
                None => {
                    let id = p.id();
                    let tlm = p.timeline_mut().unwrap();
                    let n = tlm.video.len();
                    tlm.video.push(Track::new(id, TrackKind::Video, n));
                    vt = n;
                }
            }
        }
        _ => {}
    }
    let mut created = vec![];
    // make room
    {
        let mut next = p.next_id;
        let mut ids = || {
            next += 1;
            next
        };
        let tlm = p.timelines.iter_mut().find(|t| t.id == tl_id).unwrap();
        let none = HashSet::new();
        match mode {
            EditMode::Insert | EditMode::SmartInsert => insert_gap(tlm, start, dur, fps, &mut ids),
            EditMode::Overwrite | EditMode::Append | EditMode::Replace | EditMode::FitToFill | EditMode::PlaceOnTop | EditMode::SourceOverwrite | EditMode::RippleOverwrite => {
                if has_v {
                    if let Some(t) = tlm.video.get_mut(vt) {
                        clear_range(t, start, start + dur, fps, &mut ids, &none);
                    }
                }
                if has_a && mode != EditMode::PlaceOnTop && mode != EditMode::SourceOverwrite {
                    if let Some(t) = tlm.audio.get_mut(at) {
                        clear_range(t, start, start + dur, fps, &mut ids, &none);
                    }
                }
            }
        }
        p.next_id = next;
    }
    let link = if has_v && has_a { Some(p.id()) } else { None };
    let mut target_at = at;
    if has_v {
        let mut c = new_clip(p, &m, start, dur, src_in);
        c.speed = speed;
        c.link = link;
        created.push(c.id);
        let tlm = p.timeline_mut().unwrap();
        if tlm.video.is_empty() {
            return Err("Keine Videospur".into());
        }
        tlm.video[vt].clips.push(c);
    }
    if has_a {
        // for place-on-top: find a free audio track
        if mode == EditMode::PlaceOnTop || mode == EditMode::SourceOverwrite {
            let tlr = p.timeline().unwrap();
            let free = tlr.audio.iter().position(|t| !t.locked && !t.clips.iter().any(|c| c.start < start + dur && c.end() > start));
            match free {
                Some(i) => target_at = i,
                None => {
                    let id = p.id();
                    let tlm = p.timeline_mut().unwrap();
                    let n = tlm.audio.len();
                    tlm.audio.push(Track::new(id, TrackKind::Audio, n));
                    target_at = n;
                }
            }
        }
        let mut c = new_clip(p, &m, start, dur, src_in);
        c.speed = speed;
        c.link = link;
        created.push(c.id);
        let tlm = p.timeline_mut().unwrap();
        if tlm.audio.is_empty() {
            let id = tlm.id ^ 0x5151;
            tlm.audio.push(Track::new(id, TrackKind::Audio, 0));
        }
        let ti = target_at.min(tlm.audio.len() - 1);
        tlm.audio[ti].clips.push(c);
    }
    let tlm = p.timeline_mut().unwrap();
    tlm.sort_clips();
    tlm.playhead = start + dur;
    Ok(created)
}

/// Move clips by delta frames & track delta, overwriting what lies beneath.
pub fn commit_move(tl: &mut Timeline, moved: &HashSet<Id>, fps: f64, ids: &mut dyn FnMut() -> Id) {
    // collect moved clip ranges per track
    for kind in [TrackKind::Video, TrackKind::Audio] {
        for ti in 0..tl.tracks(kind).len() {
            let ranges: Vec<(i64, i64)> = tl.tracks(kind)[ti].clips.iter().filter(|c| moved.contains(&c.id)).map(|c| (c.start, c.end())).collect();
            for (a, b) in ranges {
                clear_range(&mut tl.tracks_mut(kind)[ti], a, b, fps, ids, moved);
            }
        }
    }
    tl.sort_clips();
}

/// Build an EDL (CMX 3600) of video track 1 + audio track 1
pub fn export_edl(p: &Project, tl: &Timeline) -> String {
    let fps = p.fps();
    let mut s = format!("TITLE: {}\nFCM: NON-DROP FRAME\n\n", tl.name);
    let mut n = 1;
    for t in tl.video.iter() {
        for c in &t.clips {
            let name = p.media(c.media).map(|m| m.name.clone()).unwrap_or_default();
            let src_a = (c.source_in * fps).round() as i64;
            let src_b = src_a + (c.source_len(fps) * fps).round() as i64;
            s += &format!(
                "{:03}  AX       V     C        {} {} {} {}\n{}* FROM CLIP NAME: {}\n\n",
                n,
                fmt_tc(src_a, fps),
                fmt_tc(src_b, fps),
                fmt_tc(c.start + tl.start_tc, fps),
                fmt_tc(c.end() + tl.start_tc, fps),
                if (c.speed - 1.0).abs() > 1e-6 { format!("M2   AX       {:05.1}                {}\n", c.speed * fps, fmt_tc(src_a, fps)) } else { String::new() },
                name
            );
            n += 1;
        }
    }
    for t in tl.audio.iter() {
        for c in &t.clips {
            let name = p.media(c.media).map(|m| m.name.clone()).unwrap_or_default();
            let src_a = (c.source_in * fps).round() as i64;
            let src_b = src_a + (c.source_len(fps) * fps).round() as i64;
            s += &format!(
                "{:03}  AX       A     C        {} {} {} {}\n{}* FROM CLIP NAME: {}\n\n",
                n,
                fmt_tc(src_a, fps),
                fmt_tc(src_b, fps),
                fmt_tc(c.start + tl.start_tc, fps),
                fmt_tc(c.end() + tl.start_tc, fps),
                if (c.speed - 1.0).abs() > 1e-6 { format!("M2   AX       {:05.1}                {}\n", c.speed * fps, fmt_tc(src_a, fps)) } else { String::new() },
                name
            );
            n += 1;
        }
    }
    s
}
