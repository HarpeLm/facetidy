//! Group faces into people without being told who anyone is.
//!
//! 1. Every face is linked to the faces most like it (likeness above a strict threshold).
//! 2. "Chinese whispers": each face repeatedly takes the group most of its links belong to,
//!    until nothing changes. This gives many small, clean groups.
//! 3. Two groups are joined only when ALL their faces, on average, look alike (average linkage).
//!    Joining is repeated, best pair first, and re-measured after every join, so one look-alike
//!    face cannot chain two different people together.
//! 4. Groups that match a person you already named go to that person.
//! 5. Faces still alone join a group only if they resemble its faces on average.
//! People you named, hid or edited by hand are never reshuffled.

use crate::engine::{dot, EMB_DIM};
use crate::store::{Db, People};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

const K: usize = 48;

pub struct GroupStats {
    pub faces: usize,
    pub free: usize,
    pub groups: usize,
    pub grouped: usize,
    pub ungrouped: usize,
    pub joined_named: usize,
    pub largest: usize,
}

/// Sum of the face prints of a set of faces. The average likeness between two sets of faces is
/// dot(sum_a, sum_b) / (n_a * n_b), so sums are all that is needed to compare groups exactly.
fn sum_of(db: &Db, members: &[u32]) -> Vec<f32> {
    let mut c = vec![0f32; EMB_DIM];
    for &m in members {
        for (a, b) in c.iter_mut().zip(db.emb(m as usize)) {
            *a += *b;
        }
    }
    c
}

/// Average-linkage joining of groups. Returns, for every input group, the index of the group it ends in.
fn join_groups(sums: &mut Vec<Vec<f32>>, counts: &mut Vec<f32>, link: f32) -> Vec<usize> {
    let n = sums.len();
    let mut owner: Vec<usize> = (0..n).collect();
    if n < 2 {
        return owner;
    }
    let mut alive = vec![true; n];
    let mut m = vec![-1f32; n * n];
    let rows: Vec<Vec<f32>> = (0..n)
        .into_par_iter()
        .map(|i| (0..n).map(|j| if i == j { -1.0 } else { dot(&sums[i], &sums[j]) / (counts[i] * counts[j]) }).collect())
        .collect();
    for (i, row) in rows.into_iter().enumerate() {
        m[i * n..(i + 1) * n].copy_from_slice(&row);
    }
    let best_of = |m: &[f32], alive: &[bool], i: usize| -> (f32, usize) {
        let mut b = (-1f32, usize::MAX);
        for j in 0..n {
            if alive[j] && j != i && m[i * n + j] > b.0 {
                b = (m[i * n + j], j);
            }
        }
        b
    };
    let mut best: Vec<(f32, usize)> = (0..n).map(|i| best_of(&m, &alive, i)).collect();
    loop {
        let mut top = (-1f32, usize::MAX);
        for i in 0..n {
            if alive[i] && best[i].0 > top.0 {
                top = (best[i].0, i);
            }
        }
        if top.1 == usize::MAX || top.0 < link {
            break;
        }
        let i = top.1;
        let j = best[i].1;
        // j joins i
        let sj = std::mem::take(&mut sums[j]);
        for (a, b) in sums[i].iter_mut().zip(&sj) {
            *a += *b;
        }
        counts[i] += counts[j];
        alive[j] = false;
        for o in owner.iter_mut() {
            if *o == j {
                *o = i;
            }
        }
        for k in 0..n {
            if alive[k] && k != i {
                let v = dot(&sums[i], &sums[k]) / (counts[i] * counts[k]);
                m[i * n + k] = v;
                m[k * n + i] = v;
            }
        }
        for k in 0..n {
            if !alive[k] {
                continue;
            }
            if k == i || best[k].1 == i || best[k].1 == j {
                best[k] = best_of(&m, &alive, k);
            } else if m[k * n + i] > best[k].0 {
                best[k] = (m[k * n + i], i);
            }
        }
    }
    owner
}

pub fn regroup(db: &Db, people: &mut People, thr: f32, link: f32) -> GroupStats {
    let n = db.faces.len();
    people.assign.resize(n, 0);
    people.threshold = thr;
    let attach = link + 0.05;

    // People that stay exactly as they are.
    let fixed: HashSet<u32> = people
        .persons
        .iter()
        .filter(|(_, p)| !p.name.trim().is_empty() || p.hidden || p.locked)
        .map(|(id, _)| *id)
        .collect();
    let free: Vec<u32> = (0..n as u32).filter(|&i| !fixed.contains(&people.assign[i as usize])).collect();
    people.persons.retain(|id, _| fixed.contains(id));
    for &i in &free {
        people.assign[i as usize] = 0;
    }
    let m = free.len();

    // 1. links to the most similar faces
    let nbrs: Vec<Vec<(u32, f32)>> = free
        .par_iter()
        .map(|&i| {
            let ei = db.emb(i as usize);
            let mut v: Vec<(u32, f32)> = Vec::new();
            for (jj, &j) in free.iter().enumerate() {
                if j == i {
                    continue;
                }
                let s = dot(ei, db.emb(j as usize));
                if s >= thr {
                    v.push((jj as u32, s));
                }
            }
            v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            v.truncate(K);
            v
        })
        .collect();
    let mut adj: Vec<Vec<(u32, f32)>> = vec![Vec::new(); m];
    for (u, list) in nbrs.iter().enumerate() {
        for &(v, s) in list {
            adj[u].push((v, s));
            adj[v as usize].push((u as u32, s));
        }
    }

    // 2. Chinese whispers
    let mut label: Vec<u32> = (0..m as u32).collect();
    let mut order: Vec<u32> = (0..m as u32).collect();
    let mut rng: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    for _ in 0..40 {
        for i in (1..m).rev() {
            let j = (next() % (i as u64 + 1)) as usize;
            order.swap(i, j);
        }
        let mut changed = 0usize;
        let mut tally: HashMap<u32, f32> = HashMap::new();
        for &u in &order {
            let links = &adj[u as usize];
            if links.is_empty() {
                continue;
            }
            tally.clear();
            for &(v, s) in links {
                *tally.entry(label[v as usize]).or_insert(0.0) += s;
            }
            let mut best = label[u as usize];
            let mut best_w = -1.0f32;
            for (&l, &w) in &tally {
                if w > best_w || (w == best_w && l < best) {
                    best = l;
                    best_w = w;
                }
            }
            if best != label[u as usize] {
                label[u as usize] = best;
                changed += 1;
            }
        }
        if changed == 0 {
            break;
        }
    }
    let mut by_label: HashMap<u32, Vec<u32>> = HashMap::new();
    for (u, &l) in label.iter().enumerate() {
        by_label.entry(l).or_default().push(free[u]);
    }
    let mut groups: Vec<Vec<u32>> = Vec::new();
    let mut singles: Vec<u32> = Vec::new();
    for g in by_label.into_values() {
        if g.len() >= 2 {
            groups.push(g);
        } else {
            singles.extend(g);
        }
    }
    groups.sort_by(|a, b| b.len().cmp(&a.len()).then(a[0].cmp(&b[0])));

    // 3. join groups by average likeness between all their faces
    let mut sums: Vec<Vec<f32>> = groups.par_iter().map(|g| sum_of(db, g)).collect();
    let mut counts: Vec<f32> = groups.iter().map(|g| g.len() as f32).collect();
    let owner = join_groups(&mut sums, &mut counts, link);
    let mut merged: HashMap<usize, Vec<u32>> = HashMap::new();
    for (gi, g) in groups.iter().enumerate() {
        merged.entry(owner[gi]).or_default().extend_from_slice(g);
    }
    let mut groups: Vec<Vec<u32>> = merged.into_values().collect();
    groups.sort_by(|a, b| b.len().cmp(&a.len()).then(a[0].cmp(&b[0])));

    // 4. groups that match somebody you already named go to that person
    let mut fixed_members: HashMap<u32, Vec<u32>> = HashMap::new();
    for (i, &a) in people.assign.iter().enumerate() {
        if a != 0 {
            fixed_members.entry(a).or_default().push(i as u32);
        }
    }
    let named: Vec<(u32, Vec<f32>, f32)> = people
        .persons
        .iter()
        .filter(|(id, p)| !p.name.trim().is_empty() && !p.hidden && fixed_members.contains_key(*id))
        .map(|(id, _)| (*id, sum_of(db, &fixed_members[id]), fixed_members[id].len() as f32))
        .collect();
    let mut stats = GroupStats { faces: n, free: m, groups: 0, grouped: 0, ungrouped: 0, joined_named: 0, largest: 0 };
    // (person id, sum, count) of every place a lone face may still join
    let mut homes: Vec<(u32, Vec<f32>, f32)> = named.clone();
    for g in groups {
        let s = sum_of(db, &g);
        let cnt = g.len() as f32;
        let mut target = 0u32;
        let mut best = link;
        for (id, ns, nc) in &named {
            let v = dot(&s, ns) / (cnt * nc);
            if v >= best {
                best = v;
                target = *id;
            }
        }
        if target == 0 {
            target = people.new_person("");
            stats.groups += 1;
            homes.push((target, s, cnt));
        } else {
            stats.joined_named += g.len();
        }
        stats.grouped += g.len();
        stats.largest = stats.largest.max(g.len());
        for f in g {
            people.assign[f as usize] = target;
        }
    }

    // 5. faces still alone join a group they resemble on average
    let placed: Vec<(u32, u32)> = singles
        .par_iter()
        .filter_map(|&f| {
            let e = db.emb(f as usize);
            let mut best = (attach, 0u32);
            for (id, s, c) in &homes {
                let v = dot(e, s) / c;
                if v >= best.0 {
                    best = (v, *id);
                }
            }
            (best.1 != 0).then_some((f, best.1))
        })
        .collect();
    for (f, id) in placed {
        people.assign[f as usize] = id;
        stats.grouped += 1;
    }
    stats.ungrouped = people.assign.iter().filter(|&&a| a == 0).count();
    stats
}

/// How alike the closest other face is, for every face: shows whether the threshold fits this library.
pub fn nearest_histogram(db: &Db) -> Vec<(f32, usize)> {
    let n = db.faces.len();
    let best: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| {
            let ei = db.emb(i);
            let mut b = -1.0f32;
            for j in 0..n {
                if j != i {
                    let s = dot(ei, db.emb(j));
                    if s > b {
                        b = s;
                    }
                }
            }
            b
        })
        .collect();
    let mut bins = vec![0usize; 10];
    for b in best {
        let k = ((b.max(0.0) * 10.0) as usize).min(9);
        bins[k] += 1;
    }
    bins.into_iter().enumerate().map(|(i, c)| (i as f32 / 10.0, c)).collect()
}
