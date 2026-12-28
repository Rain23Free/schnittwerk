//! Runs an OpenFX image effect in a process of its own (`Schnittwerk.exe --ofx-host FILE`).
//! A plugin that crashes or hangs therefore never takes the editor with it.
//! Commands come as JSON lines on stdin, answers go out as JSON lines; pictures travel through
//! shared memory. Interface: OpenFX 1.4/1.5 (BSD-3-Clause, Contributors to the OpenFX project).
#![allow(clippy::missing_safety_doc)]
use serde_json::{json, Value};
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr, CString};
use std::io::{BufRead, Write};
use std::sync::{Condvar, Mutex};

type P = *mut c_void;
type S = *const c_char;
const OK: i32 = 0;
const FAILED: i32 = 1;
const UNKNOWN: i32 = 3;
const UNSUPPORTED: i32 = 5;
const EXISTS: i32 = 6;
const BAD_HANDLE: i32 = 9;
const BAD_INDEX: i32 = 10;
const REPLY_DEFAULT: i32 = 14;

// ---------------------------------------------------------------- shared memory

pub struct Shared {
    map: P,
    pub ptr: *mut u8,
    pub len: usize,
}
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}
extern "system" {
    fn CreateFileMappingW(f: P, sec: P, prot: u32, hi: u32, lo: u32, name: *const u16) -> P;
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> P;
    fn MapViewOfFile(m: P, access: u32, hi: u32, lo: u32, n: usize) -> P;
    fn UnmapViewOfFile(p: P) -> i32;
    fn CloseHandle(h: P) -> i32;
    fn GetStdHandle(n: u32) -> P;
    fn SetStdHandle(n: u32, h: P) -> i32;
    fn SetErrorMode(m: u32) -> u32;
}
#[link(name = "user32")]
extern "system" {
    fn PeekMessageW(m: *mut [u64; 6], w: P, a: u32, b: u32, remove: u32) -> i32;
    fn TranslateMessage(m: *const [u64; 6]) -> i32;
    fn DispatchMessageW(m: *const [u64; 6]) -> isize;
}
impl Shared {
    pub fn create(name: &str, len: usize) -> Option<Shared> {
        let n: Vec<u16> = name.encode_utf16().chain([0]).collect();
        unsafe {
            let map = CreateFileMappingW(usize::MAX as P, std::ptr::null_mut(), 4, (len as u64 >> 32) as u32, len as u32, n.as_ptr());
            Self::view(map, len)
        }
    }
    pub fn open(name: &str, len: usize) -> Option<Shared> {
        let n: Vec<u16> = name.encode_utf16().chain([0]).collect();
        unsafe { Self::view(OpenFileMappingW(0xF001F, 0, n.as_ptr()), len) }
    }
    unsafe fn view(map: P, len: usize) -> Option<Shared> {
        if map.is_null() {
            return None;
        }
        let ptr = MapViewOfFile(map, 0xF001F, 0, 0, len) as *mut u8;
        if ptr.is_null() {
            CloseHandle(map);
            return None;
        }
        Some(Shared { map, ptr, len })
    }
}
impl Drop for Shared {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.ptr as P);
            CloseHandle(self.map);
        }
    }
}

// ---------------------------------------------------------------- properties

#[derive(Clone)]
enum V {
    P(usize),
    S(CString),
    D(f64),
    I(i32),
}
#[derive(Default)]
struct Props(Mutex<HashMap<String, Vec<V>>>);
fn cs(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}
impl Props {
    fn set(&self, k: &str, v: Vec<V>) {
        self.0.lock().unwrap().insert(k.into(), v);
    }
    fn i(&self, k: &str, v: i32) {
        self.set(k, vec![V::I(v)]);
    }
    fn s(&self, k: &str, v: &str) {
        self.set(k, vec![V::S(cs(v))]);
    }
    fn d(&self, k: &str, v: &[f64]) {
        self.set(k, v.iter().map(|x| V::D(*x)).collect());
    }
    fn p(&self, k: &str, v: usize) {
        self.set(k, vec![V::P(v)]);
    }
    fn dup(&self) -> Props {
        Props(Mutex::new(self.0.lock().unwrap().clone()))
    }
    fn get(&self, k: &str) -> Vec<V> {
        self.0.lock().unwrap().get(k).cloned().unwrap_or_default()
    }
    fn strs(&self, k: &str) -> Vec<String> {
        self.get(k).iter().filter_map(|v| if let V::S(s) = v { Some(text(s)) } else { None }).collect()
    }
    fn str(&self, k: &str) -> String {
        self.strs(k).into_iter().next().unwrap_or_default()
    }
    fn nums(&self, k: &str) -> Vec<f64> {
        self.get(k)
            .iter()
            .filter_map(|v| match v {
                V::D(d) => Some(*d),
                V::I(i) => Some(*i as f64),
                _ => None,
            })
            .collect()
    }
    fn num(&self, k: &str, or: f64) -> f64 {
        self.nums(k).first().copied().unwrap_or(or)
    }
    fn handle(&self) -> P {
        self as *const Props as P
    }
}
/// UTF-8, otherwise the Windows western code page
fn text(s: &CStr) -> String {
    match s.to_str() {
        Ok(t) => t.into(),
        Err(_) => s.to_bytes().iter().map(|b| *b as char).collect(),
    }
}
unsafe fn st(p: S) -> String {
    if p.is_null() {
        String::new()
    } else {
        text(CStr::from_ptr(p))
    }
}
unsafe fn props<'a>(h: P) -> Option<&'a Props> {
    (h as *const Props).as_ref()
}
unsafe fn put(h: P, k: S, i: i32, v: V) -> i32 {
    let Some(p) = props(h) else { return BAD_HANDLE };
    if i < 0 {
        return BAD_INDEX;
    }
    let mut m = p.0.lock().unwrap();
    let e = m.entry(st(k)).or_default();
    let i = i as usize;
    while e.len() <= i {
        e.push(match v {
            V::P(_) => V::P(0),
            V::S(_) => V::S(CString::default()),
            V::D(_) => V::D(0.0),
            V::I(_) => V::I(0),
        });
    }
    e[i] = v;
    OK
}
unsafe fn take(h: P, k: S, i: i32) -> Result<V, i32> {
    let p = props(h).ok_or(BAD_HANDLE)?;
    let m = p.0.lock().unwrap();
    let Some(e) = m.get(&st(k)) else {
        if std::env::var("SW_OFX_LOG").is_ok() {
            eprintln!("Eigenschaft fehlt: {}", st(k));
        }
        return Err(UNKNOWN);
    };
    e.get(i.max(0) as usize).cloned().ok_or(BAD_INDEX)
}
extern "C" fn set_ptr(h: P, k: S, i: i32, v: P) -> i32 {
    unsafe { put(h, k, i, V::P(v as usize)) }
}
extern "C" fn set_str(h: P, k: S, i: i32, v: S) -> i32 {
    unsafe { put(h, k, i, V::S(if v.is_null() { CString::default() } else { CStr::from_ptr(v).to_owned() })) }
}
extern "C" fn set_dbl(h: P, k: S, i: i32, v: f64) -> i32 {
    unsafe { put(h, k, i, V::D(v)) }
}
extern "C" fn set_int(h: P, k: S, i: i32, v: i32) -> i32 {
    unsafe { put(h, k, i, V::I(v)) }
}
macro_rules! set_n {
    ($n:ident, $t:ty, $f:ident) => {
        extern "C" fn $n(h: P, k: S, n: i32, v: *const $t) -> i32 {
            for i in 0..n {
                let r = $f(h, k, i, unsafe { *v.add(i as usize) });
                if r != OK {
                    return r;
                }
            }
            OK
        }
    };
}
set_n!(set_ptr_n, P, set_ptr);
set_n!(set_str_n, S, set_str);
set_n!(set_dbl_n, f64, set_dbl);
set_n!(set_int_n, i32, set_int);
extern "C" fn get_ptr(h: P, k: S, i: i32, o: *mut P) -> i32 {
    unsafe {
        match take(h, k, i) {
            Ok(V::P(p)) => *o = p as P,
            Ok(_) => return FAILED,
            Err(e) => return e,
        }
    }
    OK
}
extern "C" fn get_str(h: P, k: S, i: i32, o: *mut S) -> i32 {
    unsafe {
        let Some(p) = props(h) else { return BAD_HANDLE };
        let m = p.0.lock().unwrap();
        // the text stays in the property set, so the pointer is valid as long as it is not replaced
        match m.get(&st(k)).map(|e| e.get(i.max(0) as usize)) {
            Some(Some(V::S(s))) => *o = s.as_ptr(),
            Some(Some(_)) => return FAILED,
            Some(None) => return BAD_INDEX,
            None => return UNKNOWN,
        }
    }
    OK
}
extern "C" fn get_dbl(h: P, k: S, i: i32, o: *mut f64) -> i32 {
    unsafe {
        match take(h, k, i) {
            Ok(V::D(d)) => *o = d,
            Ok(V::I(d)) => *o = d as f64,
            Ok(_) => return FAILED,
            Err(e) => return e,
        }
    }
    OK
}
extern "C" fn get_int(h: P, k: S, i: i32, o: *mut i32) -> i32 {
    unsafe {
        match take(h, k, i) {
            Ok(V::I(d)) => *o = d,
            Ok(V::D(d)) => *o = d as i32,
            Ok(_) => return FAILED,
            Err(e) => return e,
        }
    }
    OK
}
macro_rules! get_n {
    ($n:ident, $t:ty, $f:ident) => {
        extern "C" fn $n(h: P, k: S, n: i32, o: *mut $t) -> i32 {
            for i in 0..n {
                let r = $f(h, k, i, unsafe { o.add(i as usize) });
                if r != OK {
                    return r;
                }
            }
            OK
        }
    };
}
get_n!(get_ptr_n, P, get_ptr);
get_n!(get_str_n, S, get_str);
get_n!(get_dbl_n, f64, get_dbl);
get_n!(get_int_n, i32, get_int);
extern "C" fn prop_reset(h: P, k: S) -> i32 {
    unsafe {
        let Some(p) = props(h) else { return BAD_HANDLE };
        // back to the default: lists are empty but still known (plugins ask for their length next)
        let mut m = p.0.lock().unwrap();
        let Some(e) = m.get_mut(&st(k)) else { return UNKNOWN };
        let list = st(k).starts_with("OfxParamPropChoice");
        e.truncate(if list { 0 } else { e.len() });
        for v in e.iter_mut() {
            *v = match v {
                V::P(_) => V::P(0),
                V::S(_) => V::S(CString::default()),
                V::D(_) => V::D(0.0),
                V::I(_) => V::I(0),
            };
        }
    }
    OK
}
extern "C" fn prop_dim(h: P, k: S, o: *mut i32) -> i32 {
    unsafe {
        let Some(p) = props(h) else { return BAD_HANDLE };
        let m = p.0.lock().unwrap();
        let Some(e) = m.get(&st(k)) else {
            *o = 0;
            return UNKNOWN;
        };
        *o = e.len() as i32;
    }
    OK
}
#[repr(C)]
struct Table<const N: usize>([usize; N]);

// ---------------------------------------------------------------- effects, parameters, clips

enum Val {
    None,
    D(Vec<f64>),
    I(Vec<i32>),
    S(CString),
    /// parametric curves: control points per curve
    C(Vec<Vec<(f64, f64)>>),
}
struct Param {
    name: String,
    ty: String,
    props: Props,
    val: Mutex<Val>,
}
struct ParamSet {
    props: Props,
    // boxed: plugins keep the addresses
    #[allow(clippy::vec_box)]
    list: Mutex<Vec<Box<Param>>>,
}
struct Clip {
    name: String,
    props: Props,
}
struct Effect {
    props: Props,
    params: ParamSet,
    #[allow(clippy::vec_box)]
    clips: Mutex<Vec<Box<Clip>>>,
}
impl Param {
    /// (dimension, is a whole number); None = text or without value
    fn dims(ty: &str) -> Option<(usize, bool)> {
        Some(match ty {
            "OfxParamTypeDouble" => (1, false),
            "OfxParamTypeDouble2D" => (2, false),
            "OfxParamTypeDouble3D" | "OfxParamTypeRGB" => (3, false),
            "OfxParamTypeRGBA" => (4, false),
            "OfxParamTypeInteger" | "OfxParamTypeBoolean" | "OfxParamTypeChoice" => (1, true),
            "OfxParamTypeInteger2D" => (2, true),
            "OfxParamTypeInteger3D" => (3, true),
            _ => return None,
        })
    }
    fn reset(&self) {
        let d = self.props.nums("OfxParamPropDefault");
        let v = match (Self::dims(&self.ty), self.ty.as_str()) {
            (Some((n, false)), _) => Val::D((0..n).map(|i| d.get(i).copied().unwrap_or(0.0)).collect()),
            (Some((n, true)), _) => Val::I((0..n).map(|i| d.get(i).copied().unwrap_or(0.0) as i32).collect()),
            (_, "OfxParamTypeString" | "OfxParamTypeCustom" | "OfxParamTypeStrChoice") => Val::S(cs(&self.props.str("OfxParamPropDefault"))),
            (_, "OfxParamTypeParametric") => match &*self.val.lock().unwrap() {
                Val::C(c) => Val::C(c.clone()),
                _ => Val::C(vec![vec![(0.0, 0.0), (1.0, 1.0)]; self.props.num("OfxParamPropParametricDimension", 1.0).max(1.0) as usize]),
            },
            _ => Val::None,
        };
        *self.val.lock().unwrap() = v;
    }
    /// differs from the plugin's own setting
    fn changed(&self) -> bool {
        let d = self.props.nums("OfxParamPropDefault");
        match &*self.val.lock().unwrap() {
            Val::None => false,
            Val::D(v) => v.iter().enumerate().any(|(i, x)| *x != d.get(i).copied().unwrap_or(0.0)),
            Val::I(v) => v.iter().enumerate().any(|(i, x)| *x as f64 != d.get(i).copied().unwrap_or(0.0)),
            Val::S(s) => text(s) != self.props.str("OfxParamPropDefault"),
            Val::C(_) => true,
        }
    }
    fn json(&self) -> Value {
        match &*self.val.lock().unwrap() {
            Val::None => Value::Null,
            Val::D(v) => json!(v.iter().map(|x| if x.is_finite() { *x } else { 0.0 }).collect::<Vec<_>>()),
            Val::I(v) => json!(v),
            Val::S(s) => json!(text(s)),
            Val::C(c) => json!({ "c": c }),
        }
    }
    /// true = changed
    fn load(&self, v: &Value) -> bool {
        let mut cur = self.val.lock().unwrap();
        let new = match &*cur {
            Val::D(o) => {
                let n: Vec<f64> = v.as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default();
                if n.len() != o.len() || n == *o {
                    return false;
                }
                Val::D(n)
            }
            Val::I(o) => {
                let n: Vec<i32> = v.as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as i32).collect()).unwrap_or_default();
                if n.len() != o.len() || n == *o {
                    return false;
                }
                Val::I(n)
            }
            Val::S(o) => {
                let Some(t) = v.as_str() else { return false };
                let n = cs(t);
                if n == *o {
                    return false;
                }
                Val::S(n)
            }
            Val::C(_) => match v.get("c").and_then(|c| serde_json::from_value::<Vec<Vec<(f64, f64)>>>(c.clone()).ok()) {
                Some(c) => Val::C(c),
                None => return false,
            },
            Val::None => return false,
        };
        *cur = new;
        true
    }
}
impl ParamSet {
    fn find(&self, n: &str) -> Option<*const Param> {
        self.list.lock().unwrap().iter().find(|p| p.name == n).map(|p| &**p as *const Param)
    }
}
impl Effect {
    fn new() -> Box<Effect> {
        let e = Box::new(Effect { props: Props::default(), params: ParamSet { props: Props::default(), list: Mutex::new(vec![]) }, clips: Mutex::new(vec![]) });
        e.props.s("OfxPropType", "OfxTypeImageEffect");
        for k in ["OfxPropLabel", "OfxPropShortLabel", "OfxPropLongLabel", "OfxImageEffectPluginPropGrouping", "OfxPropPluginDescription", "OfxPropVersionLabel"] {
            e.props.s(k, "");
        }
        for k in ["OfxImageEffectPropSupportsMultiResolution", "OfxImageEffectPropSupportsTiles"] {
            e.props.i(k, 1);
        }
        for k in [
            "OfxImageEffectPluginPropSingleInstance",
            "OfxImageEffectPropTemporalClipAccess",
            "OfxImageEffectPropMultipleClipDepths",
            "OfxImageEffectPropSupportsMultipleClipPARs",
            "OfxImageEffectPluginPropHostFrameThreading",
            "OfxImageEffectPluginPropFieldRenderTwiceAlways",
            "OfxImageEffectInstancePropSequentialRender",
        ] {
            e.props.i(k, 0);
        }
        e.props.s("OfxImageEffectPluginRenderThreadSafety", "OfxImageEffectRenderInstanceSafe");
        for k in ["OfxImageEffectPropSupportedContexts", "OfxImageEffectPropSupportedPixelDepths", "OfxImageEffectPropClipPreferencesSlaveParam", "OfxPluginPropParamPageOrder"] {
            e.props.set(k, vec![]);
        }
        e.props.set("OfxPropVersion", vec![V::I(1), V::I(0)]);
        e.props.set("OfxPropIcon", vec![V::S(CString::default()), V::S(CString::default())]);
        for k in ["OfxImageEffectPluginPropOverlayInteractV1", "OfxImageEffectPluginPropOverlayInteractV2"] {
            e.props.p(k, 0);
        }
        for k in ["OfxImageEffectPropCudaRenderSupported", "OfxImageEffectPropCudaStreamSupported", "OfxImageEffectPropOpenCLRenderSupported", "OfxImageEffectPropOpenGLRenderSupported", "OfxImageEffectPropMetalRenderSupported"] {
            e.props.s(k, "false");
        }
        e.props.s("OfxImageEffectPropCPURenderSupported", "true");
        e.props.p("OfxPropInstanceData", 0);
        e.params.props.i("OfxPropParamSetNeedsSyncing", 0);
        e.params.props.set("OfxPluginPropParamPageOrder", vec![]);
        e
    }
    /// instance with the parameters and clips of a description
    fn instance(d: &Effect, id: S, w: f64, h: f64, fps: f64, len: f64) -> Box<Effect> {
        let e = Box::new(Effect { props: d.props.dup(), params: ParamSet { props: d.params.props.dup(), list: Mutex::new(vec![]) }, clips: Mutex::new(vec![]) });
        e.props.s("OfxPropType", "OfxTypeImageEffectInstance");
        e.props.p("OfxImageEffectPropPluginHandle", d as *const Effect as usize);
        e.props.set("OfxPluginPropIdentifier", vec![V::S(unsafe { CStr::from_ptr(id) }.to_owned())]);
        e.props.d("OfxImageEffectPropProjectSize", &[w, h]);
        e.props.d("OfxImageEffectPropProjectExtent", &[w, h]);
        e.props.d("OfxImageEffectPropProjectOffset", &[0.0, 0.0]);
        e.props.d("OfxImageEffectPropPixelAspectRatio", &[1.0]);
        e.props.d("OfxImageEffectInstancePropEffectDuration", &[len]);
        e.props.d("OfxImageEffectPropFrameRate", &[fps]);
        e.props.i("OfxPropIsInteractive", 1);
        for p in d.params.list.lock().unwrap().iter() {
            let q = Box::new(Param { name: p.name.clone(), ty: p.ty.clone(), props: p.props.dup(), val: Mutex::new(Val::None) });
            q.props.s("OfxPropType", "OfxTypeParameterInstance");
            if let Val::C(c) = &*p.val.lock().unwrap() {
                *q.val.lock().unwrap() = Val::C(c.clone());
            }
            q.reset();
            e.params.list.lock().unwrap().push(q);
        }
        for c in d.clips.lock().unwrap().iter() {
            let q = Box::new(Clip { name: c.name.clone(), props: c.props.dup() });
            let p = &q.props;
            p.s("OfxPropType", "OfxTypeClip");
            p.i("OfxImageClipPropConnected", (c.name == "Source" || c.name == "Output") as i32);
            for k in ["OfxImageEffectPropPixelDepth", "OfxImageClipPropUnmappedPixelDepth"] {
                p.s(k, "OfxBitDepthFloat");
            }
            for k in ["OfxImageEffectPropComponents", "OfxImageClipPropUnmappedComponents"] {
                p.s(k, "OfxImageComponentRGBA");
            }
            p.s("OfxImageEffectPropPreMultiplication", "OfxImageAlphaUnPremultiplied");
            for k in ["OfxImagePropPixelAspectRatio", "OfxImageEffectPropPixelAspectRatio"] {
                p.d(k, &[1.0]);
            }
            for k in ["OfxImageEffectPropFrameRate", "OfxImageEffectPropUnmappedFrameRate"] {
                p.d(k, &[fps]);
            }
            for k in ["OfxImageEffectPropFrameRange", "OfxImageEffectPropUnmappedFrameRange"] {
                p.d(k, &[0.0, (len - 1.0).max(0.0)]);
            }
            p.s("OfxImageClipPropFieldOrder", "OfxFieldNone");
            p.i("OfxImageClipPropContinuousSamples", 0);
            e.clips.lock().unwrap().push(q);
        }
        e
    }
    fn handle(&self) -> P {
        self as *const Effect as P
    }
}
unsafe fn eff<'a>(h: P) -> Option<&'a Effect> {
    (h as *const Effect).as_ref()
}

extern "C" fn e_props(h: P, o: *mut P) -> i32 {
    unsafe {
        let Some(e) = eff(h) else { return BAD_HANDLE };
        *o = e.props.handle();
    }
    OK
}
extern "C" fn e_params(h: P, o: *mut P) -> i32 {
    unsafe {
        let Some(e) = eff(h) else { return BAD_HANDLE };
        *o = &e.params as *const ParamSet as P;
    }
    OK
}
extern "C" fn clip_define(h: P, n: S, o: *mut P) -> i32 {
    unsafe {
        let Some(e) = eff(h) else { return BAD_HANDLE };
        let name = st(n);
        let c = Box::new(Clip { name: name.clone(), props: Props::default() });
        c.props.s("OfxPropType", "OfxTypeClip");
        c.props.s("OfxPropName", &name);
        for k in ["OfxPropLabel", "OfxPropShortLabel", "OfxPropLongLabel"] {
            c.props.s(k, &name);
        }
        c.props.set("OfxImageEffectPropSupportedComponents", vec![]);
        for k in ["OfxImageEffectPropTemporalClipAccess", "OfxImageClipPropOptional", "OfxImageClipPropIsMask"] {
            c.props.i(k, 0);
        }
        c.props.i("OfxImageEffectPropSupportsTiles", 1);
        c.props.s("OfxImageClipPropFieldExtraction", "OfxFieldDoubled");
        if !o.is_null() {
            *o = c.props.handle();
        }
        e.clips.lock().unwrap().push(c);
    }
    OK
}
extern "C" fn clip_handle(h: P, n: S, o: *mut P, pr: *mut P) -> i32 {
    unsafe {
        let Some(e) = eff(h) else { return BAD_HANDLE };
        let name = st(n);
        let l = e.clips.lock().unwrap();
        let Some(c) = l.iter().find(|c| c.name == name) else { return BAD_HANDLE };
        if !o.is_null() {
            *o = &**c as *const Clip as P;
        }
        if !pr.is_null() {
            *pr = c.props.handle();
        }
    }
    OK
}
extern "C" fn clip_props(h: P, o: *mut P) -> i32 {
    unsafe {
        let Some(c) = (h as *const Clip).as_ref() else { return BAD_HANDLE };
        *o = c.props.handle();
    }
    OK
}

/// pictures of the running render call
#[derive(Default)]
struct Job {
    w: i32,
    h: i32,
    scale: f64,
    time: f64,
    /// (time, address)
    src: Vec<(f64, usize)>,
    out: usize,
    first: f64,
    last: f64,
}
static JOB: Mutex<Option<Job>> = Mutex::new(None);

extern "C" fn clip_image(h: P, t: f64, _r: *const [f64; 4], o: *mut P) -> i32 {
    unsafe {
        let Some(c) = (h as *const Clip).as_ref() else { return BAD_HANDLE };
        *o = std::ptr::null_mut();
        let j = JOB.lock().unwrap();
        let Some(j) = &*j else { return FAILED };
        let data = match c.name.as_str() {
            "Output" => j.out,
            "Source" => match j.src.iter().min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs())) {
                Some(s) => s.1,
                None => return FAILED,
            },
            _ => return FAILED,
        };
        if data == 0 {
            return FAILED;
        }
        let p = Box::new(Props::default());
        p.s("OfxPropType", "OfxTypeImage");
        p.p("OfxImagePropData", data);
        p.s("OfxImageEffectPropPixelDepth", "OfxBitDepthFloat");
        p.s("OfxImageEffectPropComponents", "OfxImageComponentRGBA");
        p.s("OfxImageEffectPropPreMultiplication", "OfxImageAlphaUnPremultiplied");
        p.d("OfxImageEffectPropRenderScale", &[j.scale, j.scale]);
        p.d("OfxImagePropPixelAspectRatio", &[1.0]);
        for k in ["OfxImagePropBounds", "OfxImagePropRegionOfDefinition"] {
            p.set(k, vec![V::I(0), V::I(0), V::I(j.w), V::I(j.h)]);
        }
        p.i("OfxImagePropRowBytes", j.w * 16);
        p.s("OfxImagePropField", "OfxFieldNone");
        p.s("OfxImagePropUniqueIdentifier", &format!("{}_{t}_{data}", c.name));
        *o = Box::into_raw(p) as P;
    }
    OK
}
extern "C" fn clip_release(h: P) -> i32 {
    if h.is_null() {
        return BAD_HANDLE;
    }
    drop(unsafe { Box::from_raw(h as *mut Props) });
    OK
}
extern "C" fn clip_rod(h: P, _t: f64, o: *mut [f64; 4]) -> i32 {
    unsafe {
        if h.is_null() {
            return BAD_HANDLE;
        }
        match &*JOB.lock().unwrap() {
            Some(j) => *o = [0.0, 0.0, j.w as f64 / j.scale, j.h as f64 / j.scale],
            None => return FAILED,
        }
    }
    OK
}
extern "C" fn abort(_h: P) -> i32 {
    0
}
extern "C" fn mem_alloc(_h: P, n: usize, o: *mut P) -> i32 {
    unsafe {
        let l = std::alloc::Layout::from_size_align_unchecked(n + 64, 64);
        let p = std::alloc::alloc(l);
        if p.is_null() {
            return 8;
        }
        *(p as *mut usize) = n + 64;
        *o = p.add(64) as P;
    }
    OK
}
extern "C" fn mem_free(p: P) -> i32 {
    if !p.is_null() {
        unsafe {
            let b = (p as *mut u8).sub(64);
            std::alloc::dealloc(b, std::alloc::Layout::from_size_align_unchecked(*(b as *mut usize), 64));
        }
    }
    OK
}
extern "C" fn mem_lock(p: P, o: *mut P) -> i32 {
    unsafe { *o = p };
    OK
}
extern "C" fn mem_unlock(_p: P) -> i32 {
    OK
}

extern "C" fn param_define(h: P, ty: S, n: S, o: *mut P) -> i32 {
    unsafe {
        let Some(s) = (h as *const ParamSet).as_ref() else { return BAD_HANDLE };
        let (ty, name) = (st(ty), st(n));
        if s.find(&name).is_some() {
            return EXISTS;
        }
        let known = Param::dims(&ty).is_some() || ["String", "Custom", "StrChoice", "Group", "Page", "PushButton", "Parametric", "Bytes"].iter().any(|k| ty == format!("OfxParamType{k}"));
        if !known {
            return UNSUPPORTED;
        }
        let p = Box::new(Param { name: name.clone(), ty: ty.clone(), props: Props::default(), val: Mutex::new(Val::None) });
        let q = &p.props;
        q.s("OfxPropType", "OfxTypeParameter");
        q.s("OfxPropName", &name);
        q.s("OfxParamPropType", &ty);
        for k in ["OfxPropLabel", "OfxPropShortLabel", "OfxPropLongLabel", "OfxParamPropScriptName"] {
            q.s(k, &name);
        }
        q.s("OfxParamPropHint", "");
        q.s("OfxParamPropParent", "");
        q.i("OfxParamPropSecret", 0);
        q.i("OfxParamPropEnabled", 1);
        q.i("OfxParamPropCanUndo", 1);
        q.p("OfxParamPropDataPtr", 0);
        q.i("OfxParamPropAnimates", 1);
        q.i("OfxParamPropIsAnimating", 0);
        q.i("OfxParamPropIsAutoKeying", 0);
        q.i("OfxParamPropPersistant", 1);
        q.i("OfxParamPropEvaluateOnChange", 1);
        q.i("OfxParamPropPluginMayWrite", 0);
        q.s("OfxParamPropCacheInvalidation", "OfxParamInvalidateValueChange");
        q.p("OfxParamPropInteractV1", 0);
        q.set("OfxPropIcon", vec![V::S(CString::default()), V::S(CString::default())]);
        if let Some((n, int)) = Param::dims(&ty) {
            let v = |d: f64| (0..n).map(|_| if int { V::I(d as i32) } else { V::D(d) }).collect::<Vec<_>>();
            q.set("OfxParamPropDefault", v(0.0));
            let (lo, hi) = if ty.contains("RGB") { (0.0, 1.0) } else if int { (i32::MIN as f64, i32::MAX as f64) } else { (-f64::MAX, f64::MAX) };
            for (k, d) in [("Min", lo), ("Max", hi), ("DisplayMin", lo), ("DisplayMax", hi)] {
                q.set(&format!("OfxParamProp{k}"), v(d));
            }
            if !int {
                q.d("OfxParamPropIncrement", &[1.0]);
                q.i("OfxParamPropDigits", 2);
                q.s("OfxParamPropDoubleType", "OfxParamDoubleTypePlain");
                q.s("OfxParamPropDefaultCoordinateSystem", "OfxParamCoordinatesCanonical");
                q.i("OfxParamPropShowTimeMarker", 0);
                q.i("OfxParamPropUseHostOverlayHandle", 0);
            }
            q.set("OfxParamPropDimensionLabel", ["x", "y", "z", "a"][..n].iter().map(|s| V::S(cs(s))).collect());
        }
        match ty.as_str() {
            "OfxParamTypeChoice" | "OfxParamTypeStrChoice" => {
                q.set("OfxParamPropChoiceOption", vec![]);
                q.set("OfxParamPropChoiceEnum", vec![]);
                q.set("OfxParamPropChoiceOrder", vec![]);
                q.i("OfxParamPropAnimates", 0);
            }
            "OfxParamTypeGroup" => q.i("OfxParamPropGroupOpen", 1),
            "OfxParamTypePage" => q.set("OfxParamPropPageChild", vec![]),
            "OfxParamTypeString" => {
                q.s("OfxParamPropStringMode", "OfxParamStringIsSingleLine");
                q.i("OfxParamPropStringFilePathExists", 1);
            }
            "OfxParamTypeParametric" => {
                q.i("OfxParamPropParametricDimension", 1);
                q.d("OfxParamPropParametricRange", &[0.0, 1.0]);
                q.set("OfxParamPropParametricUIColour", vec![]);
                q.p("OfxParamPropParametricInteractBackground", 0);
                *p.val.lock().unwrap() = Val::C(vec![vec![(0.0, 0.0), (1.0, 1.0)]]);
            }
            _ => {}
        }
        if matches!(ty.as_str(), "OfxParamTypeString" | "OfxParamTypeCustom" | "OfxParamTypeStrChoice") {
            q.s("OfxParamPropDefault", "");
            q.i("OfxParamPropAnimates", 0);
        }
        if !o.is_null() {
            *o = q.handle();
        }
        s.list.lock().unwrap().push(p);
    }
    OK
}
extern "C" fn param_handle(h: P, n: S, o: *mut P, pr: *mut P) -> i32 {
    unsafe {
        let Some(s) = (h as *const ParamSet).as_ref() else { return BAD_HANDLE };
        let Some(p) = s.find(&st(n)) else { return UNKNOWN };
        if !o.is_null() {
            *o = p as P;
        }
        if !pr.is_null() {
            *pr = (*p).props.handle();
        }
    }
    OK
}
extern "C" fn paramset_props(h: P, o: *mut P) -> i32 {
    unsafe {
        let Some(s) = (h as *const ParamSet).as_ref() else { return BAD_HANDLE };
        *o = s.props.handle();
    }
    OK
}
extern "C" fn param_props(h: P, o: *mut P) -> i32 {
    unsafe {
        let Some(s) = (h as *const Param).as_ref() else { return BAD_HANDLE };
        *o = s.props.handle();
    }
    OK
}
// The following functions have a variable argument list in C. On 64 bit Windows every such
// argument sits in the next 8 byte slot (numbers with a decimal point too), so four fixed slots
// read exactly the same; unused ones are never looked at.
unsafe fn read_val(h: P, a: [u64; 4]) -> i32 {
    let Some(p) = (h as *const Param).as_ref() else { return BAD_HANDLE };
    match &*p.val.lock().unwrap() {
        Val::D(v) => {
            for (x, o) in v.iter().zip(a) {
                if o != 0 {
                    *(o as *mut f64) = *x;
                }
            }
        }
        Val::I(v) => {
            for (x, o) in v.iter().zip(a) {
                if o != 0 {
                    *(o as *mut i32) = *x;
                }
            }
        }
        Val::S(s) => {
            // plugins copy the text at once; an old one is kept for a while nevertheless
            thread_local!(static KEEP: std::cell::RefCell<std::collections::VecDeque<CString>> = Default::default());
            let c = s.clone();
            *(a[0] as *mut S) = c.as_ptr();
            KEEP.with(|k| {
                let mut k = k.borrow_mut();
                k.push_back(c);
                if k.len() > 256 {
                    k.pop_front();
                }
            });
        }
        _ => return UNSUPPORTED,
    }
    OK
}
unsafe fn write_val(h: P, a: [u64; 4]) -> i32 {
    let Some(p) = (h as *const Param).as_ref() else { return BAD_HANDLE };
    match &mut *p.val.lock().unwrap() {
        Val::D(v) => {
            for (x, o) in v.iter_mut().zip(a) {
                *x = f64::from_bits(o);
            }
        }
        Val::I(v) => {
            for (x, o) in v.iter_mut().zip(a) {
                *x = o as u32 as i32;
            }
        }
        Val::S(s) => *s = if a[0] == 0 { CString::default() } else { CStr::from_ptr(a[0] as S).to_owned() },
        _ => return UNSUPPORTED,
    }
    OK
}
extern "C" fn p_get(h: P, a: u64, b: u64, c: u64, d: u64) -> i32 {
    unsafe { read_val(h, [a, b, c, d]) }
}
extern "C" fn p_get_at(h: P, _t: f64, a: u64, b: u64, c: u64, d: u64) -> i32 {
    unsafe { read_val(h, [a, b, c, d]) }
}
extern "C" fn p_deriv(h: P, _t: f64, a: u64, b: u64, c: u64, d: u64) -> i32 {
    unsafe {
        let Some(p) = (h as *const Param).as_ref() else { return BAD_HANDLE };
        let Val::D(v) = &*p.val.lock().unwrap() else { return UNSUPPORTED };
        for (_, o) in v.iter().zip([a, b, c, d]) {
            *(o as *mut f64) = 0.0;
        }
    }
    OK
}
extern "C" fn p_integ(h: P, t1: f64, t2: f64, a: u64, b: u64, c: u64, d: u64) -> i32 {
    unsafe {
        let Some(p) = (h as *const Param).as_ref() else { return BAD_HANDLE };
        let Val::D(v) = &*p.val.lock().unwrap() else { return UNSUPPORTED };
        for (x, o) in v.iter().zip([a, b, c, d]) {
            *(o as *mut f64) = *x * (t2 - t1);
        }
    }
    OK
}
extern "C" fn p_set(h: P, a: u64, b: u64, c: u64, d: u64) -> i32 {
    unsafe { write_val(h, [a, b, c, d]) }
}
extern "C" fn p_set_at(h: P, _t: f64, a: u64, b: u64, c: u64, d: u64) -> i32 {
    unsafe { write_val(h, [a, b, c, d]) }
}
extern "C" fn p_nkeys(_h: P, o: *mut u32) -> i32 {
    unsafe { *o = 0 };
    OK
}
extern "C" fn p_keytime(_h: P, _n: u32, _o: *mut f64) -> i32 {
    BAD_INDEX
}
extern "C" fn p_keyindex(_h: P, _t: f64, _d: i32, _o: *mut i32) -> i32 {
    FAILED
}
extern "C" fn p_delkey(_h: P, _t: f64) -> i32 {
    BAD_INDEX
}
extern "C" fn p_ok1(_h: P) -> i32 {
    OK
}
extern "C" fn p_copy(to: P, from: P, _off: f64, _r: P) -> i32 {
    unsafe {
        let (Some(a), Some(b)) = ((to as *const Param).as_ref(), (from as *const Param).as_ref()) else { return BAD_HANDLE };
        let j = b.json();
        a.load(&j);
    }
    OK
}
extern "C" fn p_begin(_h: P, _n: S) -> i32 {
    OK
}

// curves
unsafe fn curve<T>(h: P, c: i32, f: impl FnOnce(&mut Vec<(f64, f64)>) -> Result<T, i32>) -> Result<T, i32> {
    let p = (h as *const Param).as_ref().ok_or(BAD_HANDLE)?;
    let want = p.props.num("OfxParamPropParametricDimension", 1.0).max(1.0) as usize;
    match &mut *p.val.lock().unwrap() {
        Val::C(v) => {
            while v.len() < want {
                v.push(vec![(0.0, 0.0), (1.0, 1.0)]);
            }
            f(v.get_mut(c as usize).ok_or(BAD_INDEX)?)
        }
        _ => Err(UNSUPPORTED),
    }
}
fn res(r: Result<(), i32>) -> i32 {
    r.err().unwrap_or(OK)
}
extern "C" fn c_value(h: P, c: i32, _t: f64, x: f64, o: *mut f64) -> i32 {
    res(unsafe {
        curve(h, c, |p| {
            let k = p.iter().rposition(|q| q.0 <= x);
            *o = match k {
                None => p.first().map_or(0.0, |q| q.1),
                Some(i) if i + 1 >= p.len() => p[i].1,
                Some(i) => {
                    let (a, b) = (p[i], p[i + 1]);
                    let t = (x - a.0) / (b.0 - a.0).max(1e-9);
                    a.1 + (b.1 - a.1) * t
                }
            };
            Ok(())
        })
    })
}
extern "C" fn c_count(h: P, c: i32, _t: f64, o: *mut i32) -> i32 {
    res(unsafe {
        curve(h, c, |p| {
            *o = p.len() as i32;
            Ok(())
        })
    })
}
extern "C" fn c_nth(h: P, c: i32, _t: f64, n: i32, k: *mut f64, v: *mut f64) -> i32 {
    res(unsafe {
        curve(h, c, |p| {
            let q = p.get(n as usize).ok_or(BAD_INDEX)?;
            *k = q.0;
            *v = q.1;
            Ok(())
        })
    })
}
extern "C" fn c_set(h: P, c: i32, _t: f64, n: i32, k: f64, v: f64, _a: bool) -> i32 {
    res(unsafe {
        curve(h, c, |p| {
            *p.get_mut(n as usize).ok_or(BAD_INDEX)? = (k, v);
            p.sort_by(|a, b| a.0.total_cmp(&b.0));
            Ok(())
        })
    })
}
extern "C" fn c_add(h: P, c: i32, _t: f64, k: f64, v: f64, _a: bool) -> i32 {
    res(unsafe {
        curve(h, c, |p| {
            p.retain(|q| (q.0 - k).abs() > 1e-9);
            p.push((k, v));
            p.sort_by(|a, b| a.0.total_cmp(&b.0));
            Ok(())
        })
    })
}
extern "C" fn c_del(h: P, c: i32, n: i32) -> i32 {
    res(unsafe {
        curve(h, c, |p| {
            if n as usize >= p.len() {
                return Err(BAD_INDEX);
            }
            p.remove(n as usize);
            Ok(())
        })
    })
}
extern "C" fn c_clear(h: P, c: i32) -> i32 {
    res(unsafe {
        curve(h, c, |p| {
            p.clear();
            Ok(())
        })
    })
}

// threads
thread_local!(static INDEX: Cell<Option<u32>> = const { Cell::new(None) });
type ThreadFn = extern "C" fn(u32, u32, P);
fn cpus() -> u32 {
    std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(4).min(32)
}
extern "C" fn mt_run(f: ThreadFn, n: u32, arg: P) -> i32 {
    if INDEX.get().is_some() {
        return EXISTS;
    }
    let n = if n == 0 { cpus() } else { n };
    let a = arg as usize;
    std::thread::scope(|s| {
        for i in 0..n {
            s.spawn(move || {
                INDEX.set(Some(i));
                f(i, n, a as P);
            });
        }
    });
    OK
}
extern "C" fn mt_cpus(o: *mut u32) -> i32 {
    unsafe { *o = cpus() };
    OK
}
extern "C" fn mt_index(o: *mut u32) -> i32 {
    unsafe { *o = INDEX.get().unwrap_or(0) };
    OK
}
extern "C" fn mt_spawned() -> i32 {
    INDEX.get().is_some() as i32
}
/// may be locked several times by the same thread
struct Lock {
    s: Mutex<(Option<std::thread::ThreadId>, u32)>,
    c: Condvar,
}
extern "C" fn mx_new(o: *mut P, n: i32) -> i32 {
    let l = Box::new(Lock { s: Mutex::new((None, 0)), c: Condvar::new() });
    let p = Box::into_raw(l) as P;
    unsafe { *o = p };
    for _ in 0..n.max(0) {
        mx_lock(p);
    }
    OK
}
extern "C" fn mx_del(p: P) -> i32 {
    if p.is_null() {
        return BAD_HANDLE;
    }
    drop(unsafe { Box::from_raw(p as *mut Lock) });
    OK
}
extern "C" fn mx_lock(p: P) -> i32 {
    let Some(l) = (unsafe { (p as *const Lock).as_ref() }) else { return BAD_HANDLE };
    let me = std::thread::current().id();
    let mut g = l.s.lock().unwrap();
    while g.1 > 0 && g.0 != Some(me) {
        g = l.c.wait(g).unwrap();
    }
    *g = (Some(me), g.1 + 1);
    OK
}
extern "C" fn mx_unlock(p: P) -> i32 {
    let Some(l) = (unsafe { (p as *const Lock).as_ref() }) else { return BAD_HANDLE };
    let mut g = l.s.lock().unwrap();
    g.1 = g.1.saturating_sub(1);
    if g.1 == 0 {
        g.0 = None;
        l.c.notify_one();
    }
    OK
}
extern "C" fn mx_try(p: P) -> i32 {
    let Some(l) = (unsafe { (p as *const Lock).as_ref() }) else { return BAD_HANDLE };
    let me = std::thread::current().id();
    let mut g = l.s.lock().unwrap();
    if g.1 > 0 && g.0 != Some(me) {
        return FAILED;
    }
    *g = (Some(me), g.1 + 1);
    OK
}

// messages
static NEWS: Mutex<Vec<String>> = Mutex::new(Vec::new());
unsafe fn format(f: S, mut a: std::slice::Iter<u64>) -> String {
    let t = st(f);
    let mut o = String::new();
    let mut c = t.chars().peekable();
    while let Some(k) = c.next() {
        if k != '%' {
            o.push(k);
            continue;
        }
        let mut prec = None;
        loop {
            let Some(k) = c.next() else { break };
            match k {
                '%' => o.push('%'),
                's' => o += &a.next().map(|p| st(*p as S)).unwrap_or_default(),
                'd' | 'i' => o += &a.next().map(|p| (*p as i32).to_string()).unwrap_or_default(),
                'u' => o += &a.next().map(|p| (*p as u32).to_string()).unwrap_or_default(),
                'f' | 'g' | 'e' => o += &a.next().map(|p| format!("{:.*}", prec.unwrap_or(2), f64::from_bits(*p))).unwrap_or_default(),
                '.' => {
                    prec = c.peek().and_then(|d| d.to_digit(10)).map(|d| d as usize);
                    continue;
                }
                '0'..='9' | '-' | '+' | ' ' | 'l' | 'z' | 'h' => continue,
                _ => {}
            }
            break;
        }
    }
    o
}
#[allow(clippy::too_many_arguments)]
extern "C" fn message(_h: P, ty: S, _id: S, f: S, a: u64, b: u64, c: u64, d: u64) -> i32 {
    unsafe {
        // unused slots hold arbitrary values, only those named in the format are read
        let t = format(f, [a, b, c, d].iter());
        let ty = st(ty);
        if ty != "OfxMessageLog" && !t.trim().is_empty() {
            NEWS.lock().unwrap().push(t);
        }
        if ty == "OfxMessageQuestion" {
            return REPLY_DEFAULT;
        }
    }
    OK
}
extern "C" fn message_clear(_h: P) -> i32 {
    OK
}
extern "C" fn progress_start(_h: P, _m: S, _id: S) -> i32 {
    OK
}
extern "C" fn progress_update(_h: P, _p: f64) -> i32 {
    OK
}
extern "C" fn tl_get(_h: P, o: *mut f64) -> i32 {
    unsafe { *o = JOB.lock().unwrap().as_ref().map_or(0.0, |j| j.time) };
    OK
}
extern "C" fn tl_goto(_h: P, _t: f64) -> i32 {
    OK
}
extern "C" fn tl_bounds(_h: P, a: *mut f64, b: *mut f64) -> i32 {
    let (x, y) = JOB.lock().unwrap().as_ref().map_or((0.0, 1.0), |j| (j.first, j.last));
    unsafe {
        *a = x;
        *b = y;
    }
    OK
}

macro_rules! suite {
    ($n:expr; $($f:expr),*) => {{
        static T: std::sync::OnceLock<Table<$n>> = std::sync::OnceLock::new();
        T.get_or_init(|| Table([$($f as *const () as usize),*])) as *const _ as P
    }};
}
extern "C" fn fetch(_h: P, n: S, v: i32) -> P {
    let n = unsafe { st(n) };
    match (n.as_str(), v) {
        ("OfxPropertySuite", 1) => suite!(18; set_ptr, set_str, set_dbl, set_int, set_ptr_n, set_str_n, set_dbl_n, set_int_n, get_ptr, get_str, get_dbl, get_int, get_ptr_n, get_str_n, get_dbl_n, get_int_n, prop_reset, prop_dim),
        ("OfxImageEffectSuite", 1) => suite!(13; e_props, e_params, clip_define, clip_handle, clip_props, clip_image, clip_release, clip_rod, abort, mem_alloc, mem_free, mem_lock, mem_unlock),
        ("OfxParameterSuite", 1) => suite!(18; param_define, param_handle, paramset_props, param_props, p_get, p_get_at, p_deriv, p_integ, p_set, p_set_at, p_nkeys, p_keytime, p_keyindex, p_delkey, p_ok1, p_copy, p_begin, p_ok1),
        ("OfxMemorySuite", 1) => suite!(2; mem_alloc, mem_free),
        ("OfxMultiThreadSuite", 1) => suite!(9; mt_run, mt_cpus, mt_index, mt_spawned, mx_new, mx_del, mx_lock, mx_unlock, mx_try),
        ("OfxMessageSuite", 1 | 2) => suite!(3; message, message, message_clear),
        ("OfxProgressSuite", 1 | 2) => suite!(3; progress_start, progress_update, p_ok1),
        ("OfxTimeLineSuite", 1) => suite!(3; tl_get, tl_goto, tl_bounds),
        ("OfxParametricParameterSuite", 1) => suite!(7; c_value, c_count, c_nth, c_set, c_add, c_del, c_clear),
        _ => {
            if std::env::var("SW_OFX_LOG").is_ok() {
                eprintln!("Schnittstelle fehlt: {n} {v}");
            }
            std::ptr::null_mut()
        }
    }
}
#[repr(C)]
struct OfxHost {
    props: P,
    fetch: extern "C" fn(P, S, i32) -> P,
}
#[repr(C)]
struct OfxPlugin {
    api: S,
    api_version: i32,
    id: S,
    major: u32,
    minor: u32,
    set_host: extern "C" fn(*const OfxHost),
    main: extern "C" fn(S, P, P, P) -> i32,
}

// ---------------------------------------------------------------- graphics card for plugins (CUDA)

struct Cuda {
    lib: libloading::Library,
    ctx: P,
    stream: P,
    mem: Vec<(u64, usize)>,
}
impl Cuda {
    fn new() -> Option<Cuda> {
        unsafe {
            let lib = libloading::Library::new("nvcuda.dll").ok()?;
            let init: libloading::Symbol<unsafe extern "C" fn(u32) -> i32> = lib.get(b"cuInit").ok()?;
            let dev: libloading::Symbol<unsafe extern "C" fn(*mut i32, i32) -> i32> = lib.get(b"cuDeviceGet").ok()?;
            let retain: libloading::Symbol<unsafe extern "C" fn(*mut P, i32) -> i32> = lib.get(b"cuDevicePrimaryCtxRetain").ok()?;
            let cur: libloading::Symbol<unsafe extern "C" fn(P) -> i32> = lib.get(b"cuCtxSetCurrent").ok()?;
            let stream: libloading::Symbol<unsafe extern "C" fn(*mut P, u32) -> i32> = lib.get(b"cuStreamCreate").ok()?;
            let (mut d, mut c, mut s) = (0, std::ptr::null_mut(), std::ptr::null_mut());
            if init(0) != 0 || dev(&mut d, 0) != 0 || retain(&mut c, d) != 0 || cur(c) != 0 || stream(&mut s, 0) != 0 {
                return None;
            }
            Some(Cuda { ctx: c, stream: s, mem: vec![], lib })
        }
    }
    fn call(&self, n: &[u8], a: u64, b: u64, c: u64) -> bool {
        unsafe { self.lib.get::<unsafe extern "C" fn(u64, u64, u64) -> i32>(n).is_ok_and(|f| f(a, b, c) == 0) }
    }
    fn current(&self) -> bool {
        self.call(b"cuCtxSetCurrent", self.ctx as u64, 0, 0)
    }
    /// memory number `i` with at least `n` bytes
    fn buf(&mut self, i: usize, n: usize) -> Option<u64> {
        while self.mem.len() <= i {
            self.mem.push((0, 0));
        }
        if self.mem[i].1 < n {
            if self.mem[i].1 > 0 {
                self.call(b"cuMemFree_v2", self.mem[i].0, 0, 0);
            }
            let mut p = 0u64;
            self.mem[i] = (0, 0);
            if !self.call(b"cuMemAlloc_v2", &mut p as *mut u64 as u64, n as u64, 0) {
                return None;
            }
            self.mem[i] = (p, n);
        }
        Some(self.mem[i].0)
    }
}

// ---------------------------------------------------------------- plugin

struct Plugin {
    ptr: *const OfxPlugin,
    desc: Box<Effect>,
    ctx: Box<Effect>,
    context: String,
}
struct Inst {
    e: Box<Effect>,
    size: (i32, i32),
    /// the last picture it worked on, for buttons like "analyse this picture"
    seen: Option<Seen>,
}
struct Seen {
    t: f64,
    w: i32,
    h: i32,
    scale: f64,
    order: u64,
    data: Vec<u64>,
}
pub fn binary(bundle: &str) -> std::path::PathBuf {
    let p = std::path::PathBuf::from(bundle);
    if p.is_file() {
        return p;
    }
    let n = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    p.join("Contents").join("Win64").join(n.trim_end_matches(".bundle"))
}
unsafe fn call(p: *const OfxPlugin, a: &str, h: P, i: Option<&Props>, o: Option<&Props>) -> i32 {
    let a = cs(a);
    let n = std::ptr::null_mut();
    ((*p).main)(a.as_ptr(), h, i.map_or(n, |x| x.handle()), o.map_or(n, |x| x.handle()))
}
fn host_struct() -> &'static OfxHost {
    let p = Box::leak(Box::new(Props::default()));
    p.s("OfxPropType", "OfxTypeImageEffectHost");
    p.s("OfxPropName", "Schnittwerk");
    p.s("OfxPropLabel", "Schnittwerk");
    p.set("OfxPropVersion", env!("CARGO_PKG_VERSION").split('.').map(|x| V::I(x.parse().unwrap_or(0))).collect());
    p.s("OfxPropVersionLabel", env!("CARGO_PKG_VERSION"));
    p.set("OfxPropAPIVersion", vec![V::I(1), V::I(4)]);
    p.i("OfxImageEffectHostPropIsBackground", 0);
    p.i("OfxImageEffectPropSupportsOverlays", 0);
    p.i("OfxImageEffectPropSupportsMultiResolution", 1);
    p.i("OfxImageEffectPropSupportsTiles", 0);
    p.i("OfxImageEffectPropTemporalClipAccess", 1);
    p.i("OfxImageEffectPropMultipleClipDepths", 0);
    p.i("OfxImageEffectPropSupportsMultipleClipPARs", 0);
    p.i("OfxImageEffectPropSetableFrameRate", 0);
    p.i("OfxImageEffectPropSetableFielding", 0);
    p.i("OfxImageEffectInstancePropSequentialRender", 1);
    p.set("OfxImageEffectPropSupportedComponents", vec![V::S(cs("OfxImageComponentRGBA"))]);
    p.set("OfxImageEffectPropSupportedPixelDepths", vec![V::S(cs("OfxBitDepthFloat"))]);
    p.set("OfxImageEffectPropSupportedContexts", ["Filter", "General", "Generator"].iter().map(|c| V::S(cs(&format!("OfxImageEffectContext{c}")))).collect());
    p.s("OfxImageEffectHostPropNativeOrigin", "kOfxImageEffectHostPropNativeOriginBottomLeft");
    for k in ["CustomInteract", "StringAnimation", "ChoiceAnimation", "BooleanAnimation", "CustomAnimation", "ParametricAnimation", "StrChoice", "StrChoiceAnimation"] {
        p.i(&format!("OfxParamHostPropSupports{k}"), (k == "StrChoice") as i32);
    }
    p.i("OfxParamHostPropMaxParameters", -1);
    p.i("OfxParamHostPropMaxPages", 0);
    p.set("OfxParamHostPropPageRowColumnCount", vec![V::I(0), V::I(0)]);
    p.p("OfxPropHostOSHandle", 0);
    p.i("OfxImageEffectPropRenderQualityDraft", 1);
    p.s("OfxImageEffectPropCudaRenderSupported", "true");
    p.s("OfxImageEffectPropCudaStreamSupported", "true");
    for k in ["OpenCLRenderSupported", "OpenGLRenderSupported", "MetalRenderSupported", "OpenCLSupported"] {
        p.s(&format!("OfxImageEffectProp{k}"), "false");
    }
    Box::leak(Box::new(OfxHost { props: p.handle(), fetch }))
}

struct Host {
    file: String,
    lib: Option<libloading::os::windows::Library>,
    all: Vec<*const OfxPlugin>,
    open: Option<Plugin>,
    inst: HashMap<u64, Inst>,
    cuda: Option<Option<Cuda>>,
    shm: Option<(String, Shared)>,
}
impl Host {
    unsafe fn load(&mut self) -> Result<(), String> {
        if self.lib.is_some() {
            return Ok(());
        }
        let bin = binary(&self.file);
        let lib = libloading::os::windows::Library::load_with_flags(&bin, 8).map_err(|e| {
            use std::error::Error;
            match e.source().and_then(|s| s.downcast_ref::<std::io::Error>()).and_then(|s| s.raw_os_error()) {
                Some(126) => "lässt sich nicht laden: Windows fehlt ein Baustein, den es braucht – meist „Microsoft Visual C++ Redistributable (x64)“, kostenlos bei Microsoft".to_string(),
                Some(193) => "ist nicht für dieses Windows gebaut".into(),
                Some(5) => "darf nicht geöffnet werden (Zugriff verweigert)".into(),
                Some(n) => format!("lässt sich nicht laden (Windows-Fehler {n})"),
                None => format!("lässt sich nicht laden: {e}"),
            }
        })?;
        let n: i32 = {
            let f = lib.get::<extern "C" fn() -> i32>(b"OfxGetNumberOfPlugins").map_err(|_| "ist kein OFX-Plugin")?;
            f()
        };
        let g = lib.get::<extern "C" fn(i32) -> *const OfxPlugin>(b"OfxGetPlugin").map_err(|_| "ist kein OFX-Plugin")?;
        let g = *g;
        for i in 0..n {
            let p = g(i);
            if !p.is_null() && st((*p).api) == "OfxImageEffectPluginAPI" {
                self.all.push(p);
            }
        }
        self.lib = Some(lib);
        Ok(())
    }
    unsafe fn describe(&mut self, p: *const OfxPlugin) -> Result<Plugin, String> {
        static HOST: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let h = *HOST.get_or_init(|| host_struct() as *const OfxHost as usize) as *const OfxHost;
        ((*p).set_host)(h);
        let r = call(p, "OfxActionLoad", std::ptr::null_mut(), None, None);
        if r != OK && r != REPLY_DEFAULT {
            return Err(format!("lehnt das Laden ab ({r}){}", news()));
        }
        let desc = Effect::new();
        desc.props.s("OfxPluginPropFilePath", &self.file);
        let r = call(p, "OfxActionDescribe", desc.handle(), None, None);
        if r != OK && r != REPLY_DEFAULT {
            return Err(format!("beschreibt sich nicht ({r}){}", news()));
        }
        let ctxs = desc.props.strs("OfxImageEffectPropSupportedContexts");
        let context = ["Filter", "General", "Generator"].iter().map(|c| format!("OfxImageEffectContext{c}")).find(|c| ctxs.contains(c)).ok_or("arbeitet weder als Filter noch als Generator")?;
        let ctx = Effect::new();
        *ctx.props.0.lock().unwrap() = desc.props.0.lock().unwrap().clone();
        ctx.props.s("OfxImageEffectPropContext", &context);
        let a = Props::default();
        a.s("OfxImageEffectPropContext", &context);
        let r = call(p, "OfxImageEffectActionDescribeInContext", ctx.handle(), Some(&a), None);
        if r != OK && r != REPLY_DEFAULT {
            return Err(format!("beschreibt seine Regler nicht ({r}){}", news()));
        }
        Ok(Plugin { ptr: p, desc, ctx, context })
    }
    fn info(p: &Plugin) -> Value {
        let d = &p.desc.props;
        let yes = |k: &str| ["true", "needed"].contains(&d.str(k).as_str());
        let id = unsafe { st((*p.ptr).id) };
        let l = d.str("OfxPropLabel");
        json!({
            "id": id, "major": unsafe { (*p.ptr).major }, "minor": unsafe { (*p.ptr).minor },
            "label": if l.is_empty() { id.clone() } else { l }, "group": d.str("OfxImageEffectPluginPropGrouping"),
            "about": d.str("OfxPropPluginDescription"), "context": p.context,
            "cuda": yes("OfxImageEffectPropCudaRenderSupported"), "cpu": d.str("OfxImageEffectPropCPURenderSupported") != "false",
            "opencl": yes("OfxImageEffectPropOpenCLRenderSupported"), "temporal": d.num("OfxImageEffectPropTemporalClipAccess", 0.0) != 0.0,
        })
    }
    fn params(e: &Effect) -> Value {
        let l = e.params.list.lock().unwrap();
        Value::Array(
            l.iter()
                .map(|p| {
                    let q = &p.props;
                    let fin = |k: &str| q.nums(k).iter().map(|v| v.clamp(-1e300, 1e300)).collect::<Vec<_>>();
                    json!({
                        "name": p.name, "type": p.ty.trim_start_matches("OfxParamType"), "label": q.str("OfxPropLabel"), "hint": q.str("OfxParamPropHint"),
                        "parent": q.str("OfxParamPropParent"), "secret": q.num("OfxParamPropSecret", 0.0) != 0.0, "enabled": q.num("OfxParamPropEnabled", 1.0) != 0.0,
                        "min": fin("OfxParamPropMin"), "max": fin("OfxParamPropMax"), "dmin": fin("OfxParamPropDisplayMin"), "dmax": fin("OfxParamPropDisplayMax"),
                        "digits": q.num("OfxParamPropDigits", 2.0), "choices": q.strs("OfxParamPropChoiceOption"), "enums": q.strs("OfxParamPropChoiceEnum"), "changed": p.changed(), "open": q.num("OfxParamPropGroupOpen", 1.0) != 0.0,
                        "mode": q.str("OfxParamPropStringMode").trim_start_matches("OfxParamStringIs"), "default": q.nums("OfxParamPropDefault"), "value": p.json(),
                    })
                })
                .collect(),
        )
    }
    fn set_vals(e: &Effect, v: &Value) -> Vec<String> {
        let mut ch = vec![];
        if let Some(m) = v.as_object() {
            for p in e.params.list.lock().unwrap().iter() {
                if let Some(x) = m.get(&p.name) {
                    if p.load(x) {
                        ch.push(p.name.clone());
                    }
                }
            }
        }
        ch
    }
    unsafe fn changed(p: &Plugin, e: &Effect, names: &[String], t: f64, why: &str) {
        let a = Props::default();
        a.s("OfxPropChangeReason", why);
        call(p.ptr, "OfxActionBeginInstanceChanged", e.handle(), Some(&a), None);
        for n in names {
            let a = Props::default();
            a.s("OfxPropType", "OfxTypeParameter");
            a.s("OfxPropName", n);
            a.s("OfxPropChangeReason", why);
            a.d("OfxPropTime", &[t]);
            a.d("OfxImageEffectPropRenderScale", &[1.0, 1.0]);
            call(p.ptr, "OfxActionInstanceChanged", e.handle(), Some(&a), None);
        }
        call(p.ptr, "OfxActionEndInstanceChanged", e.handle(), Some(&a), None);
    }
    unsafe fn exec(&mut self, c: &Value) -> Result<Value, String> {
        let s = |k: &str| c[k].as_str().unwrap_or("").to_string();
        let f = |k: &str| c[k].as_f64().unwrap_or(0.0);
        self.load()?;
        match s("c").as_str() {
            "scan" => {
                let mut out = vec![];
                for p in self.all.clone() {
                    match self.describe(p) {
                        Ok(d) => out.push(Self::info(&d)),
                        Err(e) => out.push(json!({ "id": st((*p).id), "error": e })),
                    }
                }
                Ok(json!({ "plugins": out }))
            }
            "open" => {
                let id = s("id");
                let p = self.all.iter().copied().filter(|p| st((**p).id) == id).max_by_key(|p| ((**p).major, (**p).minor)).ok_or(format!("enthält „{id}“ nicht"))?;
                let d = self.describe(p)?;
                let r = json!({ "info": Self::info(&d), "params": Self::params(&d.ctx) });
                self.open = Some(d);
                Ok(r)
            }
            "make" => {
                let p = self.open.as_ref().ok_or("nicht geöffnet")?;
                let i = c["i"].as_u64().unwrap_or(0);
                let e = Effect::instance(&p.ctx, (*p.ptr).id, f("w"), f("h"), f("fps").max(1.0), f("len").max(1.0));
                e.props.s("OfxImageEffectPropContext", &p.context);
                Self::set_vals(&e, &c["v"]);
                *JOB.lock().unwrap() = Some(Job { w: f("w") as i32, h: f("h") as i32, scale: 1.0, last: f("len"), ..Default::default() });
                let r = call(p.ptr, "OfxActionCreateInstance", e.handle(), None, None);
                if r != OK && r != REPLY_DEFAULT {
                    return Err(format!("lässt sich nicht starten ({r}){}", news()));
                }
                self.prefs(p, &e);
                let out = json!({ "params": Self::params(&e) });
                self.inst.insert(i, Inst { e, size: (f("w") as i32, f("h") as i32), seen: None });
                Ok(out)
            }
            "drop" => {
                if let (Some(p), Some(i)) = (self.open.as_ref(), self.inst.remove(&c["i"].as_u64().unwrap_or(0))) {
                    call(p.ptr, "OfxActionDestroyInstance", i.e.handle(), None, None);
                }
                Ok(json!({}))
            }
            // the user moved a control or pressed a button
            "edit" => {
                let p = self.open.as_ref().ok_or("nicht geöffnet")?;
                let i = self.inst.get(&c["i"].as_u64().unwrap_or(0)).ok_or("keine Instanz")?;
                *JOB.lock().unwrap() = Some(match &i.seen {
                    Some(s) => Job { w: s.w, h: s.h, scale: s.scale, time: s.t, src: vec![(s.t, s.data.as_ptr() as usize)], last: f("t").max(s.t), ..Default::default() },
                    None => Job { w: i.size.0, h: i.size.1, scale: 1.0, time: f("t"), last: f("t"), ..Default::default() },
                });
                let mut n = Self::set_vals(&i.e, &c["v"]);
                let press = s("press");
                if !press.is_empty() {
                    n = vec![press];
                }
                Self::changed(p, &i.e, &n, f("t"), "OfxChangeUserEdited");
                self.prefs(p, &i.e);
                Ok(json!({ "params": Self::params(&i.e) }))
            }
            "sync" => {
                let p = self.open.as_ref().ok_or("nicht geöffnet")?;
                let i = self.inst.get(&c["i"].as_u64().unwrap_or(0)).ok_or("keine Instanz")?;
                call(p.ptr, "OfxActionSyncPrivateData", i.e.handle(), None, None);
                Ok(json!({ "params": Self::params(&i.e) }))
            }
            "frames" => {
                let p = self.open.as_ref().ok_or("nicht geöffnet")?;
                let i = self.inst.get(&c["i"].as_u64().unwrap_or(0)).ok_or("keine Instanz")?;
                Self::set_vals(&i.e, &c["v"]);
                let (a, o) = (Props::default(), Props::default());
                a.d("OfxPropTime", &[f("t")]);
                o.d("OfxImageClipPropFrameRange_Source", &[f("t"), f("t")]);
                call(p.ptr, "OfxImageEffectActionGetFramesNeeded", i.e.handle(), Some(&a), Some(&o));
                Ok(json!({ "ranges": o.nums("OfxImageClipPropFrameRange_Source") }))
            }
            "render" => self.render(c),
            x => Err(format!("unbekannter Befehl {x}")),
        }
    }
    unsafe fn prefs(&self, p: &Plugin, e: &Effect) {
        let o = Props::default();
        for c in e.clips.lock().unwrap().iter() {
            o.s(&format!("OfxImageClipPropComponents_{}", c.name), "OfxImageComponentRGBA");
            o.s(&format!("OfxImageClipPropDepth_{}", c.name), "OfxBitDepthFloat");
            o.d(&format!("OfxImageClipPropPAR_{}", c.name), &[1.0]);
        }
        o.d("OfxImageEffectPropFrameRate", &e.props.nums("OfxImageEffectPropFrameRate"));
        o.s("OfxImageClipPropFieldOrder", "OfxFieldNone");
        o.s("OfxImageEffectPropPreMultiplication", "OfxImageAlphaUnPremultiplied");
        o.i("OfxImageClipPropContinuousSamples", 0);
        o.i("OfxImageEffectFrameVarying", 0);
        call(p.ptr, "OfxImageEffectActionGetClipPreferences", e.handle(), None, Some(&o));
    }
    unsafe fn render(&mut self, c: &Value) -> Result<Value, String> {
        let f = |k: &str| c[k].as_f64().unwrap_or(0.0);
        let (w, h, t, scale) = (f("w") as i32, f("h") as i32, f("t"), f("scale").max(0.01));
        let times: Vec<f64> = c["times"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default();
        let size = w as usize * h as usize * 16;
        // memory: result first, then the source pictures
        let need = size * (times.len() + 1);
        let name = c["shm"].as_str().unwrap_or("").to_string();
        if self.shm.as_ref().is_none_or(|s| s.0 != name) {
            self.shm = None;
            self.shm = Some((name.clone(), Shared::open(&name, c["bytes"].as_u64().unwrap_or(0) as usize).ok_or("kein gemeinsamer Speicher")?));
        }
        let sh = &self.shm.as_ref().unwrap().1;
        if sh.len < need {
            return Err("gemeinsamer Speicher zu klein".into());
        }
        let base = sh.ptr as usize;
        let id = c["i"].as_u64().unwrap_or(0);
        // the newest pictures of a few effects are kept
        if let Some(k) = times.iter().position(|x| *x == t).filter(|_| c["live"].as_bool().unwrap_or(false) || self.inst.get(&id).is_some_and(|i| i.seen.is_none())) {
            let order = self.inst.values().filter_map(|i| i.seen.as_ref()).map(|s| s.order).max().unwrap_or(0) + 1;
            if self.inst.values().filter(|i| i.seen.is_some()).count() >= 12 {
                if let Some(i) = self.inst.values_mut().filter(|i| i.seen.is_some()).min_by_key(|i| i.seen.as_ref().map(|s| s.order)) {
                    i.seen = None;
                }
            }
            if let Some(i) = self.inst.get_mut(&id) {
                let mut data = i.seen.take().map(|s| s.data).unwrap_or_default();
                data.resize(size / 8, 0);
                std::ptr::copy_nonoverlapping((base + size * (k + 1)) as *const u8, data.as_mut_ptr() as *mut u8, size);
                i.seen = Some(Seen { t, w, h, scale, order, data });
            }
        }
        let p = self.open.as_ref().ok_or("nicht geöffnet")?;
        let i = self.inst.get_mut(&id).ok_or("keine Instanz")?;
        let canon = (w as f64 / scale, h as f64 / scale);
        if i.size != (canon.0.round() as i32, canon.1.round() as i32) {
            for k in ["OfxImageEffectPropProjectSize", "OfxImageEffectPropProjectExtent"] {
                i.e.props.d(k, &[canon.0, canon.1]);
            }
            i.size = (canon.0.round() as i32, canon.1.round() as i32);
        }
        let e = &i.e;
        *JOB.lock().unwrap() =
            Some(Job { w, h, scale, time: t, src: times.iter().enumerate().map(|(k, t)| (*t, base + size * (k + 1))).collect(), out: base, first: 0.0, last: f("len") });
        let ch = Self::set_vals(e, &c["v"]);
        if !ch.is_empty() {
            Self::changed(p, e, &ch, t, "OfxChangeTime");
        }
        let args = |gpu: bool, stream: P| {
            let a = Props::default();
            a.d("OfxPropTime", &[t]);
            a.s("OfxImageEffectPropFieldToRender", "OfxFieldNone");
            a.set("OfxImageEffectPropRenderWindow", vec![V::I(0), V::I(0), V::I(w), V::I(h)]);
            a.d("OfxImageEffectPropRenderScale", &[scale, scale]);
            a.i("OfxImageEffectPropSequentialRenderStatus", c["seq"].as_bool().unwrap_or(false) as i32);
            a.i("OfxImageEffectPropInteractiveRenderStatus", c["live"].as_bool().unwrap_or(false) as i32);
            a.i("OfxImageEffectPropRenderQualityDraft", 0);
            a.d("OfxImageEffectPropFrameRange", &[t, t]);
            a.d("OfxImageEffectPropFrameStep", &[1.0]);
            a.i("OfxPropIsInteractive", c["live"].as_bool().unwrap_or(false) as i32);
            a.i("OfxImageEffectPropCudaEnabled", gpu as i32);
            a.p("OfxImageEffectPropCudaStream", stream as usize);
            for k in ["OpenCLEnabled", "OpenGLEnabled", "MetalEnabled"] {
                a.i(&format!("OfxImageEffectProp{k}"), 0);
            }
            a.p("OfxImageEffectPropOpenCLCommandQueue", 0);
            a
        };
        // nothing to do?
        let a = args(false, std::ptr::null_mut());
        let o = Props::default();
        o.s("OfxPropName", "");
        o.d("OfxPropTime", &[t]);
        if call(p.ptr, "OfxImageEffectActionIsIdentity", e.handle(), Some(&a), Some(&o)) == OK && o.str("OfxPropName") == "Source" {
            let it = o.num("OfxPropTime", t);
            if let Some(k) = times.iter().position(|x| (x - it).abs() < 0.01) {
                std::ptr::copy_nonoverlapping((base + size * (k + 1)) as *const u8, base as *mut u8, size);
                return Ok(json!({ "same": true }));
            }
        }
        let has = |k: &str| {
            let v = p.desc.props.str(k);
            v == "true" || v == "needed"
        };
        let mut err = String::new();
        if has("OfxImageEffectPropCudaRenderSupported") && std::env::var("SW_OFX_CPU").is_err() {
            let cu = self.cuda.get_or_insert_with(Cuda::new);
            if let Some(cu) = cu {
                cu.current();
                let bufs: Option<Vec<u64>> = (0..=times.len()).map(|k| cu.buf(k, size)).collect();
                if let Some(b) = bufs {
                    let up = (1..=times.len()).all(|k| cu.call(b"cuMemcpyHtoD_v2", b[k], (base + size * k) as u64, size as u64));
                    if let Some(j) = &mut *JOB.lock().unwrap() {
                        j.out = b[0] as usize;
                        for (s, k) in j.src.iter_mut().zip(1..) {
                            s.1 = b[k] as usize;
                        }
                    }
                    let a = args(true, cu.stream);
                    if up {
                        call(p.ptr, "OfxImageEffectActionBeginSequenceRender", e.handle(), Some(&a), None);
                        let r = call(p.ptr, "OfxImageEffectActionRender", e.handle(), Some(&a), None);
                        cu.current();
                        cu.call(b"cuStreamSynchronize", cu.stream as u64, 0, 0);
                        call(p.ptr, "OfxImageEffectActionEndSequenceRender", e.handle(), Some(&a), None);
                        cu.current();
                        if r == OK && cu.call(b"cuMemcpyDtoH_v2", base as u64, b[0], size as u64) {
                            return Ok(json!({ "gpu": true }));
                        }
                        err = format!("rechnet auf der Grafikkarte nicht ({r}){}", news());
                    }
                    if let Some(j) = &mut *JOB.lock().unwrap() {
                        j.out = base;
                        for (s, k) in j.src.iter_mut().zip(1..) {
                            s.1 = base + size * k;
                        }
                    }
                }
            }
        }
        if p.desc.props.str("OfxImageEffectPropCPURenderSupported") == "false" {
            return Err(if err.is_empty() { "braucht eine Grafikkarte, die hier fehlt".into() } else { err });
        }
        call(p.ptr, "OfxImageEffectActionBeginSequenceRender", e.handle(), Some(&a), None);
        let r = call(p.ptr, "OfxImageEffectActionRender", e.handle(), Some(&a), None);
        call(p.ptr, "OfxImageEffectActionEndSequenceRender", e.handle(), Some(&a), None);
        if r != OK && r != REPLY_DEFAULT {
            return Err(format!("meldet beim Rechnen einen Fehler ({r}){}{}", news(), if err.is_empty() { String::new() } else { format!("; {err}") }));
        }
        Ok(json!({ "gpu": false }))
    }
}
fn news() -> String {
    let n = std::mem::take(&mut *NEWS.lock().unwrap());
    if n.is_empty() {
        String::new()
    } else {
        format!(": {}", n.join(" · "))
    }
}

/// main function of the host process
pub fn run(file: &str) {
    use std::os::windows::io::FromRawHandle;
    // the plugin may print something: that must not end up between the answers
    let mut out = unsafe {
        SetErrorMode(0x8003);
        let h = GetStdHandle(-11i32 as u32);
        SetStdHandle(-11i32 as u32, GetStdHandle(-12i32 as u32));
        std::fs::File::from_raw_handle(h)
    };
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines() {
            let Ok(l) = l else { break };
            if tx.send(l).is_err() {
                break;
            }
        }
        // the editor is gone; a plugin that still computes must not stay behind
        drop(tx);
        std::thread::sleep(std::time::Duration::from_secs(3));
        std::process::exit(0);
    });
    let mut h = Host { file: file.into(), lib: None, all: vec![], open: None, inst: HashMap::new(), cuda: None, shm: None };
    loop {
        // windows opened by a plugin need their messages
        unsafe {
            let mut m = [0u64; 6];
            while PeekMessageW(&mut m, std::ptr::null_mut(), 0, 0, 1) != 0 {
                TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        let l = match rx.recv_timeout(std::time::Duration::from_millis(15)) {
            Ok(l) => l,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => std::process::exit(0),
        };
        let c: Value = serde_json::from_str(&l).unwrap_or(Value::Null);
        let t = std::time::Instant::now();
        let mut r = match unsafe { h.exec(&c) } {
            Ok(v) => v,
            Err(e) => json!({ "error": e }),
        };
        r["ms"] = json!(t.elapsed().as_secs_f64() * 1000.0);
        let n = std::mem::take(&mut *NEWS.lock().unwrap());
        if !n.is_empty() {
            r["news"] = json!(n);
        }
        if out.write_all(format!("{r}\n").as_bytes()).and_then(|_| out.flush()).is_err() {
            std::process::exit(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// plugins empty a list and then ask how long it is before they fill it again
    #[test]
    fn an_emptied_list_is_still_known() {
        let (p, k, mut n) = (Props::default(), cs("OfxParamPropChoiceOption"), -1);
        assert_eq!((prop_dim(p.handle(), k.as_ptr(), &mut n), n), (UNKNOWN, 0));
        for i in 0..3 {
            set_str(p.handle(), k.as_ptr(), i, cs("x").as_ptr());
        }
        assert_eq!((prop_reset(p.handle(), k.as_ptr()), prop_dim(p.handle(), k.as_ptr(), &mut n), n), (OK, OK, 0));
        set_str(p.handle(), k.as_ptr(), n, cs("neu").as_ptr());
        assert_eq!(p.strs("OfxParamPropChoiceOption"), ["neu"]);
        assert_eq!(prop_reset(p.handle(), cs("gibtsnicht").as_ptr()), UNKNOWN);
    }
}
