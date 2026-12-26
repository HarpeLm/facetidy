//! What is kept on disk:
//!   faces.jsonl  one line per scanned photo or video: path, size, date, faces with their face prints
//!   thumbs.bin   the small face pictures, one after another
//!   people.json  which face belongs to which person, and the names you gave
//! Scanning and grouping never write to the photo folders. Only "Delete photos" on the
//! People page removes photo files, and only the ones you picked and confirmed there.
//! Only the `arrange` command moves photo files (into one folder per named person).

use crate::engine::EMB_DIM;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone)]
pub struct FaceRec {
    /// x, y, width, height in photo pixels
    pub b: [f32; 4],
    pub sc: f32,
    pub e: Vec<f32>,
    /// offset and length of the face picture in thumbs.bin
    pub t: [u64; 2],
    /// in a video: in how many of the frames looked at this person was seen
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<u32>,
    /// in a video: the second at which the face picture was taken
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ts: Option<f32>,
}

/// Present on the line of a video.
#[derive(Serialize, Deserialize, Clone)]
pub struct VideoRec {
    /// length in seconds (0 when unknown)
    pub d: f32,
    /// how many frames were looked at
    pub fr: u32,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct PhotoRec {
    pub p: String,
    pub m: i64,
    pub s: u64,
    pub w: u32,
    pub h: u32,
    pub f: Vec<FaceRec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub v: Option<VideoRec>,
}

pub struct Photo {
    pub path: String,
    pub w: u32,
    pub h: u32,
}

pub struct Face {
    pub photo: u32,
    pub b: [f32; 4],
    pub score: f32,
    pub thumb: [u64; 2],
}

#[derive(Default)]
pub struct Db {
    pub photos: Vec<Photo>,
    pub faces: Vec<Face>,
    pub emb: Vec<f32>,
    /// path -> (modified, size) of every photo already scanned
    pub seen: HashMap<String, (i64, u64)>,
    pub errors: usize,
    /// Size of faces.jsonl when it was read. It changes whenever photos are added or removed,
    /// so it also tells an open page that its face numbers are out of date.
    pub file_len: u64,
}

impl Db {
    pub fn emb(&self, face: usize) -> &[f32] {
        &self.emb[face * EMB_DIM..(face + 1) * EMB_DIM]
    }
}

pub fn faces_path(data: &Path) -> PathBuf {
    data.join("faces.jsonl")
}
pub fn thumbs_path(data: &Path) -> PathBuf {
    data.join("thumbs.bin")
}
pub fn people_path(data: &Path) -> PathBuf {
    data.join("people.json")
}

fn new_faces(data: &Path) -> PathBuf {
    data.join("faces.jsonl.new")
}
fn new_people(data: &Path) -> PathBuf {
    data.join("people.json.new")
}

/// Finish, or undo, a removal of photos that was cut short (crash, power cut).
/// The two ".new" files are only ever complete files, written people first and put in place faces first.
fn settle(data: &Path) -> Result<()> {
    let (nf, np) = (new_faces(data), new_people(data));
    let _ = fs::remove_file(data.join("faces.jsonl.tmp"));
    let _ = fs::remove_file(data.join("people.json.new.tmp"));
    match (nf.exists(), np.exists()) {
        (true, true) => {
            fs::rename(&nf, faces_path(data))?;
            fs::rename(&np, people_path(data))?;
        }
        (true, false) => fs::remove_file(&nf)?,
        (false, true) => {
            // Either the new face list was never finished (drop the new names file),
            // or it is already in place (the new names file belongs to it).
            let n = load_file(&faces_path(data))?.faces.len();
            let fits = File::open(&np).ok().and_then(|f| serde_json::from_reader::<_, People>(BufReader::new(f)).ok()).map(|p| p.assign.len() == n).unwrap_or(false);
            if fits {
                fs::rename(&np, people_path(data))?;
            } else {
                fs::remove_file(&np)?;
            }
        }
        (false, false) => {}
    }
    Ok(())
}

pub fn load(data: &Path) -> Result<Db> {
    settle(data)?;
    load_file(&faces_path(data))
}

fn load_file(path: &Path) -> Result<Db> {
    let mut db = Db::default();
    if !path.exists() {
        return Ok(db);
    }
    db.file_len = fs::metadata(path)?.len();
    let rd = BufReader::with_capacity(1 << 20, File::open(path)?);
    for line in rd.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        // A line cut short by a crash is skipped; that photo is simply scanned again.
        let rec: PhotoRec = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(_) => continue,
        };
        db.seen.insert(rec.p.clone(), (rec.m, rec.s));
        if rec.err.is_some() {
            db.errors += 1;
        }
        let pid = db.photos.len() as u32;
        db.photos.push(Photo { path: rec.p, w: rec.w, h: rec.h });
        for f in rec.f {
            if f.e.len() != EMB_DIM {
                continue;
            }
            db.faces.push(Face { photo: pid, b: f.b, score: f.sc, thumb: f.t });
            db.emb.extend_from_slice(&f.e);
        }
    }
    Ok(db)
}

/// Take photos out of the index after their files were deleted from disk.
/// Face numbers shift, so the face list and the names file are rewritten together.
/// Returns the index as it is now.
pub fn remove_photos(data: &Path, gone: &HashSet<u32>, db: &Db, people: &mut People) -> Result<Db> {
    let mut next = People {
        next_id: people.next_id,
        persons: people.persons.clone(),
        assign: people.assign.iter().zip(&db.faces).filter(|(_, f)| !gone.contains(&f.photo)).map(|(a, _)| *a).collect(),
        threshold: people.threshold,
        rejected: people.rejected.clone(),
    };
    next.drop_empty();
    let alive: HashSet<u32> = next.persons.keys().copied().collect();
    next.rejected.retain(|[a, b]| alive.contains(a) && alive.contains(b));

    // 1. the new names file, complete, under a name that marks it as waiting
    let np_tmp = data.join("people.json.new.tmp");
    {
        let mut f = File::create(&np_tmp)?;
        serde_json::to_writer(&mut f, &next)?;
        f.sync_all()?;
    }
    fs::rename(&np_tmp, new_people(data))?;

    // 2. the new face list: every line of the old one except the removed photos
    let nf_tmp = data.join("faces.jsonl.tmp");
    let mut kept = 0usize;
    {
        let rd = BufReader::with_capacity(1 << 20, File::open(faces_path(data))?);
        let mut wr = BufWriter::with_capacity(1 << 20, File::create(&nf_tmp)?);
        let mut pid = 0u32;
        for line in rd.lines() {
            let line = line?;
            if line.trim().is_empty() || serde_json::from_str::<PhotoRec>(&line).is_err() {
                continue;
            }
            if !gone.contains(&pid) {
                wr.write_all(line.as_bytes())?;
                wr.write_all(b"\n")?;
                kept += 1;
            }
            pid += 1;
        }
        if pid as usize != db.photos.len() {
            drop(wr);
            let _ = fs::remove_file(&nf_tmp);
            let _ = fs::remove_file(new_people(data));
            anyhow::bail!("the list of scanned photos changed on disk; close and reopen Face Grouper");
        }
        wr.flush()?;
        wr.get_ref().sync_all()?;
    }
    fs::rename(&nf_tmp, new_faces(data))?;

    // 3. put both in place (a crash between the two is repaired by settle() at the next start)
    fs::rename(new_faces(data), faces_path(data))?;
    fs::rename(new_people(data), people_path(data))?;

    let fresh = load_file(&faces_path(data))?;
    if fresh.photos.len() != kept || fresh.faces.len() != next.assign.len() {
        anyhow::bail!("the index does not add up after the removal; close and reopen Face Grouper");
    }
    *people = next;
    Ok(fresh)
}

/// Photos were moved to other folders: write their new places into the index.
/// Faces keep their order, so the names file is not touched. Returns how many lines changed.
pub fn rename_paths(data: &Path, moved: &HashMap<String, String>) -> Result<usize> {
    let before = load(data)?;
    let tmp = data.join("faces.jsonl.moving");
    let mut changed = 0usize;
    {
        let rd = BufReader::with_capacity(1 << 20, File::open(faces_path(data))?);
        let mut wr = BufWriter::with_capacity(1 << 20, File::create(&tmp)?);
        for line in rd.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let Ok(mut rec) = serde_json::from_str::<PhotoRec>(&line) else { continue };
            match moved.get(&rec.p) {
                Some(new) => {
                    rec.p = new.clone();
                    serde_json::to_writer(&mut wr, &rec)?;
                    changed += 1;
                }
                None => wr.write_all(line.as_bytes())?,
            }
            wr.write_all(b"\n")?;
        }
        wr.flush()?;
        wr.get_ref().sync_all()?;
    }
    // Nothing but the places may differ: same photos, same faces, same face prints, same small pictures.
    let after = load_file(&tmp)?;
    let same = after.photos.len() == before.photos.len()
        && after.faces.len() == before.faces.len()
        && after.emb == before.emb
        && after.faces.iter().zip(&before.faces).all(|(a, b)| a.photo == b.photo && a.thumb == b.thumb && a.b == b.b);
    if !same {
        let _ = fs::remove_file(&tmp);
        anyhow::bail!("the rewritten list of photos does not match the old one; nothing was saved");
    }
    fs::rename(&tmp, faces_path(data))?;
    Ok(changed)
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Person {
    pub name: String,
    #[serde(default)]
    pub hidden: bool,
    /// Set when you changed this group by hand; regrouping then leaves it alone.
    #[serde(default)]
    pub locked: bool,
}

#[derive(Serialize, Deserialize, Default)]
pub struct People {
    pub next_id: u32,
    pub persons: BTreeMap<u32, Person>,
    /// person id of every face (0 = not in any group)
    pub assign: Vec<u32>,
    #[serde(default)]
    pub threshold: f32,
    /// Pairs of people you said are different, so they are not suggested again.
    #[serde(default)]
    pub rejected: Vec<[u32; 2]>,
}

impl People {
    pub fn load(data: &Path, n_faces: usize) -> Result<People> {
        let path = people_path(data);
        let mut p: People = if path.exists() {
            serde_json::from_reader(BufReader::new(File::open(&path)?)).context("people.json is damaged")?
        } else {
            People::default()
        };
        if p.next_id == 0 {
            p.next_id = 1;
        }
        p.assign.resize(n_faces, 0);
        Ok(p)
    }

    pub fn save(&self, data: &Path) -> Result<()> {
        let path = people_path(data);
        let tmp = data.join("people.json.tmp");
        {
            let mut f = File::create(&tmp)?;
            serde_json::to_writer(&mut f, self)?;
            f.flush()?;
        }
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    pub fn new_person(&mut self, name: &str) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.persons.insert(id, Person { name: name.to_string(), hidden: false, locked: false });
        id
    }

    pub fn find_by_name(&self, name: &str) -> Option<u32> {
        let want = name.trim().to_lowercase();
        if want.is_empty() {
            return None;
        }
        self.persons.iter().find(|(_, p)| p.name.trim().to_lowercase() == want).map(|(id, _)| *id)
    }

    /// Move every face of `from` into `into` and drop `from`.
    pub fn merge(&mut self, from: u32, into: u32) {
        if from == into || from == 0 || into == 0 {
            return;
        }
        for a in &mut self.assign {
            if *a == from {
                *a = into;
            }
        }
        self.persons.remove(&from);
        if let Some(p) = self.persons.get_mut(&into) {
            p.locked = true;
        }
    }

    /// Remove persons that no longer have any face.
    pub fn drop_empty(&mut self) {
        let mut used = std::collections::HashSet::new();
        for &a in &self.assign {
            used.insert(a);
        }
        self.persons.retain(|id, _| used.contains(id));
    }
}
