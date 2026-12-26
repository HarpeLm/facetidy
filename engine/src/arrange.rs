//! Sort photo files into one folder per person you named.
//!
//!   <root>\<Name>\      photos that show exactly one person you named
//!   <root>\_Together\   photos that show two or more of them
//!
//! Photos are moved, never copied and never overwritten, and only within the drive of <root>.
//! Photos without a named face stay where they are. Every move is written to a list in the
//! data folder, so `unarrange <list>` can put every photo back where it was.

use crate::delete::{in_src, now};
use crate::scan::long_path;
use crate::store::{self, People};
use anyhow::{bail, Context, Result};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

const TOGETHER: &str = "_Together";

/// A person's name as a folder name Windows accepts.
fn folder_name(name: &str) -> String {
    let mut s: String = name.trim().chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    while s.ends_with('.') || s.ends_with(' ') {
        s.pop();
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit());
    if s.is_empty() || reserved || s.eq_ignore_ascii_case(TOGETHER) {
        s.insert(0, '_');
    }
    s
}

/// The file name to use in a folder where the names in `taken` are in use.
fn free_name(file: &str, taken: &HashSet<String>) -> String {
    if !taken.contains(&file.to_lowercase()) {
        return file.to_string();
    }
    let (stem, ext) = match file.rfind('.') {
        Some(i) if i > 0 => (&file[..i], &file[i..]),
        _ => (file, ""),
    };
    let mut n = 2;
    loop {
        let c = format!("{stem} ({n}){ext}");
        if !taken.contains(&c.to_lowercase()) {
            return c;
        }
        n += 1;
    }
}

fn names_in(dir: &str) -> HashSet<String> {
    fs::read_dir(long_path(dir)).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).collect()).unwrap_or_default()
}

/// Moving files while the People page is open would leave it showing the old places.
fn must_be_closed(port: u16) -> Result<()> {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    if std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(400)).is_ok() {
        bail!("FaceTidy is open (port {port}). Close it first, then run this again.");
    }
    Ok(())
}

fn clean_root(root: &str) -> Result<String> {
    let root = root.replace('/', "\\").trim_end_matches('\\').to_string();
    let b = root.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        bail!("give the folder with its drive, for example G:\\People");
    }
    Ok(root)
}

pub fn arrange(data: &Path, root: &str, dry: bool, port: u16) -> Result<()> {
    let root = clean_root(root)?;
    let drive = &root[..3];
    let db = store::load(data)?;
    let people = People::load(data, db.faces.len())?;

    // the folder of every named person
    let folder: HashMap<u32, String> = people.persons.iter().filter(|(_, p)| !p.name.trim().is_empty()).map(|(id, p)| (*id, folder_name(&p.name))).collect();
    // the folders each photo belongs to (two people with the same name share one)
    let mut who: Vec<Vec<&str>> = vec![Vec::new(); db.photos.len()];
    for (f, a) in db.faces.iter().zip(&people.assign) {
        if let Some(name) = folder.get(a) {
            let list = &mut who[f.photo as usize];
            if !list.iter().any(|n| n.to_lowercase() == name.to_lowercase()) {
                list.push(name);
            }
        }
    }

    let mut todo: Vec<(String, String)> = Vec::new();
    let mut taken: HashMap<String, HashSet<String>> = HashMap::new();
    let mut per_folder: BTreeMap<String, usize> = BTreeMap::new();
    let mut seen_old: HashSet<&str> = HashSet::new();
    let (mut in_place, mut elsewhere, mut missing) = (0usize, 0usize, 0usize);
    for (photo, names) in db.photos.iter().zip(&who) {
        if names.is_empty() || !seen_old.insert(&photo.path) {
            continue;
        }
        if !in_src(&photo.path, drive) {
            elsewhere += 1;
            continue;
        }
        let name = if names.len() == 1 { names[0] } else { TOGETHER };
        let dir = format!("{root}\\{name}");
        let Some((cur_dir, file)) = photo.path.rsplit_once('\\') else { continue };
        if cur_dir.to_lowercase() == dir.to_lowercase() {
            in_place += 1;
            continue;
        }
        if !fs::metadata(long_path(&photo.path)).map(|m| m.is_file()).unwrap_or(false) {
            missing += 1;
            continue;
        }
        let names_here = taken.entry(dir.to_lowercase()).or_insert_with(|| names_in(&dir));
        let new_name = free_name(file, names_here);
        names_here.insert(new_name.to_lowercase());
        todo.push((photo.path.clone(), format!("{dir}\\{new_name}")));
        *per_folder.entry(name.to_string()).or_insert(0) += 1;
    }

    let mut rows: Vec<(&String, &usize)> = per_folder.iter().collect();
    rows.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    for (name, n) in &rows {
        println!("{n:>7}  {root}\\{name}");
    }
    println!("{} photos to move into {} folders under {root}", todo.len(), rows.len());
    println!("already in the right folder: {in_place}   file not found (left alone): {missing}   on another drive (left alone): {elsewhere}");
    if dry {
        println!("This was only a count. Nothing was moved.");
        return Ok(());
    }
    if todo.is_empty() {
        return Ok(());
    }
    must_be_closed(port)?;

    let stamp: String = now().chars().map(|c| if c.is_ascii_digit() { c } else { '-' }).collect();
    let list_path = data.join(format!("moved-{stamp}.tsv"));
    let mut list = OpenOptions::new().create_new(true).write(true).open(&list_path).context("cannot start the list of moves")?;
    let mut moved: HashMap<String, String> = HashMap::new();
    let mut failed: Vec<(String, String)> = Vec::new();
    for (i, (old, new)) in todo.iter().enumerate() {
        let (dir, _) = new.rsplit_once('\\').unwrap();
        let (src, dst) = (long_path(old), long_path(new));
        let done = fs::create_dir_all(long_path(dir))
            .map_err(|e| e.to_string())
            .and_then(|_| if dst.exists() { Err("a file with that name is already there".to_string()) } else { Ok(()) })
            .and_then(|_| fs::rename(&src, &dst).map_err(|e| e.to_string()));
        match done {
            Ok(()) => {
                writeln!(list, "{old}\t{new}")?;
                moved.insert(old.clone(), new.clone());
            }
            Err(why) => failed.push((old.clone(), why)),
        }
        if i % 200 == 199 {
            let _ = list.sync_data();
        }
    }
    list.sync_all()?;
    drop(list);

    println!("moved: {}   could not be moved (left where they were): {}", moved.len(), failed.len());
    for (p, why) in failed.iter().take(20) {
        println!("  {p}: {why}");
    }
    println!("list of moves: {}", list_path.display());
    let changed = store::rename_paths(data, &moved).with_context(|| format!("the photos were moved, but their new places could not be saved; run: facetidy-engine relink \"{}\"", list_path.display()))?;
    println!("new places saved for {changed} photos");
    println!("to put every photo back: facetidy-engine unarrange \"{}\"", list_path.display());
    Ok(())
}

fn read_list(list: &Path) -> Result<Vec<(String, String)>> {
    let text = fs::read_to_string(list).with_context(|| format!("cannot read {}", list.display()))?;
    Ok(text.lines().filter_map(|l| l.split_once('\t')).map(|(a, b)| (a.to_string(), b.to_string())).collect())
}

/// Save the new places from a list of moves, for when `arrange` was cut short after moving.
pub fn relink(data: &Path, list: &Path, port: u16) -> Result<()> {
    must_be_closed(port)?;
    let moved: HashMap<String, String> = read_list(list)?.into_iter().filter(|(old, new)| long_path(new).exists() && !long_path(old).exists()).collect();
    let changed = store::rename_paths(data, &moved)?;
    println!("new places saved for {changed} photos");
    Ok(())
}

/// Put every photo of a list of moves back where it was.
pub fn unarrange(data: &Path, list: &Path, port: u16) -> Result<()> {
    must_be_closed(port)?;
    let pairs = read_list(list)?;
    let mut back: HashMap<String, String> = HashMap::new();
    let mut dirs: HashSet<String> = HashSet::new();
    let (mut not_there, mut blocked) = (0usize, 0usize);
    for (old, new) in pairs.iter().rev() {
        let (src, dst) = (long_path(new), long_path(old));
        if !src.exists() {
            not_there += 1;
            continue;
        }
        if dst.exists() {
            blocked += 1;
            continue;
        }
        if let Some((dir, _)) = old.rsplit_once('\\') {
            let _ = fs::create_dir_all(long_path(dir));
        }
        match fs::rename(&src, &dst) {
            Ok(()) => {
                back.insert(new.clone(), old.clone());
                if let Some((dir, _)) = new.rsplit_once('\\') {
                    dirs.insert(dir.to_string());
                }
            }
            Err(_) => blocked += 1,
        }
    }
    println!("put back: {}   no longer in the sorted folder: {not_there}   could not be put back: {blocked}", back.len());
    let changed = store::rename_paths(data, &back)?;
    println!("old places saved for {changed} photos");
    // Folders that are empty now are taken away again; remove_dir never removes a folder with something in it.
    let mut parents: HashSet<PathBuf> = HashSet::new();
    for d in &dirs {
        let p = long_path(d);
        if fs::remove_dir(&p).is_ok() {
            if let Some(up) = p.parent() {
                parents.insert(up.to_path_buf());
            }
        }
    }
    for p in parents {
        let _ = fs::remove_dir(p);
    }
    Ok(())
}
