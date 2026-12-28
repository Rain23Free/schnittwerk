//! Several people on one project. The project file lies in a folder that everybody reaches (network
//! drive or a folder kept in step by a sync service). Nobody waits for anybody: every few seconds a background thread
//! brings the own changes and those of the others together, item by item. A timeline is changed by
//! one person at a time; whoever opens it first has it.
use crate::app::*;
use crate::model::*;
use eframe::egui::{self, Color32, Context, RichText, Ui};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

/// a lock or a person whose sign of life stays the same for this long is gone
const GONE: Duration = Duration::from_secs(45);
const EVERY: Duration = Duration::from_millis(2500);

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Person {
    pub sid: String,
    pub name: String,
    pub page: String,
    pub timeline: Id,
    pub beat: u64,
}
struct Job {
    now: Project,
    who: Person,
    leave: bool,
}
pub struct Done {
    sent: Project,
    merged: Option<Project>,
    pub people: Vec<Person>,
    /// timelines in the hands of others
    pub locked: HashMap<Id, String>,
    pub mine: HashSet<Id>,
    notes: Vec<String>,
    /// media places found on this computer
    places: Vec<crate::places::Place>,
    error: Option<String>,
}
pub struct Team {
    pub file: PathBuf,
    pub me: Person,
    to: Sender<Job>,
    from: Receiver<Done>,
    busy: bool,
    last: Instant,
    soon: bool,
    pub state: Option<Done>,
    pub error: Option<String>,
    left: Receiver<()>,
}

// ---------------------------------------------------------------- bringing together

fn id_of(v: &Value) -> Option<u64> {
    v.get("id")?.as_u64()
}
fn is_list(v: &Value) -> bool {
    v.as_array().is_some_and(|a| a.iter().all(|x| id_of(x).is_some()))
}
/// what only concerns the one who looks at it
fn plain(mut t: Value) -> Value {
    if let Some(o) = t.as_object_mut() {
        for k in ["playhead", "mark_in", "mark_out"] {
            o.remove(k);
        }
    }
    t
}
/// changes of `mine` and `theirs` since `base`; for the same value mine counts
fn merge(base: &Value, mine: &Value, theirs: &Value) -> Value {
    if mine == theirs || theirs == base {
        return mine.clone();
    }
    if mine == base {
        return theirs.clone();
    }
    match (base, mine, theirs) {
        (Value::Object(b), Value::Object(m), Value::Object(t)) => {
            let mut o = serde_json::Map::new();
            for k in m.keys().chain(t.keys().filter(|k| !m.contains_key(*k))) {
                let r = match (b.get(k), m.get(k), t.get(k)) {
                    (Some(b), Some(m), Some(t)) => Some(merge(b, m, t)),
                    (None, Some(m), _) => Some(m.clone()),
                    (None, None, Some(t)) => Some(t.clone()),
                    // removed by one: stays away unless the other changed it
                    (Some(b), Some(x), None) | (Some(b), None, Some(x)) => (x != b).then(|| x.clone()),
                    _ => None,
                };
                if let Some(r) = r {
                    o.insert(k.clone(), r);
                }
            }
            Value::Object(o)
        }
        (Value::Array(b), Value::Array(m), Value::Array(t)) if is_list(base) && is_list(mine) && is_list(theirs) => {
            let idx = |l: &[Value]| -> HashMap<u64, usize> { l.iter().enumerate().filter_map(|(i, v)| Some((id_of(v)?, i))).collect() };
            let (bi, mi, ti) = (idx(b), idx(m), idx(t));
            let ids = |l: &[Value]| -> Vec<u64> { l.iter().filter_map(id_of).collect() };
            let one = |id: u64| -> Option<Value> {
                match (bi.get(&id).map(|i| &b[*i]), mi.get(&id).map(|i| &m[*i]), ti.get(&id).map(|i| &t[*i])) {
                    (Some(b), Some(m), Some(t)) => Some(merge(b, m, t)),
                    (None, Some(m), _) => Some(m.clone()),
                    (None, None, Some(t)) => Some(t.clone()),
                    (Some(b), Some(x), None) | (Some(b), None, Some(x)) => (x != b).then(|| x.clone()),
                    _ => None,
                }
            };
            // the order of the one who changed it
            let (first, second) = if ids(t) == ids(b) { (ids(m), ids(t)) } else { (ids(t), ids(m)) };
            let have: HashSet<u64> = first.iter().copied().collect();
            Value::Array(first.into_iter().chain(second.into_iter().filter(|i| !have.contains(i))).filter_map(one).collect())
        }
        _ => mine.clone(),
    }
}
/// `hold`: this timeline may be changed by me. Returns the result and what was kept as a copy.
fn merge_projects(base: &Project, mine: &Project, theirs: &Project, hold: &mut dyn FnMut(Id) -> bool) -> Result<(Project, Vec<String>), String> {
    let v = |p: &Project| serde_json::to_value(p).map_err(|e| e.to_string());
    let (mut b, mut m, mut t) = (v(base)?, v(mine)?, v(theirs)?);
    let mut take = |x: &mut Value| -> Vec<Value> { x["timelines"].take().as_array().cloned().unwrap_or_default() };
    let (bt, mt, tt) = (take(&mut b), take(&mut m), take(&mut t));
    let mut all = merge(&b, &m, &t);
    let find = |l: &[Value], id: u64| l.iter().find(|x| id_of(x) == Some(id)).cloned();
    let mut out: Vec<Value> = vec![];
    let mut notes = vec![];
    // everybody goes on with numbers of the own range, otherwise two people give the same one
    let mut next = mine.next_id;
    let mut seen = HashSet::new();
    for x in tt.iter().chain(&mt) {
        let Some(id) = id_of(x) else { continue };
        if !seen.insert(id) {
            continue;
        }
        let (b, m, t) = (find(&bt, id), find(&mt, id), find(&tt, id));
        let pl = |v: &Option<Value>| v.clone().map(plain);
        let name = |v: &Value| v["name"].as_str().unwrap_or("").to_string();
        let (pb, pm, pt) = (pl(&b), pl(&m), pl(&t));
        if pm == pb || pm == pt {
            // not changed by me: theirs, with my playhead
            if let Some(mut t) = t {
                if let Some(m) = &m {
                    for k in ["playhead", "mark_in", "mark_out"] {
                        t[k] = m[k].clone();
                    }
                }
                out.push(t);
            }
            continue;
        }
        match (m, t) {
            (Some(m), None) if pb.is_none() => out.push(m),
            // deleted by somebody, but I went on with it
            (Some(m), None) => out.push(m),
            (None, Some(t)) => {
                // I deleted it
                if pt != pb || !hold(id) {
                    notes.push(format!("„{}“ wird von anderen gebraucht und bleibt erhalten", name(&t)));
                    out.push(t);
                }
            }
            (Some(mut m), Some(t)) => {
                if pt == pb && hold(id) {
                    out.push(m);
                } else {
                    // both changed it: nobody loses anything
                    let n = name(&m);
                    out.push(t);
                    next += 1;
                    m["id"] = next.into();
                    m["name"] = format!("{n} (meine Fassung)").into();
                    notes.push(format!("„{n}“ wurde gleichzeitig geändert – Ihre Änderungen liegen in „{n} (meine Fassung)“"));
                    out.push(m);
                }
            }
            (None, None) => {}
        }
    }
    all["timelines"] = Value::Array(out);
    let mut p: Project = serde_json::from_value(all).map_err(|e| e.to_string())?;
    p.next_id = next;
    // these belong to the one who looks
    p.jobs = mine.jobs.clone();
    p.render = mine.render.clone();
    p.modified = theirs.modified.clone();
    p.current_timeline = if p.timelines.iter().any(|t| t.id == mine.current_timeline) { mine.current_timeline } else { p.timelines.first().map_or(0, |t| t.id) };
    Ok((p, notes))
}
/// the same apart from playheads and settings of the own screen
fn same(a: &Project, b: &Project) -> bool {
    let v = |p: &Project| {
        let mut p = p.clone();
        p.jobs.clear();
        p.render = Default::default();
        p.modified.clear();
        p.current_timeline = 0;
        p.next_id = 0;
        for t in p.timelines.iter_mut() {
            (t.playhead, t.mark_in, t.mark_out) = (0, None, None);
        }
        serde_json::to_vec(&p).unwrap_or_default()
    };
    v(a) == v(b)
}

// ---------------------------------------------------------------- shared folder

/// signs of life are compared by their content: the clocks of the computers may differ
#[derive(Default)]
struct Alive(HashMap<PathBuf, (String, Instant)>);
impl Alive {
    fn look(&mut self, p: &Path) -> Option<(Person, bool)> {
        let s = std::fs::read_to_string(p).ok()?;
        let e = self.0.entry(p.into()).or_insert_with(|| (s.clone(), Instant::now()));
        if e.0 != s {
            *e = (s.clone(), Instant::now());
        }
        let on = e.1.elapsed() < GONE;
        Some((serde_json::from_str(&s).unwrap_or_default(), on))
    }
}
struct Store {
    file: PathBuf,
    dir: PathBuf,
    alive: Alive,
    mine: HashSet<Id>,
    sid: String,
    finder: crate::places::Finder,
}
impl Store {
    fn new(file: PathBuf, sid: String) -> Store {
        Store { dir: file.with_extension("team"), file, alive: Default::default(), mine: Default::default(), sid, finder: Default::default() }
    }
    fn lock_file(&self, id: &str) -> PathBuf {
        self.dir.join(format!("sperre-{id}.json"))
    }
    /// takes a lock or keeps it; otherwise says who has it
    fn take(&mut self, id: &str, who: &Person) -> Result<(), Person> {
        use std::io::Write;
        let f = self.lock_file(id);
        let text = serde_json::to_string(who).unwrap_or_default();
        for _ in 0..3 {
            if let Ok(mut o) = std::fs::OpenOptions::new().write(true).create_new(true).open(&f) {
                let _ = o.write_all(text.as_bytes());
                return Ok(());
            }
            match self.alive.look(&f) {
                Some((p, _)) if p.sid == self.sid => {
                    let _ = std::fs::write(&f, &text);
                    return Ok(());
                }
                Some((p, true)) => return Err(p),
                Some((_, false)) => {
                    // only one can move it away
                    let old = self.dir.join(format!("alt-{}-{id}.json", self.sid));
                    if std::fs::rename(&f, &old).is_ok() {
                        let _ = std::fs::remove_file(old);
                    }
                    self.alive.0.remove(&f);
                }
                None => std::thread::sleep(Duration::from_millis(30)),
            }
        }
        Err(Person { name: "jemand anderem".into(), ..Default::default() })
    }
    fn release(&mut self, id: &str) {
        let f = self.lock_file(id);
        if self.alive.look(&f).is_some_and(|p| p.0.sid == self.sid) {
            let _ = std::fs::remove_file(f);
        }
    }
    fn read(&self) -> Result<(Project, String), String> {
        let s = std::fs::read_to_string(&self.file).map_err(|e| format!("Das gemeinsame Projekt ist nicht erreichbar: {e}"))?;
        Ok((serde_json::from_str(&s).map_err(|e| format!("Das gemeinsame Projekt ist nicht lesbar: {e}"))?, s))
    }
    /// in the file are the common paths, in the program those of this computer
    fn round(&mut self, base: &mut Project, j: &Job) -> Result<Done, String> {
        let mut now = j.now.clone();
        self.finder.common(&mut now, base);
        let k = Job { now, who: j.who.clone(), leave: j.leave };
        let mut d = self.common_round(base, &k)?;
        let mut p = d.merged.take().unwrap_or(k.now);
        let file = self.file.clone();
        self.finder.local(&mut p, Some(&file), Some(&j.now));
        d.merged = (!same(&p, &j.now) || p.timelines.len() != j.now.timelines.len()).then_some(p);
        d.sent = j.now.clone();
        d.places = std::mem::take(&mut self.finder.learned);
        Ok(d)
    }
    fn common_round(&mut self, base: &mut Project, j: &Job) -> Result<Done, String> {
        let who = &j.who;
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("Der gemeinsame Ordner ist nicht beschreibbar: {e}"))?;
        std::fs::write(self.dir.join(format!("person-{}.json", self.sid)), serde_json::to_string(who).unwrap_or_default()).map_err(|e| format!("Der gemeinsame Ordner ist nicht beschreibbar: {e}"))?;
        // the opened timeline is mine while I am on it
        let want = who.timeline;
        for id in self.mine.clone() {
            if id != want {
                // changes that are not stored yet keep the lock until they are
                let t = |p: &Project| p.timelines.iter().find(|t| t.id == id).and_then(|t| serde_json::to_value(t).ok()).map(plain);
                if t(base) == t(&j.now) {
                    self.release(&id.to_string());
                    self.mine.remove(&id);
                }
            }
        }
        for id in self.mine.iter().copied().chain([want]).collect::<HashSet<_>>() {
            match self.take(&id.to_string(), who) {
                Ok(()) => self.mine.insert(id),
                Err(_) => self.mine.remove(&id),
            };
        }
        // store: one after the other
        let begin = Instant::now();
        while self.take("projekt", who).is_err() {
            if begin.elapsed() > Duration::from_secs(20) {
                return Err("Das gemeinsame Projekt ist gerade belegt. Es wird weiter versucht".into());
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        let r = (|| -> Result<(Option<Project>, Vec<String>), String> {
            let (disk, _) = self.read()?;
            let (new, changed) = (!same(&disk, base), !same(&j.now, base));
            if !new && !changed {
                return Ok((None, vec![]));
            }
            let mut extra = vec![];
            let (mine, me) = (self.mine.clone(), who.clone());
            let (p, notes) = merge_projects(base, &j.now, &disk, &mut |id| {
                mine.contains(&id) || {
                    let ok = self.take(&id.to_string(), &me).is_ok();
                    if ok {
                        extra.push(id);
                    }
                    ok
                }
            })?;
            for id in extra {
                self.release(&id.to_string());
            }
            if !same(&p, &disk) {
                let mut out = p.clone();
                out.modified = now_string();
                out.jobs.clear();
                out.next_id = p.next_id.max(disk.next_id);
                let s = serde_json::to_string(&out).map_err(|e| e.to_string())?;
                // the previous state is kept every few minutes
                let b = crate::more_ui::backup_dir(&self.file);
                let old = std::fs::metadata(&b).and_then(|m| m.modified()).map_or(true, |t| t.elapsed().map_or(true, |e| e.as_secs() > 300));
                crate::more_ui::write_project(&self.file, &s, old.then_some(b.as_path())).map_err(|e| format!("Das gemeinsame Projekt lässt sich nicht speichern: {e}"))?;
            }
            Ok((Some(p), notes))
        })();
        self.release("projekt");
        let (merged, notes) = r?;
        if let Some(m) = &merged {
            *base = m.clone();
        }
        let mut people = vec![];
        let mut locked = HashMap::new();
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if let Some(id) = n.strip_prefix("sperre-").and_then(|n| n.strip_suffix(".json")?.parse::<Id>().ok()) {
                if let Some((p, true)) = self.alive.look(&e.path()) {
                    if p.sid != self.sid {
                        locked.insert(id, p.name);
                    }
                }
            } else if n.starts_with("person-") {
                if let Some((p, true)) = self.alive.look(&e.path()) {
                    if p.sid != self.sid {
                        people.push(p);
                    }
                }
            }
        }
        people.sort_by(|a: &Person, b| a.name.cmp(&b.name));
        Ok(Done { sent: j.now.clone(), merged, people, locked, mine: self.mine.clone(), notes, places: vec![], error: None })
    }
    fn leave(&mut self) {
        for id in std::mem::take(&mut self.mine) {
            self.release(&id.to_string());
        }
        let _ = std::fs::remove_file(self.dir.join(format!("person-{}.json", self.sid)));
        // the last one tidies up (fails while somebody else has files in it)
        let _ = std::fs::remove_dir(&self.dir);
    }
}

impl Team {
    /// `start` is the project as it was read from the shared file
    fn new(file: PathBuf, name: String, start: Project, places: &[crate::places::Place], ctx: Context) -> Team {
        let sid = format!("{:x}{:x}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64));
        let (to, jobs) = channel::<Job>();
        let (tx, from) = channel();
        let (gone, left) = channel();
        let mut s = Store::new(file.clone(), sid.clone());
        s.finder = crate::places::Finder::new(places);
        std::thread::spawn(move || {
            let mut base = start;
            while let Ok(j) = jobs.recv() {
                let r = s.round(&mut base, &j).unwrap_or_else(|e| Done { sent: j.now.clone(), merged: None, people: vec![], locked: Default::default(), mine: s.mine.clone(), notes: vec![], places: vec![], error: Some(e) });
                let _ = tx.send(r);
                ctx.request_repaint();
                if j.leave {
                    break;
                }
            }
            s.leave();
            let _ = gone.send(());
        });
        Team { file, me: Person { sid, name, ..Default::default() }, to, from, busy: false, last: Instant::now() - EVERY, soon: true, state: None, error: None, left }
    }
}
/// numbers of new items never meet those of the others
fn own_numbers(p: &mut Project) {
    let r = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64 ^ (std::process::id() as u64) << 7);
    p.next_id = ((p.next_id >> 26) + 1 + (r / 97) % 60_000) << 26;
}

// ---------------------------------------------------------------- program

impl App {
    /// switches to working together; the project lies in `file` afterwards
    pub fn team_start(&mut self, ctx: &Context, dir: &Path, name: String) -> Result<(), String> {
        if !dir.is_dir() {
            return Err("Bitte einen vorhandenen Ordner wählen".into());
        }
        if self.dirty || !self.project_path.as_ref().is_some_and(|p| p.exists()) {
            self.save_project();
        }
        let old = self.project_path.clone().ok_or("Das Projekt lässt sich nicht speichern")?;
        let file = dir.join(old.file_name().unwrap_or_default());
        if file != old {
            if file.exists() {
                return Err(format!("Im Ordner liegt schon „{}“. Um daran mitzuarbeiten, bitte dieses Projekt öffnen", file.file_name().unwrap_or_default().to_string_lossy()));
            }
            self.project.ext.collab = true;
            let s = serde_json::to_string(&self.project).map_err(|e| e.to_string())?;
            crate::more_ui::write_project(&file, &s, None).map_err(|e| format!("Der Ordner ist nicht beschreibbar: {e}"))?;
            self.project_path = Some(file.clone());
            self.prefs.last_project = Some(file.to_string_lossy().to_string());
        }
        self.project.ext.collab = true;
        self.prefs.x.team_name = name;
        self.save_prefs();
        self.team_join(ctx);
        Ok(())
    }
    /// joins the project that was just opened
    pub fn team_join(&mut self, ctx: &Context) {
        self.team_leave();
        let Some(file) = self.project_path.clone() else { return };
        let name = if self.prefs.x.team_name.trim().is_empty() { "Arbeitsplatz".into() } else { self.prefs.x.team_name.trim().to_string() };
        let start = std::fs::read_to_string(&file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| self.project.clone());
        own_numbers(&mut self.project);
        self.undo_base = self.project.clone();
        self.undo_hash = project_hash(&self.project);
        self.x.team = Some(Team::new(file, name, start, &self.prefs.x.places, ctx.clone()));
    }
    /// stores the last changes and says goodbye (waits a short time for it)
    pub fn team_leave(&mut self) {
        let Some(mut t) = self.x.team.take() else { return };
        let who = Person { timeline: self.project.current_timeline, ..t.me.clone() };
        let _ = t.to.send(Job { now: self.project.clone(), who, leave: true });
        t.busy = true;
        let _ = t.left.recv_timeout(Duration::from_secs(8));
        self.dirty = false;
    }
    pub fn team_off(&mut self) {
        self.team_leave();
        // new things in my copy must not get numbers of what others made
        if let Some(p) = self.project_path.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| serde_json::from_str::<Project>(&s).ok()) {
            self.project.next_id = self.project.next_id.max(p.next_id);
        }
        // the common file stays with the others; I go on with a copy
        self.project.ext.collab = false;
        self.project.name = format!("{} (eigene Fassung)", self.project.name);
        self.project_path = None;
        self.save_project();
        self.undo_base = self.project.clone();
        self.undo_hash = project_hash(&self.project);
    }
    pub fn team_save(&mut self) {
        if let Some(t) = &mut self.x.team {
            t.soon = true;
        }
    }
    pub fn poll_team(&mut self, ctx: &Context) {
        if self.x.team.is_none() {
            if self.project.ext.collab && self.project_path.is_some() && self.screenshot.is_none() && !crate::dlg::headless() {
                self.team_join(ctx);
            }
            return;
        }
        if self.x.team.as_ref().is_some_and(|t| Some(&t.file) != self.project_path.as_ref()) {
            // another project was opened
            let t = self.x.team.take();
            drop(t);
            return;
        }
        let idle = matches!(self.drag, Drag::None) && !ctx.input(|i| i.pointer.any_down());
        ctx.request_repaint_after(Duration::from_millis(600));
        if !idle {
            return;
        }
        let got = self.x.team.as_ref().and_then(|t| t.from.try_recv().ok());
        if let Some(mut d) = got {
            if let Some(m) = d.merged.take() {
                self.team_apply(&d.sent, m);
            }
            for n in d.notes.drain(..) {
                self.notify(n);
            }
            if !d.places.is_empty() {
                d.places.drain(..).for_each(|p| {
                    crate::places::add(&mut self.prefs.x.places, p);
                });
                self.save_prefs();
                self.notify("Medien liegen auf diesem Rechner an einem anderen Ort und wurden dort gefunden");
            }
            let t = self.x.team.as_mut().unwrap();
            t.busy = false;
            let was = std::mem::replace(&mut t.error, d.error.take());
            let now = t.error.clone();
            if now.is_none() {
                t.state = Some(d);
            }
            if let Some(e) = now.filter(|e| was.as_ref() != Some(e)) {
                self.notify(e);
            }
        }
        let page = self.page.name().to_string();
        let cur = self.project.current_timeline;
        let t = self.x.team.as_mut().unwrap();
        if !t.busy && (t.soon || t.last.elapsed() > EVERY || t.me.timeline != cur) {
            (t.busy, t.soon, t.last) = (true, false, Instant::now());
            t.me.beat += 1;
            (t.me.page, t.me.timeline) = (page, cur);
            let j = Job { now: self.project.clone(), who: t.me.clone(), leave: false };
            if t.to.send(j).is_err() {
                self.x.team = None;
            }
        }
    }
    /// takes over the common state; what I did since it was sent stays
    fn team_apply(&mut self, sent: &Project, merged: Project) {
        if same(sent, &merged) && sent.timelines.len() == merged.timelines.len() {
            if same(sent, &self.project) {
                self.dirty = false;
            }
            return;
        }
        let now = match merge_projects(sent, &self.project, &merged, &mut |_| true) {
            Ok((p, _)) => p,
            Err(e) => {
                self.notify(format!("Die Änderungen der anderen lassen sich nicht übernehmen: {e}"));
                return;
            }
        };
        // undo must not take back the work of others
        let js = |v: Option<Value>| v.map(plain);
        let of = |p: &Project, id: Id| js(p.timelines.iter().find(|t| t.id == id).and_then(|t| serde_json::to_value(t).ok()));
        let ids: HashSet<Id> = sent.timelines.iter().chain(&merged.timelines).map(|t| t.id).collect();
        let foreign: Vec<(Id, Option<Timeline>)> = ids.into_iter().filter(|id| of(sent, *id) != of(&merged, *id)).map(|id| (id, merged.timelines.iter().find(|t| t.id == id).cloned())).collect();
        let media: Vec<&MediaItem> = merged.media.iter().filter(|m| !sent.media.iter().any(|x| x.id == m.id)).collect();
        let bins: Vec<&Bin> = merged.bins.iter().filter(|m| !sent.bins.iter().any(|x| x.id == m.id)).collect();
        for (_, p) in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            for (id, t) in &foreign {
                p.timelines.retain(|x| x.id != *id);
                p.timelines.extend(t.clone());
            }
            for m in &media {
                if p.media(m.id).is_none() {
                    p.media.push((*m).clone());
                }
            }
            for b in &bins {
                if !p.bins.iter().any(|x| x.id == b.id) {
                    p.bins.push((*b).clone());
                }
            }
            p.next_id = p.next_id.max(now.next_id);
        }
        self.dirty = !same(&merged, &now);
        self.project = now;
        self.ensure_timeline();
        self.undo_base = self.project.clone();
        self.undo_hash = project_hash(&self.project);
        self.tex_keys.clear();
    }
    /// who has the opened timeline, if not I
    pub fn team_reader(&self) -> Option<String> {
        let s = self.x.team.as_ref()?.state.as_ref()?;
        let id = self.project.current_timeline;
        if s.mine.contains(&id) {
            return None;
        }
        s.locked.get(&id).cloned()
    }
    /// changes to a timeline that belongs to somebody else are taken back at once, with a reason
    pub fn team_guard(&mut self) -> bool {
        let Some(who) = self.team_reader() else { return false };
        let id = self.project.current_timeline;
        let Some(old) = self.undo_base.timelines.iter().find(|t| t.id == id).cloned() else { return false };
        let Some(t) = self.project.timelines.iter_mut().find(|t| t.id == id) else { return false };
        let v = |t: &Timeline| serde_json::to_value(t).ok().map(plain);
        if v(t) == v(&old) {
            return false;
        }
        let keep = (t.playhead, t.mark_in, t.mark_out);
        *t = old;
        (t.playhead, t.mark_in, t.mark_out) = keep;
        self.notify(format!("Diese Timeline bearbeitet gerade {who}. Zum Selbstbearbeiten bitte die Timeline duplizieren"));
        true
    }
    /// small sign in the header: who else is there
    pub fn team_badge(&mut self, ui: &mut Ui) {
        let Some(t) = &self.x.team else { return };
        let (txt, col, tip) = match (&t.error, &t.state) {
            (Some(e), _) => ("👥 getrennt".to_string(), Color32::from_rgb(240, 120, 100), format!("{e}\nEs wird weiter versucht. Ihre Arbeit bleibt hier erhalten.")),
            (_, None) => ("👥 verbindet …".into(), TXT_DIM, "Das gemeinsame Projekt wird abgeglichen".into()),
            (_, Some(s)) if s.people.is_empty() => ("👥 nur Sie".into(), TXT_DIM, "Gemeinsames Projekt – gerade ist niemand sonst da".into()),
            (_, Some(s)) => {
                let l: Vec<String> = s.people.iter().map(|p| format!("{} – {} – {}", p.name, p.page, self.project.timelines.iter().find(|t| t.id == p.timeline).map_or("…", |t| &t.name))).collect();
                (format!("👥 {}", s.people.len() + 1), Color32::from_rgb(120, 200, 130), format!("Außer Ihnen im Projekt:\n{}", l.join("\n")))
            }
        };
        if ui.button(RichText::new(txt).color(col).size(12.0)).on_hover_text(tip).clicked() {
            self.queue.push(crate::actions::Action::MultiUser);
        }
        if let Some(w) = self.team_reader() {
            ui.label(RichText::new(format!("🔒 {w} bearbeitet diese Timeline")).color(Color32::from_rgb(240, 180, 90)).size(12.0));
        }
    }
    pub fn team_dialog(&mut self, ui: &mut Ui, folder: &mut String) -> bool {
        let mut keep = true;
        ui.set_width(470.0);
        ui.label("Das Projekt liegt in einem Ordner, den alle erreichen (Netzlaufwerk). Änderungen erscheinen nach wenigen Sekunden bei allen. Eine Timeline bearbeitet immer nur eine Person; die anderen sehen zu oder arbeiten an einer Kopie.");
        ui.label(RichText::new("Die Mediendateien dürfen auf jedem Rechner woanders liegen: Neben dem Projekt werden sie von selbst gefunden, sonst einmal „Fehlende Medien suchen …“ wählen – das gilt dann nur für diesen Rechner.").color(TXT_DIM));
        ui.add_space(6.0);
        if self.x.team.is_some() {
            let t = self.x.team.as_ref().unwrap();
            ui.label(RichText::new(t.file.to_string_lossy()).monospace().size(11.0));
            ui.label(RichText::new("Gerade im Projekt:").strong());
            ui.label(format!("• {} (Sie)", t.me.name));
            if let Some(s) = &t.state {
                for p in &s.people {
                    ui.label(format!("• {} – Seite {} – Timeline „{}“", p.name, p.page, self.project.timelines.iter().find(|t| t.id == p.timeline).map_or("…", |t| &t.name)));
                }
            }
            if let Some(e) = &t.error {
                ui.colored_label(Color32::from_rgb(240, 120, 100), e);
            }
            ui.horizontal(|ui| {
                if ui.button("Nicht mehr gemeinsam arbeiten").clicked() {
                    self.queue.push(crate::actions::Action::SingleUser);
                    keep = false;
                }
                if ui.button("Schließen").clicked() {
                    keep = false;
                }
            });
            return keep;
        }
        egui::Grid::new("team").num_columns(2).show(ui, |ui| {
            ui.label("Ihr Name im Projekt");
            ui.text_edit_singleline(&mut self.prefs.x.team_name);
            ui.end_row();
            ui.label("Gemeinsamer Ordner");
            ui.horizontal(|ui| {
                ui.text_edit_singleline(folder);
                if ui.button("Ordner …").clicked() {
                    if let Some(p) = crate::dlg::file().pick_folder() {
                        *folder = p.to_string_lossy().to_string();
                    }
                }
            });
            ui.end_row();
        });
        ui.horizontal(|ui| {
            if ui.button("Dieses Projekt gemeinsam bearbeiten").clicked() {
                let name = self.prefs.x.team_name.clone();
                match self.team_start(&ui.ctx().clone(), Path::new(folder.as_str()), name) {
                    Ok(()) => {
                        self.notify("Gemeinsames Projekt eingerichtet. Die anderen öffnen jetzt die Projektdatei in diesem Ordner");
                        keep = false;
                    }
                    Err(e) => self.notify(e),
                }
            }
            if ui.button("Schließen").clicked() {
                keep = false;
            }
        });
        keep
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> Project {
        let mut p = Project::new("T");
        p.new_timeline("Zweite");
        for n in ["a", "b"] {
            let mut m = MediaItem::blank(n, MediaKind::Generator);
            m.id = p.id();
            p.media.push(m);
        }
        p
    }
    #[test]
    fn changes_of_two_people_come_together() {
        let base = project();
        let (mut a, mut b) = (base.clone(), base.clone());
        own_numbers(&mut a);
        own_numbers(&mut b);
        b.next_id += 1 << 40;
        a.media[0].name = "von A".into();
        b.media[0].comments = "von B".into();
        b.media.remove(1);
        a.timelines[0].name = "A-Schnitt".into();
        a.timelines[1].playhead = 77;
        b.timelines[1].master_db = -3.0;
        a.new_timeline("neu A");
        b.new_timeline("neu B");
        a.settings.width = 1234;
        b.notes = "Notiz".into();
        let (m, notes) = merge_projects(&base, &a, &b, &mut |_| true).unwrap();
        assert!(notes.is_empty());
        assert_eq!((m.media.len(), m.media[0].name.as_str(), m.media[0].comments.as_str()), (1, "von A", "von B"));
        let n: Vec<&str> = m.timelines.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(n.len(), 4, "{n:?}");
        assert!(n.contains(&"A-Schnitt") && n.contains(&"neu A") && n.contains(&"neu B"));
        assert_eq!((m.timelines[1].playhead, m.timelines[1].master_db), (77, -3.0));
        assert_eq!((m.settings.width, m.notes.as_str()), (1234, "Notiz"));
        // both changed the same timeline: a copy
        b.timelines[0].master_db = 2.0;
        let (m, notes) = merge_projects(&base, &a, &b, &mut |_| true).unwrap();
        assert_eq!((notes.len(), m.timelines.len()), (1, 5));
        assert!(m.timelines.iter().any(|t| t.name == "A-Schnitt (meine Fassung)") && m.timelines[0].master_db == 2.0);
        let ids: HashSet<Id> = m.timelines.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), 5);
        // a timeline another one works on cannot be deleted
        let mut c = base.clone();
        c.timelines.remove(1);
        assert_eq!(merge_projects(&base, &c, &base, &mut |_| false).unwrap().0.timelines.len(), 2);
        assert_eq!(merge_projects(&base, &c, &base, &mut |_| true).unwrap().0.timelines.len(), 1);
    }
    /// three people at the same time on one file, everything they do arrives everywhere
    #[test]
    fn three_people_at_once() {
        let d = std::env::temp_dir().join(format!("schnittwerk_team_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let file = d.join("Film.swproj");
        let start = project();
        std::fs::write(&file, serde_json::to_string(&start).unwrap()).unwrap();
        let hs: Vec<_> = (0..3u64)
            .map(|k| {
                let (file, start) = (file.clone(), start.clone());
                std::thread::spawn(move || {
                    let mut s = Store::new(file, format!("s{k}"));
                    let (mut base, mut p) = (start.clone(), start);
                    p.next_id = (k + 1) << 40;
                    let mut who = Person { sid: format!("s{k}"), name: format!("P{k}"), timeline: p.timelines[k as usize % 2].id, ..Default::default() };
                    for r in 0..12 {
                        if r < 10 {
                            let mut m = MediaItem::blank(&format!("{k}-{r}"), MediaKind::Generator);
                            m.id = p.id();
                            p.media.push(m);
                        }
                        who.beat += 1;
                        let d = s.round(&mut base, &Job { now: p.clone(), who: who.clone(), leave: false }).unwrap();
                        assert!(d.notes.is_empty(), "{:?}", d.notes);
                        if let Some(m) = d.merged {
                            let n = p.next_id;
                            p = m;
                            p.next_id = n;
                        }
                    }
                    s
                })
            })
            .collect();
        let mut all: Vec<Store> = hs.into_iter().map(|h| h.join().unwrap()).collect();
        let p: Project = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(p.media.len(), 32, "alles angekommen");
        // P0 and P2 want the same timeline: only one has it
        let id = p.timelines[0].id;
        assert_eq!(all.iter().filter(|s| s.mine.contains(&id)).count(), 1);
        for s in &mut all {
            s.leave();
        }
        assert!(!file.with_extension("team").exists(), "Ordner aufgeräumt");
        let _ = std::fs::remove_dir_all(d);
    }
    /// two running programs: second one reads only, sees the changes, undo leaves them alone
    #[test]
    fn two_programs_share_a_project() {
        let d = std::env::temp_dir().join(format!("schnittwerk_team3_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let ctx = Context::default();
        crate::dlg::set_headless();
        let mut a = App::new(&ctx, Some("x".into()));
        a.screenshot = None;
        a.project = project();
        a.project.name = "Gemeinsam".into();
        a.project_path = Some(d.join("vorher.swproj"));
        a.after_project_switch();
        a.team_start(&ctx, &d, "Anna".into()).unwrap();
        let file = a.project_path.clone().unwrap();
        let mut b = App::new(&ctx, Some("x".into()));
        b.screenshot = None;
        let step = |v: &mut [&mut App]| {
            for _ in 0..3 {
                for p in v.iter_mut() {
                    p.team_save();
                    p.poll_team(&ctx);
                }
                std::thread::sleep(Duration::from_millis(350));
                v.iter_mut().for_each(|p| p.poll_team(&ctx));
            }
        };
        step(&mut [&mut a]);
        b.load_project(file.clone());
        assert!(b.project.ext.collab);
        b.prefs.x.team_name = "Bernd".into();
        b.team_join(&ctx);
        step(&mut [&mut a, &mut b]);
        assert_eq!((a.team_reader(), b.team_reader()), (None, Some("Anna".into())));
        // what the second changes in the locked timeline is taken back
        b.tlm().master_db = -9.0;
        assert!(b.team_guard() && b.tl().master_db == 0.0);
        // he works in the other one, the first in hers
        let second = b.project.timelines[1].id;
        b.project.current_timeline = second;
        step(&mut [&mut a, &mut b]);
        assert_eq!(b.team_reader(), None);
        b.tlm().master_db = -4.0;
        a.tlm().master_db = -2.0;
        step(&mut [&mut a, &mut b]);
        for p in [&a, &b] {
            assert_eq!((p.project.timelines[0].master_db, p.project.timelines[1].master_db), (-2.0, -4.0));
        }
        assert_eq!((a.project.current_timeline, b.project.current_timeline), (a.project.timelines[0].id, second));
        // both add things for a while: nothing gets the number of something else
        for k in 0..4 {
            for (p, n) in [(&mut a, "a"), (&mut b, "b")] {
                let mut m = MediaItem::blank(&format!("{n}{k}"), MediaKind::Generator);
                m.id = p.project.id();
                p.project.media.push(m);
            }
            step(&mut [&mut a, &mut b]);
        }
        for p in [&a, &b] {
            let ids: HashSet<Id> = p.project.media.iter().map(|m| m.id).collect();
            assert_eq!((ids.len(), p.project.media.len()), (10, 10), "{:?}", p.project.media.iter().map(|m| &m.name).collect::<Vec<_>>());
        }
        // undo of the first keeps the work of the second
        let old = { let mut o = a.project.clone(); o.timelines[0].master_db = 0.0; o.timelines[1].master_db = 0.0; o };
        a.undo.push(("x".into(), old));
        b.tlm().master_db = -5.0;
        step(&mut [&mut a, &mut b]);
        a.do_undo();
        assert_eq!((a.project.timelines[0].master_db, a.project.timelines[1].master_db), (0.0, -5.0));
        b.team_leave();
        a.team_off();
        assert!(a.project_path != Some(file.clone()) && !a.project.ext.collab);
        let p: Project = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(p.ext.collab && p.timelines[1].master_db == -5.0);
        assert!(!file.with_extension("team").exists());
        if let Some(p) = &a.project_path {
            let _ = std::fs::remove_file(p);
        }
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn dead_locks_are_taken_over() {
        let d = std::env::temp_dir().join(format!("schnittwerk_team2_{}", std::process::id()));
        let f = d.join("x.swproj");
        std::fs::create_dir_all(f.with_extension("team")).unwrap();
        let (mut a, mut b) = (Store::new(f.clone(), "a".into()), Store::new(f, "b".into()));
        let p = |s: &str| Person { sid: s.into(), name: s.into(), ..Default::default() };
        assert!(a.take("5", &p("a")).is_ok() && a.take("5", &p("a")).is_ok());
        assert_eq!(b.take("5", &p("b")).unwrap_err().name, "a");
        // no sign of life for a long time
        for v in b.alive.0.values_mut() {
            v.1 = Instant::now() - GONE * 2;
        }
        assert!(b.take("5", &p("b")).is_ok());
        assert!(a.take("5", &p("a")).is_err());
        a.release("5");
        assert!(b.lock_file("5").exists(), "fremde Sperre bleibt");
        let _ = std::fs::remove_dir_all(d);
    }
}

/// two real computers in one folder: SW_ROLE a or b, SW_TEAM the folder (see selftest in the sandbox)
#[cfg(test)]
mod two_computers {
    use super::*;
    #[test]
    #[ignore]
    fn one_of_two_computers() {
        let (role, dir) = (std::env::var("SW_ROLE").unwrap(), PathBuf::from(std::env::var("SW_TEAM").unwrap()));
        let ctx = Context::default();
        crate::dlg::set_headless();
        let file = dir.join("Gemeinsam.swproj");
        let mut a = App::new(&ctx, Some("x".into()));
        a.screenshot = None;
        let begin = Instant::now();
        // turns the wheel until something is true
        let until = |a: &mut App, what: &str, sec: u64, f: &mut dyn FnMut(&App) -> bool| {
            let t = Instant::now();
            loop {
                a.poll_team(&ctx);
                if f(a) {
                    println!("{:5.1} s {role}: {what} nach {:.1} s", begin.elapsed().as_secs_f32(), t.elapsed().as_secs_f32());
                    return;
                }
                assert!(t.elapsed().as_secs() < sec, "{role}: {what} dauert zu lange: {:?} {:?}", a.x.team.as_ref().and_then(|t| t.error.clone()), a.project.media.iter().map(|m| &m.path).collect::<Vec<_>>());
                std::thread::sleep(Duration::from_millis(40));
            }
        };
        let me = if role == "a" { 0 } else { 1 };
        let clip = dir.parent().unwrap().join("Material").join("film.bin");
        if me == 0 {
            a.project = Project::new("Gemeinsam");
            a.project.new_timeline("Zweite");
            let mut m = MediaItem::blank("film", MediaKind::Video);
            m.id = a.project.id();
            m.path = clip.to_string_lossy().to_string();
            m.file_size = std::fs::metadata(&clip).unwrap().len();
            a.project.media.push(m);
            a.project_path = Some(std::env::temp_dir().join(format!("schnittwerk_zwei_{}", std::process::id())).join("Gemeinsam.swproj"));
            std::fs::create_dir_all(a.project_path.as_ref().unwrap().parent().unwrap()).unwrap();
            a.after_project_switch();
            a.team_start(&ctx, &dir, "Anna".into()).unwrap();
        } else {
            until(&mut a, "Projektdatei erschienen", 40, &mut |_| file.exists());
            a.load_project(file.clone());
            a.prefs.x.team_name = "Bernd".into();
            a.team_join(&ctx);
        }
        let own = a.project.timelines[me].id;
        a.project.current_timeline = own;
        until(&mut a, "der andere ist zu sehen", 60, &mut |a| a.x.team.as_ref().and_then(|t| t.state.as_ref()).is_some_and(|s| s.people.len() == 1 && s.mine.contains(&own)));
        until(&mut a, "Medium liegt hier", 20, &mut |a| a.project.media[0].path == clip.to_string_lossy());
        // both work at the same time: 25 markers and 25 media each
        for k in 0..25 {
            let mut m = MediaItem::blank(&format!("{role}{k}"), MediaKind::Generator);
            m.id = a.project.id();
            a.project.media.push(m);
            a.project.timelines.iter_mut().find(|t| t.id == own).unwrap().master_db = -(k as f32) - 1.0;
            a.team_save();
            until(&mut a, "", 3, &mut { let t = Instant::now(); move |_| t.elapsed().as_millis() > 450 });
        }
        let all = |a: &App| (0..25).all(|k| ["a", "b"].iter().all(|r| a.project.media.iter().filter(|m| m.name == format!("{r}{k}")).count() == 1)) && a.project.timelines.iter().all(|t| t.master_db == -25.0);
        until(&mut a, "alles von beiden da", 40, &mut |a| all(a));
        let mut ids: Vec<Id> = a.project.media.iter().map(|m| m.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 51);
        let disk: Project = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        println!("gespeicherter Pfad {} · hier {}", disk.media[0].path, a.project.media[0].path);
        let ready = |r: &str| dir.join(format!("fertig-{r}"));
        std::fs::write(ready(&role), "").unwrap();
        until(&mut a, "beide fertig", 40, &mut |_| ready("a").exists() && ready("b").exists());
        if me == 1 {
            // the computer goes off without a word
            println!("b: Absturz");
            std::process::exit(0);
        }
        let other = a.project.timelines[1].id;
        a.project.current_timeline = other;
        a.team_save();
        until(&mut a, "Timeline des Abgestürzten übernommen", 75, &mut |a| a.x.team.as_ref().and_then(|t| t.state.as_ref()).is_some_and(|s| s.mine.contains(&other)));
        a.tlm().master_db = -3.0;
        a.team_leave();
        let disk: Project = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(disk.timelines[1].master_db == -3.0 && disk.media[0].path == clip.to_string_lossy());
        println!("a: gut");
    }
}
