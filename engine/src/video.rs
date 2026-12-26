//! Find the faces in videos.
//!
//! One frame every few seconds is read through ffmpeg (which must be installed). The same
//! person seen in many frames is folded into one face, with the number of frames they were
//! seen in. A video is stored like a photo: one line in faces.jsonl, one face per person.
//! Videos are only ever opened for reading.

use crate::engine::{dot, Engine, EMB_DIM};
use crate::scan::{self, blank_record, face_thumb, long_path, Out, Sink, MIN_SCORE};
use crate::store::{self, FaceRec, VideoRec};
use anyhow::{bail, Result};
use image::RgbImage;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const EXTS: [&str; 15] = ["mp4", "mov", "m4v", "avi", "3gp", "3g2", "mkv", "wmv", "mpg", "mpeg", "mts", "m2ts", "flv", "webm", "vob"];
/// Seconds between the frames that are looked at.
const STEP: f32 = 2.0;
/// A long video is looked at more sparsely, so that no video needs more frames than this.
const MAX_FRAMES: f32 = 300.0;
/// Frames are shrunk so that their longer side is at most this.
const LONG_SIDE: u32 = 1280;
/// Faces in video frames are softer than in photos, so they must be a little larger.
const MIN_FACE: f32 = 48.0;
/// Two faces in one video at least this alike are the same person.
const SAME: f32 = 0.50;
/// If ffmpeg sends nothing for this long, the video is given up.
const STALL: Duration = Duration::from_secs(180);

struct Frame {
    img: RgbImage,
    /// seconds from the start of the video
    at: f32,
}

/// One person inside one video.
struct Track {
    sum: Vec<f32>,
    n: u32,
    quality: f32,
    b: [f32; 4],
    score: f32,
    thumb: Vec<u8>,
    at: f32,
}

fn unit(v: &[f32]) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    v.iter().map(|x| x / norm).collect()
}

fn duration_of(ffprobe: &str, path: &str) -> f32 {
    Command::new(ffprobe)
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
        .arg(long_path(path))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<f32>().ok())
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(0.0)
}

/// Read one "P6 <width> <height> 255" picture from the stream. None at the end.
fn read_ppm(rd: &mut impl BufRead) -> Option<RgbImage> {
    let mut nums = [0u32; 3];
    let mut magic = [0u8; 2];
    rd.read_exact(&mut magic).ok()?;
    if &magic != b"P6" {
        return None;
    }
    for n in nums.iter_mut() {
        let mut seen = false;
        loop {
            let mut b = [0u8; 1];
            rd.read_exact(&mut b).ok()?;
            if b[0].is_ascii_digit() {
                *n = n.checked_mul(10)?.checked_add((b[0] - b'0') as u32)?;
                seen = true;
            } else if seen {
                break;
            }
        }
    }
    let (w, h) = (nums[0], nums[1]);
    if w == 0 || h == 0 || w > 8192 || h > 8192 || nums[2] != 255 {
        return None;
    }
    let mut buf = vec![0u8; w as usize * h as usize * 3];
    rd.read_exact(&mut buf).ok()?;
    RgbImage::from_raw(w, h, buf)
}

/// Run ffmpeg on one video and hand its frames to `each`. Returns how many frames came.
fn frames(ffmpeg: &str, path: &str, step: f32, keyframes_only: bool, mut each: impl FnMut(Frame)) -> Result<usize> {
    let filter = format!(
        "select='isnan(prev_selected_t)+gte(t-prev_selected_t\\,{step:.3})',scale=w='if(gt(iw\\,ih)\\,min({LONG_SIDE}\\,iw)\\,-2)':h='if(gt(iw\\,ih)\\,-2\\,min({LONG_SIDE}\\,ih))',showinfo"
    );
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-nostdin", "-nostats", "-loglevel", "info", "-threads", "2"]);
    if keyframes_only {
        cmd.args(["-skip_frame", "nokey"]);
    }
    cmd.arg("-i").arg(long_path(path));
    cmd.args(["-map", "0:v:0", "-an", "-sn", "-dn", "-vf", &filter, "-fps_mode", "passthrough", "-c:v", "ppm", "-f", "image2pipe", "-"]);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| anyhow::anyhow!("cannot start ffmpeg ({e}); is it installed?"))?;
    let (out, err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());

    // ffmpeg writes the time of every frame it passes on to its log.
    let (ttx, trx) = mpsc::channel::<f32>();
    let log = std::thread::spawn(move || {
        let mut last = String::new();
        for line in BufReader::new(err).lines().map_while(|l| l.ok()) {
            if line.contains("Parsed_showinfo") {
                if let Some(t) = line.split("pts_time:").nth(1).and_then(|r| r.split_whitespace().next()).and_then(|t| t.parse::<f32>().ok()) {
                    let _ = ttx.send(t);
                }
            } else if !line.trim().is_empty() {
                last = line;
            }
        }
        last
    });
    let (ftx, frx) = mpsc::sync_channel::<RgbImage>(2);
    let pics = std::thread::spawn(move || {
        let mut rd = BufReader::with_capacity(1 << 20, out);
        while let Some(img) = read_ppm(&mut rd) {
            if ftx.send(img).is_err() {
                break;
            }
        }
        // drain, so that ffmpeg can end even when we stopped listening
        let _ = std::io::copy(&mut rd, &mut std::io::sink());
    });

    let mut n = 0usize;
    let mut stalled = false;
    loop {
        match frx.recv_timeout(STALL) {
            Ok(img) => {
                let at = trx.recv_timeout(Duration::from_secs(5)).unwrap_or(n as f32 * step);
                each(Frame { img, at });
                n += 1;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                stalled = true;
                let _ = child.kill();
                break;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(frx);
    let _ = child.wait();
    let _ = pics.join();
    let last = log.join().unwrap_or_default();
    if stalled {
        bail!("ffmpeg stopped answering on this video");
    }
    if n == 0 && !last.is_empty() && (last.contains("Error") || last.contains("Invalid") || last.contains("No such") || last.contains("does not contain")) {
        bail!("{}", last.chars().take(180).collect::<String>());
    }
    Ok(n)
}

struct Pass {
    got: Result<usize>,
    tracks: Vec<Track>,
    size: (u32, u32),
    fault: Option<String>,
}

/// Look at the frames of one video once and collect the people in it.
fn pass(engine: &Engine, ffmpeg: &str, path: &str, step: f32, keyframes_only: bool) -> Pass {
    let mut tracks: Vec<Track> = Vec::new();
    let mut size = (0u32, 0u32);
    let mut fault: Option<String> = None;
    let got = frames(ffmpeg, path, step, keyframes_only, |fr: Frame| {
        size = (fr.img.width(), fr.img.height());
        if fault.is_some() {
            return;
        }
        let work = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
            for d in engine.detect(&fr.img, MIN_SCORE)? {
                if d.w.min(d.h) < MIN_FACE {
                    continue;
                }
                let e = engine.embed(&fr.img, &d)?;
                let quality = d.score * d.w.min(d.h);
                let best = tracks.iter().enumerate().map(|(i, t)| (i, dot(&unit(&t.sum), &e))).max_by(|a, b| a.1.total_cmp(&b.1));
                match best {
                    Some((i, like)) if like >= SAME => {
                        let t = &mut tracks[i];
                        for (s, v) in t.sum.iter_mut().zip(&e) {
                            *s += v;
                        }
                        t.n += 1;
                        if quality > t.quality {
                            t.quality = quality;
                            t.b = [d.x, d.y, d.w, d.h];
                            t.score = d.score;
                            t.thumb = face_thumb(&fr.img, &d);
                            t.at = fr.at;
                        }
                    }
                    _ => tracks.push(Track { sum: e, n: 1, quality, b: [d.x, d.y, d.w, d.h], score: d.score, thumb: face_thumb(&fr.img, &d), at: fr.at }),
                }
            }
            Ok(())
        }));
        match work {
            Ok(Ok(())) => {}
            Ok(Err(e)) => fault = Some(format!("{e:#}")),
            Err(_) => fault = Some("the face model crashed on a frame of this video".into()),
        }
    });
    Pass { got, tracks, size, fault }
}

fn process(engine: &Engine, ffmpeg: &str, ffprobe: &str, path: &str) -> Out {
    let mut rec = blank_record(path);
    let duration = duration_of(ffprobe, path);
    let step = STEP.max(duration / MAX_FRAMES);
    // Reading only the key frames is many times faster. Videos with very few of them are read in full.
    let mut p = pass(engine, ffmpeg, path, step, true);
    if matches!(p.got, Ok(n) if n < 3 && (duration > 8.0 || n == 0)) {
        p = pass(engine, ffmpeg, path, step, false);
    }
    let Pass { got, mut tracks, size, mut fault } = p;
    let n_frames = match got {
        Ok(n) => n,
        Err(e) => {
            fault.get_or_insert(format!("{e:#}"));
            0
        }
    };
    if let Some(why) = fault {
        rec.err = Some(why.chars().take(200).collect());
        return Out { rec, thumbs: vec![] };
    }
    if n_frames == 0 {
        rec.err = Some("no picture could be read from this video".into());
        return Out { rec, thumbs: vec![] };
    }

    // Fold together people that were split while their first frames were unclear.
    let mut i = 0;
    while i < tracks.len() {
        let mut j = i + 1;
        while j < tracks.len() {
            if dot(&unit(&tracks[i].sum), &unit(&tracks[j].sum)) >= SAME {
                let t = tracks.remove(j);
                let keep = &mut tracks[i];
                for (s, v) in keep.sum.iter_mut().zip(&t.sum) {
                    *s += v;
                }
                keep.n += t.n;
                if t.quality > keep.quality {
                    keep.quality = t.quality;
                    keep.b = t.b;
                    keep.score = t.score;
                    keep.thumb = t.thumb;
                    keep.at = t.at;
                }
            } else {
                j += 1;
            }
        }
        i += 1;
    }
    // Someone seen in a single frame is a passer-by or a blurred frame, unless the video is very short.
    let need = if n_frames >= 4 { 2 } else { 1 };
    tracks.retain(|t| t.n >= need && t.sum.len() == EMB_DIM);
    tracks.sort_by(|a, b| b.n.cmp(&a.n));
    tracks.truncate(60);

    rec.w = size.0;
    rec.h = size.1;
    rec.v = Some(VideoRec { d: duration, fr: n_frames as u32 });
    let mut thumbs = Vec::new();
    for t in tracks {
        rec.f.push(FaceRec { b: t.b, sc: t.score, e: unit(&t.sum), t: [0, 0], n: Some(t.n), ts: Some(t.at) });
        thumbs.push(t.thumb);
    }
    Out { rec, thumbs }
}

fn tool_works(name: &str) -> bool {
    Command::new(name).arg("-version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false)
}

/// The place of ffprobe that belongs to this ffmpeg.
pub fn ffprobe_for(ffmpeg: &str) -> String {
    if ffmpeg.to_lowercase().ends_with("ffmpeg.exe") { format!("{}ffprobe.exe", &ffmpeg[..ffmpeg.len() - 10]) } else { "ffprobe".to_string() }
}

/// True when both ffmpeg and ffprobe can be started.
pub fn tools_work(ffmpeg: &str) -> bool {
    tool_works(ffmpeg) && tool_works(&ffprobe_for(ffmpeg))
}

/// Returns how many videos were scanned, how many people were found in them and how many could not be read.
pub fn scan(roots: &[String], data: &Path, models: &Path, threads: usize, limit: usize, ffmpeg: &str) -> Result<(usize, usize, usize)> {
    std::fs::create_dir_all(data)?;
    let ffprobe = ffprobe_for(ffmpeg);
    if !tool_works(ffmpeg) || !tool_works(&ffprobe) {
        bail!("ffmpeg and ffprobe are needed to read videos, and were not found (give the place with --ffmpeg <path to ffmpeg.exe>)");
    }
    let engine = Engine::load(models)?;
    println!("Listing videos...");
    scan::note_stage(data, "video", "listing", 0);
    let files = scan::collect_files_with(roots, &EXTS);
    let db = store::load(data)?;
    let mut todo: Vec<String> = files
        .iter()
        .filter(|p| match (db.seen.get(*p), std::fs::metadata(long_path(p))) {
            (Some(&(_, s)), Ok(md)) => md.len() != s,
            _ => true,
        })
        .cloned()
        .collect();
    let already = files.len() - todo.len();
    if limit > 0 && todo.len() > limit {
        todo.truncate(limit);
    }
    println!("{} videos found, {} already scanned, {} to do", files.len(), already, todo.len());
    drop(db);
    scan::note_stage(data, "video", if todo.is_empty() { "nothing new" } else { "starting" }, todo.len());
    if todo.is_empty() {
        return Ok((0, 0, 0));
    }
    let total = todo.len();
    let total_bytes: u64 = todo.iter().map(|p| std::fs::metadata(long_path(p)).map(|m| m.len()).unwrap_or(0)).sum();
    let (tx, rx) = mpsc::sync_channel::<Out>(16);
    let data_dir = data.to_path_buf();
    let writer = std::thread::spawn(move || -> Result<(usize, usize, usize)> {
        let mut sink = Sink::open(&data_dir)?;
        let start = Instant::now();
        let (mut n, mut faces, mut errors, mut bytes) = (0usize, 0usize, 0usize, 0u64);
        let mut last = Instant::now();
        for out in rx {
            faces += out.rec.f.len();
            bytes += out.rec.s;
            if out.rec.err.is_some() {
                errors += 1;
            }
            sink.put(out)?;
            n += 1;
            if last.elapsed().as_secs() >= 5 || n == total {
                last = Instant::now();
                // videos differ a lot in length, so the time left is judged by size, not by count
                let rate = bytes as f64 / start.elapsed().as_secs_f64().max(0.001);
                let eta = (total_bytes.saturating_sub(bytes) as f64 / rate.max(1.0)) as u64;
                println!(
                    "[{n}/{total}] people found {faces}  unreadable {errors}  {:.0} MB/s  about {:02}:{:02}:{:02} left",
                    rate / 1e6,
                    eta / 3600,
                    eta / 60 % 60,
                    eta % 60
                );
                let _ = std::fs::write(
                    data_dir.join("progress.json"),
                    format!("{{\"kind\":\"video\",\"done\":{n},\"total\":{total},\"faces\":{faces},\"errors\":{errors},\"eta_s\":{eta}}}"),
                );
            }
        }
        Ok((n, faces, errors))
    });
    // Each worker reads one video at a time; ffmpeg does the decoding in its own process.
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            let tx = tx.clone();
            let (next, todo, engine, ffprobe) = (&next, &todo, &engine, &ffprobe);
            s.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= todo.len() || scan::stop_asked(data) {
                    break;
                }
                if tx.send(process(engine, ffmpeg, ffprobe, &todo[i])).is_err() {
                    break;
                }
            });
        }
        drop(tx);
    });
    let (n, faces, errors) = writer.join().map_err(|_| anyhow::anyhow!("the writer stopped unexpectedly"))??;
    println!("Done: {n} videos scanned, {faces} people found in them, {errors} videos could not be read.");
    Ok((n, faces, errors))
}
