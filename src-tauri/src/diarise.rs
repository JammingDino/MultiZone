//! Who spoke when, on this computer, with no model (notebook phase 1, docs/NOTEBOOK.md).
//!
//! Each transcript segment gets a voice print: the mean and spread of its MFCCs (the
//! shape of the voice's spectrum) and its median pitch. Prints are standardised and
//! grouped by average-linkage clustering; the number of speakers is the grouping with
//! the best silhouette, or one speaker when no grouping is clearly better.
//!
//! What it is good for: two to four people with clearly different voices (a man and a
//! woman, different accents), each speaking in turns of a few seconds. What it is not:
//! overlapping speech, two voices alike in pitch and spectrum, or a change of speaker inside one segment
//! (the segment goes to whoever spoke most of it). `speakers_for` is the one entry
//! point, so a provider that labels speakers, or an embedding model, can replace it.

const RATE: usize = 16_000;
const FRAME: usize = 400; // 25 ms
const HOP: usize = 160; // 10 ms
const NFFT: usize = 512;
const MELS: usize = 26;
const CEPS: usize = 13;
/// The most speakers told apart; more groups than this are merged.
pub const MAX_SPEAKERS: usize = 6;
/// Below this silhouette, the voices are taken to be one speaker.
const MIN_SILHOUETTE: f64 = 0.2;
/// Nor are groups closer than this (in floored standard units, see `FLOORS`): every group has to be a distinct voice.
const MIN_GAP: f64 = 3.0;
/// The smallest spread each kind of value is scaled by (MFCC means, their spread, log pitch), so one voice whose
/// segments barely differ is not stretched into "different" voices by standardising.
const FLOORS: [f64; 3] = [1.0, 0.5, 0.08];

/// In-place radix-2 FFT over (re, im); `re.len()` is a power of two.
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 { j ^= bit; bit >>= 1; }
        j |= bit;
        if i < j { re.swap(i, j); im.swap(i, j); }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (wr, wi) = ((ang * k as f64).cos(), (ang * k as f64).sin());
                let (a, b) = (start + k, start + k + len / 2);
                let (xr, xi) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                re[b] = re[a] - xr; im[b] = im[a] - xi;
                re[a] += xr; im[a] += xi;
            }
        }
        len <<= 1;
    }
}

fn mel(f: f64) -> f64 { 2595.0 * (1.0 + f / 700.0).log10() }
fn hz(m: f64) -> f64 { 700.0 * (10f64.powf(m / 2595.0) - 1.0) }

/// Triangular mel filters over the FFT bins, 60 Hz to 7.6 kHz.
fn filterbank() -> Vec<Vec<f64>> {
    let (lo, hi) = (mel(60.0), mel(7600.0));
    let pts: Vec<usize> = (0..MELS + 2).map(|i| ((NFFT + 1) as f64 * hz(lo + (hi - lo) * i as f64 / (MELS + 1) as f64) / RATE as f64) as usize).collect();
    (0..MELS)
        .map(|m| {
            let (a, b, c) = (pts[m], pts[m + 1], pts[m + 2].max(pts[m + 1] + 1));
            (0..=NFFT / 2).map(|k| if k < a || k > c { 0.0 } else if k <= b { (k - a) as f64 / (b - a).max(1) as f64 } else { (c - k) as f64 / (c - b) as f64 }).collect()
        })
        .collect()
}

/// Pitch of one frame by autocorrelation, 70-400 Hz; None when unvoiced.
fn pitch(x: &[f64]) -> Option<f64> {
    let e: f64 = x.iter().map(|v| v * v).sum();
    if e <= 0.0 { return None; }
    let (lo, hi) = (RATE / 400, RATE / 70);
    let (mut best, mut lag) = (0.0, 0);
    for l in lo..hi.min(x.len() - 1) {
        let r: f64 = x[..x.len() - l].iter().zip(&x[l..]).map(|(a, b)| a * b).sum();
        if r > best { best = r; lag = l; }
    }
    (best / e > 0.35 && lag > 0).then(|| RATE as f64 / lag as f64)
}

/// A segment's voice print, or None when it holds too little voiced sound to judge.
pub fn voice_print(samples: &[f32]) -> Option<Vec<f64>> {
    if samples.len() < FRAME * 10 { return None; }
    let bank = filterbank();
    let window: Vec<f64> = (0..FRAME).map(|i| 0.54 - 0.46 * (2.0 * std::f64::consts::PI * i as f64 / (FRAME - 1) as f64).cos()).collect();
    let energy = |f: &[f32]| f.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / f.len() as f64;
    let frames: Vec<&[f32]> = (0..=(samples.len() - FRAME) / HOP).map(|i| &samples[i * HOP..i * HOP + FRAME]).collect();
    // Voiced frames only: the loudest ones, relative to this segment, so silence and breaths don't count.
    let mut es: Vec<f64> = frames.iter().map(|f| energy(f)).collect();
    es.sort_by(|a, b| a.total_cmp(b));
    let floor = (es[es.len() * 9 / 10] * 0.05).max(1e-7);
    let (mut ceps, mut pitches) = (vec![], vec![]);
    for (n, f) in frames.iter().enumerate().filter(|(_, f)| energy(f) > floor) {
        let x: Vec<f64> = f.iter().enumerate().map(|(i, v)| (*v as f64 - if i > 0 { 0.97 * f[i - 1] as f64 } else { 0.0 }) * window[i]).collect();
        if n % 3 == 0 { pitches.extend(pitch(&x)); }
        let (mut re, mut im) = (x.clone(), vec![0.0; NFFT]);
        re.resize(NFFT, 0.0);
        fft(&mut re, &mut im);
        let power: Vec<f64> = (0..=NFFT / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect();
        let logmel: Vec<f64> = bank.iter().map(|w| (w.iter().zip(&power).map(|(a, b)| a * b).sum::<f64>() + 1e-10).ln()).collect();
        // DCT-II, dropping c0 (loudness says how close the microphone was, not who spoke).
        ceps.push((1..CEPS).map(|c| logmel.iter().enumerate().map(|(m, v)| v * (std::f64::consts::PI * c as f64 * (m as f64 + 0.5) / MELS as f64).cos()).sum::<f64>()).collect::<Vec<f64>>());
    }
    if ceps.len() < 10 { return None; }
    let d = CEPS - 1;
    let mean: Vec<f64> = (0..d).map(|c| ceps.iter().map(|v| v[c]).sum::<f64>() / ceps.len() as f64).collect();
    let sd: Vec<f64> = (0..d).map(|c| (ceps.iter().map(|v| (v[c] - mean[c]).powi(2)).sum::<f64>() / ceps.len() as f64).sqrt()).collect();
    pitches.sort_by(|a, b| a.total_cmp(b));
    let f0 = pitches.get(pitches.len() / 2).copied().unwrap_or(150.0);
    let mut print = mean;
    print.extend(sd);
    // Pitch counts as much as a few coefficients together: it is the clearest single cue between voices.
    for _ in 0..4 { print.push(f0.ln()); }
    Some(print)
}

fn dist(a: &[f64], b: &[f64]) -> f64 { a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f64>().sqrt() }

/// Average-linkage clusters of the points `d` apart, cut at each number of groups from `most` down to 2; labels numbered by first
/// appearance. One pass of merges for all the cuts, keeping each group's nearest: a two-hour meeting has some 2,000 segments.
fn clusters(d: &[Vec<f64>], most: usize) -> Vec<Vec<usize>> {
    let n = d.len();
    let mut label: Vec<usize> = (0..n).collect();
    let mut sum = d.to_vec(); // of the distances between two groups' points
    let mut size = vec![1usize; n]; // 0: merged into another
    let nearest = |i: usize, sum: &[Vec<f64>], size: &[usize]| {
        (0..n).filter(|&j| j != i && size[j] > 0).map(|j| (sum[i][j] / (size[i] * size[j]) as f64, j)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((f64::MAX, i))
    };
    let mut near: Vec<(f64, usize)> = (0..n).map(|i| nearest(i, &sum, &size)).collect();
    let mut cuts = vec![];
    for left in (2..=n).rev() {
        if left <= most { cuts.push(renumber(&label)); }
        let Some(a) = (0..n).filter(|&i| size[i] > 0).min_by(|&i, &j| near[i].0.total_cmp(&near[j].0)) else { break };
        let b = near[a].1;
        for k in 0..n { sum[a][k] += sum[b][k]; sum[k][a] = sum[a][k]; }
        size[a] += size[b];
        size[b] = 0;
        for l in label.iter_mut().filter(|l| **l == b) { *l = a; }
        // Merging takes no group nearer to another than the nearer of the two was, so only those that pointed at either look again.
        for i in (0..n).filter(|&i| size[i] > 0) {
            if i == a || near[i].1 == a || near[i].1 == b { near[i] = nearest(i, &sum, &size); }
        }
    }
    cuts
}

/// Labels renumbered 0, 1, 2… in order of first appearance, so the first voice heard is Speaker 1.
fn renumber(labels: &[usize]) -> Vec<usize> {
    let mut seen: Vec<usize> = vec![];
    labels.iter().map(|l| match seen.iter().position(|s| s == l) { Some(p) => p, None => { seen.push(*l); seen.len() - 1 } }).collect()
}

/// k-means on `z` (farthest-first start, so it is repeatable); groups come out balanced, where average linkage peels off one odd segment.
fn kmeans(z: &[Vec<f64>], k: usize) -> Vec<usize> {
    let mut c: Vec<Vec<f64>> = vec![z[0].clone()];
    while c.len() < k {
        let far = (0..z.len()).max_by(|&a, &b| c.iter().map(|m| dist(&z[a], m)).fold(f64::MAX, f64::min).total_cmp(&c.iter().map(|m| dist(&z[b], m)).fold(f64::MAX, f64::min))).unwrap();
        c.push(z[far].clone());
    }
    let mut l = vec![0; z.len()];
    for _ in 0..30 {
        for (i, p) in z.iter().enumerate() { l[i] = (0..k).min_by(|&a, &b| dist(p, &c[a]).total_cmp(&dist(p, &c[b]))).unwrap(); }
        for g in 0..k {
            let m: Vec<&Vec<f64>> = z.iter().zip(&l).filter(|(_, x)| **x == g).map(|(p, _)| p).collect();
            if !m.is_empty() { c[g] = (0..z[0].len()).map(|d| m.iter().map(|p| p[d]).sum::<f64>() / m.len() as f64).collect(); }
        }
    }
    renumber(&l)
}

fn silhouette(d: &[Vec<f64>], labels: &[usize]) -> f64 {
    let n = labels.len();
    let k = labels.iter().max().map_or(0, |m| m + 1);
    let mut total = 0.0;
    for i in 0..n {
        let mean_to = |g: usize| { let v: Vec<f64> = (0..n).filter(|&j| j != i && labels[j] == g).map(|j| d[i][j]).collect(); (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64) };
        let Some(a) = mean_to(labels[i]) else { continue }; // alone in its group: 0
        let b = (0..k).filter(|&g| g != labels[i]).filter_map(mean_to).fold(f64::MAX, f64::min);
        total += (b - a) / a.max(b);
    }
    total / n as f64
}

/// The distance between the two closest group centres.
fn min_gap(z: &[Vec<f64>], labels: &[usize]) -> f64 {
    let k = labels.iter().max().map_or(0, |m| m + 1);
    let centre = |g: usize| { let m: Vec<&Vec<f64>> = z.iter().zip(labels).filter(|(_, l)| **l == g).map(|(p, _)| p).collect(); (0..z[0].len()).map(|c| m.iter().map(|p| p[c]).sum::<f64>() / m.len() as f64).collect::<Vec<f64>>() };
    let cs: Vec<Vec<f64>> = (0..k).map(centre).collect();
    (0..k).flat_map(|i| (i + 1..k).map(move |j| (i, j))).map(|(i, j)| dist(&cs[i], &cs[j])).fold(f64::MAX, f64::min)
}

/// Two similar voices (same sex, same accent) blur together in the spectrum, whose per-segment mean mostly follows the words
/// said; their pitch still differs. Splits on pitch alone when it falls into two tight, well apart groups.
fn pitch_split(pts: &[&Vec<f64>]) -> Option<Vec<usize>> {
    let p: Vec<f64> = pts.iter().map(|p| *p.last().unwrap()).collect();
    let z: Vec<Vec<f64>> = p.iter().map(|v| vec![*v]).collect();
    let l = kmeans(&z, 2);
    let side = |g: usize| p.iter().zip(&l).filter(|(_, x)| **x == g).map(|(v, _)| *v).collect::<Vec<f64>>();
    let (a, b) = (side(0), side(1));
    if a.len() < 3 || b.len() < 3 { return None; }
    let (ma, mb) = (a.iter().sum::<f64>() / a.len() as f64, b.iter().sum::<f64>() / b.len() as f64);
    let within = (a.iter().map(|v| (v - ma).powi(2)).chain(b.iter().map(|v| (v - mb).powi(2))).sum::<f64>() / p.len() as f64).sqrt();
    let gap = (ma - mb).abs();
    // shortcut: a speaker whose pitch swings by 8% to 50% between segments, in two tight groups, can still be split in two.
    (0.08..=0.4).contains(&gap).then_some(()).filter(|_| gap >= 3.5 * within).map(|_| l) // wider is an octave slip, not a voice
}

/// Splits these prints into distinct voices (labels 0..), or None when they are one voice.
fn split(pts: &[&Vec<f64>]) -> Option<Vec<usize>> {
    if pts.len() < 2 { return None; }
    // Standardise each dimension, so no single coefficient's scale decides.
    let dim = pts[0].len();
    let mean: Vec<f64> = (0..dim).map(|c| pts.iter().map(|p| p[c]).sum::<f64>() / pts.len() as f64).collect();
    let floor = |c: usize| FLOORS[if c < CEPS - 1 { 0 } else if c < 2 * (CEPS - 1) { 1 } else { 2 }];
    let sd: Vec<f64> = (0..dim).map(|c| (pts.iter().map(|p| (p[c] - mean[c]).powi(2)).sum::<f64>() / pts.len() as f64).sqrt().max(floor(c))).collect();
    let z: Vec<Vec<f64>> = pts.iter().map(|p| (0..dim).map(|c| (p[c] - mean[c]) / sd[c]).collect()).collect();
    let d: Vec<Vec<f64>> = z.iter().map(|a| z.iter().map(|b| dist(a, b)).collect()).collect();
    let best = clusters(&d, MAX_SPEAKERS.min(pts.len() - 1)).into_iter().rev().map(|l| (silhouette(&d, &l), l)).max_by(|a, b| a.0.total_cmp(&b.0));
    let (s, l) = best.filter(|(s, l)| *s >= MIN_SILHOUETTE && min_gap(&z, l) >= MIN_GAP)?;
    tracing::info!("diarise: {} speakers (silhouette {s:.2}, gap {:.1})", l.iter().max().unwrap() + 1, min_gap(&z, &l));
    // A group of one segment is a stray word (a clipped "entitlement."), not a speaker: it joins the nearest other group.
    let mut l = l;
    for j in 0..l.len() {
        if l.iter().filter(|&&x| x == l[j]).count() == 1 {
            if let Some(n) = (0..l.len()).filter(|&o| l[o] != l[j]).min_by(|&a, &b| d[j][a].total_cmp(&d[j][b])) { l[j] = l[n]; }
        }
    }
    Some(renumber(&l))
}

/// A speaker for each print (None = too little sound; it takes its neighbour's speaker).
pub fn speakers_for(prints: &[Option<Vec<f64>>]) -> Vec<usize> {
    let idx: Vec<usize> = (0..prints.len()).filter(|&i| prints[i].is_some()).collect();
    let mut labels = vec![0usize; prints.len()];
    let pts: Vec<&Vec<f64>> = idx.iter().map(|&i| prints[i].as_ref().unwrap()).collect();
    let mut l = split(&pts).unwrap_or_else(|| vec![0; pts.len()]);
    // Then once more by pitch alone, for similar voices the spectrum does not part (once only: one voice's own pitch drifts).
    for g in 0..=*l.iter().max().unwrap_or(&0) {
        let members: Vec<usize> = (0..l.len()).filter(|&j| l[j] == g).collect();
        if members.len() < 6 { continue; }
        if let Some(sub) = pitch_split(&members.iter().map(|&j| pts[j]).collect::<Vec<_>>()) {
            let top = *l.iter().max().unwrap();
            for (m, s) in members.iter().zip(&sub) { if *s > 0 { l[*m] = top + 1; } }
        }
    }
    let l = renumber(&l);
    for (j, &i) in idx.iter().enumerate() { labels[i] = l[j]; }
    // Segments without a print take the speaker before them (or after, at the start).
    let mut last: Option<usize> = None;
    for i in 0..prints.len() {
        if prints[i].is_some() { last = Some(labels[i]); } else if let Some(l) = last { labels[i] = l; } else { labels[i] = idx.first().map_or(0, |&f| labels[f]); }
    }
    renumber(&labels)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A buzzy "voice": a pitch with harmonics shaped by two formants, and a little noise.
    fn voice(f0: f64, formants: (f64, f64), secs: f64, seed: u64) -> Vec<f32> {
        let mut s = seed;
        (0..(secs * RATE as f64) as usize)
            .map(|i| {
                let t = i as f64 / RATE as f64;
                let wobble = 1.0 + 0.03 * (t * 5.0).sin();
                let mut v = 0.0;
                for h in 1..30 {
                    let f = f0 * wobble * h as f64;
                    let g = (-((f - formants.0) / 300.0).powi(2)).exp() + 0.6 * (-((f - formants.1) / 400.0).powi(2)).exp() + 0.05;
                    v += g * (2.0 * std::f64::consts::PI * f * t).sin() / h as f64;
                }
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (0.3 * v + 0.01 * ((s >> 33) as f64 / (1u64 << 31) as f64 - 0.5)) as f32
            })
            .collect()
    }

    #[test]
    fn fft_finds_a_pure_tone() {
        let (mut re, mut im): (Vec<f64>, Vec<f64>) = ((0..64).map(|i| (2.0 * std::f64::consts::PI * 8.0 * i as f64 / 64.0).cos()).collect(), vec![0.0; 64]);
        fft(&mut re, &mut im);
        let peak = (0..32).max_by(|a, b| (re[*a].hypot(im[*a])).total_cmp(&re[*b].hypot(im[*b]))).unwrap();
        assert_eq!(peak, 8);
    }

    #[test]
    fn two_different_voices_are_told_apart_in_turns() {
        let a = |n| voice(110.0, (700.0, 1200.0), 2.5, n);
        let b = |n| voice(220.0, (450.0, 2300.0), 2.5, n);
        let turns = [a(1), b(2), a(3), b(4), b(5), a(6)];
        let prints: Vec<_> = turns.iter().map(|t| voice_print(t)).collect();
        assert!(prints.iter().all(Option::is_some));
        assert_eq!(speakers_for(&prints), vec![0, 1, 0, 1, 1, 0]);
    }

    #[test]
    fn one_voice_stays_one_speaker() {
        let prints: Vec<_> = (0..5).map(|n| voice_print(&voice(130.0, (600.0, 1500.0), 2.0, n))).collect();
        assert_eq!(speakers_for(&prints), vec![0; 5]);
    }

    #[test]
    fn a_segment_too_short_to_judge_takes_its_neighbours_speaker() {
        let a = voice(110.0, (700.0, 1200.0), 2.5, 1);
        let b = voice(220.0, (450.0, 2300.0), 2.5, 2);
        let prints = vec![voice_print(&a), voice_print(&b), voice_print(&b[..1000]), voice_print(&a), voice_print(&b)];
        assert!(prints[2].is_none());
        assert_eq!(speakers_for(&prints), vec![0, 1, 1, 0, 1]);
    }

    #[test]
    fn a_lone_stray_segment_is_not_a_speaker() {
        let a = voice(110.0, (700.0, 1200.0), 2.5, 1);
        let b = voice(220.0, (450.0, 2300.0), 2.5, 2);
        let c = voice(160.0, (300.0, 3000.0), 2.5, 3);
        let prints = vec![voice_print(&a), voice_print(&b), voice_print(&a), voice_print(&b), voice_print(&c)];
        let s = speakers_for(&prints);
        assert!(s.iter().all(|&x| s.iter().filter(|&&y| y == x).count() >= 2), "{s:?}");
    }

    #[test]
    fn labels_follow_first_appearance() {
        assert_eq!(renumber(&[3, 3, 1, 3, 2]), vec![0, 0, 1, 0, 2]);
    }

    /// Voice prints of real macOS `say` voices: Eddy and Reed (two similar US men) and Samantha, two halves per turn,
    /// turns Eddy, Reed, Samantha, Eddy, Reed, Eddy, Reed, Samantha. (Regenerate with `real_say_voices` below.)
    #[test]
    fn two_similar_men_and_a_woman_are_three_speakers() {
        let rows: [&[f64]; 16] = [
        &[28.152, -14.737, 17.493, -9.83, 4.762, -1.482, -4.995, 2.235, -5.067, 2.53, -0.283, -4.199, 15.267, 15.192, 12.605, 11.351, 6.988, 7.537, 6.232, 4.39, 3.918, 5.364, 4.644, 2.881, 4.876, 4.876, 4.876, 4.876],
        &[35.886, -15.311, 11.715, -7.556, 6.17, -3.245, -9.568, 0.697, -3.644, 1.182, 1.296, -3.231, 16.324, 10.236, 13.96, 8.201, 6.597, 5.78, 7.025, 4.203, 4.405, 4.621, 5.354, 3.228, 4.821, 4.821, 4.821, 4.821],
        &[30.232, -18.867, 15.848, -9.25, 4.781, -2.23, -5.701, 2.429, -5.203, 2.532, 0.925, -3.674, 15.247, 15.725, 13.165, 9.669, 6.305, 7.947, 6.437, 6.085, 3.62, 4.462, 4.525, 3.081, 4.753, 4.753, 4.753, 4.753],
        &[27.984, -19.277, 16.542, -10.335, 5.939, -2.248, -5.48, 2.925, -4.91, 3.071, -0.106, -4.082, 16.128, 16.812, 12.86, 10.948, 7.612, 8.117, 5.743, 5.561, 3.328, 4.444, 4.955, 3.325, 4.711, 4.711, 4.711, 4.711],
        &[18.137, -0.234, 10.259, -9.06, 2.837, -0.195, 0.406, 0.698, -2.146, -0.171, -1.027, 1.277, 19.846, 14.164, 12.108, 11.269, 9.916, 7.148, 5.514, 4.454, 4.357, 5.508, 4.81, 3.868, 5.192, 5.192, 5.192, 5.192],
        &[17.967, -3.662, 10.168, -9.233, 2.093, -2.085, 2.065, 2.032, -1.578, -0.686, -0.728, 1.471, 20.456, 15.125, 10.479, 10.698, 8.75, 6.302, 5.756, 4.702, 4.254, 4.874, 3.774, 3.814, 5.126, 5.126, 5.126, 5.126],
        &[26.622, -23.003, 18.005, -8.588, 4.881, -2.481, -6.241, 3.999, -4.987, 3.821, 0.021, -4.905, 13.484, 15.212, 10.674, 10.942, 6.012, 7.454, 5.359, 5.227, 3.609, 4.334, 4.477, 3.315, 4.828, 4.828, 4.828, 4.828],
        &[20.731, -17.341, 27.142, -3.819, 4.027, -1.302, -6.281, 3.888, -4.917, 1.211, -0.591, -4.116, 13.81, 12.295, 15.132, 8.596, 4.462, 6.118, 5.94, 4.557, 4.055, 3.235, 3.485, 3.159, 4.813, 4.813, 4.813, 4.813],
        &[22.651, -14.141, 21.209, -8.041, 6.427, -2.183, -6.103, 2.309, -5.017, 2.236, -0.899, -4.072, 18.894, 15.181, 15.777, 9.57, 7.932, 7.972, 6.399, 4.423, 4.184, 4.245, 4.648, 3.104, 4.732, 4.732, 4.732, 4.732],
        &[25.706, -17.551, 20.625, -8.097, 5.49, -2.504, -6.855, 3.194, -4.973, 2.555, -0.853, -4.274, 13.719, 15.222, 14.41, 9.464, 6.476, 7.46, 5.472, 5.311, 3.945, 4.29, 4.388, 3.152, 4.711, 4.711, 4.711, 4.711],
        &[24.569, -21.296, 24.046, -9.392, 4.548, -3.413, -7.224, 2.853, -6.122, 2.498, -0.634, -4.37, 15.601, 12.052, 16.871, 9.26, 6.088, 7.495, 5.783, 4.577, 4.033, 4.131, 4.009, 2.793, 4.893, 4.893, 4.893, 4.893],
        &[30.889, -16.184, 16.122, -10.182, 4.241, -2.061, -6.499, 2.221, -6.095, 1.47, 0.968, -2.957, 15.019, 12.728, 14.111, 10.752, 6.721, 8.084, 6.727, 4.72, 4.42, 4.241, 4.456, 2.99, 4.798, 4.798, 4.798, 4.798],
        &[31.65, -9.216, 16.069, -11.639, 3.983, 1.698, -5.573, 1.284, -7.133, 0.728, 1.248, -3.312, 13.347, 13.707, 13.988, 10.815, 6.075, 6.506, 5.906, 4.305, 4.12, 4.419, 3.677, 3.638, 4.711, 4.711, 4.711, 4.711],
        &[21.719, -17.698, 22.893, -9.344, 4.904, -1.616, -5.288, 3.185, -4.398, 1.775, -0.924, -4.272, 21.332, 17.541, 14.07, 10.975, 7.65, 7.523, 6.278, 4.962, 3.743, 4.314, 3.843, 3.464, 4.704, 4.704, 4.704, 4.704],
        &[15.253, -2.62, 10.461, -8.165, 2.096, -2.204, -0.314, 1.758, -1.431, -0.267, -2.726, 2.825, 15.32, 16.108, 12.925, 10.106, 9.401, 8.022, 5.238, 5.072, 3.767, 5.185, 3.847, 3.76, 5.148, 5.148, 5.148, 5.148],
        &[20.381, -0.23, 4.378, -5.816, 6.498, -4.665, -0.647, -0.018, -3.423, 1.071, -0.62, 1.404, 28.392, 14.957, 10.476, 9.875, 7.053, 8.299, 5.772, 7.206, 3.365, 4.495, 4.185, 4.528, 5.137, 5.137, 5.137, 5.137],
        ];
        let prints: Vec<_> = rows.iter().map(|r| Some(r.to_vec())).collect();
        assert_eq!(speakers_for(&prints), vec![0, 0, 1, 1, 2, 2, 0, 0, 1, 1, 0, 0, 1, 1, 2, 2]);
    }

    /// Eddy alone, pitch moved by `[[pbas 38..54]]` between turns (stored voice prints, two halves per turn; None = too short).
    #[test]
    fn one_voice_with_a_lively_pitch_stays_one_speaker() {
        let rows: [Option<&[f64]>; 16] = [
            None,
            None,
            Some(&[28.339, -14.85, 18.197, -9.827, 5.442, -1.081, -4.527, 2.907, -4.593, 3.204, 0.422, -3.499, 18.037, 15.295, 12.148, 11.487, 6.9, 7.787, 6.571, 4.503, 4.049, 5.239, 4.516, 2.954, 4.482, 4.482, 4.482, 4.482][..]),
            Some(&[34.888, -14.552, 11.559, -6.807, 6.222, -2.787, -9.57, 1.248, -3.427, 1.753, 1.782, -2.307, 17.362, 10.488, 14.359, 8.038, 5.824, 5.442, 6.537, 3.953, 4.394, 4.331, 5.361, 3.303, 5.71, 5.71, 5.71, 5.71][..]),
            Some(&[29.527, -20.054, 14.586, -10.214, 3.065, -3.299, -8.186, 0.713, -6.911, 1.539, -0.365, -4.407, 14.393, 13.064, 13.244, 9.452, 6.15, 7.89, 6.565, 5.089, 3.451, 4.314, 4.856, 3.15, 5.203, 5.203, 5.203, 5.203][..]),
            Some(&[28.907, -20.112, 12.37, -11.816, 4.499, -1.857, -7.243, 1.727, -5.737, 1.656, -0.522, -4.923, 13.055, 16.642, 12.004, 11.466, 7.049, 7.893, 5.191, 5.302, 3.478, 4.751, 4.769, 3.441, 5.203, 5.203, 5.203, 5.203][..]),
            Some(&[26.095, -20.322, 21.213, -10.549, 2.516, -4.085, -5.686, 4.147, -5.814, 2.754, -0.126, -4.177, 12.78, 15.26, 12.453, 9.927, 7.802, 7.608, 4.541, 4.96, 4.01, 3.838, 3.768, 3.239, 4.868, 4.868, 4.868, 4.868][..]),
            Some(&[25.088, -13.703, 24.569, -12.546, 3.795, -0.06, -6.753, 3.41, -5.788, 0.482, -2.101, -3.44, 15.68, 15.829, 16.576, 11.322, 7.778, 7.32, 5.201, 4.444, 4.472, 4.44, 3.159, 2.346, 4.876, 4.876, 4.876, 4.876][..]),
            Some(&[24.058, -23.568, 22.246, -8.49, 3.17, -3.875, -7.004, 3.934, -5.42, 1.215, -1.496, -3.877, 13.382, 14.804, 13.618, 10.791, 5.372, 7.221, 6.186, 5.407, 3.675, 4.24, 2.851, 3.107, 5.137, 5.137, 5.137, 5.137][..]),
            Some(&[20.452, -16.144, 28.17, -2.233, 3.762, -0.93, -7.173, 3.602, -5.387, 0.954, -0.471, -4.38, 13.745, 9.665, 14.789, 8.098, 4.018, 6.057, 6.481, 3.679, 4.736, 3.485, 2.775, 2.381, 5.085, 5.085, 5.085, 5.085][..]),
            Some(&[21.845, -12.337, 23.224, -8.152, 6.817, -1.296, -4.974, 2.353, -4.964, 3.038, -0.38, -3.416, 19.296, 14.277, 15.097, 10.631, 8.464, 8.239, 5.975, 4.473, 4.251, 4.403, 4.512, 3.013, 4.521, 4.521, 4.521, 4.521][..]),
            Some(&[22.859, -17.383, 21.695, -4.894, 6.504, -2.895, -6.466, 3.589, -3.906, 2.322, 0.005, -3.019, 18.894, 12.921, 16.315, 9.144, 6.498, 7.051, 7.488, 5.032, 4.452, 3.683, 4.405, 3.0, 5.169, 5.169, 5.169, 5.169][..]),
            Some(&[26.418, -19.881, 18.415, -9.084, 5.053, -4.597, -8.065, 2.131, -5.576, 1.629, -0.714, -4.178, 14.674, 12.641, 14.954, 9.282, 6.397, 7.925, 6.21, 4.911, 3.979, 4.424, 4.474, 2.816, 5.026, 5.026, 5.026, 5.026][..]),
            Some(&[29.154, -16.136, 16.675, -10.74, 3.735, -1.564, -6.11, 1.817, -6.603, 1.28, 0.215, -3.313, 14.487, 13.422, 14.186, 11.456, 6.494, 8.18, 6.372, 4.414, 4.592, 4.181, 4.357, 2.746, 4.98, 4.98, 4.98, 4.98][..]),
            Some(&[31.314, -13.044, 18.599, -11.377, 4.131, 0.199, -5.732, 2.213, -6.846, 0.746, 0.679, -3.492, 14.361, 13.598, 14.736, 10.376, 6.258, 7.22, 5.46, 4.403, 4.306, 4.659, 3.915, 3.172, 4.885, 4.885, 4.885, 4.885][..]),
            Some(&[24.324, -16.143, 20.539, -9.108, 4.217, -0.807, -5.587, 3.395, -4.607, 1.466, -0.722, -4.284, 16.284, 17.697, 13.939, 10.789, 7.358, 7.043, 6.377, 4.597, 4.055, 4.471, 3.649, 2.987, 4.852, 4.852, 4.852, 4.852][..]),
        ];
        let prints: Vec<_> = rows.iter().map(|r| r.map(|v| v.to_vec())).collect();
        assert_eq!(speakers_for(&prints), vec![0; 16]);
    }

    /// Eddy with the same moving pitch (turns 1,2,4,5,7) and Samantha (3,6,8).
    #[test]
    fn a_lively_voice_and_another_are_two_speakers_not_three() {
        let rows: [Option<&[f64]>; 16] = [
            None,
            None,
            Some(&[28.339, -14.85, 18.197, -9.827, 5.442, -1.081, -4.527, 2.907, -4.593, 3.204, 0.422, -3.499, 18.037, 15.295, 12.148, 11.487, 6.9, 7.787, 6.571, 4.503, 4.049, 5.239, 4.516, 2.954, 4.482, 4.482, 4.482, 4.482][..]),
            Some(&[34.888, -14.552, 11.559, -6.807, 6.222, -2.787, -9.57, 1.248, -3.427, 1.753, 1.782, -2.307, 17.362, 10.488, 14.359, 8.038, 5.824, 5.442, 6.537, 3.953, 4.394, 4.331, 5.361, 3.303, 5.71, 5.71, 5.71, 5.71][..]),
            Some(&[20.406, -2.491, 7.728, -6.025, 3.251, -6.401, 1.778, 2.346, -2.549, -1.278, -2.149, 1.121, 18.745, 15.87, 10.959, 10.414, 6.458, 8.135, 4.593, 5.358, 4.644, 4.828, 4.1, 3.749, 5.203, 5.203, 5.203, 5.203][..]),
            Some(&[23.105, -4.727, 5.407, -7.401, 6.288, -3.251, 1.343, 3.436, 0.006, -1.029, -1.237, 0.552, 15.139, 15.021, 9.593, 10.673, 7.156, 8.102, 5.087, 4.433, 4.954, 4.098, 4.0, 4.148, 5.095, 5.095, 5.095, 5.095][..]),
            Some(&[26.095, -20.322, 21.213, -10.549, 2.516, -4.085, -5.686, 4.147, -5.814, 2.754, -0.126, -4.177, 12.78, 15.26, 12.453, 9.927, 7.802, 7.608, 4.541, 4.96, 4.01, 3.838, 3.768, 3.239, 4.868, 4.868, 4.868, 4.868][..]),
            Some(&[25.088, -13.703, 24.569, -12.546, 3.795, -0.06, -6.753, 3.41, -5.788, 0.482, -2.101, -3.44, 15.68, 15.829, 16.576, 11.322, 7.778, 7.32, 5.201, 4.444, 4.472, 4.44, 3.159, 2.346, 4.876, 4.876, 4.876, 4.876][..]),
            Some(&[24.058, -23.568, 22.246, -8.49, 3.17, -3.875, -7.004, 3.934, -5.42, 1.215, -1.496, -3.877, 13.382, 14.804, 13.618, 10.791, 5.372, 7.221, 6.186, 5.407, 3.675, 4.24, 2.851, 3.107, 5.137, 5.137, 5.137, 5.137][..]),
            Some(&[20.452, -16.144, 28.17, -2.233, 3.762, -0.93, -7.173, 3.602, -5.387, 0.954, -0.471, -4.38, 13.745, 9.665, 14.789, 8.098, 4.018, 6.057, 6.481, 3.679, 4.736, 3.485, 2.775, 2.381, 5.085, 5.085, 5.085, 5.085][..]),
            Some(&[15.13, 4.896, 12.275, -5.668, 2.501, -3.277, -0.523, 0.944, -3.407, -0.178, -2.914, 2.403, 23.18, 14.558, 11.275, 11.843, 8.392, 9.801, 5.302, 4.693, 5.31, 4.448, 5.554, 3.851, 5.181, 5.181, 5.181, 5.181][..]),
            Some(&[13.67, -1.62, 13.799, -4.904, -0.467, -5.348, 1.92, 2.543, -4.301, 0.44, -2.578, 1.007, 25.614, 15.049, 13.842, 9.69, 6.89, 9.444, 4.629, 6.548, 4.177, 4.956, 4.45, 3.966, 5.169, 5.169, 5.169, 5.169][..]),
            Some(&[26.418, -19.881, 18.415, -9.084, 5.053, -4.597, -8.065, 2.131, -5.576, 1.629, -0.714, -4.178, 14.674, 12.641, 14.954, 9.282, 6.397, 7.925, 6.21, 4.911, 3.979, 4.424, 4.474, 2.816, 5.026, 5.026, 5.026, 5.026][..]),
            Some(&[29.154, -16.136, 16.675, -10.74, 3.735, -1.564, -6.11, 1.817, -6.603, 1.28, 0.215, -3.313, 14.487, 13.422, 14.186, 11.456, 6.494, 8.18, 6.372, 4.414, 4.592, 4.181, 4.357, 2.746, 4.98, 4.98, 4.98, 4.98][..]),
            Some(&[15.405, 4.859, 7.047, -8.152, 4.437, -0.874, -2.466, -0.876, -3.315, 1.375, -1.43, 1.108, 27.993, 12.542, 12.564, 12.11, 8.543, 7.789, 5.757, 4.244, 4.391, 5.341, 4.823, 3.735, 5.159, 5.159, 5.159, 5.159][..]),
            Some(&[21.124, -2.024, 12.418, -7.478, 1.914, -1.484, 1.133, 1.434, -2.83, 0.431, -3.227, 3.127, 13.575, 14.326, 13.021, 9.753, 8.222, 7.968, 6.862, 6.467, 3.667, 5.09, 4.413, 4.032, 5.137, 5.137, 5.137, 5.137][..]),
        ];
        let prints: Vec<_> = rows.iter().map(|r| r.map(|v| v.to_vec())).collect();
        assert_eq!(speakers_for(&prints), vec![0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 1, 1, 0, 0, 1, 1]);
    }

    /// Real `say` voices (two similar US men and a woman), read from MZ_VOICES_DIR (t1..t8.wav, 16 kHz); prints the labels.
    #[test]
    #[ignore]
    fn real_say_voices() {
        let dir = std::env::var("MZ_VOICES_DIR").unwrap();
        let truth: Vec<usize> = std::env::var("MZ_TRUTH").unwrap_or("0,1,2,0,1,0,1,2".into()).split(',').map(|x| x.parse().unwrap()).collect();
        let (mut prints, mut want) = (vec![], vec![]);
        for (n, t) in truth.iter().enumerate() {
            let b = std::fs::read(format!("{dir}/t{}.wav", n + 1)).unwrap();
            let at = b.windows(4).position(|w| w == b"data").unwrap() + 8;
            let x: Vec<f32> = b[at..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
            let (a, b) = x.split_at(x.len() / 2);
            for h in [a, b] { prints.push(voice_print(h)); want.push(*t); }
        }
        let got = speakers_for(&prints);
        // Accuracy: each found speaker counts for the true speaker it mostly is (purity).
        let ok: usize = (0..=*got.iter().max().unwrap()).map(|g| (0..4).map(|w| got.iter().zip(&want).filter(|(a, b)| **a == g && **b == w).count()).max().unwrap()).sum();
        eprintln!("PRINTS {:?}", prints.iter().map(|p| p.as_ref().map(|v| v.iter().map(|x| (x * 1000.0).round() / 1000.0).collect::<Vec<_>>())).collect::<Vec<_>>());
        eprintln!("RESULT got {got:?} want {want:?} ({ok}/{})", want.len());
    }

    #[test]
    fn a_recording_with_nothing_said_has_no_speakers_to_tell_apart() {
        assert_eq!(speakers_for(&[]), Vec::<usize>::new());
        assert_eq!(speakers_for(&[None, None]), [0, 0]);
    }

    /// The time this thread has worked, not the time that passed: a busy machine waits without working.
    fn worked() -> std::time::Duration {
        #[cfg(target_os = "macos")]
        {
            let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
            // SAFETY: the clock writes one timespec, which `t` is.
            unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
            std::time::Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
        }
        #[cfg(not(target_os = "macos"))]
        {
            static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
            START.elapsed()
        }
    }

    /// About an hour of talk. Two hours took 22 s in a released app.
    #[test]
    fn a_long_meeting_is_told_apart_in_a_moment() {
        let mut s = 7u64;
        let mut noise = || { s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (s >> 33) as f64 / (1u64 << 31) as f64 - 0.5 };
        let prints: Vec<_> = (0..900).map(|i| Some((0..28).map(|c| (i % 3 * (c % 3)) as f64 * 12.0 + noise()).collect::<Vec<f64>>())).collect();
        let t = worked();
        assert_eq!(speakers_for(&prints), (0..900).map(|i| i % 3).collect::<Vec<_>>());
        assert!((worked() - t).as_secs() < 8, "{:?}", worked() - t);
    }
}
