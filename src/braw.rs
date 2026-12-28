//! Blackmagic RAW. The maker's own library does the decoding. It is not part of this program: it is
//! used where Windows already has it (it comes with the free "Blackmagic RAW" and with DaVinci Resolve).
//! Pictures arrive like those of a DNG: DaVinci Intermediate in the wide gamut, 16 bit.
use crate::media::Frame;
use crate::model::RawDev;

pub struct Info {
    pub w: u32,
    pub h: u32,
    pub fps: f64,
    pub count: u64,
    pub camera: String,
    pub channels: u32,
    pub rate: u32,
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub struct Clip;
    impl Clip {
        pub fn open(_: &str) -> Result<Clip, String> {
            Err("Blackmagic RAW lässt sich zurzeit nur unter Windows öffnen".into())
        }
        pub fn info(&self) -> Info {
            unreachable!()
        }
        pub fn shot_kelvin(&mut self) -> Option<f64> {
            None
        }
        pub fn frame(&mut self, _: u64, _: &RawDev, _: usize, _: usize) -> Option<Frame> {
            None
        }
        pub fn sound(&self) -> Option<Vec<i16>> {
            None
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Mutex, OnceLock};

    type P = *mut c_void;
    #[repr(C)]
    #[derive(PartialEq)]
    struct Guid(u32, u16, u16, [u8; 8]);
    const IUNKNOWN: Guid = Guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
    const CALLBACK: Guid = Guid(0xE9F98FAC, 0x33DB, 0x4A65, [0xBB, 0x94, 0x8A, 0x82, 0xB0, 0x27, 0xAE, 0xD0]);
    const CLIP_AUDIO: Guid = Guid(0x76D4ACED, 0xE0D6, 0x45BB, [0xB5, 0x47, 0x56, 0xB7, 0x43, 0x5B, 0x2A, 0x1D]);

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Variant {
        vt: u16,
        pad: [u16; 3],
        v: u64,
        x: u64,
    }
    #[link(name = "oleaut32")]
    extern "system" {
        fn SysAllocString(s: *const u16) -> P;
        fn SysFreeString(s: P);
        fn SysStringLen(s: P) -> u32;
    }

    /// calls entry `i` of an object's table
    macro_rules! com {
        ($o:expr, $i:expr $(, $t:ty = $a:expr)*) => {{
            let o: P = $o;
            let f: unsafe extern "system" fn(P $(, $t)*) -> i32 = std::mem::transmute(*(*(o as *const *const usize)).add($i));
            f(o $(, $a)*)
        }};
    }
    /// an object of the library; released when dropped
    struct Obj(P);
    impl Drop for Obj {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    com!(self.0, 2);
                }
            }
        }
    }
    fn code(s: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*s)
    }
    struct Text(P);
    impl Text {
        fn new(s: &str) -> Text {
            let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
            Text(unsafe { SysAllocString(w.as_ptr()) })
        }
    }
    impl Drop for Text {
        fn drop(&mut self) {
            unsafe { SysFreeString(self.0) }
        }
    }
    fn read_text(t: &Text) -> String {
        if t.0.is_null() {
            return String::new();
        }
        unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(t.0 as *const u16, SysStringLen(t.0) as usize)) }
    }

    fn places() -> Vec<PathBuf> {
        let mut v = vec![];
        for base in ["ProgramFiles(x86)", "ProgramFiles", "ProgramW6432"].iter().filter_map(std::env::var_os).map(PathBuf::from) {
            let b = base.join("Blackmagic Design");
            for x in ["Blackmagic RAW Player", "Blackmagic RAW Speed Test"] {
                v.push(b.join("Blackmagic RAW").join(x).join("BlackmagicRawAPI"));
            }
            v.push(b.join("DaVinci Resolve"));
        }
        v.into_iter().map(|d| d.join("BlackmagicRawAPI.dll")).filter(|d| d.is_file()).collect()
    }
    type Make = unsafe extern "system" fn() -> P;
    fn library() -> Result<Make, String> {
        static L: OnceLock<Make> = OnceLock::new();
        if let Some(l) = L.get() {
            return Ok(*l);
        }
        // looked for again each time, so that a later installation works without a restart
        for p in places() {
            unsafe {
                // its helper files lie next to it
                let Ok(l) = libloading::os::windows::Library::load_with_flags(&p, 8) else { continue };
                let Ok(f) = l.get::<Make>(b"CreateBlackmagicRawFactoryInstance").map(|f| *f) else { continue };
                std::mem::forget(l);
                return Ok(*L.get_or_init(|| f));
            }
        }
        Err("Zum Öffnen von Blackmagic RAW fehlt die Software des Herstellers. Bitte das kostenlose „Blackmagic RAW“ von blackmagicdesign.com (Support) installieren und die Datei dann noch einmal importieren.".into())
    }

    // ------------------------------------------------------------ answers of the library

    struct Job {
        scale: u32,
        dev: RawDev,
        clip_attr: P,
        out: Option<(usize, usize, Vec<u16>)>,
        kelvin: f64,
    }
    #[repr(C)]
    struct Callback {
        table: *const [usize; 12],
        refs: AtomicU32,
        job: Mutex<Job>,
    }
    unsafe extern "system" fn query(me: P, id: *const Guid, out: *mut P) -> i32 {
        if *id == IUNKNOWN || *id == CALLBACK {
            add(me);
            *out = me;
            0
        } else {
            *out = std::ptr::null_mut();
            0x80004002u32 as i32
        }
    }
    unsafe extern "system" fn add(me: P) -> u32 {
        (*(me as *const Callback)).refs.fetch_add(1, Ordering::SeqCst) + 1
    }
    unsafe extern "system" fn release(me: P) -> u32 {
        let n = (*(me as *const Callback)).refs.fetch_sub(1, Ordering::SeqCst) - 1;
        if n == 0 {
            drop(Box::from_raw(me as *mut Callback));
        }
        n
    }
    /// writes a number in the kind the library uses for this setting
    unsafe fn set_num(at: P, key: u32, change: impl Fn(f64) -> f64) {
        let mut v = Variant::default();
        if com!(at, 3, u32 = key, *mut Variant = &mut v) != 0 {
            return;
        }
        let old = num(&v);
        let n = change(old);
        v.v = match v.vt {
            4 => (n as f32).to_bits() as u64,
            5 => n.to_bits(),
            2 => (n.round() as i16) as u16 as u64,
            3 => (n.round() as i32) as u32 as u64,
            17..=19 => n.round().max(0.0) as u64,
            _ => return,
        };
        com!(at, 4, u32 = key, *mut Variant = &mut v);
    }
    fn num(v: &Variant) -> f64 {
        match v.vt {
            4 => f32::from_bits(v.v as u32) as f64,
            5 => f64::from_bits(v.v),
            2 => v.v as u16 as i16 as f64,
            3 => v.v as u32 as i32 as f64,
            17 => v.v as u8 as f64,
            18 => v.v as u16 as f64,
            _ => v.v as u32 as f64,
        }
    }
    unsafe fn set_text(at: P, key: u32, s: &str) {
        let t = Text::new(s);
        let mut v = Variant { vt: 8, v: t.0 as u64, ..Default::default() };
        com!(at, 4, u32 = key, *mut Variant = &mut v);
    }
    unsafe extern "system" fn read_done(me: P, job: P, r: i32, frame: P) {
        let cb = &*(me as *const Callback);
        if r == 0 && !frame.is_null() {
            let mut j = cb.job.lock().unwrap();
            com!(frame, 9, u32 = j.scale);
            com!(frame, 11, u32 = code(b"16al"));
            let mut at = Obj(std::ptr::null_mut());
            if com!(frame, 8, *mut P = &mut at.0) == 0 {
                let mut v = Variant::default();
                if com!(at.0, 3, u32 = code(b"wbkv"), *mut Variant = &mut v) == 0 {
                    j.kelvin = num(&v);
                }
                if j.dev.kelvin > 0.0 {
                    set_num(at.0, code(b"wbkv"), |_| j.dev.kelvin as f64);
                }
                if j.dev.tint != 0.0 {
                    set_num(at.0, code(b"wbtn"), |o| (o + j.dev.tint as f64 * 0.5).clamp(-50.0, 50.0));
                }
                if j.dev.exposure != 0.0 {
                    set_num(at.0, code(b"expo"), |o| (o + j.dev.exposure as f64).clamp(-5.0, 5.0));
                }
            }
            let mut next = std::ptr::null_mut();
            let ok = com!(frame, 14, P = j.clip_attr, P = at.0, *mut P = &mut next) == 0;
            drop(j);
            if ok {
                if com!(next, 3) != 0 {
                    com!(next, 2);
                }
            }
        }
        com!(job, 2);
    }
    unsafe extern "system" fn picture_done(me: P, job: P, r: i32, img: P) {
        let cb = &*(me as *const Callback);
        if r == 0 && !img.is_null() {
            let (mut w, mut h, mut size, mut p, mut kind) = (0u32, 0u32, 0u32, std::ptr::null_mut::<c_void>(), 0u32);
            com!(img, 3, *mut u32 = &mut w);
            com!(img, 4, *mut u32 = &mut h);
            com!(img, 5, *mut P = &mut p);
            com!(img, 6, *mut u32 = &mut kind);
            com!(img, 8, *mut u32 = &mut size);
            let n = w as usize * h as usize * 4;
            if !p.is_null() && kind == code(b"cpub") && size as usize >= n * 2 {
                let mut v = vec![0u16; n];
                std::ptr::copy_nonoverlapping(p as *const u8, v.as_mut_ptr() as *mut u8, n * 2);
                cb.job.lock().unwrap().out = Some((w as usize, h as usize, v));
            }
        }
        com!(job, 2);
    }
    unsafe extern "system" fn sound_done(_: P, job: P, _: i32, _: P) {
        com!(job, 2);
    }
    unsafe extern "system" fn job_done(_: P, job: P, _: i32) {
        com!(job, 2);
    }
    unsafe extern "system" fn decode_done(_: P, _: P, _: i32) {}
    unsafe extern "system" fn progress(_: P, _: P, _: f32) {}
    unsafe extern "system" fn warning(_: P, _: P, _: P, _: u32, _: P) {}
    unsafe extern "system" fn prepared(_: P, _: P, _: i32) {}
    fn table() -> *const [usize; 12] {
        static T: OnceLock<[usize; 12]> = OnceLock::new();
        T.get_or_init(|| {
            [
                query as usize,
                add as usize,
                release as usize,
                read_done as usize,
                sound_done as usize,
                decode_done as usize,
                picture_done as usize,
                progress as usize,
                job_done as usize,
                warning as usize,
                warning as usize,
                prepared as usize,
            ]
        })
    }

    // ------------------------------------------------------------ a recording

    pub struct Clip {
        // dropped in this order
        attr: Obj,
        clip: Obj,
        codec: Obj,
        cb: Obj,
        _factory: Obj,
    }
    // the library may be used from any thread; a clip is used by one at a time
    unsafe impl Send for Clip {}
    impl Drop for Clip {
        fn drop(&mut self) {
            unsafe {
                com!(self.codec.0, 10);
                com!(self.codec.0, 7, P = std::ptr::null_mut());
            }
        }
    }
    impl Clip {
        pub fn open(path: &str) -> Result<Clip, String> {
            let make = library()?;
            let bad = |r: i32| format!("lässt sich nicht als Blackmagic RAW lesen (Fehler {r:08X}) – beschädigt oder aus einer neueren Kamera als die installierte Blackmagic-Software");
            unsafe {
                let f = Obj(make());
                if f.0.is_null() {
                    return Err("Die Blackmagic-RAW-Software startet nicht. Bitte neu installieren.".into());
                }
                let mut codec = Obj(std::ptr::null_mut());
                let r = com!(f.0, 3, *mut P = &mut codec.0);
                if r != 0 {
                    return Err(bad(r));
                }
                let job = Mutex::new(Job { scale: 0, dev: RawDev::default(), clip_attr: std::ptr::null_mut(), out: None, kelvin: 0.0 });
                let cb = Obj(Box::into_raw(Box::new(Callback { table: table(), refs: AtomicU32::new(1), job })) as P);
                com!(codec.0, 7, P = cb.0);
                let mut clip = Obj(std::ptr::null_mut());
                let name = Text::new(&std::path::absolute(path).map(|p| p.to_string_lossy().to_string()).unwrap_or(path.into()));
                let r = com!(codec.0, 3, P = name.0, *mut P = &mut clip.0);
                if r != 0 || clip.0.is_null() {
                    return Err(bad(r));
                }
                let mut attr = Obj(std::ptr::null_mut());
                let r = com!(clip.0, 12, *mut P = &mut attr.0);
                if r != 0 {
                    return Err(bad(r));
                }
                set_text(attr.0, code(b"gamt"), "DaVinci Wide Gamut");
                set_text(attr.0, code(b"gama"), "DaVinci Intermediate");
                set_text(attr.0, code(b"lutm"), "Disabled");
                Ok(Clip { attr, clip, codec, cb, _factory: f })
            }
        }
        pub fn info(&self) -> Info {
            let (mut w, mut h, mut fps, mut count) = (0u32, 0u32, 0f32, 0u64);
            let mut cam = Text(std::ptr::null_mut());
            unsafe {
                com!(self.clip.0, 3, *mut u32 = &mut w);
                com!(self.clip.0, 4, *mut u32 = &mut h);
                com!(self.clip.0, 5, *mut f32 = &mut fps);
                com!(self.clip.0, 6, *mut u64 = &mut count);
                com!(self.clip.0, 11, *mut P = &mut cam.0);
            }
            let s = self.sound_form();
            // 23.976024 and the like: the exact fraction
            let f = fps as f64;
            let near = (f * 1.001).round() / 1.001;
            let fps = if (f - f.round()).abs() < 0.002 { f.round() } else if (f - near).abs() < 0.002 { near } else { f };
            Info { w, h, fps, count, camera: read_text(&cam), channels: s.map_or(0, |s| s.0), rate: s.map_or(0, |s| s.1) }
        }
        /// the colour temperature set in the camera
        pub fn shot_kelvin(&mut self) -> Option<f64> {
            self.frame(0, &RawDev::default(), 64, 36)?;
            let k = unsafe { (*(self.cb.0 as *const Callback)).job.lock().unwrap().kelvin };
            (k > 1000.0).then_some(k)
        }
        pub fn frame(&mut self, i: u64, dev: &RawDev, tw: usize, th: usize) -> Option<Frame> {
            let w = {
                let mut w = 0u32;
                unsafe { com!(self.clip.0, 3, *mut u32 = &mut w) };
                w as usize
            };
            let scale = if w >= tw * 8 { b"eith" } else if w >= tw * 4 { b"qrtr" } else if w >= tw * 2 { b"half" } else { b"full" };
            unsafe {
                let cb = &*(self.cb.0 as *const Callback);
                set_num(self.attr.0, code(b"hlry"), |_| dev.recover as u8 as f64);
                *cb.job.lock().unwrap() = Job { scale: code(scale), dev: dev.clone(), clip_attr: self.attr.0, out: None, kelvin: 0.0 };
                let mut job = std::ptr::null_mut();
                if com!(self.clip.0, 18, u64 = i, *mut P = &mut job) != 0 || job.is_null() {
                    return None;
                }
                if com!(job, 3) != 0 {
                    com!(job, 2);
                    return None;
                }
                com!(self.codec.0, 10);
                let (w, h, v) = cb.job.lock().unwrap().out.take()?;
                let v = if (w, h) == (tw, th) { v } else { crate::dng::resize16(&v, w, h, tw, th) };
                Some(Frame::of16(tw, th, v))
            }
        }
        fn audio(&self) -> Option<Obj> {
            let mut a = Obj(std::ptr::null_mut());
            let r = unsafe { com!(self.clip.0, 0, *const Guid = &CLIP_AUDIO, *mut P = &mut a.0) };
            (r == 0 && !a.0.is_null()).then_some(a)
        }
        /// channels, rate, bits, length
        fn sound_form(&self) -> Option<(u32, u32, u32, u64)> {
            let a = self.audio()?;
            let (mut c, mut r, mut b, mut n) = (0u32, 0u32, 0u32, 0u64);
            unsafe {
                com!(a.0, 4, *mut u32 = &mut b);
                com!(a.0, 5, *mut u32 = &mut c);
                com!(a.0, 6, *mut u32 = &mut r);
                com!(a.0, 7, *mut u64 = &mut n);
            }
            (c > 0 && r > 0 && n > 0 && matches!(b, 16 | 24 | 32)).then_some((c, r, b, n))
        }
        /// the sound, two channels, 48 kHz
        pub fn sound(&self) -> Option<Vec<i16>> {
            let (ch, rate, bits, n) = self.sound_form()?;
            let a = self.audio()?;
            let mut out = vec![];
            let mut at = 0i64;
            let mut buf = vec![0u8; 48000 * (ch * bits / 8) as usize];
            while (at as u64) < n {
                let (mut got, mut bytes) = (0u32, 0u32);
                let r = unsafe { com!(a.0, 8, i64 = at, *mut u8 = buf.as_mut_ptr(), u32 = buf.len() as u32, u32 = 48000, *mut u32 = &mut got, *mut u32 = &mut bytes) };
                if r != 0 || got == 0 {
                    break;
                }
                stereo(&buf[..(bytes as usize).min(buf.len())], ch as usize, bits as usize, &mut out);
                at += got as i64;
            }
            Some(to_48k(out, rate))
        }
    }
}
pub use imp::Clip;

/// first two channels of whole-number samples (the upper 16 bits)
fn stereo(b: &[u8], ch: usize, bits: usize, out: &mut Vec<i16>) {
    let s = bits / 8;
    for f in b.chunks_exact(s * ch) {
        for c in [0, 1.min(ch - 1)] {
            let e = (c + 1) * s;
            out.push(i16::from_le_bytes([f[e - 2], f[e - 1]]));
        }
    }
}
fn to_48k(s: Vec<i16>, rate: u32) -> Vec<i16> {
    if rate == 48000 || s.len() < 4 {
        return s;
    }
    let n = s.len() / 2;
    let k = rate as f64 / 48000.0;
    (0..(n as f64 / k) as usize)
        .flat_map(|i| {
            let p = i as f64 * k;
            let j = (p as usize).min(n - 1);
            let t = p - j as f64;
            [0, 1].map(|c| (s[j * 2 + c] as f64 * (1.0 - t) + s[(j + 1).min(n - 1) * 2 + c] as f64 * t).round() as i16)
        })
        .collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    /// the example that comes with the maker's speed test
    pub fn example() -> Option<String> {
        let p = std::path::Path::new(&std::env::var_os("ProgramFiles(x86)")?).join("Blackmagic Design/Blackmagic RAW/Blackmagic RAW Speed Test/profile.braw");
        p.is_file().then(|| p.to_string_lossy().to_string())
    }
    fn mean(f: &Frame) -> [f64; 3] {
        let mut s = [0.0; 3];
        for p in f.deep.chunks_exact(4) {
            for k in 0..3 {
                s[k] += p[k] as f64 / 65535.0;
            }
        }
        s.map(|v| v / (f.w * f.h) as f64)
    }
    #[test]
    fn sound_becomes_stereo_48k() {
        let mut o = vec![];
        stereo(&[9, 1, 0, 9, 2, 0, 9, 3, 0], 3, 24, &mut o);
        assert_eq!(o, [1, 2]);
        o.clear();
        stereo(&[5, 0, 6, 0], 1, 16, &mut o);
        assert_eq!(o, [5, 5, 6, 6]);
        assert_eq!(to_48k(vec![0, 0, 100, 100, 200, 200, 300, 300], 24000).len(), 16);
        assert_eq!(to_48k(vec![0, 0, 100, 100, 200, 200, 300, 300], 24000)[2], 50);
    }
    #[test]
    fn reads_a_recording_of_the_camera() {
        let Some(p) = example() else { return };
        let mut c = Clip::open(&p).unwrap();
        let i = c.info();
        assert_eq!((i.w, i.h, i.fps, i.count), (4608, 2592, 60.0, 4));
        assert!(i.camera.contains("URSA"), "{}", i.camera);
        println!("Kelvin {:?}, Ton {} Kanäle {} Hz", c.shot_kelvin(), i.channels, i.rate);
        for (w, h) in [(4608, 2592), (1920, 1080), (640, 360), (322, 182)] {
            let t = std::time::Instant::now();
            for k in 0..4 {
                let f = c.frame(k, &RawDev::default(), w, h).unwrap();
                assert_eq!((f.w, f.h), (w, h));
            }
            println!("{w}x{h}: {:.0} ms je Bild", t.elapsed().as_secs_f64() * 250.0);
        }
        let d = RawDev::default();
        let mut m = |r: RawDev| mean(&c.frame(1, &r, 640, 360).unwrap());
        let a = m(d.clone());
        let b = m(RawDev { exposure: 1.0, ..d.clone() });
        println!("{a:?} {b:?}");
        assert!(b[1] > a[1] + 0.02);
        // a warmer lamp is assumed: the picture turns bluer
        let (lo, hi) = (m(RawDev { kelvin: 3000.0, ..d.clone() }), m(RawDev { kelvin: 9000.0, ..d.clone() }));
        assert!(lo[2] - lo[0] > hi[2] - hi[0] + 0.05, "{lo:?} {hi:?}");
        // green light: the picture turns to magenta, as with DNG
        let g = m(RawDev { tint: 60.0, ..d.clone() });
        assert!(g[1] - (g[0] + g[2]) / 2.0 < a[1] - (a[0] + a[2]) / 2.0 - 0.005, "{g:?} {a:?}");
        assert!(c.frame(99, &d, 64, 36).is_none());
        // the settings do not stick
        assert_eq!(mean(&c.frame(1, &d, 640, 360).unwrap()), a);
    }
    #[test]
    fn damaged_files_are_refused() {
        let Some(p) = example() else { return };
        let b = std::fs::read(&p).unwrap();
        let d = std::env::temp_dir().join(format!("sw_braw_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for (i, x) in [vec![], b[..5000].to_vec(), b[..b.len() / 2].to_vec(), vec![7u8; 100000]].iter().enumerate() {
            let f = d.join(format!("{i}.braw"));
            std::fs::write(&f, x).unwrap();
            if let Ok(mut c) = Clip::open(&f.to_string_lossy()) {
                c.frame(3, &RawDev::default(), 320, 180);
            }
        }
        // noise in the picture data
        let mut x = b.clone();
        for k in (x.len() / 3..x.len() / 2).step_by(97) {
            x[k] ^= 0x5a;
        }
        let f = d.join("noise.braw");
        std::fs::write(&f, x).unwrap();
        if let Ok(mut c) = Clip::open(&f.to_string_lossy()) {
            for k in 0..4 {
                c.frame(k, &RawDev::default(), 320, 180);
            }
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
