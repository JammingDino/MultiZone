//! Who spoke when, on this computer, with no model (notebook phase 1, docs/NOTEBOOK.md).
//!
//! Each transcript segment gets a voice print: the mean and spread of its MFCCs (the
//! shape of the voice's spectrum) and its median pitch. Prints are standardised and
//! grouped by average-linkage clustering; the number of speakers is the grouping with
//! the best silhouette, or one speaker when no grouping is clearly better.
//!
//! What it is good for: two to four people with clearly different voices (a man and a
//! woman, different accents), each speaking in turns of a few seconds. What it is not:
//! overlapping speech, two similar voices, or a change of speaker inside one segment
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

/// Average-linkage clusters of `pts`, cut at `k` groups; labels numbered by first appearance.
fn cluster(d: &[Vec<f64>], k: usize) -> Vec<usize> {
    let n = d.len();
    let mut groups: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
    while groups.len() > k {
        let (mut bi, mut bj, mut best) = (0, 1, f64::MAX);
        for i in 0..groups.len() {
            for j in i + 1..groups.len() {
                let avg = groups[i].iter().flat_map(|a| groups[j].iter().map(move |b| d[*a][*b])).sum::<f64>() / (groups[i].len() * groups[j].len()) as f64;
                if avg < best { best = avg; bi = i; bj = j; }
            }
        }
        let g = groups.remove(bj);
        groups[bi].extend(g);
    }
    let mut label = vec![0; n];
    for (gi, g) in groups.iter().enumerate() { for &i in g { label[i] = gi; } }
    renumber(&label)
}

/// Labels renumbered 0, 1, 2… in order of first appearance, so the first voice heard is Speaker 1.
fn renumber(labels: &[usize]) -> Vec<usize> {
    let mut seen: Vec<usize> = vec![];
    labels.iter().map(|l| match seen.iter().position(|s| s == l) { Some(p) => p, None => { seen.push(*l); seen.len() - 1 } }).collect()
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

/// A speaker for each print (None = too little sound; it takes its neighbour's speaker).
pub fn speakers_for(prints: &[Option<Vec<f64>>]) -> Vec<usize> {
    let idx: Vec<usize> = (0..prints.len()).filter(|&i| prints[i].is_some()).collect();
    let mut labels = vec![0usize; prints.len()];
    if idx.len() >= 3 {
        let pts: Vec<&Vec<f64>> = idx.iter().map(|&i| prints[i].as_ref().unwrap()).collect();
        // Standardise each dimension, so no single coefficient's scale decides.
        let dim = pts[0].len();
        let mean: Vec<f64> = (0..dim).map(|c| pts.iter().map(|p| p[c]).sum::<f64>() / pts.len() as f64).collect();
        let floor = |c: usize| FLOORS[if c < CEPS - 1 { 0 } else if c < 2 * (CEPS - 1) { 1 } else { 2 }];
        let sd: Vec<f64> = (0..dim).map(|c| (pts.iter().map(|p| (p[c] - mean[c]).powi(2)).sum::<f64>() / pts.len() as f64).sqrt().max(floor(c))).collect();
        let z: Vec<Vec<f64>> = pts.iter().map(|p| (0..dim).map(|c| (p[c] - mean[c]) / sd[c]).collect()).collect();
        let d: Vec<Vec<f64>> = z.iter().map(|a| z.iter().map(|b| dist(a, b)).collect()).collect();
        let best = (2..=MAX_SPEAKERS.min(idx.len() - 1)).map(|k| { let l = cluster(&d, k); (silhouette(&d, &l), l) }).max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((s, l)) = best.filter(|(s, l)| *s >= MIN_SILHOUETTE && min_gap(&z, l) >= MIN_GAP) {
            tracing::info!("diarise: {} speakers (silhouette {s:.2}, gap {:.1})", l.iter().max().unwrap() + 1, min_gap(&z, &l));
            // A group of one segment is a stray word (a clipped "entitlement."), not a speaker: it joins the nearest other group.
            let mut l = l;
            for j in 0..l.len() {
                if l.iter().filter(|&&x| x == l[j]).count() == 1 {
                    if let Some(n) = (0..l.len()).filter(|&o| l[o] != l[j]).min_by(|&a, &b| d[j][a].total_cmp(&d[j][b])) { l[j] = l[n]; }
                }
            }
            let l = renumber(&l);
            for (j, &i) in idx.iter().enumerate() { labels[i] = l[j]; }
        }
    }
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
}
