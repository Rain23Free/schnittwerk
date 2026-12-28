//! Picture maths on the graphics card (Vulkan through wgpu). Everything here gives the same
//! result as the processor version in color.rs / imgops.rs; whenever the card is missing,
//! full or fails, the caller simply gets `None` and uses the processor.
use crate::color::{prepare, Prepared};
use crate::imgops::Img;
use crate::media::Frame;
use crate::model::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    pipes: HashMap<&'static str, wgpu::ComputePipeline>,
    /// stand-ins for bindings a program does not use: read only, D, O
    dummy: [wgpu::Buffer; 3],
    pool: Mutex<Vec<wgpu::Buffer>>,
    tables: Mutex<Vec<(u64, Arc<wgpu::Buffer>)>>,
    pub name: String,
}

const PROGRAMS: [&str; 17] =
    ["unpack8", "unpack16", "pack8", "pack16", "fill", "box_h", "box_v", "detail", "half2", "arith", "input_cs", "grade", "mask_alpha", "composite", "matte", "dissolve", "copy"];
/// memory kept for reuse on the card
const POOL_BYTES: u64 = 1200 << 20;

static CARD: OnceLock<Option<Gpu>> = OnceLock::new();
static OFF: AtomicBool = AtomicBool::new(false);
static DEAD: AtomicBool = AtomicBool::new(false);
/// 0 = not started, 1 = starting, 2 = done
static STATE: AtomicU8 = AtomicU8::new(0);
pub static FRAMES: AtomicU64 = AtomicU64::new(0);

/// setting "Bilder auf der Grafikkarte rechnen"
pub fn set_enabled(on: bool) {
    OFF.store(!on, Ordering::Relaxed);
    if on {
        warm_up();
    }
}

/// prepare the card in the background (compiling the programs takes a moment)
pub fn warm_up() {
    if STATE.compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
        std::thread::spawn(|| {
            wait_ready();
        });
    }
}

/// used by exports: waits until the card is ready
pub fn wait_ready() -> bool {
    let _ = STATE.compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst);
    let g = CARD.get_or_init(|| std::panic::catch_unwind(open).ok().flatten());
    STATE.store(2, Ordering::SeqCst);
    g.is_some()
}

/// the card, if it may be used right now
pub fn get() -> Option<&'static Gpu> {
    if OFF.load(Ordering::Relaxed) || DEAD.load(Ordering::Relaxed) {
        return None;
    }
    CARD.get()?.as_ref()
}

pub fn failed() -> bool {
    DEAD.load(Ordering::Relaxed)
}

/// plain text for the settings
pub fn status() -> String {
    if OFF.load(Ordering::Relaxed) {
        return "Ausgeschaltet – alles rechnet der Prozessor.".into();
    }
    if DEAD.load(Ordering::Relaxed) {
        return "Die Grafikkarte hat einen Fehler gemeldet – seitdem rechnet der Prozessor. Ein Neustart des Programms versucht es wieder.".into();
    }
    match (STATE.load(Ordering::Relaxed), CARD.get()) {
        (2, Some(Some(g))) => format!("{} rechnet mit ({} Bilder seit dem Start).", g.name, FRAMES.load(Ordering::Relaxed)),
        (2, _) => "Keine geeignete Grafikkarte gefunden (Vulkan) – alles rechnet der Prozessor.".into(),
        _ => "Grafikkarte wird vorbereitet …".into(),
    }
}

fn open() -> Option<Gpu> {
    if std::env::var("SW_GPU").is_ok_and(|v| v == "0") {
        return None;
    }
    let inst = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: wgpu::Backends::VULKAN, flags: wgpu::InstanceFlags::empty(), ..Default::default() });
    let ad = pollster::block_on(inst.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() })).ok()?;
    let info = ad.get_info();
    if !matches!(info.device_type, wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::VirtualGpu) {
        return None;
    }
    let (device, queue) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { label: None, required_limits: ad.limits(), ..Default::default() })).ok()?;
    device.on_uncaptured_error(Box::new(|e| {
        if cfg!(test) {
            eprintln!("Grafikkarte: {e}");
        }
        DEAD.store(true, Ordering::SeqCst);
    }));
    device.set_device_lost_callback(|_, _| DEAD.store(true, Ordering::SeqCst));
    let entry = |i: u32, ro: bool| wgpu::BindGroupLayoutEntry {
        binding: i,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: ro }, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[entry(0, true), entry(1, true), entry(2, true), entry(3, false), entry(4, true), entry(5, true), entry(6, false)],
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&layout], push_constant_ranges: &[] });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(include_str!("gpu.wgsl").into()) });
    let pipes = std::thread::scope(|s| {
        let h: Vec<_> = PROGRAMS
            .iter()
            .map(|n| {
                let (device, pl, module) = (&device, &pl, &module);
                s.spawn(move || {
                    let p = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some(n),
                        layout: Some(pl),
                        module,
                        entry_point: Some(n),
                        compilation_options: Default::default(),
                        cache: None,
                    });
                    (*n, p)
                })
            })
            .collect();
        h.into_iter().filter_map(|t| t.join().ok()).collect::<HashMap<_, _>>()
    });
    if pipes.len() != PROGRAMS.len() || DEAD.load(Ordering::SeqCst) {
        return None;
    }
    let dummy = [0, 1, 2].map(|_| storage(&device, 256));
    Some(Gpu { layout, pipes, dummy, pool: Mutex::new(vec![]), tables: Mutex::new(vec![]), name: info.name, device, queue })
}

fn storage(d: &wgpu::Device, size: u64) -> wgpu::Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// a picture in the memory of the card
pub struct GImg {
    pub w: usize,
    pub h: usize,
    buf: Option<wgpu::Buffer>,
    ctx: Rc<Ctx>,
}
impl GImg {
    fn b(&self) -> &wgpu::Buffer {
        self.buf.as_ref().unwrap()
    }
}
impl Drop for GImg {
    fn drop(&mut self) {
        if let Some(b) = self.buf.take() {
            self.ctx.free.borrow_mut().push(b);
        }
    }
}

/// the work of one picture: collects the commands. Buffers only go back into the common
/// pool when everything recorded here was handed over, so pictures of other threads never mix.
pub struct Ctx {
    g: &'static Gpu,
    enc: RefCell<Option<wgpu::CommandEncoder>>,
    free: RefCell<Vec<wgpu::Buffer>>,
    /// written by the processor. Such a write happens before all commands of a hand-over,
    /// so these buffers must not have been used since the last one.
    busy: RefCell<Vec<wgpu::Buffer>>,
    host: RefCell<Vec<wgpu::Buffer>>,
    ok: Cell<bool>,
}
impl Drop for Ctx {
    fn drop(&mut self) {
        self.flush();
        if let Ok(mut p) = self.g.pool.lock() {
            p.append(&mut self.free.borrow_mut());
            p.append(&mut self.host.borrow_mut());
            let mut sum: u64 = p.iter().map(|b| b.size()).sum();
            while (sum > POOL_BYTES || p.len() > 600) && !p.is_empty() {
                sum -= p.remove(0).size();
            }
        }
    }
}

#[derive(Default)]
struct Bind<'a> {
    a: Option<&'a GImg>,
    b: Option<&'a GImg>,
    d: Option<&'a GImg>,
    t: Option<&'a wgpu::Buffer>,
    u: Option<&'a wgpu::Buffer>,
    o: Option<&'a wgpu::Buffer>,
}

impl Ctx {
    pub fn new() -> Option<Rc<Ctx>> {
        let g = get()?;
        FRAMES.fetch_add(1, Ordering::Relaxed);
        Some(Rc::new(Ctx { g, enc: RefCell::new(None), free: Default::default(), busy: Default::default(), host: Default::default(), ok: Cell::new(true) }))
    }
    pub fn fits(&self, w: usize, h: usize) -> bool {
        (w * h * 16) as u64 <= self.g.device.limits().max_storage_buffer_binding_size as u64 && w > 0 && h > 0
    }
    fn flush(&self) -> Option<wgpu::SubmissionIndex> {
        let e = self.enc.borrow_mut().take()?;
        let i = self.g.queue.submit([e.finish()]);
        self.host.borrow_mut().append(&mut self.busy.borrow_mut());
        Some(i)
    }
    fn buffer(&self, size: u64) -> wgpu::Buffer {
        self.take(size, &self.free)
    }
    /// for data from the processor
    fn host_buffer(&self, size: u64) -> wgpu::Buffer {
        self.take(size, &self.host)
    }
    fn take(&self, size: u64, own: &RefCell<Vec<wgpu::Buffer>>) -> wgpu::Buffer {
        let size = size.div_ceil(256) * 256;
        let fit = |v: &Vec<wgpu::Buffer>| v.iter().enumerate().filter(|(_, b)| b.size() >= size && b.size() <= size * 2).min_by_key(|(_, b)| b.size()).map(|(i, _)| i);
        {
            let mut f = own.borrow_mut();
            if let Some(i) = fit(&f) {
                return f.swap_remove(i);
            }
        }
        if let Ok(mut p) = self.g.pool.lock() {
            if let Some(i) = fit(&p) {
                return p.remove(i);
            }
        }
        storage(&self.g.device, size)
    }
    fn img(self: &Rc<Self>, w: usize, h: usize) -> GImg {
        GImg { w, h, buf: Some(self.buffer((w * h * 16) as u64)), ctx: self.clone() }
    }
    fn run(&self, prog: &str, w: usize, h: usize, params: &[f32], b: Bind) {
        let g = self.g;
        let mut p = vec![w as f32, h as f32];
        p.extend_from_slice(params);
        let pb = self.host_buffer((p.len() * 4) as u64);
        g.queue.write_buffer(&pb, 0, bytemuck::cast_slice(&p));
        let bufs = [
            &pb,
            b.a.map_or(&g.dummy[0], |i| i.b()),
            b.b.map_or(&g.dummy[0], |i| i.b()),
            b.d.map_or(&g.dummy[1], |i| i.b()),
            b.t.unwrap_or(&g.dummy[0]),
            b.u.unwrap_or(&g.dummy[0]),
            b.o.unwrap_or(&g.dummy[2]),
        ];
        let entries: Vec<_> = bufs.iter().enumerate().map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() }).collect();
        let bg = g.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &g.layout, entries: &entries });
        let mut e = self.enc.borrow_mut();
        let e = e.get_or_insert_with(|| g.device.create_command_encoder(&Default::default()));
        {
            let mut c = e.begin_compute_pass(&Default::default());
            c.set_pipeline(&g.pipes[prog]);
            c.set_bind_group(0, &bg, &[]);
            c.dispatch_workgroups((w as u32).div_ceil(8), (h as u32).div_ceil(8), 1);
        }
        self.busy.borrow_mut().push(pb);
    }

    // ------------------------------------------------------------ in and out

    pub fn upload(self: &Rc<Self>, i: &Img) -> Option<GImg> {
        if !self.fits(i.w, i.h) {
            return None;
        }
        let b = self.host_buffer((i.w * i.h * 16) as u64);
        self.g.queue.write_buffer(&b, 0, bytemuck::cast_slice(&i.px));
        Some(GImg { w: i.w, h: i.h, buf: Some(b), ctx: self.clone() })
    }
    pub fn upload_frame(self: &Rc<Self>, f: &Frame) -> Option<GImg> {
        if !self.fits(f.w, f.h) {
            return None;
        }
        let deep = f.deep.len() == f.w * f.h * 4;
        let bytes: &[u8] = if deep { bytemuck::cast_slice(&f.deep) } else { &f.rgba };
        if bytes.len() < f.w * f.h * 4 {
            return None;
        }
        let u = self.host_buffer(bytes.len() as u64);
        self.g.queue.write_buffer(&u, 0, bytes);
        let o = self.img(f.w, f.h);
        self.run(if deep { "unpack16" } else { "unpack8" }, f.w, f.h, &[], Bind { d: Some(&o), u: Some(&u), ..Default::default() });
        self.busy.borrow_mut().push(u);
        Some(o)
    }
    fn read(&self, src: &wgpu::Buffer, size: u64, copy: &mut dyn FnMut(&[u8])) -> Option<()> {
        let g = self.g;
        let rb = {
            let mut p = READ.lock().ok()?;
            p.iter().position(|b| b.size() == size).map(|i| p.remove(i))
        }
        .unwrap_or_else(|| g.device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }));
        self.enc.borrow_mut().get_or_insert_with(|| g.device.create_command_encoder(&Default::default())).copy_buffer_to_buffer(src, 0, &rb, 0, size);
        let idx = self.flush()?;
        let done = Arc::new(AtomicBool::new(false));
        let d2 = done.clone();
        rb.slice(..).map_async(wgpu::MapMode::Read, move |r| d2.store(r.is_ok(), Ordering::SeqCst));
        let _ = g.device.poll(wgpu::PollType::WaitForSubmissionIndex(idx));
        // another thread may be delivering the message right now
        let t = std::time::Instant::now();
        while !done.load(Ordering::SeqCst) {
            if DEAD.load(Ordering::SeqCst) || t.elapsed().as_secs() > 5 {
                self.ok.set(false);
                DEAD.store(true, Ordering::SeqCst);
                return None;
            }
            let _ = g.device.poll(wgpu::PollType::Poll);
            std::thread::yield_now();
        }
        copy(&rb.slice(..).get_mapped_range());
        rb.unmap();
        if let Ok(mut p) = READ.lock() {
            p.push(rb);
            if p.len() > 12 {
                p.remove(0);
            }
        }
        (!DEAD.load(Ordering::SeqCst)).then_some(())
    }
    pub fn download(&self, i: &GImg) -> Option<Img> {
        let mut o = Img::new(i.w, i.h);
        let w = i.w;
        self.read(i.b(), (i.w * i.h * 16) as u64, &mut |b| {
            let px: &[[f32; 4]] = bytemuck::cast_slice(b);
            crate::imgops::par_rows(&mut o, |y, row| row.copy_from_slice(&px[y * w..(y + 1) * w]));
        })?;
        Some(o)
    }
    /// finished picture as bytes, as `Img::to_rgba8` / `to_rgba16`
    pub fn pack(&self, i: &GImg, deep: bool, alpha: bool) -> Option<Vec<u8>> {
        let size = i.w * i.h * if deep { 8 } else { 4 };
        let o = self.buffer(size as u64);
        self.run(if deep { "pack16" } else { "pack8" }, i.w, i.h, &[alpha as u8 as f32], Bind { a: Some(i), o: Some(&o), ..Default::default() });
        let mut v = vec![0u8; size];
        let stride = i.w * if deep { 8 } else { 4 };
        let r = self.read(&o, size as u64, &mut |b| crate::imgops::par_bytes(&mut v, stride, |y, row| row.copy_from_slice(&b[y * stride..(y + 1) * stride])));
        self.free.borrow_mut().push(o);
        r?;
        Some(v)
    }
    pub fn filled(self: &Rc<Self>, w: usize, h: usize, c: [f32; 4]) -> GImg {
        let o = self.img(w, h);
        self.run("fill", w, h, &c, Bind { d: Some(&o), ..Default::default() });
        o
    }
    pub fn copy(self: &Rc<Self>, i: &GImg) -> GImg {
        let o = self.img(i.w, i.h);
        self.run("copy", i.w, i.h, &[], Bind { a: Some(i), d: Some(&o), ..Default::default() });
        o
    }

    // ------------------------------------------------------------ operations

    fn pass(self: &Rc<Self>, prog: &str, a: &GImg, b: Option<&GImg>, p: &[f32]) -> GImg {
        let o = self.img(a.w, a.h);
        self.run(prog, a.w, a.h, p, Bind { a: Some(a), b, d: Some(&o), ..Default::default() });
        o
    }
    pub fn blur(self: &Rc<Self>, i: &GImg, radius: f32) -> GImg {
        if radius < 0.5 {
            return self.copy(i);
        }
        let r = [(radius / 1.7).round().max(1.0)];
        let mut a = self.pass("box_h", i, None, &r);
        for p in ["box_h", "box_h", "box_v", "box_v", "box_v"] {
            a = self.pass(p, &a, None, &r);
        }
        a
    }
    pub fn input_cs(self: &Rc<Self>, i: &mut GImg, t: &crate::colorspace::Transform) {
        let mut p = vec![0.0; 133];
        cst_params(&mut p, t);
        *i = self.pass("input_cs", i, None, &p[2..]);
    }
    pub fn dissolve(self: &Rc<Self>, a: &GImg, b: &GImg, t: f32) -> GImg {
        self.pass("dissolve", a, Some(b), &[t.clamp(0.0, 1.0)])
    }
    /// as `imgops::composite`
    pub fn composite(self: &Rc<Self>, dst: &GImg, src: &GImg, t: &Transform, opacity: f32, scale: f32) {
        let (dw, dh) = (dst.w as f32, dst.h as f32);
        let fit = (dw / src.w as f32).min(dh / src.h as f32);
        if fit * t.zoom_x.max(t.zoom_y) <= 0.5 && src.w > 8 && src.h > 8 {
            let o = self.img((src.w / 2).max(1), (src.h / 2).max(1));
            self.run("half2", o.w, o.h, &[src.w as f32, src.h as f32], Bind { a: Some(src), d: Some(&o), ..Default::default() });
            return self.composite(dst, &o, t, opacity, scale);
        }
        let sx = fit * t.zoom_x.max(0.001) * if t.flip_h { -1.0 } else { 1.0 };
        let sy = fit * t.zoom_y.max(0.001) * if t.flip_v { -1.0 } else { 1.0 };
        let (sin, cos) = (-t.rotation.to_radians()).sin_cos();
        let identity = t.is_identity() && src.w == dst.w && src.h == dst.h;
        let mode = CompositeMode::ALL.iter().position(|m| *m == t.composite).unwrap_or(0);
        let p = [
            src.w as f32,
            src.h as f32,
            sx,
            sy,
            dw / 2.0 + t.pos_x * scale,
            dh / 2.0 - t.pos_y * scale,
            sin,
            cos,
            t.crop_left * scale / fit,
            src.w as f32 - t.crop_right * scale / fit,
            t.crop_top * scale / fit,
            src.h as f32 - t.crop_bottom * scale / fit,
            opacity,
            mode as f32,
            0.0,
            identity as u8 as f32,
        ];
        self.run("composite", dst.w, dst.h, &p, Bind { a: Some(src), d: Some(dst), ..Default::default() });
    }

    /// as `color::apply_grade`
    pub fn grade(self: &Rc<Self>, img: &mut GImg, g: &Grade, scale: f32, highlight: Option<usize>) {
        if g.bypass {
            return;
        }
        let mut i = 0;
        while i < g.nodes.len() {
            let mut e = i + 1;
            while e < g.nodes.len() && g.nodes[e].x.mix != NodeMix::Serial {
                e += 1;
            }
            if let Some(h) = highlight.filter(|h| (i..e).contains(h)) {
                let n = &g.nodes[h];
                if crate::color::shows_matte(n) {
                    let (p, t) = self.node_params(n);
                    let o = self.img(img.w, img.h);
                    self.run("matte", img.w, img.h, &p[2..], Bind { a: Some(img), d: Some(&o), t: Some(&t), ..Default::default() });
                    *img = o;
                    return;
                }
            }
            let act: Vec<&GradeNode> = g.nodes[i..e].iter().filter(|n| n.enabled && (n.x.mix == NodeMix::Layer || !n.is_identity())).collect();
            if act.len() == 1 && act[0].x.mix != NodeMix::Layer {
                *img = self.node(img, act[0], scale, true);
            } else if !act.is_empty() {
                let input = self.copy(img);
                for n in act {
                    if n.x.mix == NodeMix::Layer {
                        let o = self.node(&input, n, scale, false);
                        let (p, t) = self.node_params(n);
                        let m = self.img(o.w, o.h);
                        self.run("mask_alpha", o.w, o.h, &p[2..], Bind { a: Some(&o), b: Some(&input), d: Some(&m), t: Some(&t), ..Default::default() });
                        *img = self.pass("arith", img, Some(&m), &[2.0]);
                    } else {
                        let o = self.node(&input, n, scale, true);
                        let d = self.pass("arith", &o, Some(&input), &[0.0]);
                        *img = self.pass("arith", img, Some(&d), &[1.0]);
                    }
                }
            }
            i = e;
        }
    }
    fn node(self: &Rc<Self>, input: &GImg, n: &GradeNode, scale: f32, masked: bool) -> GImg {
        let need = masked && crate::color::is_masked(n);
        let mut cur: Option<GImg> = None;
        macro_rules! c {
            () => {
                cur.as_ref().unwrap_or(input)
            };
        }
        if n.noise_reduction > 0.0 {
            let b = self.blur(c!(), n.noise_reduction * 2.0 * scale);
            let o = self.pass("detail", c!(), Some(&b), &[0.0, 0.0]);
            cur = Some(o);
        }
        if n.blur > 0.0 {
            let o = self.blur(c!(), n.blur * scale);
            cur = Some(o);
        }
        if n.sharpen > 0.0 {
            let b = self.blur(c!(), (1.2 * scale).max(1.0));
            let o = self.pass("detail", c!(), Some(&b), &[1.0, n.sharpen]);
            cur = Some(o);
        }
        if n.midtone_detail != 0.0 {
            let b = self.blur(c!(), 8.0 * scale);
            let o = self.pass("detail", c!(), Some(&b), &[2.0, n.midtone_detail]);
            cur = Some(o);
        }
        let (mut p, t) = self.node_params(n);
        p[2] = need as u8 as f32;
        let o = self.img(input.w, input.h);
        self.run("grade", input.w, input.h, &p[2..], Bind { a: Some(c!()), b: need.then_some(input), d: Some(&o), t: Some(&t), ..Default::default() });
        o
    }
    /// numbers (index = P[..] in gpu.wgsl) and tables of a node
    fn node_params(&self, n: &GradeNode) -> (Vec<f32>, Arc<wgpu::Buffer>) {
        let pr: Prepared = prepare(n);
        let mut p = vec![0.0f32; 133];
        let mut t: Vec<f32> = vec![0.0];
        for i in 0..3 {
            p[3 + i] = pr.offset[i];
            p[6 + i] = pr.lift[i];
            p[9 + i] = pr.gamma[i];
            p[12 + i] = pr.gain[i];
        }
        p[15..22].copy_from_slice(&[n.pivot, n.contrast, n.shadows, n.highlights, n.temperature, n.tint, n.mixer_enabled as u8 as f32]);
        for (i, r) in n.mixer.iter().enumerate() {
            p[22 + i * 3..25 + i * 3].copy_from_slice(r);
        }
        p[31..34].copy_from_slice(&[n.saturation, n.color_boost, n.hue]);
        if let Some(c) = &pr.cst {
            cst_params(&mut p, c);
            p[34] = 1.0;
        }
        if let Some(b) = &pr.builtin {
            p[49] = crate::color::BUILTIN_LUTS.iter().position(|x| x == b).map_or(0.0, |i| i as f32 + 1.0);
        }
        p[50] = pr.any_log as u8 as f32;
        for (i, w) in n.x.log.iter().enumerate() {
            p[51 + i * 4..55 + i * 4].copy_from_slice(&[w.r, w.g, w.b, w.y]);
        }
        p[63..66].copy_from_slice(&[n.x.log_low, n.x.log_high, pr.any_zone as u8 as f32]);
        for (i, z) in n.x.zones.iter().enumerate() {
            p[66 + i * 2..68 + i * 2].copy_from_slice(z);
        }
        p[78] = pr.any_hc as u8 as f32;
        let mut add = |v: Option<&Vec<f32>>| -> f32 {
            let Some(v) = v else { return -1.0 };
            let o = t.len();
            t.extend_from_slice(v);
            o as f32
        };
        for i in 0..6 {
            p[79 + i] = add(pr.hc[i].as_ref());
        }
        p[85] = n.x.clip_high;
        p[86] = n.x.clip_low;
        for (i, c) in [&pr.cy, &pr.cr, &pr.cg, &pr.cb].into_iter().enumerate() {
            p[87 + i] = add(c.as_ref());
        }
        let w = &n.window;
        let (s, c) = (-w.angle.to_radians()).sin_cos();
        let shape = match w.shape {
            WindowShape::Circle => 0.0,
            WindowShape::Rectangle => 1.0,
            WindowShape::Linear => 2.0,
            WindowShape::Polygon => 3.0,
        };
        p[99..109].copy_from_slice(&[w.enabled as u8 as f32, shape, w.cx, w.cy, w.w, w.h, s, c, w.softness.max(0.001), w.invert as u8 as f32]);
        let poly: Vec<f32> = w.poly.iter().flatten().copied().collect();
        p[109] = if poly.is_empty() { 0.0 } else { add(Some(&poly)) };
        p[110] = w.poly.len() as f32;
        let q = &n.qualifier;
        p[111..121].copy_from_slice(&[
            q.enabled as u8 as f32,
            q.hue_center,
            q.hue_width,
            q.sat_low,
            q.sat_high,
            q.lum_low,
            q.lum_high,
            q.softness.max(0.001),
            q.invert as u8 as f32,
            n.key_output_gain,
        ]);
        p[121] = -1.0;
        if let Some(m) = n.x.ai.active() {
            p[121] = add(Some(&m.v));
            p[122] = m.w as f32;
            p[123] = m.h as f32;
        }
        let l4 = crate::colorspace::logc4();
        p[125..130].copy_from_slice(&[l4.0, l4.1, l4.2, l4.3, l4.4]);
        // tables: the (large) LUT only goes to the card when something changed
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytemuck::cast_slice::<f32, u8>(&t).hash(&mut h);
        if let Some(l) = &pr.lut {
            p[91] = l.size as f32;
            p[92] = t.len() as f32;
            p[93..96].copy_from_slice(&l.dmin);
            p[96..99].copy_from_slice(&l.dmax);
            (n.lut.as_deref().unwrap_or(""), l.size, l.data.len()).hash(&mut h);
            for i in [0, l.data.len() / 3, l.data.len() / 2, l.data.len() - 1] {
                l.data[i].map(f32::to_bits).hash(&mut h);
            }
        }
        let key = h.finish();
        let mut c = self.g.tables.lock().unwrap();
        if let Some(i) = c.iter().position(|x| x.0 == key) {
            let e = c.remove(i);
            let b = e.1.clone();
            c.push(e);
            return (p, b);
        }
        if let Some(l) = &pr.lut {
            t.extend(l.data.iter().flatten());
        }
        let b = Arc::new(storage(&self.g.device, ((t.len() * 4) as u64).max(16)));
        self.g.queue.write_buffer(&b, 0, bytemuck::cast_slice(&t));
        c.push((key, b.clone()));
        if c.len() > 48 {
            c.remove(0);
        }
        (p, b)
    }
}

/// buffers for reading back
static READ: Mutex<Vec<wgpu::Buffer>> = Mutex::new(Vec::new());

fn cst_params(p: &mut [f32], c: &crate::colorspace::Transform) {
    let k = crate::colorspace::tone_constants();
    p[35] = c.ci as f32;
    p[36] = c.co as f32;
    p[37] = c.tone as f32;
    p[130..133].copy_from_slice(&c.bend);
    for i in 0..9 {
        p[38 + i] = c.m[i / 3][i % 3];
    }
    p[47] = k.0;
    p[48] = k.1;
    let l4 = crate::colorspace::logc4();
    p[125..130].copy_from_slice(&[l4.0, l4.1, l4.2, l4.3, l4.4]);
}

/// a picture that is on the processor or on the card and moves when needed
pub enum Pic {
    Cpu(Img),
    Gpu(GImg),
}
impl Pic {
    pub fn size(&self) -> (usize, usize) {
        match self {
            Pic::Cpu(i) => (i.w, i.h),
            Pic::Gpu(i) => (i.w, i.h),
        }
    }
    /// None = the card failed
    pub fn cpu(self) -> Option<Img> {
        match self {
            Pic::Cpu(i) => Some(i),
            Pic::Gpu(g) => g.ctx.clone().download(&g),
        }
    }
    pub fn gpu(self, c: &Rc<Ctx>) -> Option<GImg> {
        match self {
            Pic::Cpu(i) => c.upload(&i),
            Pic::Gpu(g) => Some(g),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::*;
    use crate::imgops::*;

    fn picture(w: usize, h: usize, s: u32) -> Img {
        let mut i = Img::new(w, h);
        let mut r = s;
        for (k, p) in i.px.iter_mut().enumerate() {
            let (x, y) = (k % w, k / w);
            r = r.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = (r >> 20) as f32 / 4096.0 * 0.06;
            *p = [
                (x as f32 / w as f32 * 1.05 - 0.02 + n).clamp(0.0, 1.0),
                (y as f32 / h as f32 + n).clamp(0.0, 1.0),
                ((x * 7 + y * 3 + s as usize) % 97) as f32 / 97.0,
                if s % 2 == 0 { 1.0 } else { ((x + y) % 11) as f32 / 10.0 },
            ];
        }
        i
    }
    fn diff(a: &Img, b: &Img, what: &str, limit: f32) {
        assert_eq!((a.w, a.h), (b.w, b.h));
        let (mut worst, mut at, mut n) = (0.0f32, 0, 0);
        for (i, (p, q)) in a.px.iter().zip(&b.px).enumerate() {
            for c in 0..4 {
                let d = (p[c].clamp(-0.5, 2.0) - q[c].clamp(-0.5, 2.0)).abs();
                if !(d <= limit) {
                    n += 1;
                }
                if !(d <= worst) {
                    worst = d;
                    at = i;
                }
            }
        }
        // single pixels exactly on an edge may fall to the other side
        assert!(n * 5000 < a.px.len(), "{what}: Abweichung {worst} bei Punkt {at}: {:?} / {:?}, {n} Werte", a.px[at], b.px[at]);
    }
    fn node(f: impl FnOnce(&mut GradeNode)) -> GradeNode {
        let mut n = GradeNode::new("x");
        f(&mut n);
        n
    }

    #[test]
    fn same_as_the_processor() {
        if !wait_ready() {
            eprintln!("keine Grafikkarte");
            return;
        }
        let img = picture(301, 203, 2);
        let lut = std::env::temp_dir().join(format!("sw_lut_{}.cube", std::process::id()));
        std::fs::write(&lut, grade_to_cube(&Grade { nodes: vec![node(|n| n.contrast = 1.4)], bypass: false }, "t", 17)).unwrap();
        let mut cases: Vec<(String, Vec<GradeNode>)> = vec![];
        let mut one = |t: &str, n: GradeNode| cases.push((t.into(), vec![n]));
        one("Räder", node(|n| {
            n.lift = Wheel { r: 0.05, g: -0.02, b: 0.01, y: 0.04 };
            n.gamma = Wheel { r: -0.1, g: 0.05, b: 0.0, y: 0.12 };
            n.gain = Wheel { r: 1.1, g: 0.95, b: 1.0, y: 1.08 };
            n.offset = Wheel { r: 0.02, g: 0.0, b: -0.02, y: 0.01 };
            n.contrast = 1.2;
            n.saturation = 1.3;
            n.hue = 25.0;
        }));
        one("Regler", node(|n| {
            n.temperature = 30.0;
            n.tint = -20.0;
            n.shadows = 0.4;
            n.highlights = -0.3;
            n.color_boost = 40.0;
            n.mixer_enabled = true;
            n.mixer = [[0.8, 0.1, 0.1], [0.0, 1.1, -0.1], [0.2, 0.0, 0.8]];
        }));
        one("Kurven", node(|n| {
            n.curve_y = vec![[0.0, 0.05], [0.4, 0.5], [1.0, 0.95]];
            n.curve_r = vec![[0.0, 0.0], [0.5, 0.6], [1.0, 1.0]];
            n.curve_b = vec![[0.0, 0.1], [1.0, 0.9]];
        }));
        one("Ortsfilter", node(|n| {
            n.noise_reduction = 1.5;
            n.blur = 3.0;
            n.sharpen = 0.6;
            n.midtone_detail = 30.0;
        }));
        one("Log, Zonen, Farbtonkurven", node(|n| {
            n.x.log = [Wheel { r: 0.05, g: 0.0, b: 0.02, y: 0.03 }, Wheel { r: 0.0, g: 0.04, b: 0.0, y: 0.0 }, Wheel { r: -0.05, g: 0.0, b: 0.0, y: -0.05 }];
            n.x.zones = [[0.5, 1.2], [0.0, 1.0], [-0.4, 0.8], [0.3, 1.1], [0.0, 1.0], [-1.0, 0.5]];
            for i in 0..6 {
                n.x.hc[i] = vec![[0.1, 0.5], [0.4, 0.7], [0.8, 0.35]];
            }
            n.x.clip_high = 0.6;
            n.x.clip_low = 0.4;
        }));
        for s in [WindowShape::Circle, WindowShape::Rectangle, WindowShape::Linear, WindowShape::Polygon] {
            one(&format!("Fenster {s:?}"), node(|n| {
                n.contrast = 1.5;
                n.window = PowerWindow { enabled: true, shape: s, cx: 0.45, cy: 0.55, w: 0.4, h: 0.5, angle: 20.0, softness: 0.2, invert: s == WindowShape::Rectangle, track: vec![], poly: vec![[-0.2, -0.2], [0.25, -0.1], [0.1, 0.3], [0.0, 0.05]] };
            }));
        }
        one("Farbauswahl", node(|n| {
            n.saturation = 0.2;
            n.qualifier.enabled = true;
            n.qualifier.hue_center = 100.0;
            n.qualifier.hue_width = 80.0;
            n.qualifier.softness = 0.1;
            n.key_output_gain = 0.8;
        }));
        one("KI-Maske", node(|n| {
            n.gain.y = 1.5;
            n.x.ai.enabled = true;
            n.x.ai.live = LiveMask(Some(Arc::new(MaskPic { w: 5, h: 4, v: (0..20).map(|i| i as f32 / 19.0).collect() })));
        }));
        for b in BUILTIN_LUTS {
            one(b, node(|n| n.lut = Some(b.to_string())));
        }
        one("LUT-Datei", node(|n| n.lut = Some(lut.to_string_lossy().into())));
        for c in 0..crate::colorspace::CURVES.len() as u8 {
            one(&format!("Farbraum hin {c}"), node(|n| n.x.cst = Cst { enabled: true, gamut_in: 3, curve_in: c, gamut_out: 0, curve_out: 0, tonemap: true }));
            one(&format!("Farbraum her {c}"), node(|n| n.x.cst = Cst { enabled: true, gamut_in: 0, curve_in: 0, gamut_out: 1, curve_out: c, tonemap: false }));
        }
        let mix = |m: NodeMix, k: f32| {
            node(|n| {
                n.x.mix = m;
                n.gain.r = k;
                n.window.enabled = m == NodeMix::Layer;
            })
        };
        cases.push(("Parallel und Ebene".into(), vec![mix(NodeMix::Serial, 1.1), mix(NodeMix::Parallel, 0.8), mix(NodeMix::Layer, 1.6), mix(NodeMix::Serial, 0.9)]));
        for (t, nodes) in &cases {
            let g = Grade { nodes: nodes.clone(), bypass: false };
            let mut a = img.clone();
            apply_grade(&mut a, &g, 1.0, None);
            let c = Ctx::new().unwrap();
            let mut b = c.upload(&img).unwrap();
            c.grade(&mut b, &g, 1.0, None);
            let b = c.download(&b).expect(t);
            diff(&a, &b, t, 0.002);
        }
        // matte display
        let mut g = Grade { nodes: vec![cases[9].1[0].clone()], bypass: false };
        g.nodes[0].qualifier.show_matte = true;
        let mut a = img.clone();
        apply_grade(&mut a, &g, 1.0, Some(0));
        let c = Ctx::new().unwrap();
        let mut b = c.upload(&img).unwrap();
        c.grade(&mut b, &g, 1.0, Some(0));
        diff(&a, &c.download(&b).unwrap(), "Maskenbild", 0.002);
        let _ = std::fs::remove_file(lut);

        let (back, front, open) = (picture(301, 203, 4), picture(177, 240, 3), picture(301, 203, 5));
        let mut t = Transform::default();
        (t.zoom_x, t.zoom_y, t.pos_x, t.rotation, t.flip_h, t.crop_left) = (1.3, 0.8, 12.0, 17.0, true, 9.0);
        let small = Transform { zoom_x: 0.2, zoom_y: 0.25, ..Default::default() };
        for m in CompositeMode::ALL {
            for (d, base) in [("deckend", &back), ("durchsichtig", &open)] {
                for (tt, src) in [(&t, &front), (&small, &front), (&Transform::default(), &open)] {
                    let mut tt = tt.clone();
                    tt.composite = m;
                    let mut a = base.clone();
                    composite(&mut a, src, &tt, 0.8, 0.5);
                    let c = Ctx::new().unwrap();
                    let b = c.upload(base).unwrap();
                    c.composite(&b, &c.upload(src).unwrap(), &tt, 0.8, 0.5);
                    diff(&a, &c.download(&b).unwrap(), &format!("{m:?} {d}"), 0.004);
                }
            }
        }
        // bytes and dissolve
        let c = Ctx::new().unwrap();
        let (a, b) = (c.upload(&back).unwrap(), c.upload(&open).unwrap());
        diff(&crate::imgops::mix(&back, &open, 0.3), &c.download(&c.dissolve(&a, &b, 0.3)).unwrap(), "Überblendung", 0.002);
        let near = |a: &[u8], b: &[u8]| a.len() == b.len() && a.iter().zip(b).filter(|(x, y)| x.abs_diff(**y) > 1).count() == 0;
        assert!(near(&back.to_rgba8(), &c.pack(&a, false, false).unwrap()));
        let n16 = |v: Vec<u8>| v.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>();
        let (x, y) = (n16(open.to_rgba16(true)), n16(c.pack(&b, true, true).unwrap()));
        assert!(x.iter().zip(&y).all(|(p, q)| p.abs_diff(*q) <= 1));
        let mut f = Frame::new(301, 203);
        f.rgba = back.to_rgba8();
        diff(&Img::from_frame(&f), &c.download(&c.upload_frame(&f).unwrap()).unwrap(), "Laden 8 Bit", 1e-5);
        f.deep = n16(back.to_rgba16(true));
        diff(&Img::from_frame(&f), &c.download(&c.upload_frame(&f).unwrap()).unwrap(), "Laden 16 Bit", 1e-5);
        assert!(!DEAD.load(Ordering::SeqCst));
    }

    #[test]
    fn many_threads_do_not_mix_pictures() {
        if !wait_ready() {
            return;
        }
        std::thread::scope(|s| {
            for k in 0..6u32 {
                s.spawn(move || {
                    for r in 0..12u32 {
                        let img = picture(400 + 8 * (k as usize % 3), 260, k * 100 + r);
                        let g = Grade { nodes: vec![node(|n| (n.blur, n.contrast) = (4.0, 1.0 + k as f32 * 0.1))], bypass: false };
                        let mut a = img.clone();
                        apply_grade(&mut a, &g, 1.0, None);
                        let c = Ctx::new().unwrap();
                        let mut b = c.upload(&img).unwrap();
                        // fetched and brought back in between, as with effects
                        let x = c.download(&b).unwrap();
                        c.grade(&mut b, &g, 1.0, None);
                        diff(&img, &x, "zurückgeholt", 1e-6);
                        diff(&a, &c.download(&b).unwrap(), "mehrere zugleich", 0.002);
                    }
                });
            }
        });
    }
}
