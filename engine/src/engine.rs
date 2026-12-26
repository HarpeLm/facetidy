//! Face detection (YuNet) and face prints (SFace), run with the pure-Rust `rten` runtime.
//! Pre- and post-processing follow OpenCV's FaceDetectorYN / FaceRecognizerSF so the models
//! see the same input they were trained and published with.

use anyhow::{anyhow, Context, Result};
use image::RgbImage;

use rten::{Model, NodeId, RunOptions, ThreadPool};
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, Tensor};
use std::path::Path;
use std::sync::Arc;

pub const DET_SIZE: usize = 640;
pub const EMB_DIM: usize = 128;
const ALIGN: usize = 112;
const STRIDES: [usize; 3] = [8, 16, 32];

/// Where the five landmarks (two eyes, nose, two mouth corners) sit in a 112x112 aligned face.
const TEMPLATE: [[f32; 2]; 5] = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
];

thread_local! {
    // Each scanning thread runs its model on a one-thread pool of its own; the photos
    // themselves are processed in parallel, so the models must not also fan out.
    static POOL: Arc<ThreadPool> = Arc::new(ThreadPool::with_num_threads(1));
}

fn run_opts() -> Option<RunOptions> {
    let mut o = RunOptions::default();
    o.thread_pool = Some(POOL.with(|p| p.clone()));
    Some(o)
}

#[derive(Clone, Debug)]
pub struct Det {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub score: f32,
    pub lm: [[f32; 2]; 5],
}

pub struct Engine {
    det: Model,
    det_in: NodeId,
    det_out: Vec<NodeId>,
    rec: Model,
    rec_in: NodeId,
    rec_out: NodeId,
}

impl Engine {
    pub fn load(models: &Path) -> Result<Engine> {
        let det_path = models.join("face_detection_yunet_2023mar.onnx");
        let rec_path = models.join("face_recognition_sface_2021dec.onnx");
        let det = Model::load_file(&det_path).map_err(|e| anyhow!("{}: {e}", det_path.display()))?;
        let rec = Model::load_file(&rec_path).map_err(|e| anyhow!("{}: {e}", rec_path.display()))?;
        let det_in = *det.input_ids().first().context("detector has no input")?;
        let mut det_out = Vec::new();
        for kind in ["cls", "obj", "bbox", "kps"] {
            for s in STRIDES {
                let name = format!("{kind}_{s}");
                det_out.push(det.find_node(&name).ok_or_else(|| anyhow!("detector output {name} not found"))?);
            }
        }
        let rec_in = *rec.input_ids().first().context("recogniser has no input")?;
        let rec_out = *rec.output_ids().first().context("recogniser has no output")?;
        Ok(Engine { det, det_in, det_out, rec, rec_in, rec_out })
    }

    pub fn describe(&self) -> String {
        let name = |m: &Model, id: NodeId| {
            m.node_info(id)
                .map(|n| format!("{} {:?}", n.name().unwrap_or("?"), n.shape()))
                .unwrap_or_default()
        };
        let mut s = format!("detector input: {}\n", name(&self.det, self.det_in));
        for &o in self.det.output_ids() {
            s += &format!("detector output: {}\n", name(&self.det, o));
        }
        s += &format!("recogniser input: {}\n", name(&self.rec, self.rec_in));
        s += &format!("recogniser output: {}\n", name(&self.rec, self.rec_out));
        s
    }

    /// Find faces. Coordinates are in pixels of `img`.
    pub fn detect(&self, img: &RgbImage, min_score: f32) -> Result<Vec<Det>> {
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return Ok(vec![]);
        }
        let scale = (DET_SIZE as f32 / w as f32).min(DET_SIZE as f32 / h as f32).min(1.0);
        let small_owned;
        let small: &RgbImage = if scale < 1.0 {
            let nw = ((w as f32 * scale).round() as u32).clamp(1, DET_SIZE as u32);
            let nh = ((h as f32 * scale).round() as u32).clamp(1, DET_SIZE as u32);
            small_owned = image::imageops::thumbnail(img, nw, nh);
            &small_owned
        } else {
            img
        };
        let plane = DET_SIZE * DET_SIZE;
        let mut data = vec![0f32; 3 * plane];
        for (x, y, p) in small.enumerate_pixels() {
            let i = y as usize * DET_SIZE + x as usize;
            data[i] = p[2] as f32; // B
            data[plane + i] = p[1] as f32; // G
            data[2 * plane + i] = p[0] as f32; // R
        }
        let input = NdTensor::from_data([1, 3, DET_SIZE, DET_SIZE], data);
        let outs = self
            .det
            .run(vec![(self.det_in, input.into())], &self.det_out, run_opts())
            .map_err(|e| anyhow!("detector run: {e}"))?;
        let mut flat: Vec<Vec<f32>> = Vec::with_capacity(12);
        for v in outs {
            let t: Tensor<f32> = v.try_into().map_err(|_| anyhow!("detector output is not f32"))?;
            flat.push(t.to_vec());
        }
        let mut dets = Vec::new();
        for (si, &stride) in STRIDES.iter().enumerate() {
            let cols = DET_SIZE / stride;
            let rows = DET_SIZE / stride;
            let (cls, obj, bbox, kps) = (&flat[si], &flat[3 + si], &flat[6 + si], &flat[9 + si]);
            if cls.len() < rows * cols || bbox.len() < rows * cols * 4 || kps.len() < rows * cols * 10 {
                return Err(anyhow!("detector output has an unexpected size"));
            }
            for r in 0..rows {
                for c in 0..cols {
                    let idx = r * cols + c;
                    let score = (cls[idx].clamp(0.0, 1.0) * obj[idx].clamp(0.0, 1.0)).sqrt();
                    if score < min_score {
                        continue;
                    }
                    let s = stride as f32;
                    let cx = (c as f32 + bbox[idx * 4]) * s;
                    let cy = (r as f32 + bbox[idx * 4 + 1]) * s;
                    let bw = bbox[idx * 4 + 2].exp() * s;
                    let bh = bbox[idx * 4 + 3].exp() * s;
                    let mut lm = [[0f32; 2]; 5];
                    for n in 0..5 {
                        lm[n][0] = (kps[idx * 10 + 2 * n] + c as f32) * s / scale;
                        lm[n][1] = (kps[idx * 10 + 2 * n + 1] + r as f32) * s / scale;
                    }
                    dets.push(Det {
                        x: (cx - bw / 2.0) / scale,
                        y: (cy - bh / 2.0) / scale,
                        w: bw / scale,
                        h: bh / scale,
                        score,
                        lm,
                    });
                }
            }
        }
        Ok(nms(dets, 0.3))
    }

    /// The 128-number face print of one detected face, length 1.
    pub fn embed(&self, img: &RgbImage, det: &Det) -> Result<Vec<f32>> {
        let aligned = align(img, &det.lm);
        self.embed_aligned(&aligned)
    }

    pub fn embed_aligned(&self, aligned: &[u8]) -> Result<Vec<f32>> {
        let plane = ALIGN * ALIGN;
        let mut data = vec![0f32; 3 * plane];
        for i in 0..plane {
            data[i] = aligned[i * 3] as f32; // R
            data[plane + i] = aligned[i * 3 + 1] as f32; // G
            data[2 * plane + i] = aligned[i * 3 + 2] as f32; // B
        }
        let input = NdTensor::from_data([1, 3, ALIGN, ALIGN], data);
        let out = self
            .rec
            .run(vec![(self.rec_in, input.into())], &[self.rec_out], run_opts())
            .map_err(|e| anyhow!("recogniser run: {e}"))?;
        let t: Tensor<f32> = out
            .into_iter()
            .next()
            .context("no recogniser output")?
            .try_into()
            .map_err(|_| anyhow!("recogniser output is not f32"))?;
        let mut e = t.to_vec();
        if e.len() != EMB_DIM {
            return Err(anyhow!("face print has {} numbers, expected {EMB_DIM}", e.len()));
        }
        let norm = e.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
        for v in &mut e {
            *v /= norm;
        }
        Ok(e)
    }
}

fn iou(a: &Det, b: &Det) -> f32 {
    let x1 = a.x.max(b.x);
    let y1 = a.y.max(b.y);
    let x2 = (a.x + a.w).min(b.x + b.w);
    let y2 = (a.y + a.h).min(b.y + b.h);
    let inter = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
    inter / (a.w * a.h + b.w * b.h - inter).max(1e-6)
}

fn nms(mut dets: Vec<Det>, thr: f32) -> Vec<Det> {
    dets.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    let mut keep: Vec<Det> = Vec::new();
    for d in dets {
        if keep.iter().all(|k| iou(k, &d) <= thr) {
            keep.push(d);
        }
    }
    keep
}

/// Rotate, scale and shift the face so its landmarks land on TEMPLATE; returns 112x112 RGB bytes.
pub fn align(img: &RgbImage, lm: &[[f32; 2]; 5]) -> Vec<u8> {
    // Least-squares similarity transform src -> dst: u = a*x - b*y + tx, v = b*x + a*y + ty
    let (mut mx, mut my, mut ux, mut uy) = (0f32, 0f32, 0f32, 0f32);
    for i in 0..5 {
        mx += lm[i][0];
        my += lm[i][1];
        ux += TEMPLATE[i][0];
        uy += TEMPLATE[i][1];
    }
    mx /= 5.0;
    my /= 5.0;
    ux /= 5.0;
    uy /= 5.0;
    let (mut num_a, mut num_b, mut den) = (0f32, 0f32, 0f32);
    for i in 0..5 {
        let (px, py) = (lm[i][0] - mx, lm[i][1] - my);
        let (qx, qy) = (TEMPLATE[i][0] - ux, TEMPLATE[i][1] - uy);
        num_a += px * qx + py * qy;
        num_b += px * qy - py * qx;
        den += px * px + py * py;
    }
    let den = den.max(1e-6);
    let a = num_a / den;
    let b = num_b / den;
    let tx = ux - (a * mx - b * my);
    let ty = uy - (b * mx + a * my);
    let det = (a * a + b * b).max(1e-12);
    // Source pixels per output pixel; big faces are averaged over a small grid to avoid aliasing.
    let step = 1.0 / det.sqrt();
    let n = (step.ceil() as usize).clamp(1, 4);
    let (w, h) = (img.width() as i64, img.height() as i64);
    let raw = img.as_raw();
    let sample = |x: f32, y: f32| -> [f32; 3] {
        let x0 = x.floor();
        let y0 = y.floor();
        let (fx, fy) = (x - x0, y - y0);
        let mut out = [0f32; 3];
        for (dy, wy) in [(0i64, 1.0 - fy), (1, fy)] {
            for (dx, wx) in [(0i64, 1.0 - fx), (1, fx)] {
                let (xi, yi) = (x0 as i64 + dx, y0 as i64 + dy);
                if xi < 0 || yi < 0 || xi >= w || yi >= h {
                    continue;
                }
                let o = (yi * w + xi) as usize * 3;
                let wgt = wx * wy;
                out[0] += raw[o] as f32 * wgt;
                out[1] += raw[o + 1] as f32 * wgt;
                out[2] += raw[o + 2] as f32 * wgt;
            }
        }
        out
    };
    let mut out = vec![0u8; ALIGN * ALIGN * 3];
    for v in 0..ALIGN {
        for u in 0..ALIGN {
            let mut acc = [0f32; 3];
            for sy in 0..n {
                for sx in 0..n {
                    let du = u as f32 + (sx as f32 + 0.5) / n as f32 - 0.5 - tx;
                    let dv = v as f32 + (sy as f32 + 0.5) / n as f32 - 0.5 - ty;
                    let x = (a * du + b * dv) / det;
                    let y = (-b * du + a * dv) / det;
                    let s = sample(x, y);
                    acc[0] += s[0];
                    acc[1] += s[1];
                    acc[2] += s[2];
                }
            }
            let k = (n * n) as f32;
            let o = (v * ALIGN + u) * 3;
            out[o] = (acc[0] / k).round().clamp(0.0, 255.0) as u8;
            out[o + 1] = (acc[1] / k).round().clamp(0.0, 255.0) as u8;
            out[o + 2] = (acc[2] / k).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

#[inline]
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0f32; 8];
    for (ca, cb) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            acc[i] += ca[i] * cb[i];
        }
    }
    acc.iter().sum()
}
