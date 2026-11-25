//! Fuzzy matching by optimal alignment (dynamic programming, in the spirit
//! of fzf's v2 algorithm) — not a greedy first-occurrence scan.
//!
//! A greedy matcher takes the first place each query letter appears, so
//! "fox" in "Firefox" matches F…o…x scattered over the word instead of the
//! tight "fox" at its end, and scores suffer. Here every alignment is
//! considered and the best one wins:
//!
//! - each matched char scores `MATCH`, plus a bonus for *where* it is:
//!   start of text, after a separator (` -_./`), or a camelCase/digit hump;
//! - a run of consecutive matches keeps the bonus of the run's first char
//!   (so "code" matching the start of "Code" beats "code" inside "unicode");
//! - gaps between matched chars cost `GAP_START` + `GAP_EXT` per extra char;
//! - the query's first char counts its bonus double (anchoring matters).
//!
//! The result is normalised to a 0..=1 *quality* (1 = the query matched as
//! a perfect prefix) so it can be combined with usage on a fixed scale, and
//! comes with the matched char positions for highlighting.

const MATCH: f32 = 16.0;
const GAP_START: f32 = 3.0;
const GAP_EXT: f32 = 1.0;
const BONUS_START: f32 = 10.0;
const BONUS_BOUNDARY: f32 = 9.0;
const BONUS_CAMEL: f32 = 7.0;
const BONUS_CONSECUTIVE: f32 = 5.0;
const FIRST_CHAR_MULT: f32 = 2.0;
/// Small cost per char before the first match (earlier is better).
const LEAD: f32 = 0.25;

/// A match: 0..=1 quality and the char indices (into `text`) that matched.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub quality: f32,
    pub positions: Vec<usize>,
}

fn is_sep(c: char) -> bool {
    matches!(c, ' ' | '-' | '_' | '.' | '/' | ':')
}

/// Position bonus of each char of `text` (original case, for camelCase).
fn bonuses(text: &[char]) -> Vec<f32> {
    text.iter()
        .enumerate()
        .map(|(i, &c)| {
            if i == 0 {
                return BONUS_START;
            }
            let p = text[i - 1];
            if is_sep(p) && !is_sep(c) {
                BONUS_BOUNDARY
            } else if (p.is_lowercase() && c.is_uppercase()) || (!p.is_ascii_digit() && c.is_ascii_digit()) {
                BONUS_CAMEL
            } else {
                0.0
            }
        })
        .collect()
}

/// Raw best-alignment score and positions, or `None` if `q` isn't a
/// subsequence of `t`. `q` is lowercase; `t_low` the lowercased text.
fn align(q: &[char], t_low: &[char], bonus: &[f32]) -> Option<(f32, Vec<usize>)> {
    let (m, n) = (q.len(), t_low.len());
    if m == 0 {
        return Some((0.0, Vec::new()));
    }
    if m > n {
        return None;
    }
    const NEG: f32 = f32::NEG_INFINITY;
    // score[i][j]: best score with q[i] matched at t[j]; run[i][j]: the bonus
    // carried by the consecutive run ending there; from[i][j]: where q[i-1]
    // was matched (for backtracking).
    let mut score = vec![NEG; m * n];
    let mut run = vec![0.0f32; m * n];
    let mut from = vec![usize::MAX; m * n];
    let at = |i: usize, j: usize| i * n + j;

    for j in 0..n {
        if t_low[j] == q[0] {
            score[at(0, j)] = MATCH + bonus[j] * FIRST_CHAR_MULT - (j as f32 * LEAD).min(3.0);
            run[at(0, j)] = bonus[j];
        }
    }
    for i in 1..m {
        // Best gapped predecessor so far: (value incl. gap cost, its column).
        let mut gap: (f32, usize) = (NEG, usize::MAX);
        for j in i..n {
            // A gap of exactly one char opens when q[i-1] sat at j-2.
            if j >= 2 {
                gap.0 -= GAP_EXT;
                let open = score[at(i - 1, j - 2)] - GAP_START;
                if open > gap.0 {
                    gap = (open, j - 2);
                }
            }
            if t_low[j] != q[i] {
                continue;
            }
            let prev = score[at(i - 1, j - 1)];
            let cons = if prev > NEG {
                let carried = run[at(i - 1, j - 1)].max(bonus[j]).max(BONUS_CONSECUTIVE);
                Some((prev + MATCH + carried, carried))
            } else {
                None
            };
            let gapped = (gap.0 > NEG).then(|| gap.0 + MATCH + bonus[j]);
            match (cons, gapped) {
                (Some((c, carried)), g) if g.is_none_or(|g| c >= g) => {
                    score[at(i, j)] = c;
                    run[at(i, j)] = carried;
                    from[at(i, j)] = j - 1;
                }
                (_, Some(g)) => {
                    score[at(i, j)] = g;
                    run[at(i, j)] = bonus[j];
                    from[at(i, j)] = gap.1;
                }
                _ => {}
            }
        }
    }
    let (best_j, best) = (0..n)
        .map(|j| (j, score[at(m - 1, j)]))
        .filter(|(_, s)| *s > NEG)
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let mut pos = vec![0; m];
    let mut j = best_j;
    for i in (0..m).rev() {
        pos[i] = j;
        if i > 0 {
            j = from[at(i, j)];
        }
    }
    Some((best, pos))
}

fn lower(s: &str) -> Vec<char> {
    // Per-char lowercase that keeps one char per char (positions line up).
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

/// Match `query` (one term; no spaces needed) against `text`.
pub fn score(query: &str, text: &str) -> Option<Match> {
    let q = lower(query);
    if q.is_empty() {
        return Some(Match { quality: 0.0, positions: Vec::new() });
    }
    let t: Vec<char> = text.chars().collect();
    let t_low = lower(text);
    let (raw, positions) = align(&q, &t_low, &bonuses(&t))?;
    // The ideal: the same query as a perfect prefix of a word.
    let (ideal, _) = align(&q, &q, &bonuses(&q)).expect("a query matches itself");
    let mut quality = (raw / ideal).clamp(0.0, 1.0);
    // Exact / prefix / whole-word matches outrank any scattered match.
    let text_low: String = t_low.iter().collect();
    let q_str: String = q.iter().collect();
    if text_low == q_str {
        quality += 1.0;
    } else if text_low.starts_with(&q_str) {
        quality += 0.5;
    } else if text_low.split(is_sep).any(|w| w.starts_with(&q_str)) {
        quality += 0.25;
    }
    Some(Match { quality: quality / 2.0, positions })
}

/// Best match of `query` among weighted fields: `(weighted quality, field
/// index, match)`. Weights are ≤ 1 (name = 1); `None` if no field matches.
pub fn best_field(query: &str, fields: &[(&str, f32)]) -> Option<(f32, usize, Match)> {
    let mut best: Option<(f32, usize, Match)> = None;
    for (i, (text, w)) in fields.iter().enumerate() {
        if text.is_empty() {
            continue;
        }
        if let Some(m) = score(query, text) {
            let s = m.quality * w;
            if best.as_ref().is_none_or(|b| s > b.0) {
                best = Some((s, i, m));
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(query: &str, text: &str) -> f32 {
        score(query, text).map_or(-1.0, |m| m.quality)
    }

    #[test]
    fn finds_the_best_alignment_not_the_first() {
        // Greedy takes the first 'm' (inside "GNOME") and scatters the rest;
        // the best alignment is the word "Music".
        assert_eq!(score("mus", "GNOME Music").unwrap().positions, vec![6, 7, 8]);
        // Anchoring at the start of the name beats a slightly tighter run
        // mid-word (fzf decides the same): F…ox, not …fox.
        assert_eq!(score("fox", "Firefox").unwrap().positions, vec![0, 5, 6]);
        // "code" at the word start of "Code", not scattered earlier.
        assert_eq!(score("code", "Visual Studio Code").unwrap().positions, vec![14, 15, 16, 17]);
    }

    #[test]
    fn word_starts_and_acronyms_rank_high() {
        assert!(q("vsc", "Visual Studio Code") > q("vsc", "evasive scrolls"));
        assert!(q("gimp", "GNU Image Manipulation Program") > 0.0);
        assert_eq!(score("vsc", "Visual Studio Code").unwrap().positions, vec![0, 7, 14]);
        // camelCase humps count as word starts
        assert!(q("ks", "KeePassXC") < q("kp", "KeePassXC"));
    }

    #[test]
    fn exact_beats_prefix_beats_scattered() {
        let exact = q("steam", "Steam");
        let prefix = q("steam", "Steam Big Picture");
        let word = q("term", "GNOME Terminal");
        let scattered = q("stm", "Steam");
        assert!(exact > prefix && prefix > word && word > scattered, "{exact} {prefix} {word} {scattered}");
        assert!((0.0..=1.0).contains(&exact) && exact >= 0.99);
    }

    #[test]
    fn non_matches_and_edges() {
        assert!(score("xyz", "Firefox").is_none());
        assert!(score("toolong", "tool").is_none());
        assert_eq!(score("", "anything").unwrap().quality, 0.0);
        assert!(score("ÅÄ", "Åäö").is_some(), "unicode case folding");
    }

    #[test]
    fn best_field_respects_weights() {
        let (_, field, _) = best_field("web", &[("Firefox", 1.0), ("Web Browser", 0.7)]).unwrap();
        assert_eq!(field, 1);
        // The name wins a tie with a lower-weighted field.
        let (_, field, _) = best_field("fire", &[("Firefox", 1.0), ("firefox", 0.3)]).unwrap();
        assert_eq!(field, 0);
    }
}
