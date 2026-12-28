//! Motion estimation between two frames (coarse to fine Lucas-Kanade) and
//! motion compensated in-between frames for retiming and smooth cuts.
use crate::imgops::{luma, par_rows, Img};

#[derive(Clone)]
struct Plane {
    w: usize,
    h: usize,
    v: Vec<f32>,
}
impl Plane {
    fn new(w: usize, h: usize) -> Self {
        Plane { w, h, v: vec![0.0; w * h] }
    }
    #[inline]
    fn at(&self, x: i64, y: i64) -> f32 {
        self.v[y.clamp(0, self.h as i64 - 1) as usize * self.w + x.clamp(0, self.w as i64 - 1) as usize]
    }
    #[inline]
    fn sample(&self, x: f32, y: f32) -> f32 {
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (xi, yi) = (x0 as i64, y0 as i64);
        let a = self.at(xi, yi) * (1.0 - fx) + self.at(xi + 1, yi) * fx;
        let b = self.at(xi, yi + 1) * (1.0 - fx) + self.at(xi + 1, yi + 1) * fx;
        a * (1.0 - fy) + b * fy
    }
    fn half(&self) -> Plane {
        let mut o = Plane::new((self.w / 2).max(1), (self.h / 2).max(1));
        for y in 0..o.h {
            for x in 0..o.w {
                let (a, b) = (x as i64 * 2, y as i64 * 2);
                o.v[y * o.w + x] = (self.at(a, b) + self.at(a + 1, b) + self.at(a, b + 1) + self.at(a + 1, b + 1)) * 0.25;
            }
        }
        o
    }
    /// box average with radius r
    fn boxed(&self, r: i64) -> Plane {
        let mut t = Plane::new(self.w, self.h);
        let n = (2 * r + 1) as f32;
        for y in 0..self.h {
            let mut acc: f32 = (-r..=r).map(|k| self.at(k, y as i64)).sum();
            for x in 0..self.w {
                t.v[y * self.w + x] = acc / n;
                acc += self.at(x as i64 + r + 1, y as i64) - self.at(x as i64 - r, y as i64);
            }
        }
        let mut o = Plane::new(self.w, self.h);
        for x in 0..self.w {
            let mut acc: f32 = (-r..=r).map(|k| t.at(x as i64, k)).sum();
            for y in 0..self.h {
                o.v[y * self.w + x] = acc / n;
                acc += t.at(x as i64, y as i64 + r + 1) - t.at(x as i64, y as i64 - r);
            }
        }
        o
    }
}

fn small_luma(i: &Img, w: usize, h: usize) -> Plane {
    let mut o = Plane::new(w, h);
    let (sx, sy) = (i.w as f32 / w as f32, i.h as f32 / h as f32);
    for y in 0..h {
        for x in 0..w {
            // average of 4 samples inside the cell
            let mut s = 0.0;
            for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                s += luma(&i.get(((x as f32 + dx) * sx) as i64, ((y as f32 + dy) * sy) as i64));
            }
            o.v[y * w + x] = s * 0.25;
        }
    }
    o
}

impl Flow {
    /// motion at a place, all in parts of the picture (0..1)
    pub fn at(&self, x: f32, y: f32) -> (f32, f32) {
        let (w, h) = (self.u.w as f32, self.u.h as f32);
        let (px, py) = (x * w - 0.5, y * h - 0.5);
        (self.u.sample(px, py) / w, self.v.sample(px, py) / h)
    }
}
/// motion field a -> b on a reduced grid (values in pixels of the grid)
pub struct Flow {
    u: Plane,
    v: Plane,
}

pub fn estimate(a: &Img, b: &Img) -> Flow {
    let w = a.w.min(480).max(16);
    let h = (a.h * w / a.w.max(1)).max(9);
    let (mut pa, mut pb) = (vec![small_luma(a, w, h)], vec![small_luma(b, w, h)]);
    while pa.last().unwrap().w > 32 && pa.last().unwrap().h > 24 && pa.len() < 5 {
        let (x, y) = (pa.last().unwrap().half(), pb.last().unwrap().half());
        pa.push(x);
        pb.push(y);
    }
    let l = pa.len() - 1;
    let mut u = Plane::new(pa[l].w, pa[l].h);
    let mut v = u.clone();
    for lv in (0..=l).rev() {
        let (a, b) = (&pa[lv], &pb[lv]);
        if u.w != a.w || u.h != a.h {
            let (sx, sy) = (u.w as f32 / a.w as f32, u.h as f32 / a.h as f32);
            let up = |p: &Plane, k: f32| {
                let mut o = Plane::new(a.w, a.h);
                for y in 0..a.h {
                    for x in 0..a.w {
                        o.v[y * a.w + x] = p.sample((x as f32 + 0.5) * sx - 0.5, (y as f32 + 0.5) * sy - 0.5) * k;
                    }
                }
                o
            };
            let (nu, nv) = (up(&u, 1.0 / sx), up(&v, 1.0 / sy));
            u = nu;
            v = nv;
        }
        for _ in 0..4 {
            let n = a.w * a.h;
            let mut q: Vec<Plane> = (0..5).map(|_| Plane::new(a.w, a.h)).collect();
            let mut bw = Plane::new(a.w, a.h);
            for y in 0..a.h {
                for x in 0..a.w {
                    let i = y * a.w + x;
                    bw.v[i] = b.sample(x as f32 + u.v[i], y as f32 + v.v[i]);
                }
            }
            for y in 0..a.h as i64 {
                for x in 0..a.w as i64 {
                    let i = y as usize * a.w + x as usize;
                    let ix = (a.at(x + 1, y) - a.at(x - 1, y) + bw.at(x + 1, y) - bw.at(x - 1, y)) * 0.25;
                    let iy = (a.at(x, y + 1) - a.at(x, y - 1) + bw.at(x, y + 1) - bw.at(x, y - 1)) * 0.25;
                    let it = bw.v[i] - a.v[i];
                    q[0].v[i] = ix * ix;
                    q[1].v[i] = ix * iy;
                    q[2].v[i] = iy * iy;
                    q[3].v[i] = ix * it;
                    q[4].v[i] = iy * it;
                }
            }
            let q: Vec<Plane> = std::thread::scope(|s| {
                let hs: Vec<_> = q.iter().map(|p| s.spawn(move || p.boxed(4))).collect();
                hs.into_iter().map(|h| h.join().unwrap()).collect()
            });
            for i in 0..n {
                let (xx, xy, yy, xt, yt) = (q[0].v[i] + 2e-5, q[1].v[i], q[2].v[i] + 2e-5, q[3].v[i], q[4].v[i]);
                let det = xx * yy - xy * xy;
                let du = (-(yy * xt - xy * yt) / det).clamp(-2.0, 2.0);
                let dv = (-(xx * yt - xy * xt) / det).clamp(-2.0, 2.0);
                u.v[i] += du;
                v.v[i] += dv;
            }
            u = u.boxed(2);
            v = v.boxed(2);
        }
    }
    Flow { u, v }
}

/// picture at time t (0 = a, 1 = b) between two frames of the same size
pub fn between(a: &Img, b: &Img, f: &Flow, t: f32) -> Img {
    let (w, h) = (a.w, a.h);
    let mut o = Img::new(w, h);
    let (gx, gy) = (f.u.w as f32 / w as f32, f.u.h as f32 / h as f32);
    par_rows(&mut o, |y, row| {
        for (x, p) in row.iter_mut().enumerate() {
            let (sx, sy) = ((x as f32 + 0.5) * gx - 0.5, (y as f32 + 0.5) * gy - 0.5);
            let (mut u, mut v) = (f.u.sample(sx, sy), f.v.sample(sx, sy));
            // the vector of the pixel that lands here, not of the pixel that starts here
            for _ in 0..2 {
                let (qx, qy) = (sx - u * t, sy - v * t);
                u = f.u.sample(qx, qy);
                v = f.v.sample(qx, qy);
            }
            let (ux, vy) = (u / gx, v / gy);
            let (xf, yf) = (x as f32, y as f32);
            let ca = a.sample(xf - ux * t, yf - vy * t);
            let cb = b.sample(xf + ux * (1.0 - t), yf + vy * (1.0 - t));
            for c in 0..4 {
                p[c] = ca[c] * (1.0 - t) + cb[c] * t;
            }
        }
    });
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pic(ox: f32) -> Img {
        let mut i = Img::new(320, 180);
        for y in 0..180 {
            for x in 0..320 {
                let (fx, fy) = (x as f32 - ox, y as f32);
                let v = 0.5 + 0.2 * (fx * 0.09).sin() * (fy * 0.07).cos() + 0.2 * (fx * 0.031 + fy * 0.05).sin();
                i.px[y * 320 + x] = [v, v, v, 1.0];
            }
        }
        i
    }
    #[test]
    fn halfway_picture_is_moved_not_blended() {
        let (a, b, m) = (pic(0.0), pic(12.0), pic(6.0));
        let g = between(&a, &b, &estimate(&a, &b), 0.5);
        let mut e_flow = 0.0;
        let mut e_mix = 0.0;
        for y in 20..160 {
            for x in 30..290 {
                let i = y * 320 + x;
                e_flow += (g.px[i][0] - m.px[i][0]).abs();
                e_mix += ((a.px[i][0] + b.px[i][0]) / 2.0 - m.px[i][0]).abs();
            }
        }
        assert!(e_flow < e_mix * 0.25, "Bewegung {e_flow}, Blende {e_mix}");
    }
}
