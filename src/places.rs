//! Media files lie elsewhere on every computer: another drive letter, a network path, a copied
//! project folder. The project keeps the path it was made with; here the file is found again.
use crate::model::*;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

/// "everything that began with .0 begins with .1 here"
pub type Place = (String, String);

/// parts of a path of any system
fn parts(p: &str) -> Vec<&str> {
    p.split(['\\', '/']).filter(|s| !s.is_empty()).collect()
}
/// what a file found at `here` says about the others that lay near `there`
pub fn learn(there: &str, here: &str) -> Option<Place> {
    let (a, b) = (parts(there), parts(here));
    let n = a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| a.eq_ignore_ascii_case(b)).count();
    // another name says nothing about its neighbours; the drive itself is never part of the common end
    let cut = |p: &str, l: usize, n: usize| -> Option<String> {
        let n = n.min(l.checked_sub(1)?);
        let mut e = p.len();
        for _ in 0..n {
            e = p[..e].trim_end_matches(['\\', '/']).rfind(['\\', '/'])? + 1;
        }
        Some(p[..e].to_string())
    };
    let n = n.min(a.len().saturating_sub(1)).min(b.len().saturating_sub(1));
    let r = (cut(there, a.len(), n)?, cut(here, b.len(), n)?);
    (r.0 != r.1).then_some(r)
}
/// a new place goes first and replaces the one with the same beginning
pub fn add(l: &mut Vec<Place>, p: Place) -> bool {
    if l.contains(&p) {
        return false;
    }
    l.retain(|x| !x.0.eq_ignore_ascii_case(&p.0));
    l.insert(0, p);
    l.truncate(60);
    true
}

/// finds files; remembers for a while what is there, because network drives answer slowly
#[derive(Default)]
pub struct Finder {
    pub places: Vec<Place>,
    /// new ones since the last question
    pub learned: Vec<Place>,
    there: HashMap<String, (bool, Instant)>,
    missing: HashMap<String, Instant>,
}
impl Finder {
    pub fn new(places: &[Place]) -> Finder {
        Finder { places: places.to_vec(), ..Default::default() }
    }
    pub fn exists(&mut self, p: &str) -> bool {
        if let Some((y, t)) = self.there.get(p) {
            if t.elapsed() < Duration::from_secs(if *y { 60 } else { 15 }) {
                return *y;
            }
        }
        let y = Path::new(p).exists();
        self.there.insert(p.into(), (y, Instant::now()));
        y
    }
    pub fn note(&mut self, there: &str, here: &str) {
        if let Some(p) = learn(there, here) {
            if add(&mut self.places, p.clone()) {
                self.learned.push(p);
                self.missing.clear();
            }
        }
    }
    /// the file of a medium on this computer, if it lies elsewhere
    pub fn find(&mut self, m: &MediaItem, project: Option<&Path>) -> Option<String> {
        if self.missing.get(&m.path).is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
            return None;
        }
        let right = |p: &Path| std::fs::metadata(p).is_ok_and(|d| m.file_size == 0 || d.is_dir() || d.len() == m.file_size);
        for (a, b) in &self.places {
            if m.path.get(..a.len()).is_some_and(|s| s.eq_ignore_ascii_case(a)) {
                let rest: PathBuf = parts(&m.path[a.len()..]).iter().collect();
                let p = Path::new(b).join(rest);
                if right(&p) {
                    return Some(p.to_string_lossy().to_string());
                }
            }
        }
        let l = parts(&m.path);
        // never upwards, never another drive
        let ok = |s: &[&str]| s.iter().all(|s| matches!(Path::new(s).components().next(), Some(Component::Normal(_))));
        for dir in project.and_then(|p| p.parent()).into_iter().flat_map(|d| d.ancestors().take(4)) {
            for k in 0..l.len() {
                if !ok(&l[k..]) {
                    continue;
                }
                let p = dir.join(l[k..].iter().collect::<PathBuf>());
                if right(&p) {
                    let p = p.to_string_lossy().to_string();
                    self.note(&m.path, &p);
                    return Some(p);
                }
            }
        }
        self.missing.insert(m.path.clone(), Instant::now());
        None
    }
    /// paths of this computer for everything that is missing; returns how many were found
    pub fn local(&mut self, p: &mut Project, project: Option<&Path>, before: Option<&Project>) -> usize {
        let mut n = 0;
        for m in p.media.iter_mut().filter(|m| !m.path.is_empty()) {
            if self.exists(&m.path) {
                continue;
            }
            let old = before.and_then(|b| b.media(m.id)).map(|b| b.path.clone()).filter(|b| *b != m.path && !b.is_empty());
            let f = match old {
                Some(o) if self.exists(&o) => Some(o),
                _ => self.find(m, project),
            };
            if let Some(f) = f {
                m.path = f;
                n += 1;
            }
        }
        n
    }
    /// The other way round: a file that only lies elsewhere here keeps its common path
    pub fn common(&mut self, p: &mut Project, stored: &Project) {
        for m in p.media.iter_mut().filter(|m| !m.path.is_empty()) {
            let Some(s) = stored.media(m.id).filter(|s| s.path != m.path && !s.path.is_empty()) else { continue };
            if !self.exists(&s.path) {
                if self.exists(&m.path) {
                    self.note(&s.path, &m.path);
                }
                m.path = s.path.clone();
            }
        }
    }
}
/// looks for files by name (and size) in a folder and everything below it
pub fn search(dir: &Path, want: &[MediaItem], set: &dyn Fn(f32, &str), cancelled: &dyn Fn() -> bool) -> Vec<(Id, String)> {
    let mut names: HashMap<String, Vec<&MediaItem>> = HashMap::new();
    for m in want {
        if let Some(n) = parts(&m.path).last() {
            names.entry(n.to_lowercase()).or_default().push(m);
        }
    }
    // (id) -> (does the size fit, how many folders are alike, path)
    let mut best: HashMap<Id, (bool, usize, String)> = HashMap::new();
    let (mut todo, mut seen) = (std::collections::VecDeque::from([dir.to_path_buf()]), 0usize);
    while let Some(d) = todo.pop_front() {
        if cancelled() {
            break;
        }
        set(seen as f32 / (seen + todo.len() + 1) as f32, &format!("{} von {} gefunden · {}", best.len(), want.len(), d.to_string_lossy()));
        seen += 1;
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                todo.push_back(e.path());
            }
            for m in names.get(&e.file_name().to_string_lossy().to_lowercase()).into_iter().flatten() {
                let p = e.path().to_string_lossy().to_string();
                let size = m.file_size == 0 || e.metadata().is_ok_and(|x| x.len() == m.file_size);
                let alike = parts(&p).iter().rev().zip(parts(&m.path).iter().rev()).take_while(|(a, b)| a.eq_ignore_ascii_case(b)).count();
                if best.get(&m.id).is_none_or(|b| (size, alike) > (b.0, b.1)) {
                    best.insert(m.id, (size, alike, p));
                }
            }
        }
        if best.len() == want.len() && best.values().all(|b| b.0) && names.values().all(|v| v.len() == 1) {
            break;
        }
    }
    best.into_iter().map(|(id, b)| (id, b.2)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn places_are_learned() {
        let l = |a, b| learn(a, b);
        let s = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(l("D:\\Mat\\k1\\a.mp4", "E:\\k1\\a.mp4"), s("D:\\Mat\\", "E:\\"));
        assert_eq!(l("D:\\Mat\\k1\\a.mp4", "\\\\nas\\film\\Mat\\k1\\a.mp4"), s("D:\\", "\\\\nas\\film\\"));
        assert_eq!(l("/Volumes/x/a.mp4", "F:\\x\\a.mp4"), s("/Volumes/", "F:\\"));
        assert_eq!(l("D:\\a.mp4", "D:\\a.mp4"), None);
        // another name: only this file
        assert_eq!(l("D:\\a.mp4", "D:\\b.mp4"), s("D:\\a.mp4", "D:\\b.mp4"));
        assert_eq!(l("D:\\Größe\\ü.mp4", "E:\\Größe\\ü.mp4"), s("D:\\", "E:\\"));
    }
    #[test]
    fn files_are_found_again_and_the_common_path_stays() {
        let d = std::env::temp_dir().join(format!("schnittwerk_orte_{}", std::process::id()));
        for (f, n) in [("hier/Material/k1/a.mp4", 5), ("hier/projekt/x.swproj", 1), ("anders/k2/b.mp4", 7), ("anders/k2/c.mp4", 9), ("hier/projekt/b.mp4", 3)] {
            let f = d.join(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, vec![0; n]).unwrap();
        }
        let mut p = Project::new("x");
        for (n, s) in [("Q:\\Film\\Material\\k1\\a.mp4", 5), ("Q:\\Film\\Rest\\k2\\b.mp4", 7), ("Q:\\Film\\Rest\\k2\\c.mp4", 9), ("Q:\\..\\..\\weg.mp4", 0)] {
            let mut m = MediaItem::blank("m", MediaKind::Video);
            (m.id, m.path, m.file_size) = (p.id(), n.into(), s);
            p.media.push(m);
        }
        let (stored, file) = (p.clone(), d.join("hier/projekt/x.swproj"));
        let mut f = Finder::default();
        // the file b.mp4 beside the project has another size and is not taken
        assert_eq!(f.local(&mut p, Some(&file), None), 1);
        assert!(p.media[0].path.ends_with("a.mp4") && Path::new(&p.media[0].path).exists() && p.media[1].path == stored.media[1].path);
        // one is linked by hand, its neighbour follows; stored are the common paths
        p.media[1].path = d.join("anders/k2/b.mp4").to_string_lossy().to_string();
        let mut c = p.clone();
        f.common(&mut c, &stored);
        assert_eq!(c.media.iter().map(|m| &m.path).collect::<Vec<_>>(), stored.media.iter().map(|m| &m.path).collect::<Vec<_>>());
        assert_eq!(f.local(&mut c, Some(&file), Some(&p)), 3);
        assert!(c.media[1].path == p.media[1].path && Path::new(&c.media[2].path).exists());
        // searched for in a folder: the one with the right size and folder wins
        let r = search(&d, &stored.media, &|_, _| {}, &|| false);
        assert_eq!(r.len(), 3);
        assert!(r.iter().any(|r| r.0 == stored.media[1].id && Path::new(&r.1) == Path::new(&p.media[1].path)), "{r:?}");
        // the learned places are enough after a restart
        let mut n = stored.clone();
        assert_eq!(Finder::new(&f.places).local(&mut n, None, None), 3);
        // a real change (the old file is still there) goes to the others
        let mut c2 = c.clone();
        c2.media[2].path = c.media[1].path.clone();
        let want = c2.media[2].path.clone();
        f.common(&mut c2, &c);
        assert_eq!(c2.media[2].path, want);
        let _ = std::fs::remove_dir_all(d);
    }
}
