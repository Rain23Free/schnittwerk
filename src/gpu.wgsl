// Picture maths on the graphics card. Must give the same result as color.rs / imgops.rs (see the tests in gpu.rs).
@group(0) @binding(0) var<storage, read> P: array<f32>;
@group(0) @binding(1) var<storage, read> A: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> B: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> D: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> T: array<f32>;
@group(0) @binding(5) var<storage, read> U: array<u32>;
@group(0) @binding(6) var<storage, read_write> O: array<u32>;

fn W() -> u32 { return u32(P[0]); }
fn H() -> u32 { return u32(P[1]); }
fn luma(c: vec3<f32>) -> f32 { return 0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z; }
fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = clamp((x - a) / (b - a), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}
fn rem(a: f32, b: f32) -> f32 { return a - b * floor(a / b); }
fn p0(x: f32, e: f32) -> f32 { return select(0.0, pow(max(x, 1e-30), e), x > 0.0); }
fn log10(x: f32) -> f32 { return log(x) * 0.4342944819; }
fn exp10(x: f32) -> f32 { return exp(x * 2.302585093); }

// ---------------------------------------------------------------- in and out
@compute @workgroup_size(8, 8)
fn unpack8(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= W() || g.y >= H()) { return; }
    let i = g.y * W() + g.x;
    D[i] = unpack4x8unorm(U[i]);
}
@compute @workgroup_size(8, 8)
fn unpack16(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= W() || g.y >= H()) { return; }
    let i = g.y * W() + g.x;
    D[i] = vec4(unpack2x16unorm(U[2u * i]), unpack2x16unorm(U[2u * i + 1u]));
}
@compute @workgroup_size(8, 8)
fn pack8(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= W() || g.y >= H()) { return; }
    let i = g.y * W() + g.x;
    let v = vec4<u32>(clamp(A[i], vec4(0.0), vec4(1.0)) * 255.0 + 0.5);
    let a = select(255u, v.w, P[2] > 0.5);
    O[i] = v.x | (v.y << 8u) | (v.z << 16u) | (a << 24u);
}
@compute @workgroup_size(8, 8)
fn pack16(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= W() || g.y >= H()) { return; }
    let i = g.y * W() + g.x;
    let v = vec4<u32>(clamp(A[i], vec4(0.0), vec4(1.0)) * 65535.0 + 0.5);
    let a = select(65535u, v.w, P[2] > 0.5);
    O[2u * i] = v.x | (v.y << 16u);
    O[2u * i + 1u] = v.z | (a << 16u);
}
@compute @workgroup_size(8, 8)
fn fill(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= W() || g.y >= H()) { return; }
    D[g.y * W() + g.x] = vec4(P[2], P[3], P[4], P[5]);
}

// ---------------------------------------------------------------- neighbourhood
@compute @workgroup_size(8, 8)
fn box_h(@builtin(global_invocation_id) g: vec3<u32>) {
    let w = W();
    if (g.x >= w || g.y >= H()) { return; }
    let r = i32(P[2]);
    var s = vec4(0.0);
    for (var k = -r; k <= r; k++) { s += A[g.y * w + u32(clamp(i32(g.x) + k, 0, i32(w) - 1))]; }
    D[g.y * w + g.x] = s / f32(2 * r + 1);
}
@compute @workgroup_size(8, 8)
fn box_v(@builtin(global_invocation_id) g: vec3<u32>) {
    let w = W();
    if (g.x >= w || g.y >= H()) { return; }
    let r = i32(P[2]);
    var s = vec4(0.0);
    for (var k = -r; k <= r; k++) { s += A[u32(clamp(i32(g.y) + k, 0, i32(H()) - 1)) * w + g.x]; }
    D[g.y * w + g.x] = s / f32(2 * r + 1);
}
// A = picture, B = blurred picture; P[2] = kind, P[3] = amount
@compute @workgroup_size(8, 8)
fn detail(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= W() || g.y >= H()) { return; }
    let i = g.y * W() + g.x;
    let p = A[i];
    let d = p.rgb - B[i].rgb;
    var o = p.rgb;
    if (P[2] < 0.5) {
        o -= d * clamp(1.0 - abs(d) / 0.08, vec3(0.0), vec3(1.0));
    } else if (P[2] < 1.5) {
        o += d * P[3] * 2.0;
    } else {
        let k = P[3] / 50.0 * max(1.0 - abs((luma(p.rgb) - 0.5) * 2.0), 0.0);
        o += d * k;
    }
    D[i] = vec4(o, p.a);
}
@compute @workgroup_size(8, 8)
fn half2(@builtin(global_invocation_id) g: vec3<u32>) {
    // P: target size, source size
    if (g.x >= W() || g.y >= H()) { return; }
    let sw = u32(P[2]);
    let sh = u32(P[3]);
    let x0 = min(g.x * 2u, sw - 1u);
    let x1 = min(g.x * 2u + 1u, sw - 1u);
    let y0 = min(g.y * 2u, sh - 1u) * sw;
    let y1 = min(g.y * 2u + 1u, sh - 1u) * sw;
    D[g.y * W() + g.x] = (A[y0 + x0] + A[y0 + x1] + A[y1 + x0] + A[y1 + x1]) * 0.25;
}
@compute @workgroup_size(8, 8)
fn arith(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= W() || g.y >= H()) { return; }
    let i = g.y * W() + g.x;
    let a = A[i];
    let b = B[i];
    if (P[2] < 0.5) { D[i] = vec4(a.rgb - b.rgb, a.a); }
    else if (P[2] < 1.5) { D[i] = vec4(a.rgb + b.rgb, a.a); }
    else { D[i] = vec4(a.rgb + (b.rgb - a.rgb) * b.a, a.a); }
}

// ---------------------------------------------------------------- colour
fn decode(c: u32, x: f32) -> f32 {
    switch c {
        case 0u: { return p0(x, 2.4); }
        case 1u: { if (x <= 0.04045) { return x / 12.92; } return pow((x + 0.055) / 1.055, 2.4); }
        case 2u: { return p0(x, 2.2); }
        case 3u: { return x; }
        case 4u: {
            let v = x * 1023.0;
            if (v >= 171.2103) { return exp10((v - 420.0) / 261.5) * 0.19 - 0.01; }
            return (v - 95.0) * 0.01125 / (171.2103 - 95.0);
        }
        case 5u: {
            if (x > 5.367655 * 0.010591 + 0.092809) { return (exp10((x - 0.385537) / 0.247190) - 0.052272) / 5.555556; }
            return (x - 0.092809) / 5.367655;
        }
        case 6u: {
            if (x >= 0.0) { return (exp2(14.0 * (x - P[LC + 2]) / P[LC + 1] + 6.0) - 64.0) / P[LC]; }
            return x * P[LC + 3] + P[LC + 4];
        }
        case 7u: { if (x < 0.181) { return (x - 0.125) / 5.6; } return exp10((x - 0.598206) / 0.241514) - 0.00873; }
        case 8u: {
            var r = 0.0;
            if (x < 0.097465473) { r = -(exp10((0.12783901 - x) / 0.36726845) - 1.0) / 14.98325; }
            else if (x <= 0.15277891) { r = (x - 0.12512219) / 1.9754798; }
            else { r = (exp10((x - 0.12240537) / 0.36726845) - 1.0) / 14.98325; }
            return r * 0.9;
        }
        case 9u: { if (x <= 0.02740668) { return x / 10.44426855; } return exp2(x / 0.07329248 - 7.0) - 0.0075; }
        case 10u: { if (x <= 0.155251141552511) { return (x - 0.0729055341958355) / 10.5402377416545; } return min(exp2(x * 17.52 - 9.72), 65504.0); }
        case 11u: {
            let p = p0(clamp(x, 0.0, 1.0), 1.0 / 78.84375);
            return p0(max(p - 0.8359375, 0.0) / (18.8515625 - 18.6875 * p), 1.0 / 0.1593017578125) * 100.0;
        }
        default: {
            let y = clamp(x, 0.0, 1.0);
            var e = y * y / 3.0;
            if (y > 0.5) { e = (exp((y - 0.5599107) / 0.17883277) + 0.28466892) / 12.0; }
            return 10.0 * p0(e, 1.2);
        }
    }
}
fn encode(c: u32, l: f32) -> f32 {
    switch c {
        case 0u: { return p0(l, 1.0 / 2.4); }
        case 1u: { if (l <= 0.0031308) { return l * 12.92; } return 1.055 * pow(l, 1.0 / 2.4) - 0.055; }
        case 2u: { return p0(l, 1.0 / 2.2); }
        case 3u: { return l; }
        case 4u: {
            if (l >= 0.01125) { return (420.0 + log10((l + 0.01) / 0.19) * 261.5) / 1023.0; }
            return (l * (171.2103 - 95.0) / 0.01125 + 95.0) / 1023.0;
        }
        case 5u: { if (l > 0.010591) { return 0.247190 * log10(5.555556 * l + 0.052272) + 0.385537; } return 5.367655 * l + 0.092809; }
        case 6u: {
            if (l >= P[LC + 4]) { return (log2(P[LC] * l + 64.0) - 6.0) / 14.0 * P[LC + 1] + P[LC + 2]; }
            return (l - P[LC + 4]) / P[LC + 3];
        }
        case 7u: { if (l < 0.01) { return 5.6 * l + 0.125; } return 0.241514 * log10(l + 0.00873) + 0.598206; }
        case 8u: {
            let r = l / 0.9;
            if (r < -0.014) { return 0.12783901 - 0.36726845 * log10(1.0 - 14.98325 * r); }
            if (r <= 0.014) { return 1.9754798 * r + 0.12512219; }
            return 0.36726845 * log10(14.98325 * r + 1.0) + 0.12240537;
        }
        case 9u: { if (l <= 0.00262409) { return l * 10.44426855; } return (log2(l + 0.0075) + 7.0) * 0.07329248; }
        case 10u: { if (l <= 0.0078125) { return 10.5402377416545 * l + 0.0729055341958355; } return (log2(l) + 9.72) / 17.52; }
        case 11u: {
            let y = p0(clamp(l / 100.0, 0.0, 1.0), 0.1593017578125);
            return pow((0.8359375 + 18.8515625 * y) / (1.0 + 18.6875 * y), 78.84375);
        }
        default: {
            let e = p0(max(l, 0.0) / 10.0, 1.0 / 1.2);
            if (e <= 1.0 / 12.0) { return sqrt(3.0 * e); }
            return 0.17883277 * log(12.0 * e - 0.28466892) + 0.5599107;
        }
    }
}
const LC: u32 = 125u; // LogC4 constants
fn tone(x: f32) -> f32 {
    let v = max(x, 0.0);
    return p0(v, 1.2) / (p0(v, 1.2 * 0.97) * P[47] + P[48]);
}
fn bend(x: f32) -> f32 {
    let l = x * P[130];
    let k = P[132] * P[131];
    if (l > k) { return k + (P[131] - k) * (1.0 - exp(-(l - k) / (P[131] - k))); }
    return l;
}
fn cst(c: vec3<f32>) -> vec3<f32> {
    let ci = u32(P[35]);
    let co = u32(P[36]);
    let l = vec3(decode(ci, c.x), decode(ci, c.y), decode(ci, c.z));
    var o = vec3(P[38] * l.x + P[39] * l.y + P[40] * l.z, P[41] * l.x + P[42] * l.y + P[43] * l.z, P[44] * l.x + P[45] * l.y + P[46] * l.z);
    if (P[37] > 1.5) { o = vec3(bend(o.x), bend(o.y), bend(o.z)); }
    else if (P[37] > 0.5) { o = vec3(tone(o.x), tone(o.y), tone(o.z)); }
    return vec3(encode(co, o.x), encode(co, o.y), encode(co, o.z));
}
@compute @workgroup_size(8, 8)
fn input_cs(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= W() || g.y >= H()) { return; }
    let i = g.y * W() + g.x;
    D[i] = vec4(cst(A[i].rgb), A[i].a);
}
fn slog(x: f32) -> f32 {
    if (x >= 171.2102946929 / 1023.0) { return exp10((x * 1023.0 - 420.0) / 261.5) * 0.19 - 0.01; }
    return (x * 1023.0 - 95.0) * 0.01125 / (171.2102946929 - 95.0);
}
fn logc(x: f32) -> f32 {
    if (x > 5.367655 * 0.010591 + 0.092809) { return (exp10((x - 0.385537) / 0.247190) - 0.052272) / 5.555556; }
    return (x - 0.092809) / 5.367655;
}
fn l709(v: f32) -> f32 {
    let l = max(v, 0.0) * 1.6;
    return p0(clamp(l / (1.0 + l) * 1.15, 0.0, 1.0), 1.0 / 2.2);
}
fn builtin_lut(k: u32, c: vec3<f32>) -> vec3<f32> {
    let y = luma(c);
    switch k {
        case 1u: {
            let l = vec3(slog(c.x), slog(c.y), slog(c.z));
            return vec3(l709(1.6269 * l.x - 0.5401 * l.y - 0.0868 * l.z), l709(-0.1785 * l.x + 1.4179 * l.y - 0.2394 * l.z), l709(-0.0444 * l.x - 0.1960 * l.y + 1.2404 * l.z));
        }
        case 2u: { return vec3(l709(logc(c.x)), l709(logc(c.y)), l709(logc(c.z))); }
        case 3u: { return vec3(sstep(-0.05, 1.05, c.x * 1.04 + 0.01), sstep(-0.05, 1.05, c.y), sstep(-0.05, 1.05, c.z * 0.92 + 0.02)); }
        case 4u: { let s = 1.0 - y; return vec3(c.x + 0.06 * y - 0.05 * s, c.y + 0.01 * y + 0.02 * s, c.z - 0.07 * y + 0.06 * s); }
        case 5u: { let m = c * 0.5 + y * 0.5; return vec3(sstep(0.0, 1.0, m.x), sstep(0.0, 1.0, m.y), sstep(0.0, 1.0, m.z)); }
        case 6u: { return vec3(c.x * 0.92, c.y * 0.98, min(c.z * 1.08 + 0.02, 1.0)); }
        default: { return c; }
    }
}
fn tbl(off: f32, v: f32) -> f32 {
    let o = u32(off);
    let x = clamp(v, 0.0, 1.0) * 1023.0;
    let i = u32(floor(x));
    if (i >= 1023u) { return T[o + 1023u] + max(v - 1.0, 0.0); }
    let f = x - f32(i);
    return T[o + i] * (1.0 - f) + T[o + i + 1u] * f;
}
fn hsl(c: vec3<f32>) -> vec3<f32> {
    let mx = max(c.x, max(c.y, c.z));
    let mn = min(c.x, min(c.y, c.z));
    let l = (mx + mn) / 2.0;
    let d = mx - mn;
    if (d < 1e-5) { return vec3(0.0, 0.0, l); }
    let s = d / max(1.0 - abs(2.0 * l - 1.0), 1e-5);
    var h = 0.0;
    if (mx == c.x) { h = 60.0 * rem((c.y - c.z) / d, 6.0); }
    else if (mx == c.y) { h = 60.0 * ((c.z - c.x) / d + 2.0); }
    else { h = 60.0 * ((c.x - c.y) / d + 4.0); }
    return vec3(h, clamp(s, 0.0, 1.0), l);
}
fn yiq(c: vec3<f32>, a: f32) -> vec3<f32> {
    let i = 0.596 * c.x - 0.274 * c.y - 0.322 * c.z;
    let q = 0.211 * c.x - 0.523 * c.y + 0.312 * c.z;
    let y = 0.299 * c.x + 0.587 * c.y + 0.114 * c.z;
    let s = sin(a);
    let k = cos(a);
    let i2 = i * k - q * s;
    let q2 = i * s + q * k;
    return vec3(y + 0.956 * i2 + 0.621 * q2, y - 0.272 * i2 - 0.647 * q2, y - 1.106 * i2 + 1.703 * q2);
}
const ZP = array<f32, 6>(0.0, 0.14, 0.32, 0.55, 0.78, 1.0);
fn extra(c0: vec3<f32>) -> vec3<f32> {
    var c = c0;
    if (P[50] > 0.5) {
        let y = luma(c);
        let lo = 1.0 - sstep(P[63] - 0.15, P[63] + 0.15, y);
        let hi = sstep(P[64] - 0.15, P[64] + 0.15, y);
        var k = array<f32, 3>(lo, max(1.0 - lo - hi, 0.0), hi);
        for (var i = 0u; i < 3u; i++) {
            let o = 51u + i * 4u;
            c += vec3(P[o] + P[o + 3u], P[o + 1u] + P[o + 3u], P[o + 2u] + P[o + 3u]) * k[i];
        }
    }
    if (P[65] > 0.5) {
        let y = clamp(luma(c), 0.0, 1.0);
        var zp = ZP;
        var i = 0u;
        for (var k = 0u; k < 5u; k++) { if (zp[k] <= y) { i = k; } }
        let t = sstep(zp[i], zp[i + 1u], y);
        let o = 66u + i * 2u;
        let ev = P[o] * (1.0 - t) + P[o + 2u] * t;
        let sa = P[o + 1u] * (1.0 - t) + P[o + 3u] * t;
        let g = exp2(ev / 2.4);
        let l = luma(c) * g;
        c = l + (c * g - l) * sa;
    }
    if (P[78] > 0.5) {
        let cl = clamp(c, vec3(0.0), vec3(1.0));
        let h = hsl(cl).x / 360.0;
        let mx = max(cl.x, max(cl.y, cl.z));
        let mn = min(cl.x, min(cl.y, cl.z));
        let s = select(0.0, (mx - mn) / max(mx, 1e-6), mx > 1e-4);
        let y = luma(c);
        let w = sstep(0.02, 0.12, s);
        var sat = 1.0;
        var lum = 0.0;
        if (P[80] >= 0.0) { sat *= 1.0 + (tbl(P[80], h) - 0.5) * 2.0 * w; }
        if (P[82] >= 0.0) { sat *= 1.0 + (tbl(P[82], y) - 0.5) * 2.0; }
        if (P[83] >= 0.0) { sat *= 1.0 + (tbl(P[83], s) - 0.5) * 2.0; }
        if (P[81] >= 0.0) { lum += (tbl(P[81], h) - 0.5) * 2.0 * w; }
        if (P[84] >= 0.0) { lum += (tbl(P[84], s) - 0.5) * 2.0; }
        if (P[79] >= 0.0) {
            let v = tbl(P[79], h) - 0.5;
            if (v != 0.0) { c = yiq(c, radians(-(v * 120.0 * w))); }
        }
        if (sat != 1.0) { c = y + (c - y) * sat; }
        if (lum != 0.0) { c *= exp2(lum); }
    }
    if (P[85] > 0.0) {
        let k = 1.0 - P[85] * 0.5;
        c = select(c, k + (1.0 - k) * (1.0 - exp(-(c - k) / (1.0 - k))), c > vec3(k));
    }
    if (P[86] > 0.0) {
        let k = P[86] * 0.3;
        c = select(c, k - k * (1.0 - exp(-(k - c) / k)), c < vec3(k));
    }
    return c;
}
fn lat(o: u32, n: u32, r: u32, g: u32, b: u32) -> vec3<f32> {
    let i = o + (r + g * n + b * n * n) * 3u;
    return vec3(T[i], T[i + 1u], T[i + 2u]);
}
fn lut3(c: vec3<f32>) -> vec3<f32> {
    let n = u32(P[91]);
    let o = u32(P[92]);
    let nf = f32(n - 1u);
    let lo = vec3(P[93], P[94], P[95]);
    let v = clamp((c - lo) / (vec3(P[96], P[97], P[98]) - lo), vec3(0.0), vec3(1.0)) * nf;
    let f = min(floor(v), vec3(nf - 1.0));
    let i = vec3<u32>(f);
    let r = v - f;
    let c0 = mix(mix(lat(o, n, i.x, i.y, i.z), lat(o, n, i.x + 1u, i.y, i.z), r.x), mix(lat(o, n, i.x, i.y + 1u, i.z), lat(o, n, i.x + 1u, i.y + 1u, i.z), r.x), r.y);
    let c1 = mix(mix(lat(o, n, i.x, i.y, i.z + 1u), lat(o, n, i.x + 1u, i.y, i.z + 1u), r.x), mix(lat(o, n, i.x, i.y + 1u, i.z + 1u), lat(o, n, i.x + 1u, i.y + 1u, i.z + 1u), r.x), r.y);
    return mix(c0, c1, r.z);
}
fn grade_px(c0: vec3<f32>) -> vec3<f32> {
    var c = c0;
    if (P[34] > 0.5) { c = cst(c); }
    if (P[49] > 0.5) { c = builtin_lut(u32(P[49]), c); }
    for (var i = 0u; i < 3u; i++) {
        var v = c[i] + P[3u + i];
        v = P[12u + i] * (v + P[6u + i] * (1.0 - v));
        let ga = P[9u + i];
        if (ga != 0.0 && v > 0.0) { v = pow(v, exp2(-ga * 2.5)); }
        c[i] = (v - P[15]) * P[16] + P[15];
    }
    if (P[17] != 0.0 || P[18] != 0.0) {
        let y = luma(c);
        c += P[17] * 0.25 * clamp(1.0 - y / 0.4, 0.0, 1.0) + P[18] * 0.25 * clamp((y - 0.6) / 0.4, 0.0, 1.0);
    }
    if (P[19] != 0.0 || P[20] != 0.0) {
        let t = P[19] / 100.0;
        let k = P[20] / 100.0;
        c *= vec3((1.0 + t * 0.25) * (1.0 + k * 0.08), 1.0 - k * 0.2, (1.0 - t * 0.25) * (1.0 + k * 0.08));
    }
    if (P[21] > 0.5) {
        c = vec3(P[22] * c.x + P[23] * c.y + P[24] * c.z, P[25] * c.x + P[26] * c.y + P[27] * c.z, P[28] * c.x + P[29] * c.y + P[30] * c.z);
    }
    let y = luma(c);
    var sat = P[31];
    if (P[32] != 0.0) { sat *= 1.0 + P[32] / 100.0 * (1.0 - hsl(clamp(c, vec3(0.0), vec3(1.0))).y); }
    if (sat != 1.0) { c = y + (c - y) * sat; }
    if (P[33] != 0.0) { c = yiq(c, radians(P[33])); }
    c = extra(c);
    if (P[87] >= 0.0) { c = vec3(tbl(P[87], c.x), tbl(P[87], c.y), tbl(P[87], c.z)); }
    if (P[88] >= 0.0) { c.x = tbl(P[88], c.x); }
    if (P[89] >= 0.0) { c.y = tbl(P[89], c.y); }
    if (P[90] >= 0.0) { c.z = tbl(P[90], c.z); }
    if (P[91] > 0.5) { c = lut3(c); }
    return c;
}
fn window(x: f32, y: f32, aspect: f32) -> f32 {
    if (P[99] < 0.5) { return 1.0; }
    let dx = (x - P[101]) * aspect;
    let dy = y - P[102];
    let rx = dx * P[106] - dy * P[105];
    let ry = dx * P[105] + dy * P[106];
    let soft = P[107];
    let hw = P[103] * aspect * 0.5;
    let hh = P[104] * 0.5;
    var m = 0.0;
    switch u32(P[100]) {
        case 0u: { m = 1.0 - sstep(1.0 - soft, 1.0 + soft, length(vec2(rx / hw, ry / hh))); }
        case 1u: { m = 1.0 - sstep(-soft, soft, max((abs(rx) - hw) / max(hw, 0.001), (abs(ry) - hh) / max(hh, 0.001))); }
        case 2u: { m = 1.0 - sstep(-soft, soft, ry); }
        default: {
            let n = u32(P[110]);
            let o = u32(P[109]);
            if (n >= 3u) {
                var d2 = 1e30;
                var inside = false;
                for (var i = 0u; i < n; i++) {
                    let j = (i + 1u) % n;
                    let a = vec2(T[o + i * 2u] * aspect, T[o + i * 2u + 1u]);
                    let b = vec2(T[o + j * 2u] * aspect, T[o + j * 2u + 1u]);
                    let e = b - a;
                    let q = vec2(rx, ry) - a;
                    let t = clamp(dot(q, e) / max(dot(e, e), 1e-9), 0.0, 1.0);
                    let r = q - e * t;
                    d2 = min(d2, dot(r, r));
                    if ((a.y > ry) != (b.y > ry)) { if (rx < (b.x - a.x) * (ry - a.y) / (b.y - a.y) + a.x) { inside = !inside; } }
                }
                let s = max(soft * 0.25, 0.0008);
                m = 1.0 - sstep(-s, s, sqrt(d2) * select(1.0, -1.0, inside));
            }
        }
    }
    return select(m, 1.0 - m, P[108] > 0.5);
}
fn qualifier(c: vec3<f32>) -> f32 {
    if (P[111] < 0.5) { return 1.0; }
    let v = hsl(clamp(c, vec3(0.0), vec3(1.0)));
    let so = P[118];
    let dh = abs(rem(v.x - P[112] + 540.0, 360.0) - 180.0);
    let mh = 1.0 - sstep(P[113] * 0.5, P[113] * 0.5 + so * 180.0, dh);
    let ms = sstep(P[114] - so, P[114], v.y) * (1.0 - sstep(P[115], P[115] + so, v.y));
    let ml = sstep(P[116] - so, P[116], v.z) * (1.0 - sstep(P[117], P[117] + so, v.z));
    let m = mh * ms * ml;
    return select(m, 1.0 - m, P[119] > 0.5);
}
fn ai_mask(x: f32, y: f32) -> f32 {
    if (P[121] < 0.0) { return 1.0; }
    let o = u32(P[121]);
    let w = i32(P[122]);
    let h = i32(P[123]);
    let u = x * f32(w) - 0.5;
    let v = y * f32(h) - 0.5;
    let x0 = i32(floor(u));
    let y0 = i32(floor(v));
    let fx = u - f32(x0);
    let fy = v - f32(y0);
    let xa = u32(clamp(x0, 0, w - 1));
    let xb = u32(clamp(x0 + 1, 0, w - 1));
    let ya = u32(clamp(y0, 0, h - 1)) * u32(w);
    let yb = u32(clamp(y0 + 1, 0, h - 1)) * u32(w);
    return mix(mix(T[o + ya + xa], T[o + ya + xb], fx), mix(T[o + yb + xa], T[o + yb + xb], fx), fy);
}
fn node_mask(g: vec3<u32>, c: vec3<f32>) -> f32 {
    let x = (f32(g.x) + 0.5) / P[0];
    let y = (f32(g.y) + 0.5) / P[1];
    return window(x, y, P[0] / P[1]) * qualifier(c) * ai_mask(x, y) * P[120];
}
@compute @workgroup_size(8, 8)
fn grade(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= W() || g.y >= H()) { return; }
    let i = g.y * W() + g.x;
    var o = grade_px(A[i].rgb);
    if (P[2] > 0.5) {
        let a = B[i].rgb;
        o = a + (o - a) * node_mask(g, a);
    }
    D[i] = vec4(o, A[i].a);
}
// A = graded layer, B = its input: the mask goes into alpha
@compute @workgroup_size(8, 8)
fn mask_alpha(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= W() || g.y >= H()) { return; }
    let i = g.y * W() + g.x;
    D[i] = vec4(A[i].rgb, node_mask(g, B[i].rgb));
}

// ---------------------------------------------------------------- composite
fn lum3(c: vec3<f32>) -> f32 { return 0.3 * c.x + 0.59 * c.y + 0.11 * c.z; }
fn mx3(c: vec3<f32>) -> f32 { return max(c.x, max(c.y, c.z)); }
fn mn3(c: vec3<f32>) -> f32 { return min(c.x, min(c.y, c.z)); }
fn set_lum(c0: vec3<f32>, l0: f32) -> vec3<f32> {
    let c = c0 + (l0 - lum3(c0));
    let l = lum3(c);
    let n = mn3(c);
    let x = mx3(c);
    if (n < 0.0 && l > n) { return l + (c - l) * l / (l - n); }
    if (x > 1.0 && x > l) { return l + (c - l) * (1.0 - l) / (x - l); }
    return c;
}
fn set_sat(c: vec3<f32>, s: f32) -> vec3<f32> {
    let n = mn3(c);
    let x = mx3(c);
    if (x - n < 1e-6) { return vec3(0.0); }
    return (c - n) * s / (x - n);
}
fn overlay(b: f32, s: f32) -> f32 {
    if (b < 0.5) { return 2.0 * b * s; }
    return 1.0 - 2.0 * (1.0 - b) * (1.0 - s);
}
fn blend_ch(m: u32, b: f32, s: f32) -> f32 {
    switch m {
        case 1u: { return b + s; }
        case 2u: { return b * s; }
        case 3u: { return 1.0 - (1.0 - b) * (1.0 - s); }
        case 4u: { return overlay(b, s); }
        case 5u: { return min(b, s); }
        case 6u: { return max(b, s); }
        case 7u: { return abs(b - s); }
        case 8u: { return max(b - s, 0.0); }
        case 9u: { if (s <= 0.001) { return select(1.0, 0.0, b <= 0.0); } return min(b / s, 1.0); }
        case 10u: { if (b <= 0.0) { return 0.0; } if (s >= 1.0) { return 1.0; } return min(b / (1.0 - s), 1.0); }
        case 11u: { if (b >= 1.0) { return 1.0; } if (s <= 0.0) { return 0.0; } return 1.0 - min((1.0 - b) / s, 1.0); }
        case 12u: { return max(b + s - 1.0, 0.0); }
        case 13u: { return overlay(s, b); }
        case 14u: {
            if (s <= 0.5) { return b - (1.0 - 2.0 * s) * b * (1.0 - b); }
            var d = sqrt(max(b, 0.0));
            if (b <= 0.25) { d = ((16.0 * b - 12.0) * b + 4.0) * b; }
            return b + (2.0 * s - 1.0) * (d - b);
        }
        case 15u: { return b + s - 2.0 * b * s; }
        default: { return s; }
    }
}
fn blend(m: u32, b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    switch m {
        case 0u: { return s; }
        case 16u: { return set_lum(set_sat(s, mx3(b) - mn3(b)), lum3(b)); }
        case 17u: { return set_lum(set_sat(b, mx3(s) - mn3(s)), lum3(b)); }
        case 18u: { return set_lum(s, lum3(b)); }
        case 19u: { return set_lum(b, lum3(s)); }
        default: { return vec3(blend_ch(m, b.x, s.x), blend_ch(m, b.y, s.y), blend_ch(m, b.z, s.z)); }
    }
}
fn at(x: i32, y: i32, w: i32, h: i32) -> vec4<f32> { return A[u32(clamp(y, 0, h - 1) * w + clamp(x, 0, w - 1))]; }
// A = source, D = canvas
@compute @workgroup_size(8, 8)
fn composite(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= W() || g.y >= H()) { return; }
    let i = g.y * W() + g.x;
    let d = D[i];
    var p = vec4(0.0);
    if (P[17] > 0.5) {
        p = A[i];
    } else {
        let px = f32(g.x) + 0.5 - P[6];
        let py = f32(g.y) + 0.5 - P[7];
        let u = (px * P[9] - py * P[8]) / P[4] + P[2] / 2.0;
        let v = (px * P[8] + py * P[9]) / P[5] + P[3] / 2.0;
        if (u < P[10] || v < P[12] || u >= P[11] || v >= P[13]) { return; }
        let w = i32(P[2]);
        let h = i32(P[3]);
        let x0 = floor(u - 0.5);
        let y0 = floor(v - 0.5);
        let fx = u - 0.5 - x0;
        let fy = v - 0.5 - y0;
        let x = i32(x0);
        let y = i32(y0);
        p = (at(x, y, w, h) * (1.0 - fx) + at(x + 1, y, w, h) * fx) * (1.0 - fy) + (at(x, y + 1, w, h) * (1.0 - fx) + at(x + 1, y + 1, w, h) * fx) * fy;
        p.a *= clamp(min(min(u, P[2] - u), min(v, P[3] - v)), 0.0, 1.0);
    }
    let a = clamp(p.a * P[14], 0.0, 1.0);
    if (a <= 0.0) { return; }
    let m = u32(P[15]);
    if (d.a >= 0.9999) {
        D[i] = vec4(d.rgb * (1.0 - a) + blend(m, d.rgb, p.rgb) * a, d.a);
    } else {
        let o = a + d.a * (1.0 - a);
        var s = p.rgb;
        if (d.a > 0.0) { s = blend(m, d.rgb, p.rgb); }
        D[i] = vec4((s * a + d.rgb * d.a * (1.0 - a)) / o, o);
    }
}
@compute @workgroup_size(8, 8)
fn matte(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= W() || g.y >= H()) { return; }
    let i = g.y * W() + g.x;
    D[i] = vec4(vec3(node_mask(g, A[i].rgb)), A[i].a);
}
@compute @workgroup_size(8, 8)
fn dissolve(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= W() || g.y >= H()) { return; }
    let i = g.y * W() + g.x;
    let wa = A[i].a * (1.0 - P[2]);
    let wb = B[i].a * P[2];
    let s = wa + wb;
    if (s <= 0.0) { D[i] = vec4(0.0); return; }
    D[i] = vec4(A[i].rgb * (wa / s) + B[i].rgb * (wb / s), s);
}
@compute @workgroup_size(8, 8)
fn copy(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= W() || g.y >= H()) { return; }
    let i = g.y * W() + g.x;
    D[i] = A[i];
}
