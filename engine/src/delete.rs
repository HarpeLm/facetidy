//! Deleting photo files that you picked on the People page.
//! This is the only part of the program that changes anything in the photo folders.
//! It only ever touches files that are in the index, chosen by group or by face.

use crate::scan::long_path;
use crate::store::{Db, People};
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::c_void;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    /// Move to the Windows Recycle Bin (can be restored from there).
    Bin,
    /// Delete for good.
    Forever,
}

pub struct Plan {
    /// how many faces were picked
    pub faces: usize,
    /// every photo that holds a picked face, lowest number first
    pub photos: Vec<u32>,
    /// those of them that also hold a face that was not picked (probably another person)
    pub shared: HashSet<u32>,
}

impl Plan {
    pub fn targets(&self, include_shared: bool) -> Vec<u32> {
        self.photos.iter().copied().filter(|p| include_shared || !self.shared.contains(p)).collect()
    }
}

/// Is this photo inside the place the page is filtered to ("" = everywhere)?
/// A place is the start of a path and ends with a backslash, like `G:\` or `G:\Phone Backups\`.
pub fn in_src(path: &str, src: &str) -> bool {
    src.is_empty() || path.get(..src.len()).map(|head| head.eq_ignore_ascii_case(src)).unwrap_or(false)
}

/// Work out which photo files a choice of groups, or of single faces, stands for.
/// With `src` set, a group only stands for its photos inside that place.
pub fn plan(db: &Db, people: &People, persons: &[u32], faces: &[u32], src: &str) -> Result<Plan> {
    let mut picked: HashSet<u32> = HashSet::new();
    if !persons.is_empty() {
        let want: HashSet<u32> = persons.iter().copied().collect();
        if want.contains(&0) {
            return Err(anyhow!("the faces in no group cannot be deleted all at once; pick faces instead"));
        }
        for id in &want {
            if !people.persons.contains_key(id) {
                return Err(anyhow!("no such group"));
            }
        }
        for (i, a) in people.assign.iter().enumerate() {
            if want.contains(a) && in_src(&db.photos[db.faces[i].photo as usize].path, src) {
                picked.insert(i as u32);
            }
        }
    } else {
        for &f in faces {
            if f as usize >= db.faces.len() {
                return Err(anyhow!("no such face"));
            }
            picked.insert(f);
        }
    }
    if picked.is_empty() {
        return Err(anyhow!(if src.is_empty() { "nothing is picked" } else { "no photos of this choice are in the place you filtered to" }));
    }
    let photos: BTreeSet<u32> = picked.iter().map(|&f| db.faces[f as usize].photo).collect();
    let mut shared = HashSet::new();
    for (i, f) in db.faces.iter().enumerate() {
        if photos.contains(&f.photo) && !picked.contains(&(i as u32)) {
            shared.insert(f.photo);
        }
    }
    Ok(Plan { faces: picked.len(), photos: photos.into_iter().collect(), shared })
}

/// The top folder a photo sits in, for the summary shown before deleting.
pub fn top_folder(path: &str) -> String {
    let parts: Vec<&str> = path.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
    let n = if parts.len() > 3 && parts[1].eq_ignore_ascii_case("users") { 4 } else { 2 };
    let n = n.min(parts.len().saturating_sub(1)).max(1);
    parts[..n].join("\\")
}

enum Seen {
    Here(u64),
    Gone,
    Unreachable,
}

fn look(path: &str) -> Seen {
    let lp = long_path(path);
    match fs::metadata(&lp) {
        Ok(md) => Seen::Here(md.len()),
        Err(_) => {
            // A missing file in a folder that is there is really gone.
            // A folder that cannot be reached usually means the drive is unplugged.
            if lp.parent().map(|d| d.is_dir()).unwrap_or(false) {
                Seen::Gone
            } else {
                Seen::Unreachable
            }
        }
    }
}

/// What would be deleted, without deleting anything.
pub fn preview(db: &Db, plan: &Plan) -> Value {
    let (mut bytes, mut bytes_solo) = (0u64, 0u64);
    let (mut gone, mut unreachable) = (0usize, 0usize);
    let mut folders: HashMap<String, usize> = HashMap::new();
    for &p in &plan.photos {
        let path = &db.photos[p as usize].path;
        *folders.entry(top_folder(path)).or_default() += 1;
        match look(path) {
            Seen::Here(n) => {
                bytes += n;
                if !plan.shared.contains(&p) {
                    bytes_solo += n;
                }
            }
            Seen::Gone => gone += 1,
            Seen::Unreachable => unreachable += 1,
        }
    }
    let mut folders: Vec<(String, usize)> = folders.into_iter().collect();
    folders.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let more = folders.len().saturating_sub(6);
    folders.truncate(6);
    json!({
        "faces": plan.faces,
        "photos": plan.photos.len(),
        "shared": plan.shared.len(),
        "bytes": bytes,
        "bytes_solo": bytes_solo,
        "gone": gone,
        "unreachable": unreachable,
        "folders": folders.iter().map(|(f, n)| json!({ "name": f, "count": n })).collect::<Vec<_>>(),
        "more_folders": more,
    })
}

pub struct Outcome {
    /// photos whose file is no longer on disk: these leave the index
    pub gone: HashSet<u32>,
    /// how many of those had already been deleted by something else
    pub already_gone: usize,
    /// path and reason of every file that is still there
    pub failed: Vec<(String, String)>,
}

fn delete_forever(path: &str) -> std::result::Result<(), String> {
    let lp = long_path(path);
    match fs::remove_file(&lp) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {
            // A read-only file: take the mark off and try once more.
            if let Ok(md) = fs::metadata(&lp) {
                let mut perm = md.permissions();
                if perm.readonly() {
                    #[allow(clippy::permissions_set_readonly_false)]
                    perm.set_readonly(false);
                    let _ = fs::set_permissions(&lp, perm);
                    return fs::remove_file(&lp).map_err(|e| e.to_string());
                }
            }
            Err(format!("{e} (is the photo open in another program?)"))
        }
        Err(e) => Err(e.to_string()),
    }
}

#[repr(C)]
struct ShFileOp {
    hwnd: *mut c_void,
    func: u32,
    from: *const u16,
    to: *const u16,
    flags: u16,
    aborted: i32,
    name_mappings: *mut c_void,
    progress_title: *const u16,
}

#[link(name = "shell32")]
extern "system" {
    fn SHFileOperationW(op: *mut ShFileOp) -> i32;
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, kind: u32) -> i32;
    fn CoUninitialize();
}

/// Ask Windows to move files to the Recycle Bin, without any window popping up.
/// Whether each file really left is checked afterwards by the caller.
fn recycle(paths: &[&str]) {
    const FO_DELETE: u32 = 3;
    const FOF_SILENT: u16 = 0x0004;
    const FOF_NOCONFIRMATION: u16 = 0x0010;
    const FOF_ALLOWUNDO: u16 = 0x0040;
    const FOF_NOERRORUI: u16 = 0x0400;
    const FOF_WANTNUKEWARNING: u16 = 0x4000;
    for chunk in paths.chunks(100) {
        // the list Windows wants: each path ends with a zero, the whole list with one more
        let mut list: Vec<u16> = Vec::new();
        for p in chunk {
            list.extend(p.replace('/', "\\").encode_utf16());
            list.push(0);
        }
        list.push(0);
        let mut op = ShFileOp {
            hwnd: std::ptr::null_mut(),
            func: FO_DELETE,
            from: list.as_ptr(),
            to: std::ptr::null(),
            flags: FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING,
            aborted: 0,
            name_mappings: std::ptr::null_mut(),
            progress_title: std::ptr::null(),
        };
        unsafe {
            SHFileOperationW(&mut op);
        }
    }
}

#[repr(C)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    ms: u16,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(t: *mut SystemTime);
}

pub fn now() -> String {
    let mut t: SystemTime = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second)
}

/// Delete the files of these photos. Nothing else is touched.
pub fn run(db: &Db, targets: &[u32], mode: Mode, data: &Path) -> Outcome {
    let mut out = Outcome { gone: HashSet::new(), already_gone: 0, failed: Vec::new() };
    let mut todo: Vec<u32> = Vec::new();
    for &p in targets {
        let path = &db.photos[p as usize].path;
        match look(path) {
            Seen::Here(_) => todo.push(p),
            Seen::Gone => {
                out.gone.insert(p);
                out.already_gone += 1;
            }
            Seen::Unreachable => out.failed.push((path.clone(), "the folder is not reachable (is the drive plugged in?)".into())),
        }
    }
    let mut removed: Vec<u32> = Vec::new();
    match mode {
        Mode::Forever => {
            for &p in &todo {
                let path = &db.photos[p as usize].path;
                match delete_forever(path) {
                    Ok(()) => removed.push(p),
                    Err(why) => out.failed.push((path.clone(), why)),
                }
            }
        }
        Mode::Bin => {
            // Windows does not put a file with a very long path in the Recycle Bin: it deletes it
            // straight away instead. Such files are left alone here and reported.
            let (short, long): (Vec<u32>, Vec<u32>) = todo.iter().partition(|&&p| db.photos[p as usize].path.encode_utf16().count() < 248);
            for &p in &long {
                out.failed.push((db.photos[p as usize].path.clone(), "the path is too long for the Recycle Bin; use Delete forever for this one".into()));
            }
            let todo = short;
            let paths: Vec<&str> = todo.iter().map(|&p| db.photos[p as usize].path.as_str()).collect();
            let com = unsafe { CoInitializeEx(std::ptr::null_mut(), 2) };
            recycle(&paths);
            if com >= 0 {
                unsafe { CoUninitialize() };
            }
            for &p in &todo {
                let path = &db.photos[p as usize].path;
                match look(path) {
                    Seen::Here(_) => out.failed.push((path.clone(), "Windows could not move it to the Recycle Bin (is the photo open in another program?)".into())),
                    _ => removed.push(p),
                }
            }
        }
    }
    // A plain list of what was deleted and when, kept next to the index.
    if !removed.is_empty() {
        if let Ok(mut log) = fs::OpenOptions::new().create(true).append(true).open(data.join("deleted.log")) {
            let (when, how) = (now(), if mode == Mode::Bin { "recycle bin" } else { "deleted forever" });
            for &p in &removed {
                let _ = writeln!(log, "{when}\t{how}\t{}", db.photos[p as usize].path);
            }
        }
    }
    out.gone.extend(removed);
    out
}
